//! Lua bindings for Zone class.
//!
//! Maps to C++ `src/lua/functions/core/game/zone_functions.cpp` and
//! `src/game/zones/zone.cpp`.
//!
//! ## State persistence
//!
//! `LuaZone` is a per-call userdata: every `Zone(name)` / `Zone.getByName(name)`
//! returns a fresh struct. To survive across calls (so `setRemoveDestination`,
//! `blockFamiliars`, `trapMonsters`, `monsterIcon` keep their values), the
//! per-zone configuration is mirrored into a process-wide registry keyed by
//! lower-cased zone name. The forward map of name → tile positions still lives
//! on `World::map.zones_by_name` / `World::map.zones` (see `world/map.rs`).

use crate::lua::world_bridge::with_world;
use crate::utils::definitions::Position;
use mlua::prelude::*;
use std::collections::HashMap;
use std::sync::Mutex;

/// Per-zone behavioural state mirroring C++ `Zone` member fields.
///
/// Unlike `LuaZone` (which is a fresh userdata each call), this struct is
/// stored once per zone name in [`ZONE_REGISTRY`] and consulted by gameplay
/// code (familiar summon, monster movement, after-spawn icon overrides).
#[derive(Debug, Clone, Default)]
pub struct ZoneState {
    /// Destination players are teleported to when `removePlayers()` runs.
    /// Mirrors C++ `Zone::removeDestination`. `None` falls back to temple.
    pub remove_destination: Option<Position>,
    /// If true, summoned familiars cannot enter the zone. Mirrors the
    /// `Zone:blockFamiliars()` hook in `data/libs/systems/zones.lua`.
    pub block_familiars: bool,
    /// If true, monsters inside cannot leave the zone. Mirrors
    /// `Zone:trapMonsters()` in `data/libs/systems/zones.lua`.
    pub trap_monsters: bool,
    /// Icon override applied to monsters spawned inside the zone:
    /// `(category, icon, count)`. Mirrors `Zone:monsterIcon(...)` in the Lua
    /// libs — gameplay code reads it after spawn to call `creature:setIcon`.
    pub monster_icon: Option<(u8, u16, u16)>,
}

static ZONE_REGISTRY: Mutex<Option<HashMap<String, ZoneState>>> = Mutex::new(None);

fn with_registry<F, R>(f: F) -> R
where
    F: FnOnce(&mut HashMap<String, ZoneState>) -> R,
{
    let mut guard = ZONE_REGISTRY.lock().unwrap_or_else(|e| {
        // Mutex was poisoned by a previous panic — recover the inner state.
        ZONE_REGISTRY.clear_poison();
        e.into_inner()
    });
    let map = guard.get_or_insert_with(HashMap::new);
    f(map)
}

fn registry_get_state(name: &str) -> ZoneState {
    let key = name.to_lowercase();
    with_registry(|m| m.get(&key).cloned().unwrap_or_default())
}

fn registry_mutate<F>(name: &str, f: F)
where
    F: FnOnce(&mut ZoneState),
{
    let key = name.to_lowercase();
    with_registry(|m| f(m.entry(key).or_default()));
}

/// Public read-only accessor for gameplay code that needs to consult zone
/// flags (combat/AI/familiar code paths).
#[allow(dead_code)]
pub fn zone_state(name: &str) -> ZoneState {
    registry_get_state(name)
}

/// Reset the registry (used by tests).
#[cfg(test)]
fn reset_registry() {
    with_registry(|m| m.clear());
}

#[derive(Debug, Clone)]
pub struct LuaZone {
    pub name: String,
    pub positions: Vec<(u16, u16, u8)>,
    pub monsters_allowed: bool,
    pub players_allowed: bool,
}

impl Default for LuaZone {
    fn default() -> Self {
        Self {
            name: String::new(),
            positions: Vec::new(),
            monsters_allowed: true,
            players_allowed: true,
        }
    }
}

/// Extract `(x, y, z)` from a Lua position-shaped value (table or userdata).
fn extract_pos(val: &LuaValue) -> Option<(u16, u16, u8)> {
    match val {
        LuaValue::Table(t) => Some((
            t.get::<u16>("x").unwrap_or(0),
            t.get::<u16>("y").unwrap_or(0),
            t.get::<u8>("z").unwrap_or(0),
        )),
        LuaValue::UserData(ud) => {
            if let Ok(pos) = ud.borrow::<Position>() {
                return Some((pos.x, pos.y, pos.z));
            }
            if let (Ok(x), Ok(y), Ok(z)) = (
                ud.get::<u16>("x"),
                ud.get::<u16>("y"),
                ud.get::<u8>("z"),
            ) {
                return Some((x, y, z));
            }
            None
        }
        _ => None,
    }
}

/// Build a Lua table representing a Position (matches the convention used
/// elsewhere in `position_functions.rs`).
fn pos_to_table(lua: &Lua, x: u16, y: u16, z: u8) -> LuaResult<LuaTable> {
    let t = lua.create_table()?;
    t.set("x", x)?;
    t.set("y", y)?;
    t.set("z", z)?;
    Ok(t)
}

impl mlua::UserData for LuaZone {
    fn add_methods<M: LuaUserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("getName", |_, z, ()| Ok(z.name.clone()));
        methods.add_method("getPositions", |lua, z, ()| {
            let table = lua.create_table()?;
            for (i, &(x, y, zz)) in z.positions.iter().enumerate() {
                table.set(i + 1, pos_to_table(lua, x, y, zz)?)?;
            }
            Ok(table)
        });
        methods.add_method_mut("setPositions", |_, z, positions: Option<LuaTable>| {
            if let Some(table) = positions {
                z.positions.clear();
                for pair in table.pairs::<i32, LuaTable>() {
                    if let Ok((_i, pos)) = pair {
                        let x: u16 = pos.get("x").unwrap_or(0);
                        let y: u16 = pos.get("y").unwrap_or(0);
                        let zz: u8 = pos.get("z").unwrap_or(0);
                        z.positions.push((x, y, zz));
                    }
                }
            }
            Ok(true)
        });
        // Aceita Position (tabela com x,y,z) ou userdata com get("x")/get("y")/get("z")
        methods.add_method_mut(
            "addArea",
            |_, z, (from_pos, to_pos): (LuaValue, LuaValue)| {
                let Some((fx, fy, fz)) = extract_pos(&from_pos) else {
                    return Err(mlua::Error::runtime(
                        "expected Position table or userdata",
                    ));
                };
                let Some((tx, ty, tz)) = extract_pos(&to_pos) else {
                    return Err(mlua::Error::runtime(
                        "expected Position table or userdata",
                    ));
                };
                // Normalize from/to so callers passing reversed corners still
                // produce a non-empty cuboid (C++ Zone tolerates either order).
                let (fx, tx) = (fx.min(tx), fx.max(tx));
                let (fy, ty) = (fy.min(ty), fy.max(ty));
                let (fz, tz) = (fz.min(tz), fz.max(tz));
                let name = z.name.clone();
                for x in fx..=tx {
                    for y in fy..=ty {
                        for zz in fz..=tz {
                            z.positions.push((x, y, zz));
                        }
                    }
                }
                // Mirror positions into World::map.zones so game code (monster AI,
                // combat, movement) can query `map.zones_for_tile(pos)` and react.
                crate::lua::world_bridge::with_world_mut(|w| {
                    let mut map = w.map.write();
                    let zone_id = map.get_or_create_zone_id(&name);
                    for x in fx..=tx {
                        for y in fy..=ty {
                            for zz in fz..=tz {
                                map.add_tile_to_zone(
                                    zone_id,
                                    Position { x, y, z: zz },
                                );
                            }
                        }
                    }
                });
                Ok(true)
            },
        );
        methods.add_method_mut(
            "subtractArea",
            |_, z, (from_pos, to_pos): (Option<LuaValue>, Option<LuaValue>)| {
                if let (Some(from), Some(to)) = (from_pos, to_pos) {
                    let (fx, fy, fz) = extract_pos(&from).unwrap_or((0, 0, 0));
                    let (tx, ty, tz) = extract_pos(&to).unwrap_or((0, 0, 0));
                    // Normalize from/to to tolerate reversed corners.
                    let (fx, tx) = (fx.min(tx), fx.max(tx));
                    let (fy, ty) = (fy.min(ty), fy.max(ty));
                    let (fz, tz) = (fz.min(tz), fz.max(tz));
                    z.positions.retain(|&(x, y, zz)| {
                        !(x >= fx && x <= tx && y >= fy && y <= ty && zz >= fz && zz <= tz)
                    });
                    let name = z.name.clone();
                    crate::lua::world_bridge::with_world_mut(|w| {
                        let mut map = w.map.write();
                        if let Some(zone_id) = map.get_zone_id(&name) {
                            for x in fx..=tx {
                                for y in fy..=ty {
                                    for zz in fz..=tz {
                                        map.remove_tile_from_zone(
                                            zone_id,
                                            Position { x, y, z: zz },
                                        );
                                    }
                                }
                            }
                        }
                    });
                }
                Ok(true)
            },
        );
        methods.add_method_mut("setMonsterVariant", |_, _z, _variant: String| Ok(true));
        // ── getCreatures — query spatial index for all creatures in zone ──
        methods.add_method("getCreatures", |lua, z, ()| {
            use crate::lua::functions::game_functions::push_creature_ref;
            let table = lua.create_table()?;
            let creature_ids = with_world(|w| {
                let mut ids = Vec::new();
                for &(x, y, zz) in &z.positions {
                    if let Some(cids) = w.positions.get(&(x, y, zz)) {
                        ids.extend(cids.iter().copied());
                    }
                }
                ids.sort_unstable();
                ids.dedup();
                ids
            })
            .unwrap_or_default();
            for (i, cid) in creature_ids.into_iter().enumerate() {
                table.set(i + 1, push_creature_ref(lua, cid)?)?;
            }
            Ok(table)
        });
        // ── getPlayers — only players in the zone ──
        methods.add_method("getPlayers", |lua, z, ()| {
            let table = lua.create_table()?;
            let player_ids = with_world(|w| {
                let mut ids = Vec::new();
                for &(x, y, zz) in &z.positions {
                    if let Some(cids) = w.positions.get(&(x, y, zz)) {
                        for &cid in cids {
                            if w.players.contains_key(&cid) {
                                ids.push(cid);
                            }
                        }
                    }
                }
                ids.sort_unstable();
                ids.dedup();
                ids
            })
            .unwrap_or_default();
            for (i, pid) in player_ids.into_iter().enumerate() {
                table.set(
                    i + 1,
                    lua.create_userdata(crate::lua::refs::LuaPlayerRef(pid))?,
                )?;
            }
            Ok(table)
        });
        // ── getMonsters — only monsters in the zone ──
        methods.add_method("getMonsters", |lua, z, ()| {
            let table = lua.create_table()?;
            let monster_ids = with_world(|w| {
                let mut ids = Vec::new();
                for &(x, y, zz) in &z.positions {
                    if let Some(cids) = w.positions.get(&(x, y, zz)) {
                        for &cid in cids {
                            if w.monsters.contains_key(&cid) {
                                ids.push(cid);
                            }
                        }
                    }
                }
                ids.sort_unstable();
                ids.dedup();
                ids
            })
            .unwrap_or_default();
            for (i, mid) in monster_ids.into_iter().enumerate() {
                table.set(
                    i + 1,
                    lua.create_userdata(crate::lua::refs::LuaMonsterRef(mid))?,
                )?;
            }
            Ok(table)
        });
        // ── getNpcs — only NPCs in the zone ──
        methods.add_method("getNpcs", |lua, z, ()| {
            use crate::lua::functions::game_functions::push_creature_ref;
            let table = lua.create_table()?;
            let npc_ids = with_world(|w| {
                let mut ids = Vec::new();
                for &(x, y, zz) in &z.positions {
                    if let Some(cids) = w.positions.get(&(x, y, zz)) {
                        for &cid in cids {
                            if w.npcs.contains_key(&cid) {
                                ids.push(cid);
                            }
                        }
                    }
                }
                ids.sort_unstable();
                ids.dedup();
                ids
            })
            .unwrap_or_default();
            for (i, nid) in npc_ids.into_iter().enumerate() {
                table.set(i + 1, push_creature_ref(lua, nid)?)?;
            }
            Ok(table)
        });
        // ── getItems — iterate map tiles in zone, collect non-ground items ──
        // Mirrors C++ `Zone::getItems()` (which uses an itemsCache populated
        // by `itemAdded`/`itemRemoved`). We rebuild on demand by scanning
        // `Tile::items` for each position; ground items (idx 0) are skipped to
        // match C++ semantics that exclude floor tiles. Items are returned as
        // proper `Item` userdata via `push_item_ref`.
        methods.add_method("getItems", |lua, z, ()| {
            use crate::lua::functions::item_functions::push_item_ref;
            let table = lua.create_table()?;
            let collected: Vec<(u16, u16, u8, u16, u8)> = with_world(|w| {
                let map = w.map.read();
                let mut out = Vec::new();
                for &(x, y, zz) in &z.positions {
                    if let Some(tile) = map.get_tile(&Position { x, y, z: zz }) {
                        // Skip ground (index 0) — C++ Zone tracks "items" as
                        // non-ground placed objects.
                        for (idx, item) in tile.items.iter().enumerate().skip(1) {
                            if idx > u16::MAX as usize {
                                break;
                            }
                            out.push((x, y, zz, item.type_id, item.subtype.max(1)));
                        }
                    }
                }
                out
            })
            .unwrap_or_default();
            for (i, (x, y, zz, type_id, subtype)) in collected.into_iter().enumerate() {
                let item = push_item_ref(
                    lua,
                    None,
                    type_id,
                    Some(Position { x, y, z: zz }),
                    None,
                    subtype as u16,
                )?;
                table.set(i + 1, item)?;
            }
            Ok(table)
        });
        // ── removePlayers — teleport every player out (or kick if no dest) ──
        // Mirrors C++ `Zone::removePlayers`: teleport via `internalTeleport`
        // to `getRemoveDestination(player)`; we use the configured
        // `remove_destination` when set, otherwise the player's
        // town temple position (already stored on the Player struct).
        methods.add_method("removePlayers", |_, z, ()| {
            let dest = registry_get_state(&z.name).remove_destination;
            let player_ids = with_world(|w| {
                let mut ids = Vec::new();
                for &(x, y, zz) in &z.positions {
                    if let Some(cids) = w.positions.get(&(x, y, zz)) {
                        for &cid in cids {
                            if w.players.contains_key(&cid) {
                                ids.push(cid);
                            }
                        }
                    }
                }
                ids.sort_unstable();
                ids.dedup();
                ids
            })
            .unwrap_or_default();

            for pid in player_ids {
                crate::lua::world_bridge::with_world_mut(|w| {
                    // Resolve per-player destination: explicit override takes
                    // priority, then town temple via house_system, then
                    // fallback to current position (no-op). Mirrors C++
                    // `Zone::getRemoveDestination(creature)`.
                    let town_id = w.players.get(&pid).map(|p| p.town_id);
                    let temple = town_id
                        .and_then(|id| w.house_system.get_town(id))
                        .map(|t| t.temple_position)
                        .filter(|p| p.x != 0 || p.y != 0);
                    let target = dest
                        .or(temple)
                        .or_else(|| w.creatures.get(&pid).map(|c| c.position));
                    if let Some(tp) = target {
                        w.teleport_player(pid, tp);
                    }
                });
            }
            Ok(true)
        });
        // ── removeMonsters — despawn every monster in the zone ──
        methods.add_method("removeMonsters", |_, z, ()| {
            let monster_ids = with_world(|w| {
                let mut ids = Vec::new();
                for &(x, y, zz) in &z.positions {
                    if let Some(cids) = w.positions.get(&(x, y, zz)) {
                        for &cid in cids {
                            if w.monsters.contains_key(&cid) {
                                ids.push(cid);
                            }
                        }
                    }
                }
                ids.sort_unstable();
                ids.dedup();
                ids
            })
            .unwrap_or_default();
            for mid in monster_ids {
                remove_creature_internal(mid);
            }
            Ok(true)
        });
        // ── removeNpcs — despawn every NPC in the zone ──
        methods.add_method("removeNpcs", |_, z, ()| {
            let npc_ids = with_world(|w| {
                let mut ids = Vec::new();
                for &(x, y, zz) in &z.positions {
                    if let Some(cids) = w.positions.get(&(x, y, zz)) {
                        for &cid in cids {
                            if w.npcs.contains_key(&cid) {
                                ids.push(cid);
                            }
                        }
                    }
                }
                ids.sort_unstable();
                ids.dedup();
                ids
            })
            .unwrap_or_default();
            for nid in npc_ids {
                remove_creature_internal(nid);
            }
            Ok(true)
        });
        // ── blockFamiliars — flag stored in registry, consulted at summon ──
        methods.add_method("blockFamiliars", |_, z, ()| {
            registry_mutate(&z.name, |s| s.block_familiars = true);
            Ok(true)
        });
        // ── setRemoveDestination — store target position for removePlayers ──
        methods.add_method("setRemoveDestination", |_, z, pos: LuaValue| {
            let pos = extract_pos(&pos);
            registry_mutate(&z.name, |s| {
                s.remove_destination = pos.map(|(x, y, zz)| Position { x, y, z: zz });
            });
            Ok(true)
        });
        // ── getRemoveDestination — read back stored destination ──
        methods.add_method("getRemoveDestination", |lua, z, ()| {
            match registry_get_state(&z.name).remove_destination {
                Some(p) => pos_to_table(lua, p.x, p.y, p.z).map(LuaValue::Table),
                None => Ok(LuaNil),
            }
        });
        // ── refresh — rebuild reverse index for every zone tile ──
        // Mirrors C++ `Zone::refresh` which clears caches + calls
        // `Map::refreshZones(pos)` for each position. We don't keep
        // per-zone weak caches (queries iterate spatial index on demand),
        // so the meaningful work is just refreshing the reverse index.
        methods.add_method("refresh", |_, z, ()| {
            crate::lua::world_bridge::with_world_mut(|w| {
                let mut map = w.map.write();
                for &(x, y, zz) in &z.positions {
                    map.refresh_zones(Position { x, y, z: zz });
                }
            });
            Ok(true)
        });
        // ── addMonster — spawn monster at position (must be inside zone) ──
        methods.add_method(
            "addMonster",
            |lua, z, (name, pos): (Option<String>, Option<LuaValue>)| {
                let Some(name) = name else {
                    return Ok(LuaNil);
                };
                let Some((x, y, zz)) = pos.as_ref().and_then(extract_pos) else {
                    return Ok(LuaNil);
                };
                if !z.positions.contains(&(x, y, zz)) {
                    // Position outside zone — spawn rejected, matches C++ scoping
                    return Ok(LuaNil);
                }
                // Delegate to the existing Game.createMonster machinery so
                // outfit/health/spawn-effects stay consistent.
                let game: LuaTable = lua.globals().get("Game")?;
                let create: LuaFunction = game.get("createMonster")?;
                let pos_table = pos_to_table(lua, x, y, zz)?;
                create.call::<LuaValue>((name, LuaValue::Table(pos_table)))
            },
        );
        // ── addNpc — spawn NPC at position (must be inside zone) ──
        methods.add_method(
            "addNpc",
            |lua, z, (name, pos): (Option<String>, Option<LuaValue>)| {
                let Some(name) = name else {
                    return Ok(LuaNil);
                };
                let Some((x, y, zz)) = pos.as_ref().and_then(extract_pos) else {
                    return Ok(LuaNil);
                };
                if !z.positions.contains(&(x, y, zz)) {
                    return Ok(LuaNil);
                }
                let game: LuaTable = lua.globals().get("Game")?;
                let create: LuaFunction = game.get("createNpc")?;
                let pos_table = pos_to_table(lua, x, y, zz)?;
                create.call::<LuaValue>((name, LuaValue::Table(pos_table)))
            },
        );
        // ── countPlayers — count players in zone ──
        methods.add_method("countPlayers", |_, z, ()| {
            Ok(with_world(|w| {
                let mut count = 0u32;
                let mut seen = std::collections::HashSet::new();
                for &(x, y, zz) in &z.positions {
                    if let Some(cids) = w.positions.get(&(x, y, zz)) {
                        for &cid in cids {
                            if w.players.contains_key(&cid) && seen.insert(cid) {
                                count += 1;
                            }
                        }
                    }
                }
                count
            })
            .unwrap_or(0))
        });
        // ── countMonsters — count monsters in zone ──
        methods.add_method("countMonsters", |_, z, ()| {
            Ok(with_world(|w| {
                let mut count = 0u32;
                let mut seen = std::collections::HashSet::new();
                for &(x, y, zz) in &z.positions {
                    if let Some(cids) = w.positions.get(&(x, y, zz)) {
                        for &cid in cids {
                            if w.monsters.contains_key(&cid) && seen.insert(cid) {
                                count += 1;
                            }
                        }
                    }
                }
                count
            })
            .unwrap_or(0))
        });
        // ── New methods to fix test FAILs ──
        methods.add_method("randomPosition", |lua, z, ()| {
            if z.positions.is_empty() {
                let t = pos_to_table(lua, 0, 0, 0)?;
                return Ok(LuaValue::Table(t));
            }
            let idx = (std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos() as usize)
                % z.positions.len();
            let (x, y, zz) = z.positions[idx];
            let t = pos_to_table(lua, x, y, zz)?;
            Ok(LuaValue::Table(t))
        });
        // ── sendTextMessage — broadcast to every player in the zone ──
        // Args: (msg_type: u8, text: string). Variadic to tolerate the legacy
        // call shapes seen in the data pack.
        methods.add_method(
            "sendTextMessage",
            |_, z, args: mlua::Variadic<LuaValue>| {
                let msg_type: u8 = args
                    .get(0)
                    .and_then(|v| match v {
                        LuaValue::Integer(i) => Some(*i as u8),
                        LuaValue::Number(n) => Some(*n as u8),
                        _ => None,
                    })
                    .unwrap_or(20); // MESSAGE_INFO_DESCR fallback
                let text: String = args
                    .get(1)
                    .and_then(|v| match v {
                        LuaValue::String(s) => Some(s.to_string_lossy().to_string()),
                        _ => None,
                    })
                    .unwrap_or_default();
                if text.is_empty() {
                    return Ok(true);
                }
                let player_ids = with_world(|w| {
                    let mut ids = Vec::new();
                    for &(x, y, zz) in &z.positions {
                        if let Some(cids) = w.positions.get(&(x, y, zz)) {
                            for &cid in cids {
                                if w.players.contains_key(&cid) {
                                    ids.push(cid);
                                }
                            }
                        }
                    }
                    ids.sort_unstable();
                    ids.dedup();
                    ids
                })
                .unwrap_or_default();
                with_world(|w| {
                    for pid in player_ids {
                        w.send_to_player(
                            pid,
                            crate::game::game::WorldToPlayerMessage::TextMessage {
                                text: text.clone(),
                                message_type: msg_type,
                            },
                        );
                    }
                });
                Ok(true)
            },
        );
        methods.add_method("isInZone", |_, z, pos: Option<LuaValue>| {
            let Some(pos) = pos else { return Ok(false) };
            let Some((x, y, zz)) = extract_pos(&pos) else {
                return Ok(false);
            };
            Ok(z.positions.contains(&(x, y, zz)))
        });
        methods.add_method("getRandomPlayer", |lua, z, ()| {
            let player_ids = with_world(|w| {
                let mut ids = Vec::new();
                for &(x, y, zz) in &z.positions {
                    if let Some(cids) = w.positions.get(&(x, y, zz)) {
                        for &cid in cids {
                            if w.players.contains_key(&cid) {
                                ids.push(cid);
                            }
                        }
                    }
                }
                ids.sort_unstable();
                ids.dedup();
                ids
            })
            .unwrap_or_default();
            if player_ids.is_empty() {
                return Ok(LuaValue::Boolean(false));
            }
            let idx = (std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos() as usize)
                % player_ids.len();
            let pid = player_ids[idx];
            Ok(LuaValue::UserData(
                lua.create_userdata(crate::lua::refs::LuaPlayerRef(pid))?,
            ))
        });
        methods.add_method(
            "getMonstersByName",
            |lua, z, name: Option<String>| {
                let table = lua.create_table()?;
                let Some(target) = name else {
                    return Ok(table);
                };
                let target_lc = target.to_lowercase();
                let monster_ids = with_world(|w| {
                    let mut ids = Vec::new();
                    for &(x, y, zz) in &z.positions {
                        if let Some(cids) = w.positions.get(&(x, y, zz)) {
                            for &cid in cids {
                                if let Some(creature) = w.creatures.get(&cid) {
                                    if w.monsters.contains_key(&cid)
                                        && creature.name.to_lowercase() == target_lc
                                    {
                                        ids.push(cid);
                                    }
                                }
                            }
                        }
                    }
                    ids.sort_unstable();
                    ids.dedup();
                    ids
                })
                .unwrap_or_default();
                for (i, mid) in monster_ids.into_iter().enumerate() {
                    table.set(
                        i + 1,
                        lua.create_userdata(crate::lua::refs::LuaMonsterRef(mid))?,
                    )?;
                }
                Ok(table)
            },
        );
        // ── trapMonsters — flag stored in registry, consulted on movement ──
        methods.add_method("trapMonsters", |_, z, ()| {
            registry_mutate(&z.name, |s| s.trap_monsters = true);
            Ok(true)
        });
        // ── monsterIcon — store icon override (category, icon, count) ──
        // Args: (category: u8, icon: u16, count: u16). Tolerant to the legacy
        // single-arg form (just the icon id) used by some scripts.
        methods.add_method(
            "monsterIcon",
            |_, z, args: mlua::Variadic<LuaValue>| {
                let cat: u8 = args
                    .get(0)
                    .and_then(|v| match v {
                        LuaValue::Integer(i) => Some(*i as u8),
                        LuaValue::Number(n) => Some(*n as u8),
                        _ => None,
                    })
                    .unwrap_or(0);
                let icon: u16 = args
                    .get(1)
                    .and_then(|v| match v {
                        LuaValue::Integer(i) => Some(*i as u16),
                        LuaValue::Number(n) => Some(*n as u16),
                        _ => None,
                    })
                    .unwrap_or(0);
                let count: u16 = args
                    .get(2)
                    .and_then(|v| match v {
                        LuaValue::Integer(i) => Some(*i as u16),
                        LuaValue::Number(n) => Some(*n as u16),
                        _ => None,
                    })
                    .unwrap_or(0);
                registry_mutate(&z.name, |s| s.monster_icon = Some((cat, icon, count)));
                Ok(true)
            },
        );
        methods.add_method("getByName", |_, _z, name: Option<String>| {
            Ok(LuaZone {
                name: name.unwrap_or_default(),
                ..Default::default()
            })
        });
        // ── getAll — return every registered zone (Map zones + Lua registry).
        methods.add_method("getAll", |lua, _z, ()| {
            collect_all_zones(lua)
        });
    }
}

/// Collect a Lua table containing every known zone (from `Map::zones_by_name`
/// for OTBM/load-time registrations and from the `ZONE_REGISTRY` for runtime
/// Lua-only zones).
fn collect_all_zones(lua: &Lua) -> LuaResult<LuaTable> {
    let table = lua.create_table()?;

    let mut names: Vec<String> = with_world(|w| {
        let map = w.map.read();
        map.zones_by_name.keys().cloned().collect()
    })
    .unwrap_or_default();

    with_registry(|reg| {
        for name in reg.keys() {
            // Only push the registry-only entries when the world doesn't
            // already know the zone — avoid duplicates after addArea() ran.
            if !names.iter().any(|n| n.eq_ignore_ascii_case(name)) {
                names.push(name.clone());
            }
        }
    });

    names.sort();
    names.dedup_by(|a, b| a.eq_ignore_ascii_case(b));

    for (i, name) in names.into_iter().enumerate() {
        let positions = with_world(|w| {
            let map = w.map.read();
            map.get_zone_id(&name)
                .and_then(|id| map.zones.get(&id).cloned())
                .map(|set| {
                    let mut v: Vec<(u16, u16, u8)> = set.into_iter().collect();
                    v.sort_unstable();
                    v
                })
                .unwrap_or_default()
        })
        .unwrap_or_default();
        table.set(
            i + 1,
            LuaZone {
                name,
                positions,
                ..Default::default()
            },
        )?;
    }
    Ok(table)
}

/// Despawn a creature (monster or NPC) by id, broadcasting `CreatureDisappear`
/// to spectators and clearing engine state. Helper shared between
/// `removeMonsters` / `removeNpcs`.
fn remove_creature_internal(cid: u32) {
    crate::lua::world_bridge::with_world_mut(|w| {
        let pos = match w.creatures.get(&cid) {
            Some(c) => c.position,
            None => return,
        };
        // Stack pos: 1 mirrors the `Creature:remove()` binding in
        // `creature_functions.rs` (line 383). Best-effort — the client
        // forgives a stale stack and falls back to "remove by id".
        w.broadcast_in_range(
            &pos,
            9,
            7,
            crate::game::game::WorldToPlayerMessage::CreatureDisappear {
                creature_id: cid,
                position: pos,
                stack_pos: 1,
            },
        );
        w.position_remove_pub(cid, &pos);
        w.creatures.remove(&cid);
        w.monsters.remove(&cid);
        w.npcs.remove(&cid);
    });
}

pub fn register_zone(lua: &Lua) -> LuaResult<()> {
    // Zone() — callable constructor + static methods
    let zone_meta = lua.create_table()?;
    zone_meta.set(
        "__call",
        lua.create_function(|_, (_self, name): (LuaValue, String)| {
            Ok(LuaZone {
                name,
                ..Default::default()
            })
        })?,
    )?;

    let zone_table = lua.create_table()?;
    zone_table.set(
        "getByName",
        lua.create_function(|_, name: String| {
            Ok(LuaZone {
                name,
                ..Default::default()
            })
        })?,
    )?;
    zone_table.set(
        "getAll",
        lua.create_function(|lua, ()| collect_all_zones(lua))?,
    )?;
    zone_table.set_metatable(Some(zone_meta));
    lua.globals().set("Zone", zone_table)?;

    Ok(())
}

// ════════════════════════════════════════════════════════════════════════
// Tests — Lua-facing API surface. World-dependent paths return defaults
// when no world is bound (tests run with a bare `Lua::new()`).
// ════════════════════════════════════════════════════════════════════════

#[cfg(test)]
mod tests {
    use super::*;

    /// Serializes registry-touching tests — `cargo test` runs unit tests in
    /// parallel by default and the registry is process-global.
    static TEST_SERIAL: Mutex<()> = Mutex::new(());

    /// Holds the serialization lock for the lifetime of one test. Returned
    /// alongside the Lua VM so tests that touch [`ZONE_REGISTRY`] don't race
    /// with one another (the registry is process-global state).
    pub struct TestGuard {
        _g: std::sync::MutexGuard<'static, ()>,
        pub lua: Lua,
    }

    impl std::ops::Deref for TestGuard {
        type Target = Lua;
        fn deref(&self) -> &Lua {
            &self.lua
        }
    }

    fn fresh_lua() -> TestGuard {
        let g = TEST_SERIAL.lock().unwrap_or_else(|e| {
            TEST_SERIAL.clear_poison();
            e.into_inner()
        });
        TestGuard {
            _g: g,
            lua: build_lua_vm(),
        }
    }

    fn build_lua_vm() -> Lua {
        let lua = Lua::new();
        register_zone(&lua).unwrap();
        // Provide minimal test doubles for Game.createMonster/createNpc so addMonster/
        // addNpc tests can verify dispatch without spinning up a world.
        let game: LuaTable = lua.create_table().unwrap();
        game.set(
            "createMonster",
            lua.create_function(|lua, (name, pos): (String, LuaValue)| {
                let t = lua.create_table()?;
                t.set("kind", "monster")?;
                t.set("name", name)?;
                t.set("pos", pos)?;
                Ok(t)
            })
            .unwrap(),
        )
        .unwrap();
        game.set(
            "createNpc",
            lua.create_function(|lua, (name, pos): (String, LuaValue)| {
                let t = lua.create_table()?;
                t.set("kind", "npc")?;
                t.set("name", name)?;
                t.set("pos", pos)?;
                Ok(t)
            })
            .unwrap(),
        )
        .unwrap();
        lua.globals().set("Game", game).unwrap();
        reset_registry();
        lua
    }

    fn make_zone(lua: &TestGuard, name: &str, positions: &[(u16, u16, u8)]) -> LuaAnyUserData {
        let lua = &lua.lua;
        let zone = LuaZone {
            name: name.to_string(),
            positions: positions.to_vec(),
            ..Default::default()
        };
        lua.create_userdata(zone).unwrap()
    }

    #[test]
    fn test_get_name_and_positions() {
        let lua = fresh_lua();
        let zone = make_zone(&lua, "z.test", &[(10, 20, 7), (11, 20, 7)]);
        let name: String = zone.call_method("getName", ()).unwrap();
        assert_eq!(name, "z.test");
        let positions: LuaTable = zone.call_method("getPositions", ()).unwrap();
        assert_eq!(positions.len().unwrap(), 2);
        let p1: LuaTable = positions.get(1).unwrap();
        assert_eq!(p1.get::<u16>("x").unwrap(), 10);
    }

    #[test]
    fn test_set_and_get_remove_destination() {
        let lua = fresh_lua();
        let zone = make_zone(&lua, "z.dest", &[]);
        // Initially nil
        let initial: LuaValue = zone.call_method("getRemoveDestination", ()).unwrap();
        assert!(matches!(initial, LuaNil));
        // Set
        let p = lua.create_table().unwrap();
        p.set("x", 100u16).unwrap();
        p.set("y", 200u16).unwrap();
        p.set("z", 7u8).unwrap();
        let _: bool = zone
            .call_method("setRemoveDestination", LuaValue::Table(p))
            .unwrap();
        // State must have been mirrored to the registry
        let st = zone_state("z.dest");
        assert_eq!(
            st.remove_destination,
            Some(Position { x: 100, y: 200, z: 7 })
        );
        // And reads back through Lua
        let read: LuaTable = zone.call_method("getRemoveDestination", ()).unwrap();
        assert_eq!(read.get::<u16>("x").unwrap(), 100);
        assert_eq!(read.get::<u16>("y").unwrap(), 200);
        assert_eq!(read.get::<u8>("z").unwrap(), 7);
    }

    #[test]
    fn test_block_familiars_persists_across_lookups() {
        let lua = fresh_lua();
        let zone = make_zone(&lua, "z.block", &[]);
        let _: bool = zone.call_method("blockFamiliars", ()).unwrap();
        // A *different* userdata referring to the same zone name must see it.
        let zone2 = make_zone(&lua, "z.block", &[]);
        assert!(zone_state("z.block").block_familiars);
        // Avoid unused-var warning
        let _: String = zone2.call_method("getName", ()).unwrap();
    }

    #[test]
    fn test_trap_monsters_flag() {
        let lua = fresh_lua();
        let zone = make_zone(&lua, "z.trap", &[]);
        assert!(!zone_state("z.trap").trap_monsters);
        let _: bool = zone.call_method("trapMonsters", ()).unwrap();
        assert!(zone_state("z.trap").trap_monsters);
    }

    #[test]
    fn test_monster_icon_stores_tuple() {
        let lua = fresh_lua();
        let zone = make_zone(&lua, "z.icon", &[]);
        let _: bool = zone
            .call_method("monsterIcon", (1u8, 42u16, 3u16))
            .unwrap();
        assert_eq!(zone_state("z.icon").monster_icon, Some((1, 42, 3)));
    }

    #[test]
    fn test_send_text_message_no_world_is_noop() {
        // No world bound → broadcast is a silent no-op (returns true).
        let lua = fresh_lua();
        let zone = make_zone(&lua, "z.msg", &[(10, 10, 7)]);
        let ok: bool = zone
            .call_method("sendTextMessage", (20u8, "hello".to_string()))
            .unwrap();
        assert!(ok);
    }

    #[test]
    fn test_send_text_message_empty_text_is_noop() {
        let lua = fresh_lua();
        let zone = make_zone(&lua, "z.msg", &[(10, 10, 7)]);
        let ok: bool = zone
            .call_method("sendTextMessage", (20u8, String::new()))
            .unwrap();
        assert!(ok);
    }

    #[test]
    fn test_get_items_returns_empty_without_world() {
        let lua = fresh_lua();
        let zone = make_zone(&lua, "z.items", &[(10, 10, 7)]);
        let items: LuaTable = zone.call_method("getItems", ()).unwrap();
        assert_eq!(items.len().unwrap(), 0);
    }

    #[test]
    fn test_remove_players_no_world_is_noop() {
        let lua = fresh_lua();
        let zone = make_zone(&lua, "z.rm", &[(10, 10, 7)]);
        let ok: bool = zone.call_method("removePlayers", ()).unwrap();
        assert!(ok);
    }

    #[test]
    fn test_remove_monsters_no_world_is_noop() {
        let lua = fresh_lua();
        let zone = make_zone(&lua, "z.rm", &[(10, 10, 7)]);
        let ok: bool = zone.call_method("removeMonsters", ()).unwrap();
        assert!(ok);
    }

    #[test]
    fn test_remove_npcs_no_world_is_noop() {
        let lua = fresh_lua();
        let zone = make_zone(&lua, "z.rm", &[(10, 10, 7)]);
        let ok: bool = zone.call_method("removeNpcs", ()).unwrap();
        assert!(ok);
    }

    #[test]
    fn test_refresh_no_world_is_noop() {
        let lua = fresh_lua();
        let zone = make_zone(&lua, "z.refresh", &[(10, 10, 7)]);
        let ok: bool = zone.call_method("refresh", ()).unwrap();
        assert!(ok);
    }

    #[test]
    fn test_add_monster_outside_zone_returns_nil() {
        let lua = fresh_lua();
        let zone = make_zone(&lua, "z.add", &[(10, 10, 7)]);
        let pos = lua.create_table().unwrap();
        pos.set("x", 50u16).unwrap();
        pos.set("y", 50u16).unwrap();
        pos.set("z", 7u8).unwrap();
        let res: LuaValue = zone
            .call_method("addMonster", ("rat".to_string(), LuaValue::Table(pos)))
            .unwrap();
        assert!(matches!(res, LuaNil));
    }

    #[test]
    fn test_add_monster_inside_zone_dispatches_to_create_monster() {
        let lua = fresh_lua();
        let zone = make_zone(&lua, "z.add", &[(10, 10, 7)]);
        let pos = lua.create_table().unwrap();
        pos.set("x", 10u16).unwrap();
        pos.set("y", 10u16).unwrap();
        pos.set("z", 7u8).unwrap();
        let res: LuaTable = zone
            .call_method("addMonster", ("rat".to_string(), LuaValue::Table(pos)))
            .unwrap();
        // Test double Game.createMonster echoes name + kind.
        assert_eq!(res.get::<String>("kind").unwrap(), "monster");
        assert_eq!(res.get::<String>("name").unwrap(), "rat");
    }

    #[test]
    fn test_add_monster_missing_args_returns_nil() {
        let lua = fresh_lua();
        let zone = make_zone(&lua, "z.add", &[(10, 10, 7)]);
        let res: LuaValue = zone
            .call_method::<LuaValue>("addMonster", ())
            .unwrap();
        assert!(matches!(res, LuaNil));
    }

    #[test]
    fn test_add_npc_inside_zone_dispatches() {
        let lua = fresh_lua();
        let zone = make_zone(&lua, "z.add", &[(10, 10, 7)]);
        let pos = lua.create_table().unwrap();
        pos.set("x", 10u16).unwrap();
        pos.set("y", 10u16).unwrap();
        pos.set("z", 7u8).unwrap();
        let res: LuaTable = zone
            .call_method("addNpc", ("baker".to_string(), LuaValue::Table(pos)))
            .unwrap();
        assert_eq!(res.get::<String>("kind").unwrap(), "npc");
        assert_eq!(res.get::<String>("name").unwrap(), "baker");
    }

    #[test]
    fn test_add_npc_outside_zone_returns_nil() {
        let lua = fresh_lua();
        let zone = make_zone(&lua, "z.add", &[(10, 10, 7)]);
        let pos = lua.create_table().unwrap();
        pos.set("x", 100u16).unwrap();
        pos.set("y", 100u16).unwrap();
        pos.set("z", 7u8).unwrap();
        let res: LuaValue = zone
            .call_method("addNpc", ("baker".to_string(), LuaValue::Table(pos)))
            .unwrap();
        assert!(matches!(res, LuaNil));
    }

    #[test]
    fn test_get_all_returns_empty_without_world_or_registry() {
        let lua = fresh_lua();
        let zone = make_zone(&lua, "z.any", &[]);
        let all: LuaTable = zone.call_method("getAll", ()).unwrap();
        assert_eq!(all.len().unwrap(), 0);
    }

    #[test]
    fn test_get_all_includes_registry_only_zones() {
        let lua = fresh_lua();
        // Mutate the registry directly: simulate setRemoveDestination on
        // two zones without the world ever knowing them.
        registry_mutate("z.alpha", |s| s.block_familiars = true);
        registry_mutate("z.beta", |s| s.trap_monsters = true);
        let zone = make_zone(&lua, "anything", &[]);
        let all: LuaTable = zone.call_method("getAll", ()).unwrap();
        assert_eq!(all.len().unwrap(), 2);
    }

    #[test]
    fn test_get_all_static_function() {
        let lua = fresh_lua();
        registry_mutate("z.gamma", |s| s.block_familiars = true);
        let zone_table: LuaTable = lua.globals().get("Zone").unwrap();
        let get_all: LuaFunction = zone_table.get("getAll").unwrap();
        let all: LuaTable = get_all.call(()).unwrap();
        assert_eq!(all.len().unwrap(), 1);
    }

    #[test]
    fn test_is_in_zone() {
        let lua = fresh_lua();
        let zone = make_zone(&lua, "z.in", &[(5, 5, 7)]);
        let pos = lua.create_table().unwrap();
        pos.set("x", 5u16).unwrap();
        pos.set("y", 5u16).unwrap();
        pos.set("z", 7u8).unwrap();
        let inside: bool = zone
            .call_method("isInZone", LuaValue::Table(pos))
            .unwrap();
        assert!(inside);
        let pos2 = lua.create_table().unwrap();
        pos2.set("x", 99u16).unwrap();
        pos2.set("y", 99u16).unwrap();
        pos2.set("z", 7u8).unwrap();
        let outside: bool = zone
            .call_method("isInZone", LuaValue::Table(pos2))
            .unwrap();
        assert!(!outside);
    }

    #[test]
    fn test_zone_state_default() {
        let st = zone_state("never_touched_by_anyone");
        assert!(st.remove_destination.is_none());
        assert!(!st.block_familiars);
        assert!(!st.trap_monsters);
        assert!(st.monster_icon.is_none());
    }

    #[test]
    fn test_random_position_empty_returns_zero() {
        let lua = fresh_lua();
        let zone = make_zone(&lua, "z.rnd", &[]);
        let pos: LuaTable = zone.call_method("randomPosition", ()).unwrap();
        assert_eq!(pos.get::<u16>("x").unwrap(), 0);
        assert_eq!(pos.get::<u16>("y").unwrap(), 0);
        assert_eq!(pos.get::<u8>("z").unwrap(), 0);
    }

    #[test]
    fn test_count_players_no_world_is_zero() {
        let lua = fresh_lua();
        let zone = make_zone(&lua, "z.cp", &[(10, 10, 7)]);
        let n: u32 = zone.call_method("countPlayers", ()).unwrap();
        assert_eq!(n, 0);
    }
}
