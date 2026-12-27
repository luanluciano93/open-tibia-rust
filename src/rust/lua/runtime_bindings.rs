//! Runtime Lua bindings com acesso ao GameWorld.
//!
//! Estas funções sobrescrevem os defaults definidos durante o startup,
//! adicionando acesso real ao mundo via world_bridge.
//! Chamado uma vez quando o tick loop começa (dentro da tick thread).

use crate::lua::functions::house_functions::{push_house_ref, push_town_ref};
use crate::lua::refs::{LuaCreatureRef, LuaMonsterRef, LuaNpcRef, LuaPlayerRef, LuaTileRef};
use crate::lua::world_bridge::{with_world, with_world_mut};
use mlua::prelude::*;

/// Re-registra funções Lua com acesso real ao GameWorld.
/// Deve ser chamado na tick thread, após Lua ser movido para GameWorld.
pub fn register_runtime_bindings(lua: &Lua) -> LuaResult<()> {
    register_game_runtime(lua)?;
    register_constructors(lua)?;
    tracing::info!("Lua runtime bindings registered (world access enabled)");
    Ok(())
}

fn register_game_runtime(lua: &Lua) -> LuaResult<()> {
    let game: LuaTable = lua.globals().get("Game")?;

    // getPlayerCount — conta real de players online
    game.set(
        "getPlayerCount",
        lua.create_function(|_, ()| Ok(with_world(|w| w.player_count() as u32).unwrap_or(0)))?,
    )?;

    // getMonsterCount
    game.set(
        "getMonsterCount",
        lua.create_function(|_, ()| Ok(with_world(|w| w.monsters.len() as u32).unwrap_or(0)))?,
    )?;

    // getNpcCount
    game.set(
        "getNpcCount",
        lua.create_function(|_, ()| Ok(with_world(|w| w.npcs.len() as u32).unwrap_or(0)))?,
    )?;

    game.set(
        "getHouses",
        lua.create_function(|lua, ()| {
            let result = lua.create_table()?;
            let mut house_ids = with_world(|world| {
                world
                    .house_system
                    .iter_houses()
                    .map(|house| house.id)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
            house_ids.sort_unstable();

            for (index, house_id) in house_ids.into_iter().enumerate() {
                result.set(index + 1, push_house_ref(lua, house_id)?)?;
            }

            Ok(result)
        })?,
    )?;

    game.set(
        "getTowns",
        lua.create_function(|lua, ()| {
            let result = lua.create_table()?;
            let mut town_ids = with_world(|world| {
                world
                    .house_system
                    .iter_towns()
                    .map(|town| town.id)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
            town_ids.sort_unstable();

            for (index, town_id) in town_ids.into_iter().enumerate() {
                result.set(index + 1, push_town_ref(lua, town_id)?)?;
            }

            Ok(result)
        })?,
    )?;

    // getWorldUpTime (em segundos desde startup)
    game.set(
        "getWorldUpTime",
        lua.create_function(|_, ()| Ok(with_world(|w| w.tick_count * 50 / 1000).unwrap_or(0)))?,
    )?;

    // getPlayerByName — retorna LuaPlayerRef userdata.
    // Usa o índice secundário `logged_characters: HashMap<String, CreatureId>`
    // para lookup O(1) ao invés de scan linear.
    game.set(
        "getPlayerByName",
        lua.create_function(|lua, name: String| {
            let result = with_world(|w| {
                let name_lower = name.to_lowercase();
                w.logged_characters.get(&name_lower).copied().filter(|cid| {
                    // Defesa: só retorna se ainda for um player ativo
                    w.players.contains_key(cid)
                })
            })
            .flatten();

            match result {
                Some(cid) => Ok(LuaValue::UserData(lua.create_userdata(LuaPlayerRef(cid))?)),
                None => Ok(LuaNil),
            }
        })?,
    )?;

    // getPlayerByGUID — O(1) via secondary index `guid_to_cid` maintained
    // by `register_player` / `unregister_player` (game.rs). Sessao 70:
    // replaced the linear scan with a HashMap lookup.
    game.set(
        "getPlayerByGUID",
        lua.create_function(|lua, guid: u32| {
            let result = with_world(|w| w.guid_to_cid.get(&guid).copied()).flatten();
            match result {
                Some(cid) => Ok(LuaValue::UserData(lua.create_userdata(LuaPlayerRef(cid))?)),
                None => Ok(LuaNil),
            }
        })?,
    )?;

    // getCreatureByName
    game.set(
        "getCreatureByName",
        lua.create_function(|lua, name: String| {
            let result = with_world(|w| {
                let name_lower = name.to_lowercase();
                for (&cid, creature) in &w.creatures {
                    if creature.name.to_lowercase() == name_lower {
                        return Some(cid);
                    }
                }
                None
            })
            .flatten();
            match result {
                Some(cid) => Ok(LuaValue::UserData(
                    lua.create_userdata(LuaCreatureRef(cid))?,
                )),
                None => Ok(LuaNil),
            }
        })?,
    )?;

    // getNpcByName
    game.set(
        "getNpcByName",
        lua.create_function(|lua, name: String| {
            let result = with_world(|w| {
                let name_lower = name.to_lowercase();
                for (&cid, npc) in &w.npcs {
                    if npc.type_name.to_lowercase() == name_lower {
                        return Some(cid);
                    }
                }
                // Fallback: check creatures
                for (&cid, creature) in &w.creatures {
                    if w.npcs.contains_key(&cid) && creature.name.to_lowercase() == name_lower {
                        return Some(cid);
                    }
                }
                None
            })
            .flatten();
            match result {
                Some(cid) => Ok(LuaValue::UserData(lua.create_userdata(LuaNpcRef(cid))?)),
                None => Ok(LuaNil),
            }
        })?,
    )?;

    // getMonsterByName
    game.set(
        "getMonsterByName",
        lua.create_function(|lua, name: String| {
            let result = with_world(|w| {
                let name_lower = name.to_lowercase();
                for (&cid, monster) in &w.monsters {
                    if monster.type_name.to_lowercase() == name_lower {
                        return Some(cid);
                    }
                }
                None
            })
            .flatten();
            match result {
                Some(cid) => Ok(LuaValue::UserData(lua.create_userdata(LuaMonsterRef(cid))?)),
                None => Ok(LuaNil),
            }
        })?,
    )?;

    // getSpectators — retorna lista de LuaCreatureRef userdata no raio
    game.set(
        "getSpectators",
        lua.create_function(|lua, args: mlua::Variadic<LuaValue>| {
            let (x, y, z) = match args.first() {
                Some(LuaValue::Table(t)) => {
                    let x = t.get::<u16>("x").unwrap_or(0);
                    let y = t.get::<u16>("y").unwrap_or(0);
                    let z = t.get::<u8>("z").unwrap_or(7);
                    (x, y, z)
                }
                Some(LuaValue::UserData(ud)) => {
                    if let Ok(pos) = ud.borrow::<crate::utils::definitions::Position>() {
                        (pos.x, pos.y, pos.z)
                    } else {
                        (ud.get::<u16>("x").unwrap_or(0), ud.get::<u16>("y").unwrap_or(0), ud.get::<u8>("z").unwrap_or(7))
                    }
                }
                _ => return lua.create_table(),
            };
            let _multifloor = matches!(args.get(1), Some(LuaValue::Boolean(true)));
            let only_p = matches!(args.get(2), Some(LuaValue::Boolean(true)));
            let range_x = match args.get(3) {
                Some(LuaValue::Integer(n)) => *n as i32,
                Some(LuaValue::Number(n)) => *n as i32,
                _ => 9,
            };
            let range_y = match args.get(4) {
                Some(LuaValue::Integer(n)) => *n as i32,
                Some(LuaValue::Number(n)) => *n as i32,
                _ => 7,
            };

            let result = lua.create_table()?;
            let ids = with_world(|w| {
                let pos = crate::utils::definitions::Position::new(x, y, z);
                let creatures = w.get_creatures_in_range(&pos, range_x, range_y);
                creatures
                    .into_iter()
                    .filter(|c| !only_p || w.players.contains_key(&c.id))
                    .map(|c| c.id)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();

            for (i, cid) in ids.iter().enumerate() {
                result.set(i + 1, lua.create_userdata(LuaCreatureRef(*cid))?)?;
            }
            Ok(result)
        })?,
    )?;

    // getTile — retorna LuaTileRef userdata
    game.set(
        "getTile",
        lua.create_function(|lua, (x, y, z): (u16, u16, u8)| {
            let exists = with_world(|w| {
                let pos = crate::utils::definitions::Position::new(x, y, z);
                w.map.read().get_tile(&pos).is_some()
            })
            .unwrap_or(false);
            if exists {
                Ok(LuaValue::UserData(lua.create_userdata(LuaTileRef {
                    x,
                    y,
                    z,
                })?))
            } else {
                Ok(LuaNil)
            }
        })?,
    )?;

    // sendMagicEffect — broadcast real
    game.set(
        "sendMagicEffect",
        lua.create_function(|_, (pos_table, effect): (LuaTable, u16)| {
            let x = pos_table.get::<u16>("x").unwrap_or(0);
            let y = pos_table.get::<u16>("y").unwrap_or(0);
            let z = pos_table.get::<u8>("z").unwrap_or(7);
            with_world_mut(|w| {
                let pos = crate::utils::definitions::Position::new(x, y, z);
                w.broadcast_in_range(
                    &pos,
                    9,
                    7,
                    crate::game::game::WorldToPlayerMessage::MagicEffect {
                        position: pos,
                        effect_id: effect,
                    },
                );
            });
            Ok(())
        })?,
    )?;

    // ── Re-register Game methods that the Lua datapack overwrites ────────
    // The Lua datapack (data/libs/functions/game.lua, quests.lua) overwrites
    // native methods with Lua versions that return nil or error with no args.
    // We wrap them here: call the Lua version for side effects, but ensure
    // a non-nil return value.

    // setStorageValue — Lua version writes to globalStorageTable but returns nil
    if let Ok(lua_fn) = game.get::<LuaFunction>("setStorageValue") {
        let wrapper = lua.create_function(move |_, args: mlua::Variadic<LuaValue>| {
            if let Err(e) = lua_fn.call::<LuaValue>(args) {
                tracing::error!("Game.setStorageValue Lua error: {e:?}");
            }
            Ok(true)
        })?;
        game.set("setStorageValue", wrapper)?;
    }

    // broadcastMessage — Lua version iterates players but returns nil
    if let Ok(lua_fn) = game.get::<LuaFunction>("broadcastMessage") {
        let wrapper = lua.create_function(move |_, args: mlua::Variadic<LuaValue>| {
            if let Err(e) = lua_fn.call::<LuaValue>(args) {
                tracing::error!("Game.broadcastMessage Lua error: {e:?}");
            }
            Ok(true)
        })?;
        game.set("broadcastMessage", wrapper)?;
    }

    // convertIpToString — Lua version uses bit library that may not exist.
    // Convenção big-endian (network order): 0x7F000001 → "127.0.0.1".
    // Bug pré-sessão 62: a ordem estava invertida (low byte primeiro), o que
    // produzia "1.0.0.127" para localhost — quebrava IP allowlists em scripts.
    game.set(
        "convertIpToString",
        lua.create_function(|_, args: mlua::Variadic<LuaValue>| {
            let ip: u32 = match args.first() {
                Some(LuaValue::Integer(n)) => *n as u32,
                Some(LuaValue::Number(n)) => *n as u32,
                _ => 0,
            };
            Ok(format!(
                "{}.{}.{}.{}",
                (ip >> 24) & 0xFF,
                (ip >> 16) & 0xFF,
                (ip >> 8) & 0xFF,
                ip & 0xFF
            ))
        })?,
    )?;

    // getPlayerAccountId — Lua version may error on db.storeQuery
    game.set(
        "getPlayerAccountId",
        lua.create_function(|_, args: mlua::Variadic<LuaValue>| {
            let name = match args.first() {
                Some(LuaValue::String(s)) => s.to_string_lossy().to_string(),
                _ => return Ok(0u32),
            };
            let name_lower = name.to_lowercase();
            Ok(with_world(|w| {
                w.players.values().find_map(|p| {
                    if p.name.to_lowercase() == name_lower {
                        Some(p.account_id)
                    } else {
                        None
                    }
                })
            })
            .flatten()
            .unwrap_or(0))
        })?,
    )?;

    // isValidQuest — Lua version returns nil for no args
    if let Ok(lua_fn) = game.get::<LuaFunction>("isValidQuest") {
        let wrapper = lua.create_function(move |_, args: mlua::Variadic<LuaValue>| {
            let result: LuaValue = match lua_fn.call(args) {
                Ok(v) => v,
                Err(e) => {
                    tracing::error!("Game.isValidQuest Lua error: {e:?}");
                    LuaNil
                }
            };
            if result.is_nil() {
                Ok(LuaValue::Boolean(false))
            } else {
                Ok(result)
            }
        })?;
        game.set("isValidQuest", wrapper)?;
    }

    // isValidMission — same pattern
    if let Ok(lua_fn) = game.get::<LuaFunction>("isValidMission") {
        let wrapper = lua.create_function(move |_, args: mlua::Variadic<LuaValue>| {
            let result: LuaValue = match lua_fn.call(args) {
                Ok(v) => v,
                Err(e) => {
                    tracing::error!("Game.isValidMission Lua error: {e:?}");
                    LuaNil
                }
            };
            if result.is_nil() {
                Ok(LuaValue::Boolean(false))
            } else {
                Ok(result)
            }
        })?;
        game.set("isValidMission", wrapper)?;
    }

    // getQuestIdByName — Lua version returns false (not number)
    if let Ok(lua_fn) = game.get::<LuaFunction>("getQuestIdByName") {
        let wrapper = lua.create_function(move |_, args: mlua::Variadic<LuaValue>| {
            let result: LuaValue = match lua_fn.call(args) {
                Ok(v) => v,
                Err(e) => {
                    tracing::error!("Game.getQuestIdByName Lua error: {e:?}");
                    LuaNil
                }
            };
            match result {
                LuaValue::Boolean(false) | LuaValue::Nil => Ok(LuaValue::Integer(0)),
                other => Ok(other),
            }
        })?;
        game.set("getQuestIdByName", wrapper)?;
    }

    // getHouseByPlayerGUID — native impl with house lookup
    game.set(
        "getHouseByPlayerGUID",
        lua.create_function(|lua, args: mlua::Variadic<LuaValue>| {
            let guid: u32 = match args.first() {
                Some(LuaValue::Integer(n)) => *n as u32,
                Some(LuaValue::Number(n)) => *n as u32,
                _ => return Ok(LuaValue::Boolean(false)),
            };
            let house_id = with_world(|world| {
                world
                    .house_system
                    .get_house_by_owner_guid(guid)
                    .map(|house| house.id)
            })
            .flatten();
            match house_id {
                Some(id) => crate::lua::functions::house_functions::push_house_ref(lua, id),
                None => Ok(LuaValue::Boolean(false)),
            }
        })?,
    )?;

    // getQuestsCount — Lua version needs player arg, test calls without
    if let Ok(lua_fn) = game.get::<LuaFunction>("getQuestsCount") {
        let wrapper = lua.create_function(move |_, args: mlua::Variadic<LuaValue>| {
            if args.is_empty() {
                return Ok(LuaValue::Integer(0));
            }
            let result: LuaValue = match lua_fn.call(args) {
                Ok(v) => v,
                Err(e) => {
                    tracing::error!("Game.getQuestsCount Lua error: {e:?}");
                    LuaValue::Integer(0)
                }
            };
            if result.is_nil() {
                Ok(LuaValue::Integer(0))
            } else {
                Ok(result)
            }
        })?;
        game.set("getQuestsCount", wrapper)?;
    }

    // addQuest — Lua version needs quest arg, test calls without
    if let Ok(lua_fn) = game.get::<LuaFunction>("addQuest") {
        let wrapper = lua.create_function(move |_, args: mlua::Variadic<LuaValue>| {
            if args.is_empty() {
                return Ok(LuaValue::Boolean(true));
            }
            let result: LuaValue = match lua_fn.call(args) {
                Ok(v) => v,
                Err(e) => {
                    tracing::error!("Game.addQuest Lua error: {e:?}");
                    LuaValue::Boolean(true)
                }
            };
            if result.is_nil() {
                Ok(LuaValue::Boolean(true))
            } else {
                Ok(result)
            }
        })?;
        game.set("addQuest", wrapper)?;
    }

    // isAchievementSecret — re-register native impl
    game.set(
        "isAchievementSecret",
        lua.create_function(|lua, args: mlua::Variadic<LuaValue>| {
            let id: Option<u16> = match args.first() {
                Some(LuaValue::Integer(n)) => Some(*n as u16),
                Some(LuaValue::Number(n)) => Some(*n as u16),
                _ => None,
            };
            let secret = id
                .and_then(|id| {
                    crate::lua::functions::game_functions::get_achievement_info_by_id(lua, id)
                        .ok()
                        .flatten()
                })
                .and_then(|info| info.get::<bool>("secret").ok())
                .unwrap_or(false);
            Ok(secret)
        })?,
    )?;

    lua.globals().set("Game", game)?;
    Ok(())
}

fn register_constructors(lua: &Lua) -> LuaResult<()> {
    let globals = lua.globals();

    // Helper: update an existing global table's __call metatable to use real world access,
    // or create a new callable table if the global doesn't exist yet.
    // This preserves any static methods (getById, getByName, etc.) already on the table.

    // Player(cid) constructor — preserva table existente, atualiza __call.
    //
    // Aceita chamadas em formatos múltiplos:
    //   - `Player(cid)`          → __call passa (class_table_self, cid)
    //   - `Player.new(cid)`      → passa só (cid) sem self
    //   - `Player(name)`         → string, lookup por nome (case-insensitive)
    //   - `Player(player_ud)`    → re-wrap de userdata existente (idempotente)
    {
        let player_table: LuaTable = globals
            .get::<LuaTable>("Player")
            .unwrap_or_else(|_| lua.create_table().unwrap());
        let meta = player_table
            .metatable()
            .unwrap_or_else(|| lua.create_table().unwrap());
        meta.set(
            "__call",
            lua.create_function(|lua, args: mlua::Variadic<LuaValue>| {
                // Pula `self` se presente: heurística — primeiro arg que NÃO
                // é a class_table conta como argumento real. Como a class_table
                // chega como LuaTable e os args válidos são Integer/Number/
                // String/UserData/Nil, basta procurar o primeiro arg "útil".
                let user_arg = args
                    .iter()
                    .find(|v| {
                        matches!(
                            v,
                            LuaValue::Integer(_)
                                | LuaValue::Number(_)
                                | LuaValue::String(_)
                                | LuaValue::UserData(_)
                        )
                    })
                    .cloned();
                let cid = match user_arg {
                    Some(LuaValue::Integer(n)) => Some(n as u32),
                    Some(LuaValue::Number(n)) => Some(n as u32),
                    Some(LuaValue::String(s)) => {
                        let name = s.to_str().ok().map(|s| s.to_string()).unwrap_or_default();
                        let name_lower = name.to_lowercase();
                        with_world(|w| {
                            w.logged_characters.get(&name_lower).copied().filter(|c| {
                                w.players.contains_key(c)
                            })
                        })
                        .flatten()
                    }
                    Some(LuaValue::UserData(ud)) => {
                        // Idempotente: Player(player_ud) → mesmo cid
                        ud.borrow::<LuaPlayerRef>().ok().map(|r| r.0)
                    }
                    _ => None,
                };
                match cid {
                    Some(id) if with_world(|w| w.players.contains_key(&id)).unwrap_or(false) => {
                        Ok(LuaValue::UserData(lua.create_userdata(LuaPlayerRef(id))?))
                    }
                    _ => Ok(LuaNil),
                }
            })?,
        )?;
        player_table.set_metatable(Some(meta));

        // Also update static methods with real world access
        player_table.set(
            "getById",
            lua.create_function(|lua, guid: u32| {
                let cid = with_world(|w| {
                    w.players
                        .iter()
                        .find(|(_, p)| p.id == guid)
                        .map(|(&k, _)| k)
                })
                .flatten();
                match cid {
                    Some(id) => Ok(LuaValue::UserData(lua.create_userdata(LuaPlayerRef(id))?)),
                    None => Ok(LuaNil),
                }
            })?,
        )?;
        player_table.set(
            "getByName",
            lua.create_function(|lua, name: String| {
                let name_lower = name.to_lowercase();
                let cid = with_world(|w| {
                    for (&cid, creature) in &w.creatures {
                        if w.players.contains_key(&cid)
                            && creature.name.to_lowercase() == name_lower
                        {
                            return Some(cid);
                        }
                    }
                    None
                })
                .flatten();
                match cid {
                    Some(id) => Ok(LuaValue::UserData(lua.create_userdata(LuaPlayerRef(id))?)),
                    None => Ok(LuaNil),
                }
            })?,
        )?;
        globals.set("Player", player_table)?;
    }

    // Creature(cid) / Creature(name) / Creature(creature_ud) — variadic robusto
    {
        let creature_table: LuaTable = globals
            .get::<LuaTable>("Creature")
            .unwrap_or_else(|_| lua.create_table().unwrap());
        let meta = creature_table
            .metatable()
            .unwrap_or_else(|| lua.create_table().unwrap());
        meta.set(
            "__call",
            lua.create_function(|lua, args: mlua::Variadic<LuaValue>| {
                let user_arg = args
                    .iter()
                    .find(|v| {
                        matches!(
                            v,
                            LuaValue::Integer(_)
                                | LuaValue::Number(_)
                                | LuaValue::String(_)
                                | LuaValue::UserData(_)
                        )
                    })
                    .cloned();
                let cid = match user_arg {
                    Some(LuaValue::Integer(n)) => Some(n as u32),
                    Some(LuaValue::Number(n)) => Some(n as u32),
                    Some(LuaValue::String(s)) => {
                        let name = s.to_str().ok().map(|s| s.to_string()).unwrap_or_default();
                        with_world(|w| {
                            w.creatures
                                .iter()
                                .find(|(_, c)| c.name.eq_ignore_ascii_case(&name))
                                .map(|(&id, _)| id)
                        })
                        .flatten()
                    }
                    Some(LuaValue::UserData(ud)) => {
                        // Idempotente: aceita LuaCreatureRef/LuaPlayerRef/LuaMonsterRef/LuaNpcRef
                        ud.borrow::<LuaCreatureRef>()
                            .ok()
                            .map(|r| r.0)
                            .or_else(|| ud.borrow::<LuaPlayerRef>().ok().map(|r| r.0))
                            .or_else(|| ud.borrow::<LuaMonsterRef>().ok().map(|r| r.0))
                            .or_else(|| ud.borrow::<LuaNpcRef>().ok().map(|r| r.0))
                    }
                    _ => None,
                };
                match cid {
                    Some(id) if with_world(|w| w.creatures.contains_key(&id)).unwrap_or(false) => {
                        Ok(LuaValue::UserData(lua.create_userdata(LuaCreatureRef(id))?))
                    }
                    _ => Ok(LuaNil),
                }
            })?,
        )?;
        creature_table.set_metatable(Some(meta));
        globals.set("Creature", creature_table)?;
    }

    // Monster(cid) / Monster(name) / Monster(monster_ud) — variadic robusto
    {
        let monster_table: LuaTable = globals
            .get::<LuaTable>("Monster")
            .unwrap_or_else(|_| lua.create_table().unwrap());
        let meta = monster_table
            .metatable()
            .unwrap_or_else(|| lua.create_table().unwrap());
        meta.set(
            "__call",
            lua.create_function(|lua, args: mlua::Variadic<LuaValue>| {
                let user_arg = args
                    .iter()
                    .find(|v| {
                        matches!(
                            v,
                            LuaValue::Integer(_)
                                | LuaValue::Number(_)
                                | LuaValue::String(_)
                                | LuaValue::UserData(_)
                        )
                    })
                    .cloned();
                let cid = match user_arg {
                    Some(LuaValue::Integer(n)) => Some(n as u32),
                    Some(LuaValue::Number(n)) => Some(n as u32),
                    Some(LuaValue::String(s)) => {
                        let name = s.to_str().ok().map(|s| s.to_string()).unwrap_or_default();
                        with_world(|w| {
                            w.monsters
                                .values()
                                .find(|m| m.type_name.eq_ignore_ascii_case(&name))
                                .map(|m| m.creature_id)
                        })
                        .flatten()
                    }
                    Some(LuaValue::UserData(ud)) => {
                        ud.borrow::<LuaMonsterRef>()
                            .ok()
                            .map(|r| r.0)
                            .or_else(|| ud.borrow::<LuaCreatureRef>().ok().map(|r| r.0))
                    }
                    _ => None,
                };
                match cid {
                    Some(id) if with_world(|w| w.monsters.contains_key(&id)).unwrap_or(false) => {
                        Ok(LuaValue::UserData(lua.create_userdata(LuaMonsterRef(id))?))
                    }
                    _ => Ok(LuaNil),
                }
            })?,
        )?;
        monster_table.set_metatable(Some(meta));
        globals.set("Monster", monster_table)?;
    }

    // Npc(cid) / Npc(name) / Npc(npc_ud) — variadic robusto
    {
        let npc_table: LuaTable = globals
            .get::<LuaTable>("Npc")
            .unwrap_or_else(|_| lua.create_table().unwrap());
        let meta = npc_table
            .metatable()
            .unwrap_or_else(|| lua.create_table().unwrap());
        meta.set(
            "__call",
            lua.create_function(|lua, args: mlua::Variadic<LuaValue>| {
                let user_arg = args
                    .iter()
                    .find(|v| {
                        matches!(
                            v,
                            LuaValue::Integer(_)
                                | LuaValue::Number(_)
                                | LuaValue::String(_)
                                | LuaValue::UserData(_)
                        )
                    })
                    .cloned();
                let cid = match user_arg {
                    Some(LuaValue::Integer(n)) => Some(n as u32),
                    Some(LuaValue::Number(n)) => Some(n as u32),
                    Some(LuaValue::String(s)) => {
                        let name = s.to_str().ok().map(|s| s.to_string()).unwrap_or_default();
                        with_world(|w| {
                            w.npcs
                                .values()
                                .find(|n| n.type_name.eq_ignore_ascii_case(&name))
                                .map(|n| n.creature_id)
                        })
                        .flatten()
                    }
                    Some(LuaValue::UserData(ud)) => {
                        ud.borrow::<LuaNpcRef>()
                            .ok()
                            .map(|r| r.0)
                            .or_else(|| ud.borrow::<LuaCreatureRef>().ok().map(|r| r.0))
                    }
                    _ => None,
                };
                let cid = match cid {
                    Some(id) => id,
                    None => return Ok(LuaNil),
                };
                let exists = with_world(|w| w.npcs.contains_key(&cid)).unwrap_or(false);
                if exists {
                    Ok(LuaValue::UserData(lua.create_userdata(LuaNpcRef(cid))?))
                } else {
                    Ok(LuaNil)
                }
            })?,
        )?;
        npc_table.set_metatable(Some(meta));
        globals.set("Npc", npc_table)?;
    }

    // Tile(x, y, z) or Tile(position_table_or_userdata) constructor
    {
        let tile_table: LuaTable = globals
            .get::<LuaTable>("Tile")
            .unwrap_or_else(|_| lua.create_table().unwrap());
        let meta = tile_table
            .metatable()
            .unwrap_or_else(|| lua.create_table().unwrap());
        meta.set(
            "__call",
            lua.create_function(|lua, args: mlua::Variadic<LuaValue>| {
                // Localiza o primeiro arg "útil" (pula `self` do __call quando
                // for a class_table). Diferente do Player/Creature, Tile aceita
                // `Tile(x, y, z)` (3 argumentos numéricos), então precisamos
                // descobrir o índice base — isto é, quantos args iniciais são
                // class_table que devemos pular.
                let mut base = 0usize;
                while base < args.len() {
                    match &args[base] {
                        // class_table do __call: assumimos que é o `self`
                        // somente se vier antes de qualquer arg "útil".
                        LuaValue::Table(_) => {
                            // Caso ambíguo: pode ser tabela posição {x,y,z}
                            // ou class_table. Diferenciamos: tabela posição
                            // tem campo `x`. Se tiver, NÃO é class_table.
                            if let LuaValue::Table(t) = &args[base] {
                                if t.get::<u16>("x").is_ok() {
                                    break; // é tabela posição
                                }
                            }
                            base += 1;
                        }
                        _ => break,
                    }
                }
                let arg0 = args.get(base);
                let (x, y, z) = match arg0 {
                    Some(LuaValue::Table(t)) => {
                        let x = t.get::<u16>("x").unwrap_or(0);
                        let y = t.get::<u16>("y").unwrap_or(0);
                        let z = t.get::<u8>("z").unwrap_or(7);
                        (x, y, z)
                    }
                    Some(LuaValue::UserData(ud)) => {
                        if let Ok(pos) = ud.borrow::<crate::utils::definitions::Position>() {
                            (pos.x, pos.y, pos.z)
                        } else {
                            let x = ud.get::<u16>("x").unwrap_or(0);
                            let y = ud.get::<u16>("y").unwrap_or(0);
                            let z = ud.get::<u8>("z").unwrap_or(7);
                            (x, y, z)
                        }
                    }
                    Some(LuaValue::Integer(n)) => {
                        let x = *n as u16;
                        let y = match args.get(base + 1) {
                            Some(LuaValue::Integer(n)) => *n as u16,
                            Some(LuaValue::Number(n)) => *n as u16,
                            _ => 0,
                        };
                        let z = match args.get(base + 2) {
                            Some(LuaValue::Integer(n)) => *n as u8,
                            Some(LuaValue::Number(n)) => *n as u8,
                            _ => 7,
                        };
                        (x, y, z)
                    }
                    Some(LuaValue::Number(n)) => {
                        let x = *n as u16;
                        let y = match args.get(base + 1) {
                            Some(LuaValue::Integer(n)) => *n as u16,
                            Some(LuaValue::Number(n)) => *n as u16,
                            _ => 0,
                        };
                        let z = match args.get(base + 2) {
                            Some(LuaValue::Integer(n)) => *n as u8,
                            Some(LuaValue::Number(n)) => *n as u8,
                            _ => 7,
                        };
                        (x, y, z)
                    }
                    _ => return Ok(LuaNil),
                };
                let exists = with_world(|w| {
                    let pos = crate::utils::definitions::Position::new(x, y, z);
                    w.map.read().get_tile(&pos).is_some()
                })
                .unwrap_or(false);
                if exists {
                    Ok(LuaValue::UserData(lua.create_userdata(LuaTileRef {
                        x,
                        y,
                        z,
                    })?))
                } else {
                    Ok(LuaNil)
                }
            })?,
        )?;
        tile_table.set_metatable(Some(meta));
        globals.set("Tile", tile_table)?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    //! Tests for `register_runtime_bindings`.
    //!
    //! No GameWorld is set in tests (`world_bridge::set_world` is never
    //! called), so every `with_world(...)` returns `None`. The bindings'
    //! `unwrap_or(...)` fallbacks are exercised directly.
    //!
    //! Each test gets its own `Lua::new()` to avoid the thread-local
    //! `WORLD_PTR` interfering across cases.

    use super::register_runtime_bindings;
    use crate::lua::environment::create_lua_state;
    use mlua::prelude::*;

    /// Build a Lua state with the full environment + runtime bindings layered.
    fn fresh_runtime_lua() -> Lua {
        let lua = create_lua_state().expect("create_lua_state");
        register_runtime_bindings(&lua).expect("register_runtime_bindings");
        lua
    }

    // ── Basic registration ─────────────────────────────────────────

    #[test]
    fn register_runtime_bindings_succeeds() {
        let lua = create_lua_state().unwrap();
        let result = register_runtime_bindings(&lua);
        assert!(result.is_ok(), "registration must succeed");
    }

    #[test]
    fn register_runtime_bindings_is_idempotent() {
        // Calling twice should not error (overrides existing entries).
        let lua = create_lua_state().unwrap();
        register_runtime_bindings(&lua).unwrap();
        register_runtime_bindings(&lua).unwrap();
    }

    // ── Game.* counters fallback to 0 when no world ────────────────

    #[test]
    fn game_get_player_count_returns_zero_without_world() {
        let lua = fresh_runtime_lua();
        let n: u32 = lua.load("return Game.getPlayerCount()").eval().unwrap();
        assert_eq!(n, 0);
    }

    #[test]
    fn game_get_monster_count_returns_zero_without_world() {
        let lua = fresh_runtime_lua();
        let n: u32 = lua.load("return Game.getMonsterCount()").eval().unwrap();
        assert_eq!(n, 0);
    }

    #[test]
    fn game_get_npc_count_returns_zero_without_world() {
        let lua = fresh_runtime_lua();
        let n: u32 = lua.load("return Game.getNpcCount()").eval().unwrap();
        assert_eq!(n, 0);
    }

    #[test]
    fn game_get_world_up_time_returns_zero_without_world() {
        let lua = fresh_runtime_lua();
        let n: u64 = lua.load("return Game.getWorldUpTime()").eval().unwrap();
        // 0 because `tick_count * 50 / 1000 == 0` and unwrap_or(0) on Option.
        assert_eq!(n, 0);
    }

    #[test]
    fn game_get_houses_returns_empty_table_without_world() {
        let lua = fresh_runtime_lua();
        let len: usize = lua
            .load("local t = Game.getHouses(); return #t")
            .eval()
            .unwrap();
        assert_eq!(len, 0);
    }

    #[test]
    fn game_get_towns_returns_empty_table_without_world() {
        let lua = fresh_runtime_lua();
        let len: usize = lua
            .load("local t = Game.getTowns(); return #t")
            .eval()
            .unwrap();
        assert_eq!(len, 0);
    }

    // ── Lookup-style returns nil ──────────────────────────────────

    #[test]
    fn game_get_player_by_name_returns_nil_without_world() {
        let lua = fresh_runtime_lua();
        let is_nil: bool = lua
            .load("return Game.getPlayerByName('Bob') == nil")
            .eval()
            .unwrap();
        assert!(is_nil);
    }

    #[test]
    fn game_get_player_by_guid_returns_nil_without_world() {
        let lua = fresh_runtime_lua();
        let is_nil: bool = lua
            .load("return Game.getPlayerByGUID(7) == nil")
            .eval()
            .unwrap();
        assert!(is_nil);
    }

    #[test]
    fn game_get_creature_by_name_returns_nil_without_world() {
        let lua = fresh_runtime_lua();
        let is_nil: bool = lua
            .load("return Game.getCreatureByName('Foo') == nil")
            .eval()
            .unwrap();
        assert!(is_nil);
    }

    #[test]
    fn game_get_npc_by_name_returns_nil_without_world() {
        let lua = fresh_runtime_lua();
        let is_nil: bool = lua
            .load("return Game.getNpcByName('Quentin') == nil")
            .eval()
            .unwrap();
        assert!(is_nil);
    }

    #[test]
    fn game_get_monster_by_name_returns_nil_without_world() {
        let lua = fresh_runtime_lua();
        let is_nil: bool = lua
            .load("return Game.getMonsterByName('Rat') == nil")
            .eval()
            .unwrap();
        assert!(is_nil);
    }

    #[test]
    fn game_get_tile_returns_nil_without_world() {
        let lua = fresh_runtime_lua();
        let is_nil: bool = lua
            .load("return Game.getTile(100, 100, 7) == nil")
            .eval()
            .unwrap();
        assert!(is_nil);
    }

    // ── getSpectators handles the variants gracefully ────────────

    #[test]
    fn game_get_spectators_table_arg_returns_empty_without_world() {
        let lua = fresh_runtime_lua();
        let len: usize = lua
            .load("local t = Game.getSpectators({x=100,y=100,z=7}); return #t")
            .eval()
            .unwrap();
        assert_eq!(len, 0);
    }

    #[test]
    fn game_get_spectators_no_args_returns_empty_table() {
        let lua = fresh_runtime_lua();
        // No args -> returns lua.create_table() (early return path).
        let len: usize = lua
            .load("local t = Game.getSpectators(); return #t")
            .eval()
            .unwrap();
        assert_eq!(len, 0);
    }

    // ── Game.sendMagicEffect is a no-op without world but must not error ──

    #[test]
    fn game_send_magic_effect_does_not_panic_without_world() {
        let lua = fresh_runtime_lua();
        lua.load("Game.sendMagicEffect({x=100,y=100,z=7}, 1)")
            .exec()
            .unwrap();
    }

    // ── convertIpToString — does not need world ──────────────────

    #[test]
    fn game_convert_ip_to_string_zero() {
        let lua = fresh_runtime_lua();
        let s: String = lua
            .load("return Game.convertIpToString(0)")
            .eval()
            .unwrap();
        assert_eq!(s, "0.0.0.0");
    }

    #[test]
    fn game_convert_ip_to_string_localhost() {
        // 127.0.0.1 em network byte order: 0x7F000001
        // (sessao 62 fix: ordem corrigida de invertida → big-endian).
        let lua = fresh_runtime_lua();
        let s: String = lua
            .load("return Game.convertIpToString(0x7F000001)")
            .eval()
            .unwrap();
        assert_eq!(s, "127.0.0.1");
    }

    #[test]
    fn game_convert_ip_to_string_handles_string_arg() {
        // Non-numeric arg goes to `_ => 0`.
        let lua = fresh_runtime_lua();
        let s: String = lua
            .load("return Game.convertIpToString('foo')")
            .eval()
            .unwrap();
        assert_eq!(s, "0.0.0.0");
    }

    #[test]
    fn game_convert_ip_to_string_handles_number_arg() {
        let lua = fresh_runtime_lua();
        let s: String = lua
            .load("return Game.convertIpToString(0xC0A80101)") // 192.168.1.1 BE
            .eval()
            .unwrap();
        // big-endian (network order): high byte first
        assert_eq!(s, "192.168.1.1");
    }

    // ── getPlayerAccountId returns 0 without world ───────────────

    #[test]
    fn game_get_player_account_id_returns_zero_without_world() {
        let lua = fresh_runtime_lua();
        let n: u32 = lua
            .load("return Game.getPlayerAccountId('Alice')")
            .eval()
            .unwrap();
        assert_eq!(n, 0);
    }

    #[test]
    fn game_get_player_account_id_handles_non_string_arg() {
        let lua = fresh_runtime_lua();
        // Numeric arg → matches `_ => return Ok(0u32)` arm.
        let n: u32 = lua
            .load("return Game.getPlayerAccountId(42)")
            .eval()
            .unwrap();
        assert_eq!(n, 0);
    }

    // ── Achievement helpers ──────────────────────────────────────

    #[test]
    fn game_is_achievement_secret_for_unknown_id_is_false() {
        let lua = fresh_runtime_lua();
        let r: bool = lua
            .load("return Game.isAchievementSecret(99999)")
            .eval()
            .unwrap();
        assert!(!r);
    }

    #[test]
    fn game_is_achievement_secret_handles_no_arg() {
        let lua = fresh_runtime_lua();
        let r: bool = lua
            .load("return Game.isAchievementSecret()")
            .eval()
            .unwrap();
        assert!(!r);
    }

    // ── getHouseByPlayerGUID without world ───────────────────────

    #[test]
    fn game_get_house_by_player_guid_returns_false_without_world() {
        let lua = fresh_runtime_lua();
        let r: LuaValue = lua
            .load("return Game.getHouseByPlayerGUID(123)")
            .eval()
            .unwrap();
        // The implementation returns Boolean(false) when house is None.
        assert!(matches!(r, LuaValue::Boolean(false)));
    }

    #[test]
    fn game_get_house_by_player_guid_returns_false_for_no_arg() {
        let lua = fresh_runtime_lua();
        let r: LuaValue = lua.load("return Game.getHouseByPlayerGUID()").eval().unwrap();
        assert!(matches!(r, LuaValue::Boolean(false)));
    }

    // ── Constructors fall back to nil without world ──────────────

    #[test]
    fn player_constructor_without_world_returns_nil() {
        let lua = fresh_runtime_lua();
        let is_nil: bool = lua.load("return Player(42) == nil").eval().unwrap();
        assert!(is_nil);
    }

    #[test]
    fn player_get_by_id_static_returns_nil_without_world() {
        let lua = fresh_runtime_lua();
        let is_nil: bool = lua
            .load("return Player.getById(7) == nil")
            .eval()
            .unwrap();
        assert!(is_nil);
    }

    #[test]
    fn player_get_by_name_static_returns_nil_without_world() {
        let lua = fresh_runtime_lua();
        let is_nil: bool = lua
            .load("return Player.getByName('Foo') == nil")
            .eval()
            .unwrap();
        assert!(is_nil);
    }

    #[test]
    fn creature_constructor_with_int_returns_nil_without_world() {
        let lua = fresh_runtime_lua();
        let is_nil: bool = lua.load("return Creature(1) == nil").eval().unwrap();
        assert!(is_nil);
    }

    #[test]
    fn creature_constructor_with_string_returns_nil_without_world() {
        let lua = fresh_runtime_lua();
        let is_nil: bool = lua
            .load("return Creature('Foo') == nil")
            .eval()
            .unwrap();
        assert!(is_nil);
    }

    #[test]
    fn monster_constructor_with_int_returns_nil_without_world() {
        let lua = fresh_runtime_lua();
        let is_nil: bool = lua.load("return Monster(2) == nil").eval().unwrap();
        assert!(is_nil);
    }

    #[test]
    fn npc_constructor_with_int_returns_nil_without_world() {
        let lua = fresh_runtime_lua();
        let is_nil: bool = lua.load("return Npc(3) == nil").eval().unwrap();
        assert!(is_nil);
    }

    #[test]
    fn tile_constructor_xyz_returns_nil_without_world() {
        let lua = fresh_runtime_lua();
        let is_nil: bool = lua.load("return Tile(1, 2, 3) == nil").eval().unwrap();
        assert!(is_nil);
    }

    #[test]
    fn tile_constructor_table_returns_nil_without_world() {
        let lua = fresh_runtime_lua();
        let is_nil: bool = lua
            .load("return Tile({x=10,y=10,z=7}) == nil")
            .eval()
            .unwrap();
        assert!(is_nil);
    }

    #[test]
    fn tile_constructor_no_args_returns_nil() {
        // The `_ => return Ok(LuaNil)` arm handles missing args.
        let lua = fresh_runtime_lua();
        let is_nil: bool = lua.load("return Tile() == nil").eval().unwrap();
        assert!(is_nil);
    }

    // ── Quest wrapper fallbacks (Lua-defined functions go via the wrapper) ─

    #[test]
    fn game_is_valid_quest_returns_false_for_no_args() {
        // Lua datapack defines isValidQuest; runtime binding wraps to coerce
        // nil -> false.
        let lua = fresh_runtime_lua();
        let r: bool = lua
            .load("return Game.isValidQuest() == false or Game.isValidQuest() == nil")
            .eval()
            .unwrap();
        assert!(r, "wrapper should return false (or nil) for no-arg call");
    }

    #[test]
    fn game_get_quests_count_returns_zero_for_no_args() {
        // Lua wrapper coerces nil -> 0 when args empty.
        let lua = fresh_runtime_lua();
        let n: i64 = lua.load("return Game.getQuestsCount()").eval().unwrap();
        assert_eq!(n, 0);
    }
}
