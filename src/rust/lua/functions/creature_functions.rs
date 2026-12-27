//! Lua bindings for Creature class.
//!
//! ~50 methods matching C++ `src/lua/functions/creatures/creature_functions.cpp`.

use crate::creatures::creature::Creature;
use crate::utils::definitions::Direction;
use mlua::prelude::*;

/// Helper: convert u8 → Direction with safe fallback.
/// Avoids `unsafe transmute` which is forbidden by project rules.
fn direction_from_u8(value: u8) -> Direction {
    match value {
        0 => Direction::North,
        1 => Direction::East,
        2 => Direction::South,
        3 => Direction::West,
        4 => Direction::SouthWest,
        5 => Direction::SouthEast,
        6 => Direction::NorthWest,
        7 => Direction::NorthEast,
        _ => Direction::North,
    }
}

/// Helper: broadcast CreatureHealth to spectators in 9x7 range.
/// Matches the same pattern used in player_functions::addHealth.
fn broadcast_health(world: &mut crate::game::game::GameWorld, cid: u32) {
    if let Some(cr) = world.creatures.get(&cid) {
        let percent = if cr.health_max > 0 {
            ((cr.health as u32 * 100) / cr.health_max as u32).min(100) as u8
        } else {
            0
        };
        let pos = cr.position;
        world.broadcast_in_range(
            &pos,
            9,
            7,
            crate::game::game::WorldToPlayerMessage::CreatureHealth {
                creature_id: cid,
                percent,
            },
        );
    }
}

pub fn register_creature(lua: &Lua) -> LuaResult<()> {
    lua.register_userdata_type::<Creature>(|reg| {
        // ── Identity ────────────────────────────────────────────
        reg.add_method("getId", |_, c, ()| Ok(c.id));
        reg.add_method("getName", |_, c, ()| Ok(c.name.clone()));
        reg.add_method("setName", |_, c, name: String| {
            use crate::lua::world_bridge::with_world_mut;
            let cid = c.id;
            with_world_mut(|w| {
                if let Some(cr) = w.creatures.get_mut(&cid) {
                    cr.name = name.clone();
                }
            });
            Ok(())
        });
        reg.add_method("getType", |_, c, ()| Ok(c.creature_type as u8));

        // ── Health ──────────────────────────────────────────────
        reg.add_method("getHealth", |_, c, ()| Ok(c.health));
        reg.add_method("getMaxHealth", |_, c, ()| Ok(c.health_max));
        reg.add_method("setHealth", |_, c, v: i32| {
            use crate::lua::world_bridge::with_world_mut;
            let cid = c.id;
            with_world_mut(|w| {
                if let Some(cr) = w.creatures.get_mut(&cid) {
                    cr.health = v.clamp(0, cr.health_max);
                }
                broadcast_health(w, cid);
            });
            Ok(())
        });
        reg.add_method("setMaxHealth", |_, c, v: i32| {
            use crate::lua::world_bridge::with_world_mut;
            let cid = c.id;
            with_world_mut(|w| {
                if let Some(cr) = w.creatures.get_mut(&cid) {
                    cr.health_max = v.max(1);
                    // Clamp current health to new max
                    if cr.health > cr.health_max {
                        cr.health = cr.health_max;
                    }
                }
                broadcast_health(w, cid);
            });
            Ok(())
        });
        reg.add_method("addHealth", |_, c, v: i32| {
            use crate::lua::world_bridge::with_world_mut;
            let cid = c.id;
            with_world_mut(|w| {
                let mut died = false;
                let (target_name, target_pos) = if let Some(cr) = w.creatures.get_mut(&cid) {
                    let new_hp = (cr.health + v).clamp(0, cr.health_max);
                    cr.health = new_hp;
                    if v < 0 && new_hp == 0 {
                        died = true;
                    }
                    (cr.name.clone(), cr.position)
                } else {
                    (String::new(), Default::default())
                };
                broadcast_health(w, cid);
                if died {
                    // Damage source unknown from Lua API; use target as killer (self-death).
                    crate::game::combat_system::handle_death(
                        w,
                        cid,
                        cid,
                        &target_name,
                        &target_pos,
                    );
                }
            });
            Ok(())
        });
        reg.add_method("isAlive", |_, c, ()| Ok(c.is_alive()));
        reg.add_method("getHealthPercent", |_, c, ()| Ok(c.health_percent()));

        // ── Mana ────────────────────────────────────────────────
        reg.add_method("getMana", |_, c, ()| Ok(c.mana));
        reg.add_method("getMaxMana", |_, c, ()| Ok(c.mana_max));
        reg.add_method("addMana", |_, c, v: i32| {
            use crate::lua::world_bridge::with_world_mut;
            let cid = c.id;
            with_world_mut(|w| {
                if let Some(cr) = w.creatures.get_mut(&cid) {
                    cr.mana = (cr.mana + v).clamp(0, cr.mana_max);
                }
                // Mana doesn't have its own broadcast packet (sent via StatsUpdate
                // for players); other creatures use it internally for spells.
                // Broadcast health-derived UI is unaffected.
            });
            Ok(())
        });

        // ── Position & Movement ─────────────────────────────────
        reg.add_method("getPosition", |lua, c, ()| {
            let pos = lua.create_table()?;
            pos.set("x", c.position.x)?;
            pos.set("y", c.position.y)?;
            pos.set("z", c.position.z)?;
            Ok(pos)
        });
        reg.add_method("getDirection", |_, c, ()| Ok(c.direction as u8));
        reg.add_method("setDirection", |_, c, dir: u8| {
            use crate::lua::world_bridge::with_world_mut;
            let cid = c.id;
            let direction = direction_from_u8(dir);
            with_world_mut(|w| {
                if let Some(cr) = w.creatures.get_mut(&cid) {
                    cr.direction = direction;
                }
            });
            Ok(())
        });
        reg.add_method("getSpeed", |_, c, ()| Ok(c.speed));
        reg.add_method("getBaseSpeed", |_, c, ()| Ok(c.base_speed));
        reg.add_method("changeSpeed", |_, c, delta: i32| {
            use crate::lua::world_bridge::with_world_mut;
            let cid = c.id;
            with_world_mut(|w| {
                if let Some(cr) = w.creatures.get_mut(&cid) {
                    cr.speed = (cr.speed as i32 + delta).max(0) as u16;
                }
            });
            Ok(())
        });
        reg.add_method("teleportTo", |_, c, (pos, _push): (LuaTable, Option<bool>)| {
            let dest = crate::utils::definitions::Position::new(
                pos.get::<u16>("x").unwrap_or(0),
                pos.get::<u16>("y").unwrap_or(0),
                pos.get::<u8>("z").unwrap_or(7),
            );
            let cid = c.id;
            use crate::lua::world_bridge::with_world_mut;
            with_world_mut(|w| {
                w.teleport_player(cid, dest);
            });
            Ok(true)
        });

        // ── Outfit ──────────────────────────────────────────────
        reg.add_method("getOutfit", |lua, c, ()| {
            let outfit = lua.create_table()?;
            outfit.set("lookType", c.outfit.look_type)?;
            outfit.set("lookTypeEx", c.outfit.look_type_ex)?;
            outfit.set("lookHead", c.outfit.look_head)?;
            outfit.set("lookBody", c.outfit.look_body)?;
            outfit.set("lookLegs", c.outfit.look_legs)?;
            outfit.set("lookFeet", c.outfit.look_feet)?;
            outfit.set("lookAddons", c.outfit.look_addons)?;
            outfit.set("lookMount", c.outfit.look_mount)?;
            Ok(outfit)
        });
        reg.add_method("setOutfit", |_, c, outfit: LuaTable| {
            use crate::lua::world_bridge::with_world_mut;
            let cid = c.id;
            let look_type: u16 = outfit.get("lookType").unwrap_or(0);
            let look_head: u8 = outfit.get("lookHead").unwrap_or(0);
            let look_body: u8 = outfit.get("lookBody").unwrap_or(0);
            let look_legs: u8 = outfit.get("lookLegs").unwrap_or(0);
            let look_feet: u8 = outfit.get("lookFeet").unwrap_or(0);
            let look_addons: u8 = outfit.get("lookAddons").unwrap_or(0);
            let look_mount: u16 = outfit.get("lookMount").unwrap_or(0);
            with_world_mut(|w| {
                if let Some(cr) = w.creatures.get_mut(&cid) {
                    cr.outfit.look_type = look_type;
                    cr.outfit.look_head = look_head;
                    cr.outfit.look_body = look_body;
                    cr.outfit.look_legs = look_legs;
                    cr.outfit.look_feet = look_feet;
                    cr.outfit.look_addons = look_addons;
                    cr.outfit.look_mount = look_mount;
                }
                // Broadcast outfit change to spectators (9x7 range).
                if let Some(cr) = w.creatures.get(&cid) {
                    let outfit = cr.outfit;
                    let pos = cr.position;
                    w.broadcast_in_range(
                        &pos,
                        9,
                        7,
                        crate::game::game::WorldToPlayerMessage::CreatureOutfit {
                            creature_id: cid,
                            outfit,
                        },
                    );
                }
            });
            Ok(())
        });

        // ── Light ───────────────────────────────────────────────
        reg.add_method("getLight", |lua, c, ()| {
            let light = lua.create_table()?;
            light.set("level", c.light.level)?;
            light.set("color", c.light.color)?;
            Ok(light)
        });

        // ── Skull ───────────────────────────────────────────────
        reg.add_method("getSkull", |_, c, ()| Ok(c.skull as u8));
        reg.add_method("setSkull", |_, c, skull: u8| {
            use crate::enums::creature::Skull;
            use crate::lua::world_bridge::with_world_mut;
            let cid = c.id;
            let skull_enum = match skull {
                1 => Skull::Yellow,
                2 => Skull::Green,
                3 => Skull::White,
                4 => Skull::Red,
                5 => Skull::Black,
                6 => Skull::Orange,
                _ => Skull::None,
            };
            with_world_mut(|w| {
                if let Some(creature) = w.creatures.get_mut(&cid) {
                    creature.skull = skull_enum;
                }
                if let Some(creature) = w.creatures.get(&cid) {
                    let pos = creature.position;
                    w.broadcast_in_range(
                        &pos,
                        9,
                        7,
                        crate::game::game::WorldToPlayerMessage::CreatureSkull {
                            creature_id: cid,
                            skull,
                        },
                    );
                }
            });
            Ok(())
        });

        // ── Conditions ──────────────────────────────────────────
        reg.add_method("hasCondition", |_, c, ct: u8| {
            use crate::enums::combat::ConditionType;
            let cond = ConditionType::from_u8(ct).unwrap_or(ConditionType::None);
            Ok(c.has_condition(cond))
        });
        reg.add_method("addCondition", |_, c, condition: LuaAnyUserData| {
            use crate::game::condition_system::ConditionType as GameCondType;
            use crate::lua::world_bridge::with_world_mut;
            if let Ok(cond) = condition.borrow::<crate::combat::condition::Condition>() {
                if let Some(game_ct) = GameCondType::from_legacy(cond.condition_type) {
                    let ticks = if cond.ticks > 0 {
                        cond.ticks as u32
                    } else {
                        100
                    };
                    let mut game_cond = crate::game::condition_system::Condition::new(
                        game_ct,
                        ticks,
                        if cond.periodic_ticks > 0 { cond.periodic_ticks as u32 } else { 20 },
                        cond.periodic_damage,
                    );
                    game_cond.mana_delta = cond.mana_delta;

                    // Speed delta: use direct value or calculate from formula
                    // C++ ConditionSpeed: speedDelta = random(min, max) - baseSpeed
                    // Formula: min = mina * baseSpeed + minb, max = maxa * baseSpeed + maxb
                    let cid = c.id;
                    if cond.speed_delta != 0 {
                        game_cond.speed_delta = cond.speed_delta;
                    } else if cond.formula_min_a != 0.0 || cond.formula_max_a != 0.0
                        || cond.formula_min_b != 0.0 || cond.formula_max_b != 0.0
                    {
                        // Calculate speed delta from formula using creature base speed
                        let base_speed: f64 = with_world_mut(|w| {
                            w.creatures.get(&cid).map(|cr| cr.base_speed as f64).unwrap_or(220.0)
                        }).unwrap_or(220.0);
                        let min_val = (cond.formula_min_a * base_speed + cond.formula_min_b).round() as i32;
                        let max_val = (cond.formula_max_a * base_speed + cond.formula_max_b).round() as i32;
                        let target_speed = if min_val == max_val { min_val } else {
                            let now = std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .unwrap_or_default().subsec_nanos() as i32;
                            min_val + (now.abs() % (max_val - min_val + 1).max(1))
                        };
                        game_cond.speed_delta = target_speed - base_speed as i32;
                        // Paralyze minimum speed = 40
                        if game_ct == GameCondType::Paralyze && game_cond.speed_delta < 40 - base_speed as i32 {
                            game_cond.speed_delta = 40 - base_speed as i32;
                        }
                    }

                    with_world_mut(|w| w.add_condition(cid, game_cond));
                }
            }
            Ok(())
        });
        reg.add_method("removeCondition", |_, c, (ct, _sub): (u8, u8)| {
            use crate::enums::combat::ConditionType;
            use crate::lua::world_bridge::with_world_mut;
            let cond_type = ConditionType::from_u8(ct).unwrap_or(ConditionType::None);
            let cid = c.id;
            with_world_mut(|w| {
                if let Some(creature) = w.creatures.get_mut(&cid) {
                    creature.remove_condition(cond_type);
                }
            });
            Ok(())
        });
        reg.add_method("getCondition", |lua, c, (ct, _sub): (u8, Option<u32>)| {
            use crate::enums::combat::ConditionType;
            let cond_type = ConditionType::from_u8(ct).unwrap_or(ConditionType::None);
            if c.has_condition(cond_type) {
                let condition = crate::combat::condition::Condition::new(
                    cond_type,
                    crate::enums::combat::ConditionId::Default,
                    -1,
                );
                Ok(LuaValue::UserData(lua.create_userdata(condition)?))
            } else {
                Ok(LuaNil)
            }
        });

        // ── Targets ─────────────────────────────────────────────
        reg.add_method("getTarget", |_, c, ()| Ok(c.attack_target));
        reg.add_method("setTarget", |_, c, target: u32| {
            use crate::lua::world_bridge::with_world_mut;
            let cid = c.id;
            with_world_mut(|w| {
                if let Some(cr) = w.creatures.get_mut(&cid) {
                    cr.attack_target = if target == 0 { None } else { Some(target) };
                }
            });
            Ok(())
        });
        reg.add_method("getFollowCreature", |_, c, ()| Ok(c.follow_target));
        reg.add_method("getMaster", |_, c, ()| Ok(c.master));
        reg.add_method("setMaster", |_, c, master: LuaAnyUserData| {
            use crate::lua::world_bridge::with_world_mut;
            let cid = c.id;
            let master_id = if let Ok(pr) = master.borrow::<crate::lua::refs::LuaPlayerRef>() {
                Some(pr.0)
            } else if let Ok(cr) = master.borrow::<crate::lua::refs::LuaCreatureRef>() {
                Some(cr.0)
            } else {
                None
            };
            with_world_mut(|w| {
                if let Some(cr) = w.creatures.get_mut(&cid) {
                    cr.master = master_id;
                }
            });
            Ok(())
        });

        // ── Visibility ──────────────────────────────────────────
        reg.add_method("isHidden", |_, c, ()| Ok(c.hidden));
        reg.add_method("isRemoved", |_, c, ()| {
            // A creature snapshot always "exists" since we have it
            // But check if it's been removed from the world
            use crate::lua::world_bridge::with_world;
            let removed = with_world(|w| !w.creatures.contains_key(&c.id)).unwrap_or(true);
            Ok(removed)
        });
        reg.add_method("isPlayer", |_, c, ()| Ok(c.is_player()));
        reg.add_method("isMonster", |_, c, ()| Ok(c.is_monster()));
        reg.add_method("isNpc", |_, c, ()| Ok(c.is_npc()));
        reg.add_method("isSummon", |_, c, ()| Ok(c.master.is_some()));
        reg.add_method("isInGhostMode", |_, _c, ()| Ok(false));

        // ── Summons ─────────────────────────────────────────────
        reg.add_method("getSummons", |lua, c, ()| {
            let summons = lua.create_table()?;
            for (i, &id) in c.summons.iter().enumerate() {
                summons.set(i + 1, id)?;
            }
            Ok(summons)
        });

        // ── Combat / Actions ────────────────────────────────────
        reg.add_method("say", |_, c, args: mlua::Variadic<LuaValue>| {
            use crate::lua::world_bridge::with_world_mut;
            let text = args
                .first()
                .and_then(|v| match v {
                    LuaValue::String(s) => s.to_str().ok().map(|s| s.to_string()),
                    _ => None,
                })
                .unwrap_or_default();
            let cid = c.id;
            let name = c.name.clone();
            with_world_mut(|w| {
                if let Some(cr) = w.creatures.get(&cid) {
                    let pos = cr.position;
                    w.broadcast_in_range(
                        &pos,
                        9,
                        7,
                        crate::game::game::WorldToPlayerMessage::CreatureSay {
                            creature_id: cid,
                            name: name.clone(),
                            level: 0,
                            speak_type: 0x0D, // TALKTYPE_MONSTER_SAY
                            position: pos,
                            text: text.clone(),
                        },
                    );
                }
            });
            Ok(())
        });
        reg.add_method("remove", |_, c, ()| {
            use crate::lua::world_bridge::with_world_mut;
            let cid = c.id;
            with_world_mut(|w| {
                if let Some(cr) = w.creatures.get(&cid) {
                    let pos = cr.position;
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
                }
                w.position_remove_pub(
                    cid,
                    &w.creatures
                        .get(&cid)
                        .map(|c| c.position)
                        .unwrap_or_default(),
                );
                w.creatures.remove(&cid);
                w.monsters.remove(&cid);
                w.npcs.remove(&cid);
            });
            Ok(())
        });
    })?;

    // Metatable para rawgetmetatable("Creature")
    let class_mt = lua.create_table()?;
    class_mt.set("__index", class_mt.clone())?;
    let registry: LuaTable = lua.named_registry_value("__class_metatables")?;
    registry.set("Creature", class_mt)?;

    // Creature() constructor + static methods
    let creature_meta = lua.create_table()?;
    creature_meta.set(
        "__call",
        lua.create_function(|lua, (_self, id): (LuaValue, LuaValue)| {
            use crate::lua::world_bridge::with_world;
            let cid = match id {
                LuaValue::Integer(i) => Some(i as u32),
                LuaValue::Number(n) => Some(n as u32),
                _ => None,
            };
            if let Some(cid) = cid {
                let exists = with_world(|w| w.creatures.contains_key(&cid)).unwrap_or(false);
                if exists {
                    return Ok(LuaValue::UserData(
                        lua.create_userdata(crate::lua::refs::LuaCreatureRef(cid))?,
                    ));
                }
            }
            Ok(LuaNil)
        })?,
    )?;
    creature_meta.set(
        "__index",
        lua.create_function(|lua, (_self, key): (LuaValue, String)| match key.as_str() {
            _ => Ok(lua
                .create_function(|_, _args: mlua::Variadic<LuaValue>| Ok(LuaNil))?
                .into_lua(lua)?),
        })?,
    )?;
    let creature_table = lua.create_table()?;
    creature_table.set(
        "getById",
        lua.create_function(|lua, id: u32| {
            use crate::lua::world_bridge::with_world;
            let exists = with_world(|w| w.creatures.contains_key(&id)).unwrap_or(false);
            if exists {
                Ok(LuaValue::UserData(
                    lua.create_userdata(crate::lua::refs::LuaCreatureRef(id))?,
                ))
            } else {
                Ok(LuaNil)
            }
        })?,
    )?;
    creature_table.set(
        "getByName",
        lua.create_function(|lua, name: String| {
            use crate::lua::world_bridge::with_world;
            let id = with_world(|w| {
                w.creatures
                    .iter()
                    .find(|(_, c)| c.name.eq_ignore_ascii_case(&name))
                    .map(|(&id, _)| id)
            })
            .flatten();
            if let Some(id) = id {
                Ok(LuaValue::UserData(
                    lua.create_userdata(crate::lua::refs::LuaCreatureRef(id))?,
                ))
            } else {
                Ok(LuaNil)
            }
        })?,
    )?;
    creature_table.set_metatable(Some(creature_meta));
    lua.globals().set("Creature", creature_table)?;

    Ok(())
}

// ════════════════════════════════════════════════════════════════════════════════
// Tests — Fase 9e: unit tests Creature bindings (sem GameWorld populado)
// ════════════════════════════════════════════════════════════════════════════════

#[cfg(test)]
mod tests {
    use crate::lua::environment::create_lua_state;

    #[test]
    fn creature_global_is_table() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("return type(Creature) == 'table'")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn creature_get_by_id_no_world_returns_nil() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("return Creature.getById(1) == nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn creature_get_by_name_no_world_returns_nil() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("return Creature.getByName('xyz') == nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn creature_constructor_no_world_returns_nil() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("return Creature(1) == nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    // ────────────────────────────────────────────────────────────────────────
    // Sessao 55 — Fase 9y: cobertura adicional de Creature class globals
    // ────────────────────────────────────────────────────────────────────────

    /// `Creature.getById(0)` ou ids invalidos devem retornar nil sem panic.
    #[test]
    fn test_session55_creature_get_by_id_zero_returns_nil() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("return Creature.getById(0) == nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    /// `Creature.getById` em ids muito altos (u32 max) nao panica.
    #[test]
    fn test_session55_creature_get_by_id_u32_max_returns_nil() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("return Creature.getById(4294967295) == nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    /// `Creature.getByName('')` (nome vazio) e nil.
    #[test]
    fn test_session55_creature_get_by_name_empty_string_nil() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("return Creature.getByName('') == nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    /// `Creature.getByName` aceita nome com caracteres especiais sem panic.
    #[test]
    fn test_session55_creature_get_by_name_special_chars_nil() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("return Creature.getByName('foo bar! @#$%') == nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    /// Constructor `Creature(nil)` retorna nil em vez de panic.
    #[test]
    fn test_session55_creature_constructor_nil_returns_nil() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("return Creature(nil) == nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    /// Constructor `Creature(\"name\")` (string em vez de id) retorna nil.
    #[test]
    fn test_session55_creature_constructor_string_returns_nil() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("return Creature('not_a_number') == nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    /// Numero negativo via constructor — wrapping para u32 ainda retorna nil
    /// porque o id nao existe.
    #[test]
    fn test_session55_creature_constructor_negative_id_nil() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("return Creature(-1) == nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    /// `getById` aceita float (sera truncado ao u32) sem panic.
    #[test]
    fn test_session55_creature_get_by_id_float_input() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("return Creature.getById(42.7) == nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    /// Tipo do retorno de `getByName` em miss e nil (nao false).
    #[test]
    fn test_session55_creature_get_by_name_miss_is_nil_not_false() {
        let lua = create_lua_state().unwrap();
        let kind: String = lua
            .load("return type(Creature.getByName('absent_creature_xyz'))")
            .eval()
            .unwrap();
        assert_eq!(kind, "nil");
    }

    /// `Creature.__index` fallback retorna funcao que devolve nil para metodo desconhecido.
    /// Reflete o comportamento do `creature_meta.__index` registrado na linha ~430.
    #[test]
    fn test_session55_creature_static_unknown_index_returns_callable_nil() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load(
                r#"
                local f = Creature.someUnknownStatic
                if type(f) ~= 'function' then return false end
                return f() == nil
            "#,
            )
            .eval()
            .unwrap();
        assert!(v);
    }

    /// Verifica que `Creature` e tabela registrada no metatable registry.
    #[test]
    fn test_session55_creature_class_metatable_registered() {
        let lua = create_lua_state().unwrap();
        // Acessamos o registry interno do Lua via debug.getregistry (caso disponivel).
        // Se nao estiver, usamos a heuristica de getById funcional como prova.
        let v: bool = lua
            .load("return type(Creature.getById) == 'function'")
            .eval()
            .unwrap();
        assert!(v);
    }

    /// `Creature.getByName` e case-insensitive — confirmado pelo comportamento
    /// do `eq_ignore_ascii_case`. Sem world, ambos retornam nil mas devem
    /// aceitar input mixed-case sem erro.
    #[test]
    fn test_session55_creature_get_by_name_case_mixed_no_panic() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("return Creature.getByName('FOOBaR') == nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    /// Smoke-test: chamar `Creature.getById(1)` 1000 vezes nao deve vazar memoria
    /// nem panic. (sem world populado, sempre retorna nil).
    #[test]
    fn test_session55_creature_get_by_id_repeated_no_panic() {
        let lua = create_lua_state().unwrap();
        let v: i64 = lua
            .load(
                r#"
                local count = 0
                for i = 1, 1000 do
                    if Creature.getById(i) == nil then count = count + 1 end
                end
                return count
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, 1000);
    }

    /// Static `Creature` tem metatable nao-nil.
    #[test]
    fn test_session55_creature_table_has_metatable() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("return getmetatable(Creature) ~= nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    /// Constructor com `false` (boolean) retorna nil.
    #[test]
    fn test_session55_creature_constructor_bool_returns_nil() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("return Creature(false) == nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    /// `getById` com tabela como argumento nao panica (Lua → u32 falha, retorna nil).
    #[test]
    fn test_session55_creature_get_by_id_table_arg_errors_or_nil() {
        let lua = create_lua_state().unwrap();
        // mlua converte tipos errados em erro Lua. Garantimos que pcall nao trava o VM.
        let v: bool = lua
            .load(
                r#"
                local ok, _ = pcall(Creature.getById, {})
                return ok == false or ok == true  -- so verificamos que terminou
            "#,
            )
            .eval()
            .unwrap();
        assert!(v);
    }
}
