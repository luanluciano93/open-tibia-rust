//! Methods of the Lua class `Monster` besides the ones of `Creature`.
//! C++ `lua/functions/creatures/monster/monster_functions.cpp`.

use mlua::prelude::*;

use crate::creatures::monster::monster::{
    get_monster_type, monster_types, Monster, TargetSearchType,
};
use crate::creatures::monster::spell::{combat_type, MonsterSpell};
use crate::creatures::player::combat_state::now_ms;
use crate::game::creature_control as control;
use crate::game::forge_monsters;
use crate::game::game::GameWorld;
use crate::game::monster_targets as targets;
use crate::game::npc_events::position_to_lua;
use crate::lua::creature_bindings::{add_creature_base_methods, inherited};
use crate::lua::creature_events::creature_value;
use crate::lua::functions::discovery_functions;
use crate::lua::functions::monsterspell_functions::LuaMonsterSpell;
use crate::lua::refs::{creature_id_of, lua_value_to_pos, LuaMonsterRef, LuaMonsterTypeRef};
use crate::lua::world_bridge::{with_world, with_world_mut};
use crate::utils::definitions::CreatureId;
use crate::utils::definitions::Position;
use crate::world::pathfinding::Arrival;

/// Radius of the spawn that `setSpawnPosition` makes.
const NEW_SPAWN_RADIUS: u16 = 5;

fn read<R>(id: CreatureId, get: impl FnOnce(&Monster) -> R) -> Option<R> {
    with_world(|world| world.monsters.get(&id).map(get)).flatten()
}

fn write<R>(id: CreatureId, set: impl FnOnce(&mut Monster) -> R) -> Option<R> {
    with_world_mut(|world| world.monsters.get_mut(&id).map(set)).flatten()
}

fn look<R>(id: CreatureId, get: impl FnOnce(&GameWorld) -> R) -> Option<R> {
    with_world(|world| world.monsters.contains_key(&id).then(|| get(world))).flatten()
}

fn act<R>(id: CreatureId, run: impl FnOnce(&mut GameWorld) -> R) -> Option<R> {
    with_world_mut(|world| world.monsters.contains_key(&id).then(|| run(world))).flatten()
}

fn creatures(lua: &Lua, ids: Vec<CreatureId>) -> Vec<LuaValue> {
    ids.into_iter().map(|id| creature_value(lua, Some(id))).collect()
}

pub(crate) fn read_spell(value: &LuaValue) -> Option<MonsterSpell> {
    let spell = value.as_userdata()?.borrow::<LuaMonsterSpell>().ok()?;
    let built = spell.0.build();
    if built.is_none() {
        tracing::warn!("A monster spell of a script could not be read");
    }
    built
}

/// Methods that return the value, or change it and return the new one.
fn add_flag<M: LuaUserDataMethods<LuaMonsterRef>>(
    methods: &mut M,
    name: &str,
    flag: fn(&mut Monster) -> &mut bool,
) {
    methods.add_method(name, move |_, this, value: Option<bool>| {
        Ok(write(this.0, |monster| {
            let flag = flag(monster);
            if let Some(value) = value {
                *flag = value;
            }
            *flag
        }))
    });
}

fn set_type(world: &mut GameWorld, id: CreatureId, name: &str, restore_health: bool) -> bool {
    let Some(kind) = get_monster_type(name) else {
        return false;
    };
    let (Some(creature), Some(monster)) =
        (world.creatures.get_mut(&id), world.monsters.get_mut(&id))
    else {
        return false;
    };
    let (health, health_max) = (creature.health, creature.health_max);
    crate::game::rates::apply_monster_type(creature, kind);
    if !restore_health {
        (creature.health, creature.health_max) = (health, health_max);
    }
    creature.name = kind.name.clone();
    creature.base_speed = kind.speed;
    monster.type_name = kind.type_name();
    monster.target_distance_override = None;
    monster.scripted.name_description = None;
    if let Some(outfit) = world.monster_outfit(name) {
        if let Some(creature) = world.creatures.get_mut(&id) {
            creature.default_outfit = outfit;
            creature.outfit = outfit;
        }
    }
    world.refresh_creature_speed(id);
    control::reload(world, id);
    true
}

fn set_name(world: &mut GameWorld, id: CreatureId, name: String, description: Option<String>) {
    let changed = world.creatures.get_mut(&id).is_some_and(|creature| {
        let changed = creature.name != name;
        creature.name = name;
        changed
    });
    if let (Some(monster), Some(description)) = (world.monsters.get_mut(&id), description) {
        monster.scripted.name_description = Some(description);
    }
    if changed {
        control::reload(world, id);
    }
}

/// The monster now belongs here, and a spawn brings another one to the place.
fn set_spawn_position(world: &mut GameWorld, id: CreatureId, interval: u32) {
    let Some(position) = world.creatures.get(&id).map(|creature| creature.position) else {
        return;
    };
    let Some(monster) = world.monsters.get_mut(&id) else {
        return;
    };
    monster.spawn_position = position;
    monster.spawn_radius = NEW_SPAWN_RADIUS;
    let name = monster.type_name.clone();
    control::schedule_respawn(world, name, position, interval);
}

fn walk_to(world: &mut GameWorld, id: CreatureId, to: Position) {
    let arrival =
        Arrival { min_distance: 0, max_distance: 0, search_range: 25, ..Arrival::default() };
    if let Some(path) = control::path_to(world, id, to, &arrival) {
        if let Some(monster) = world.monsters.get_mut(&id) {
            monster.scripted.path = path.into();
        }
    }
}

fn add_target_methods<M: LuaUserDataMethods<LuaMonsterRef>>(methods: &mut M) {
    methods.add_method("isFriend", |_, this, other: LuaValue| {
        Ok(look(this.0, |world| {
            creature_id_of(&other).is_some_and(|other| targets::is_friend(world, this.0, other))
        }))
    });
    methods.add_method("isOpponent", |_, this, other: LuaValue| {
        Ok(look(this.0, |world| {
            creature_id_of(&other).is_some_and(|other| targets::is_opponent(world, this.0, other))
        }))
    });
    methods.add_method("isTarget", |_, this, other: LuaValue| {
        Ok(look(this.0, |world| {
            creature_id_of(&other).is_some_and(|other| targets::is_target(world, this.0, other))
        }))
    });
    methods.add_method("addFriend", |_, this, other: LuaValue| {
        let other = creature_id_of(&other).filter(|&other| other != this.0);
        Ok(write(this.0, |monster| {
            let scripted = &mut monster.scripted;
            scripted.dropped.retain(|&dropped| Some(dropped) != other);
            scripted.friends.extend(other);
            true
        }))
    });
    methods.add_method("addTarget", |_, this, (other, _first): (LuaValue, Option<bool>)| {
        let other = creature_id_of(&other).filter(|&other| other != this.0);
        Ok(write(this.0, |monster| {
            let scripted = &mut monster.scripted;
            scripted.dropped.retain(|&dropped| Some(dropped) != other);
            scripted.targets.extend(other);
            true
        }))
    });
    for (name, of_targets) in [("removeFriend", false), ("removeTarget", true)] {
        methods.add_method(name, move |_, this, other: LuaValue| {
            let other = creature_id_of(&other);
            Ok(write(this.0, |monster| {
                let scripted = &mut monster.scripted;
                let own = if of_targets { &mut scripted.targets } else { &mut scripted.friends };
                own.retain(|&own| Some(own) != other);
                scripted.dropped.extend(other);
                true
            }))
        });
    }
    methods.add_method("getFriendList", |lua, this, ()| {
        Ok(look(this.0, |world| targets::friends(world, this.0)).map(|ids| creatures(lua, ids)))
    });
    methods.add_method("getFriendCount", |_, this, ()| {
        Ok(look(this.0, |world| targets::friends(world, this.0).len()))
    });
    methods.add_method("getTargetList", |lua, this, ()| {
        Ok(look(this.0, |world| targets::targets(world, this.0)).map(|ids| creatures(lua, ids)))
    });
    methods.add_method("getTargetCount", |_, this, ()| {
        Ok(look(this.0, |world| targets::targets(world, this.0).len()))
    });
    methods.add_method("selectTarget", |_, this, target: LuaValue| {
        Ok(act(this.0, |world| {
            creature_id_of(&target)
                .is_some_and(|target| targets::select_target(world, this.0, target))
        }))
    });
    methods.add_method("searchTarget", |_, this, search: Option<u8>| {
        let search = match search.unwrap_or(0) {
            0 => None,
            1 => Some(TargetSearchType::Nearest),
            2 => Some(TargetSearchType::Weakest),
            3 => Some(TargetSearchType::MostDamage),
            _ => Some(TargetSearchType::Random),
        };
        Ok(act(this.0, |world| targets::search_target(world, this.0, search)))
    });
    methods.add_method(
        "changeTargetDistance",
        |_, this, (distance, duration): (Option<u8>, Option<u32>)| {
            let (distance, duration) = (distance.unwrap_or(1), duration.unwrap_or(12_000));
            Ok(act(this.0, |world| {
                targets::change_target_distance(world, this.0, distance, duration)
            }))
        },
    );
    methods.add_method("isChallenged", |_, this, ()| {
        Ok(read(this.0, |monster| monster.challenged_until_ms > now_ms()))
    });
}

fn add_forge_methods<M: LuaUserDataMethods<LuaMonsterRef>>(methods: &mut M) {
    methods.add_method("isForgeable", |_, this, ()| {
        Ok(look(this.0, |world| forge_monsters::can_be_forged(world, this.0)).unwrap_or(false))
    });
    methods.add_method("getForgeStack", |_, this, ()| {
        Ok(read(this.0, |monster| monster.forge_stack).unwrap_or(0))
    });
    methods.add_method("setForgeStack", |_, this, stack: Option<u16>| {
        act(this.0, |world| forge_monsters::set_stack(world, this.0, stack.unwrap_or(0)));
        Ok(true)
    });
    methods.add_method("getMonsterForgeClassification", |_, this, ()| {
        Ok(read(this.0, |monster| monster.forge_classification).unwrap_or(0))
    });
    methods.add_method("setMonsterForgeClassification", |_, this, classification: u8| {
        write(this.0, |monster| {
            monster.forge_classification = classification.min(forge_monsters::FIENDISH);
        });
        Ok(true)
    });
    methods.add_method("getTimeToChangeFiendish", |_, this, ()| {
        Ok(read(this.0, |monster| monster.time_to_change_fiendish).unwrap_or(0))
    });
    methods.add_method("setTimeToChangeFiendish", |_, this, end_time: u64| {
        write(this.0, |monster| monster.time_to_change_fiendish = end_time);
        Ok(true)
    });
    methods.add_method("configureForgeSystem", |_, this, ()| {
        act(this.0, |world| forge_monsters::configure(world, this.0));
        Ok(true)
    });
    for name in ["clearFiendishStatus", "clearInfluencedStatus"] {
        methods.add_method(name, |_, this, ()| {
            act(this.0, |world| forge_monsters::clear_status(world, this.0));
            Ok(true)
        });
    }
}

fn add_combat_methods<M: LuaUserDataMethods<LuaMonsterRef>>(methods: &mut M) {
    add_flag(methods, "hazard", |monster| &mut monster.hazard);
    add_flag(methods, "hazardCrit", |monster| &mut monster.hazard_crit);
    add_flag(methods, "hazardDodge", |monster| &mut monster.hazard_dodge);
    add_flag(methods, "hazardDamageBoost", |monster| &mut monster.hazard_damage_boost);
    add_flag(methods, "hazardDefenseBoost", |monster| &mut monster.hazard_defense_boost);
    add_flag(methods, "soulPit", |monster| &mut monster.soul_pit);
    add_flag(methods, "immune", |monster| &mut monster.scripted.immune);
    // Both answer whether there is a chance, not how much it is.
    methods.add_method("criticalChance", |_, this, chance: Option<u16>| {
        Ok(write(this.0, |monster| {
            monster.critical_chance = chance.unwrap_or(monster.critical_chance);
            monster.critical_chance != 0
        }))
    });
    methods.add_method("criticalDamage", |_, this, damage: Option<u16>| {
        Ok(write(this.0, |monster| {
            monster.critical_damage = damage.unwrap_or(monster.critical_damage);
            monster.critical_damage != 0
        }))
    });
    methods.add_method("getDefense", |_, this, ()| {
        Ok(look(this.0, |world| crate::game::hit::monster_defense(world, this.0)))
    });
    methods.add_method("addDefense", |_, this, defense: i32| {
        Ok(write(this.0, |monster| {
            monster.scripted.defense = monster.scripted.defense.saturating_add(defense);
            true
        }))
    });
    methods.add_method("addReflectElement", |_, this, (element, percent): (i64, i32)| {
        Ok(act(this.0, |world| {
            if let Some(creature) = world.creatures.get_mut(&this.0) {
                creature.set_reflect_percent(combat_type(element), percent);
            }
            true
        }))
    });
    for (name, attack) in [("addAttackSpell", true), ("addDefenseSpell", false)] {
        methods.add_method(name, move |_, this, spell: LuaValue| {
            let Some(spell) = read_spell(&spell) else {
                return Ok(None);
            };
            Ok(write(this.0, |monster| {
                if attack {
                    monster.add_runtime_attack_spell(spell);
                } else {
                    monster.add_runtime_defense_spell(spell);
                }
                true
            }))
        });
    }
}

impl LuaUserData for LuaMonsterRef {
    fn add_methods<M: LuaUserDataMethods<Self>>(methods: &mut M) {
        add_creature_base_methods(methods, |this: &Self| this.0);
        methods.add_method("isMonster", |_, _, ()| Ok(true));
        discovery_functions::add_monster_methods(methods, |this| this.0);
        add_target_methods(methods);
        add_forge_methods(methods);
        add_combat_methods(methods);

        methods.add_method("getType", |_, this, ()| {
            Ok(read(this.0, |monster| LuaMonsterTypeRef(monster.type_name.clone())))
        });
        methods.add_method("setType", |_, this, (kind, heal): (LuaValue, Option<bool>)| {
            let name = match &kind {
                LuaValue::String(name) => Some(name.to_string_lossy()),
                LuaValue::Integer(race) => monster_types()
                    .find(|(_, kind)| i64::from(kind.race_id) == *race)
                    .map(|(_, kind)| kind.name.clone()),
                _ => None,
            };
            let heal = heal.unwrap_or(false);
            Ok(act(this.0, |world| {
                name.is_some_and(|name| set_type(world, this.0, &name, heal))
            }))
        });
        methods.add_method("setName", |_, this, (name, about): (String, Option<String>)| {
            Ok(act(this.0, |world| set_name(world, this.0, name, about)).map(|()| true))
        });
        methods.add_method("setDropLoot", |_, this, drops: bool| {
            Ok(write(this.0, |monster| {
                monster.can_drop_loot = drops;
                true
            }))
        });
        methods.add_method("isDead", |_, this, ()| {
            Ok(look(this.0, |world| {
                world.monsters[&this.0].is_dead
                    || world.creatures.get(&this.0).is_none_or(|creature| creature.health <= 0)
            }))
        });
        methods.add_method("isIdle", |_, this, ()| Ok(read(this.0, |monster| monster.is_idle)));
        methods.add_method("setIdle", |_, this, idle: bool| {
            Ok(act(this.0, |world| targets::set_idle(world, this.0, idle)).map(|()| true))
        });
        methods.add_method("getSpawnPosition", |lua, this, ()| {
            match read(this.0, |monster| monster.spawn_position) {
                Some(position) => position_to_lua(lua, position),
                None => Ok(LuaNil),
            }
        });
        methods.add_method("setSpawnPosition", |_, this, interval: Option<u32>| {
            let interval = interval.unwrap_or(90);
            Ok(act(this.0, |world| set_spawn_position(world, this.0, interval)).map(|()| true))
        });
        methods.add_method("isInSpawnRange", |_, this, position: LuaValue| {
            Ok(look(this.0, |world| {
                let here = world.creatures.get(&this.0).map(|creature| creature.position);
                let position = lua_value_to_pos(&position).or(here).unwrap_or_default();
                world.monsters[&this.0].is_in_spawn_range(&position)
            }))
        });
        methods.add_method("getRespawnType", |_, this, ()| {
            let respawn = read(this.0, |monster| {
                get_monster_type(&monster.type_name).map(|kind| kind.respawn).unwrap_or_default()
            });
            Ok((respawn.map(|own| own.period), respawn.map(|own| own.underground)))
        });
        methods.add_method("walkTo", |_, this, position: LuaValue| {
            let position = lua_value_to_pos(&position).unwrap_or_default();
            Ok(act(this.0, |world| walk_to(world, this.0, position)).map(|()| true))
        });
        methods.add_meta_method(LuaMetaMethod::Index, |lua, this, key: String| {
            inherited(lua, "Monster", this.0, &key)
        });
    }
}
