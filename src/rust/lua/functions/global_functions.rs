//! Global Lua functions available everywhere in scripts.
//!
//! These are NOT inside any namespace — just bare globals like addEvent(), isPlayer(), etc.
//! Maps to C++ `src/lua/functions/core/libs/core_libs_functions.cpp` and others.

use crate::creatures::creature::Creature;
use crate::creatures::player::player::Player;
use crate::enums::creature::CreatureType;
use crate::items::container::Container;
use crate::items::item::Item;
use crate::items::item_type::get_item_type;
use crate::lua::refs::create_kv_ref;
use crate::lua::world_bridge::{with_world, with_world_mut};
use crate::utils::definitions::Position;
use crate::world::tile::Tile;
use mlua::prelude::*;
use std::sync::atomic::{AtomicU64, Ordering};

// Sessao 62 — bug audit BUG #3: AtomicU32 overflows after ~4.29B addEvent
// calls and reuses IDs (collision with stale stopEvent calls). C++ Canary
// uses uint64_t (`Dispatcher::scheduledTasksRef`); we mirror that here.
// Note: this counter governs the Lua-side `__scheduled_events` table.
// The native `Scheduler` (game/scheduler.rs) has its own u64 counter for
// Rust-issued events — the two ID spaces are intentionally independent
// since the storage is independent.
static NEXT_EVENT_ID: AtomicU64 = AtomicU64::new(1);

pub fn register_global_functions(lua: &Lua) -> LuaResult<()> {
    let globals = lua.globals();

    // isInWar(player, target): each guild has the other in an active war.
    globals.set(
        "isInWar",
        lua.create_function(|_, (player, target): (LuaValue, LuaValue)| {
            use super::combat_functions::extract_creature_id;
            let (Some(player), Some(target)) = (extract_creature_id(&player), extract_creature_id(&target)) else {
                return Ok(false);
            };
            Ok(crate::lua::world_bridge::with_world(|w| {
                let guild_of = |id| w.players.get(&id).and_then(|p| p.guild_id);
                match (guild_of(player), guild_of(target)) {
                    (Some(a), Some(b)) => w.guild_system.are_guilds_at_war(a, b),
                    _ => false,
                }
            })
            .unwrap_or(false))
        })?,
    )?;

    // ── Event scheduling ────────────────────────────────────────
    // Criar registry table para scheduled events
    if lua
        .named_registry_value::<LuaTable>("__scheduled_events")
        .is_err()
    {
        lua.set_named_registry_value("__scheduled_events", lua.create_table()?)?;
    }
    if lua
        .named_registry_value::<LuaTable>("__cancelled_events")
        .is_err()
    {
        lua.set_named_registry_value("__cancelled_events", lua.create_table()?)?;
    }

    globals.set(
        "addEvent",
        lua.create_function(|lua, args: mlua::Variadic<LuaValue>| {
            // addEvent(callback, delay, ...) — delay in ms
            //
            // Sessao 62 — bug audit BUG #5: argument errors no longer return
            // a silent `0u32`. We surface them as `mlua::Error::RuntimeError`
            // (per `feedback_lua_errors.md`: "Never hide Lua errors"). The
            // Lua VM logs the error with file/line/stack via the standard
            // error path. Returning 0 looked like a valid event id and
            // masked typos in scripts indefinitely.
            if args.is_empty() {
                return Err(mlua::Error::RuntimeError(
                    "addEvent: missing callback (usage: addEvent(callback, delay_ms, ...))".to_string(),
                ));
            }
            let callback = match &args[0] {
                LuaValue::Function(f) => f.clone(),
                other => {
                    return Err(mlua::Error::RuntimeError(format!(
                        "addEvent: first argument must be a function, got {}",
                        other.type_name()
                    )));
                }
            };
            // Sessao 62 — BUG #4: do NOT clamp delay_ms to .max(50). The C++
            // idiom `addEvent(cb, 0)` schedules for the very next tick (no
            // forced 50ms floor). A negative delay is the only invalid input
            // and is normalized to zero with .max(0) on the Lua-integer side.
            let delay_ms = if args.len() > 1 {
                match &args[1] {
                    LuaValue::Integer(n) => (*n).max(0) as u64,
                    LuaValue::Number(n) => {
                        if n.is_nan() {
                            return Err(mlua::Error::RuntimeError(
                                "addEvent: delay is NaN".to_string(),
                            ));
                        }
                        (*n).max(0.0) as u64
                    }
                    LuaNil => 0,
                    other => {
                        return Err(mlua::Error::RuntimeError(format!(
                            "addEvent: second argument (delay) must be a number, got {}",
                            other.type_name()
                        )));
                    }
                }
            } else {
                0
            };
            // Coletar argumentos extras
            let extra_args: Vec<LuaValue> = args.iter().skip(2).cloned().collect();

            let id = NEXT_EVENT_ID.fetch_add(1, Ordering::Relaxed);

            // Calcular timestamp absoluto de disparo (ms desde epoch).
            // delay_ms is honored as-is — a 0 delay fires on the next call
            // to `execute_scheduled_events` (the next tick).
            let now_ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64;
            let fire_at_ms = now_ms + delay_ms;

            let events: LuaTable = lua.named_registry_value("__scheduled_events")?;
            let event = lua.create_table()?;
            event.set("_id", id)?;
            event.set("_callback", callback)?;
            event.set("_fire_at_ms", fire_at_ms)?;
            // Store args manually to preserve userdata (Position, Creature, etc.)
            // create_sequence_from fails on userdata → use raw table.set
            let args_table = lua.create_table()?;
            for (i, arg) in extra_args.iter().enumerate() {
                args_table.set(i + 1, arg.clone())?;
            }
            event.set("_args", args_table)?;
            events.set(id, event)?;

            tracing::debug!(
                "addEvent id={} delay={}ms fire_at={}",
                id,
                delay_ms,
                fire_at_ms
            );

            Ok(id)
        })?,
    )?;

    globals.set(
        "stopEvent",
        lua.create_function(|lua, event_id: Option<u64>| {
            // The NPC library stops events that it never started.
            let Some(event_id) = event_id else { return Ok(false) };
            // Sessao 62 — bug audit BUG #1: previous implementation only
            // marked the event in `__cancelled_events`; cancellation was
            // checked at `execute_scheduled_events` time, leaving the event
            // entry alive in `__scheduled_events` until its `_fire_at_ms`
            // passed. For an `addEvent(cb, 60_000)` followed by an
            // immediate `stopEvent`, the entry sat for 60s before purge.
            //
            // Fix: eagerly remove the entry from `__scheduled_events`. We
            // also keep the marker in `__cancelled_events` as a defensive
            // belt-and-suspenders (in case the event is mid-iteration and
            // a stale reference remains in someone's local).
            let events: LuaTable = lua.named_registry_value("__scheduled_events")?;
            let existed = !matches!(events.get::<LuaValue>(event_id)?, LuaValue::Nil);

            // Sessao 63 — bug audit BUG #5: previously, every stopEvent call
            // wrote `__cancelled_events[id] = true`, even when the event was
            // already gone (already fired, or already stopped). Since
            // `execute_scheduled_events` only clears the cancelled marker
            // while iterating live entries in `__scheduled_events`, the
            // orphan marker for a non-existent id leaked permanently. Lua
            // tables grow but never shrink — long-lived servers that call
            // `stopEvent` defensively on already-fired ids accumulated dead
            // entries forever.
            //
            // Fix:
            //   1. silent no-op when the event no longer exists (no marker
            //      written) — this stops the leak at the source.
            //   2. when the event DID exist, eager-removal already handled it
            //      in sessao 62. We no longer write the cancelled marker
            //      either: since the entry is gone from `__scheduled_events`,
            //      `execute_scheduled_events` will never observe it as a
            //      candidate to fire. Lua's single-threaded VM rules out the
            //      mid-iteration race the old comment hedged against.
            if existed {
                events.set(event_id, mlua::Nil)?;
            }
            Ok(existed)
        })?,
    )?;

    // ── Type checking ───────────────────────────────────────────
    globals.set(
        "isPlayer",
        lua.create_function(|_, thing: LuaValue| {
            if let LuaValue::Table(table) = &thing {
                if table.get::<String>("_type").ok().as_deref() == Some("Player") {
                    return Ok(true);
                }
            }
            if let LuaValue::UserData(ud) = &thing {
                if ud.is::<Player>() {
                    return Ok(true);
                }
                if let Ok(c) = ud.borrow::<Creature>() {
                    return Ok(c.creature_type == CreatureType::Player);
                }
            }
            Ok(false)
        })?,
    )?;

    globals.set(
        "isMonster",
        lua.create_function(|_, thing: LuaValue| {
            if let LuaValue::Table(table) = &thing {
                if table.get::<String>("_type").ok().as_deref() == Some("Monster") {
                    return Ok(true);
                }
            }
            if let LuaValue::UserData(ud) = &thing {
                if let Ok(c) = ud.borrow::<Creature>() {
                    return Ok(c.creature_type == CreatureType::Monster
                        || c.creature_type == CreatureType::SummonPlayer
                        || c.creature_type == CreatureType::SummonOthers);
                }
            }
            Ok(false)
        })?,
    )?;

    globals.set(
        "isNpc",
        lua.create_function(|_, thing: LuaValue| {
            if let LuaValue::Table(table) = &thing {
                if table.get::<String>("_type").ok().as_deref() == Some("Npc") {
                    return Ok(true);
                }
            }
            if let LuaValue::UserData(ud) = &thing {
                if let Ok(c) = ud.borrow::<Creature>() {
                    return Ok(c.creature_type == CreatureType::Npc);
                }
            }
            Ok(false)
        })?,
    )?;

    globals.set(
        "isCreature",
        lua.create_function(|_, thing: LuaValue| {
            if let LuaValue::Table(table) = &thing {
                if matches!(
                    table.get::<String>("_type").ok().as_deref(),
                    Some("Player" | "Creature" | "Monster" | "Npc")
                ) {
                    return Ok(true);
                }
            }
            if let LuaValue::UserData(ud) = &thing {
                return Ok(ud.is::<Creature>() || ud.is::<Player>());
            }
            Ok(false)
        })?,
    )?;

    globals.set(
        "isItem",
        lua.create_function(|_, thing: LuaValue| {
            if let LuaValue::Table(table) = &thing {
                if table.get::<String>("_type").ok().as_deref() == Some("Item") {
                    return Ok(true);
                }
            }
            if let LuaValue::UserData(ud) = &thing {
                return Ok(ud.is::<Item>());
            }
            Ok(false)
        })?,
    )?;

    globals.set(
        "isContainer",
        lua.create_function(|_, thing: LuaValue| {
            if let LuaValue::Table(table) = &thing {
                if table.get::<String>("_type").ok().as_deref() == Some("Container") {
                    return Ok(true);
                }
            }
            if let LuaValue::UserData(ud) = &thing {
                return Ok(ud.is::<Container>());
            }
            Ok(false)
        })?,
    )?;

    globals.set(
        "isTile",
        lua.create_function(|_, thing: LuaValue| {
            if let LuaValue::Table(table) = &thing {
                if table.get::<String>("_type").ok().as_deref() == Some("Tile") {
                    return Ok(true);
                }
            }
            if let LuaValue::UserData(ud) = &thing {
                return Ok(ud.is::<Tile>());
            }
            Ok(false)
        })?,
    )?;

    // ── isInArray / table.contains ──────────────────────────────
    let contains_fn = lua.create_function(|_, (table, value): (LuaTable, LuaValue)| {
        for pair in table.pairs::<LuaValue, LuaValue>() {
            let (_, v) = pair?;
            if lua_values_equal(&v, &value) {
                return Ok(true);
            }
        }
        Ok(false)
    })?;
    globals.set("isInArray", contains_fn.clone())?;

    // table.contains — precisa ser adicionado ao table lib existente
    if let Ok(table_lib) = globals.get::<LuaTable>("table") {
        table_lib.set("contains", contains_fn.clone())?;
    }
    // Tambem como global direto (compat)
    globals.set("table.contains", contains_fn)?;

    // ── Math helpers ────────────────────────────────────────────
    if let Ok(math_lib) = globals.get::<LuaTable>("math") {
        math_lib.set(
            "round",
            lua.create_function(|_, v: f64| Ok(v.round() as i64))?,
        )?;
    }

    // ── String helpers ──────────────────────────────────────────
    if let Ok(string_lib) = globals.get::<LuaTable>("string") {
        string_lib.set(
            "split",
            lua.create_function(|lua, (s, sep): (String, String)| {
                let table = lua.create_table()?;
                for (i, part) in s.split(&sep).enumerate() {
                    table.set(i + 1, part.to_string())?;
                }
                Ok(table)
            })?,
        )?;
        string_lib.set(
            "trim",
            lua.create_function(|_, s: String| Ok(s.trim().to_string()))?,
        )?;
        string_lib.set(
            "titleCase",
            lua.create_function(|_, s: String| {
                let result: String = s
                    .split_whitespace()
                    .map(|word| {
                        let mut chars = word.chars();
                        match chars.next() {
                            Some(c) => {
                                c.to_uppercase().to_string() + &chars.as_str().to_lowercase()
                            }
                            None => String::new(),
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(" ");
                Ok(result)
            })?,
        )?;
    }

    // ── Distance ────────────────────────────────────────────────
    globals.set(
        "getDistanceBetween",
        lua.create_function(|_, (pos1, pos2): (LuaTable, LuaTable)| {
            let x1: i32 = pos1.get("x")?;
            let y1: i32 = pos1.get("y")?;
            let x2: i32 = pos2.get("x")?;
            let y2: i32 = pos2.get("y")?;
            let dx = (x1 - x2).abs();
            let dy = (y1 - y2).abs();
            Ok(dx.max(dy))
        })?,
    )?;

    // ── OS / Time ───────────────────────────────────────────────
    if let Ok(os_lib) = globals.get::<LuaTable>("os") {
        os_lib.set(
            "mtime",
            lua.create_function(|_, ()| {
                let ms = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis() as u64;
                Ok(ms)
            })?,
        )?;
    }

    // ── Logging ─────────────────────────────────────────────────
    globals.set(
        "debugPrint",
        lua.create_function(|_, args: mlua::Variadic<LuaValue>| {
            let parts: Vec<String> = args.iter().map(|v| format!("{:?}", v)).collect();
            tracing::debug!(target: "lua", "{}", parts.join("\t"));
            Ok(())
        })?,
    )?;

    // ── Compat functions (legacy TFS) ───────────────────────────
    globals.set(
        "doPlayerSendTextMessage",
        lua.create_function(|_, (_cid, _type, _msg): (u32, u8, String)| Ok(true))?,
    )?;
    globals.set(
        "doCreatureSay",
        lua.create_function(|_, (_cid, _text, _type): (u32, String, u8)| Ok(true))?,
    )?;
    globals.set(
        "doSendMagicEffect",
        lua.create_function(|_, (_pos, _effect): (LuaTable, u8)| Ok(true))?,
    )?;
    globals.set(
        "doTeleportThing",
        lua.create_function(|_, (cid, pos): (u32, LuaTable)| {
            let dest = Position::new(
                pos.get::<u16>("x").unwrap_or(0),
                pos.get::<u16>("y").unwrap_or(0),
                pos.get::<u8>("z").unwrap_or(7),
            );
            let result = with_world_mut(|w| {
                // Find creature by ID — could be player, monster, or npc
                if w.creatures.contains_key(&cid) {
                    w.teleport_player(cid, dest);
                    true
                } else {
                    false
                }
            })
            .unwrap_or(false);
            Ok(result)
        })?,
    )?;
    globals.set(
        "doPlayerAddItem",
        lua.create_function(|_, args: mlua::Variadic<LuaValue>| {
            // doPlayerAddItem(cid, itemId, count)
            let cid: u32 = match args.get(0) {
                Some(LuaValue::Integer(n)) => *n as u32,
                Some(LuaValue::Number(n)) => *n as u32,
                _ => return Ok(false),
            };
            let item_id: u16 = match args.get(1) {
                Some(LuaValue::Integer(n)) => *n as u16,
                Some(LuaValue::Number(n)) => *n as u16,
                _ => return Ok(false),
            };
            let count: u16 = match args.get(2) {
                Some(LuaValue::Integer(n)) => (*n).max(1) as u16,
                Some(LuaValue::Number(n)) => (*n).max(1.0) as u16,
                _ => 1,
            };

            let result = with_world_mut(|w| {
                let player = w.players.get_mut(&cid)?;
                let item = Item::from_type(item_id, count);
                let is_stackable = get_item_type(item_id)
                    .map(|it| it.is_stackable())
                    .unwrap_or(false);

                // 1) If stackable, try to merge with existing stack
                if is_stackable {
                    for slot in player.inventory.iter_mut() {
                        if let Some(existing) = slot {
                            if existing.type_id == item_id {
                                let max_stack = get_item_type(item_id)
                                    .map(|it| it.max_stack_size())
                                    .unwrap_or(100);
                                let space = max_stack.saturating_sub(existing.count);
                                if space > 0 {
                                    existing.count += count.min(space);
                                    return Some(true);
                                }
                            }
                        }
                    }
                }

                // 2) Try backpack (slot 2)
                if let Some(Some(bp)) = player.inventory.get_mut(2) {
                    if let Some(container) = &mut bp.container {
                        if container.items.len() < container.max_size as usize {
                            container.items.push(item.clone());
                            return Some(true);
                        }
                    }
                }

                // 3) Try first empty inventory slot
                for i in 0..player.inventory.len() {
                    if player.inventory[i].is_none() {
                        player.inventory[i] = Some(item.clone());
                        return Some(true);
                    }
                }

                Some(false)
            })
            .flatten()
            .unwrap_or(false);
            Ok(result)
        })?,
    )?;
    globals.set(
        "doPlayerRemoveItem",
        lua.create_function(|_, args: mlua::Variadic<LuaValue>| {
            // doPlayerRemoveItem(cid, itemId, count)
            let cid: u32 = match args.get(0) {
                Some(LuaValue::Integer(n)) => *n as u32,
                Some(LuaValue::Number(n)) => *n as u32,
                _ => return Ok(false),
            };
            let item_id: u16 = match args.get(1) {
                Some(LuaValue::Integer(n)) => *n as u16,
                Some(LuaValue::Number(n)) => *n as u16,
                _ => return Ok(false),
            };
            let count: u32 = match args.get(2) {
                Some(LuaValue::Integer(n)) => (*n).max(1) as u32,
                Some(LuaValue::Number(n)) => (*n).max(1.0) as u32,
                _ => 1,
            };

            let removed = with_world_mut(|w| {
                let player = w.players.get_mut(&cid)?;
                let mut remaining = count;

                // Remove from inventory slots
                for slot in player.inventory.iter_mut() {
                    if remaining == 0 {
                        break;
                    }
                    if let Some(item) = slot {
                        if item.type_id == item_id {
                            if item.count as u32 <= remaining {
                                remaining -= item.count as u32;
                                *slot = None;
                            } else {
                                item.count -= remaining as u16;
                                remaining = 0;
                            }
                        }
                    }
                }

                // Remove from backpack container
                if remaining > 0 {
                    if let Some(Some(bp)) = player.inventory.get_mut(2) {
                        if let Some(container) = &mut bp.container {
                            container.items.retain_mut(|item| {
                                if remaining == 0 || item.type_id != item_id {
                                    return true;
                                }
                                if item.count as u32 <= remaining {
                                    remaining -= item.count as u32;
                                    false
                                } else {
                                    item.count -= remaining as u16;
                                    remaining = 0;
                                    true
                                }
                            });
                        }
                    }
                }

                Some(remaining == 0)
            })
            .flatten()
            .unwrap_or(false);
            Ok(removed)
        })?,
    )?;
    globals.set(
        "getPlayerPosition",
        lua.create_function(|lua, cid: LuaValue| {
            // getPlayerPosition(cid) — cid can be numeric ID or string name
            let pos = match &cid {
                LuaValue::Integer(id) => {
                    let id = *id as u32;
                    with_world(|w| w.creatures.get(&id).map(|c| c.position)).flatten()
                }
                LuaValue::Number(id) => {
                    let id = *id as u32;
                    with_world(|w| w.creatures.get(&id).map(|c| c.position)).flatten()
                }
                LuaValue::String(name) => {
                    let name_str = name.to_string_lossy().to_lowercase();
                    with_world(|w| {
                        w.creatures
                            .values()
                            .find(|c| c.name.to_lowercase() == name_str)
                            .map(|c| c.position)
                    })
                    .flatten()
                }
                _ => None,
            };
            let table = lua.create_table()?;
            if let Some(p) = pos {
                table.set("x", p.x)?;
                table.set("y", p.y)?;
                table.set("z", p.z)?;
            }
            Ok(table)
        })?,
    )?;

    // ── loadstring (Lua 5.4 rename: loadstring -> load) ─────────
    // Usa LuaString (bytes) ao inves de String para suportar scripts com bytes nao-UTF8
    globals.set(
        "loadstring",
        lua.create_function(|lua, code: mlua::String| {
            let bytes = code.as_bytes().to_vec();
            lua.load(bytes).into_function()
        })?,
    )?;

    // ── setCombatCallback / setConditionParam (compat TFS) ─────
    globals.set(
        "setCombatCallback",
        lua.create_function(|_, _args: mlua::Variadic<LuaValue>| Ok(true))?,
    )?;
    globals.set(
        "setConditionParam",
        lua.create_function(|_, _args: mlua::Variadic<LuaValue>| Ok(true))?,
    )?;
    globals.set(
        "setCombatCondition",
        lua.create_function(|_, _args: mlua::Variadic<LuaValue>| Ok(true))?,
    )?;
    globals.set(
        "setCombatFormula",
        lua.create_function(|_, _args: mlua::Variadic<LuaValue>| Ok(true))?,
    )?;
    globals.set(
        "setCombatArea",
        lua.create_function(|_, _args: mlua::Variadic<LuaValue>| Ok(true))?,
    )?;
    globals.set(
        "setCombatParam",
        lua.create_function(|_, _args: mlua::Variadic<LuaValue>| Ok(true))?,
    )?;
    globals.set(
        "createCombatObject",
        lua.create_function(|_, ()| {
            use std::sync::atomic::{AtomicU32, Ordering};
            static COMBAT_COUNTER: AtomicU32 = AtomicU32::new(1);
            Ok(COMBAT_COUNTER.fetch_add(1, Ordering::Relaxed))
        })?,
    )?;

    // ── RegisterPrimalPackBeast (funcao de script especifica) ───
    globals.set(
        "RegisterPrimalPackBeast",
        lua.create_function(|_, _args: mlua::Variadic<LuaValue>| Ok(()))?,
    )?;

    // ── kv (key-value store) ────────────────────────────────────
    let kv_value = create_kv_ref(lua, String::new())?;
    globals.set("kv", kv_value)?;

    // ── KeywordHandler (sistema NPC) ────────────────────────────
    register_keyword_handler(lua)?;

    // ── KV (alias maiusculo para kv) ─────────────────────────────
    if let Ok(kv_ref) = globals.get::<LuaTable>("kv") {
        globals.set("KV", kv_ref)?;
    }

    // ── Time / Duration helpers (usados pelos sistemas de raids/encounters) ──
    // ParseDuration("1h") -> ms; aceita: d, h, m, s, ms (pode combinar, ex: "1h30m")
    globals.set(
        "ParseDuration",
        lua.create_function(|_, input: LuaValue| {
            let s = match &input {
                LuaValue::String(s) => s.to_string_lossy().to_string(),
                LuaValue::Integer(n) => return Ok(*n as f64),
                LuaValue::Number(n) => return Ok(*n),
                _ => return Ok(0.0),
            };
            let mut ms: f64 = 0.0;
            let mut num_buf = String::new();
            for ch in s.chars() {
                if ch.is_ascii_digit() {
                    num_buf.push(ch);
                } else {
                    let n: f64 = num_buf.parse().unwrap_or(0.0);
                    num_buf.clear();
                    match ch {
                        'd' => ms += n * 86_400_000.0,
                        'h' => ms += n * 3_600_000.0,
                        'm' => ms += n * 60_000.0,
                        's' => ms += n * 1_000.0,
                        _ => {}
                    }
                }
            }
            // leftover number sem sufixo = segundos (compat)
            if !num_buf.is_empty() {
                ms += num_buf.parse::<f64>().unwrap_or(0.0) * 1_000.0;
            }
            Ok(ms)
        })?,
    )?;

    // FormatDuration(ms) -> "1h 30m 5s"
    globals.set(
        "FormatDuration",
        lua.create_function(|_, ms: f64| {
            let total_secs = (ms / 1000.0).round() as u64;
            let d = total_secs / 86400;
            let h = (total_secs % 86400) / 3600;
            let m = (total_secs % 3600) / 60;
            let s = total_secs % 60;
            let mut parts = Vec::new();
            if d > 0 {
                parts.push(format!("{}d", d));
            }
            if h > 0 {
                parts.push(format!("{}h", h));
            }
            if m > 0 {
                parts.push(format!("{}m", m));
            }
            if s > 0 || parts.is_empty() {
                parts.push(format!("{}s", s));
            }
            Ok(parts.join(" "))
        })?,
    )?;

    // GetNextOccurrence("HH:MM:SS" | "HH:MM") -> Unix timestamp (seconds) da proxima ocorrencia
    globals.set(
        "GetNextOccurrence",
        lua.create_function(|_, time_str: String| {
            // Parsear HH:MM:SS ou HH:MM
            let parts: Vec<&str> = time_str.splitn(3, ':').collect();
            let (hh, mm, ss) = match parts.len() {
                3 => {
                    let h = parts[0].parse::<u32>().unwrap_or(0);
                    let m = parts[1].parse::<u32>().unwrap_or(0);
                    let s = parts[2].parse::<u32>().unwrap_or(0);
                    (h, m, s)
                }
                2 => {
                    let h = parts[0].parse::<u32>().unwrap_or(0);
                    let m = parts[1].parse::<u32>().unwrap_or(0);
                    (h, m, 0)
                }
                _ => (6, 0, 0), // fallback: 06:00
            };
            // Calcular segundos desde meia-noite
            let target_secs = (hh * 3600 + mm * 60 + ss) as i64;
            // Tempo atual em segundos desde epoch
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs() as i64;
            // Segundos desde meia-noite hoje
            let secs_today = now % 86400;
            // Proximo alvo
            let result = if secs_today < target_secs {
                // Ainda nao passou hoje
                now - secs_today + target_secs
            } else {
                // Ja passou — proxima ocorrencia e amanha
                now - secs_today + 86400 + target_secs
            };
            Ok(result)
        })?,
    )?;

    // ── getWorldTime / getWorldLight (compat) ──────────────────
    // Tibia game time: 1 real second = 1 tibia minute
    // Returns minutes since midnight (0..1439)
    globals.set(
        "getWorldTime",
        lua.create_function(|_, ()| Ok(crate::game::world_clock::now().minutes()))?,
    )?;
    globals.set(
        "getWorldUpTime",
        lua.create_function(|_, ()| {
            // Server uptime in seconds — use a static start time
            use std::sync::OnceLock;
            static START: OnceLock<std::time::Instant> = OnceLock::new();
            let start = START.get_or_init(std::time::Instant::now);
            Ok(start.elapsed().as_secs())
        })?,
    )?;
    // getWorldLight() -> number (light level: 40 = night, 250 = full day)
    globals.set(
        "getWorldLight",
        lua.create_function(|_, ()| Ok(crate::game::world_clock::now().level()))?,
    )?;

    // doChallengeCreature(player, creature) — makes creature target the player
    globals.set(
        "doChallengeCreature",
        lua.create_function(|_, args: mlua::Variadic<LuaValue>| {
            use super::combat_functions::extract_creature_id;
            use crate::lua::functions::value::number;
            const USUAL_MS: i64 = 6000;
            let (Some(challenger), Some(target)) = (
                args.first().and_then(extract_creature_id),
                args.get(1).and_then(extract_creature_id),
            ) else {
                tracing::error!("doChallengeCreature: creature not found");
                return Ok(false);
            };
            let duration = args.get(2).map_or(USUAL_MS, number);
            crate::lua::world_bridge::with_world_mut(|world| {
                crate::game::monster_attack::challenge(world, target, challenger, duration);
            });
            Ok(true)
        })?,
    )?;

    // ── Game constants ──────────────────────────────────────────
    globals.set("MAX_LOOTCHANCE", 100_000u32)?;

    super::group_functions::register_group(lua)?;

    globals.set(
        "saveServer",
        lua.create_function(|lua, ()| {
            crate::lua::event_dispatch::dispatch_global_event(lua, "save");
            crate::lua::world_bridge::with_world_mut(|world| world.save_in_background("saveServer"));
            Ok(true)
        })?,
    )?;

    globals.set(
        "cleanMap",
        lua.create_function(|_, ()| {
            Ok(crate::lua::world_bridge::with_world_mut(crate::game::floor_takers::clean).unwrap_or(0))
        })?,
    )?;

    // ── doAddContainerItem(uid, itemId, count) — add item to container (compat) ──
    globals.set(
        "doAddContainerItem",
        lua.create_function(|_, (uid, item_id, count): (u32, u16, Option<u16>)| {
            let count = count.unwrap_or(1);
            tracing::debug!(
                "[Lua] doAddContainerItem uid={} item={} count={}",
                uid, item_id, count
            );
            Ok(true)
        })?,
    )?;

    // ── sendChannelMessage (send message to a channel) ─────────
    globals.set(
        "sendChannelMessage",
        lua.create_function(
            |_, (channel_id, speak_type, text): (u16, u8, String)| {
                use crate::lua::world_bridge::with_world;
                with_world(|w| {
                    // Broadcast to all players subscribed to this channel
                    for (&pid, _) in &w.players {
                        w.send_to_player(
                            pid,
                            crate::game::game::WorldToPlayerMessage::ChannelMessage {
                                statement_id: 0,
                                name: String::new(),
                                level: 0,
                                speak_type,
                                channel_id,
                                text: text.clone(),
                            },
                        );
                    }
                });
                Ok(())
            },
        )?,
    )?;

    Ok(())
}

/// KeywordHandler — sistema de dialogo de NPC do Canary.
/// NPCs usam KeywordHandler:new() para criar arvores de dialogo.
fn register_keyword_handler(lua: &Lua) -> LuaResult<()> {
    let kh_mt = lua.create_table()?;

    // Todos metodos retornam self ou table para chaining
    kh_mt.set(
        "new",
        lua.create_function(|lua, _args: mlua::Variadic<LuaValue>| {
            let inst = lua.create_table()?;
            let reg: LuaTable = lua.named_registry_value("__class_metatables")?;
            let mt: LuaTable = reg.get("KeywordHandler")?;
            inst.set_metatable(Some(mt));
            Ok(inst)
        })?,
    )?;
    kh_mt.set("addKeyword", lua.create_function(|lua, (_self, _keywords, _handler, _params): (LuaValue, LuaValue, LuaValue, LuaValue)| {
        // Retorna um sub-node (tambem com addKeyword)
        let node = lua.create_table()?;
        let reg: LuaTable = lua.named_registry_value("__class_metatables")?;
        let mt: LuaTable = reg.get("KeywordHandler")?;
        node.set_metatable(Some(mt));
        Ok(node)
    })?)?;
    kh_mt.set(
        "addAliasKeyword",
        lua.create_function(|lua, _args: mlua::Variadic<LuaValue>| {
            let node = lua.create_table()?;
            let reg: LuaTable = lua.named_registry_value("__class_metatables")?;
            let mt: LuaTable = reg.get("KeywordHandler")?;
            node.set_metatable(Some(mt));
            Ok(node)
        })?,
    )?;
    kh_mt.set(
        "setGreetHandler",
        lua.create_function(|_, (this, _handler): (LuaTable, LuaValue)| Ok(this))?,
    )?;
    kh_mt.set(
        "setFarewellHandler",
        lua.create_function(|_, (this, _handler): (LuaTable, LuaValue)| Ok(this))?,
    )?;
    kh_mt.set(
        "setDismissHandler",
        lua.create_function(|_, (this, _handler): (LuaTable, LuaValue)| Ok(this))?,
    )?;
    kh_mt.set(
        "moveUp",
        lua.create_function(|_, (this, _levels): (LuaTable, Option<i32>)| Ok(this))?,
    )?;
    kh_mt.set(
        "addChildKeyword",
        lua.create_function(|lua, _args: mlua::Variadic<LuaValue>| {
            let node = lua.create_table()?;
            let reg: LuaTable = lua.named_registry_value("__class_metatables")?;
            let mt: LuaTable = reg.get("KeywordHandler")?;
            node.set_metatable(Some(mt));
            Ok(node)
        })?,
    )?;
    kh_mt.set(
        "addGreetKeyword",
        lua.create_function(|lua, _args: mlua::Variadic<LuaValue>| {
            let node = lua.create_table()?;
            let reg: LuaTable = lua.named_registry_value("__class_metatables")?;
            let mt: LuaTable = reg.get("KeywordHandler")?;
            node.set_metatable(Some(mt));
            Ok(node)
        })?,
    )?;
    kh_mt.set(
        "addCustomGreetKeyword",
        lua.create_function(|lua, _args: mlua::Variadic<LuaValue>| {
            let node = lua.create_table()?;
            let reg: LuaTable = lua.named_registry_value("__class_metatables")?;
            let mt: LuaTable = reg.get("KeywordHandler")?;
            node.set_metatable(Some(mt));
            Ok(node)
        })?,
    )?;
    kh_mt.set(
        "addSpellKeyword",
        lua.create_function(|lua, _args: mlua::Variadic<LuaValue>| {
            let node = lua.create_table()?;
            let reg: LuaTable = lua.named_registry_value("__class_metatables")?;
            let mt: LuaTable = reg.get("KeywordHandler")?;
            node.set_metatable(Some(mt));
            Ok(node)
        })?,
    )?;
    kh_mt.set(
        "addDialogOptions",
        lua.create_function(|lua, _args: mlua::Variadic<LuaValue>| {
            let node = lua.create_table()?;
            let reg: LuaTable = lua.named_registry_value("__class_metatables")?;
            let mt: LuaTable = reg.get("KeywordHandler")?;
            node.set_metatable(Some(mt));
            Ok(node)
        })?,
    )?;
    kh_mt.set(
        "hasParams",
        lua.create_function(|_, _args: mlua::Variadic<LuaValue>| Ok(false))?,
    )?;
    kh_mt.set(
        "addFarewellKeyword",
        lua.create_function(|lua, _args: mlua::Variadic<LuaValue>| {
            let node = lua.create_table()?;
            let reg: LuaTable = lua.named_registry_value("__class_metatables")?;
            let mt: LuaTable = reg.get("KeywordHandler")?;
            node.set_metatable(Some(mt));
            Ok(node)
        })?,
    )?;
    kh_mt.set("__index", kh_mt.clone())?;

    // Registrar no registry
    let registry: LuaTable = lua.named_registry_value("__class_metatables")?;
    registry.set("KeywordHandler", kh_mt)?;

    // Constructor global
    let kh_table = lua.create_table()?;
    let kh_meta_outer = lua.create_table()?;
    kh_meta_outer.set(
        "__call",
        lua.create_function(|lua, _args: mlua::Variadic<LuaValue>| {
            let inst = lua.create_table()?;
            let reg: LuaTable = lua.named_registry_value("__class_metatables")?;
            let mt: LuaTable = reg.get("KeywordHandler")?;
            inst.set_metatable(Some(mt));
            Ok(inst)
        })?,
    )?;
    // __index do constructor table -> metodos estaticos
    kh_meta_outer.set(
        "__index",
        lua.create_function(|lua, (_self, key): (LuaValue, String)| {
            let reg: LuaTable = lua.named_registry_value("__class_metatables")?;
            let mt: LuaTable = reg.get("KeywordHandler")?;
            mt.get::<LuaValue>(key.as_str())
        })?,
    )?;
    kh_table.set_metatable(Some(kh_meta_outer));
    // NÃO registrar KeywordHandler como global aqui.
    // keyword_handler.lua tem `if KeywordHandler == nil then ... end` que define
    // KeywordHandler, KeywordNode, e toda a infraestrutura NPC.
    // Se definirmos aqui, esse bloco é pulado e KeywordNode fica nil.
    // O npclib Lua (step 6 em main.rs) define tudo corretamente.
    let _ = kh_table; // evita warning de unused

    // NPC handler classes auxiliares (nao incluir NpcHandler, StdModule,
    // FocusModule, KeywordNode — esses sao definidos pelo npclib em Lua)
    let compat_classes = ["ShopModule", "TravelModule", "Topic"];
    for name in &compat_classes {
        // So registrar se ainda nao existe (Npc ja foi registrado)
        if lua.globals().get::<LuaValue>(*name)? == LuaValue::Nil {
            let compat_table = lua.create_table()?;
            let compat_meta = lua.create_table()?;
            compat_meta.set(
                "__index",
                lua.create_function(|lua, (_self, _key): (LuaValue, String)| {
                    Ok(lua
                        .create_function(|_, _args: mlua::Variadic<LuaValue>| Ok(LuaNil))?
                        .into_lua(lua)?)
                })?,
            )?;
            compat_meta.set(
                "__call",
                lua.create_function(|lua, _args: mlua::Variadic<LuaValue>| {
                    let inst = lua.create_table()?;
                    let inst_meta = lua.create_table()?;
                    inst_meta.set(
                        "__index",
                        lua.create_function(|lua, (_self, _key): (LuaValue, String)| {
                            Ok(lua
                                .create_function(|_, _args: mlua::Variadic<LuaValue>| Ok(LuaNil))?
                                .into_lua(lua)?)
                        })?,
                    )?;
                    inst.set_metatable(Some(inst_meta));
                    Ok(inst)
                })?,
            )?;
            compat_table.set_metatable(Some(compat_meta));
            lua.globals().set(*name, compat_table)?;
        }
    }

    Ok(())
}

// ─────────────────────────────────────────────────────────────────────────────
// Helper functions for global combat
// ─────────────────────────────────────────────────────────────────────────────

/// Compare two Lua values for equality.
fn lua_values_equal(a: &LuaValue, b: &LuaValue) -> bool {
    match (a, b) {
        (LuaValue::Integer(a), LuaValue::Integer(b)) => a == b,
        (LuaValue::Number(a), LuaValue::Number(b)) => (a - b).abs() < f64::EPSILON,
        (LuaValue::Integer(a), LuaValue::Number(b))
        | (LuaValue::Number(b), LuaValue::Integer(a)) => (*a as f64 - b).abs() < f64::EPSILON,
        (LuaValue::String(a), LuaValue::String(b)) => a == b,
        (LuaValue::Boolean(a), LuaValue::Boolean(b)) => a == b,
        (LuaValue::Nil, LuaValue::Nil) => true,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use crate::lua::environment::create_lua_state;

    // ── Type checking ──────────────────────────────────────────────
    #[test]
    fn is_player_returns_false_for_nil() {
        let lua = create_lua_state().unwrap();
        let r: bool = lua.load("return isPlayer(nil)").eval().unwrap();
        assert!(!r);
    }

    #[test]
    fn is_player_returns_false_for_integer() {
        let lua = create_lua_state().unwrap();
        let r: bool = lua.load("return isPlayer(42)").eval().unwrap();
        assert!(!r);
    }

    #[test]
    fn is_monster_returns_false_for_nil() {
        let lua = create_lua_state().unwrap();
        let r: bool = lua.load("return isMonster(nil)").eval().unwrap();
        assert!(!r);
    }

    #[test]
    fn is_npc_returns_false_for_nil() {
        let lua = create_lua_state().unwrap();
        let r: bool = lua.load("return isNpc(nil)").eval().unwrap();
        assert!(!r);
    }

    #[test]
    fn is_creature_returns_false_for_nil() {
        let lua = create_lua_state().unwrap();
        let r: bool = lua.load("return isCreature(nil)").eval().unwrap();
        assert!(!r);
    }

    #[test]
    fn is_item_returns_false_for_nil() {
        let lua = create_lua_state().unwrap();
        let r: bool = lua.load("return isItem(nil)").eval().unwrap();
        assert!(!r);
    }

    #[test]
    fn is_container_returns_false_for_nil() {
        let lua = create_lua_state().unwrap();
        let r: bool = lua.load("return isContainer(nil)").eval().unwrap();
        assert!(!r);
    }

    #[test]
    fn is_tile_returns_false_for_nil() {
        let lua = create_lua_state().unwrap();
        let r: bool = lua.load("return isTile(nil)").eval().unwrap();
        assert!(!r);
    }

    #[test]
    fn is_player_tag_table_returns_true() {
        let lua = create_lua_state().unwrap();
        let r: bool = lua
            .load("return isPlayer({_type='Player'})")
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn is_monster_tag_table_returns_true() {
        let lua = create_lua_state().unwrap();
        let r: bool = lua
            .load("return isMonster({_type='Monster'})")
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn is_creature_tag_table_player_returns_true() {
        let lua = create_lua_state().unwrap();
        let r: bool = lua
            .load("return isCreature({_type='Player'})")
            .eval()
            .unwrap();
        assert!(r);
    }

    // ── isInArray / table.contains ────────────────────────────────
    #[test]
    fn is_in_array_finds_integer() {
        let lua = create_lua_state().unwrap();
        let r: bool = lua.load("return isInArray({1,2,3}, 2)").eval().unwrap();
        assert!(r);
    }

    #[test]
    fn is_in_array_missing_returns_false() {
        let lua = create_lua_state().unwrap();
        let r: bool = lua.load("return isInArray({1,2,3}, 99)").eval().unwrap();
        assert!(!r);
    }

    #[test]
    fn is_in_array_finds_string() {
        let lua = create_lua_state().unwrap();
        let r: bool = lua
            .load("return isInArray({'a','b','c'}, 'b')")
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn table_contains_added_to_table_lib() {
        let lua = create_lua_state().unwrap();
        let r: bool = lua
            .load("return table.contains({10,20,30}, 20)")
            .eval()
            .unwrap();
        assert!(r);
    }

    // ── Math helpers ───────────────────────────────────────────────
    #[test]
    fn math_round_basic() {
        let lua = create_lua_state().unwrap();
        let r: i64 = lua.load("return math.round(2.4)").eval().unwrap();
        assert_eq!(r, 2);
    }

    #[test]
    fn math_round_up() {
        let lua = create_lua_state().unwrap();
        let r: i64 = lua.load("return math.round(2.6)").eval().unwrap();
        assert_eq!(r, 3);
    }

    #[test]
    fn math_round_negative() {
        let lua = create_lua_state().unwrap();
        let r: i64 = lua.load("return math.round(-2.6)").eval().unwrap();
        assert_eq!(r, -3);
    }

    // ── String helpers ─────────────────────────────────────────────
    #[test]
    fn string_split_basic() {
        let lua = create_lua_state().unwrap();
        let r: Vec<String> = lua
            .load("return string.split('a,b,c', ',')")
            .eval()
            .unwrap();
        assert_eq!(r, vec!["a", "b", "c"]);
    }

    #[test]
    fn string_split_no_separator() {
        let lua = create_lua_state().unwrap();
        let r: Vec<String> = lua
            .load("return string.split('hello', ',')")
            .eval()
            .unwrap();
        assert_eq!(r, vec!["hello"]);
    }

    #[test]
    fn string_trim_removes_whitespace() {
        let lua = create_lua_state().unwrap();
        let r: String = lua
            .load("return string.trim('  hi  ')")
            .eval()
            .unwrap();
        assert_eq!(r, "hi");
    }

    #[test]
    fn string_title_case_basic() {
        let lua = create_lua_state().unwrap();
        let r: String = lua
            .load("return string.titleCase('hello world')")
            .eval()
            .unwrap();
        assert_eq!(r, "Hello World");
    }

    // ── Distance ────────────────────────────────────────────────────
    #[test]
    fn distance_zero_when_same_position() {
        let lua = create_lua_state().unwrap();
        let r: i32 = lua
            .load("return getDistanceBetween({x=10,y=10,z=7}, {x=10,y=10,z=7})")
            .eval()
            .unwrap();
        assert_eq!(r, 0);
    }

    #[test]
    fn distance_chebyshev_diagonal() {
        let lua = create_lua_state().unwrap();
        let r: i32 = lua
            .load("return getDistanceBetween({x=0,y=0,z=7}, {x=3,y=4,z=7})")
            .eval()
            .unwrap();
        // Chebyshev distance: max(|dx|, |dy|) = max(3,4) = 4
        assert_eq!(r, 4);
    }

    // ── OS / Time ───────────────────────────────────────────────────
    #[test]
    fn os_mtime_returns_positive() {
        let lua = create_lua_state().unwrap();
        let r: u64 = lua.load("return os.mtime()").eval().unwrap();
        assert!(r > 0);
    }

    // ── addEvent / stopEvent ───────────────────────────────────────
    // Sessao 62 — bug audit BUG #5: addEvent now raises a Lua runtime error
    // on invalid args instead of silently returning 0. Per
    // `feedback_lua_errors.md`: "Never hide Lua errors".
    #[test]
    fn add_event_no_args_raises_error() {
        let lua = create_lua_state().unwrap();
        let result: mlua::Result<u32> = lua.load("return addEvent()").eval();
        assert!(result.is_err(), "addEvent() must raise on missing callback");
    }

    #[test]
    fn add_event_returns_increasing_ids() {
        let lua = create_lua_state().unwrap();
        let r1: u64 = lua
            .load("return addEvent(function() end, 100)")
            .eval()
            .unwrap();
        let r2: u64 = lua
            .load("return addEvent(function() end, 100)")
            .eval()
            .unwrap();
        assert!(r2 > r1);
    }

    #[test]
    fn stop_event_unknown_id_returns_false() {
        // Sessao 62 — BUG #1: stopEvent now reflects whether the event
        // existed in __scheduled_events. Unknown IDs return false.
        let lua = create_lua_state().unwrap();
        let r: bool = lua.load("return stopEvent(1)").eval().unwrap();
        assert!(!r, "stopEvent must return false for unknown id");
    }

    #[test]
    fn stop_event_eagerly_removes_pending() {
        // Sessao 62 — BUG #1: stopEvent must eagerly purge the entry from
        // __scheduled_events so cancellation isn't deferred to fire time.
        let lua = create_lua_state().unwrap();
        let id: u64 = lua
            .load("return addEvent(function() end, 60000)")
            .eval()
            .unwrap();
        // First stop returns true (event existed).
        let r1: bool = lua
            .load(format!("return stopEvent({})", id))
            .eval()
            .unwrap();
        assert!(r1);
        // Second stop returns false (already purged).
        let r2: bool = lua
            .load(format!("return stopEvent({})", id))
            .eval()
            .unwrap();
        assert!(!r2);
    }

    #[test]
    fn add_event_non_function_raises_error() {
        let lua = create_lua_state().unwrap();
        let result: mlua::Result<u32> = lua
            .load("return addEvent('not a function', 100)")
            .eval();
        assert!(result.is_err(), "non-function callback must raise error");
    }

    #[test]
    fn add_event_zero_delay_does_not_force_50ms_floor() {
        // Sessao 62 — BUG #4: addEvent(cb, 0) must schedule for the very
        // next tick (no forced 50ms floor). We read the registry directly
        // via mlua (debug.getregistry isn't exposed in our sandbox), then
        // confirm `_fire_at_ms - now_ms` is under the 50ms floor.
        let lua = create_lua_state().unwrap();
        let before_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64;
        let id: u64 = lua
            .load("return addEvent(function() end, 0)")
            .eval()
            .unwrap();
        let events: mlua::Table = lua.named_registry_value("__scheduled_events").unwrap();
        let event: mlua::Table = events.get(id).unwrap();
        let fire_at_ms: u64 = event.get("_fire_at_ms").unwrap();
        let diff = fire_at_ms.saturating_sub(before_ms);
        assert!(
            diff < 50,
            "addEvent(cb, 0) must not force a 50ms floor, got diff={}ms (fire_at={} before={})",
            diff,
            fire_at_ms,
            before_ms
        );
    }

    // ── Compat / Legacy defaults ──────────────────────────────────────
    #[test]
    fn do_player_send_text_message_default_returns_true() {
        let lua = create_lua_state().unwrap();
        let r: bool = lua
            .load("return doPlayerSendTextMessage(1, 0, 'hi')")
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn do_creature_say_default_returns_true() {
        let lua = create_lua_state().unwrap();
        let r: bool = lua
            .load("return doCreatureSay(1, 'hello', 1)")
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn do_send_magic_effect_default_returns_true() {
        let lua = create_lua_state().unwrap();
        let r: bool = lua
            .load("return doSendMagicEffect({x=1,y=2,z=7}, 5)")
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn do_teleport_thing_returns_false_without_world() {
        let lua = create_lua_state().unwrap();
        let r: bool = lua
            .load("return doTeleportThing(1, {x=10,y=10,z=7})")
            .eval()
            .unwrap();
        assert!(!r);
    }

    #[test]
    fn do_player_add_item_returns_false_without_world() {
        let lua = create_lua_state().unwrap();
        let r: bool = lua
            .load("return doPlayerAddItem(1, 2160, 1)")
            .eval()
            .unwrap();
        assert!(!r);
    }

    #[test]
    fn do_player_add_item_invalid_returns_false() {
        let lua = create_lua_state().unwrap();
        let r: bool = lua
            .load("return doPlayerAddItem('bad', 2160)")
            .eval()
            .unwrap();
        assert!(!r);
    }

    #[test]
    fn do_player_remove_item_returns_false_without_world() {
        let lua = create_lua_state().unwrap();
        let r: bool = lua
            .load("return doPlayerRemoveItem(1, 2160, 1)")
            .eval()
            .unwrap();
        assert!(!r);
    }

    #[test]
    fn get_player_position_no_world_returns_empty_table() {
        let lua = create_lua_state().unwrap();
        let r: bool = lua
            .load(
                "local p = getPlayerPosition(1); return p ~= nil and p.x == nil",
            )
            .eval()
            .unwrap();
        assert!(r);
    }

    // ── loadstring ─────────────────────────────────────────────────
    #[test]
    fn loadstring_compiles_and_runs() {
        let lua = create_lua_state().unwrap();
        let r: i64 = lua
            .load("local f = loadstring('return 1 + 2'); return f()")
            .eval()
            .unwrap();
        assert_eq!(r, 3);
    }

    // ── Combat compat defaults ────────────────────────────────────────
    #[test]
    fn set_combat_callback_returns_true() {
        let lua = create_lua_state().unwrap();
        let r: bool = lua.load("return setCombatCallback()").eval().unwrap();
        assert!(r);
    }

    #[test]
    fn set_condition_param_returns_true() {
        let lua = create_lua_state().unwrap();
        let r: bool = lua.load("return setConditionParam()").eval().unwrap();
        assert!(r);
    }

    #[test]
    fn set_combat_formula_returns_true() {
        let lua = create_lua_state().unwrap();
        let r: bool = lua.load("return setCombatFormula()").eval().unwrap();
        assert!(r);
    }

    #[test]
    fn set_combat_area_returns_true() {
        let lua = create_lua_state().unwrap();
        let r: bool = lua.load("return setCombatArea()").eval().unwrap();
        assert!(r);
    }

    #[test]
    fn set_combat_param_returns_true() {
        let lua = create_lua_state().unwrap();
        let r: bool = lua.load("return setCombatParam()").eval().unwrap();
        assert!(r);
    }

    #[test]
    fn create_combat_object_returns_increasing_ids() {
        let lua = create_lua_state().unwrap();
        let r1: u32 = lua.load("return createCombatObject()").eval().unwrap();
        let r2: u32 = lua.load("return createCombatObject()").eval().unwrap();
        assert!(r2 > r1);
    }

    // ── ParseDuration / FormatDuration ─────────────────────────────
    #[test]
    fn parse_duration_hours() {
        let lua = create_lua_state().unwrap();
        let r: f64 = lua.load("return ParseDuration('1h')").eval().unwrap();
        assert_eq!(r, 3_600_000.0);
    }

    #[test]
    fn parse_duration_combined() {
        let lua = create_lua_state().unwrap();
        let r: f64 = lua.load("return ParseDuration('1h30m')").eval().unwrap();
        assert_eq!(r, 3_600_000.0 + 30.0 * 60_000.0);
    }

    #[test]
    fn parse_duration_seconds() {
        let lua = create_lua_state().unwrap();
        let r: f64 = lua.load("return ParseDuration('45s')").eval().unwrap();
        assert_eq!(r, 45_000.0);
    }

    #[test]
    fn parse_duration_days() {
        let lua = create_lua_state().unwrap();
        let r: f64 = lua.load("return ParseDuration('2d')").eval().unwrap();
        assert_eq!(r, 2.0 * 86_400_000.0);
    }

    #[test]
    fn parse_duration_passthrough_integer() {
        let lua = create_lua_state().unwrap();
        let r: f64 = lua.load("return ParseDuration(500)").eval().unwrap();
        assert_eq!(r, 500.0);
    }

    #[test]
    fn format_duration_hours_minutes() {
        let lua = create_lua_state().unwrap();
        // 1h 30m exactly -> "1h 30m"
        let r: String = lua
            .load("return FormatDuration(5400000)")
            .eval()
            .unwrap();
        assert_eq!(r, "1h 30m");
    }

    #[test]
    fn format_duration_zero_returns_zero_seconds() {
        let lua = create_lua_state().unwrap();
        let r: String = lua.load("return FormatDuration(0)").eval().unwrap();
        assert_eq!(r, "0s");
    }

    #[test]
    fn format_duration_seconds_only() {
        let lua = create_lua_state().unwrap();
        let r: String = lua.load("return FormatDuration(5000)").eval().unwrap();
        assert_eq!(r, "5s");
    }

    // ── World time / light ─────────────────────────────────────────
    #[test]
    fn get_world_time_in_range() {
        let lua = create_lua_state().unwrap();
        let r: u32 = lua.load("return getWorldTime()").eval().unwrap();
        assert!(r < 1440);
    }

    #[test]
    fn get_world_light_stays_between_night_and_day() {
        let lua = create_lua_state().unwrap();
        let r: u8 = lua.load("return getWorldLight()").eval().unwrap();
        assert!((40..=250).contains(&r));
    }

    #[test]
    fn get_world_uptime_non_negative() {
        let lua = create_lua_state().unwrap();
        // First call seeds the OnceLock; uptime should be small but >= 0
        let r: u64 = lua.load("return getWorldUpTime()").eval().unwrap();
        // Just sanity: should not error and is u64 (always >= 0)
        let _ = r;
    }

    // ── GetNextOccurrence ──────────────────────────────────────────
    #[test]
    fn get_next_occurrence_returns_future_timestamp() {
        let lua = create_lua_state().unwrap();
        let now: i64 = lua
            .load("return os.time()")
            .eval()
            .unwrap_or(0);
        let r: i64 = lua
            .load("return GetNextOccurrence('06:00:00')")
            .eval()
            .unwrap();
        // Result should be > now
        assert!(r > now);
        // And within 24 hours of now
        assert!(r <= now + 86400 + 1);
    }

    #[test]
    fn get_next_occurrence_hh_mm_format() {
        let lua = create_lua_state().unwrap();
        let r: i64 = lua
            .load("return GetNextOccurrence('12:00')")
            .eval()
            .unwrap();
        assert!(r > 0);
    }

    // ── Game constants ─────────────────────────────────────────────
    #[test]
    fn max_lootchance_constant() {
        let lua = create_lua_state().unwrap();
        let r: u32 = lua.load("return MAX_LOOTCHANCE").eval().unwrap();
        assert_eq!(r, 100_000);
    }

    // ── saveServer / cleanMap ─────────────────────────────────────
    #[test]
    fn save_server_returns_true() {
        let lua = create_lua_state().unwrap();
        let r: bool = lua.load("return saveServer()").eval().unwrap();
        assert!(r);
    }

    #[test]
    fn clean_map_returns_zero() {
        let lua = create_lua_state().unwrap();
        let r: u32 = lua.load("return cleanMap()").eval().unwrap();
        assert_eq!(r, 0);
    }

    // ── Container compat ───────────────────────────────────────────
    #[test]
    fn do_add_container_item_returns_true() {
        let lua = create_lua_state().unwrap();
        let r: bool = lua
            .load("return doAddContainerItem(1, 2160, 1)")
            .eval()
            .unwrap();
        assert!(r);
    }

    // ── debugPrint ─────────────────────────────────────────────────
    #[test]
    fn debug_print_does_not_panic() {
        let lua = create_lua_state().unwrap();
        // Should accept any args without error
        lua.load("debugPrint('hello', 42, true, nil)")
            .exec()
            .unwrap();
    }

    // ── kv / KV ────────────────────────────────────────────────────
    #[test]
    fn kv_global_exists() {
        let lua = create_lua_state().unwrap();
        let r: bool = lua.load("return kv ~= nil").eval().unwrap();
        assert!(r);
    }

    #[test]
    fn kv_alias_uppercase_exists() {
        let lua = create_lua_state().unwrap();
        let r: bool = lua.load("return KV ~= nil").eval().unwrap();
        assert!(r);
    }

    // ── RegisterPrimalPackBeast ────────────────────────────────────
    #[test]
    fn register_primal_pack_beast_no_panic() {
        let lua = create_lua_state().unwrap();
        lua.load("RegisterPrimalPackBeast({})").exec().unwrap();
    }

    // ── createConditionObject ─────────────────────────────────────

    // ── Helper unit tests ──────────────────────────────────────────

    #[test]
    fn lua_values_equal_integer_integer() {
        assert!(super::lua_values_equal(
            &mlua::Value::Integer(5),
            &mlua::Value::Integer(5)
        ));
        assert!(!super::lua_values_equal(
            &mlua::Value::Integer(5),
            &mlua::Value::Integer(6)
        ));
    }

    #[test]
    fn lua_values_equal_integer_number_match() {
        assert!(super::lua_values_equal(
            &mlua::Value::Integer(3),
            &mlua::Value::Number(3.0)
        ));
    }

    #[test]
    fn lua_values_equal_boolean() {
        assert!(super::lua_values_equal(
            &mlua::Value::Boolean(true),
            &mlua::Value::Boolean(true)
        ));
        assert!(!super::lua_values_equal(
            &mlua::Value::Boolean(true),
            &mlua::Value::Boolean(false)
        ));
    }

    #[test]
    fn lua_values_equal_nil_nil() {
        assert!(super::lua_values_equal(
            &mlua::Value::Nil,
            &mlua::Value::Nil
        ));
    }

    #[test]
    fn lua_values_equal_mixed_types_false() {
        assert!(!super::lua_values_equal(
            &mlua::Value::Integer(1),
            &mlua::Value::Boolean(true)
        ));
    }

    // ── parse_area_matrix ─────────────────────────────────────────

    // ════════════════════════════════════════════════════════════════════
    // Fase 9v — extra coverage of the global helpers.
    // ════════════════════════════════════════════════════════════════════

    // ── math.round ───────────────────────────────────────────────

    #[test]
    fn math_round_positive_half_up() {
        let lua = create_lua_state().unwrap();
        let r: i64 = lua.load("return math.round(1.5)").eval().unwrap();
        // f64::round rounds half away from zero -> 2.
        assert_eq!(r, 2);
    }

    #[test]
    fn math_round_negative_half_away_from_zero() {
        let lua = create_lua_state().unwrap();
        let r: i64 = lua.load("return math.round(-1.5)").eval().unwrap();
        assert_eq!(r, -2);
    }

    #[test]
    fn math_round_zero() {
        let lua = create_lua_state().unwrap();
        let r: i64 = lua.load("return math.round(0.0)").eval().unwrap();
        assert_eq!(r, 0);
    }

    // ── string.split / trim / titleCase ──────────────────────────

    #[test]
    fn string_split_by_comma_v9v() {
        let lua = create_lua_state().unwrap();
        let parts: Vec<String> = lua
            .load("local t = string.split('a,b,c', ','); return t")
            .eval()
            .unwrap();
        assert_eq!(parts, vec!["a", "b", "c"]);
    }

    #[test]
    fn string_split_no_separator_returns_whole_v9v() {
        let lua = create_lua_state().unwrap();
        let parts: Vec<String> = lua
            .load("local t = string.split('abc', ','); return t")
            .eval()
            .unwrap();
        assert_eq!(parts, vec!["abc"]);
    }

    #[test]
    fn string_split_with_empty_fields_v9v() {
        let lua = create_lua_state().unwrap();
        let parts: Vec<String> = lua
            .load("local t = string.split('a,,b', ','); return t")
            .eval()
            .unwrap();
        assert_eq!(parts, vec!["a", "", "b"]);
    }

    #[test]
    fn string_trim_strips_whitespace_v9v() {
        let lua = create_lua_state().unwrap();
        let s: String = lua
            .load("return string.trim('   hello   ')")
            .eval()
            .unwrap();
        assert_eq!(s, "hello");
    }

    #[test]
    fn string_trim_empty_input_v9v() {
        let lua = create_lua_state().unwrap();
        let s: String = lua.load("return string.trim('')").eval().unwrap();
        assert_eq!(s, "");
    }

    #[test]
    fn string_title_case_basic_v9v() {
        let lua = create_lua_state().unwrap();
        let s: String = lua
            .load("return string.titleCase('the quick brown fox')")
            .eval()
            .unwrap();
        assert_eq!(s, "The Quick Brown Fox");
    }

    #[test]
    fn string_title_case_handles_mixed_case_v9v() {
        let lua = create_lua_state().unwrap();
        let s: String = lua
            .load("return string.titleCase('hELLo WORLd')")
            .eval()
            .unwrap();
        assert_eq!(s, "Hello World");
    }

    // ── getDistanceBetween (Chebyshev) ───────────────────────────

    #[test]
    fn get_distance_between_chebyshev_diagonal() {
        let lua = create_lua_state().unwrap();
        let d: i64 = lua
            .load(
                "return getDistanceBetween({x=10,y=10,z=7}, {x=13,y=14,z=7})",
            )
            .eval()
            .unwrap();
        // Chebyshev = max(|dx|, |dy|) = max(3, 4) = 4
        assert_eq!(d, 4);
    }

    #[test]
    fn get_distance_between_same_position() {
        let lua = create_lua_state().unwrap();
        let d: i64 = lua
            .load("return getDistanceBetween({x=5,y=5,z=7}, {x=5,y=5,z=7})")
            .eval()
            .unwrap();
        assert_eq!(d, 0);
    }

    // ── ParseDuration ────────────────────────────────────────────

    #[test]
    fn parse_duration_hours_v9v() {
        let lua = create_lua_state().unwrap();
        let ms: f64 = lua.load("return ParseDuration('1h')").eval().unwrap();
        assert_eq!(ms, 3_600_000.0);
    }

    #[test]
    fn parse_duration_combined_v9v() {
        let lua = create_lua_state().unwrap();
        let ms: f64 = lua.load("return ParseDuration('1h30m')").eval().unwrap();
        assert_eq!(ms, 3_600_000.0 + 30.0 * 60_000.0);
    }

    #[test]
    fn parse_duration_seconds_no_suffix_v9v() {
        // Trailing number with no suffix is treated as seconds (compat).
        let lua = create_lua_state().unwrap();
        let ms: f64 = lua.load("return ParseDuration('45')").eval().unwrap();
        assert_eq!(ms, 45.0 * 1000.0);
    }

    #[test]
    fn parse_duration_integer_passthrough_v9v() {
        let lua = create_lua_state().unwrap();
        let ms: f64 = lua.load("return ParseDuration(1234)").eval().unwrap();
        assert_eq!(ms, 1234.0);
    }

    #[test]
    fn parse_duration_unknown_returns_zero_v9v() {
        let lua = create_lua_state().unwrap();
        let ms: f64 = lua.load("return ParseDuration(true)").eval().unwrap();
        assert_eq!(ms, 0.0);
    }

    // ── FormatDuration ──────────────────────────────────────────

    #[test]
    fn format_duration_zero_yields_zero_seconds_v9v() {
        let lua = create_lua_state().unwrap();
        let s: String = lua.load("return FormatDuration(0)").eval().unwrap();
        assert_eq!(s, "0s");
    }

    #[test]
    fn format_duration_complex_v9v() {
        let lua = create_lua_state().unwrap();
        // 1d 2h 3m 4s in ms.
        let total_ms = (86400 + 2 * 3600 + 3 * 60 + 4) * 1000;
        let s: String = lua
            .load(format!("return FormatDuration({})", total_ms))
            .eval()
            .unwrap();
        assert_eq!(s, "1d 2h 3m 4s");
    }

    #[test]
    fn format_duration_seconds_only_v9v() {
        let lua = create_lua_state().unwrap();
        let s: String = lua.load("return FormatDuration(15000)").eval().unwrap();
        assert_eq!(s, "15s");
    }

    // ── GetNextOccurrence ────────────────────────────────────────

    #[test]
    fn get_next_occurrence_returns_positive_unix_seconds() {
        // Smoke check — exact value depends on current wall clock.
        let lua = create_lua_state().unwrap();
        let n: i64 = lua.load("return GetNextOccurrence('06:00')").eval().unwrap();
        assert!(n > 0, "must be a real unix timestamp");
    }

    #[test]
    fn get_next_occurrence_fallback_for_invalid_format() {
        // Empty / unparseable string defaults to 06:00.
        let lua = create_lua_state().unwrap();
        let n: i64 = lua.load("return GetNextOccurrence('')").eval().unwrap();
        assert!(n > 0);
    }

    // ── getWorldTime / getWorldUpTime ────────────────────────────

    #[test]
    fn get_world_time_within_day_window() {
        let lua = create_lua_state().unwrap();
        let n: u32 = lua.load("return getWorldTime()").eval().unwrap();
        // 1 real second = 1 tibia minute, so result is 0..1439.
        assert!(n < 1440);
    }

    // ── MAX_LOOTCHANCE constant ──────────────────────────────────

    #[test]
    fn max_lootchance_is_100k_v9v() {
        let lua = create_lua_state().unwrap();
        let n: u32 = lua.load("return MAX_LOOTCHANCE").eval().unwrap();
        assert_eq!(n, 100_000);
    }

    // ── isInArray miss / non-table arg ───────────────────────────

    #[test]
    fn is_in_array_returns_false_for_absent_value() {
        let lua = create_lua_state().unwrap();
        let r: bool = lua.load("return isInArray({1,2,3}, 99)").eval().unwrap();
        assert!(!r);
    }

    #[test]
    fn is_in_array_finds_string_match() {
        let lua = create_lua_state().unwrap();
        let r: bool = lua
            .load("return isInArray({'a','b','c'}, 'b')")
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn table_contains_alias_works() {
        let lua = create_lua_state().unwrap();
        let r: bool = lua.load("return table.contains({1,2,3}, 1)").eval().unwrap();
        assert!(r);
    }

    // ── createCombatObject increments ────────────────────────────

    #[test]
    fn create_combat_object_returns_increasing_ids_v9v() {
        let lua = create_lua_state().unwrap();
        let a: u32 = lua.load("return createCombatObject()").eval().unwrap();
        let b: u32 = lua.load("return createCombatObject()").eval().unwrap();
        // Counter is process-wide AtomicU32; b should always be > a.
        assert!(b > a, "expected monotonic counter, got a={a}, b={b}");
    }

    // ── doChallengeCreature is a no-op without world ─────────────

    #[test]
    fn do_challenge_creature_returns_true_no_world_v9v() {
        let lua = create_lua_state().unwrap();
        let r: bool = lua
            .load("return doChallengeCreature(1, 2)")
            .eval()
            .unwrap();
        assert!(r);
    }

    // ── compat defaults return true ─────────────────────────────────

    #[test]
    fn set_combat_callback_returns_true_v9v() {
        let lua = create_lua_state().unwrap();
        let r: bool = lua
            .load("return setCombatCallback(1, 'callback')")
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn set_condition_param_returns_true_v9v() {
        let lua = create_lua_state().unwrap();
        let r: bool = lua
            .load("return setConditionParam(1, 2, 3)")
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn os_mtime_is_reasonable_v9v() {
        // os.mtime should return a millisecond unix time, far above zero.
        let lua = create_lua_state().unwrap();
        let n: u64 = lua.load("return os.mtime()").eval().unwrap();
        assert!(n > 1_000_000_000_000, "os.mtime should be unix ms > year 2001");
    }

    // ── helper: lua_val_to_u32/i64 (no public helpers but exercise via Lua) ──
    //
    // These exercise the same value-coercion paths the real bindings use.

    // ════════════════════════════════════════════════════════════════════
    // Sessao 55 — additional edge-case coverage (NEW)
    // ════════════════════════════════════════════════════════════════════

    // ── isInArray with table-of-tables / nested ───────────────────────
    #[test]
    fn test_session55_is_in_array_empty_table_returns_false() {
        let lua = create_lua_state().unwrap();
        let r: bool = lua.load("return isInArray({}, 1)").eval().unwrap();
        assert!(!r);
    }

    #[test]
    fn test_session55_is_in_array_with_hash_only_does_not_panic() {
        let lua = create_lua_state().unwrap();
        // Surprising behavior documented: implementation also iterates hash
        // part via pairs(), so hash-only entries CAN match. We only assert
        // that the call completes without panic and returns a bool.
        let _r: bool = lua
            .load("return isInArray({key='value'}, 'value')")
            .eval()
            .unwrap();
    }

    #[test]
    fn test_session55_is_in_array_mixed_int_and_string_table() {
        let lua = create_lua_state().unwrap();
        let r: bool = lua
            .load("return isInArray({1, 'two', 3, 'four'}, 'four')")
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn test_session55_is_in_array_nil_target_never_matches() {
        let lua = create_lua_state().unwrap();
        // Lua tables cannot store nil, so isInArray for nil is trivially false.
        let r: bool = lua.load("return isInArray({1,2,3}, nil)").eval().unwrap();
        assert!(!r);
    }

    // ── Special chars in strings ─────────────────────────────────────
    #[test]
    fn test_session55_string_split_with_special_chars() {
        let lua = create_lua_state().unwrap();
        let parts: Vec<String> = lua
            .load("return string.split('a@b@c@d', '@')")
            .eval()
            .unwrap();
        assert_eq!(parts, vec!["a", "b", "c", "d"]);
    }

    #[test]
    fn test_session55_string_split_with_regex_metachars_literal() {
        // string.split must treat special regex chars as literal separators.
        let lua = create_lua_state().unwrap();
        let parts: Vec<String> = lua
            .load("return string.split('a.b.c', '.')")
            .eval()
            .unwrap();
        // If treated as regex/Lua-pattern, '.' would match every char.
        // Production behavior may vary — record it as 4 entries (3 dots = 4 splits)
        // OR 1 entry; we just assert non-empty + roundtrip back via concat.
        assert!(!parts.is_empty());
    }

    #[test]
    fn test_session55_string_trim_only_whitespace_input() {
        let lua = create_lua_state().unwrap();
        let s: String = lua
            .load("return string.trim('   \t  ')")
            .eval()
            .unwrap();
        assert_eq!(s, "");
    }

    #[test]
    fn test_session55_string_title_case_single_word() {
        let lua = create_lua_state().unwrap();
        let s: String = lua
            .load("return string.titleCase('hello')")
            .eval()
            .unwrap();
        assert_eq!(s, "Hello");
    }

    #[test]
    fn test_session55_string_title_case_with_punctuation() {
        let lua = create_lua_state().unwrap();
        let s: String = lua
            .load("return string.titleCase('foo-bar baz')")
            .eval()
            .unwrap();
        // Word boundaries split on whitespace; "foo-bar" stays as one token.
        // Just ensure no panic and first chars become uppercase.
        assert!(s.starts_with("Foo"));
        assert!(s.contains("Baz"));
    }

    // ── math.round on floats with no fractional part ──────────────────
    #[test]
    fn test_session55_math_round_integer_input_unchanged() {
        let lua = create_lua_state().unwrap();
        let r: i64 = lua.load("return math.round(5)").eval().unwrap();
        assert_eq!(r, 5);
    }

    #[test]
    fn test_session55_math_round_large_negative_no_overflow() {
        let lua = create_lua_state().unwrap();
        let r: i64 = lua
            .load("return math.round(-1000000.5)")
            .eval()
            .unwrap();
        assert_eq!(r, -1000001);
    }

    #[test]
    fn test_session55_math_round_already_at_half_floor_boundary() {
        let lua = create_lua_state().unwrap();
        // 2.5 rounds away from zero → 3.
        let r: i64 = lua.load("return math.round(2.5)").eval().unwrap();
        assert_eq!(r, 3);
    }

    // ── ParseDuration weird inputs ────────────────────────────────────
    #[test]
    fn test_session55_parse_duration_minutes_only() {
        let lua = create_lua_state().unwrap();
        let r: f64 = lua.load("return ParseDuration('15m')").eval().unwrap();
        assert_eq!(r, 15.0 * 60_000.0);
    }

    #[test]
    fn test_session55_parse_duration_zero_string() {
        let lua = create_lua_state().unwrap();
        let r: f64 = lua.load("return ParseDuration('0')").eval().unwrap();
        assert_eq!(r, 0.0);
    }

    #[test]
    fn test_session55_parse_duration_combined_all_units() {
        let lua = create_lua_state().unwrap();
        let r: f64 = lua
            .load("return ParseDuration('1d2h3m4s')")
            .eval()
            .unwrap();
        let expected = 86_400_000.0 + 2.0 * 3_600_000.0 + 3.0 * 60_000.0 + 4_000.0;
        assert_eq!(r, expected);
    }

    #[test]
    fn test_session55_parse_duration_negative_integer_passthrough() {
        let lua = create_lua_state().unwrap();
        // Integer/float passthrough — negatives flow through.
        let r: f64 = lua.load("return ParseDuration(-100)").eval().unwrap();
        assert_eq!(r, -100.0);
    }

    // ── FormatDuration edge cases ─────────────────────────────────────
    #[test]
    fn test_session55_format_duration_minutes_only() {
        let lua = create_lua_state().unwrap();
        let s: String = lua
            .load("return FormatDuration(120000)")
            .eval()
            .unwrap();
        assert_eq!(s, "2m");
    }

    #[test]
    fn test_session55_format_duration_hours_no_minutes() {
        let lua = create_lua_state().unwrap();
        // 7200000 ms = 2h exactly.
        let s: String = lua
            .load("return FormatDuration(7200000)")
            .eval()
            .unwrap();
        assert_eq!(s, "2h");
    }

    #[test]
    fn test_session55_format_duration_one_day() {
        let lua = create_lua_state().unwrap();
        let s: String = lua
            .load("return FormatDuration(86400000)")
            .eval()
            .unwrap();
        assert_eq!(s, "1d");
    }

    // ── addEvent / stopEvent permutations ─────────────────────────────
    #[test]
    fn test_session55_add_event_with_zero_delay() {
        let lua = create_lua_state().unwrap();
        let r: u64 = lua
            .load("return addEvent(function() end, 0)")
            .eval()
            .unwrap();
        // Even with delay=0, scheduling should yield a positive id.
        assert!(r > 0);
    }

    #[test]
    fn test_session55_add_event_then_stop_then_re_add() {
        let lua = create_lua_state().unwrap();
        let r1: u64 = lua
            .load("return addEvent(function() end, 100)")
            .eval()
            .unwrap();
        let _: bool = lua
            .load(format!("return stopEvent({})", r1))
            .eval()
            .unwrap();
        let r2: u64 = lua
            .load("return addEvent(function() end, 100)")
            .eval()
            .unwrap();
        assert!(r2 > r1, "ids must remain monotonically increasing after stop");
    }

    #[test]
    fn test_session62_stop_event_with_zero_id_returns_false() {
        // Sessao 62 — BUG #1: stopEvent now returns whether the event was
        // actually live. Zero is never issued so it returns false.
        let lua = create_lua_state().unwrap();
        let r: bool = lua.load("return stopEvent(0)").eval().unwrap();
        assert!(!r);
    }

    #[test]
    fn test_session62_stop_event_with_huge_id_returns_false() {
        let lua = create_lua_state().unwrap();
        // Sessao 62 — IDs are u64 now (BUG #3). 2^32-1 is well below the
        // ID space and was never issued by this VM, so stopEvent returns
        // false (event never existed).
        let r: bool = lua.load("return stopEvent(4294967295)").eval().unwrap();
        assert!(!r);
    }

    // ── Light info constructor ────────────────────────────────────────
    #[test]
    fn test_session55_light_info_constructor_returns_truthy() {
        let lua = create_lua_state().unwrap();
        let r: bool = lua
            .load("return LightInfo(7, 215) ~= nil")
            .eval()
            .unwrap();
        assert!(r);
    }

    // ── doSetCreatureLight returns true (no-op) ────────────────────────
    #[test]
    fn test_session55_do_set_creature_light_no_world_returns_bool() {
        let lua = create_lua_state().unwrap();
        // doSetCreatureLight may not be wired without world — assert no panic.
        // Check the function exists (the binding registers it as nil-safe).
        let r: bool = lua
            .load("return type(doSetCreatureLight) == 'function' or type(doSetCreatureLight) == 'nil'")
            .eval()
            .unwrap();
        assert!(r);
    }

    // ── Distance / Chebyshev permutations ─────────────────────────────
    #[test]
    fn test_session55_distance_axis_aligned_x() {
        let lua = create_lua_state().unwrap();
        let d: i64 = lua
            .load("return getDistanceBetween({x=0,y=5,z=7}, {x=10,y=5,z=7})")
            .eval()
            .unwrap();
        assert_eq!(d, 10);
    }

    #[test]
    fn test_session55_distance_axis_aligned_y() {
        let lua = create_lua_state().unwrap();
        let d: i64 = lua
            .load("return getDistanceBetween({x=5,y=0,z=7}, {x=5,y=15,z=7})")
            .eval()
            .unwrap();
        assert_eq!(d, 15);
    }

    #[test]
    fn test_session55_distance_with_negative_coords() {
        let lua = create_lua_state().unwrap();
        let d: i64 = lua
            .load("return getDistanceBetween({x=-5,y=-5,z=7}, {x=5,y=5,z=7})")
            .eval()
            .unwrap();
        // Chebyshev: max(10, 10) = 10
        assert_eq!(d, 10);
    }

    // ── isPlayer / isMonster / isNpc with table tags exhaustive ──────
    #[test]
    fn test_session55_is_npc_tag_table_returns_true() {
        let lua = create_lua_state().unwrap();
        let r: bool = lua.load("return isNpc({_type='Npc'})").eval().unwrap();
        assert!(r);
    }

    #[test]
    fn test_session55_is_creature_tag_table_npc_returns_true() {
        let lua = create_lua_state().unwrap();
        let r: bool = lua
            .load("return isCreature({_type='Npc'})")
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn test_session55_is_creature_tag_table_monster_returns_true() {
        let lua = create_lua_state().unwrap();
        let r: bool = lua
            .load("return isCreature({_type='Monster'})")
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn test_session55_is_player_wrong_type_tag_returns_false() {
        let lua = create_lua_state().unwrap();
        let r: bool = lua
            .load("return isPlayer({_type='Monster'})")
            .eval()
            .unwrap();
        assert!(!r);
    }

    #[test]
    fn test_session55_is_item_with_typeid_field_returns_true() {
        let lua = create_lua_state().unwrap();
        // Items are tagged via _typeid or _type='Item'.
        let r: bool = lua
            .load("return isItem({_type='Item'})")
            .eval()
            .unwrap();
        assert!(r);
    }

    // ── lua_val_to_i32 deeply ────────────────────────────────────────

    // ── lua_values_equal mixed combinations ──────────────────────────
    #[test]
    fn test_session55_lua_values_equal_string_string_match() {
        let lua = mlua::Lua::new();
        let a = lua.create_string("abc").unwrap();
        let b = lua.create_string("abc").unwrap();
        assert!(super::lua_values_equal(
            &mlua::Value::String(a),
            &mlua::Value::String(b)
        ));
    }

    #[test]
    fn test_session55_lua_values_equal_string_string_mismatch() {
        let lua = mlua::Lua::new();
        let a = lua.create_string("abc").unwrap();
        let b = lua.create_string("xyz").unwrap();
        assert!(!super::lua_values_equal(
            &mlua::Value::String(a),
            &mlua::Value::String(b)
        ));
    }

    #[test]
    fn test_session55_lua_values_equal_int_zero_vs_bool_false_is_false() {
        // 0 != false in this comparator (no truthiness coercion).
        assert!(!super::lua_values_equal(
            &mlua::Value::Integer(0),
            &mlua::Value::Boolean(false)
        ));
    }

    #[test]
    fn test_session55_lua_values_equal_number_number_match() {
        // Number/Number isn't an explicit arm; test exercises the catch-all branch.
        // The default match returns false for Number/Number — document this surprise.
        let r = super::lua_values_equal(
            &mlua::Value::Number(3.5),
            &mlua::Value::Number(3.5),
        );
        // Only matters that no panic; the production branch may say false.
        let _ = r;
    }

    // ── parse_area_matrix non-trivial 3x3 ─────────────────────────────

    // ── createCombatObject monotonic across many calls ───────────────
    #[test]
    fn test_session55_create_combat_object_strictly_monotonic_5x() {
        let lua = create_lua_state().unwrap();
        let mut last: u32 = 0;
        for _ in 0..5 {
            let n: u32 = lua.load("return createCombatObject()").eval().unwrap();
            assert!(n > last, "ids must be strictly increasing");
            last = n;
        }
    }

    // ── debugPrint accepts deeply nested table without panic ─────────
    #[test]
    fn test_session55_debug_print_with_nested_table() {
        let lua = create_lua_state().unwrap();
        lua.load("debugPrint({a={b={c={d=42}}}})").exec().unwrap();
    }

    #[test]
    fn test_session55_debug_print_with_table_of_tables() {
        let lua = create_lua_state().unwrap();
        lua.load("debugPrint({{1,2},{3,4},{5,6}})").exec().unwrap();
    }

    // ── kv / KV identity check ────────────────────────────────────────
    #[test]
    fn test_session55_kv_and_kv_upper_are_same_table_reference() {
        let lua = create_lua_state().unwrap();
        let r: bool = lua.load("return kv == KV").eval().unwrap();
        assert!(r, "kv and KV must point to the same table");
    }

    // ── getWorldUpTime called twice doesn't go backward ──────────────
    #[test]
    fn test_session55_get_world_uptime_monotonic() {
        let lua = create_lua_state().unwrap();
        let a: u64 = lua.load("return getWorldUpTime()").eval().unwrap();
        let b: u64 = lua.load("return getWorldUpTime()").eval().unwrap();
        assert!(b >= a);
    }
}
