//! Methods of the Lua class `Creature`, which Player, Monster and Npc inherit.
//! C++ `lua/functions/creatures/creature_functions.cpp`.

use mlua::prelude::*;

use crate::creatures::creature::Creature;
use crate::enums::combat::{CombatOrigin, CombatType, ConditionType as LegacyConditionType};
use crate::enums::creature::Skull;
use crate::game::combat_validation::set_skull;
use crate::game::condition_system::ConditionType;
use crate::game::creature_control::{self as control, Speech};
use crate::game::game::{GameWorld, WorldToPlayerMessage};
use crate::game::hit::{self, Hit, NOBODY};
use crate::game::npc_events::position_to_lua;
use crate::lua::creature_events::{self, creature_value};
use crate::lua::functions::game_functions::parse_outfit;
use crate::lua::functions::zone_functions::LuaZone;
use crate::lua::monster_events;
use crate::lua::refs::{
    apply_creature_remove_icon, apply_creature_set_icon, broadcast_creature_icon, creature_id_of,
    lua_value_to_pos, LuaTileRef,
};
use crate::lua::world_bridge::{with_world, with_world_mut};
use crate::utils::definitions::{CreatureId, Direction, LightInfo, Outfit, Position};
use crate::world::pathfinding::Arrival;
use crate::world::tile::{Tile};

const TALKTYPE_MONSTER_SAY: u8 = 36;

/// Something of the creature, or nothing when it left the world.
fn read<R>(id: CreatureId, get: impl FnOnce(&Creature) -> R) -> Option<R> {
    with_world(|world| world.creatures.get(&id).map(get)).flatten()
}

/// Change the creature: `true`, or nil when it left the world.
fn write(id: CreatureId, set: impl FnOnce(&mut Creature)) -> Option<bool> {
    with_world_mut(|world| world.creatures.get_mut(&id).map(set)).flatten().map(|()| true)
}

/// Run something on the world for a creature that is still there.
fn act<R>(id: CreatureId, run: impl FnOnce(&mut GameWorld) -> R) -> Option<R> {
    with_world_mut(|world| world.creatures.contains_key(&id).then(|| run(world))).flatten()
}

pub(crate) fn outfit_table(lua: &Lua, outfit: &Outfit) -> LuaResult<LuaTable> {
    let table = lua.create_table()?;
    table.set("lookType", outfit.look_type)?;
    table.set("lookTypeEx", outfit.look_type_ex)?;
    table.set("lookHead", outfit.look_head)?;
    table.set("lookBody", outfit.look_body)?;
    table.set("lookLegs", outfit.look_legs)?;
    table.set("lookFeet", outfit.look_feet)?;
    table.set("lookAddons", outfit.look_addons)?;
    table.set("lookMount", outfit.look_mount)?;
    table.set("lookMountHead", outfit.look_mount_head)?;
    table.set("lookMountBody", outfit.look_mount_body)?;
    table.set("lookMountLegs", outfit.look_mount_legs)?;
    table.set("lookMountFeet", outfit.look_mount_feet)?;
    Ok(table)
}

fn icon_table(lua: &Lua, (icon, category, count): (u8, u8, u16)) -> LuaResult<LuaTable> {
    let table = lua.create_table()?;
    table.set("category", category)?;
    table.set("icon", icon)?;
    table.set("count", count)?;
    Ok(table)
}

/// Take a creature out of the world. The scripts that watch it see it leave, so
/// not from inside `with_world_mut`.
pub(crate) fn remove(lua: &Lua, id: CreatureId) -> Option<bool> {
    monster_events::disappear(lua, id);
    act(id, |world| control::despawn(world, id))
}

/// C++ `creature:addHealth`: damage with no attacker and no origin, which the
/// health scripts do not see.
fn add_health(lua: &Lua, id: CreatureId, change: i32, kind: Option<u8>) -> Option<bool> {
    let damage = change.saturating_neg();
    let deadly = damage > 0 && read(id, |creature| damage >= creature.health)?;
    if deadly && !creature_events::prepare_death(lua, id, None, damage.into()) {
        return Some(false);
    }
    act(id, |world| {
        let mut hit = if change >= 0 {
            Hit::healing(change)
        } else {
            let kind = kind.and_then(CombatType::from_u8).unwrap_or(CombatType::PhysicalDamage);
            Hit::new(kind, change.saturating_neg(), CombatOrigin::None)
        };
        let done = hit::change_target_health(world, NOBODY, id, &mut hit);
        if world.creatures.get(&id).is_some_and(|creature| creature.health <= 0) {
            crate::game::death::queue_script_death(id);
        }
        done
    })
}

fn set_health(world: &mut GameWorld, id: CreatureId, health: i32) {
    let Some(creature) = world.creatures.get(&id) else {
        return;
    };
    let delta = health.min(creature.health_max) - creature.health;
    hit::change_health(world, id, delta);
    hit::show_health(world, id);
}

fn set_max_health(world: &mut GameWorld, id: CreatureId, most: i32) {
    if let Some(creature) = world.creatures.get_mut(&id) {
        creature.health_max = most;
        if let Some(player) = world.players.get_mut(&id) {
            player.health_max = most;
        }
        let health = creature.health;
        set_health(world, id, health);
    }
}

fn set_outfit(world: &mut GameWorld, id: CreatureId, outfit: Outfit) {
    let Some(creature) = world.creatures.get_mut(&id) else {
        return;
    };
    creature.default_outfit = outfit;
    creature.outfit = outfit;
    let (position, hidden) = (creature.position, creature.is_invisible());
    if let Some(player) = world.players.get_mut(&id) {
        player.outfit = outfit;
    }
    if !hidden {
        let message = WorldToPlayerMessage::CreatureOutfit { creature_id: id, outfit };
        world.broadcast_in_range(&position, 9, 7, message);
    }
}

fn show_light(world: &GameWorld, id: CreatureId) {
    if let Some(creature) = world.creatures.get(&id) {
        let light = creature.shown_light();
        let message = WorldToPlayerMessage::CreatureLight {
            creature_id: id,
            level: light.level,
            color: light.color,
        };
        world.broadcast_in_range(&creature.position, 9, 7, message);
    }
}

fn zones_at(world: &GameWorld, position: Position) -> Vec<String> {
    let map = world.map.read();
    map.zones_for_tile(&position)
        .iter()
        .filter_map(|&zone| map.get_zone_name(zone).map(str::to_string))
        .collect()
}

pub(crate) type SayArgs = (Option<LuaString>, Option<u8>, Option<bool>, LuaValue, LuaValue);

pub(crate) fn say(id: CreatureId, (text, kind, ghost, target, position): SayArgs) -> Option<bool> {
    let position = match &position {
        LuaNil => None,
        value => match lua_value_to_pos(value).filter(|at| at.x != 0 && at.y != 0) {
            Some(position) => Some(position),
            None => {
                tracing::error!("creature:say: Invalid position specified.");
                return Some(false);
            }
        },
    };
    let text = text.map(|text| text.to_string_lossy()).unwrap_or_default();
    act(id, |world| {
        let speech = Speech {
            kind: kind.unwrap_or(TALKTYPE_MONSTER_SAY),
            text: &text,
            ghost: ghost.unwrap_or(false),
            listener: creature_id_of(&target).filter(|id| world.creatures.contains_key(id)),
            position,
        };
        control::say(world, id, &speech)
    })
}

type PathArgs = (LuaValue, Option<i32>, Option<i32>, Option<bool>, Option<bool>, Option<i32>);

/// A table of directions, or false when there is no way.
fn path_to(lua: &Lua, id: CreatureId, args: PathArgs) -> LuaResult<LuaValue> {
    let (target, min, max, full_search, clear_sight, range) = args;
    let Some(target) = lua_value_to_pos(&target) else {
        return Ok(LuaValue::Boolean(false));
    };
    let usual = Arrival::default();
    let arrival = Arrival {
        min_distance: min.unwrap_or(usual.min_distance),
        max_distance: max.unwrap_or(usual.max_distance),
        full_search: full_search.unwrap_or(usual.full_search),
        clear_sight: clear_sight.unwrap_or(usual.clear_sight),
        search_range: range.unwrap_or(usual.search_range),
    };
    let found = with_world(|world| {
        let here = world.creatures.contains_key(&id);
        here.then(|| control::path_to(world, id, target, &arrival))
    });
    match found.flatten() {
        None => Ok(LuaNil),
        Some(None) => Ok(LuaValue::Boolean(false)),
        Some(Some(path)) => {
            let steps = path.into_iter().map(|direction| direction as u8);
            Ok(LuaValue::Table(lua.create_sequence_from(steps)?))
        }
    }
}

/// `creature:move(direction)` or `creature:move(tile[, flags = 0])`.
fn step(id: CreatureId, to: &LuaValue, flags: Option<u32>) -> Option<u32> {
    let from = read(id, |creature| creature.position)?;
    let direction = match to {
        LuaValue::Integer(value) => Some(*value),
        LuaValue::Number(value) => Some(*value as i64),
        _ => None,
    };
    let (target, flags) = match direction {
        Some(value) => {
            let direction = u8::try_from(value).ok().and_then(Direction::from_u8)?;
            (from + direction, Tile::FLAG_NOLIMIT)
        }
        None => {
            let tile = to.as_userdata()?.borrow::<LuaTileRef>().ok()?;
            (Position::new(tile.x, tile.y, tile.z), flags.unwrap_or(0))
        }
    };
    act(id, |world| control::step_to(world, id, target, flags).code())
}

/// The methods of `Creature` for a userdata that knows its creature.
pub(crate) fn add_creature_base_methods<T, M>(methods: &mut M, id: fn(&T) -> CreatureId)
where
    T: 'static,
    M: LuaUserDataMethods<T>,
{
    crate::lua::functions::condition_lua_functions::add_creature_methods(methods, id);

    // ── What it is ──────────────────────────────────────────────────
    methods.add_method("getId", move |_, this, ()| Ok(id(this)));
    methods.add_method("isCreature", |_, _, ()| Ok(true));
    methods.add_method("isPlayer", move |_, this, ()| {
        Ok(with_world(|world| world.players.contains_key(&id(this))).unwrap_or(false))
    });
    methods.add_method("isMonster", move |_, this, ()| {
        Ok(with_world(|world| world.monsters.contains_key(&id(this))).unwrap_or(false))
    });
    methods.add_method("isNpc", move |_, this, ()| {
        Ok(with_world(|world| world.npcs.contains_key(&id(this))).unwrap_or(false))
    });
    methods.add_method("getName", move |_, this, ()| {
        Ok(read(id(this), |creature| creature.name.clone()))
    });
    methods.add_method("getTypeName", move |_, this, ()| {
        let id = id(this);
        Ok(with_world(|world| {
            if let Some(monster) = world.monsters.get(&id) {
                return Some(monster.type_name.clone());
            }
            if let Some(npc) = world.npcs.get(&id) {
                return Some(npc.type_name.clone());
            }
            world.creatures.get(&id).map(|creature| creature.name.clone())
        })
        .flatten())
    });
    methods.add_method("isRemoved", move |_, this, ()| {
        Ok(with_world(|world| !world.creatures.contains_key(&id(this))).unwrap_or(true))
    });
    methods.add_method("isInGhostMode", move |_, this, ()| {
        let id = id(this);
        Ok(with_world(|world| {
            world.creatures.get(&id)?;
            Some(world.players.get(&id).is_some_and(|player| player.ghost_mode))
        })
        .flatten())
    });
    methods.add_method("isImmune", move |_, this, kind: LuaValue| {
        let kind = match &kind {
            LuaValue::Integer(kind) => Some(*kind as u8),
            LuaValue::Number(kind) => Some(*kind as u8),
            LuaValue::UserData(condition) => condition.call_method::<u8>("getType", ()).ok(),
            _ => None,
        };
        let Some(kind) = kind.and_then(LegacyConditionType::from_u8).and_then(ConditionType::from_legacy)
        else {
            return Ok(None);
        };
        let id = id(this);
        Ok(with_world(|world| {
            world.creatures.get(&id)?;
            Some(hit::is_immune_to_condition(world, id, kind))
        })
        .flatten())
    });

    // ── Events ──────────────────────────────────────────────────────
    methods.add_method("registerEvent", move |lua, this, name: String| {
        creature_events::register(lua, id(this), &name)
    });
    methods.add_method("unregisterEvent", move |lua, this, name: String| {
        creature_events::unregister(lua, id(this), &name)
    });
    methods.add_method("getEvents", move |lua, this, kind: u8| {
        if read(id(this), |_| ()).is_none() {
            return Ok(None);
        }
        let own = creature_events::registered_names(lua, id(this));
        let mut names: Vec<String> = creature_events::type_name(kind)
            .map(|kind| creature_events::names_of(lua, kind))
            .unwrap_or_default()
            .into_iter()
            .filter(|name| own.contains(name))
            .collect();
        names.sort_unstable();
        Ok(Some(names))
    });

    // ── Sight ───────────────────────────────────────────────────────
    methods.add_method("canSee", move |_, this, position: LuaValue| {
        let position = lua_value_to_pos(&position).unwrap_or_default();
        Ok(read(id(this), |creature| control::position_in_view(creature.position, position)))
    });
    methods.add_method("canSeeCreature", move |_, this, other: LuaValue| {
        let (id, other) = (id(this), creature_id_of(&other));
        Ok(with_world(|world| {
            world.creatures.get(&id)?;
            Some(other.is_some_and(|other| control::can_see_creature(world, id, other)))
        })
        .flatten())
    });

    // ── Place ───────────────────────────────────────────────────────
    methods.add_method("getPosition", move |lua, this, ()| {
        match read(id(this), |creature| creature.position) {
            Some(position) => position_to_lua(lua, position),
            None => Ok(LuaNil),
        }
    });
    // A creature is always in a tile, which is its parent as well.
    for name in ["getTile", "getParent"] {
        methods.add_method(name, move |_, this, ()| {
            Ok(read(id(this), |creature| {
                let at = creature.position;
                LuaTileRef { x: at.x, y: at.y, z: at.z }
            }))
        });
    }
    methods.add_method("getZoneType", move |_, this, ()| {
        let id = id(this);
        Ok(with_world(|world| {
            let position = world.creatures.get(&id)?.position;
            world.map.read().get_tile(&position).map(|tile| tile.get_zone_type() as u8)
        })
        .flatten())
    });
    methods.add_method("getZones", move |_, this, ()| {
        let id = id(this);
        let names = with_world(|world| {
            world.creatures.get(&id).map(|creature| zones_at(world, creature.position))
        })
        .flatten();
        Ok(names.map(|names| {
            let zone = |name| LuaZone { name };
            names.into_iter().map(zone).collect::<Vec<LuaZone>>()
        }))
    });
    methods.add_method("getDirection", move |_, this, ()| {
        Ok(read(id(this), |creature| creature.direction as u8))
    });
    methods.add_method("setDirection", move |_, this, direction: u8| {
        let Some(direction) = Direction::from_u8(direction) else {
            return Ok(Some(false));
        };
        let id = id(this);
        Ok(act(id, |world| world.turn_creature_for_spectators(id, direction)))
    });
    methods.add_method("teleportTo", move |_, this, (to, pushed): (LuaValue, Option<bool>)| {
        let id = id(this);
        let Some(to) = lua_value_to_pos(&to) else {
            return Ok(false);
        };
        let moved = act(id, |world| control::teleport(world, id, to, pushed.unwrap_or(false)));
        if moved.is_none() {
            tracing::error!("creature:teleportTo: Creature not found");
        }
        Ok(moved.unwrap_or(false))
    });
    methods.add_method("move", move |_, this, (to, flags): (LuaValue, Option<u32>)| {
        Ok(step(id(this), &to, flags))
    });
    methods.add_method("getPathTo", move |lua, this, args: PathArgs| path_to(lua, id(this), args));
    methods.add_method("isMoveLocked", move |_, this, ()| {
        Ok(read(id(this), |creature| creature.move_locked))
    });
    methods.add_method("setMoveLocked", move |_, this, locked: bool| {
        Ok(write(id(this), |creature| creature.move_locked = locked))
    });
    methods.add_method("isDirectionLocked", move |_, this, ()| {
        Ok(read(id(this), |creature| creature.direction_locked))
    });
    methods.add_method("setDirectionLocked", move |_, this, locked: bool| {
        Ok(write(id(this), |creature| creature.direction_locked = locked))
    });
    methods.add_method("remove", move |lua, this, _forced: Option<bool>| Ok(remove(lua, id(this))));

    // ── Speed ───────────────────────────────────────────────────────
    methods.add_method("getSpeed", move |_, this, ()| {
        Ok(read(id(this), |creature| creature.speed))
    });
    methods.add_method("getBaseSpeed", move |_, this, ()| {
        Ok(read(id(this), |creature| creature.base_speed))
    });
    methods.add_method("setSpeed", move |_, this, speed: i32| {
        let id = id(this);
        let done = act(id, |world| {
            if let Some(creature) = world.creatures.get_mut(&id) {
                creature.base_speed = speed.clamp(0, i32::from(u16::MAX)) as u16;
            }
            world.refresh_creature_speed(id);
        });
        Ok(done.is_some())
    });
    methods.add_method("changeSpeed", move |_, this, delta: i32| {
        let id = id(this);
        let done = act(id, |world| {
            if let Some(creature) = world.creatures.get_mut(&id) {
                creature.speed_change = creature.speed_change.saturating_add(delta);
            }
            world.refresh_creature_speed(id);
        });
        Ok(done.is_some())
    });

    // ── Health ──────────────────────────────────────────────────────
    methods.add_method("getHealth", move |_, this, ()| {
        Ok(read(id(this), |creature| creature.health))
    });
    methods.add_method("getMaxHealth", move |_, this, ()| {
        Ok(read(id(this), |creature| creature.health_max))
    });
    methods.add_method("setHealth", move |_, this, health: i32| {
        let id = id(this);
        Ok(act(id, |world| set_health(world, id, health)).map(|()| true))
    });
    methods.add_method("setMaxHealth", move |_, this, most: i32| {
        let id = id(this);
        Ok(act(id, |world| set_max_health(world, id, most)).map(|()| true))
    });
    methods.add_method("addHealth", move |lua, this, (change, kind): (i32, Option<u8>)| {
        Ok(add_health(lua, id(this), change, kind))
    });
    methods.add_method("isHealthHidden", move |_, this, ()| {
        Ok(read(id(this), |creature| creature.health_hidden))
    });
    methods.add_method("setHiddenHealth", move |_, this, hidden: bool| {
        let id = id(this);
        let changed = write(id, |creature| creature.health_hidden = hidden);
        with_world(|world| hit::show_health(world, id));
        Ok(changed)
    });
    methods.add_method("getDamageMap", move |lua, this, ()| {
        let Some(damage) = read(id(this), |creature| creature.damage_map.clone()) else {
            return Ok(None);
        };
        let table = lua.create_table()?;
        for (attacker, (total, ticks)) in damage {
            let entry = lua.create_table()?;
            entry.set("total", total)?;
            entry.set("ticks", ticks)?;
            table.set(attacker, entry)?;
        }
        Ok(Some(table))
    });
    methods.add_method("setSkillLoss", move |_, this, loses: bool| {
        Ok(write(id(this), |creature| creature.skill_loss = loses))
    });
    methods.add_method("setDropLoot", move |_, this, drops: bool| {
        Ok(write(id(this), |creature| creature.drop_loot = drops))
    });

    // ── Target and master ───────────────────────────────────────────
    methods.add_method("getTarget", move |lua, this, ()| {
        Ok(creature_value(lua, read(id(this), |creature| creature.attack_target).flatten()))
    });
    methods.add_method("setTarget", move |_, this, target: LuaValue| {
        let id = id(this);
        Ok(act(id, |world| control::set_target(world, id, creature_id_of(&target))))
    });
    methods.add_method("getFollowCreature", move |lua, this, ()| {
        Ok(creature_value(lua, read(id(this), |creature| creature.follow_target).flatten()))
    });
    methods.add_method("setFollowCreature", move |_, this, target: LuaValue| {
        let id = id(this);
        Ok(act(id, |world| control::set_follow(world, id, creature_id_of(&target))))
    });
    methods.add_method("getMaster", move |lua, this, ()| {
        Ok(creature_value(lua, read(id(this), |creature| creature.master).flatten()))
    });
    methods.add_method("setMaster", move |_, this, master: LuaValue| {
        let id = id(this);
        Ok(act(id, |world| {
            let master = creature_id_of(&master).filter(|id| world.creatures.contains_key(id));
            let changed = control::set_master(world, id, master);
            control::reload(world, id);
            changed
        }))
    });
    methods.add_method("hasBeenSummoned", move |_, this, ()| {
        Ok(read(id(this), |creature| creature.summoned || creature.master.is_some()))
    });
    methods.add_method("getSummons", move |lua, this, ()| {
        let summons = read(id(this), |creature| creature.summons.clone());
        Ok(summons.map(|summons| {
            let refs = summons.into_iter().map(|summon| creature_value(lua, Some(summon)));
            refs.filter(|summon| !summon.is_nil()).collect::<Vec<LuaValue>>()
        }))
    });

    // ── Looks ───────────────────────────────────────────────────────
    methods.add_method("getOutfit", move |lua, this, ()| {
        read(id(this), |creature| creature.outfit).map(|outfit| outfit_table(lua, &outfit)).transpose()
    });
    methods.add_method("getDescription", move |_, this, distance: Option<i32>| {
        Ok(act(id(this), |world| world.describe_creature(id(this), distance.unwrap_or(0))))
    });
    methods.add_method("setOutfit", move |_, this, outfit: LuaTable| {
        let (id, outfit) = (id(this), parse_outfit(&outfit));
        Ok(act(id, |world| set_outfit(world, id, outfit)).map(|()| true))
    });
    methods.add_method("getLight", move |_, this, ()| {
        let light = read(id(this), |creature| creature.light);
        Ok((light.map(|light| light.level), light.map(|light| light.color)))
    });
    methods.add_method("setLight", move |_, this, (color, level): (u8, u8)| {
        let changed = write(id(this), |creature| creature.light = LightInfo { level, color });
        with_world(|world| show_light(world, id(this)));
        Ok(changed)
    });
    methods.add_method("getSkull", move |_, this, ()| {
        Ok(read(id(this), |creature| creature.skull as u8))
    });
    methods.add_method("setSkull", move |_, this, skull: u8| {
        let id = id(this);
        Ok(act(id, |world| set_skull(world, id, Skull::from_u8(skull))).map(|()| true))
    });
    methods.add_method("reload", move |_, this, ()| {
        let id = id(this);
        Ok(act(id, |world| control::reload(world, id)).map(|()| true))
    });

    // ── Icons ───────────────────────────────────────────────────────
    methods.add_method("setIcon", move |_, this, args: mlua::Variadic<LuaValue>| {
        let here = read(id(this), |_| ()).is_some();
        apply_creature_set_icon(id(this), &args);
        Ok(here)
    });
    methods.add_method("getIcon", move |lua, this, key: String| {
        let icon = read(id(this), |creature| creature.icon_keys.get(&key).copied()).flatten();
        icon.map(|icon| icon_table(lua, icon)).transpose()
    });
    methods.add_method("getIcons", move |lua, this, ()| {
        let table = lua.create_table()?;
        let icons = read(id(this), |creature| creature.icons.clone()).unwrap_or_default();
        for icon in icons {
            table.raw_set(icon.1, icon_table(lua, icon)?)?;
        }
        Ok(table)
    });
    methods.add_method("removeIcon", move |_, this, key: String| {
        apply_creature_remove_icon(id(this), &key);
        Ok(read(id(this), |_| ()).is_some())
    });
    methods.add_method("clearIcons", move |_, this, ()| {
        let id = id(this);
        let changed = write(id, |creature| {
            creature.icon_keys.clear();
            creature.icons.clear();
        });
        if let Some(position) = read(id, |creature| creature.position) {
            broadcast_creature_icon(id, position);
        }
        Ok(changed.is_some())
    });

    // ── Effects of OTClient ─────────────────────────────────────────
    methods.add_method("attachEffectById", move |_, this, (effect, temporary): (u16, Option<bool>)| {
        let id = id(this);
        act(id, |world| control::attach_effect(world, id, effect, temporary.unwrap_or(false)));
        Ok(())
    });
    methods.add_method("detachEffectById", move |_, this, effect: u16| {
        let id = id(this);
        act(id, |world| control::detach_effect(world, id, effect));
        Ok(())
    });
    methods.add_method("getAttachedEffects", move |_, this, ()| {
        Ok(read(id(this), |creature| creature.attached_effects.clone()))
    });
    methods.add_method("getShader", move |_, this, ()| {
        Ok(read(id(this), |creature| creature.shader.clone()))
    });
    methods.add_method("setShader", move |_, this, shader: String| {
        let id = id(this);
        Ok(act(id, |world| control::set_shader(world, id, &shader)).map(|()| true))
    });

    methods.add_method("say", move |_, this, args: SayArgs| Ok(say(id(this), args)));
}

/// What the class does not have in Rust: `uid`, then what the datapack defined
/// for the class and for `Creature`, then nil.
pub(crate) fn inherited(lua: &Lua, class: &str, id: CreatureId, key: &str) -> LuaResult<LuaValue> {
    if key == "uid" {
        return Ok(LuaValue::Integer(i64::from(id)));
    }
    for class in [class, "Creature"] {
        if let Ok(methods) = lua.globals().get::<LuaTable>(class) {
            let value = methods.raw_get::<LuaValue>(key)?;
            if !value.is_nil() {
                return Ok(value);
            }
        }
    }
    tracing::warn!("{class}.{key} does not exist");
    Ok(LuaNil)
}
