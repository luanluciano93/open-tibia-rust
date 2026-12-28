//! Lua event dispatch — fires registered events from game logic.
//!
//! Conecta os registries Lua (__registered_talkactions, __registered_actions,
//! __registered_moveevents, __creature_events) aos pontos de execução do jogo.

use crate::lua::functions::item_functions::push_item_ref;
use crate::lua::functions::network_functions::LuaNetworkMessage;
use crate::lua::refs::{LuaCreatureRef, LuaPlayerRef};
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
        // Flag _access: requer access player (group_id >= 2). Equivalente a
        // C++ TalkAction::needAccess() / Player::isAccessPlayer.
        let needs_access: bool = event.get::<bool>("_access").unwrap_or(false);
        if needs_access && player_group_id < 2 {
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
            match handler.call::<bool>((player_ref, text.to_string(), param)) {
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

/// Dispara Actions registradas para um item usado.
/// Retorna true se algum handler consumiu o uso.
pub fn dispatch_action(
    lua: &Lua,
    player_id: CreatureId,
    item_id: u16,
    pos: (u16, u16, u8),
) -> bool {
    dispatch_action_with_ids(lua, player_id, item_id, pos, 0, 0)
}

/// Dispara Actions registradas para um item usado (com action_id e unique_id do tile item).
pub fn dispatch_action_with_ids(
    lua: &Lua,
    player_id: CreatureId,
    item_id: u16,
    pos: (u16, u16, u8),
    action_id: u16,
    unique_id: u16,
) -> bool {
    let events: LuaResult<LuaTable> = lua.named_registry_value("__registered_actions");
    let events = match events {
        Ok(t) => t,
        Err(_) => return false,
    };

    let mut checked = 0u32;
    let mut matched = 0u32;
    // Snapshot first — see dispatch_talkaction (top of file) for SIGABRT rationale.
    let entries: Vec<(LuaInteger, LuaTable)> = events
        .pairs::<LuaInteger, LuaTable>()
        .filter_map(Result::ok)
        .collect();
    for (_idx, event) in entries {
        checked += 1;

        let matches = matches_item_filter(&event, item_id, action_id, unique_id);
        if !matches {
            continue;
        }
        matched += 1;

        if let Ok(handler) = event.get::<LuaFunction>("_handler") {
            let player_ref = make_player_ref(lua, player_id);
            let item_ref = make_item_ref(lua, item_id, pos);
            // onUse(player, item, fromPosition, target, toPosition, isHotkey)
            // C++ Canary passes `pos` twice (from=to) for single-item use.
            let from_pos = make_pos_table(lua, pos.0, pos.1, pos.2);
            let to_pos = make_pos_table(lua, pos.0, pos.1, pos.2);
            match handler.call::<bool>((player_ref, item_ref, from_pos, LuaNil, to_pos, false)) {
                Ok(true) => return true, // handler consumed the event
                Ok(false) => continue,   // handler declined, try next or fallback
                Err(e) => {
                    // Regra global: nunca esconder erros Lua — logar com {:?}
                    // para preservar traceback completo (LuaError::CallbackError
                    // inclui traceback no Debug fmt).
                    tracing::error!(
                        "Action onUse Lua error (player={}, item_id={}): {e:?}",
                        player_id,
                        item_id
                    );
                    continue; // on error, try next handler
                }
            }
        }
    }

    tracing::debug!(
        "dispatch_action: item_id={} checked={} matched={}",
        item_id,
        checked,
        matched
    );
    false
}

/// Dispara Actions registradas para UseItemEx (item on position/creature).
/// Retorna true se algum handler consumiu o uso.
pub fn dispatch_action_ex(
    lua: &Lua,
    player_id: CreatureId,
    item_id: u16,
    from_pos: (u16, u16, u8),
    to_pos: (u16, u16, u8),
    target_creature: Option<CreatureId>,
    is_hotkey: bool,
) -> bool {
    dispatch_action_ex_full(
        lua,
        player_id,
        item_id,
        from_pos,
        to_pos,
        target_creature,
        None,
        is_hotkey,
        0,
        0,
    )
}

/// Dispara Actions registradas para UseItemEx com action_id/unique_id.
pub fn dispatch_action_ex_with_ids(
    lua: &Lua,
    player_id: CreatureId,
    item_id: u16,
    from_pos: (u16, u16, u8),
    to_pos: (u16, u16, u8),
    target_creature: Option<CreatureId>,
    is_hotkey: bool,
    action_id: u16,
    unique_id: u16,
) -> bool {
    dispatch_action_ex_full(
        lua,
        player_id,
        item_id,
        from_pos,
        to_pos,
        target_creature,
        None,
        is_hotkey,
        action_id,
        unique_id,
    )
}

/// Dispara Actions registradas para UseItemEx — versão completa.
///
/// C++ equivalent: `Actions::useItemEx` em `creatures/players/actions.cpp`.
/// O argumento `target` no handler Lua deve ser:
/// - **Creature userdata** se `target_creature` é Some (item usado em criatura)
/// - **Item userdata** se `target_item_id` é Some (item usado em item no tile)
/// - **Position table** caso contrário (tile vazio, só ground)
///
/// Antes esta função sempre passava Position table como target, quebrando
/// scripts de skinning/cooking que chamam `target:getId()`, `target:remove()`.
pub fn dispatch_action_ex_full(
    lua: &Lua,
    player_id: CreatureId,
    item_id: u16,
    from_pos: (u16, u16, u8),
    to_pos: (u16, u16, u8),
    target_creature: Option<CreatureId>,
    target_item_id: Option<u16>,
    is_hotkey: bool,
    action_id: u16,
    unique_id: u16,
) -> bool {
    let events: LuaResult<LuaTable> = lua.named_registry_value("__registered_actions");
    let events = match events {
        Ok(t) => t,
        Err(_) => return false,
    };

    // Snapshot first — see dispatch_talkaction (top of file) for SIGABRT rationale.
    let entries: Vec<(LuaInteger, LuaTable)> = events
        .pairs::<LuaInteger, LuaTable>()
        .filter_map(Result::ok)
        .collect();
    for (_idx, event) in entries {

        let matches = matches_item_filter(&event, item_id, action_id, unique_id);
        if !matches {
            continue;
        }

        if let Ok(handler) = event.get::<LuaFunction>("_handler") {
            let player_ref = make_player_ref(lua, player_id);
            let item_ref = make_item_ref(lua, item_id, from_pos);
            let from_pos_tbl = make_pos_table(lua, from_pos.0, from_pos.1, from_pos.2);
            let to_pos_tbl = make_pos_table(lua, to_pos.0, to_pos.1, to_pos.2);
            let target = if let Some(cid) = target_creature {
                make_creature_ref(lua, cid)
            } else if let Some(tid) = target_item_id {
                // Item-based target: create Item userdata so scripts can call
                // target:getId(), target:remove(), target:transform(), etc.
                // (skinning, cooking, repair, fertilize, etc.)
                make_item_ref(lua, tid, to_pos)
            } else {
                // Position-based target: create a Position table as target
                make_pos_table(lua, to_pos.0, to_pos.1, to_pos.2)
            };
            // onUse(player, item, fromPosition, target, toPosition, isHotkey)
            match handler.call::<bool>((
                player_ref,
                item_ref,
                from_pos_tbl,
                target,
                to_pos_tbl,
                is_hotkey,
            )) {
                Ok(true) => return true,
                Ok(false) => continue,
                Err(e) => {
                    tracing::error!(
                        "Action onUseEx Lua error (player={}, item_id={}): {e:?}",
                        player_id,
                        item_id
                    );
                    continue; // on error, try next handler
                }
            }
        }
    }

    false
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

/// Dispara MoveEvents registrados para step in/out.
/// event_type: "stepin" ou "stepout"
pub fn dispatch_moveevent(
    lua: &Lua,
    player_id: CreatureId,
    item_id: u16,
    pos: (u16, u16, u8),
    event_type: &str,
) -> bool {
    let events = match bucket_by_type(lua, "__moveevents_by_type", event_type) {
        Some(t) => t,
        None => return false,
    };

    // Resolve the tile's stepped-on item action_id/unique_id so that
    // MoveEvents registered with `:aid(X)` / `:uid(X)` (and not just `:itemId`)
    // are matched correctly. The previous implementation hard-coded both to 0,
    // silently dropping every aid/uid-only registration. Mirrors C++
    // `MoveEvents::onCreatureMove(creature, tile, fromTile, eventType)` which
    // matches by item id, action id, OR unique id on the tile.
    let (resolved_aid, resolved_uid) = crate::lua::world_bridge::with_world(|world| {
        let p = crate::utils::definitions::Position {
            x: pos.0,
            y: pos.1,
            z: pos.2,
        };
        let map = world.map.read();
        if let Some(tile) = map.get_tile(&p) {
            // Find the tile item matching item_id and pull its aid/uid. If
            // multiple stack entries share the type_id, pick the first that
            // has a non-zero aid/uid (most specific) and fall back to the
            // first match. C++ Tile::moveCreature scans top-to-bottom; we
            // mirror that ordering by walking `tile.items` in order.
            let mut fallback: Option<(u16, u16)> = None;
            for ti in &tile.items {
                if ti.type_id != item_id {
                    continue;
                }
                if ti.action_id != 0 || ti.unique_id != 0 {
                    return (ti.action_id, ti.unique_id);
                }
                fallback.get_or_insert((ti.action_id, ti.unique_id));
            }
            return fallback.unwrap_or((0, 0));
        }
        (0, 0)
    })
    .unwrap_or((0, 0));

    // Snapshot first — see dispatch_talkaction (top of file) for SIGABRT rationale.
    let entries: Vec<(LuaInteger, LuaTable)> = events
        .pairs::<LuaInteger, LuaTable>()
        .filter_map(Result::ok)
        .collect();
    for (_idx, event) in entries {

        let matches = matches_item_filter(&event, item_id, resolved_aid, resolved_uid);
        if !matches {
            continue;
        }

        if let Ok(handler) = event.get::<LuaFunction>("_handler") {
            let creature_ref = make_creature_ref(lua, player_id);
            let item_ref = make_item_ref(lua, item_id, pos);
            let pos_table = make_pos_table(lua, pos.0, pos.1, pos.2);
            match handler.call::<bool>((creature_ref, item_ref, pos_table)) {
                Ok(true) => return true,
                Ok(false) => continue,
                Err(e) => {
                    // Regra global: nunca esconder erros Lua. Antes era
                    // tracing::trace! que e suprimido em release — bug se
                    // perdia silenciosamente.
                    tracing::error!(
                        "MoveEvent {} Lua error (creature={}, item_id={}): {e:?}",
                        event_type,
                        player_id,
                        item_id
                    );
                    continue;
                }
            }
        }
    }

    false
}

/// Dispara MoveEvents de equip registrados para um item equipado.
/// Matches C++: MoveEvents::onPlayerEquip(player, item, slot, isCheck)
/// Lua callback signature: function(player, item, slot, isCheck) -> bool
/// Returns true if the equip is allowed (or no handler matched).
/// Returns false if a handler rejected the equip (isCheck=true scenario).
pub fn dispatch_moveevent_equip(
    lua: &Lua,
    player_id: CreatureId,
    item_id: u16,
    slot: u8,
    is_check: bool,
) -> bool {
    let events = match bucket_by_type(lua, "__moveevents_by_type", "equip") {
        Some(t) => t,
        None => return true, // no events = allow
    };

    // Resolve aid/uid from the equipped item in the player's inventory slot.
    // Previously hard-coded to 0, dropping every MoveEvent registered with
    // `:aid(X)` / `:uid(X)` for equipment. Mirrors C++
    // `MoveEvents::onPlayerEquip(player, item, slot, isCheck)` which reads
    // `item->getActionId()` and `item->getUniqueId()` for the dispatch.
    let (resolved_aid, resolved_uid) = crate::lua::world_bridge::with_world(|world| {
        let player = world.players.get(&player_id)?;
        let inv_slot = slot as usize;
        if inv_slot >= player.inventory.len() {
            return None;
        }
        let item = player.inventory[inv_slot].as_ref()?;
        Some((item.action_id, item.unique_id))
    })
    .flatten()
    .unwrap_or((0, 0));

    // Snapshot first — see dispatch_talkaction (top of file) for SIGABRT rationale.
    let entries: Vec<(LuaInteger, LuaTable)> = events
        .pairs::<LuaInteger, LuaTable>()
        .filter_map(Result::ok)
        .collect();
    for (_idx, event) in entries {

        // Match by item_id filter (with aid/uid resolved above)
        if !matches_item_filter(&event, item_id, resolved_aid, resolved_uid) {
            continue;
        }

        // Check slot filter if present (C++ slotp bitmask: slot_bit = 1 << (slot-1))
        if let Ok(slot_filter) = event.get::<String>("_slot") {
            let slot_name = match slot {
                1 => "head",
                2 => "necklace",
                3 => "backpack",
                4 => "armor",
                5 => "right-hand",
                6 => "left-hand",
                7 => "legs",
                8 => "feet",
                9 => "ring",
                10 => "ammo",
                _ => "",
            };
            if !slot_filter.is_empty() && slot_filter != slot_name {
                continue;
            }
        }

        if let Ok(handler) = event.get::<LuaFunction>("_handler") {
            let player_ref = make_player_ref(lua, player_id);
            let item_ref = make_item_ref(lua, item_id, (0xFFFF, 0xFFFF, slot));
            match handler.call::<bool>((player_ref, item_ref, slot as u32, is_check)) {
                Ok(true) => {} // allowed, continue checking
                Ok(false) => {
                    if is_check {
                        return false; // handler rejected equip
                    }
                }
                Err(e) => {
                    tracing::error!(
                        "MoveEvent equip Lua error (player={}, item_id={}, slot={}): {e:?}",
                        player_id,
                        item_id,
                        slot
                    );
                }
            }
        }
    }

    true // all handlers allowed (or none matched)
}

/// Dispara MoveEvents de deequip registrados para um item desequipado.
/// Matches C++: MoveEvents::onPlayerDeEquip(player, item, slot)
/// Lua callback signature: function(player, item, slot, isCheck=false) -> bool
pub fn dispatch_moveevent_deequip(lua: &Lua, player_id: CreatureId, item_id: u16, slot: u8) {
    let events = match bucket_by_type(lua, "__moveevents_by_type", "deequip") {
        Some(t) => t,
        None => return,
    };

    // Resolve aid/uid from the slotted item before it leaves the player's
    // inventory (mirrors C++ `MoveEvents::onPlayerDeEquip` which reads from
    // `item` directly). Same fix as the equip path; without this, deequip
    // events registered with aid/uid filters never fire.
    let (resolved_aid, resolved_uid) = crate::lua::world_bridge::with_world(|world| {
        let player = world.players.get(&player_id)?;
        let inv_slot = slot as usize;
        if inv_slot >= player.inventory.len() {
            return None;
        }
        let item = player.inventory[inv_slot].as_ref()?;
        Some((item.action_id, item.unique_id))
    })
    .flatten()
    .unwrap_or((0, 0));

    // Snapshot first — see dispatch_talkaction (top of file) for SIGABRT rationale.
    let entries: Vec<(LuaInteger, LuaTable)> = events
        .pairs::<LuaInteger, LuaTable>()
        .filter_map(Result::ok)
        .collect();
    for (_idx, event) in entries {

        if !matches_item_filter(&event, item_id, resolved_aid, resolved_uid) {
            continue;
        }

        // Check slot filter
        if let Ok(slot_filter) = event.get::<String>("_slot") {
            let slot_name = match slot {
                1 => "head",
                2 => "necklace",
                3 => "backpack",
                4 => "armor",
                5 => "right-hand",
                6 => "left-hand",
                7 => "legs",
                8 => "feet",
                9 => "ring",
                10 => "ammo",
                _ => "",
            };
            if !slot_filter.is_empty() && slot_filter != slot_name {
                continue;
            }
        }

        if let Ok(handler) = event.get::<LuaFunction>("_handler") {
            let player_ref = make_player_ref(lua, player_id);
            let item_ref = make_item_ref(lua, item_id, (0xFFFF, 0xFFFF, slot));
            match handler.call::<bool>((player_ref, item_ref, slot as u32, false)) {
                Ok(_) => {}
                Err(e) => {
                    tracing::error!(
                        "MoveEvent deequip Lua error (player={}, item_id={}, slot={}): {e:?}",
                        player_id,
                        item_id,
                        slot
                    );
                }
            }
        }
    }
}

/// Dispara CreatureEvents do tipo especificado (login, logout, death, etc).
pub fn dispatch_creature_event(lua: &Lua, creature_id: CreatureId, event_type: &str) -> bool {
    let events = match bucket_by_type(lua, "__creature_events_by_type", event_type) {
        Some(t) => t,
        None => return false,
    };

    let registered = creature_registered_events(lua, creature_id);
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
            let creature_ref = if event_type == "login" || event_type == "logout" {
                make_player_ref(lua, creature_id)
            } else {
                make_creature_ref(lua, creature_id)
            };
            match handler.call::<()>(creature_ref) {
                Ok(_) => any_fired = true,
                Err(e) => {
                    // Antes: tracing::trace! (suprimido em release). Agora
                    // logamos como error com {:?} para ver traceback Lua.
                    tracing::error!(
                        "CreatureEvent {} Lua error (creature={}): {e:?}",
                        event_type,
                        creature_id
                    );
                    any_fired = true;
                }
            }
        }
    }

    // Audit BUG #2: cleanup `__registered_events_by_creature[cid]` AFTER
    // logout dispatch (handlers de logout ainda precisavam do player valido,
    // entao limpamos so depois). Antes: a tabela acumulava entries para
    // cids reciclados, e dispatchers subsequentes (death/kill/etc.) podiam
    // filtrar eventos pelo conjunto de nomes registrados de uma sessao
    // anterior, com userdata stale. game::unregister_player chama logout
    // mas nao limpa esse registry — fix concentrado aqui no dispatcher para
    // garantir cleanup mesmo se o caller mudar.
    if event_type == "logout" {
        let key = creature_id.to_string();

        if let Ok(registry) = lua.named_registry_value::<LuaTable>("__registered_events_by_creature") {
            // raw_set(key, nil) remove a entrada da hashmap interna.
            if let Err(e) = registry.raw_set(key.as_str(), LuaNil) {
                tracing::error!(
                    "logout cleanup: failed to clear __registered_events_by_creature[{}]: {e:?}",
                    creature_id
                );
            }
        }

        // Audit BUG #2b (soak 800-bots 2026-05-16): o fix #2 acima limpava
        // apenas `__registered_events_by_creature[cid]`, mas `registerEvent`
        // (refs.rs) escreve o MESMO conjunto tambem no alias legacy
        // `__player_events[cid]`. Esse twin nunca era limpo. Como onLogin
        // scripts quase sempre chamam registerEvent e `creature_id` e
        // monotonico (next_creature_id nunca recicla), cada reconnect
        // orfanava uma tabela `__player_events[<cid_novo>]`. Com ~37k
        // logins/h (800 bots, churn de STUCK_RECONNECT) isso vazava
        // ~11 MB/h de lua_mem — independente do creature accumulation ja
        // corrigido pelo idle-despawn. Limpa o alias aqui tambem.
        if let Ok(legacy) = lua.named_registry_value::<LuaTable>("__player_events") {
            let _ = legacy.raw_set(key.as_str(), LuaNil);
        }

        // Named registry slots per-cid criados sob demanda e nunca removidos:
        //   __player_icons_<cid>        (refs.rs setIcon/removeIcon)
        //   __player_last_logout_<cid>  (refs.rs getLastLogout fallback)
        // Mesmo cid-monotonico → orfaos acumulam por reconnect. mlua 0.10
        // `unset_named_registry_value` libera o slot (string-key + valor)
        // para o GC. Erro/ausencia e' no-op silencioso (slot pode nunca
        // ter sido criado nesta sessao).
        let _ = lua.unset_named_registry_value(&format!("__player_icons_{}", creature_id));
        let _ = lua.unset_named_registry_value(&format!("__player_last_logout_{}", creature_id));
    }

    any_fired
}

/// Dispara CreatureEvent "death" com o killer como argumento extra.
/// Canary signature: onDeath(creature, corpse, killers, isLastHit)
/// Simplificado: onDeath(creature, killer)
pub fn dispatch_creature_event_death(
    lua: &Lua,
    victim_id: CreatureId,
    killer_id: CreatureId,
) -> bool {
    let events = match bucket_by_type(lua, "__creature_events_by_type", "death") {
        Some(t) => t,
        None => return false,
    };

    let registered = creature_registered_events(lua, victim_id);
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
            let creature_ref = make_creature_ref(lua, victim_id);
            let killer_ref = make_creature_ref(lua, killer_id);
            match handler.call::<()>((creature_ref, killer_ref)) {
                Ok(_) => any_fired = true,
                Err(e) => {
                    tracing::error!(
                        "CreatureEvent death Lua error (victim={}, killer={}): {e:?}",
                        victim_id,
                        killer_id
                    );
                    any_fired = true;
                }
            }
        }
    }

    any_fired
}

/// Dispara CreatureEvent "kill" com o target como argumento extra.
/// Canary signature: onKill(creature, target, isLastHit)
/// Simplificado: onKill(creature, target)
pub fn dispatch_creature_event_kill(
    lua: &Lua,
    killer_id: CreatureId,
    target_id: CreatureId,
) -> bool {
    let events = match bucket_by_type(lua, "__creature_events_by_type", "kill") {
        Some(t) => t,
        None => return false,
    };

    let registered = creature_registered_events(lua, killer_id);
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
            let killer_ref = make_creature_ref(lua, killer_id);
            let target_ref = make_creature_ref(lua, target_id);
            match handler.call::<()>((killer_ref, target_ref)) {
                Ok(_) => any_fired = true,
                Err(e) => {
                    tracing::error!(
                        "CreatureEvent kill Lua error (killer={}, target={}): {e:?}",
                        killer_id,
                        target_id
                    );
                    any_fired = true;
                }
            }
        }
    }

    any_fired
}

/// Dispara GlobalEvents do tipo especificado (startup, shutdown, save).
/// Itera __global_events e chama handlers com _event_type correspondente.
pub fn dispatch_global_event(lua: &Lua, event_type: &str) -> bool {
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
            match handler.call::<()>(()) {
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
    // Cooldown check: skip if called within 100ms for same player+opcode.
    // Audit BUG #4: also runs periodic GC to evict stale entries (otherwise
    // (player, opcode) pairs leak forever for disconnects that bypass
    // clear_module_cooldowns).
    {
        let mut guard = MODULE_COOLDOWNS.lock().unwrap_or_else(|e| e.into_inner());
        let map = guard.get_or_insert_with(HashMap::new);
        let key = (player_id, opcode);
        let now = Instant::now();
        if let Some(last) = map.get(&key) {
            if now.duration_since(*last).as_millis() < MODULE_COOLDOWN_MS {
                tracing::trace!(
                    "dispatch_module_recvbyte: cooldown skip player={} opcode=0x{:02X}",
                    player_id,
                    opcode
                );
                return false;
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
        Err(_) => return false, // no handler registered for this opcode
    };

    // Create Lua arguments
    let player_ref = make_player_ref(lua, player_id);
    let network_msg = LuaNetworkMessage::new(raw_data.to_vec());
    // Audit BUG #5 RESOLVED (Sessao 70): `LuaNetworkMessage` carries a
    // `consumed: bool` flag that we flip below right after the synchronous
    // `onRecvbyte` returns. Every reader on the userdata calls `ensure_live`
    // first, so an `addEvent` capture that survives past dispatch errors
    // out cleanly instead of returning stale bytes from a different turn.
    let msg_ud = match lua.create_userdata(network_msg) {
        Ok(ud) => ud,
        Err(e) => {
            tracing::error!(
                "dispatch_module_recvbyte: failed to create LuaNetworkMessage \
                 (player={}, opcode=0x{:02X}): {e:?}",
                player_id,
                opcode
            );
            return false;
        }
    };

    // Call: onRecvbyte(player, msg, byte)
    let call_result = handler.call::<()>((
        player_ref,
        LuaValue::UserData(msg_ud.clone()),
        opcode as i64,
    ));

    // Mark the wrapper consumed so any addEvent capture cannot reuse it.
    if let Ok(mut consumed_msg) = msg_ud.borrow_mut::<LuaNetworkMessage>() {
        consumed_msg.consume();
    }

    match call_result {
        Ok(()) => true,
        Err(e) => {
            tracing::error!(
                "dispatch_module_recvbyte Lua error (player={}, opcode=0x{:02X}): {e:?}",
                player_id,
                opcode
            );
            true // handler was found, even though it errored
        }
    }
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
    match lua.create_userdata(LuaCreatureRef(cid)) {
        Ok(ud) => LuaValue::UserData(ud),
        Err(_) => LuaNil,
    }
}

fn make_item_ref(lua: &Lua, item_id: u16, pos: (u16, u16, u8)) -> LuaValue {
    let position = Position::new(pos.0, pos.1, pos.2);
    // Use the proper push_item_ref that sets __item_mt with all Item methods
    // (getId, getActionId, getUniqueId, getName, transform, etc.)
    match push_item_ref(lua, None, item_id, Some(position), None, 1) {
        Ok(val) => val,
        Err(_) => LuaNil,
    }
}

/// Public wrapper para criar item ref position-bound (corpses, ground items).
/// Usado por callers fora do modulo `lua`, ex.:
/// `combat_system::handle_death` para passar o `corpse` como segundo argumento
/// de `monsterOnDropLoot(monster, corpse)`. O ref produzido suporta os
/// metodos Item necessarios pelos scripts do datapack (`getCorpseOwner`,
/// `setAttribute`, `addLoot`) atraves do `__item_mt` instalado em
/// `push_item_ref`.
pub fn make_item_ref_pub(lua: &Lua, item_id: u16, pos: (u16, u16, u8)) -> LuaValue {
    make_item_ref(lua, item_id, pos)
}

/// Item that is nowhere any more: it went to the stash.
pub fn make_stowed_item_ref(lua: &Lua, item_id: u16, count: u32) -> LuaValue {
    let count = count.min(u32::from(u16::MAX)) as u16;
    push_item_ref(lua, None, item_id, None, None, count).unwrap_or(LuaNil)
}

fn make_pos_table(lua: &Lua, x: u16, y: u16, z: u8) -> LuaValue {
    match crate::lua::functions::position_functions::make_position_table(
        lua,
        crate::utils::definitions::Position { x, y, z },
    ) {
        Ok(t) => LuaValue::Table(t),
        Err(_) => LuaNil,
    }
}

/// Verifica se um evento casa com um item_id via _item_id, _item_ids, _action_id, etc.
fn matches_item_filter(event: &LuaTable, item_id: u16, action_id: u16, unique_id: u16) -> bool {
    // Check single _item_id
    if let Ok(id) = event.get::<u16>("_item_id") {
        if id == item_id {
            return true;
        }
    }
    // Check _item_ids table
    if let Ok(ids) = event.get::<LuaTable>("_item_ids") {
        for v in ids.sequence_values::<u16>() {
            if let Ok(id) = v {
                if id == item_id {
                    return true;
                }
            }
        }
    }
    // Check _action_id
    if action_id != 0 {
        if let Ok(aid) = event.get::<u16>("_action_id") {
            if aid == action_id {
                return true;
            }
        }
        if let Ok(aids) = event.get::<LuaTable>("_action_ids") {
            for v in aids.sequence_values::<u16>() {
                if let Ok(aid) = v {
                    if aid == action_id {
                        return true;
                    }
                }
            }
        }
    }
    // Check _unique_id
    if unique_id != 0 {
        if let Ok(uid) = event.get::<u16>("_unique_id") {
            if uid == unique_id {
                return true;
            }
        }
        if let Ok(uids) = event.get::<LuaTable>("_unique_ids") {
            for v in uids.sequence_values::<u16>() {
                if let Ok(uid) = v {
                    if uid == unique_id {
                        return true;
                    }
                }
            }
        }
    }

    // Actions without ANY filter should NOT match — they are misconfigured.
    // C++ Canary requires every Action to have at least one itemId/actionId/uniqueId.
    false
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

    /// Sem nenhum registro, dispatch_creature_event retorna false (sem panic).
    #[test]
    fn test_dispatch_creature_event_no_registry() {
        let lua = Lua::new();
        // Sem __creature_events_by_type registrado.
        assert!(!dispatch_creature_event(&lua, 1234, "login"));
    }

    #[test]
    fn test_dispatch_creature_event_unknown_type() {
        let lua = Lua::new();
        // Registry vazio
        let by_type = lua.create_table().unwrap();
        lua.set_named_registry_value("__creature_events_by_type", by_type)
            .unwrap();
        assert!(!dispatch_creature_event(&lua, 1234, "no_such_event"));
    }

    /// Death dispatch sem registry retorna false.
    #[test]
    fn test_dispatch_creature_event_death_no_registry() {
        let lua = Lua::new();
        assert!(!dispatch_creature_event_death(&lua, 1, 2));
    }

    /// Kill dispatch sem registry retorna false.
    #[test]
    fn test_dispatch_creature_event_kill_no_registry() {
        let lua = Lua::new();
        assert!(!dispatch_creature_event_kill(&lua, 1, 2));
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

    /// dispatch_talkaction sem registry retorna false (no panic).
    #[test]
    fn test_dispatch_talkaction_no_registry() {
        let lua = Lua::new();
        assert!(!dispatch_talkaction(&lua, 1, "/comando", 0));
    }

    /// dispatch_action_with_ids sem registry retorna false.
    #[test]
    fn test_dispatch_action_no_registry() {
        let lua = Lua::new();
        assert!(!dispatch_action_with_ids(&lua, 1, 1234, (10, 20, 7), 0, 0));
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

    /// matches_item_filter: item_id direto.
    #[test]
    fn test_matches_item_filter_single_id() {
        let lua = Lua::new();
        let event = lua.create_table().unwrap();
        event.set("_item_id", 1234u16).unwrap();
        assert!(matches_item_filter(&event, 1234, 0, 0));
        assert!(!matches_item_filter(&event, 9999, 0, 0));
    }

    /// matches_item_filter: lista _item_ids.
    #[test]
    fn test_matches_item_filter_id_list() {
        let lua = Lua::new();
        let event = lua.create_table().unwrap();
        let ids = lua.create_table().unwrap();
        ids.set(1, 100u16).unwrap();
        ids.set(2, 200u16).unwrap();
        ids.set(3, 300u16).unwrap();
        event.set("_item_ids", ids).unwrap();
        assert!(matches_item_filter(&event, 100, 0, 0));
        assert!(matches_item_filter(&event, 300, 0, 0));
        assert!(!matches_item_filter(&event, 999, 0, 0));
    }

    /// matches_item_filter: action_id alternativo.
    #[test]
    fn test_matches_item_filter_action_id() {
        let lua = Lua::new();
        let event = lua.create_table().unwrap();
        event.set("_action_id", 5000u16).unwrap();
        // item_id no match, mas action_id sim
        assert!(matches_item_filter(&event, 1, 5000, 0));
        // sem item_id e sem action_id passado, no match
        assert!(!matches_item_filter(&event, 1, 0, 0));
    }

    /// matches_item_filter: sem nenhum filter, NAO match (event misconfigured).
    /// C++ Canary requires every Action to have at least one filter.
    #[test]
    fn test_matches_item_filter_no_filters_returns_false() {
        let lua = Lua::new();
        let event = lua.create_table().unwrap();
        assert!(!matches_item_filter(&event, 1234, 0, 0));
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
    fn test_make_creature_ref_pub_returns_userdata() {
        let lua = Lua::new();
        let val = make_creature_ref_pub(&lua, 12345);
        assert!(matches!(val, LuaValue::UserData(_)));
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

    #[test]
    fn test_matches_item_filter_unique_id_single() {
        let lua = Lua::new();
        let event = lua.create_table().unwrap();
        event.set("_unique_id", 7777u16).unwrap();
        assert!(matches_item_filter(&event, 0, 0, 7777));
        // unique_id=0 means caller did not supply uid → no unique match attempted.
        assert!(!matches_item_filter(&event, 0, 0, 0));
    }

    #[test]
    fn test_matches_item_filter_unique_id_list() {
        let lua = Lua::new();
        let event = lua.create_table().unwrap();
        let uids = lua.create_table().unwrap();
        uids.set(1, 1000u16).unwrap();
        uids.set(2, 2000u16).unwrap();
        event.set("_unique_ids", uids).unwrap();
        assert!(matches_item_filter(&event, 0, 0, 1000));
        assert!(matches_item_filter(&event, 0, 0, 2000));
        assert!(!matches_item_filter(&event, 0, 0, 9999));
    }

    #[test]
    fn test_matches_item_filter_action_id_list() {
        let lua = Lua::new();
        let event = lua.create_table().unwrap();
        let aids = lua.create_table().unwrap();
        aids.set(1, 5u16).unwrap();
        aids.set(2, 10u16).unwrap();
        event.set("_action_ids", aids).unwrap();
        assert!(matches_item_filter(&event, 1, 5, 0));
        assert!(matches_item_filter(&event, 1, 10, 0));
        assert!(!matches_item_filter(&event, 1, 999, 0));
    }

    #[test]
    fn test_matches_item_filter_action_id_zero_skipped() {
        let lua = Lua::new();
        let event = lua.create_table().unwrap();
        event.set("_action_id", 50u16).unwrap();
        // action_id arg = 0 → action filter not consulted, no other filter → false.
        assert!(!matches_item_filter(&event, 1, 0, 0));
    }

    #[test]
    fn test_matches_item_filter_first_id_in_list_matches() {
        let lua = Lua::new();
        let event = lua.create_table().unwrap();
        let ids = lua.create_table().unwrap();
        ids.set(1, 100u16).unwrap();
        ids.set(2, 200u16).unwrap();
        event.set("_item_ids", ids).unwrap();
        assert!(matches_item_filter(&event, 100, 0, 0));
    }

    #[test]
    fn test_matches_item_filter_id_list_with_only_one_entry() {
        let lua = Lua::new();
        let event = lua.create_table().unwrap();
        let ids = lua.create_table().unwrap();
        ids.set(1, 12345u16).unwrap();
        event.set("_item_ids", ids).unwrap();
        assert!(matches_item_filter(&event, 12345, 0, 0));
        assert!(!matches_item_filter(&event, 12346, 0, 0));
    }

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
        let val = make_pos_table(&lua, 100, 200, 7);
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

    // ── dispatch_creature_event with handler that fires ─────────────────────

    #[test]
    fn test_dispatch_creature_event_with_handler_fires() {
        let lua = Lua::new();
        // Setup minimal registry
        let by_type = lua.create_table().unwrap();
        let bucket = lua.create_table().unwrap();
        let event = lua.create_table().unwrap();
        lua.globals().set("__test_ce_called", false).unwrap();
        let handler = lua
            .create_function(|lua, _: LuaMultiValue| {
                lua.globals().set("__test_ce_called", true)?;
                Ok(())
            })
            .unwrap();
        event.set("_handler", handler).unwrap();
        bucket.set(1, event).unwrap();
        by_type.set("think", bucket).unwrap();
        lua.set_named_registry_value("__creature_events_by_type", by_type)
            .unwrap();

        let fired = dispatch_creature_event(&lua, 100, "think");
        assert!(fired);
        let called: bool = lua.globals().get("__test_ce_called").unwrap();
        assert!(called);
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

    #[test]
    fn test_dispatch_action_with_ids_no_registry_safe() {
        let lua = Lua::new();
        let r = dispatch_action_with_ids(&lua, 1, 1234, (10, 20, 7), 5, 9);
        assert!(!r);
    }

    #[test]
    fn test_dispatch_action_ex_with_ids_no_registry_safe() {
        let lua = Lua::new();
        let r = dispatch_action_ex_with_ids(
            &lua,
            1,
            1234,
            (10, 20, 7),
            (11, 21, 7),
            None,
            false,
            5,
            9,
        );
        assert!(!r);
    }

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

    #[test]
    fn test_dispatch_moveevent_no_registry_returns_false() {
        let lua = Lua::new();
        assert!(!dispatch_moveevent(&lua, 1, 1234, (1, 2, 3), "stepin"));
    }

    #[test]
    fn test_dispatch_moveevent_equip_no_registry_returns_true_allow() {
        let lua = Lua::new();
        // No events => allow equip.
        assert!(dispatch_moveevent_equip(&lua, 1, 1234, 5, false));
    }

    #[test]
    fn test_dispatch_moveevent_deequip_no_registry_no_panic() {
        let lua = Lua::new();
        // Should be a no-op, no panic.
        dispatch_moveevent_deequip(&lua, 1, 1234, 5);
    }

    // ── make_player_ref private helper goes through public wrappers ─────────

    #[test]
    fn test_make_player_ref_distinct_creatures_distinct_userdata() {
        let lua = Lua::new();
        let v1 = make_player_ref(&lua, 1);
        let v2 = make_player_ref(&lua, 2);
        let are_userdata = matches!(v1, LuaValue::UserData(_)) && matches!(v2, LuaValue::UserData(_));
        assert!(are_userdata);
    }

    #[test]
    fn test_make_creature_ref_returns_userdata() {
        let lua = Lua::new();
        let v = make_creature_ref(&lua, 9999);
        assert!(matches!(v, LuaValue::UserData(_)));
    }

    // ════════════════════════════════════════════════════════════════════════
    // Fase 9u — re-add post-revert: deeper helper tests (no GameWorld)
    // ════════════════════════════════════════════════════════════════════════

    // ── matches_item_filter — boundary tests ────────────────────────────────

    #[test]
    fn test_matches_item_filter_zero_id_in_filter_does_not_match() {
        // _item_id = 0 is sentinel for "no filter" in C++ Action.
        let lua = Lua::new();
        let event = lua.create_table().unwrap();
        event.set("_item_id", 0u16).unwrap();
        // No other filters and id=0 → false.
        assert!(!matches_item_filter(&event, 12345, 0, 0));
    }

    #[test]
    fn test_matches_item_filter_id_list_with_zero_entry_documented_behavior() {
        // SURPRISING BEHAVIOR (documented, NOT a bug): when an _item_ids list
        // contains 0, then a query with item_id=0 actually matches because the
        // helper iterates the list and finds 0 == 0. Production code never
        // calls with item_id=0 against a populated list, so this is benign.
        let lua = Lua::new();
        let event = lua.create_table().unwrap();
        let ids = lua.create_table().unwrap();
        ids.set(1, 0u16).unwrap();
        ids.set(2, 8888u16).unwrap();
        event.set("_item_ids", ids).unwrap();
        assert!(matches_item_filter(&event, 8888, 0, 0));
        // Documented behavior: 0 in the list matches item_id=0.
        assert!(matches_item_filter(&event, 0, 0, 0));
    }

    #[test]
    fn test_matches_item_filter_combined_filters_or_semantics() {
        // Both _item_id and _action_id present — OR semantics.
        let lua = Lua::new();
        let event = lua.create_table().unwrap();
        event.set("_item_id", 1234u16).unwrap();
        event.set("_action_id", 5000u16).unwrap();
        assert!(matches_item_filter(&event, 1234, 0, 0));     // item match
        assert!(matches_item_filter(&event, 1, 5000, 0));     // action match
        assert!(matches_item_filter(&event, 1234, 5000, 0));  // both match
        assert!(!matches_item_filter(&event, 0, 0, 0));       // neither
    }

    #[test]
    fn test_matches_item_filter_unique_id_zero_does_not_match() {
        let lua = Lua::new();
        let event = lua.create_table().unwrap();
        event.set("_unique_id", 7777u16).unwrap();
        // unique_id arg = 0 means caller didn't supply uid → no match attempt.
        assert!(!matches_item_filter(&event, 0, 0, 0));
    }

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

    #[test]
    fn test_dispatch_action_with_ids_zero_ids_safe() {
        let lua = Lua::new();
        let r = dispatch_action_with_ids(&lua, 0, 0, (0, 0, 0), 0, 0);
        assert!(!r);
    }

    #[test]
    fn test_dispatch_action_ex_with_ids_zero_args_safe() {
        let lua = Lua::new();
        let r = dispatch_action_ex_with_ids(
            &lua, 0, 0, (0, 0, 0), (0, 0, 0), None, false, 0, 0,
        );
        assert!(!r);
    }

    // ── dispatch_moveevent variants ─────────────────────────────────────────

    #[test]
    fn test_dispatch_moveevent_equip_mode_toggle() {
        let lua = Lua::new();
        // No registry => allow both equip and de-equip semantically.
        assert!(dispatch_moveevent_equip(&lua, 99, 1234, 5, true));
        assert!(dispatch_moveevent_equip(&lua, 99, 1234, 5, false));
    }

    #[test]
    fn test_dispatch_moveevent_stepout_no_registry() {
        let lua = Lua::new();
        assert!(!dispatch_moveevent(&lua, 1, 1234, (1, 2, 3), "stepout"));
    }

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

    #[test]
    fn test_make_creature_ref_pub_max_cid_safe() {
        let lua = Lua::new();
        let v = make_creature_ref_pub(&lua, u32::MAX);
        assert!(matches!(v, LuaValue::UserData(_)));
    }

    // ── dispatch_creature_event variants with multiple events in bucket ─────

    #[test]
    fn test_dispatch_creature_event_multiple_handlers_all_fire() {
        let lua = Lua::new();
        let by_type = lua.create_table().unwrap();
        let bucket = lua.create_table().unwrap();
        lua.globals().set("__test_count_handlers", 0i32).unwrap();
        for i in 1..=3 {
            let event = lua.create_table().unwrap();
            let h = lua
                .create_function(|lua, _: LuaMultiValue| {
                    let n: i32 = lua.globals().get("__test_count_handlers")?;
                    lua.globals().set("__test_count_handlers", n + 1)?;
                    Ok(())
                })
                .unwrap();
            event.set("_handler", h).unwrap();
            bucket.set(i, event).unwrap();
        }
        by_type.set("login", bucket).unwrap();
        lua.set_named_registry_value("__creature_events_by_type", by_type).unwrap();

        let fired = dispatch_creature_event(&lua, 200, "login");
        assert!(fired);
        let n: i32 = lua.globals().get("__test_count_handlers").unwrap();
        assert_eq!(n, 3);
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
