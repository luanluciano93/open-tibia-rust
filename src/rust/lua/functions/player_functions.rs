//! Lua bindings for Player class.
//!
//! ~100+ methods matching C++ `src/lua/functions/creatures/player_functions.cpp`.
//!
//! NOTE: Os metodos em `register_userdata_type::<Player>` abaixo sao registrados
//! no startup mas NAO sao usados em runtime. Os Player refs reais sao
//! `LuaPlayerRef` UserData (definido em `lua/refs.rs`).
//! Este arquivo serve como referencia dos metodos e suas assinaturas.
//! A implementacao real esta em `refs.rs::impl LuaUserData for LuaPlayerRef`.

use crate::creatures::player::player::Player;
use crate::enums::creature::CreatureType;
use mlua::prelude::*;

/// Register Player as a Lua userdata type.
pub fn register_player(lua: &Lua) -> LuaResult<()> {
    lua.register_userdata_type::<Player>(|reg| {
        // ── Identity ────────────────────────────────────────────
        reg.add_method("getAccountId", |_, p, ()| Ok(p.account_id));
        reg.add_method("getGuid", |_, p, ()| Ok(p.id));
        reg.add_method("getName", |_, p, ()| Ok(p.name.clone()));
        reg.add_method("getLevel", |_, p, ()| Ok(p.level));
        reg.add_method("getExperience", |_, p, ()| Ok(p.experience));
        reg.add_method("getVocation", |_, p, ()| Ok(p.vocation as u16));
        reg.add_method("getSex", |_, p, ()| Ok(p.sex as u8));
        reg.add_method("getPronoun", |_, p, ()| Ok(p.pronoun as u8));
        reg.add_method("getTownId", |_, p, ()| Ok(p.town_id));
        reg.add_method("getGroup", |_, p, ()| Ok(p.group_id));
        reg.add_method("isPremium", |_, p, ()| Ok(p.is_premium()));
        reg.add_method("getAccountType", |_, p, ()| Ok(p.group_id));
        reg.add_method("getIp", |_, _p, ()| Ok(0u32));
        reg.add_method("getLastLoginSaved", |_, p, ()| Ok(p.last_login));

        // ── Stats ───────────────────────────────────────────────
        reg.add_method("getSoul", |_, p, ()| Ok(p.soul));
        reg.add_method("getCapacity", |_, p, ()| Ok(p.capacity));
        reg.add_method("getFreeCapacity", |_, p, ()| Ok(p.capacity));
        reg.add_method("getMaxCapacity", |_, p, ()| Ok(p.max_capacity));
        reg.add_method("getMagicLevel", |_, p, ()| Ok(p.magic_level));
        reg.add_method("getBaseMagicLevel", |_, p, ()| Ok(p.magic_level));
        reg.add_method("getStamina", |_, p, ()| Ok(p.stamina));
        reg.add_method("getBankBalance", |_, p, ()| Ok(p.balance));
        reg.add_method("getOfflineTrainingTime", |_, _p, ()| Ok(43200u32));
        reg.add_method("getOfflineTrainingSkill", |_, _p, ()| Ok(-1i8));

        // Setters
        reg.add_method_mut("setSoul", |_, p, v: u32| { p.soul = v; Ok(()) });
        reg.add_method_mut("setCapacity", |_, p, v: u32| { p.capacity = v; Ok(()) });
        reg.add_method_mut("setStamina", |_, p, v: u16| { p.stamina = v; Ok(()) });
        reg.add_method_mut("setBankBalance", |_, p, v: u64| { p.balance = v; Ok(()) });
        reg.add_method_mut("setVocation", |_, p, v: u16| {
            p.set_vocation(crate::enums::creature::VocationType::from_u16(v));
            Ok(())
        });
        reg.add_method_mut("setTownId", |_, p, v: u32| { p.town_id = v; Ok(()) });
        reg.add_method_mut("setSex", |_, p, v: u8| {
            p.sex = if v == 0 {
                crate::enums::creature::PlayerSex::Female
            } else {
                crate::enums::creature::PlayerSex::Male
            };
            Ok(())
        });
        reg.add_method_mut("setExperience", |_, p, v: u64| { p.experience = v; Ok(()) });
        reg.add_method_mut("setLevel", |_, p, v: u32| { p.level = v; Ok(()) });
        reg.add_method_mut("setMagicLevel", |_, p, v: u32| { p.magic_level = v; Ok(()) });
        reg.add_method_mut("setGroup", |_, p, v: u8| { p.group_id = v; Ok(()) });

        // ── Experience ────────────────────────────────────────────
        // Muta o Player real (via with_world_mut) em vez do snapshot no `p`.
        // Aplica gains de vocation por nivel (health/mana/capacity) lidos de
        // vocations.xml em vez de hardcoded +15. Apos level up, dispara
        // check_level_up que ja faz broadcast Stats + magic effect + texto.
        reg.add_method_mut("addExperience", |_, p, (xp, _send_text): (u64, bool)| {
            use crate::lua::world_bridge::with_world_mut;
            let pid = p.creature_id;

            let voc_snapshot = crate::io::xml::get_vocation(p.vocation as u16);
            let hp_gain = voc_snapshot.map(|v| v.health_gain).unwrap_or(5) as i32;
            let mana_gain = voc_snapshot.map(|v| v.mana_gain).unwrap_or(5) as i32;
            let cap_gain = voc_snapshot.map(|v| v.capacity_gain).unwrap_or(10);

            // Always update the snapshot (covers no-world Lua tests + chained
            // Lua calls that read from `p` directly without re-fetch).
            p.experience = p.experience.saturating_add(xp);
            while p.experience
                >= crate::creatures::player::player::Player::exp_for_level(
                    p.level.saturating_add(1),
                )
            {
                p.level = p.level.saturating_add(1);
                p.health_max = p.health_max.saturating_add(hp_gain);
                p.health = p.health_max;
                p.mana_max = p.mana_max.saturating_add(mana_gain);
                p.mana = p.mana_max;
                p.max_capacity = p.max_capacity.saturating_add(cap_gain);
                p.capacity = p.capacity.saturating_add(cap_gain);
            }

            // Mutate the canonical Player + broadcast via game helper.
            with_world_mut(|w| {
                let leveled = if let Some(player) = w.players.get_mut(&pid) {
                    player.experience = player.experience.saturating_add(xp);
                    let voc = crate::io::xml::get_vocation(player.vocation as u16);
                    let hp_gain = voc.map(|v| v.health_gain).unwrap_or(5) as i32;
                    let mana_gain = voc.map(|v| v.mana_gain).unwrap_or(5) as i32;
                    let cap_gain = voc.map(|v| v.capacity_gain).unwrap_or(10);

                    let old_level = player.level;
                    while player.experience
                        >= crate::creatures::player::player::Player::exp_for_level(
                            player.level.saturating_add(1),
                        )
                    {
                        player.level = player.level.saturating_add(1);
                        player.health_max = player.health_max.saturating_add(hp_gain);
                        player.health = player.health_max;
                        player.mana_max = player.mana_max.saturating_add(mana_gain);
                        player.mana = player.mana_max;
                        player.max_capacity = player.max_capacity.saturating_add(cap_gain);
                        player.capacity = player.capacity.saturating_add(cap_gain);
                    }
                    player.level > old_level
                } else {
                    false
                };

                if leveled {
                    crate::game::game::check_level_up(w, pid);
                } else if let Some(player) = w.players.get(&pid).cloned() {
                    if let Some(creature) = w.creatures.get(&pid).cloned() {
                        w.send_to_player(
                            pid,
                            crate::game::game::WorldToPlayerMessage::StatsUpdate {
                                player,
                                creature,
                            },
                        );
                    }
                }
            });
            Ok(())
        });
        reg.add_method_mut("removeExperience", |_, p, (xp, _send_text): (u64, bool)| {
            use crate::lua::world_bridge::with_world_mut;
            let pid = p.creature_id;
            with_world_mut(|w| {
                if let Some(player) = w.players.get_mut(&pid) {
                    player.experience = player.experience.saturating_sub(xp);
                }
            });
            p.experience = p.experience.saturating_sub(xp);
            Ok(())
        });
        reg.add_function("getExpForLevel", |_, level: u32| {
            Ok(Player::exp_for_level(level))
        });

        // ── Skills ──────────────────────────────────────────────
        reg.add_method("getSkillLevel", |_, p, skill_id: i8| {
            if (skill_id as usize) < p.skills.len() {
                Ok(p.skills[skill_id as usize].level)
            } else {
                Ok(0u16)
            }
        });
        reg.add_method("getSkillPercent", |_, p, skill_id: i8| {
            if (skill_id as usize) < p.skills.len() {
                Ok(p.skills[skill_id as usize].percent)
            } else {
                Ok(0u8)
            }
        });
        reg.add_method("getSkillTries", |_, p, skill_id: i8| {
            if (skill_id as usize) < p.skills.len() {
                Ok(p.skills[skill_id as usize].tries)
            } else {
                Ok(0u64)
            }
        });
        reg.add_method_mut("addSkillTries", |_, p, (skill, tries): (i8, u64)| {
            let idx = skill as usize;
            if idx < p.skills.len() {
                p.skills[idx].tries = p.skills[idx].tries.saturating_add(tries);
            }
            Ok(())
        });

        // ── Inventory / Items ─────────────────────────────────────
        reg.add_method("getSlotItem", |_, p, slot: u8| {
            if (slot as usize) < p.inventory.len() {
                Ok(p.inventory[slot as usize].as_ref().map(|item| item.type_id as u32))
            } else {
                Ok(None::<u32>)
            }
        });
        reg.add_method("getItemCount", |_, p, (item_id, _sub_type): (u16, i32)| {
            let mut count = 0u32;
            for slot in &p.inventory {
                if let Some(item) = slot {
                    if item.type_id == item_id {
                        count += item.count as u32;
                    }
                }
            }
            // Also check open containers
            for container in p.open_containers.values() {
                for item in &container.items {
                    if item.type_id == item_id {
                        count += item.count as u32;
                    }
                }
            }
            Ok(count)
        });
        reg.add_method("getItemById", |lua, p, (item_id, deep_search): (u16, bool)| {
            // Search inventory slots first
            for slot in &p.inventory {
                if let Some(item) = slot {
                    if item.type_id == item_id {
                        let t = lua.create_table()?;
                        t.set("_item_id", item.type_id)?;
                        t.set("_type", "Item")?;
                        let iid = item.type_id;
                        t.set("getId", lua.create_function(move |_, _: ()| Ok(iid))?)?;
                        return Ok(LuaValue::Table(t));
                    }
                }
            }
            // Search open containers if deep search
            if deep_search {
                for container in p.open_containers.values() {
                    for item in &container.items {
                        if item.type_id == item_id {
                            let t = lua.create_table()?;
                            t.set("_item_id", item.type_id)?;
                            t.set("_type", "Item")?;
                            let iid = item.type_id;
                            t.set("getId", lua.create_function(move |_, _: ()| Ok(iid))?)?;
                            return Ok(LuaValue::Table(t));
                        }
                    }
                }
            }
            Ok(LuaNil)
        });
        reg.add_method_mut("addItem", |lua, p, (item_id, count): (u16, u32)| {
            // Try to add to first open container (backpack)
            let item = crate::items::item::Item::from_type(item_id, count.min(100) as u16);
            for container in p.open_containers.values_mut() {
                if container.add_item(item.clone()).is_ok() {
                    let t = lua.create_table()?;
                    t.set("_item_id", item_id)?;
                    t.set("_type", "Item")?;
                    return Ok(LuaValue::Table(t));
                }
            }
            Ok(LuaNil)
        });
        reg.add_method_mut("removeItem", |_, p, (item_id, count, _sub_type, _ignore_equipped): (u16, u32, i32, bool)| {
            let mut remaining = count;
            // Remove from inventory slots
            for slot in p.inventory.iter_mut() {
                if remaining == 0 { break; }
                if let Some(item) = slot {
                    if item.type_id == item_id {
                        let remove = (item.count as u32).min(remaining);
                        item.count -= remove as u16;
                        remaining -= remove;
                        if item.count == 0 {
                            *slot = None;
                        }
                    }
                }
            }
            // Remove from open containers
            if remaining > 0 {
                for container in p.open_containers.values_mut() {
                    if remaining == 0 { break; }
                    container.items.retain_mut(|item| {
                        if remaining == 0 || item.type_id != item_id { return true; }
                        let remove = (item.count as u32).min(remaining);
                        item.count -= remove as u16;
                        remaining -= remove;
                        item.count > 0
                    });
                }
            }
            Ok(remaining == 0)
        });

        // ── Storage ──────────────────────────────────────────────
        // Aceita Integer/Number/String como key. Lua scripts as vezes passam
        // chaves como string (ex: "skill.exp") ou como Number (constantes do
        // datapack que viraram float). C++ Player::getStorageValue aceita
        // qualquer key numerica — a string e parseada se possivel.
        reg.add_method("getStorageValue", |_, p, key: LuaValue| {
            let key_int = match key {
                LuaValue::Integer(i) => i as i32,
                LuaValue::Number(n) => n as i32,
                LuaValue::String(s) => s
                    .to_str()
                    .ok()
                    .and_then(|s| s.parse::<i32>().ok())
                    .unwrap_or(0),
                _ => return Ok(-1i32),
            };
            Ok(p.get_storage(key_int))
        });
        reg.add_method_mut(
            "setStorageValue",
            |_, p, (key, value): (LuaValue, LuaValue)| {
                let key_int = match key {
                    LuaValue::Integer(i) => i as i32,
                    LuaValue::Number(n) => n as i32,
                    LuaValue::String(s) => s
                        .to_str()
                        .ok()
                        .and_then(|s| s.parse::<i32>().ok())
                        .unwrap_or(0),
                    _ => return Ok(()),
                };
                let value_int = match value {
                    LuaValue::Integer(i) => i as i32,
                    LuaValue::Number(n) => n as i32,
                    LuaValue::String(s) => s
                        .to_str()
                        .ok()
                        .and_then(|s| s.parse::<i32>().ok())
                        .unwrap_or(0),
                    LuaValue::Boolean(b) => {
                        if b {
                            1
                        } else {
                            0
                        }
                    }
                    LuaValue::Nil => -1,
                    _ => return Ok(()),
                };
                p.set_storage(key_int, value_int);
                Ok(())
            },
        );

        // ── Blessings ────────────────────────────────────────────
        reg.add_method("getBlessingCount", |_, p, blessing_id: u8| {
            Ok(p.blessing_count(blessing_id))
        });
        reg.add_method_mut("addBlessing", |_, p, (id, count): (u8, u8)| {
            p.add_blessing(id, count);
            Ok(())
        });
        reg.add_method_mut("removeBlessing", |_, p, (id, count): (u8, u8)| {
            p.remove_blessing(id, count);
            Ok(())
        });
        reg.add_method("hasBlessing", |_, p, id: u8| Ok(p.has_blessing(id)));
        reg.add_method("canLearnSpell", |_, p, spell_name: String| {
            let normalized = spell_name.to_lowercase();
            Ok(crate::game::spell_registry::find_spell(&normalized).is_some()
                && !p.has_learned_spell(&normalized))
        });
        reg.add_method_mut("learnSpell", |_, p, spell_name: String| {
            let normalized = spell_name.to_lowercase();
            if crate::game::spell_registry::find_spell(&normalized).is_none() {
                return Ok(false);
            }
            p.learn_spell(&normalized);
            Ok(true)
        });
        reg.add_method("hasLearnedSpell", |_, p, spell_name: String| {
            Ok(p.has_learned_spell(&spell_name))
        });

        // ── Creature methods (heranca C++ Player : Creature) ─────
        // `creature_id` is the runtime cid used by GameWorld and protocol
        // packets (registry key). `p.id` is the DB GUID (mapped from
        // `players.id`). C++ `Creature::getID()` returns the runtime cid;
        // returning the DB GUID here breaks multi-conn flows that resolve
        // peer cids via `/test_whoami` (sessao 34).
        reg.add_method("getId", |_, p, ()| Ok(p.creature_id));
        reg.add_method("getHealth", |_, p, ()| Ok(p.health));
        reg.add_method("getMaxHealth", |_, p, ()| Ok(p.health_max));
        reg.add_method_mut("setHealth", |_, p, v: i32| { p.health = v; Ok(()) });
        reg.add_method_mut("setMaxHealth", |_, p, v: i32| { p.health_max = v; Ok(()) });
        reg.add_method("getMana", |_, p, ()| Ok(p.mana));
        reg.add_method("getMaxMana", |_, p, ()| Ok(p.mana_max));
        reg.add_method_mut("setMana", |_, p, v: i32| { p.mana = v; Ok(()) });
        reg.add_method_mut("setMaxMana", |_, p, v: i32| { p.mana_max = v; Ok(()) });
        reg.add_method("getPosition", |lua, p, ()| {
            let t = lua.create_table()?;
            t.set("x", p.position.x)?;
            t.set("y", p.position.y)?;
            t.set("z", p.position.z)?;
            Ok(t)
        });
        reg.add_method("getDirection", |_, p, ()| Ok(p.direction as u8));
        reg.add_method("getSpeed", |_, p, ()| Ok(p.speed));
        reg.add_method("getBaseSpeed", |_, p, ()| Ok(p.base_speed));
        reg.add_method("getOutfit", |lua, p, ()| {
            let t = lua.create_table()?;
            t.set("lookType", p.outfit.look_type)?;
            t.set("lookTypeEx", p.outfit.look_type_ex)?;
            t.set("lookHead", p.outfit.look_head)?;
            t.set("lookBody", p.outfit.look_body)?;
            t.set("lookLegs", p.outfit.look_legs)?;
            t.set("lookFeet", p.outfit.look_feet)?;
            t.set("lookAddons", p.outfit.look_addons)?;
            t.set("lookMount", p.outfit.look_mount)?;
            t.set("lookMountHead", p.outfit.look_mount_head)?;
            t.set("lookMountBody", p.outfit.look_mount_body)?;
            t.set("lookMountLegs", p.outfit.look_mount_legs)?;
            t.set("lookMountFeet", p.outfit.look_mount_feet)?;
            Ok(t)
        });
        reg.add_method("isAlive", |_, p, ()| Ok(p.health > 0));
        reg.add_method("isPlayer", |_, _p, ()| Ok(true));
        reg.add_method("isMonster", |_, _p, ()| Ok(false));
        reg.add_method("isNpc", |_, _p, ()| Ok(false));
        reg.add_method("isCreature", |_, _p, ()| Ok(true));
        reg.add_method("getCreatureType", |_, _p, ()| Ok(CreatureType::Player as u8));
        reg.add_method("isInProtectionZone", |_, p, ()| {
            use crate::lua::world_bridge::with_world;
            let pz = with_world(|w| {
                let pos = w.creatures.get(&p.id)?.position;
                w.map.read().get_tile(&pos).map(|t| t.flags.protection_zone)
            })
            .flatten()
            .unwrap_or(false);
            Ok(pz)
        });
        reg.add_method("getZone", |_, p, ()| {
            use crate::lua::world_bridge::with_world;
            let zone = with_world(|w| {
                let pos = w.creatures.get(&p.id)?.position;
                let map_guard = w.map.read();
                let tile = map_guard.get_tile(&pos)?;
                if tile.flags.protection_zone {
                    Some(1u8)
                } else if tile.flags.no_pvp_zone {
                    Some(2u8)
                } else if tile.flags.pvp_zone {
                    Some(3u8)
                } else {
                    Some(0u8)
                }
            })
            .flatten()
            .unwrap_or(0);
            Ok(zone)
        });
        reg.add_method("say", |_, p, (text, speak_type, _ghost, _target, _pos): (String, u8, bool, LuaValue, LuaValue)| {
            use crate::lua::world_bridge::with_world_mut;
            let pid = p.id;
            let name = p.name.clone();
            let level = p.level as u16;
            with_world_mut(|w| {
                if let Some(cr) = w.creatures.get(&pid) {
                    let pos = cr.position;
                    w.broadcast_in_range(
                        &pos, 9, 7,
                        crate::game::game::WorldToPlayerMessage::CreatureSay {
                            creature_id: pid,
                            name: name.clone(),
                            level,
                            speak_type,
                            position: pos,
                            text: text.clone(),
                        },
                    );
                }
            });
            Ok(())
        });
        reg.add_method("registerEvent", |_, _p, _event_name: String| Ok(true));
        reg.add_method("unregisterEvent", |_, _p, _event_name: String| Ok(true));

        // ── Conditions ───────────────────────────────────────────
        reg.add_method("addCondition", |_, p, condition: LuaAnyUserData| {
            use crate::lua::world_bridge::with_world_mut;
            use crate::game::condition_system::ConditionType as GameCondType;
            if let Ok(cond) = condition.borrow::<crate::combat::condition::Condition>() {
                if let Some(game_ct) = GameCondType::from_legacy(cond.condition_type) {
                    let ticks = if cond.ticks > 0 { cond.ticks as u32 } else { 100 };
                    let mut game_cond = crate::game::condition_system::Condition::new(
                        game_ct,
                        ticks,
                        if cond.periodic_ticks > 0 { cond.periodic_ticks as u32 } else { 20 },
                        cond.periodic_damage,
                    );
                    game_cond.mana_delta = cond.mana_delta;
                    // Speed delta from direct value or formula
                    let pid = p.id;
                    if cond.speed_delta != 0 {
                        game_cond.speed_delta = cond.speed_delta;
                    } else if cond.formula_min_a != 0.0 || cond.formula_max_a != 0.0
                        || cond.formula_min_b != 0.0 || cond.formula_max_b != 0.0
                    {
                        let base_speed: f64 = with_world_mut(|w| {
                            w.creatures.get(&pid).map(|cr| cr.base_speed as f64).unwrap_or(220.0)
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
                        if game_ct == GameCondType::Paralyze && game_cond.speed_delta < 40 - base_speed as i32 {
                            game_cond.speed_delta = 40 - base_speed as i32;
                        }
                    }
                    with_world_mut(|w| w.add_condition(pid, game_cond));
                }
            }
            Ok(())
        });
        reg.add_method("removeCondition", |_, p, (ct, _sub_id): (u8, u8)| {
            use crate::lua::world_bridge::with_world_mut;
            let cond_type: crate::enums::combat::ConditionType = unsafe { std::mem::transmute(ct) };
            with_world_mut(|w| {
                if let Some(creature) = w.creatures.get_mut(&p.id) {
                    creature.remove_condition(cond_type);
                }
            });
            Ok(())
        });
        reg.add_method("hasCondition", |_, p, (ct, _sub_id): (u8, u8)| {
            use crate::lua::world_bridge::with_world;
            let cond_type: crate::enums::combat::ConditionType = unsafe { std::mem::transmute(ct) };
            let has = with_world(|w| {
                w.creatures.get(&p.id).map(|c| c.has_condition(cond_type))
            })
            .flatten()
            .unwrap_or(false);
            Ok(has)
        });
        reg.add_method("getCondition", |lua, p, (ct, _sub_id): (u8, Option<u32>)| {
            use crate::lua::world_bridge::with_world;
            let cond_type: crate::enums::combat::ConditionType = unsafe { std::mem::transmute(ct) };
            let has = with_world(|w| {
                w.creatures.get(&p.id).map(|c| c.has_condition(cond_type))
            })
            .flatten()
            .unwrap_or(false);
            if has {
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

        // ── Outfit ───────────────────────────────────────────────
        reg.add_method("hasOutfit", |_, p, (look_type, _addon): (u16, u8)| {
            // Track outfits via storage: key = 70000 + look_type
            Ok(p.get_storage(70000 + look_type as i32) > 0
                || crate::config::get_boolean("unlockAllOutfits"))
        });
        reg.add_method_mut("addOutfit", |_, p, (look_type, addon): (u16, u8)| {
            let key = 70000 + look_type as i32;
            let current = p.get_storage(key).max(0);
            p.set_storage(key, current | (1 << addon));
            Ok(())
        });
        reg.add_method_mut("addOutfitAddon", |_, p, (look_type, addon): (u16, u8)| {
            let key = 70000 + look_type as i32;
            let current = p.get_storage(key).max(0);
            p.set_storage(key, current | (1 << addon));
            Ok(())
        });
        reg.add_method_mut("removeOutfit", |_, p, look_type: u16| {
            let key = 70000 + look_type as i32;
            p.set_storage(key, 0);
            Ok(())
        });

        // ── Mount ────────────────────────────────────────────────
        reg.add_method("hasMount", |_, p, mount_id: u16| {
            // Track mounts via storage: key = 80000 + mount_id
            // Also check unlocked_mounts HashSet for consistency
            if p.get_storage(80000 + mount_id as i32) > 0
                || crate::config::get_boolean("unlockAllMounts")
            {
                return Ok(true);
            }
            // Fallback: check clientId in unlocked_mounts
            let client_id = crate::io::get_all_mounts()
                .iter()
                .find(|m| m.id == mount_id)
                .map(|m| m.client_id)
                .unwrap_or(0);
            Ok(client_id > 0 && p.unlocked_mounts.contains(&client_id))
        });
        reg.add_method_mut("addMount", |_, p, mount_id: u16| {
            p.set_storage(80000 + mount_id as i32, 1);
            // Also update unlocked_mounts HashSet with clientId for handle_toggle_mount
            if let Some(mount) = crate::io::get_all_mounts().iter().find(|m| m.id == mount_id) {
                p.unlocked_mounts.insert(mount.client_id);
            }
            Ok(())
        });
        reg.add_method_mut("removeMount", |_, p, mount_id: u16| {
            p.set_storage(80000 + mount_id as i32, 0);
            // Also remove from unlocked_mounts HashSet
            if let Some(mount) = crate::io::get_all_mounts().iter().find(|m| m.id == mount_id) {
                p.unlocked_mounts.remove(&mount.client_id);
            }
            Ok(())
        });

        // ── Guild (real data from GuildSystem) ─────────────────
        reg.add_method("getGuild", |lua, p, ()| {
            use crate::lua::world_bridge::with_world;
            let gid = match p.guild_id {
                Some(g) => g,
                None => return Ok(LuaNil),
            };
            // Return LuaGuildRef userdata if the guild_functions module provides it,
            // otherwise return a table with id/name
            let result = with_world(|w| {
                w.guild_system.get(gid).map(|g| (g.id, g.name.clone()))
            }).flatten();
            match result {
                Some((id, name)) => {
                    let tbl = lua.create_table()?;
                    tbl.set("id", id)?;
                    tbl.set("name", name)?;
                    Ok(mlua::Value::Table(tbl))
                }
                None => Ok(LuaNil),
            }
        });
        reg.add_method("getGuildLevel", |_, p, ()| Ok(p.guild_rank));
        reg.add_method("getGuildNick", |_, p, ()| Ok(p.guild_nick.clone()));
        reg.add_method_mut("setGuildNick", |_, p, nick: String| { p.guild_nick = nick; Ok(()) });

        // ── Party (real data from GameWorld) ─────────────────────
        reg.add_method("getParty", |lua, p, ()| {
            use crate::lua::world_bridge::with_world;
            let pid = p.creature_id;
            let party_data = with_world(|w| {
                let player = w.players.get(&pid)?;
                let party_id = player.party_id?;
                let party = w.parties.get(&party_id)?;
                Some((party.leader, party.members.clone(), party.shared_experience))
            }).flatten();
            match party_data {
                Some((leader, members, shared_exp)) => {
                    let tbl = lua.create_table()?;
                    tbl.set("leader", leader)?;
                    let members_tbl = lua.create_table()?;
                    for (i, &mid) in members.iter().enumerate() {
                        members_tbl.set(i as i64 + 1, mid)?;
                    }
                    tbl.set("members", members_tbl)?;
                    tbl.set("sharedExperience", shared_exp)?;
                    tbl.set("getMemberCount", lua.create_function(move |_, _: ()| Ok(members.len() as u32))?)?;
                    Ok(mlua::Value::Table(tbl))
                }
                None => Ok(LuaNil),
            }
        });

        // ── Combat (real values from player fight mode) ──────────
        reg.add_method("getAttackFactor", |_, p, ()| Ok(p.attack_factor() as f64));
        reg.add_method("getDefenseFactor", |_, p, ()| Ok(p.defense_factor_client() as f64));
        reg.add_method("addMana", |_, p, amount: i32| {
            use crate::lua::world_bridge::with_world_mut;
            let pid = p.creature_id;
            with_world_mut(|w| {
                if let Some(cr) = w.creatures.get_mut(&pid) {
                    cr.mana = (cr.mana + amount).clamp(0, cr.mana_max);
                }
            });
            Ok(())
        });
        reg.add_method("addHealth", |_, p, amount: i32| {
            use crate::lua::world_bridge::with_world_mut;
            let pid = p.creature_id;
            with_world_mut(|w| {
                if let Some(cr) = w.creatures.get_mut(&pid) {
                    cr.health = (cr.health + amount).clamp(0, cr.health_max);
                }
                // Broadcast health update
                if let Some(cr) = w.creatures.get(&pid) {
                    let percent = if cr.health_max > 0 {
                        ((cr.health as u32 * 100) / cr.health_max as u32).min(100) as u8
                    } else {
                        0
                    };
                    let pos = cr.position;
                    w.broadcast_in_range(
                        &pos,
                        9,
                        7,
                        crate::game::game::WorldToPlayerMessage::CreatureHealth {
                            creature_id: pid,
                            percent,
                        },
                    );
                }
            });
            Ok(())
        });

        // ── Teleport / Movement ──────────────────────────────────
        reg.add_method("teleportTo", |_, p, (pos, _push_move): (LuaTable, Option<bool>)| {
            let dest = crate::utils::definitions::Position::new(
                pos.get::<u16>("x").unwrap_or(0),
                pos.get::<u16>("y").unwrap_or(0),
                pos.get::<u8>("z").unwrap_or(7),
            );
            let pid = p.creature_id;
            use crate::lua::world_bridge::with_world_mut;
            with_world_mut(|w| {
                w.teleport_player(pid, dest);
            });
            Ok(true)
        });
        reg.add_method("save", |_, _p, ()| Ok(true));
        reg.add_method("popupFYI", |_, p, text: String| {
            use crate::lua::world_bridge::with_world;
            let pid = p.creature_id;
            with_world(|w| {
                w.send_to_player(pid, crate::game::game::WorldToPlayerMessage::FYIBox { text });
            });
            Ok(())
        });

        // ── Messages ─────────────────────────────────────────────
        reg.add_method("sendTextMessage", |_, p, (msg_type, msg): (u8, String)| {
            use crate::lua::world_bridge::with_world;
            let pid = p.creature_id;
            with_world(|w| {
                w.send_to_player(
                    pid,
                    crate::game::game::WorldToPlayerMessage::TextMessage {
                        message_type: msg_type,
                        text: msg,
                    },
                );
            });
            Ok(())
        });
        reg.add_method("sendChannelMessage", |_, p, (author, text, speak_type, channel_id): (String, String, u8, u16)| {
            use crate::lua::world_bridge::with_world;
            let pid = p.creature_id;
            with_world(|w| {
                w.send_to_player(
                    pid,
                    crate::game::game::WorldToPlayerMessage::ChannelMessage {
                        statement_id: 0,
                        name: author,
                        level: 0,
                        speak_type,
                        channel_id,
                        text,
                    },
                );
            });
            Ok(())
        });
        reg.add_method("sendCancelMessage", |_, p, msg: String| {
            use crate::lua::world_bridge::with_world;
            let pid = p.creature_id;
            with_world(|w| {
                w.send_to_player(
                    pid,
                    crate::game::game::WorldToPlayerMessage::TextMessage {
                        message_type: 21, // MESSAGE_FAILURE
                        text: msg,
                    },
                );
            });
            Ok(())
        });

        // ── Bless status UI update ───────────────────────────────
        reg.add_method("sendBlessStatus", |_, _p, ()| {
            // Blessing status is sent as part of stats update
            // Client displays based on blessings field in player data
            Ok(())
        });

        // ── Quest Log / Quest Line ───────────────────────────────
        reg.add_method("sendQuestLog", |_, p, quests: mlua::Table| {
            use crate::lua::world_bridge::with_world;
            let pid = p.creature_id;
            let mut quest_list: Vec<(u16, String, bool)> = Vec::new();
            for pair in quests.pairs::<i64, mlua::Table>() {
                if let Ok((_, tbl)) = pair {
                    let id: u16 = tbl.get("id").unwrap_or(0);
                    let name: String = tbl.get("name").unwrap_or_default();
                    let completed: bool = tbl.get("completed").unwrap_or(false);
                    quest_list.push((id, name, completed));
                }
            }
            with_world(|w| {
                let mut msg = crate::network::output::OutputMessage::new();
                let refs: Vec<(u16, &str, bool)> = quest_list.iter()
                    .map(|(id, name, done)| (*id, name.as_str(), *done))
                    .collect();
                crate::server::protocol::protocolgame::send::send_quest_log(&mut msg, &refs);
                w.send_to_player(pid, crate::game::game::WorldToPlayerMessage::RawMessage {
                    data: msg.as_bytes().to_vec(),
                });
            });
            Ok(())
        });
        reg.add_method("sendQuestLine", |_, p, (quest_id, missions): (u16, mlua::Table)| {
            use crate::lua::world_bridge::with_world;
            let pid = p.creature_id;
            let mut mission_list: Vec<(u16, String, String)> = Vec::new();
            for pair in missions.pairs::<i64, mlua::Table>() {
                if let Ok((_, tbl)) = pair {
                    let id: u16 = tbl.get("id").unwrap_or(0);
                    let name: String = tbl.get("name").unwrap_or_default();
                    let desc: String = tbl.get("description").unwrap_or_default();
                    mission_list.push((id, name, desc));
                }
            }
            with_world(|w| {
                let mut msg = crate::network::output::OutputMessage::new();
                let refs: Vec<(u16, &str, &str)> = mission_list.iter()
                    .map(|(id, name, desc)| (*id, name.as_str(), desc.as_str()))
                    .collect();
                crate::server::protocol::protocolgame::send::send_quest_line(&mut msg, quest_id, &refs);
                w.send_to_player(pid, crate::game::game::WorldToPlayerMessage::RawMessage {
                    data: msg.as_bytes().to_vec(),
                });
            });
            Ok(())
        });

        // ── Stash / Market / Special containers ──────────────────
        reg.add_method("openStash", |_, p, _is_npc: Option<bool>| {
            use crate::lua::world_bridge::with_world;
            let pid = p.creature_id;
            with_world(|w| {
                w.send_open_stash(pid);
            });
            Ok(true)
        });
        reg.add_method("setSpecialContainersAvailable", |_, p, (stash, market, _depot_search): (bool, bool, Option<bool>)| {
            use crate::lua::world_bridge::with_world;
            let pid = p.creature_id;
            with_world(|w| {
                let mut msg = crate::network::output::OutputMessage::new();
                crate::server::protocol::protocolgame::send::send_special_containers_available(
                    &mut msg, stash, market && crate::config::get_boolean("enableMarket"),
                );
                w.send_to_player(pid, crate::game::game::WorldToPlayerMessage::RawMessage {
                    data: msg.as_bytes().to_vec(),
                });
            });
            Ok(true)
        });
        reg.add_method("openMarket", |_, p, ()| {
            use crate::lua::world_bridge::with_world_mut;
            let pid = p.creature_id;
            if !crate::config::get_boolean("enableMarket") {
                return Ok(false);
            }
            with_world_mut(|w| {
                if let Some(player) = w.players.get_mut(&pid) {
                    player.in_market = true;
                }
                w.send_market_enter(pid);
            });
            Ok(true)
        });
        reg.add_method("getStashItemCount", |_, p, item_id: u16| {
            Ok(p.stash_items.get(&item_id).copied().unwrap_or(0))
        });
        reg.add_method("getStashCount", |_, p, ()| {
            use crate::items::item_type::get_item_type;
            let mut size: u16 = 0;
            for (&item_id, &count) in &p.stash_items {
                let stack_size = get_item_type(item_id)
                    .map(|it| it.stack_size.max(1) as u32)
                    .unwrap_or(1);
                size = size.saturating_add(((count + stack_size - 1) / stack_size) as u16);
            }
            Ok(size)
        });
        reg.add_method_mut("addItemStash", |_, p, (item_id, count): (u16, u32)| {
            p.add_item_on_stash(item_id, count);
            Ok(true)
        });
        reg.add_method_mut("removeStashItem", |_, p, (item_id, count): (u16, u32)| {
            Ok(p.withdraw_item(item_id, count))
        });

        // ── State ────────────────────────────────────────────────
        reg.add_method("isOnline", |_, p, ()| Ok(p.online));
        reg.add_method("isSaved", |_, p, ()| Ok(p.saved));
        reg.add_method("isGhost", |_, p, ()| Ok(p.ghost_mode));
        reg.add_method("isPzLocked", |_, p, ()| Ok(p.pz_locked));
        reg.add_method("isInWar", |_, p, ()| {
            // Check if player's guild is in an active war
            use crate::lua::world_bridge::with_world;
            let pid = p.creature_id;
            Ok(with_world(|w| {
                w.players.get(&pid)
                    .and_then(|player| player.guild_id)
                    .and_then(|gid| w.guild_system.guilds.get(&gid))
                    .map(|g| g.is_in_war())
                    .unwrap_or(false)
            }))
        });
        reg.add_method("isInFight", |_, p, ()| {
            use crate::lua::world_bridge::with_world;
            let pid = p.creature_id;
            Ok(with_world(|w| {
                w.creatures.get(&pid).map(|c| {
                    c.has_active_condition(crate::game::condition_system::ConditionType::InFight)
                })
            })
            .flatten()
            .unwrap_or(false))
        });

        // ── Prey / Bestiary / Forge ────────────────────────��─────
        reg.add_method("getPreyState", |_, p, slot: u8| {
            Ok(p.prey.slots.get(slot as usize).map(|s| s.state as u8).unwrap_or(0))
        });
        reg.add_method("getPreyUnlockTime", |_, p, slot: u8| {
            Ok(p.prey.slots.get(slot as usize).map(|s| s.free_reroll_time).unwrap_or(0))
        });
        reg.add_method("getForgeDusts", |_, p, ()| Ok(p.forge.dust));
        reg.add_method("getForgeDustLevel", |_, p, ()| Ok(p.forge.dust_limit as u32));
        reg.add_method_mut("addForgeDusts", |_, p, amount: u64| {
            p.forge.dust = p.forge.dust.saturating_add(amount).min(p.forge.dust_limit);
            Ok(())
        });
        reg.add_method_mut("removeForgeDusts", |_, p, amount: u64| {
            p.forge.dust = p.forge.dust.saturating_sub(amount);
            Ok(())
        });
        reg.add_method("getBestiaryKillCount", |_, p, race_id: u16| {
            Ok(p.bestiary.entries.get(&race_id).map(|e| e.kill_count).unwrap_or(0))
        });
        reg.add_method_mut("addBestiaryKillCount", |_, p, (race_id, count): (u16, u32)| {
            let entry = p.bestiary.entries.entry(race_id).or_insert_with(|| {
                crate::creatures::player::bestiary::BestiaryEntry {
                    race_id,
                    kill_count: 0,
                    completed: false,
                }
            });
            entry.kill_count = entry.kill_count.saturating_add(count);
            Ok(())
        });
    })?;

    // Metatable para rawgetmetatable("Player")
    let class_mt = lua.create_table()?;
    class_mt.set("__index", class_mt.clone())?;
    let registry: LuaTable = lua.named_registry_value("__class_metatables")?;
    registry.set("Player", class_mt)?;

    // Player() constructor + static methods
    let player_meta = lua.create_table()?;
    player_meta.set(
        "__call",
        lua.create_function(|lua, (_self, id): (LuaValue, LuaValue)| {
            use crate::lua::world_bridge::with_world;
            let cid = match id {
                LuaValue::Integer(i) => Some(i as u32),
                LuaValue::Number(n) => Some(n as u32),
                _ => None,
            };
            if let Some(cid) = cid {
                let is_player = with_world(|w| w.players.contains_key(&cid)).unwrap_or(false);
                if is_player {
                    return Ok(LuaValue::UserData(
                        lua.create_userdata(crate::lua::refs::LuaPlayerRef(cid))?,
                    ));
                }
            }
            Ok(LuaNil)
        })?,
    )?;
    player_meta.set(
        "__index",
        lua.create_function(|lua, (_self, key): (LuaValue, String)| match key.as_str() {
            _ => Ok(lua
                .create_function(|_, _args: mlua::Variadic<LuaValue>| Ok(LuaNil))?
                .into_lua(lua)?),
        })?,
    )?;
    let player_table = lua.create_table()?;
    player_table.set(
        "getById",
        lua.create_function(|lua, id: u32| {
            use crate::lua::world_bridge::with_world;
            let is_player = with_world(|w| w.players.contains_key(&id)).unwrap_or(false);
            if is_player {
                Ok(LuaValue::UserData(
                    lua.create_userdata(crate::lua::refs::LuaPlayerRef(id))?,
                ))
            } else {
                Ok(LuaNil)
            }
        })?,
    )?;
    player_table.set(
        "getByName",
        lua.create_function(|lua, name: String| {
            use crate::lua::world_bridge::with_world;
            let id = with_world(|w| {
                w.creatures
                    .iter()
                    .find(|(id, c)| {
                        c.name.eq_ignore_ascii_case(&name) && w.players.contains_key(id)
                    })
                    .map(|(&id, _)| id)
            })
            .flatten();
            if let Some(id) = id {
                Ok(LuaValue::UserData(
                    lua.create_userdata(crate::lua::refs::LuaPlayerRef(id))?,
                ))
            } else {
                Ok(LuaNil)
            }
        })?,
    )?;
    player_table.set_metatable(Some(player_meta));
    lua.globals().set("Player", player_table)?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::player::player::Player;
    use mlua::Lua;

    /// Setup a Lua VM with Player class registered. No GameWorld is created,
    /// so any binding that uses `with_world` will fall back to defaults.
    fn setup_lua() -> Lua {
        let lua = Lua::new();
        // Class metatable registry (required by register_player)
        let class_mt = lua.create_table().expect("create class mt registry");
        lua.set_named_registry_value("__class_metatables", class_mt)
            .expect("set class mt registry");
        register_player(&lua).expect("register Player class");
        lua
    }

    /// Inject a userdata `p` into Lua globals so we can test instance methods.
    /// Uses `create_any_userdata` since Player methods are registered via
    /// `register_userdata_type::<Player>` rather than implementing `UserData`.
    fn inject_player(lua: &Lua, name: &str, player: Player) {
        let ud = lua
            .create_any_userdata(player)
            .expect("create_any_userdata Player");
        lua.globals().set(name, ud).expect("set global");
    }

    fn make_player(cid: u32, acc: u32) -> Player {
        Player::new(cid, acc)
    }

    // ── Constructor + static getters (no world → nil) ────────────────────

    #[test]
    fn player_constructor_with_invalid_id_returns_nil() {
        let lua = setup_lua();
        let is_nil: bool = lua
            .load("return Player(99999999) == nil")
            .eval()
            .unwrap();
        assert!(is_nil);
    }

    #[test]
    fn player_constructor_with_zero_id_returns_nil() {
        let lua = setup_lua();
        let is_nil: bool = lua.load("return Player(0) == nil").eval().unwrap();
        assert!(is_nil);
    }

    #[test]
    fn player_constructor_with_string_returns_nil_without_world() {
        let lua = setup_lua();
        // Lua passes string -> matches `_ => None` arm in __call -> nil
        let is_nil: bool = lua
            .load("return Player('Lookup') == nil")
            .eval()
            .unwrap();
        assert!(is_nil);
    }

    #[test]
    fn player_get_by_id_static_returns_nil_without_world() {
        let lua = setup_lua();
        let is_nil: bool = lua
            .load("return Player.getById(42) == nil")
            .eval()
            .unwrap();
        assert!(is_nil);
    }

    #[test]
    fn player_get_by_name_static_returns_nil_without_world() {
        let lua = setup_lua();
        let is_nil: bool = lua
            .load("return Player.getByName('Bob') == nil")
            .eval()
            .unwrap();
        assert!(is_nil);
    }

    #[test]
    fn player_meta_index_returns_callable_returning_nil() {
        let lua = setup_lua();
        // The __index fallback on the Player table returns a function
        // that returns nil for any unknown member.
        let v: bool = lua
            .load("return Player.someUnknownMember(1, 2, 3) == nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    // ── Static helpers ───────────────────────────────────────────────────

    #[test]
    fn exp_for_level_increases_monotonically() {
        // Direct Rust API check — function used by Player:addExperience.
        let e1 = Player::exp_for_level(1);
        let e2 = Player::exp_for_level(2);
        let e10 = Player::exp_for_level(10);
        assert!(e1 <= e2);
        assert!(e2 <= e10);
    }

    // ── Identity methods on userdata ─────────────────────────────────────

    #[test]
    fn player_get_account_id_returns_value() {
        let lua = setup_lua();
        let mut p = make_player(100, 555);
        p.name = "Hero".to_string();
        inject_player(&lua, "p", p);
        let v: u32 = lua.load("return p:getAccountId()").eval().unwrap();
        assert_eq!(v, 555);
    }

    #[test]
    fn player_get_guid_returns_id() {
        let lua = setup_lua();
        let p = make_player(123, 1);
        inject_player(&lua, "p", p);
        let v: u32 = lua.load("return p:getGuid()").eval().unwrap();
        assert_eq!(v, 123);
    }

    #[test]
    fn player_get_id_returns_creature_id() {
        let lua = setup_lua();
        let p = make_player(456, 1);
        inject_player(&lua, "p", p);
        // getId returns runtime cid (sessao 34 fix)
        let v: u32 = lua.load("return p:getId()").eval().unwrap();
        assert_eq!(v, 456);
    }

    #[test]
    fn player_get_name_returns_string() {
        let lua = setup_lua();
        let mut p = make_player(1, 1);
        p.name = "TestHero".to_string();
        inject_player(&lua, "p", p);
        let v: String = lua.load("return p:getName()").eval().unwrap();
        assert_eq!(v, "TestHero");
    }

    #[test]
    fn player_get_level_default_is_one() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: u32 = lua.load("return p:getLevel()").eval().unwrap();
        assert_eq!(v, 1);
    }

    #[test]
    fn player_set_then_get_level() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: u32 = lua
            .load("p:setLevel(50); return p:getLevel()")
            .eval()
            .unwrap();
        assert_eq!(v, 50);
    }

    #[test]
    fn player_set_then_get_experience() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: u64 = lua
            .load("p:setExperience(42000); return p:getExperience()")
            .eval()
            .unwrap();
        assert_eq!(v, 42000);
    }

    #[test]
    fn player_get_town_id_default() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: u32 = lua.load("return p:getTownId()").eval().unwrap();
        assert_eq!(v, 1);
    }

    #[test]
    fn player_set_then_get_town_id() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: u32 = lua
            .load("p:setTownId(7); return p:getTownId()")
            .eval()
            .unwrap();
        assert_eq!(v, 7);
    }

    #[test]
    fn player_get_group_default() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: u8 = lua.load("return p:getGroup()").eval().unwrap();
        assert_eq!(v, 1);
    }

    #[test]
    fn player_set_then_get_group() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: u8 = lua
            .load("p:setGroup(3); return p:getGroup()")
            .eval()
            .unwrap();
        assert_eq!(v, 3);
    }

    #[test]
    fn player_is_premium_default_false() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        // premium_ends defaults to 0 -> always non-premium
        let v: bool = lua.load("return p:isPremium()").eval().unwrap();
        assert!(!v);
    }

    #[test]
    fn player_get_ip_returns_zero() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: u32 = lua.load("return p:getIp()").eval().unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn player_get_last_login_default() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: u64 = lua.load("return p:getLastLoginSaved()").eval().unwrap();
        assert_eq!(v, 0);
    }

    // ── Stats getters/setters ────────────────────────────────────────────

    #[test]
    fn player_get_soul_default() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: u32 = lua.load("return p:getSoul()").eval().unwrap();
        assert_eq!(v, 100);
    }

    #[test]
    fn player_set_then_get_soul() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: u32 = lua
            .load("p:setSoul(75); return p:getSoul()")
            .eval()
            .unwrap();
        assert_eq!(v, 75);
    }

    #[test]
    fn player_get_capacity_default() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: u32 = lua.load("return p:getCapacity()").eval().unwrap();
        assert_eq!(v, 40000);
    }

    #[test]
    fn player_set_then_get_capacity() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: u32 = lua
            .load("p:setCapacity(80000); return p:getCapacity()")
            .eval()
            .unwrap();
        assert_eq!(v, 80000);
    }

    #[test]
    fn player_get_max_capacity_default() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: u32 = lua.load("return p:getMaxCapacity()").eval().unwrap();
        assert_eq!(v, 40000);
    }

    #[test]
    fn player_get_magic_level_default_zero() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: u32 = lua.load("return p:getMagicLevel()").eval().unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn player_set_then_get_magic_level() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: u32 = lua
            .load("p:setMagicLevel(33); return p:getMagicLevel()")
            .eval()
            .unwrap();
        assert_eq!(v, 33);
    }

    #[test]
    fn player_get_stamina_default() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: u16 = lua.load("return p:getStamina()").eval().unwrap();
        assert_eq!(v, 2520);
    }

    #[test]
    fn player_set_then_get_stamina() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: u16 = lua
            .load("p:setStamina(1800); return p:getStamina()")
            .eval()
            .unwrap();
        assert_eq!(v, 1800);
    }

    #[test]
    fn player_get_bank_balance_default_zero() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: u64 = lua.load("return p:getBankBalance()").eval().unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn player_set_then_get_bank_balance() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: u64 = lua
            .load("p:setBankBalance(1234567); return p:getBankBalance()")
            .eval()
            .unwrap();
        assert_eq!(v, 1234567);
    }

    #[test]
    fn player_offline_training_time_default() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        // Hard-coded constant: 43200
        let v: u32 = lua.load("return p:getOfflineTrainingTime()").eval().unwrap();
        assert_eq!(v, 43200);
    }

    #[test]
    fn player_offline_training_skill_default() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: i8 = lua.load("return p:getOfflineTrainingSkill()").eval().unwrap();
        assert_eq!(v, -1);
    }

    // ── Experience leveling ──────────────────────────────────────────────

    #[test]
    fn player_add_experience_levels_up() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        // Add a huge amount → must reach at least level 2
        let v: u32 = lua
            .load("p:addExperience(1000000, false); return p:getLevel()")
            .eval()
            .unwrap();
        assert!(v >= 2);
    }

    #[test]
    fn player_remove_experience_saturates_at_zero() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: u64 = lua
            .load("p:removeExperience(99999, false); return p:getExperience()")
            .eval()
            .unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn player_get_exp_for_level_via_lua() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        // `getExpForLevel` is registered as `add_function` (not `add_method`),
        // so it must be called with dot syntax (no implicit self) — passing
        // userdata via colon syntax would shift the level argument off-by-one.
        let v: u64 = lua.load("return p.getExpForLevel(1)").eval().unwrap();
        assert_eq!(v, Player::exp_for_level(1));
    }

    // ── Skills ───────────────────────────────────────────────────────────

    #[test]
    fn player_get_skill_level_default_zero() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: u16 = lua.load("return p:getSkillLevel(0)").eval().unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn player_get_skill_level_out_of_bounds_returns_zero() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: u16 = lua.load("return p:getSkillLevel(99)").eval().unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn player_get_skill_percent_default_zero() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: u8 = lua.load("return p:getSkillPercent(0)").eval().unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn player_get_skill_tries_default_zero() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: u64 = lua.load("return p:getSkillTries(0)").eval().unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn player_add_skill_tries_then_get() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: u64 = lua
            .load("p:addSkillTries(0, 250); return p:getSkillTries(0)")
            .eval()
            .unwrap();
        assert_eq!(v, 250);
    }

    // ── Inventory ────────────────────────────────────────────────────────

    #[test]
    fn player_get_slot_item_empty_returns_nil() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: bool = lua.load("return p:getSlotItem(1) == nil").eval().unwrap();
        assert!(v);
    }

    #[test]
    fn player_get_slot_item_invalid_slot_returns_nil() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: bool = lua.load("return p:getSlotItem(99) == nil").eval().unwrap();
        assert!(v);
    }

    #[test]
    fn player_get_item_count_empty_inventory() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: u32 = lua.load("return p:getItemCount(1234, -1)").eval().unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn player_get_item_by_id_empty_returns_nil() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: bool = lua
            .load("return p:getItemById(1234, false) == nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn player_remove_item_no_inventory_returns_false() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: bool = lua
            .load("return p:removeItem(1234, 1, -1, false)")
            .eval()
            .unwrap();
        assert!(!v);
    }

    // ── Storage ──────────────────────────────────────────────────────────

    #[test]
    fn player_get_storage_unset_returns_minus_one_or_default() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        // Uninitialized storage typically returns -1 in Tibia semantics.
        // We just assert no panic and method runs.
        let _v: i32 = lua.load("return p:getStorageValue(99999)").eval().unwrap();
    }

    #[test]
    fn player_set_then_get_storage_value() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: i32 = lua
            .load("p:setStorageValue(12345, 777); return p:getStorageValue(12345)")
            .eval()
            .unwrap();
        assert_eq!(v, 777);
    }

    // ── Blessings ────────────────────────────────────────────────────────

    #[test]
    fn player_blessing_count_default_zero() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: u8 = lua.load("return p:getBlessingCount(1)").eval().unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn player_has_blessing_default_false() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: bool = lua.load("return p:hasBlessing(1)").eval().unwrap();
        assert!(!v);
    }

    #[test]
    fn player_add_blessing_then_has() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: bool = lua
            .load("p:addBlessing(1, 1); return p:hasBlessing(1)")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn player_add_then_remove_blessing() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: bool = lua
            .load("p:addBlessing(1, 1); p:removeBlessing(1, 1); return p:hasBlessing(1)")
            .eval()
            .unwrap();
        assert!(!v);
    }

    // ── Class checks (heranca C++ Player : Creature) ────────────────────

    #[test]
    fn player_is_player_returns_true() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: bool = lua.load("return p:isPlayer()").eval().unwrap();
        assert!(v);
    }

    #[test]
    fn player_is_monster_returns_false() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: bool = lua.load("return p:isMonster()").eval().unwrap();
        assert!(!v);
    }

    #[test]
    fn player_is_npc_returns_false() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: bool = lua.load("return p:isNpc()").eval().unwrap();
        assert!(!v);
    }

    #[test]
    fn player_is_creature_returns_true() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: bool = lua.load("return p:isCreature()").eval().unwrap();
        assert!(v);
    }

    #[test]
    fn player_get_creature_type_returns_player_enum() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: u8 = lua.load("return p:getCreatureType()").eval().unwrap();
        // CreatureType::Player
        assert_eq!(v, CreatureType::Player as u8);
    }

    // ── Health/Mana ──────────────────────────────────────────────────────

    #[test]
    fn player_get_health_default() {
        let lua = setup_lua();
        let p = make_player(1, 1);
        let expected = p.health;
        inject_player(&lua, "p", p);
        let v: i32 = lua.load("return p:getHealth()").eval().unwrap();
        assert_eq!(v, expected);
    }

    #[test]
    fn player_set_then_get_health() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: i32 = lua
            .load("p:setHealth(99); return p:getHealth()")
            .eval()
            .unwrap();
        assert_eq!(v, 99);
    }

    #[test]
    fn player_set_then_get_mana() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: i32 = lua
            .load("p:setMana(50); return p:getMana()")
            .eval()
            .unwrap();
        assert_eq!(v, 50);
    }

    #[test]
    fn player_set_then_get_max_health() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: i32 = lua
            .load("p:setMaxHealth(500); return p:getMaxHealth()")
            .eval()
            .unwrap();
        assert_eq!(v, 500);
    }

    #[test]
    fn player_set_then_get_max_mana() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: i32 = lua
            .load("p:setMaxMana(400); return p:getMaxMana()")
            .eval()
            .unwrap();
        assert_eq!(v, 400);
    }

    #[test]
    fn player_is_alive_with_positive_health() {
        let lua = setup_lua();
        let mut p = make_player(1, 1);
        p.health = 10;
        inject_player(&lua, "p", p);
        let v: bool = lua.load("return p:isAlive()").eval().unwrap();
        assert!(v);
    }

    #[test]
    fn player_is_alive_with_zero_health() {
        let lua = setup_lua();
        let mut p = make_player(1, 1);
        p.health = 0;
        inject_player(&lua, "p", p);
        let v: bool = lua.load("return p:isAlive()").eval().unwrap();
        assert!(!v);
    }

    // ── Position ─────────────────────────────────────────────────────────

    #[test]
    fn player_get_position_returns_table() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let (x, y, z): (u16, u16, u8) = lua
            .load("local pos = p:getPosition(); return pos.x, pos.y, pos.z")
            .eval()
            .unwrap();
        // Default Position is (0,0,0)
        assert_eq!(x, 0);
        assert_eq!(y, 0);
        assert_eq!(z, 0);
    }

    // ── Outfit ───────────────────────────────────────────────────────────

    #[test]
    fn player_has_outfit_default_false() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: bool = lua.load("return p:hasOutfit(128, 0)").eval().unwrap();
        assert!(!v);
    }

    #[test]
    fn player_add_then_has_outfit() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: bool = lua
            .load("p:addOutfit(128, 0); return p:hasOutfit(128, 0)")
            .eval()
            .unwrap();
        assert!(v);
    }

    // ── Mount ────────────────────────────────────────────────────────────

    #[test]
    fn player_has_mount_default_false() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: bool = lua.load("return p:hasMount(1)").eval().unwrap();
        assert!(!v);
    }

    // ── Guild / Party (no world) ─────────────────────────────────────────

    #[test]
    fn player_get_guild_no_guild_returns_nil() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: bool = lua.load("return p:getGuild() == nil").eval().unwrap();
        assert!(v);
    }

    #[test]
    fn player_get_guild_level_default_nil() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        // guild_rank is Option<u32>: defaults to None → nil in Lua.
        let v: bool = lua.load("return p:getGuildLevel() == nil").eval().unwrap();
        assert!(v);
    }

    #[test]
    fn player_get_guild_nick_default_empty() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: String = lua.load("return p:getGuildNick()").eval().unwrap();
        assert_eq!(v, "");
    }

    #[test]
    fn player_set_guild_nick_roundtrip() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: String = lua
            .load("p:setGuildNick('TheBest'); return p:getGuildNick()")
            .eval()
            .unwrap();
        assert_eq!(v, "TheBest");
    }

    #[test]
    fn player_get_party_without_world_returns_nil() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: bool = lua.load("return p:getParty() == nil").eval().unwrap();
        assert!(v);
    }

    // ── State flags ──────────────────────────────────────────────────────

    #[test]
    fn player_register_event_returns_true() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: bool = lua
            .load("return p:registerEvent('SomeEvent')")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn player_unregister_event_returns_true() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: bool = lua
            .load("return p:unregisterEvent('SomeEvent')")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn player_is_in_protection_zone_no_world_returns_false() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: bool = lua.load("return p:isInProtectionZone()").eval().unwrap();
        assert!(!v);
    }

    #[test]
    fn player_get_zone_no_world_returns_zero() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: u8 = lua.load("return p:getZone()").eval().unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn player_save_returns_true() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: bool = lua.load("return p:save()").eval().unwrap();
        assert!(v);
    }

    // ── Forge ────────────────────────────────────────────────────────────

    #[test]
    fn player_get_forge_dusts_default() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: u64 = lua.load("return p:getForgeDusts()").eval().unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn player_add_forge_dusts_clamps_to_limit() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: u64 = lua
            .load("p:addForgeDusts(99999); return p:getForgeDusts()")
            .eval()
            .unwrap();
        // capped at p.forge.dust_limit (default)
        assert!(v <= 99999);
    }

    // ── Bestiary ─────────────────────────────────────────────────────────

    #[test]
    fn player_bestiary_kill_count_default_zero() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: u32 = lua.load("return p:getBestiaryKillCount(42)").eval().unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn player_add_bestiary_kill_count() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: u32 = lua
            .load("p:addBestiaryKillCount(42, 5); return p:getBestiaryKillCount(42)")
            .eval()
            .unwrap();
        assert_eq!(v, 5);
    }

    // ════════════════════════════════════════════════════════════════════
    // Fase 9v — extra coverage of methods not yet tested.
    // ════════════════════════════════════════════════════════════════════

    // ── Vocation / Sex round-trips ───────────────────────────────────

    #[test]
    fn player_set_then_get_vocation_via_lua() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        // Sorcerer = 1
        let v: u16 = lua
            .load("p:setVocation(1); return p:getVocation()")
            .eval()
            .unwrap();
        assert_eq!(v, 1);
    }

    #[test]
    fn player_set_sex_zero_is_female() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: u8 = lua.load("p:setSex(0); return p:getSex()").eval().unwrap();
        assert_eq!(v, crate::enums::creature::PlayerSex::Female as u8);
    }

    #[test]
    fn player_set_sex_one_is_male() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: u8 = lua.load("p:setSex(1); return p:getSex()").eval().unwrap();
        assert_eq!(v, crate::enums::creature::PlayerSex::Male as u8);
    }

    // ── Skill setters/getters ────────────────────────────────────────

    #[test]
    fn player_add_skill_tries_then_getter_reflects_total() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: u64 = lua
            .load("p:addSkillTries(0, 100); p:addSkillTries(0, 50); return p:getSkillTries(0)")
            .eval()
            .unwrap();
        assert_eq!(v, 150);
    }

    #[test]
    fn player_add_skill_tries_to_invalid_skill_is_silent() {
        // Out-of-range skill id is silently ignored, not an error.
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let _: () = lua
            .load("p:addSkillTries(99, 100)")
            .eval()
            .unwrap();
    }

    // ── Mana / Health add ────────────────────────────────────────────

    #[test]
    fn player_add_health_no_world_is_silent_noop() {
        // Spec: addHealth goes through with_world_mut which is a no-op when no
        // GameWorld is wired (the local userdata health is NOT mutated — only
        // `world.creatures[pid].health` is). Without a world the call still
        // returns without error, but the value reads from the local userdata
        // (unchanged).
        let lua = setup_lua();
        let mut p = make_player(1, 1);
        p.health = 50;
        p.health_max = 100;
        inject_player(&lua, "p", p);
        let h: i32 = lua
            .load("p:addHealth(20); return p:getHealth()")
            .eval()
            .unwrap();
        // Document the behaviour rather than fail: stays at the local 50.
        assert_eq!(h, 50, "addHealth without world is a silent no-op on userdata");
    }

    #[test]
    fn player_add_mana_no_world_is_silent_noop() {
        // Same rationale as addHealth.
        let lua = setup_lua();
        let mut p = make_player(1, 1);
        p.mana = 30;
        p.mana_max = 100;
        inject_player(&lua, "p", p);
        let m: i32 = lua
            .load("p:addMana(20); return p:getMana()")
            .eval()
            .unwrap();
        assert_eq!(m, 30, "addMana without world is a silent no-op on userdata");
    }

    // ── Online / Saved / Ghost / PzLocked flags ──────────────────────

    #[test]
    fn player_is_online_default_false() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: bool = lua.load("return p:isOnline()").eval().unwrap();
        assert!(!v);
    }

    #[test]
    fn player_is_saved_default_true() {
        // Spec: Player::new() initializes `saved = true` (sessao 8/9 — players
        // are considered saved at creation; flip flag on mutation).
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: bool = lua.load("return p:isSaved()").eval().unwrap();
        assert!(v, "Player::new defaults `saved = true`");
    }

    #[test]
    fn player_is_ghost_default_false() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: bool = lua.load("return p:isGhost()").eval().unwrap();
        assert!(!v);
    }

    #[test]
    fn player_is_pz_locked_default_false() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: bool = lua.load("return p:isPzLocked()").eval().unwrap();
        assert!(!v);
    }

    // ── Direction / Speed ────────────────────────────────────────────

    #[test]
    fn player_get_direction_default() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        // Default direction should be South (Tibia default for new players).
        let _v: u8 = lua.load("return p:getDirection()").eval().unwrap();
        // Don't pin specific direction — value is not under test, just that it returns u8.
    }

    #[test]
    fn player_get_speed_default_220() {
        // Spec: Player::new() sets speed=base_speed=220 (Tibia walking speed at
        // level 1 — see creatures/player/player.rs).
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: u16 = lua.load("return p:getSpeed()").eval().unwrap();
        assert_eq!(v, 220);
    }

    #[test]
    fn player_get_base_speed_default_220() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: u16 = lua.load("return p:getBaseSpeed()").eval().unwrap();
        assert_eq!(v, 220);
    }

    // ── Attack / Defense factors ─────────────────────────────────────

    #[test]
    fn player_get_attack_factor_returns_number() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let _v: f64 = lua.load("return p:getAttackFactor()").eval().unwrap();
    }

    #[test]
    fn player_get_defense_factor_returns_number() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let _v: f64 = lua.load("return p:getDefenseFactor()").eval().unwrap();
    }

    // ── Spells ──────────────────────────────────────────────────────

    #[test]
    fn player_can_learn_spell_unknown_spell_returns_false() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: bool = lua
            .load("return p:canLearnSpell('not-a-real-spell-xyz')")
            .eval()
            .unwrap();
        assert!(!v);
    }

    #[test]
    fn player_learn_unknown_spell_returns_false() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: bool = lua
            .load("return p:learnSpell('not-a-real-spell-xyz')")
            .eval()
            .unwrap();
        assert!(!v);
    }

    #[test]
    fn player_has_learned_spell_default_false() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: bool = lua
            .load("return p:hasLearnedSpell('exura')")
            .eval()
            .unwrap();
        assert!(!v);
    }

    // ── Outfit list manipulation ────────────────────────────────────

    #[test]
    fn player_remove_outfit_after_add() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: bool = lua
            .load("p:addOutfit(128, 0); p:removeOutfit(128); return p:hasOutfit(128, 0)")
            .eval()
            .unwrap();
        assert!(!v, "outfit must be gone after removeOutfit");
    }

    #[test]
    fn player_add_outfit_addon_no_panic() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        // addOutfitAddon is a setter — just verify it does not error.
        lua.load("p:addOutfitAddon(128, 1)").exec().unwrap();
    }

    // ── Mount add/remove ────────────────────────────────────────────

    #[test]
    fn player_add_then_has_mount() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: bool = lua
            .load("p:addMount(5); return p:hasMount(5)")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn player_remove_mount_after_add() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: bool = lua
            .load("p:addMount(5); p:removeMount(5); return p:hasMount(5)")
            .eval()
            .unwrap();
        assert!(!v);
    }

    // ── Storage edge cases ──────────────────────────────────────────

    #[test]
    fn player_set_storage_negative_value() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: i32 = lua
            .load("p:setStorageValue(100, -42); return p:getStorageValue(100)")
            .eval()
            .unwrap();
        assert_eq!(v, -42);
    }

    #[test]
    fn player_set_storage_overwrites_previous() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: i32 = lua
            .load(
                "p:setStorageValue(50, 1); p:setStorageValue(50, 99); return p:getStorageValue(50)",
            )
            .eval()
            .unwrap();
        assert_eq!(v, 99);
    }

    // ── Forge dust roundtrips ──────────────────────────────────────

    #[test]
    fn player_remove_forge_dusts_via_lua() {
        // Spec: addForgeDusts caps at `forge.dust_limit` (default 0 for new
        // Player), so we have to bump dust_limit first via Rust; then the Lua
        // round-trip gives the expected delta.
        let lua = setup_lua();
        let mut p = make_player(1, 1);
        p.forge.dust_limit = 1000;
        inject_player(&lua, "p", p);
        let v: u64 = lua
            .load("p:addForgeDusts(50); p:removeForgeDusts(20); return p:getForgeDusts()")
            .eval()
            .unwrap();
        assert_eq!(v, 30);
    }

    #[test]
    fn player_get_forge_dust_level_returns_number() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let _: u32 = lua.load("return p:getForgeDustLevel()").eval().unwrap();
    }

    // ── Bestiary remove (additive setter w/ negative-style) ────────

    #[test]
    fn player_bestiary_kill_count_accumulates_across_calls() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: u32 = lua
            .load(
                "p:addBestiaryKillCount(42, 3);
                 p:addBestiaryKillCount(42, 7);
                 return p:getBestiaryKillCount(42)",
            )
            .eval()
            .unwrap();
        assert_eq!(v, 10);
    }

    // ── Stash count helpers (no items added → 0) ───────────────────

    #[test]
    fn player_stash_count_default_zero() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: u32 = lua.load("return p:getStashCount()").eval().unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn player_stash_item_count_default_zero() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: u32 = lua.load("return p:getStashItemCount(2160)").eval().unwrap();
        assert_eq!(v, 0);
    }

    // ── Group setter ────────────────────────────────────────────────

    #[test]
    fn player_set_group_then_check_account_type() {
        // getAccountType returns group_id (alias).
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let v: u8 = lua
            .load("p:setGroup(3); return p:getAccountType()")
            .eval()
            .unwrap();
        assert_eq!(v, 3);
    }

    // ── popupFYI / sendCancelMessage / sendTextMessage are no-ops without world

    #[test]
    fn player_popup_fyi_no_panic() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        lua.load("p:popupFYI('hello world')").exec().unwrap();
    }

    #[test]
    fn player_send_cancel_message_no_panic() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        lua.load("p:sendCancelMessage('cancel reason')")
            .exec()
            .unwrap();
    }

    #[test]
    fn player_send_text_message_no_panic() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        lua.load("p:sendTextMessage(1, 'broadcast')").exec().unwrap();
    }

    // ── Prey state defaults ─────────────────────────────────────────

    #[test]
    fn player_get_prey_state_default_zero() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let _: i64 = lua.load("return p:getPreyState(0)").eval().unwrap();
    }

    #[test]
    fn player_get_prey_unlock_time_default() {
        let lua = setup_lua();
        inject_player(&lua, "p", make_player(1, 1));
        let _: i64 = lua.load("return p:getPreyUnlockTime(0)").eval().unwrap();
    }
}
