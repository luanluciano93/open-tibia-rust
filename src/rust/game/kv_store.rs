//! Global Key-Value store with protobuf persistence.
//!
//! Maps to C++ `src/kv/kv.cpp`, `src/kv/kv_sql.cpp`, and `src/kv/value_wrapper_proto.cpp`.
//!
//! ## Notes (sessao 63 — kv hardening)
//!
//! - `KvValue::Int` agora carrega `i64` (timestamps, gold, GUIDs nao cabem em i32).
//!   No protobuf, o oneof `IntValue` ainda e `int32`; valores fora de i32 sao
//!   serializados como `DoubleValue` (mesmo trick que ja era usado em `lua_to_kv_value`).
//!
//! - Persistencia: cada set/remove entra em uma fila com a ultima mudanca de cada
//!   chave, e uma unica tarefa grava a fila em lotes, por uma conexao. Um login pode
//!   mudar centenas de chaves: uma conexao por chave esgotaria o MySQL. No shutdown,
//!   `flush_pending_writes` espera a fila esvaziar.
//!
//! - O mapa em memoria e carregado inteiro no boot e fica completo: `get` nao
//!   relê o banco, entao descartar uma chave faria ela parecer inexistente (e o
//!   proximo `set` apagaria o valor antigo).
//!
//! - Case sensitivity: chaves sao guardadas raw (preservam case). Recomenda-se que
//!   scripts Lua usem chaves em lowercase para evitar duplicacao acidental.

use crate::database::{connection::TOKIO_HANDLE, queries, with_deadlock_retry_anyhow, DB_POOL};
use crate::protobuf::kv::{
    value_wrapper::Value as ProtoValue, ArrayType, KeyValuePair, MapType, ValueWrapper,
};
use anyhow::{Context, Result};
use prost::Message;
use std::collections::{BTreeMap, HashMap};
use std::ops::Bound;
use std::sync::{Mutex, RwLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tracing::warn;

#[derive(Debug, Clone, PartialEq)]
pub enum KvValue {
    String(String),
    Bool(bool),
    Int(i64),
    Double(f64),
    Array(Vec<KvValue>),
    Map(HashMap<String, KvValue>),
}

#[derive(Debug, Clone, PartialEq)]
struct KvEntry {
    value: KvValue,
    timestamp: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KvScope {
    prefix: String,
}

/// In order, so that the keys of a scope are next to each other.
static GLOBAL_KV: RwLock<Option<BTreeMap<String, KvEntry>>> = RwLock::new(None);

/// The value to write and its time, or `None` to delete the key.
pub(crate) type Change = Option<(Vec<u8>, u64)>;

struct WriteQueue {
    waiting: BTreeMap<String, Change>,
    /// The task that writes is running.
    writing: bool,
}

static WRITE_QUEUE: Mutex<WriteQueue> = Mutex::new(WriteQueue { waiting: BTreeMap::new(), writing: false });

/// Rows of one statement.
const WRITE_BATCH: usize = 200;
const WRITE_RETRY: Duration = Duration::from_secs(1);

fn write_queue() -> std::sync::MutexGuard<'static, WriteQueue> {
    WRITE_QUEUE.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl KvValue {
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Int(value) => Some(*value as f64),
            Self::Double(value) => Some(*value),
            _ => None,
        }
    }
}

impl KvScope {
    pub fn scoped(&self, scope: &str) -> Self {
        Self {
            prefix: prefix_scope(&self.prefix, scope),
        }
    }

    pub fn get(&self, key: &str) -> Option<KvValue> {
        get(&scoped_key(&self.prefix, key))
    }

    pub fn set(&self, key: &str, value: KvValue) {
        set(&scoped_key(&self.prefix, key), value);
    }

    pub fn remove(&self, key: &str) -> Option<KvValue> {
        remove(&scoped_key(&self.prefix, key))
    }

    pub fn keys(&self) -> Vec<String> {
        keys(&self.prefix)
    }
}

pub fn init() {
    let mut store = GLOBAL_KV.write().unwrap();
    if store.is_none() {
        *store = Some(Default::default());
    }
}

pub fn scoped(scope: &str) -> KvScope {
    KvScope {
        prefix: prefix_scope("", scope),
    }
}

pub fn get(key: &str) -> Option<KvValue> {
    debug_assert_lowercase_recommended(key);
    let store = GLOBAL_KV.read().unwrap();
    store.as_ref()?.get(key).map(|entry| entry.value.clone())
}

pub fn set(key: &str, value: KvValue) {
    debug_assert_lowercase_recommended(key);
    let timestamp = now_seconds();
    {
        let mut store = GLOBAL_KV.write().unwrap();
        let map = store.get_or_insert_with(BTreeMap::new);
        map.insert(
            key.to_string(),
            KvEntry {
                value: value.clone(),
                timestamp,
            },
        );
    }
    persist_upsert(key.to_string(), value, timestamp);
}

pub fn remove(key: &str) -> Option<KvValue> {
    debug_assert_lowercase_recommended(key);
    let removed = {
        let mut store = GLOBAL_KV.write().unwrap();
        store
            .get_or_insert_with(BTreeMap::new)
            .remove(key)
            .map(|entry| entry.value)
    };

    // O cache tem todas as linhas do banco: sem a chave nele nao ha o que apagar.
    if removed.is_some() {
        persist(key.to_string(), None);
    }

    removed
}

pub fn keys(prefix: &str) -> Vec<String> {
    let store = GLOBAL_KV.read().unwrap();
    let Some(map) = store.as_ref() else {
        return Vec::new();
    };
    let from = map.range::<str, _>((Bound::Included(prefix), Bound::Unbounded));
    from.map_while(|(key, _)| key.strip_prefix(prefix)).map(str::to_string).collect()
}

pub fn get_all() -> HashMap<String, KvValue> {
    let store = GLOBAL_KV.read().unwrap();
    store
        .as_ref()
        .map(|map| {
            map.iter()
                .map(|(key, entry)| (key.clone(), entry.value.clone()))
                .collect()
        })
        .unwrap_or_default()
}

pub fn load_from_rows(rows: &[(String, u64, Vec<u8>)]) -> usize {
    let mut decoded = BTreeMap::new();

    for (key, timestamp, value) in rows {
        match decode_value(value) {
            Ok(Some(decoded_value)) => {
                decoded.insert(
                    key.clone(),
                    KvEntry {
                        value: decoded_value,
                        timestamp: *timestamp,
                    },
                );
            }
            Ok(None) => warn!("KV row '{}' has empty protobuf payload", key),
            Err(error) => warn!("Failed to decode KV row '{}': {}", key, error),
        }
    }

    let count = decoded.len();
    let mut store = GLOBAL_KV.write().unwrap();
    *store = Some(decoded);

    count
}

/// Espera a fila esvaziar, no maximo `timeout`. Retorna quantas chaves ficaram por
/// gravar. Chamado no shutdown.
pub async fn flush_pending_writes(timeout: Duration) -> usize {
    let start = Instant::now();
    while pending_writes_count() > 0 && start.elapsed() < timeout {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let left = pending_writes_count();
    if left > 0 {
        warn!("KV store: {left} keys were not written to the database");
    }
    left
}

/// Chaves na fila, contando o lote que esta sendo gravado como uma.
pub fn pending_writes_count() -> usize {
    let queue = write_queue();
    queue.waiting.len() + usize::from(queue.writing)
}

/// Numero atual de entradas em memoria (para diagnostico/teste).
pub fn cache_len() -> usize {
    GLOBAL_KV
        .read()
        .unwrap()
        .as_ref()
        .map(|m| m.len())
        .unwrap_or(0)
}

fn prefix_scope(prefix: &str, scope: &str) -> String {
    if prefix.is_empty() {
        format!("{scope}.")
    } else {
        format!("{prefix}{scope}.")
    }
}

fn scoped_key(prefix: &str, key: &str) -> String {
    if prefix.is_empty() {
        key.to_string()
    } else {
        format!("{prefix}{key}")
    }
}

pub fn now_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[inline]
fn debug_assert_lowercase_recommended(_key: &str) {
    // Doc-only nudge: nao valida case (alguns nomes legacy usam camelCase).
    // Apenas serve como reminder de que case e significativo.
}

// ── Persistencia ────────────────────────────────────────────────────────────

fn persist_upsert(key: String, value: KvValue, timestamp: u64) {
    match encode_value(&value) {
        Ok(payload) => persist(key, Some((payload, timestamp))),
        Err(error) => warn!("Failed to encode KV value '{}': {}", key, error),
    }
}

fn persist(key: String, change: Change) {
    let (Some(pool), Some(handle)) = (DB_POOL.get(), TOKIO_HANDLE.get()) else {
        return;
    };
    let mut queue = write_queue();
    queue.waiting.insert(key, change);
    if !queue.writing {
        queue.writing = true;
        handle.spawn(write_waiting(pool.clone()));
    }
}

/// Writes until nothing waits. Only one runs at a time, so the changes of a key
/// reach the database in order.
async fn write_waiting(pool: sqlx::MySqlPool) {
    loop {
        let batch: Vec<(String, Change)> = {
            let mut queue = write_queue();
            let keys: Vec<String> = queue.waiting.keys().take(WRITE_BATCH).cloned().collect();
            let batch = keys.into_iter().filter_map(|key| queue.waiting.remove_entry(&key)).collect::<Vec<_>>();
            if batch.is_empty() {
                queue.writing = false;
                return;
            }
            batch
        };
        let Err(error) = with_deadlock_retry_anyhow(|| write_batch(&pool, &batch)).await else { continue };

        // Without a connection nothing is lost: the batch goes back to the queue.
        let refused = |error: &anyhow::Error| {
            matches!(error.downcast_ref::<sqlx::Error>(), Some(sqlx::Error::Database(e))
                if e.try_downcast_ref::<sqlx::mysql::MySqlDatabaseError>().is_some_and(|e| e.number() != TOO_MANY_CONNECTIONS))
        };
        if !refused(&error) {
            warn!("KV store: {} keys wait for the database: {error}", batch.len());
            {
                let mut queue = write_queue();
                for (key, change) in batch {
                    queue.waiting.entry(key).or_insert(change);
                }
            }
            tokio::time::sleep(WRITE_RETRY).await;
            continue;
        }
        // The database refused the batch: find out which key is the bad one.
        for entry in batch {
            if let Err(error) = write_batch(&pool, std::slice::from_ref(&entry)).await {
                warn!("Failed to persist KV '{}': {error}", entry.0);
            }
        }
    }
}

#[cfg(test)]
pub(crate) async fn write_changes(pool: &sqlx::MySqlPool, changes: Vec<(String, Change)>) {
    {
        let mut queue = write_queue();
        queue.waiting.extend(changes);
        queue.writing = true;
    }
    write_waiting(pool.clone()).await;
}

const TOO_MANY_CONNECTIONS: u16 = 1040;

async fn write_batch(pool: &sqlx::MySqlPool, batch: &[(String, Change)]) -> Result<()> {
    let set: Vec<_> = batch
        .iter()
        .filter_map(|(key, change)| change.as_ref().map(|(value, time)| (key.as_str(), *time, value.as_slice())))
        .collect();
    let removed: Vec<_> = batch.iter().filter(|(_, change)| change.is_none()).map(|(key, _)| key.as_str()).collect();
    queries::save_global_kv(pool, &set).await?;
    queries::delete_global_kv(pool, &removed).await
}

// ── Protobuf encode/decode ──────────────────────────────────────────────────

fn encode_value(value: &KvValue) -> Result<Vec<u8>> {
    let wrapper = to_proto(value);
    let mut payload = Vec::new();
    wrapper
        .encode(&mut payload)
        .context("failed to encode kv protobuf")?;
    Ok(payload)
}

fn decode_value(payload: &[u8]) -> Result<Option<KvValue>> {
    let wrapper = ValueWrapper::decode(payload).context("failed to decode kv protobuf")?;
    Ok(from_proto(wrapper))
}

fn to_proto(value: &KvValue) -> ValueWrapper {
    let value = match value {
        KvValue::String(inner) => ProtoValue::StrValue(inner.clone()),
        KvValue::Bool(inner) => ProtoValue::BoolValue(*inner),
        KvValue::Int(inner) => {
            // Protobuf field e int32. Para preservar valores >i32::MAX (timestamps,
            // gold acumulado, GUIDs), demote para DoubleValue, que mantem precisao
            // ate 2^53. Acima disso, log warn — caller deve usar String/struct.
            if (i32::MIN as i64..=i32::MAX as i64).contains(inner) {
                ProtoValue::IntValue(*inner as i32)
            } else {
                if inner.unsigned_abs() > (1u64 << 53) {
                    warn!(
                        "KV Int value {} exceeds f64 safe-integer range (2^53); precision may be lost",
                        inner
                    );
                }
                ProtoValue::DoubleValue(*inner as f64)
            }
        }
        KvValue::Double(inner) => ProtoValue::DoubleValue(*inner),
        KvValue::Array(inner) => ProtoValue::ArrayValue(ArrayType {
            values: inner.iter().map(to_proto).collect(),
        }),
        KvValue::Map(inner) => {
            let mut items = inner
                .iter()
                .map(|(key, value)| KeyValuePair {
                    key: key.clone(),
                    value: Some(to_proto(value)),
                })
                .collect::<Vec<_>>();
            items.sort_by(|left, right| left.key.cmp(&right.key));
            ProtoValue::MapValue(MapType { items })
        }
    };

    ValueWrapper { value: Some(value) }
}

fn from_proto(wrapper: ValueWrapper) -> Option<KvValue> {
    match wrapper.value? {
        ProtoValue::StrValue(value) => Some(KvValue::String(value)),
        ProtoValue::BoolValue(value) => Some(KvValue::Bool(value)),
        ProtoValue::IntValue(value) => Some(KvValue::Int(value as i64)),
        ProtoValue::DoubleValue(value) => Some(KvValue::Double(value)),
        ProtoValue::ArrayValue(value) => Some(KvValue::Array(
            value.values.into_iter().filter_map(from_proto).collect(),
        )),
        ProtoValue::MapValue(value) => Some(KvValue::Map(
            value
                .items
                .into_iter()
                .filter_map(|entry| from_proto(entry.value?).map(|value| (entry.key, value)))
                .collect(),
        )),
    }
}

/// Mutex global que serializa os testes que dependem do estado global
/// mutavel (`GLOBAL_KV`). Todo teste que le ou escreve nesse
/// estado precisa segurar a trava: basta um sem ela para os outros falharem
/// de vez em quando.
#[cfg(test)]
pub(crate) static GLOBAL_KV_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests {
    use super::{decode_value, encode_value, scoped, KvValue, GLOBAL_KV_TEST_LOCK};
    use std::collections::HashMap;

    #[test]
    fn kv_round_trips_nested_values() {
        let value = KvValue::Map(HashMap::from([
            ("enabled".to_string(), KvValue::Bool(true)),
            (
                "gems".to_string(),
                KvValue::Array(vec![
                    KvValue::Int(7),
                    KvValue::String("amber".to_string()),
                    KvValue::Double(4.5),
                ]),
            ),
        ]));

        let payload = encode_value(&value).unwrap();
        let decoded = decode_value(&payload).unwrap().unwrap();

        assert_eq!(decoded, value);
    }

    #[test]
    fn scoped_keys_strip_prefix() {
        let _guard = GLOBAL_KV_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *super::GLOBAL_KV.write().unwrap() = Some(Default::default());
        let root = scoped("quest").scoped("soul-war");
        root.set("access", KvValue::Int(3));
        root.scoped("boss").set("cooldown", KvValue::Int(9));

        let keys = root.keys();
        assert_eq!(
            keys,
            vec!["access".to_string(), "boss.cooldown".to_string()]
        );
    }

    // ── Sessao 35c: novos testes ────────────────────────────────────────

    #[test]
    fn test_kv_basic_string_round_trip() {
        let value = KvValue::String("hello world".into());
        let payload = encode_value(&value).unwrap();
        let decoded = decode_value(&payload).unwrap().unwrap();
        assert_eq!(decoded, value);
    }

    #[test]
    fn test_kv_basic_int_bool_double() {
        for v in [
            KvValue::Int(42),
            KvValue::Int(-100),
            KvValue::Bool(true),
            KvValue::Bool(false),
            KvValue::Double(3.14),
        ] {
            let payload = encode_value(&v).unwrap();
            let decoded = decode_value(&payload).unwrap().unwrap();
            assert_eq!(decoded, v);
        }
    }

    #[test]
    fn test_kv_value_as_f64_coercion() {
        // Int → f64 via as_f64()
        assert_eq!(KvValue::Int(7).as_f64(), Some(7.0));
        assert_eq!(KvValue::Double(3.5).as_f64(), Some(3.5));
        // String/Bool/etc nao coercionam
        assert_eq!(KvValue::String("hi".into()).as_f64(), None);
        assert_eq!(KvValue::Bool(true).as_f64(), None);
    }

    #[test]
    fn test_kv_set_get_delete() {
        let _guard = GLOBAL_KV_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        // Reset store
        *super::GLOBAL_KV.write().unwrap() = Some(Default::default());

        super::set("test_key_x", KvValue::Int(123));
        assert_eq!(super::get("test_key_x"), Some(KvValue::Int(123)));

        // Sobrescrever
        super::set("test_key_x", KvValue::Int(456));
        assert_eq!(super::get("test_key_x"), Some(KvValue::Int(456)));

        // Remove retorna o valor
        let removed = super::remove("test_key_x");
        assert_eq!(removed, Some(KvValue::Int(456)));
        assert_eq!(super::get("test_key_x"), None);
        // Remove de chave inexistente retorna None (mas enfileira tombstone, idempotente)
        assert_eq!(super::remove("test_key_x"), None);
    }

    // ── Fase 9s: cobertura adicional ─────────────────────────────────────

    #[test]
    fn test_kv_empty_array_round_trips() {
        let v = KvValue::Array(Vec::new());
        let payload = encode_value(&v).unwrap();
        let decoded = decode_value(&payload).unwrap().unwrap();
        assert_eq!(decoded, v);
    }

    #[test]
    fn test_kv_empty_map_round_trips() {
        let v = KvValue::Map(HashMap::new());
        let payload = encode_value(&v).unwrap();
        let decoded = decode_value(&payload).unwrap().unwrap();
        assert_eq!(decoded, v);
    }

    #[test]
    fn test_kv_deeply_nested_round_trips() {
        // Array dentro de map dentro de array dentro de map
        let inner_map = KvValue::Map(HashMap::from([
            ("inner_key".to_string(), KvValue::Int(42)),
        ]));
        let inner_arr = KvValue::Array(vec![inner_map.clone(), KvValue::Bool(true)]);
        let outer_map = KvValue::Map(HashMap::from([
            ("nest".to_string(), inner_arr.clone()),
        ]));
        let outer_arr = KvValue::Array(vec![outer_map.clone()]);

        let payload = encode_value(&outer_arr).unwrap();
        let decoded = decode_value(&payload).unwrap().unwrap();
        assert_eq!(decoded, outer_arr);
    }

    #[test]
    fn test_kv_string_with_special_chars() {
        let v = KvValue::String("héllo wörld\n\t\"escape\\".into());
        let payload = encode_value(&v).unwrap();
        let decoded = decode_value(&payload).unwrap().unwrap();
        assert_eq!(decoded, v);
    }

    #[test]
    fn test_kv_int_extreme_values() {
        // i32 boundaries — encodadas como IntValue e roundtrip preserva tipo Int.
        for x in [i32::MIN as i64, (i32::MIN as i64) + 1, -1, 0, 1, (i32::MAX as i64) - 1, i32::MAX as i64] {
            let v = KvValue::Int(x);
            let payload = encode_value(&v).unwrap();
            assert_eq!(decode_value(&payload).unwrap().unwrap(), v);
        }
    }

    #[test]
    fn test_kv_double_special_values() {
        // f64 normais
        for x in [0.0, -0.0, 1.5, -1.5, f64::EPSILON, 1e-300, 1e300] {
            let v = KvValue::Double(x);
            let payload = encode_value(&v).unwrap();
            let decoded = decode_value(&payload).unwrap().unwrap();
            // f64 nao permite assert_eq diretamente, comparamos via match
            if let KvValue::Double(d) = decoded {
                assert!(d == x || (d.is_nan() && x.is_nan()));
            }
        }
    }

    #[test]
    fn test_kv_decode_invalid_payload_returns_err() {
        // Payload inválido (lixo)
        let bogus = vec![0xFFu8; 5];
        let result = decode_value(&bogus);
        assert!(result.is_err());
    }

    #[test]
    fn test_kv_decode_empty_payload_returns_none() {
        // Payload vazio = ValueWrapper sem value → from_proto retorna None
        let empty: Vec<u8> = Vec::new();
        let result = decode_value(&empty).unwrap();
        assert!(result.is_none());
    }

    #[test]
    fn test_kv_get_nonexistent_returns_none() {
        let _guard = GLOBAL_KV_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        // Reset
        *super::GLOBAL_KV.write().unwrap() = Some(Default::default());
        assert_eq!(super::get("__no_such_key__"), None);
    }

    #[test]
    fn test_kv_keys_with_no_prefix_returns_all() {
        let _guard = GLOBAL_KV_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *super::GLOBAL_KV.write().unwrap() = Some(Default::default());
        super::set("a", KvValue::Int(1));
        super::set("b", KvValue::Int(2));
        super::set("c", KvValue::Int(3));
        let keys = super::keys("");
        assert!(keys.contains(&"a".to_string()));
        assert!(keys.contains(&"b".to_string()));
        assert!(keys.contains(&"c".to_string()));
    }

    #[test]
    fn test_kv_keys_with_prefix_strips_it() {
        let _guard = GLOBAL_KV_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *super::GLOBAL_KV.write().unwrap() = Some(Default::default());
        super::set("foo.x", KvValue::Int(1));
        super::set("foo.y", KvValue::Int(2));
        super::set("bar.z", KvValue::Int(3));
        let keys = super::keys("foo.");
        assert!(keys.contains(&"x".to_string()));
        assert!(keys.contains(&"y".to_string()));
        // bar.z nao começa com "foo."
        assert!(!keys.contains(&"bar.z".to_string()));
        assert!(!keys.contains(&"z".to_string()));
    }

    #[test]
    fn test_kv_keys_returns_sorted() {
        let _guard = GLOBAL_KV_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *super::GLOBAL_KV.write().unwrap() = Some(Default::default());
        super::set("zzz", KvValue::Int(1));
        super::set("aaa", KvValue::Int(2));
        super::set("mmm", KvValue::Int(3));
        let keys = super::keys("");
        let mut sorted = keys.clone();
        sorted.sort();
        assert_eq!(keys, sorted);
    }

    #[test]
    fn test_kv_get_all_returns_full_map() {
        let _guard = GLOBAL_KV_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *super::GLOBAL_KV.write().unwrap() = Some(Default::default());
        super::set("k1", KvValue::String("v1".into()));
        super::set("k2", KvValue::Int(2));
        let all = super::get_all();
        assert_eq!(all.get("k1"), Some(&KvValue::String("v1".into())));
        assert_eq!(all.get("k2"), Some(&KvValue::Int(2)));
    }

    #[test]
    fn test_kv_load_from_rows_replaces_store() {
        let _guard = GLOBAL_KV_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let payload_int = encode_value(&KvValue::Int(100)).unwrap();
        let payload_str = encode_value(&KvValue::String("hi".into())).unwrap();
        let rows = vec![
            ("loaded_a".to_string(), 1000u64, payload_int),
            ("loaded_b".to_string(), 2000u64, payload_str),
        ];
        let count = super::load_from_rows(&rows);
        assert_eq!(count, 2);
        assert_eq!(super::get("loaded_a"), Some(KvValue::Int(100)));
        assert_eq!(super::get("loaded_b"), Some(KvValue::String("hi".into())));
    }

    #[test]
    fn test_kv_load_from_rows_skips_invalid_payloads() {
        let _guard = GLOBAL_KV_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let valid = encode_value(&KvValue::Int(1)).unwrap();
        let invalid = vec![0xFFu8, 0x00, 0xAB]; // lixo
        let rows = vec![
            ("good".to_string(), 1u64, valid),
            ("bad".to_string(), 2u64, invalid),
        ];
        let count = super::load_from_rows(&rows);
        // Apenas o valido entra
        assert_eq!(count, 1);
    }

    #[test]
    fn test_kv_init_idempotent() {
        let _guard = GLOBAL_KV_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        super::init();
        super::init(); // segundo init nao panica
        // Apos init, nao reseta valores ja existentes
        super::set("init_test", KvValue::Int(7));
        super::init();
        assert_eq!(super::get("init_test"), Some(KvValue::Int(7)));
    }

    #[test]
    fn test_kv_scope_remove_returns_value() {
        let _guard = GLOBAL_KV_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *super::GLOBAL_KV.write().unwrap() = Some(Default::default());
        let scope = scoped("test_scope_remove");
        scope.set("x", KvValue::Int(99));
        assert_eq!(scope.get("x"), Some(KvValue::Int(99)));
        let removed = scope.remove("x");
        assert_eq!(removed, Some(KvValue::Int(99)));
        assert_eq!(scope.get("x"), None);
    }

    #[test]
    fn test_kv_scope_double_nested() {
        let _guard = GLOBAL_KV_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *super::GLOBAL_KV.write().unwrap() = Some(Default::default());
        let s = scoped("a").scoped("b").scoped("c");
        s.set("k", KvValue::Int(42));
        // O prefixo gerado eh "a.b.c."
        assert_eq!(super::get("a.b.c.k"), Some(KvValue::Int(42)));
    }

    #[test]
    fn test_kv_value_array_partial_failure_filters() {
        // Construa um array com valores mistos; round-trip preserva todos
        let v = KvValue::Array(vec![
            KvValue::Int(1),
            KvValue::String("x".into()),
            KvValue::Bool(false),
            KvValue::Double(2.5),
        ]);
        let p = encode_value(&v).unwrap();
        assert_eq!(decode_value(&p).unwrap().unwrap(), v);
    }

    #[test]
    fn test_kv_map_with_many_entries() {
        let mut m = HashMap::new();
        for i in 0..50 {
            m.insert(format!("key_{}", i), KvValue::Int(i));
        }
        let v = KvValue::Map(m);
        let p = encode_value(&v).unwrap();
        let decoded = decode_value(&p).unwrap().unwrap();
        assert_eq!(decoded, v);
    }

    // ── Sessao 63: regression tests para os fixes ───────────────────────

    /// HIGH #1: KvValue::Int agora aceita valores i64 (timestamps, gold, GUIDs).
    /// Valores que cabem em i32 sao serializados como IntValue; valores fora do
    /// range sao demovidos para DoubleValue (preservam precisao ate 2^53).
    #[test]
    fn test_kv_int_i64_overflow_via_double() {
        // Timestamp em milissegundos do Y2038 ou alem — passa de i32::MAX.
        let big_timestamp: i64 = 1_900_000_000_000; // ~2030 em ms
        assert!(big_timestamp > i32::MAX as i64);

        let v = KvValue::Int(big_timestamp);
        let payload = encode_value(&v).unwrap();
        let decoded = decode_value(&payload).unwrap().unwrap();

        // Decoded vira Double (porque foi encodado assim), mas com mesmo valor numerico.
        match decoded {
            KvValue::Double(d) => {
                assert_eq!(d as i64, big_timestamp);
            }
            other => panic!("expected Double for out-of-i32 Int, got {:?}", other),
        }

        // Valores no limite de i32 ainda viajam como Int.
        let v = KvValue::Int(i32::MAX as i64);
        let payload = encode_value(&v).unwrap();
        let decoded = decode_value(&payload).unwrap().unwrap();
        assert_eq!(decoded, KvValue::Int(i32::MAX as i64));

        // Negativo grande (e.g. saldo bancario gigante hipotetico) tambem.
        let huge_neg: i64 = -10_000_000_000;
        let v = KvValue::Int(huge_neg);
        let payload = encode_value(&v).unwrap();
        let decoded = decode_value(&payload).unwrap().unwrap();
        match decoded {
            KvValue::Double(d) => assert_eq!(d as i64, huge_neg),
            other => panic!("expected Double, got {:?}", other),
        }
    }

    /// HIGH #2: pending_writes tracking — mesmo sem DB, set/remove nao panic
    /// e o counter permanece em zero (DB pool nao inicializado em testes).
    #[test]
    fn test_kv_pending_writes_no_panic_without_db() {
        let _guard = GLOBAL_KV_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *super::GLOBAL_KV.write().unwrap() = Some(Default::default());

        // Sem DB pool inicializado, persist_* retorna early — pending count == 0.
        assert_eq!(super::pending_writes_count(), 0);

        super::set("flush_test_key", KvValue::Int(1));
        super::set("flush_test_key", KvValue::Int(2));
        super::remove("flush_test_key");

        // Em ambiente de teste sem DB, nada e enfileirado.
        assert_eq!(super::pending_writes_count(), 0);

        // flush_pending_writes deve retornar 0 e nao bloquear.
        let rt = tokio::runtime::Runtime::new().unwrap();
        let left = rt.block_on(super::flush_pending_writes(std::time::Duration::from_millis(100)));
        assert_eq!(left, 0);
    }

    /// The map is not a cache: `get` never goes back to the database, so a key
    /// that left it would read as absent and be overwritten.
    #[test]
    fn many_keys_stay_in_memory() {
        let _guard = GLOBAL_KV_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *super::GLOBAL_KV.write().unwrap() = Some(Default::default());
        for i in 0..5000 {
            super::set(&format!("many.{i}"), KvValue::Int(i));
        }
        assert_eq!(super::get("many.0"), Some(KvValue::Int(0)));
        assert_eq!(super::keys("many.").len(), 5000);
    }
}
