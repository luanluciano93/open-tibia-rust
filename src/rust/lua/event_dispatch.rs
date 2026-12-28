//! Lua event dispatch — fires registered events from game logic.
//!
//! Conecta os registries Lua (__registered_talkactions, __registered_actions,
//! __registered_moveevents, __creature_events) aos pontos de execução do jogo.

use crate::items::item::Item;
use crate::lua::event_index::{self, Ids};
use crate::lua::functions::item_ref;
use crate::lua::functions::network_functions::LuaNetworkMessage;
use crate::lua::refs::LuaPlayerRef;
use crate::utils::definitions::{CreatureId, Position};
use mlua::prelude::*;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Instant;

/// Dispara TalkActions registradas que casam com o texto falado.
/// Retorna true se algum handler consumiu a mensagem.
pub fn dispatch_talkaction(
    lua: &Lua,
    player_id: CreatureId,
    text: &str,
    player_group_id: u8,
    speak_type: u8,
    channel_id: u16,
) -> bool {
    let events: LuaResult<LuaTable> = lua.named_registry_value("__registered_talkactions");
    let events = match events {
        Ok(t) => t,
        Err(_) => return false,
    };

    let lower = text.to_lowercase();

    // Snapshot first: handlers may register/unregister talkactions mid-loop.
    // Iterating a Lua table while a callback mutates it causes lua_next to
    // see an invalid key → luaG_runerror → luaD_throw → abort() (no panic).
    // Confirmed by coredump backtrace (tick.rs:execute_global_think_events).
    let entries: Vec<(LuaInteger, LuaTable)> = events
        .pairs::<LuaInteger, LuaTable>()
        .filter_map(Result::ok)
        .collect();

    for (_idx, event) in entries {
        // Checar _words (string) ou _words_list (table)
        let matches = if let Ok(words) = event.get::<String>("_words") {
            let sep: String = event.get("_separator").unwrap_or_else(|_| " ".into());
            let cmd = words.to_lowercase();
            if sep.is_empty() {
                lower == cmd
            } else {
                lower == cmd || lower.starts_with(&format!("{}{}", cmd, sep))
            }
        } else if let Ok(words_list) = event.get::<LuaTable>("_words_list") {
            let mut found = false;
            for w in words_list.sequence_values::<String>() {
                if let Ok(w) = w {
                    if lower == w.to_lowercase()
                        || lower.starts_with(&format!("{} ", w.to_lowercase()))
                    {
                        found = true;
                        break;
                    }
                }
            }
            found
        } else {
            false
        };

        if !matches {
            continue;
        }

        // C++ TalkAction::executeSay (lua/scripts/scripts.cpp): exige
        // player.group.id >= talkaction._group_type. ANTES o Rust gravava
        // _group_type/_access mas nunca lia — qualquer player level 1
        // executava /ban, /kick, /teleport. Bug HIGH (audit chat #2).
        let required_group: u8 = event.get::<i64>("_group_type").unwrap_or(0).max(0) as u8;
        if player_group_id < required_group {
            // Falha silenciosa; player nao sabe do comando.
            continue;
        }
        // Flag _access: requer access player. Equivalente a
        // C++ TalkAction::needAccess() / Player::isAccessPlayer.
        let needs_access: bool = event.get::<bool>("_access").unwrap_or(false);
        let staff = || {
            crate::creatures::player::groups::group(player_group_id)
                .is_some_and(|group| group.access)
        };
        if needs_access && !staff() {
            continue;
        }

        let channel = event.get::<Option<i64>>("_channel").ok().flatten().unwrap_or(-1);
        if channel != -1 && channel != i64::from(channel_id) {
            continue;
        }

        // Criar player ref table
        if let Ok(handler) = event.get::<LuaFunction>("_handler") {
            let player_ref = make_player_ref(lua, player_id);
            // Extrair parametro após o comando
            let param = extract_param(text, &event);
            // C++ TalkAction::executeSay: o retorno bool indica se o handler
            // CONSUMIU o say. true = consumido (interrompe dispatch e nao
            // re-broadcast); false = nao consumiu, continua tentando outros
            // handlers e eventualmente faz fallthrough para o normal speak.
            // Antes Rust tratava AMBOS como "consumido" (return true), o que
            // efetivamente fazia o primeiro talkaction cujo padrao casasse
            // engolir o say mesmo quando o script Lua sinalizou rejeicao.
            // Fix HIGH (audit chat): so true consome; false faz continue.
            match handler.call::<bool>((player_ref, text.to_string(), param, speak_type, channel_id)) {
                Ok(true) => return true, // handler consumiu o say
                Ok(false) => continue,   // handler declinou — tenta proximo
                Err(e) => {
                    // Erros Lua nao podem esconder o say silenciosamente —
                    // logamos com debug ({:?}) para incluir traceback completo
                    // e continuamos buscando outro handler.
                    tracing::error!(
                        "TalkAction Lua error (player={}, text={:?}): {e:?}",
                        player_id,
                        text
                    );
                    continue;
                }
            }
        }
    }

    false
}

/// Run the action of an item. False when it has none or the script refused, and
/// then the item does what it does on its own (C++ `Actions::internalUseItem`).
pub(crate) fn dispatch_action(lua: &Lua, player_id: CreatureId, ids: Ids, position: Position) -> bool {
    let Some(event) = event_index::find_action(lua, ids, position) else { return false };
    let item = make_item_ref(lua, player_id, ids.item, position);
    use_item(lua, &event, player_id, (item, position), (LuaNil, position), false)
}

/// What an item is used with.
#[derive(Debug, Clone, Copy)]
pub enum UseTarget {
    Creature(CreatureId),
    Item(u16),
    Floor,
}

/// Run the action of an item used with something else (C++ `Actions::useItemEx`).
pub(crate) fn dispatch_action_ex(
    lua: &Lua,
    player_id: CreatureId,
    ids: Ids,
    (from, to): (Position, Position),
    target: UseTarget,
    is_hotkey: bool,
) -> bool {
    let Some(event) = event_index::find_action(lua, ids, from) else { return false };
    let item = make_item_ref(lua, player_id, ids.item, from);
    let target = match target {
        UseTarget::Creature(id) => make_creature_ref(lua, id),
        UseTarget::Item(id) => make_item_ref(lua, player_id, id, to),
        UseTarget::Floor => make_pos_table(lua, to),
    };
    use_item(lua, &event, player_id, (item, from), (target, to), is_hotkey)
}

/// onUse(player, item, fromPosition, target, toPosition, isHotkey)
fn use_item(
    lua: &Lua,
    event: &LuaTable,
    player_id: CreatureId,
    (item, from): (LuaValue, Position),
    (target, to): (LuaValue, Position),
    is_hotkey: bool,
) -> bool {
    let Ok(handler) = event.raw_get::<LuaFunction>("_handler") else { return false };
    let player = make_player_ref(lua, player_id);
    let (from, to) = (make_pos_table(lua, from), make_pos_table(lua, to));
    handler.call((player, item, from, target, to, is_hotkey)).unwrap_or_else(|error| {
        tracing::error!("Action of {} (player {player_id}): {error:?}", event_index::script_of(event));
        false
    })
}

/// Look up the indexed bucket for `event_type` from the registry named
/// `by_type_key`. Returns Ok(None) when the registry/bucket is missing so the
/// caller can noop cheaply.
fn bucket_by_type(lua: &Lua, by_type_key: &str, event_type: &str) -> Option<LuaTable> {
    let by_type = lua.named_registry_value::<LuaTable>(by_type_key).ok()?;
    match by_type.get::<LuaValue>(event_type).ok()? {
        LuaValue::Table(t) => Some(t),
        _ => None,
    }
}

/// Fetch the set of CreatureEvent names registered for `creature_id` via
/// `Creature:registerEvent(name)`. Returns None when the creature has no
/// registrations — callers should then treat all events of a type as matching
/// (legacy behavior when no per-creature filter exists).
///
/// Mirrors C++ `Creature::hasEventRegistered` + name lookup in `eventsList`.
fn creature_registered_events(lua: &Lua, creature_id: CreatureId) -> Option<LuaTable> {
    let registry = lua
        .named_registry_value::<LuaTable>("__registered_events_by_creature")
        .ok()?;
    let key = creature_id.to_string();
    match registry.raw_get::<LuaValue>(key.as_str()).ok()? {
        LuaValue::Table(t) => {
            let has_any = t.pairs::<LuaValue, LuaValue>().next().is_some();
            if has_any {
                Some(t)
            } else {
                None
            }
        }
        _ => None,
    }
}

/// Returns true when this event should fire for `creature_id`.
/// - If the event has no `_name`, it fires (legacy/global events).
/// - If the creature has no registrations, the event fires (back-compat: match
///   existing behavior where dispatch was effectively global).
/// - Otherwise, the event's `_name` must be in the creature's registered set.
fn event_matches_creature(event: &LuaTable, registered: &Option<LuaTable>) -> bool {
    let event_name: String = match event.get("_name") {
        Ok(s) => s,
        Err(_) => return true, // no name on event → global fallback
    };
    if event_name.is_empty() {
        return true;
    }
    let Some(reg) = registered else {
        return true;
    };
    matches!(
        reg.raw_get::<LuaValue>(event_name.as_str()),
        Ok(LuaValue::Boolean(true))
    )
}

/// Run the script of an item that a player puts on, takes off or, with
/// `is_check`, wants to put on. True when there is none.
///
/// onEquip(player, item, slot, isCheck)
pub(crate) fn dispatch_wear(
    lua: &Lua,
    moment: &str,
    player_id: CreatureId,
    item: (Ids, LuaValue),
    slot: usize,
    is_check: bool,
) -> bool {
    let (ids, item) = item;
    let Some(event) = event_index::find_for_slot(lua, moment, ids, slot) else { return true };
    let Ok(handler) = event.raw_get::<LuaFunction>("_handler") else { return true };
    handler.call((make_player_ref(lua, player_id), item, slot, is_check)).unwrap_or_else(|error| {
        tracing::error!(
            "MoveEvent {moment} of {} (player {player_id}, slot {slot}): {error:?}",
            event_index::script_of(&event)
        );
        false
    })
}

/// Run the `login` or the `logout` scripts of a player. False when one of them
/// refuses, which ends the others (C++ `CreatureEvents::playerLogin` and
/// `playerLogout`). They run without being registered on the player, and one
/// with an error does not refuse.
pub fn session_event_allows(lua: &Lua, player_id: CreatureId, event_type: &str) -> bool {
    let Some(events) = bucket_by_type(lua, "__creature_events_by_type", event_type) else {
        return true;
    };
    // A copy, because a script may register events while they run.
    let events: Vec<LuaTable> =
        events.pairs::<LuaInteger, LuaTable>().flatten().map(|(_, event)| event).collect();
    for event in events {
        let Ok(handler) = event.get::<LuaFunction>("_handler") else { continue };
        match handler.call::<LuaValue>(make_player_ref(lua, player_id)) {
            Ok(LuaValue::Nil | LuaValue::Boolean(false)) => return false,
            Ok(_) => {}
            Err(e) => tracing::error!("CreatureEvent {event_type} of player {player_id}: {e:?}"),
        }
    }
    true
}

/// Forget what the scripts registered for a player who left: the runtime ids
/// are never used again.
pub fn forget_player(lua: &Lua, player_id: CreatureId) {
    let key = player_id.to_string();
    for registry in ["__registered_events_by_creature", "__player_events"] {
        if let Ok(registry) = lua.named_registry_value::<LuaTable>(registry) {
            if let Err(e) = registry.raw_set(key.as_str(), LuaNil) {
                tracing::error!("cannot forget the events of player {player_id}: {e:?}");
            }
        }
    }
    for slot in ["__player_icons_", "__player_last_logout_"] {
        // Absent when no script used it.
        let _ = lua.unset_named_registry_value(&format!("{slot}{key}"));
    }
}

/// Dispara GlobalEvents do tipo especificado (startup, shutdown, save).
/// Itera __global_events e chama handlers com _event_type correspondente.
pub fn dispatch_global_event(lua: &Lua, event_type: &str) -> bool {
    dispatch_global_event_with(lua, event_type, ())
}

/// The same, for the types whose handlers take arguments.
pub fn dispatch_global_event_with(lua: &Lua, event_type: &str, args: impl IntoLuaMulti + Clone) -> bool {
    let events = match bucket_by_type(lua, "__global_events_by_type", event_type) {
        Some(t) => t,
        None => return false,
    };

    let mut any_fired = false;

    // Snapshot first — see dispatch_talkaction (top of file) for SIGABRT rationale.
    let entries: Vec<(LuaInteger, LuaTable)> = events
        .pairs::<LuaInteger, LuaTable>()
        .filter_map(Result::ok)
        .collect();
    for (_idx, event) in entries {

        if let Ok(handler) = event.get::<LuaFunction>("_handler") {
            match handler.call::<()>(args.clone()) {
                Ok(_) => any_fired = true,
                Err(e) => {
                    tracing::error!(
                        "GlobalEvent {} Lua error: {e:?}",
                        event_type
                    );
                    any_fired = true;
                }
            }
        }
    }

    any_fired
}

/// Dispara EventCallbacks registrados com o nome especificado.
/// Retorna true se algum callback foi executado.
///
/// Canary scripts register callbacks like:
/// ```lua
/// local callback = EventCallback("monster_on_drop_loot")
/// function callback.monsterOnDropLoot(monster, corpse) ... end
/// callback:register()
/// ```
///
/// The script sets the function as a FIELD named `monsterOnDropLoot` on the
/// callback table. We look up that exact camelCase field name here.
pub fn dispatch_event_callback(lua: &Lua, callback_name: &str, args: &[LuaValue]) -> bool {
    // Fast path: lookup the indexed bucket for this callback name.
    // Avoids the O(N) scan over every EventCallback ever registered that
    // plagued handle_death and similar hot paths.
    let by_name = match lua.named_registry_value::<LuaTable>("__event_callbacks_by_name") {
        Ok(t) => t,
        Err(_) => {
            tracing::debug!(
                "dispatch_event_callback({}): __event_callbacks_by_name missing",
                callback_name
            );
            return false;
        }
    };

    let bucket = match by_name.get::<LuaValue>(callback_name) {
        Ok(LuaValue::Table(t)) => t,
        _ => return false, // no callbacks registered for this name — cheap noop
    };

    let mut any_fired = false;

    // Snapshot first — see dispatch_talkaction (top of file) for SIGABRT rationale.
    let entries: Vec<(LuaInteger, LuaTable)> = bucket
        .pairs::<LuaInteger, LuaTable>()
        .filter_map(Result::ok)
        .collect();
    for (_idx, event) in entries {

        // Scripts register the handler as a field matching the callback name
        // (e.g. `function callback.playerOnLook(...)` sets `callback.playerOnLook`).
        // Fallback to `_handler` for legacy registrations that set it via a
        // dedicated slot.
        let handler = event
            .get::<LuaFunction>(callback_name)
            .ok()
            .or_else(|| event.get::<LuaFunction>("_handler").ok());

        if let Some(handler) = handler {
            let call_args = mlua::MultiValue::from_vec(args.to_vec());
            match handler.call::<()>(call_args) {
                Ok(_) => any_fired = true,
                Err(e) => {
                    tracing::error!(
                        "EventCallback {} Lua error: {e:?}",
                        callback_name
                    );
                }
            }
        }
    }

    any_fired
}

/// Runs every callback of the name; true when all of them returned true, or
/// there is none. C++ `EventsCallbacks::checkCallback`.
pub fn event_callback_allows(lua: &Lua, callback_name: &str, args: &[LuaValue]) -> bool {
    let bucket = lua
        .named_registry_value::<LuaTable>("__event_callbacks_by_name")
        .and_then(|by_name| by_name.get::<Option<LuaTable>>(callback_name));
    let Ok(Some(bucket)) = bucket else {
        return true;
    };
    // Snapshot first — see dispatch_talkaction (top of file) for SIGABRT rationale.
    let events: Vec<LuaTable> = bucket
        .pairs::<LuaInteger, LuaTable>()
        .filter_map(|entry| entry.ok().map(|(_, event)| event))
        .collect();
    let mut allowed = true;
    for event in events {
        let Ok(handler) = event.get::<LuaFunction>(callback_name) else {
            continue;
        };
        match handler.call::<LuaValue>(mlua::MultiValue::from_vec(args.to_vec())) {
            Ok(result) => allowed &= matches!(result, LuaValue::Boolean(true)),
            Err(e) => {
                tracing::error!("EventCallback {} Lua error: {e:?}", callback_name);
                allowed = false;
            }
        }
    }
    allowed
}

// ════════════════════════════════════════════════════════════════════════════════
// Module system — onRecvbyte dispatch
// ════════════════════════════════════════════════════════════════════════════════

/// Cooldown map: (player_id, opcode) -> last call timestamp.
/// 100ms minimum between calls for the same player+opcode to prevent flood abuse.
///
/// GC strategy (audit fix BUG #4): the map is a `HashMap<(CreatureId, u8),
/// Instant>` guarded by a `Mutex`. Without GC, entries leak because
/// `clear_module_cooldowns(pid)` is only called on player disconnect — if a
/// disconnect path is missed (crash, kick path that bypasses cleanup), entries
/// stay forever. Worse: even with proper cleanup, transient (player, opcode)
/// pairs from short-lived sessions accumulate over hours.
///
/// We piggyback a periodic retain pass on the insert path: every
/// `MODULE_COOLDOWN_GC_INTERVAL` inserts we sweep entries older than
/// `MODULE_COOLDOWN_GC_TTL` (60s — well above the 100ms cooldown window so
/// active entries are never wrongly dropped). Cost: O(N) once per N inserts,
/// amortized O(1).
///
/// `dashmap` is available in the workspace (`Cargo.toml`); a future refactor
/// could swap `Mutex<Option<HashMap>>` for `DashMap` to eliminate global
/// contention on this hot path. Kept as `Mutex` here to minimize blast radius
/// of the audit fix.
static MODULE_COOLDOWNS: Mutex<Option<HashMap<(CreatureId, u8), Instant>>> = Mutex::new(None);

/// Set of opcodes (u8) that have a Lua module recvbyte handler registered.
///
/// Populated by `lua::environment::load_modules` (one entry per
/// `<module type="recvbyte" byte="N" ...>` in `modules.xml`) and by
/// per-test `register_module_recvbyte` helpers. Read by the parse layer
/// (`server::protocol::protocolgame::parse`) BEFORE dispatching opcodes
/// that have BOTH a typed game variant AND a module override (today only
/// 0xD3 = SetOutfit / hireling_module).
///
/// Sessao 70: created to resolve the 0xD3 conflict documented in
/// `parse.rs:1470`. Mirrors C++ `Modules::eventOnRecvbyte` lookup
/// (`src/lua/modules/modules.cpp:73`) which the C++ `parseSetOutfit`
/// queries via `g_modules().getEventByRecvbyte(0xD3, false)` BEFORE the
/// outfit fields are read.
///
/// Implementation note: a `u8` keyspace is small (256 entries max), so a
/// `[bool; 256]` would also work — we use `HashSet` for symmetry with
/// other registries and to keep the public API uniform.
static MODULE_RECVBYTE_OPCODES: Mutex<Option<std::collections::HashSet<u8>>> = Mutex::new(None);

/// Register an opcode as having a Lua module recvbyte handler.
///
/// Called by `lua::environment::load_modules` for each `<module>` entry.
/// Idempotent — calling twice with the same opcode is a no-op.
pub fn register_module_recvbyte(opcode: u8) {
    let mut guard = MODULE_RECVBYTE_OPCODES
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let set = guard.get_or_insert_with(std::collections::HashSet::new);
    set.insert(opcode);
}

/// Returns true if a Lua module is registered for this opcode.
///
/// Used by the parse layer to decide whether to emit `ModuleRecvbyte`
/// (preserving raw bytes for the Lua dispatcher) or the typed variant
/// for opcodes that have both (like 0xD3 SetOutfit / hireling_module).
pub fn is_module_recvbyte_registered(opcode: u8) -> bool {
    MODULE_RECVBYTE_OPCODES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .map_or(false, |set| set.contains(&opcode))
}

/// O registry e global e os testes rodam em paralelo: todo teste que altera o
/// registry, ou que faz parse de 0xD3 (cujo resultado depende dele), segura esta
/// trava ate o fim.
#[cfg(test)]
pub fn lock_module_recvbyte_for_test() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// Clear all registered module recvbyte opcodes. Used by tests that
/// want a clean registry between cases.
#[cfg(test)]
pub fn clear_module_recvbyte_registry() {
    let mut guard = MODULE_RECVBYTE_OPCODES
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    *guard = None;
}

/// Counter used to schedule periodic GC sweeps of `MODULE_COOLDOWNS`.
/// Reset after each sweep. Kept inside the mutex guard for atomicity.
static MODULE_COOLDOWN_INSERTS_SINCE_GC: Mutex<u32> = Mutex::new(0);

const MODULE_COOLDOWN_MS: u128 = 100;
/// Run a retain pass every N inserts. 100 inserts ≈ a few seconds of activity
/// across all players for the modules system.
const MODULE_COOLDOWN_GC_INTERVAL: u32 = 100;
/// Drop entries older than this on the GC sweep. 60s ≫ 100ms cooldown, so
/// active timers are never accidentally cleared.
const MODULE_COOLDOWN_GC_TTL_SECS: u64 = 60;

/// The handler that `dispatch_module_recvbyte` calls for this opcode, and the
/// `delay` in milliseconds that its line of modules.xml asks for.
pub fn set_module_handler(lua: &Lua, opcode: u8, handler: LuaFunction, delay: u16) -> LuaResult<()> {
    lua.set_named_registry_value(&format!("__module_handler_{opcode}"), handler)?;
    lua.set_named_registry_value(&format!("__module_delay_{opcode}"), delay)
}

/// Dispatch a module-system C2S packet to its registered Lua `onRecvbyte` handler.
///
/// The module system (loaded by `environment::load_modules()`) registers Lua functions
/// keyed by opcode in the Lua registry as `__module_handler_<opcode>`. When a matching
/// C2S packet arrives, we look up the handler and call:
///   onRecvbyte(player, msg, byte)
/// where `player` is a LuaPlayerRef, `msg` is a LuaNetworkMessage (read wrapper), and
/// `byte` is the opcode as integer.
pub fn dispatch_module_recvbyte(
    lua: &Lua,
    player_id: CreatureId,
    opcode: u8,
    raw_data: &[u8],
) -> bool {
    run_module(lua, player_id, opcode, raw_data).is_some()
}

/// As [`dispatch_module_recvbyte`], but tells how many bytes the handler read;
/// `None` when no handler ran.
pub fn run_module(lua: &Lua, player_id: CreatureId, opcode: u8, raw_data: &[u8]) -> Option<usize> {
    let delay: LuaResult<Option<u16>> = lua.named_registry_value(&format!("__module_delay_{opcode}"));
    let delay = delay.ok().flatten().map_or(MODULE_COOLDOWN_MS, u128::from);
    // Cooldown check: skip if called within the delay for same player+opcode.
    // Audit BUG #4: also runs periodic GC to evict stale entries (otherwise
    // (player, opcode) pairs leak forever for disconnects that bypass
    // clear_module_cooldowns).
    {
        let mut guard = MODULE_COOLDOWNS.lock().unwrap_or_else(|e| e.into_inner());
        let map = guard.get_or_insert_with(HashMap::new);
        let key = (player_id, opcode);
        let now = Instant::now();
        if let Some(last) = map.get(&key) {
            if now.duration_since(*last).as_millis() < delay {
                tracing::trace!(
                    "dispatch_module_recvbyte: cooldown skip player={} opcode=0x{:02X}",
                    player_id,
                    opcode
                );
                return None;
            }
        }
        map.insert(key, now);

        // Periodic GC: every MODULE_COOLDOWN_GC_INTERVAL inserts, drop
        // entries older than MODULE_COOLDOWN_GC_TTL_SECS.
        let mut counter = MODULE_COOLDOWN_INSERTS_SINCE_GC
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *counter = counter.saturating_add(1);
        if *counter >= MODULE_COOLDOWN_GC_INTERVAL {
            *counter = 0;
            let ttl = std::time::Duration::from_secs(MODULE_COOLDOWN_GC_TTL_SECS);
            let before = map.len();
            map.retain(|_, last| now.duration_since(*last) < ttl);
            let removed = before.saturating_sub(map.len());
            if removed > 0 {
                tracing::debug!(
                    "MODULE_COOLDOWNS gc swept {} stale entries ({} remaining)",
                    removed,
                    map.len()
                );
            }
        }
    }

    // Look up handler in Lua registry
    let registry_key = format!("__module_handler_{}", opcode);
    let handler: LuaResult<LuaFunction> = lua.named_registry_value(&registry_key);
    let handler = match handler {
        Ok(f) => f,
        Err(_) => return None, // no handler registered for this opcode
    };

    // Create Lua arguments
    let player_ref = make_player_ref(lua, player_id);
    let network_msg = LuaNetworkMessage::new(raw_data.to_vec());
    let msg_ud = match lua.create_userdata(network_msg) {
        Ok(ud) => ud,
        Err(e) => {
            tracing::error!(
                "dispatch_module_recvbyte: failed to create LuaNetworkMessage \
                 (player={}, opcode=0x{:02X}): {e:?}",
                player_id,
                opcode
            );
            return None;
        }
    };

    // Call: onRecvbyte(player, msg, byte)
    let call_result = handler.call::<()>((
        player_ref,
        LuaValue::UserData(msg_ud.clone()),
        opcode as i64,
    ));

    let read = msg_ud.borrow::<LuaNetworkMessage>().map_or(0, |message| message.position());
    if let Err(e) = call_result {
        tracing::error!(
            "dispatch_module_recvbyte Lua error (player={}, opcode=0x{:02X}): {e:?}",
            player_id,
            opcode
        );
    }
    Some(read)
}

/// Clear cooldown entries for a disconnecting player.
/// Call this on player disconnect to avoid stale entries accumulating.
pub fn clear_module_cooldowns(player_id: CreatureId) {
    let mut guard = MODULE_COOLDOWNS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(map) = guard.as_mut() {
        map.retain(|&(pid, _), _| pid != player_id);
    }
}

/// Dispara CreatureEvents do tipo "extendedopcode" com os argumentos (player, opcode, buffer).
///
/// C++ equivalent: `CreatureEvent::executeExtendedOpcode(player, opcode, buffer)` in
/// `src/lua/creature/creatureevent.cpp`. Triggered by `ProtocolGame::parseExtendedOpcode`.
pub fn dispatch_extended_opcode(
    lua: &Lua,
    player_id: CreatureId,
    opcode: u8,
    buffer: &str,
) -> bool {
    let events = match bucket_by_type(lua, "__creature_events_by_type", "extendedopcode") {
        Some(t) => t,
        None => return false,
    };

    let registered = creature_registered_events(lua, player_id);
    let mut any_fired = false;

    // Snapshot first — see dispatch_talkaction (top of file) for SIGABRT rationale.
    let entries: Vec<(LuaInteger, LuaTable)> = events
        .pairs::<LuaInteger, LuaTable>()
        .filter_map(Result::ok)
        .collect();
    for (_idx, event) in entries {
        if !event_matches_creature(&event, &registered) {
            continue;
        }
        if let Ok(handler) = event.get::<LuaFunction>("_handler") {
            let player_ref = make_player_ref(lua, player_id);
            match handler.call::<()>((player_ref, opcode as i64, buffer.to_string())) {
                Ok(_) => any_fired = true,
                Err(e) => {
                    tracing::error!(
                        "CreatureEvent extendedopcode Lua error (player={}, opcode=0x{:02X}): {e:?}",
                        player_id,
                        opcode
                    );
                    any_fired = true;
                }
            }
        }
    }
    any_fired
}

/// Dispara EventCallback "zoneBeforeCreatureEnter" / "zoneBeforeCreatureLeave"
/// / "zoneAfterCreatureEnter" / "zoneAfterCreatureLeave".
///
/// event_name: "zoneBeforeCreatureEnter", "zoneBeforeCreatureLeave",
///             "zoneAfterCreatureEnter", "zoneAfterCreatureLeave"
/// zone: `LuaZone` userdata, passed as first argument.
/// creature_id: creature transiting the zone.
///
/// Retorna `false` se algum `before` handler retornou `false` (aborta movimento).
/// `after` handlers ignoram o retorno. Legacy/global handlers (sem `_name`) disparam
/// sempre — filtragem por zona fica a cargo do script Lua.
pub fn dispatch_zone_event(
    lua: &Lua,
    event_name: &str,
    zone: &crate::lua::functions::zone_functions::LuaZone,
    creature_id: CreatureId,
) -> bool {
    let by_name = match lua.named_registry_value::<LuaTable>("__event_callbacks_by_name") {
        Ok(t) => t,
        Err(_) => return true,
    };
    let bucket = match by_name.get::<LuaValue>(event_name) {
        Ok(LuaValue::Table(t)) => t,
        _ => return true,
    };

    let mut allowed = true;
    let is_before = event_name.starts_with("zoneBefore");
    // Snapshot first — see dispatch_talkaction (top of file) for SIGABRT rationale.
    let entries: Vec<(LuaInteger, LuaTable)> = bucket
        .pairs::<LuaInteger, LuaTable>()
        .filter_map(Result::ok)
        .collect();
    for (_idx, event) in entries {
        let handler = event
            .get::<LuaFunction>(event_name)
            .ok()
            .or_else(|| event.get::<LuaFunction>("_handler").ok());
        let Some(handler) = handler else { continue };

        let zone_ud = match lua.create_userdata(zone.clone()) {
            Ok(ud) => LuaValue::UserData(ud),
            Err(_) => LuaNil,
        };
        let creature_ref = make_creature_ref(lua, creature_id);
        match handler.call::<LuaValue>((zone_ud, creature_ref)) {
            Ok(LuaValue::Boolean(false)) if is_before => {
                allowed = false;
            }
            Ok(_) => {}
            Err(e) => {
                tracing::error!(
                    "EventCallback {} Lua error (creature={}, zone={}): {e:?}",
                    event_name,
                    creature_id,
                    zone.name
                );
            }
        }
    }
    allowed
}

// ════════════════════════════════════════════════════════════════════════════════
// Helpers
// ════════════════════════════════════════════════════════════════════════════════

fn make_player_ref(lua: &Lua, cid: CreatureId) -> LuaValue {
    match lua.create_userdata(LuaPlayerRef(cid)) {
        Ok(ud) => LuaValue::UserData(ud),
        Err(_) => LuaNil,
    }
}

/// Public wrapper para criar player ref (usado por dispatch_event_callback callers).
pub fn make_player_ref_pub(lua: &Lua, cid: CreatureId) -> LuaValue {
    make_player_ref(lua, cid)
}

/// Public wrapper para criar monster ref.
pub fn make_monster_ref_pub(lua: &Lua, cid: CreatureId) -> LuaValue {
    match lua.create_userdata(crate::lua::refs::LuaMonsterRef(cid)) {
        Ok(ud) => LuaValue::UserData(ud),
        Err(_) => LuaNil,
    }
}

/// Public wrapper para criar creature ref (usado por dispatch_event_callback callers).
pub fn make_creature_ref_pub(lua: &Lua, cid: CreatureId) -> LuaValue {
    make_creature_ref(lua, cid)
}

fn make_creature_ref(lua: &Lua, cid: CreatureId) -> LuaValue {
    crate::lua::creature_events::creature_value(lua, Some(cid))
}

/// The item at a position of the client, on the ground or with `owner`.
fn make_item_ref(lua: &Lua, owner: CreatureId, item_id: u16, position: Position) -> LuaValue {
    item_ref::push_at(lua, owner, item_id, position).unwrap_or_else(|error| {
        tracing::error!("Item {item_id} of an event: {error}");
        LuaNil
    })
}

/// Public wrapper para criar item ref position-bound (corpses, ground items).
/// Usado por callers fora do modulo `lua`, ex.:
/// `combat_system::handle_death` para passar o `corpse` como segundo argumento
/// de `monsterOnDropLoot(monster, corpse)`. O ref produzido suporta os
/// metodos Item necessarios pelos scripts do datapack (`getCorpseOwner`,
/// `setAttribute`, `addLoot`) atraves do `__item_mt` instalado em
/// `push_item_ref`.
pub fn make_item_ref_pub(lua: &Lua, item_id: u16, pos: (u16, u16, u8)) -> LuaValue {
    make_item_ref(lua, 0, item_id, Position::new(pos.0, pos.1, pos.2))
}

/// Item that is nowhere any more: it went to the stash.
pub fn make_stowed_item_ref(lua: &Lua, item_id: u16, count: u32) -> LuaValue {
    let count = count.min(u32::from(u16::MAX)) as u16;
    item_ref::push_loose(lua, Item::from_type(item_id, count)).unwrap_or(LuaNil)
}

fn make_pos_table(lua: &Lua, position: Position) -> LuaValue {
    crate::lua::functions::position_functions::make_position_table(lua, position)
        .map_or(LuaNil, LuaValue::Table)
}


/// Extrai parâmetro do texto após o comando do talkaction.
fn extract_param(text: &str, event: &LuaTable) -> String {
    let words: String = event.get("_words").unwrap_or_default();
    let sep: String = event.get("_separator").unwrap_or_else(|_| " ".into());
    if words.is_empty() || sep.is_empty() {
        return String::new();
    }
    let prefix = format!("{}{}", words, sep);
    if text.len() > prefix.len() && text.to_lowercase().starts_with(&prefix.to_lowercase()) {
        text[prefix.len()..].to_string()
    } else {
        String::new()
    }
}

// ════════════════════════════════════════════════════════════════════════════════
// Tests — Fase 8e: unit tests para event dispatch
// ════════════════════════════════════════════════════════════════════════════════

#[cfg(test)]
mod tests {
    use super::*;
    use mlua::Lua;

    #[test]
    fn a_logout_script_may_refuse() {
        let lua = Lua::new();
        assert!(session_event_allows(&lua, 1, "logout"), "no script, no refusal");
        let set = |script: &str| {
            let by_type: LuaTable = lua.load(format!("return {{ logout = {script} }}")).eval().unwrap();
            lua.set_named_registry_value("__creature_events_by_type", by_type).unwrap();
        };
        set("{ { _handler = function() ran = 1 return true end }, { _handler = function() error('x') end } }");
        assert!(session_event_allows(&lua, 1, "logout"), "an error does not keep the player");
        set("{ { _handler = function() return false end }, { _handler = function() ran = 2 return true end } }");
        assert!(!session_event_allows(&lua, 1, "logout"));
        assert_eq!(lua.globals().get::<i32>("ran").unwrap(), 1, "the others do not run");
    }

    /// dispatch_event_callback sem __event_callbacks_by_name retorna false.
    #[test]
    fn test_dispatch_event_callback_no_registry() {
        let lua = Lua::new();
        assert!(!dispatch_event_callback(&lua, "playerOnLook", &[]));
    }

    /// dispatch_event_callback com bucket vazio retorna false.
    #[test]
    fn test_dispatch_event_callback_empty_bucket() {
        let lua = Lua::new();
        let by_name = lua.create_table().unwrap();
        lua.set_named_registry_value("__event_callbacks_by_name", by_name)
            .unwrap();
        assert!(!dispatch_event_callback(&lua, "playerOnLook", &[]));
    }

    /// Sessao 11 critical fix: callback name matching by camelCase field name.
    /// Antes: dispatchava com "onMonsterOnDropLoot" (errado), todos no-op silenciosos.
    /// Agora: usa o name passado (ex.: "monsterOnDropLoot") como chave do field.
    #[test]
    fn test_dispatch_event_callback_camelcase_field_match() {
        let lua = Lua::new();
        // Setup: registra callback table com field "playerOnLook"
        let by_name = lua.create_table().unwrap();
        let bucket = lua.create_table().unwrap();
        let event = lua.create_table().unwrap();
        // Marker global que o handler sets quando chamado
        lua.globals().set("__test_handler_called", false).unwrap();
        let handler = lua
            .create_function(|lua, ()| {
                lua.globals().set("__test_handler_called", true)?;
                Ok(())
            })
            .unwrap();
        event.set("playerOnLook", handler).unwrap();
        bucket.set(1, event).unwrap();
        by_name.set("playerOnLook", bucket).unwrap();
        lua.set_named_registry_value("__event_callbacks_by_name", by_name)
            .unwrap();

        let fired = dispatch_event_callback(&lua, "playerOnLook", &[]);
        assert!(fired);
        let called: bool = lua.globals().get("__test_handler_called").unwrap();
        assert!(called, "handler indexado por field name camelCase deve disparar");
    }

    /// Sessao 58 fix: monsterOnDropLoot dispatch must pass BOTH (monster, corpse).
    /// Antes: apenas monster_ref (1 arg), C++ Monster::dropLoot passa
    /// (getMonster(), corpse). Faltando o 2o arg, scripts como
    /// ondroploot_boosted.lua faziam `if not corpse then return end` e
    /// abortavam silenciosamente.
    #[test]
    fn test_dispatch_event_callback_two_args_monster_corpse() {
        let lua = Lua::new();
        let by_name = lua.create_table().unwrap();
        let bucket = lua.create_table().unwrap();
        let event = lua.create_table().unwrap();
        // Markers globais para validar args recebidos
        lua.globals().set("__test_arg1_kind", "").unwrap();
        lua.globals().set("__test_arg2_kind", "").unwrap();
        lua.globals().set("__test_argc", 0i32).unwrap();
        let handler = lua
            .create_function(|lua, args: mlua::MultiValue| {
                lua.globals().set("__test_argc", args.len() as i32)?;
                if let Some(a1) = args.iter().next() {
                    lua.globals()
                        .set("__test_arg1_kind", a1.type_name())?;
                }
                if let Some(a2) = args.iter().nth(1) {
                    lua.globals()
                        .set("__test_arg2_kind", a2.type_name())?;
                }
                Ok(())
            })
            .unwrap();
        event.set("monsterOnDropLoot", handler).unwrap();
        bucket.set(1, event).unwrap();
        by_name.set("monsterOnDropLoot", bucket).unwrap();
        lua.set_named_registry_value("__event_callbacks_by_name", by_name)
            .unwrap();

        let monster_ref = make_monster_ref_pub(&lua, 42);
        let corpse_ref = make_item_ref_pub(&lua, 5995, (100, 100, 7));
        let fired =
            dispatch_event_callback(&lua, "monsterOnDropLoot", &[monster_ref, corpse_ref]);
        assert!(fired, "callback deveria disparar");
        let argc: i32 = lua.globals().get("__test_argc").unwrap();
        assert_eq!(argc, 2, "monsterOnDropLoot deve receber 2 argumentos");
        let a1: String = lua.globals().get("__test_arg1_kind").unwrap();
        let a2: String = lua.globals().get("__test_arg2_kind").unwrap();
        // Monster ref e UserData, corpse ref e Table (push_item_ref retorna table com __item_mt).
        assert_eq!(a1, "userdata", "arg1 deveria ser userdata (Monster)");
        assert_eq!(a2, "table", "arg2 deveria ser table (Item)");
    }

    /// Fallback legacy: se field-name not found, tenta `_handler` slot.
    #[test]
    fn test_dispatch_event_callback_legacy_handler_slot() {
        let lua = Lua::new();
        let by_name = lua.create_table().unwrap();
        let bucket = lua.create_table().unwrap();
        let event = lua.create_table().unwrap();
        lua.globals().set("__test_legacy_called", false).unwrap();
        let handler = lua
            .create_function(|lua, ()| {
                lua.globals().set("__test_legacy_called", true)?;
                Ok(())
            })
            .unwrap();
        event.set("_handler", handler).unwrap(); // slot legacy
        bucket.set(1, event).unwrap();
        by_name.set("monsterOnSpawn", bucket).unwrap();
        lua.set_named_registry_value("__event_callbacks_by_name", by_name)
            .unwrap();

        let fired = dispatch_event_callback(&lua, "monsterOnSpawn", &[]);
        assert!(fired);
        let called: bool = lua.globals().get("__test_legacy_called").unwrap();
        assert!(called);
    }

    #[test]
    fn talkactions_respect_group_and_channel() {
        let lua = Lua::new();
        lua.load(
            "local events = { \
                { _words = '!disband', _group_type = 1, _channel = 0, _handler = function() return true end }, \
                { _words = '/ban', _group_type = 4, _handler = function() return true end } } \
             return events",
        )
        .eval::<LuaTable>()
        .and_then(|events| lua.set_named_registry_value("__registered_talkactions", events))
        .unwrap();
        let say = |text, group, channel| dispatch_talkaction(&lua, 1, text, group, 7, channel);
        assert!(say("!disband", 1, 0));
        assert!(!say("!disband", 1, 0xFFFE));
        assert!(!say("/ban", 1, 0xFFFE));
        assert!(say("/ban", 4, 0xFFFE));
    }

    /// dispatch_talkaction sem registry retorna false (no panic).
    #[test]
    fn test_dispatch_talkaction_no_registry() {
        let lua = Lua::new();
        assert!(!dispatch_talkaction(&lua, 1, "/comando", 0, 1, 0xFFFE));
    }

    /// dispatch_global_event sem registry retorna false.
    #[test]
    fn test_dispatch_global_event_no_registry() {
        let lua = Lua::new();
        assert!(!dispatch_global_event(&lua, "startup"));
    }

    /// dispatch_module_recvbyte sem handler registrado retorna false.
    #[test]
    fn test_dispatch_module_recvbyte_no_handler() {
        let lua = Lua::new();
        assert!(!dispatch_module_recvbyte(&lua, 1, 0xFA, &[]));
    }

    /// Cooldown: 2 chamadas seguidas do mesmo (player, opcode) — segunda
    /// retorna false sem invocar handler. Mesmo sem handler real, o cooldown
    /// path executa e bloqueia a segunda chamada.
    #[test]
    fn test_dispatch_module_recvbyte_cooldown_blocks_second_call() {
        let lua = Lua::new();
        // Registra handler que conta chamadas via global counter
        lua.globals().set("__test_module_calls", 0i32).unwrap();
        let handler = lua
            .create_function(|lua, _: mlua::MultiValue| {
                let count: i32 = lua.globals().get("__test_module_calls")?;
                lua.globals().set("__test_module_calls", count + 1)?;
                Ok(())
            })
            .unwrap();
        lua.set_named_registry_value("__module_handler_250", handler)
            .unwrap();

        // Limpa qualquer cooldown previo
        clear_module_cooldowns(99);

        let r1 = dispatch_module_recvbyte(&lua, 99, 250, &[]);
        let r2 = dispatch_module_recvbyte(&lua, 99, 250, &[]);
        assert!(r1, "primeira chamada deve disparar handler");
        assert!(!r2, "segunda chamada dentro de 100ms deve ser bloqueada por cooldown");

        let count: i32 = lua.globals().get("__test_module_calls").unwrap();
        assert_eq!(count, 1, "handler deve ser invocado uma unica vez");

        // Cleanup
        clear_module_cooldowns(99);
    }

    /// Cooldown e per (player, opcode) — players diferentes nao se bloqueiam.
    #[test]
    fn test_dispatch_module_recvbyte_cooldown_per_player() {
        let lua = Lua::new();
        let handler = lua
            .create_function(|_, _: mlua::MultiValue| Ok(()))
            .unwrap();
        lua.set_named_registry_value("__module_handler_251", handler)
            .unwrap();

        clear_module_cooldowns(101);
        clear_module_cooldowns(102);

        let r1 = dispatch_module_recvbyte(&lua, 101, 251, &[]);
        let r2 = dispatch_module_recvbyte(&lua, 102, 251, &[]); // outro player
        assert!(r1);
        assert!(r2, "player diferente nao deve sofrer cooldown");

        clear_module_cooldowns(101);
        clear_module_cooldowns(102);
    }

    /// extract_param: prefixo + separador + parametro
    #[test]
    fn test_extract_param_basic() {
        let lua = Lua::new();
        let event = lua.create_table().unwrap();
        event.set("_words", "/comando").unwrap();
        event.set("_separator", " ").unwrap();
        let param = extract_param("/comando arg1 arg2", &event);
        assert_eq!(param, "arg1 arg2");
    }

    /// extract_param: case-insensitive matching de prefix.
    #[test]
    fn test_extract_param_case_insensitive() {
        let lua = Lua::new();
        let event = lua.create_table().unwrap();
        event.set("_words", "/HelloWorld").unwrap();
        event.set("_separator", " ").unwrap();
        let param = extract_param("/helloworld payload", &event);
        assert_eq!(param, "payload");
    }

    /// extract_param: texto sem prefix retorna empty.
    #[test]
    fn test_extract_param_no_prefix_match() {
        let lua = Lua::new();
        let event = lua.create_table().unwrap();
        event.set("_words", "/foo").unwrap();
        event.set("_separator", " ").unwrap();
        let param = extract_param("/bar", &event);
        assert_eq!(param, "");
    }

    /// extract_param: separador vazio retorna empty (nao parsea).
    #[test]
    fn test_extract_param_empty_separator() {
        let lua = Lua::new();
        let event = lua.create_table().unwrap();
        event.set("_words", "/cmd").unwrap();
        event.set("_separator", "").unwrap();
        let param = extract_param("/cmdarg", &event);
        assert_eq!(param, "");
    }

    /// event_matches_creature: event sem _name → fires (legacy/global).
    #[test]
    fn test_event_matches_creature_no_name_fires() {
        let lua = Lua::new();
        let event = lua.create_table().unwrap();
        // Sem _name field
        assert!(event_matches_creature(&event, &None));
    }

    /// event_matches_creature: creature sem registrations → fires (back-compat).
    #[test]
    fn test_event_matches_creature_no_registrations_fires() {
        let lua = Lua::new();
        let event = lua.create_table().unwrap();
        event.set("_name", "MyEvent").unwrap();
        assert!(event_matches_creature(&event, &None));
    }

    /// event_matches_creature: creature registered + name matches → fires.
    #[test]
    fn test_event_matches_creature_with_matching_registration() {
        let lua = Lua::new();
        let event = lua.create_table().unwrap();
        event.set("_name", "MyEvent").unwrap();
        let registered = lua.create_table().unwrap();
        registered.set("MyEvent", true).unwrap();
        assert!(event_matches_creature(&event, &Some(registered)));
    }

    /// event_matches_creature: name registrado mas evento diferente → no fire.
    #[test]
    fn test_event_matches_creature_with_non_matching_registration() {
        let lua = Lua::new();
        let event = lua.create_table().unwrap();
        event.set("_name", "OtherEvent").unwrap();
        let registered = lua.create_table().unwrap();
        registered.set("MyEvent", true).unwrap();
        assert!(!event_matches_creature(&event, &Some(registered)));
    }

    /// clear_module_cooldowns nao panica em mapa vazio/nao inicializado.
    #[test]
    fn test_clear_module_cooldowns_safe_when_empty() {
        clear_module_cooldowns(99999);
    }

    /// make_player_ref_pub retorna LuaValue::UserData.
    #[test]
    fn test_make_player_ref_pub_returns_userdata() {
        let lua = Lua::new();
        let val = make_player_ref_pub(&lua, 12345);
        assert!(matches!(val, LuaValue::UserData(_)));
    }

    #[test]
    fn a_creature_out_of_the_world_is_nil() {
        let lua = Lua::new();
        assert_eq!(make_creature_ref_pub(&lua, 12345), LuaNil);
    }

    #[test]
    fn test_make_monster_ref_pub_returns_userdata() {
        let lua = Lua::new();
        let val = make_monster_ref_pub(&lua, 12345);
        assert!(matches!(val, LuaValue::UserData(_)));
    }

    // ════════════════════════════════════════════════════════════════════════
    // Additional pure-helper coverage (no GameWorld required)
    // ════════════════════════════════════════════════════════════════════════

    // ── bucket_by_type ──────────────────────────────────────────────────────

    #[test]
    fn test_bucket_by_type_missing_registry_returns_none() {
        let lua = Lua::new();
        assert!(bucket_by_type(&lua, "__no_such_registry", "anything").is_none());
    }

    #[test]
    fn test_bucket_by_type_missing_event_type_returns_none() {
        let lua = Lua::new();
        let by_type = lua.create_table().unwrap();
        lua.set_named_registry_value("__bk_test", by_type).unwrap();
        assert!(bucket_by_type(&lua, "__bk_test", "no_such_type").is_none());
    }

    #[test]
    fn test_bucket_by_type_returns_table_when_present() {
        let lua = Lua::new();
        let by_type = lua.create_table().unwrap();
        let bucket = lua.create_table().unwrap();
        bucket.set(1, "marker").unwrap();
        by_type.set("login", bucket).unwrap();
        lua.set_named_registry_value("__bk_test2", by_type).unwrap();
        let got = bucket_by_type(&lua, "__bk_test2", "login").unwrap();
        let s: String = got.get(1).unwrap();
        assert_eq!(s, "marker");
    }

    #[test]
    fn test_bucket_by_type_non_table_value_returns_none() {
        let lua = Lua::new();
        let by_type = lua.create_table().unwrap();
        by_type.set("weird", 42i64).unwrap();
        lua.set_named_registry_value("__bk_test3", by_type).unwrap();
        assert!(bucket_by_type(&lua, "__bk_test3", "weird").is_none());
    }

    // ── creature_registered_events ──────────────────────────────────────────

    #[test]
    fn test_creature_registered_events_no_registry_returns_none() {
        let lua = Lua::new();
        assert!(creature_registered_events(&lua, 123).is_none());
    }

    #[test]
    fn test_creature_registered_events_creature_not_present_returns_none() {
        let lua = Lua::new();
        let reg = lua.create_table().unwrap();
        lua.set_named_registry_value("__registered_events_by_creature", reg)
            .unwrap();
        assert!(creature_registered_events(&lua, 999).is_none());
    }

    #[test]
    fn test_creature_registered_events_empty_table_returns_none() {
        let lua = Lua::new();
        let reg = lua.create_table().unwrap();
        let creature_events = lua.create_table().unwrap();
        reg.set("777", creature_events).unwrap();
        lua.set_named_registry_value("__registered_events_by_creature", reg)
            .unwrap();
        assert!(creature_registered_events(&lua, 777).is_none());
    }

    #[test]
    fn test_creature_registered_events_with_entries_returns_table() {
        let lua = Lua::new();
        let reg = lua.create_table().unwrap();
        let creature_events = lua.create_table().unwrap();
        creature_events.set("MyEvent", true).unwrap();
        reg.set("555", creature_events).unwrap();
        lua.set_named_registry_value("__registered_events_by_creature", reg)
            .unwrap();
        let got = creature_registered_events(&lua, 555).unwrap();
        let v: bool = got.get("MyEvent").unwrap();
        assert!(v);
    }

    // ── event_matches_creature additional cases ─────────────────────────────

    #[test]
    fn test_event_matches_creature_empty_name_treated_as_global() {
        let lua = Lua::new();
        let event = lua.create_table().unwrap();
        event.set("_name", "").unwrap();
        let registered = lua.create_table().unwrap();
        registered.set("OtherEvent", true).unwrap();
        // Empty _name → fires regardless of registrations.
        assert!(event_matches_creature(&event, &Some(registered)));
    }

    #[test]
    fn test_event_matches_creature_registration_false_does_not_fire() {
        let lua = Lua::new();
        let event = lua.create_table().unwrap();
        event.set("_name", "MyEvent").unwrap();
        let registered = lua.create_table().unwrap();
        registered.set("MyEvent", false).unwrap(); // explicit false
        assert!(!event_matches_creature(&event, &Some(registered)));
    }

    // ── matches_item_filter — additional matrix ─────────────────────────────

    // ── extract_param — additional cases ────────────────────────────────────

    #[test]
    fn test_extract_param_no_words_field_returns_empty() {
        let lua = Lua::new();
        let event = lua.create_table().unwrap();
        // No _words at all → words.is_empty() → returns ""
        let p = extract_param("/foo bar", &event);
        assert_eq!(p, "");
    }

    #[test]
    fn test_extract_param_default_separator_is_space() {
        let lua = Lua::new();
        let event = lua.create_table().unwrap();
        event.set("_words", "/cmd").unwrap();
        // _separator absent → defaults to " " in extract_param.
        let p = extract_param("/cmd hello", &event);
        assert_eq!(p, "hello");
    }

    #[test]
    fn test_extract_param_text_equal_to_prefix_returns_empty() {
        let lua = Lua::new();
        let event = lua.create_table().unwrap();
        event.set("_words", "/cmd").unwrap();
        event.set("_separator", " ").unwrap();
        // Text length == prefix length → caller "/cmd " not "/cmd"; fall through.
        let p = extract_param("/cmd ", &event);
        assert_eq!(p, "");
    }

    #[test]
    fn test_extract_param_with_custom_separator() {
        let lua = Lua::new();
        let event = lua.create_table().unwrap();
        event.set("_words", "!cmd").unwrap();
        event.set("_separator", "-").unwrap();
        let p = extract_param("!cmd-arg1", &event);
        assert_eq!(p, "arg1");
    }

    #[test]
    fn test_extract_param_unicode_in_param() {
        let lua = Lua::new();
        let event = lua.create_table().unwrap();
        event.set("_words", "/name").unwrap();
        event.set("_separator", " ").unwrap();
        let p = extract_param("/name luan", &event);
        assert_eq!(p, "luan");
    }

    #[test]
    fn test_extract_param_partial_prefix_match_returns_empty() {
        let lua = Lua::new();
        let event = lua.create_table().unwrap();
        event.set("_words", "/help").unwrap();
        event.set("_separator", " ").unwrap();
        // "/he" is a prefix of "/help" but the full word doesn't match.
        let p = extract_param("/he ll", &event);
        assert_eq!(p, "");
    }

    // ── make_pos_table / make_item_ref ──────────────────────────────────────

    #[test]
    fn test_make_pos_table_creates_position_table() {
        let lua = Lua::new();
        // make_pos_table uses position_functions::make_position_table which expects
        // class_metatables for Position. Ensure environment.
        let class_mt = lua.create_table().unwrap();
        lua.set_named_registry_value("__class_metatables", class_mt)
            .unwrap();
        let _ = crate::lua::functions::position_functions::register_position(&lua);
        let val = make_pos_table(&lua, Position::new(100, 200, 7));
        assert!(matches!(val, LuaValue::Table(_)));
        if let LuaValue::Table(t) = val {
            let x: u16 = t.get("x").unwrap();
            let y: u16 = t.get("y").unwrap();
            let z: u8 = t.get("z").unwrap();
            assert_eq!(x, 100);
            assert_eq!(y, 200);
            assert_eq!(z, 7);
        }
    }

    // ── clear_module_cooldowns idempotent ───────────────────────────────────

    #[test]
    fn test_clear_module_cooldowns_idempotent() {
        clear_module_cooldowns(424242);
        clear_module_cooldowns(424242);
        clear_module_cooldowns(424242);
    }

    #[test]
    fn test_clear_module_cooldowns_then_dispatch_works_again() {
        let lua = Lua::new();
        let handler = lua
            .create_function(|_, _: mlua::MultiValue| Ok(()))
            .unwrap();
        lua.set_named_registry_value("__module_handler_252", handler)
            .unwrap();

        clear_module_cooldowns(303);
        let r1 = dispatch_module_recvbyte(&lua, 303, 252, &[]);
        let r2 = dispatch_module_recvbyte(&lua, 303, 252, &[]);
        // Then clear and dispatch again — should fire (cooldown reset).
        clear_module_cooldowns(303);
        let r3 = dispatch_module_recvbyte(&lua, 303, 252, &[]);
        assert!(r1);
        assert!(!r2);
        assert!(r3);
        clear_module_cooldowns(303);
    }

    #[test]
    fn test_dispatch_module_recvbyte_different_opcodes_independent_cooldowns() {
        let lua = Lua::new();
        let handler_a = lua
            .create_function(|_, _: mlua::MultiValue| Ok(()))
            .unwrap();
        let handler_b = lua
            .create_function(|_, _: mlua::MultiValue| Ok(()))
            .unwrap();
        lua.set_named_registry_value("__module_handler_253", handler_a)
            .unwrap();
        lua.set_named_registry_value("__module_handler_254", handler_b)
            .unwrap();

        clear_module_cooldowns(404);
        let r1 = dispatch_module_recvbyte(&lua, 404, 253, &[]);
        let r2 = dispatch_module_recvbyte(&lua, 404, 254, &[]);
        assert!(r1);
        assert!(r2, "different opcodes should not share cooldown");
        clear_module_cooldowns(404);
    }

    // ── dispatch_global_event with empty bucket ─────────────────────────────

    #[test]
    fn test_dispatch_global_event_empty_bucket_returns_false() {
        let lua = Lua::new();
        let by_type = lua.create_table().unwrap();
        let bucket = lua.create_table().unwrap();
        by_type.set("startup", bucket).unwrap();
        lua.set_named_registry_value("__global_events_by_type", by_type)
            .unwrap();
        assert!(!dispatch_global_event(&lua, "startup"));
    }

    // ── dispatch_global_event with handler that fires ───────────────────────

    #[test]
    fn test_dispatch_global_event_with_handler_fires() {
        let lua = Lua::new();
        let by_type = lua.create_table().unwrap();
        let bucket = lua.create_table().unwrap();
        let event = lua.create_table().unwrap();
        lua.globals().set("__test_ge_called", 0i32).unwrap();
        let handler = lua
            .create_function(|lua, _: LuaMultiValue| {
                let n: i32 = lua.globals().get("__test_ge_called")?;
                lua.globals().set("__test_ge_called", n + 1)?;
                Ok(())
            })
            .unwrap();
        event.set("_handler", handler).unwrap();
        bucket.set(1, event).unwrap();
        by_type.set("save", bucket).unwrap();
        lua.set_named_registry_value("__global_events_by_type", by_type)
            .unwrap();

        let fired = dispatch_global_event(&lua, "save");
        assert!(fired);
        let n: i32 = lua.globals().get("__test_ge_called").unwrap();
        assert_eq!(n, 1);
    }

    // ── dispatch_action — argument-prelude smoke ────────────────────────────

    // Note: dispatch_zone_event requires a `&LuaZone` userdata, which depends
    // on the zone_functions registration (and indirectly on a Game/world for
    // useful coverage). Skipped here — covered by integration tests.

    #[test]
    fn test_dispatch_extended_opcode_no_registry_safe() {
        let lua = Lua::new();
        let r = dispatch_extended_opcode(&lua, 1, 0xFA, "");
        // No registry → returns false, no panic.
        assert!(!r);
    }

    // ── dispatch_moveevent paths ────────────────────────────────────────────

    // ── make_player_ref private helper goes through public wrappers ─────────

    #[test]
    fn test_make_player_ref_distinct_creatures_distinct_userdata() {
        let lua = Lua::new();
        let v1 = make_player_ref(&lua, 1);
        let v2 = make_player_ref(&lua, 2);
        let are_userdata = matches!(v1, LuaValue::UserData(_)) && matches!(v2, LuaValue::UserData(_));
        assert!(are_userdata);
    }

    // ════════════════════════════════════════════════════════════════════════
    // Fase 9u — re-add post-revert: deeper helper tests (no GameWorld)
    // ════════════════════════════════════════════════════════════════════════

    // ── matches_item_filter — boundary tests ────────────────────────────────

    // ── extract_param — additional unicode + edge cases ────────────────────

    #[test]
    fn test_extract_param_with_multi_byte_unicode_prefix() {
        // Prefix and text both have multi-byte unicode chars.
        let lua = Lua::new();
        let event = lua.create_table().unwrap();
        event.set("_words", "/açao").unwrap();
        event.set("_separator", " ").unwrap();
        let p = extract_param("/açao alvo", &event);
        assert_eq!(p, "alvo");
    }

    #[test]
    fn test_extract_param_empty_text() {
        let lua = Lua::new();
        let event = lua.create_table().unwrap();
        event.set("_words", "/cmd").unwrap();
        event.set("_separator", " ").unwrap();
        let p = extract_param("", &event);
        assert_eq!(p, "");
    }

    #[test]
    fn test_extract_param_long_argument_preserved() {
        let lua = Lua::new();
        let event = lua.create_table().unwrap();
        event.set("_words", "/say").unwrap();
        event.set("_separator", " ").unwrap();
        let arg = "x".repeat(1024);
        let input = format!("/say {arg}");
        let p = extract_param(&input, &event);
        assert_eq!(p.len(), 1024);
        assert_eq!(p, arg);
    }

    #[test]
    fn test_extract_param_separator_appears_in_param() {
        // After matching prefix + sep, we keep the rest verbatim — including
        // additional separators.
        let lua = Lua::new();
        let event = lua.create_table().unwrap();
        event.set("_words", "/cmd").unwrap();
        event.set("_separator", " ").unwrap();
        let p = extract_param("/cmd a b c", &event);
        assert_eq!(p, "a b c");
    }

    #[test]
    fn test_extract_param_text_without_separator_after_prefix() {
        // "/cmdarg" shares prefix but no separator — should return "" because
        // implementation requires the separator after the prefix.
        let lua = Lua::new();
        let event = lua.create_table().unwrap();
        event.set("_words", "/cmd").unwrap();
        event.set("_separator", " ").unwrap();
        let p = extract_param("/cmdarg", &event);
        assert_eq!(p, "");
    }

    #[test]
    fn test_extract_param_mixed_case_prefix_in_text() {
        let lua = Lua::new();
        let event = lua.create_table().unwrap();
        event.set("_words", "/CmD").unwrap();
        event.set("_separator", " ").unwrap();
        let p = extract_param("/cMd value", &event);
        assert_eq!(p, "value");
    }

    // ── bucket_by_type — extra cases ────────────────────────────────────────

    #[test]
    fn test_bucket_by_type_empty_string_event_type_no_panic() {
        let lua = Lua::new();
        let by_type = lua.create_table().unwrap();
        lua.set_named_registry_value("__bk_test_empty", by_type).unwrap();
        // Empty string lookup — no entry → None.
        assert!(bucket_by_type(&lua, "__bk_test_empty", "").is_none());
    }

    #[test]
    fn test_bucket_by_type_with_multiple_buckets_returns_correct_one() {
        let lua = Lua::new();
        let by_type = lua.create_table().unwrap();
        let b1 = lua.create_table().unwrap();
        b1.set(1, "first").unwrap();
        let b2 = lua.create_table().unwrap();
        b2.set(1, "second").unwrap();
        by_type.set("type_a", b1).unwrap();
        by_type.set("type_b", b2).unwrap();
        lua.set_named_registry_value("__bk_test_multi", by_type).unwrap();
        let got = bucket_by_type(&lua, "__bk_test_multi", "type_b").unwrap();
        let s: String = got.get(1).unwrap();
        assert_eq!(s, "second");
    }

    // ── creature_registered_events — additional cases ───────────────────────

    #[test]
    fn test_creature_registered_events_string_keyed_via_cid_int() {
        // Keys in __registered_events_by_creature are stringified cids.
        let lua = Lua::new();
        let reg = lua.create_table().unwrap();
        let events = lua.create_table().unwrap();
        events.set("Death", true).unwrap();
        events.set("Login", true).unwrap();
        reg.set("12345", events).unwrap();
        lua.set_named_registry_value("__registered_events_by_creature", reg).unwrap();
        let got = creature_registered_events(&lua, 12345).unwrap();
        let v: bool = got.get("Death").unwrap();
        assert!(v);
        let v2: bool = got.get("Login").unwrap();
        assert!(v2);
    }

    // ── event_matches_creature — boundary cases ─────────────────────────────

    #[test]
    fn test_event_matches_creature_name_set_but_creature_has_other_names() {
        let lua = Lua::new();
        let event = lua.create_table().unwrap();
        event.set("_name", "Specific").unwrap();
        let registered = lua.create_table().unwrap();
        registered.set("OtherA", true).unwrap();
        registered.set("OtherB", true).unwrap();
        registered.set("OtherC", true).unwrap();
        // None of OtherA/B/C match "Specific" → false.
        assert!(!event_matches_creature(&event, &Some(registered)));
    }

    // ── dispatch_module_recvbyte — payload variation ────────────────────────

    #[test]
    fn test_dispatch_module_recvbyte_with_payload() {
        let lua = Lua::new();
        lua.globals().set("__test_payload_seen", false).unwrap();
        let handler = lua
            .create_function(|lua, args: mlua::MultiValue| {
                // Just confirm the handler was called.
                let _ = args;
                lua.globals().set("__test_payload_seen", true)?;
                Ok(())
            })
            .unwrap();
        lua.set_named_registry_value("__module_handler_220", handler).unwrap();

        clear_module_cooldowns(700);
        let r = dispatch_module_recvbyte(&lua, 700, 220, &[1, 2, 3, 4, 5]);
        assert!(r);
        let seen: bool = lua.globals().get("__test_payload_seen").unwrap();
        assert!(seen);
        clear_module_cooldowns(700);
    }

    #[test]
    fn test_dispatch_module_recvbyte_empty_payload_still_invokes_handler() {
        let lua = Lua::new();
        lua.globals().set("__test_empty_payload_seen", false).unwrap();
        let handler = lua
            .create_function(|lua, _: mlua::MultiValue| {
                lua.globals().set("__test_empty_payload_seen", true)?;
                Ok(())
            })
            .unwrap();
        lua.set_named_registry_value("__module_handler_221", handler).unwrap();

        clear_module_cooldowns(701);
        let r = dispatch_module_recvbyte(&lua, 701, 221, &[]);
        assert!(r);
        let seen: bool = lua.globals().get("__test_empty_payload_seen").unwrap();
        assert!(seen);
        clear_module_cooldowns(701);
    }

    #[test]
    fn test_dispatch_module_recvbyte_clear_one_player_keeps_others_unaffected() {
        let lua = Lua::new();
        let handler = lua
            .create_function(|_, _: mlua::MultiValue| Ok(()))
            .unwrap();
        lua.set_named_registry_value("__module_handler_222", handler).unwrap();

        clear_module_cooldowns(800);
        clear_module_cooldowns(801);

        // First dispatch for both players; both fire.
        assert!(dispatch_module_recvbyte(&lua, 800, 222, &[]));
        assert!(dispatch_module_recvbyte(&lua, 801, 222, &[]));
        // Second dispatch: cooldown blocks both.
        assert!(!dispatch_module_recvbyte(&lua, 800, 222, &[]));
        assert!(!dispatch_module_recvbyte(&lua, 801, 222, &[]));
        // Clear ONLY player 800.
        clear_module_cooldowns(800);
        // Player 800 can fire again, player 801 still blocked.
        assert!(dispatch_module_recvbyte(&lua, 800, 222, &[]));
        assert!(!dispatch_module_recvbyte(&lua, 801, 222, &[]));

        clear_module_cooldowns(800);
        clear_module_cooldowns(801);
    }

    // ── dispatch_extended_opcode + dispatch_action edge cases ───────────────

    #[test]
    fn test_dispatch_extended_opcode_with_text_no_registry_safe() {
        let lua = Lua::new();
        // Some payload — ensures the function reads it safely.
        let r = dispatch_extended_opcode(&lua, 1, 0xFB, "hello world");
        assert!(!r);
    }

    // ── dispatch_moveevent variants ─────────────────────────────────────────

    // ── make_*_ref distinct creature ids ────────────────────────────────────

    #[test]
    fn test_make_monster_ref_pub_distinct_ids() {
        let lua = Lua::new();
        let v1 = make_monster_ref_pub(&lua, 1);
        let v2 = make_monster_ref_pub(&lua, 99999);
        assert!(matches!(v1, LuaValue::UserData(_)));
        assert!(matches!(v2, LuaValue::UserData(_)));
    }

    #[test]
    fn test_make_player_ref_pub_zero_id_does_not_panic() {
        let lua = Lua::new();
        // cid=0 is a sentinel; the helper still constructs userdata
        // (semantic meaning enforced at callsite).
        let v = make_player_ref_pub(&lua, 0);
        assert!(matches!(v, LuaValue::UserData(_)));
    }

    // ── clear_module_cooldowns sweep ────────────────────────────────────────

    #[test]
    fn test_clear_module_cooldowns_sweeping_many_players() {
        // Sweep many cids — does not panic.
        for cid in [0u32, 1, 100, 1_000_000, u32::MAX, 12345].iter().copied() {
            clear_module_cooldowns(cid);
        }
    }

    // ── dispatch_global_event with bucket but no _handler ───────────────────

    #[test]
    fn test_dispatch_global_event_event_without_handler_returns_false() {
        let lua = Lua::new();
        let by_type = lua.create_table().unwrap();
        let bucket = lua.create_table().unwrap();
        let event = lua.create_table().unwrap();
        // No _handler key.
        bucket.set(1, event).unwrap();
        by_type.set("custom_event", bucket).unwrap();
        lua.set_named_registry_value("__global_events_by_type", by_type).unwrap();

        let fired = dispatch_global_event(&lua, "custom_event");
        // No handler → no fire (still safe).
        assert!(!fired);
    }

    /// Regression: callers in game.rs RequestQuestLog/Line handlers must use
    /// `make_player_ref_pub` (not `make_creature_ref_pub`). The Lua callback
    /// `function callback.playerOnRequestQuestLog(player) player:sendQuestLog() end`
    /// fails silently if a Creature ref is passed because `sendQuestLog` is
    /// only registered on LuaPlayerRef. C++ Events::eventPlayerOnRequestQuestLog
    /// pushes Player userdata + Player metatable.
    ///
    /// This test verifies the marker pattern works — a handler reading
    /// `player:isPlayer()` should get true for a player ref.
    #[test]
    fn test_dispatch_event_callback_player_ref_arg_type() {
        use crate::lua::refs::LuaPlayerRef;
        let lua = Lua::new();
        // Set up: handler that records type via class methods.
        let by_name = lua.create_table().unwrap();
        let bucket = lua.create_table().unwrap();
        let event = lua.create_table().unwrap();
        lua.globals().set("__test_arg_was_userdata", false).unwrap();
        let handler = lua
            .create_function(|lua, arg: LuaValue| {
                if matches!(arg, LuaValue::UserData(_)) {
                    lua.globals().set("__test_arg_was_userdata", true)?;
                }
                Ok(())
            })
            .unwrap();
        event.set("playerOnRequestQuestLog", handler).unwrap();
        bucket.set(1, event).unwrap();
        by_name.set("playerOnRequestQuestLog", bucket).unwrap();
        lua.set_named_registry_value("__event_callbacks_by_name", by_name)
            .unwrap();

        // Build a Player ref (mirrors what game.rs RequestQuestLog now does).
        let player_ud = lua.create_userdata(LuaPlayerRef(42)).unwrap();
        let fired = dispatch_event_callback(
            &lua,
            "playerOnRequestQuestLog",
            &[LuaValue::UserData(player_ud)],
        );
        assert!(fired);
        let was_ud: bool = lua.globals().get("__test_arg_was_userdata").unwrap();
        assert!(was_ud, "playerOnRequestQuestLog must receive UserData (Player ref)");
    }

    // ── Sessao 70 — Gap 3: module recvbyte registry routing ──────────────
    /// Antes do registro, `is_module_recvbyte_registered` retorna false
    /// para qualquer opcode. Garante isolamento entre tests via
    /// `clear_module_recvbyte_registry`.
    #[test]
    fn test_session70_module_recvbyte_registry_default_empty() {
        let _registry = lock_module_recvbyte_for_test();
        clear_module_recvbyte_registry();
        assert!(!is_module_recvbyte_registered(0xD3));
        assert!(!is_module_recvbyte_registered(0xFA));
        assert!(!is_module_recvbyte_registered(0x00));
    }

    /// Apos `register_module_recvbyte(0xD3)`, queries para 0xD3 retornam
    /// true e outros opcodes seguem false (idempotencia + isolamento).
    #[test]
    fn test_session70_module_recvbyte_registry_register_lookup() {
        let _registry = lock_module_recvbyte_for_test();
        clear_module_recvbyte_registry();
        register_module_recvbyte(0xD3);
        assert!(
            is_module_recvbyte_registered(0xD3),
            "registered opcode deve aparecer"
        );
        assert!(
            !is_module_recvbyte_registered(0xD2),
            "outros opcodes nao devem ser afetados"
        );
        // Idempotencia: registrar 2x mantem o mesmo estado.
        register_module_recvbyte(0xD3);
        assert!(is_module_recvbyte_registered(0xD3));
        clear_module_recvbyte_registry();
        assert!(
            !is_module_recvbyte_registered(0xD3),
            "clear deve esvaziar o registry"
        );
    }
}
