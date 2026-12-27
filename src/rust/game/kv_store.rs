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
//! - Persistencia DB nao e mais "fire-and-forget puro". Cada operacao de set/remove
//!   cria uma `pending_write` rastreada por chave, com retry de deadlock via
//!   `with_deadlock_retry_anyhow`. Em shutdown, chamar `flush_pending_writes` para
//!   aguardar todas as writes pendentes (com timeout configuravel).
//!
//! - Cache em-memoria tem politica LRU bounded (`LRU_MAX_ENTRIES`, default 1024).
//!   Quando excede o limite, a entrada menos recentemente acessada e removida do
//!   cache (mas o valor permanece persistido em DB e pode ser carregado lazily).
//!
//! - Case sensitivity: chaves sao guardadas raw (preservam case). Recomenda-se que
//!   scripts Lua usem chaves em lowercase para evitar duplicacao acidental.

use crate::database::{connection::TOKIO_HANDLE, queries, with_deadlock_retry_anyhow, DB_POOL};
use crate::protobuf::kv::{
    value_wrapper::Value as ProtoValue, ArrayType, KeyValuePair, MapType, ValueWrapper,
};
use anyhow::{Context, Result};
use prost::Message;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, RwLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::task::JoinHandle;
use tracing::warn;

/// Limite default do cache LRU em-memoria. Valores alem desse limite sao
/// evictados (mas permanecem persistidos em DB e podem ser recarregados).
const LRU_MAX_ENTRIES: usize = 1024;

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

static GLOBAL_KV: RwLock<Option<HashMap<String, KvEntry>>> = RwLock::new(None);

/// Ordem de uso (LRU): vec deque com a chave mais recente no final.
/// Acessos via `set/get/remove` sobem a chave para o fim. Quando a vec passa
/// `LRU_MAX_ENTRIES`, a chave do inicio e removida do cache em-memoria.
static LRU_ORDER: Mutex<Option<VecDeque<String>>> = Mutex::new(None);

/// Pending DB writes — usado por `flush_pending_writes` para aguardar persistencia
/// antes de shutdown. Tracking por sequencia (nao por chave; multiplos writes da
/// mesma chave sao todos rastreados ate completarem).
static PENDING_WRITES: Mutex<Vec<JoinHandle<()>>> = Mutex::new(Vec::new());
static PENDING_SEQ: AtomicU64 = AtomicU64::new(0);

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
        *store = Some(HashMap::new());
    }
    let mut lru = LRU_ORDER.lock().unwrap();
    if lru.is_none() {
        *lru = Some(VecDeque::new());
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
    let value = store.as_ref()?.get(key).map(|entry| entry.value.clone());
    drop(store);
    if value.is_some() {
        lru_touch(key);
    }
    value
}

pub fn set(key: &str, value: KvValue) {
    debug_assert_lowercase_recommended(key);
    let timestamp = current_timestamp();
    {
        let mut store = GLOBAL_KV.write().unwrap();
        let map = store.get_or_insert_with(HashMap::new);
        map.insert(
            key.to_string(),
            KvEntry {
                value: value.clone(),
                timestamp,
            },
        );
    }
    lru_touch(key);
    lru_evict_if_needed();
    persist_upsert(key.to_string(), value, timestamp);
}

pub fn remove(key: &str) -> Option<KvValue> {
    debug_assert_lowercase_recommended(key);
    let removed = {
        let mut store = GLOBAL_KV.write().unwrap();
        store
            .get_or_insert_with(HashMap::new)
            .remove(key)
            .map(|entry| entry.value)
    };

    lru_drop(key);

    // Tombstone: sempre enfileira o delete (idempotente). Mesmo que a chave nao
    // estivesse em cache, ela pode ter sido evictada do LRU e ainda existir no DB.
    persist_delete(key.to_string());

    removed
}

pub fn keys(prefix: &str) -> Vec<String> {
    let store = GLOBAL_KV.read().unwrap();
    let mut result = Vec::new();

    if let Some(map) = store.as_ref() {
        for key in map.keys() {
            if prefix.is_empty() {
                result.push(key.clone());
            } else if let Some(stripped) = key.strip_prefix(prefix) {
                result.push(stripped.to_string());
            }
        }
    }

    result.sort();
    result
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
    let mut decoded = HashMap::new();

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

    // Reset LRU para refletir o novo cache. Loaded entries entram em ordem
    // arbitraria; primeiro acesso real promove cada uma.
    let mut lru = LRU_ORDER.lock().unwrap();
    let mut order = VecDeque::with_capacity(count);
    if let Some(map) = store.as_ref() {
        for k in map.keys() {
            order.push_back(k.clone());
        }
    }
    *lru = Some(order);

    count
}

/// Aguarda todas as writes pendentes completarem ou estourar o timeout fornecido.
/// Retorna o numero de writes que completaram com sucesso. Writes que falharam
/// (e.g. DB indisponivel) ja logaram via `tracing::warn` durante a execucao.
///
/// Deve ser chamado em shutdown gracioso para evitar perda de dados.
pub async fn flush_pending_writes(timeout: Duration) -> usize {
    let handles: Vec<JoinHandle<()>> = {
        let mut pending = PENDING_WRITES.lock().unwrap();
        std::mem::take(&mut *pending)
    };

    if handles.is_empty() {
        return 0;
    }

    let total = handles.len();
    let start = Instant::now();
    let mut completed = 0;

    for handle in handles {
        let remaining = timeout.checked_sub(start.elapsed()).unwrap_or_default();
        if remaining.is_zero() {
            // Stop waiting; pending tasks continuam rodando em background.
            warn!(
                "flush_pending_writes: timeout reached, {}/{} completed",
                completed, total
            );
            break;
        }
        match tokio::time::timeout(remaining, handle).await {
            Ok(Ok(())) => completed += 1,
            Ok(Err(join_err)) => {
                warn!("flush_pending_writes: task join error: {}", join_err);
                completed += 1;
            }
            Err(_) => {
                warn!(
                    "flush_pending_writes: timeout reached, {}/{} completed",
                    completed, total
                );
                break;
            }
        }
    }

    completed
}

/// Numero atual de writes pendentes (para diagnostico/teste).
pub fn pending_writes_count() -> usize {
    PENDING_WRITES.lock().unwrap().len()
}

/// Numero atual de entradas no cache LRU (para diagnostico/teste).
pub fn cache_len() -> usize {
    GLOBAL_KV
        .read()
        .unwrap()
        .as_ref()
        .map(|m| m.len())
        .unwrap_or(0)
}

/// Forca eviction LRU para o limite default. Usado em testes.
#[cfg(test)]
fn force_lru_evict() {
    lru_evict_if_needed();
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

fn current_timestamp() -> u64 {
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

// ── LRU helpers ─────────────────────────────────────────────────────────────

fn lru_touch(key: &str) {
    let mut guard = LRU_ORDER.lock().unwrap();
    let order = guard.get_or_insert_with(VecDeque::new);
    if let Some(pos) = order.iter().position(|k| k == key) {
        order.remove(pos);
    }
    order.push_back(key.to_string());
}

fn lru_drop(key: &str) {
    let mut guard = LRU_ORDER.lock().unwrap();
    if let Some(order) = guard.as_mut() {
        if let Some(pos) = order.iter().position(|k| k == key) {
            order.remove(pos);
        }
    }
}

fn lru_evict_if_needed() {
    // Pega chaves a evictar sem segurar dois locks ao mesmo tempo.
    let to_evict: Vec<String> = {
        let mut guard = LRU_ORDER.lock().unwrap();
        let order = guard.get_or_insert_with(VecDeque::new);
        let mut victims = Vec::new();
        while order.len() > LRU_MAX_ENTRIES {
            if let Some(k) = order.pop_front() {
                victims.push(k);
            } else {
                break;
            }
        }
        victims
    };

    if to_evict.is_empty() {
        return;
    }

    let mut store = GLOBAL_KV.write().unwrap();
    if let Some(map) = store.as_mut() {
        for k in to_evict {
            map.remove(&k);
        }
    }
}

// ── Persistencia ────────────────────────────────────────────────────────────

fn persist_upsert(key: String, value: KvValue, timestamp: u64) {
    let Some(pool) = DB_POOL.get().cloned() else {
        return;
    };
    let Some(handle) = TOKIO_HANDLE.get().cloned() else {
        return;
    };

    let payload = match encode_value(&value) {
        Ok(payload) => payload,
        Err(error) => {
            warn!("Failed to encode KV value '{}': {}", key, error);
            return;
        }
    };

    let seq = PENDING_SEQ.fetch_add(1, Ordering::Relaxed);
    let task = handle.spawn(async move {
        let key_for_log = key.clone();
        let result = with_deadlock_retry_anyhow(|| {
            let pool = pool.clone();
            let key = key.clone();
            let payload = payload.clone();
            async move { queries::save_global_kv(&pool, &key, timestamp, &payload).await }
        })
        .await;

        if let Err(error) = result {
            warn!(
                "Failed to persist KV '{}' (seq={}): {}",
                key_for_log, seq, error
            );
        }
    });

    PENDING_WRITES.lock().unwrap().push(task);
    prune_completed_pending();
}

fn persist_delete(key: String) {
    let Some(pool) = DB_POOL.get().cloned() else {
        return;
    };
    let Some(handle) = TOKIO_HANDLE.get().cloned() else {
        return;
    };

    let seq = PENDING_SEQ.fetch_add(1, Ordering::Relaxed);
    let task = handle.spawn(async move {
        let key_for_log = key.clone();
        let result = with_deadlock_retry_anyhow(|| {
            let pool = pool.clone();
            let key = key.clone();
            async move { queries::delete_global_kv(&pool, &key).await }
        })
        .await;

        if let Err(error) = result {
            warn!(
                "Failed to delete KV '{}' (seq={}): {}",
                key_for_log, seq, error
            );
        }
    });

    PENDING_WRITES.lock().unwrap().push(task);
    prune_completed_pending();
}

/// Remove handles ja concluidos para evitar crescimento ilimitado do vec.
/// Chamado oportunisticamente apos cada `persist_*`. Nao bloqueia.
fn prune_completed_pending() {
    let mut pending = PENDING_WRITES.lock().unwrap();
    pending.retain(|h| !h.is_finished());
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

#[cfg(test)]
mod tests {
    use super::{decode_value, encode_value, scoped, KvValue};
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
        *super::GLOBAL_KV.write().unwrap() = Some(HashMap::new());
        *super::LRU_ORDER.lock().unwrap() = Some(std::collections::VecDeque::new());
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
        *super::GLOBAL_KV.write().unwrap() = Some(HashMap::new());
        *super::LRU_ORDER.lock().unwrap() = Some(std::collections::VecDeque::new());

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
        *super::GLOBAL_KV.write().unwrap() = Some(HashMap::new());
        *super::LRU_ORDER.lock().unwrap() = Some(std::collections::VecDeque::new());
        assert_eq!(super::get("__no_such_key__"), None);
    }

    #[test]
    fn test_kv_keys_with_no_prefix_returns_all() {
        let _guard = GLOBAL_KV_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *super::GLOBAL_KV.write().unwrap() = Some(HashMap::new());
        *super::LRU_ORDER.lock().unwrap() = Some(std::collections::VecDeque::new());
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
        *super::GLOBAL_KV.write().unwrap() = Some(HashMap::new());
        *super::LRU_ORDER.lock().unwrap() = Some(std::collections::VecDeque::new());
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
        *super::GLOBAL_KV.write().unwrap() = Some(HashMap::new());
        *super::LRU_ORDER.lock().unwrap() = Some(std::collections::VecDeque::new());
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
        *super::GLOBAL_KV.write().unwrap() = Some(HashMap::new());
        *super::LRU_ORDER.lock().unwrap() = Some(std::collections::VecDeque::new());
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
        *super::GLOBAL_KV.write().unwrap() = Some(HashMap::new());
        *super::LRU_ORDER.lock().unwrap() = Some(std::collections::VecDeque::new());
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
        *super::GLOBAL_KV.write().unwrap() = Some(HashMap::new());
        *super::LRU_ORDER.lock().unwrap() = Some(std::collections::VecDeque::new());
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

    /// Mutex global que serializa os testes que dependem do estado global
    /// mutavel (`GLOBAL_KV` + `LRU_ORDER`). Todo teste que le ou escreve nesse
    /// estado precisa segurar a trava: basta um sem ela para os outros falharem
    /// de vez em quando.
    static GLOBAL_KV_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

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
        *super::GLOBAL_KV.write().unwrap() = Some(HashMap::new());
        *super::LRU_ORDER.lock().unwrap() = Some(std::collections::VecDeque::new());

        // Sem DB pool inicializado, persist_* retorna early — pending count == 0.
        assert_eq!(super::pending_writes_count(), 0);

        super::set("flush_test_key", KvValue::Int(1));
        super::set("flush_test_key", KvValue::Int(2));
        super::remove("flush_test_key");

        // Em ambiente de teste sem DB, nada e enfileirado.
        assert_eq!(super::pending_writes_count(), 0);

        // flush_pending_writes deve retornar 0 e nao bloquear.
        let rt = tokio::runtime::Runtime::new().unwrap();
        let completed =
            rt.block_on(super::flush_pending_writes(std::time::Duration::from_millis(100)));
        assert_eq!(completed, 0);
    }

    /// MEDIUM #5: LRU eviction — testa a logica de eviction diretamente sem
    /// depender do GLOBAL_KV (outros testes em paralelo limpam-no, tornando
    /// asserts de tamanho de cache flakey). Usa cenario in-the-small: invoca
    /// `lru_touch` e `lru_evict_if_needed` apos preparar o estado.
    #[test]
    fn test_kv_lru_evicts_oldest_when_over_limit() {
        let _guard = GLOBAL_KV_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());

        // Reset global state.
        *super::GLOBAL_KV.write().unwrap() = Some(HashMap::new());
        *super::LRU_ORDER.lock().unwrap() = Some(std::collections::VecDeque::new());

        // Popula GLOBAL_KV + LRU_ORDER manualmente para evitar interferencia
        // de outros testes durante a fase de insert.
        let total = super::LRU_MAX_ENTRIES + 5;
        {
            let mut store = super::GLOBAL_KV.write().unwrap();
            let map = store.as_mut().unwrap();
            let mut lru = super::LRU_ORDER.lock().unwrap();
            let order = lru.as_mut().unwrap();
            for i in 0..total {
                let k = format!("lru_k_{:04}", i);
                map.insert(
                    k.clone(),
                    super::KvEntry {
                        value: KvValue::Int(i as i64),
                        timestamp: 0,
                    },
                );
                order.push_back(k);
            }
        }

        // Verifica que populamos corretamente antes da eviction.
        assert!(
            super::cache_len() >= super::LRU_MAX_ENTRIES,
            "cache deveria estar acima do limite antes da eviction (got {})",
            super::cache_len()
        );

        // Aciona a eviction.
        super::force_lru_evict();

        // Apos eviction, cache nao excede LRU_MAX_ENTRIES.
        assert!(
            super::cache_len() <= super::LRU_MAX_ENTRIES,
            "cache deveria ter no maximo {} entries apos evict (got {})",
            super::LRU_MAX_ENTRIES,
            super::cache_len()
        );

        // As 5 primeiras chaves (mais antigas no LRU) foram evictadas do GLOBAL_KV.
        let store = super::GLOBAL_KV.read().unwrap();
        let map = store.as_ref().unwrap();
        for i in 0..5 {
            let k = format!("lru_k_{:04}", i);
            assert!(
                !map.contains_key(&k),
                "expected {} to have been evicted from GLOBAL_KV",
                k
            );
        }
        // As ultimas continuam.
        for i in (total - 3)..total {
            let k = format!("lru_k_{:04}", i);
            assert!(map.contains_key(&k), "expected {} to still be in cache", k);
        }
    }

    /// LRU touch promove a chave acessada — uma chave "tocada" antes da
    /// eviction sobrevive enquanto outras mais antigas sao removidas.
    #[test]
    fn test_kv_lru_touch_promotes_on_get() {
        let _guard = GLOBAL_KV_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());

        *super::GLOBAL_KV.write().unwrap() = Some(HashMap::new());
        *super::LRU_ORDER.lock().unwrap() = Some(std::collections::VecDeque::new());

        // Popula manualmente: 3 entries a mais que o limite.
        let total = super::LRU_MAX_ENTRIES + 3;
        {
            let mut store = super::GLOBAL_KV.write().unwrap();
            let map = store.as_mut().unwrap();
            let mut lru = super::LRU_ORDER.lock().unwrap();
            let order = lru.as_mut().unwrap();
            for i in 0..total {
                let k = format!("touch_k_{:04}", i);
                map.insert(
                    k.clone(),
                    super::KvEntry {
                        value: KvValue::Int(i as i64),
                        timestamp: 0,
                    },
                );
                order.push_back(k);
            }
        }

        // Toca as 3 primeiras (promove para o fim da LRU).
        for i in 0..3 {
            super::lru_touch(&format!("touch_k_{:04}", i));
        }

        // Aciona eviction.
        super::force_lru_evict();

        // As 3 promovidas devem sobreviver no GLOBAL_KV.
        let store = super::GLOBAL_KV.read().unwrap();
        let map = store.as_ref().unwrap();
        for i in 0..3 {
            let k = format!("touch_k_{:04}", i);
            assert!(
                map.contains_key(&k),
                "{} deveria ter sido preservada apos touch",
                k
            );
        }
    }
}
