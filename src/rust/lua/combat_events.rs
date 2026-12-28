//! Scripts that watch or change a hit.
//!
//! Three kinds, as in C++: the creature events a creature registers
//! (`onHealthChange`, `onManaChange`, `onPrepareDeath`), the class events of
//! `data/events` (`Player:onCombat`, `Creature:onDrainHealth`) and the
//! `EventCallback`s. Values reach Lua with the C++ sign: negative is damage.

use mlua::prelude::*;
use mlua::MultiValue;

use crate::enums::combat::{CombatOrigin, CombatType};
use crate::game::game::GameWorld;
use crate::game::hit::{Hit, NOBODY};
use crate::lua::creature_events::Own;
use crate::lua::event_dispatch::{make_creature_ref_pub, make_player_ref_pub};
use crate::utils::definitions::{CreatureId, Position};

/// Functions registered for an `EventCallback` name.
fn callbacks(lua: &Lua, name: &str) -> Vec<LuaFunction> {
    let bucket = lua
        .named_registry_value::<LuaTable>("__event_callbacks_by_name")
        .and_then(|by_name| by_name.get::<Option<LuaTable>>(name));
    // Copied before any call: a handler may register another one.
    match bucket {
        Ok(Some(bucket)) => bucket
            .pairs::<LuaInteger, LuaTable>()
            .filter_map(Result::ok)
            .filter_map(|(_, event)| {
                event.get::<LuaFunction>(name).or_else(|_| event.get("_handler")).ok()
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// Function of a class event enabled in `data/events/events.xml`.
fn class_event(lua: &Lua, name: &str) -> Option<LuaFunction> {
    crate::lua::events_xml::event(lua, name)
}

/// Handlers of a creature event type that the creature itself registered.
fn registered(world: &GameWorld, lua: &Lua, id: CreatureId, event_type: &str) -> Vec<LuaFunction> {
    let bucket = lua
        .named_registry_value::<LuaTable>("__creature_events_by_type")
        .and_then(|by_type| by_type.get::<Option<LuaTable>>(event_type));
    let Ok(Some(bucket)) = bucket else {
        return Vec::new();
    };
    let own = Own::of(lua, id);
    let has = |name: &str| own.has(world, id, name);
    bucket
        .pairs::<LuaInteger, LuaTable>()
        .filter_map(Result::ok)
        .filter(|(_, event)| event.get::<String>("_name").is_ok_and(|name| has(&name)))
        .filter_map(|(_, event)| event.get::<LuaFunction>("_handler").ok())
        .collect()
}

fn call(function: &LuaFunction, name: &str, args: Vec<LuaValue>) -> Option<MultiValue> {
    match function.call::<MultiValue>(MultiValue::from_vec(args)) {
        Ok(values) => Some(values),
        Err(e) => {
            tracing::error!("{name} Lua error: {e:?}");
            None
        }
    }
}

fn creature(lua: &Lua, id: CreatureId) -> LuaValue {
    if id == NOBODY {
        LuaNil
    } else {
        make_creature_ref_pub(lua, id)
    }
}

fn number(value: Option<&LuaValue>) -> Option<i64> {
    match value? {
        LuaValue::Integer(value) => Some(*value),
        LuaValue::Number(value) => Some(*value as i64),
        _ => None,
    }
}

fn combat_type(value: Option<&LuaValue>) -> Option<CombatType> {
    CombatType::from_u8(u8::try_from(number(value)?).ok()?)
}

fn clamp(value: i64) -> i32 {
    value.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

/// C++ `pushCombatDamage`: both values, their types and the origin.
fn damage_values(hit: &Hit) -> [LuaValue; 5] {
    let sign = if hit.primary_type == CombatType::Healing { 1 } else { -1 };
    [
        LuaValue::Integer(i64::from(hit.primary * sign)),
        LuaValue::Integer(hit.primary_type as i64),
        LuaValue::Integer(i64::from(hit.secondary * sign)),
        LuaValue::Integer(hit.secondary_type as i64),
        LuaValue::Integer(hit.origin as i64),
    ]
}

/// Read back the four values a damage handler returns. A handler that returns
/// nothing only wanted to watch.
fn read_damage(hit: &mut Hit, values: &MultiValue) {
    let Some(primary) = number(values.front()) else {
        return;
    };
    hit.primary = clamp(primary.abs());
    hit.primary_type = combat_type(values.get(1)).unwrap_or(hit.primary_type);
    hit.secondary = clamp(number(values.get(2)).unwrap_or(0).abs());
    hit.secondary_type = combat_type(values.get(3)).unwrap_or(hit.secondary_type);
}

/// Only knights keep the elemental share of a spell; the others do it all with
/// the main type.
fn merge_spell_elements(world: &GameWorld, attacker: CreatureId, hit: &mut Hit) {
    const KNIGHTS: [u8; 2] = [4, 8];
    let knight =
        world.players.get(&attacker).is_none_or(|player| KNIGHTS.contains(&(player.vocation as u8)));
    if hit.origin == CombatOrigin::Spell && !knight {
        hit.primary = hit.total();
        hit.secondary = 0;
        hit.secondary_type = CombatType::None;
    }
}

/// `creatureOnCombat(attacker, target, damage...)`, before anything else.
pub fn on_combat(world: &GameWorld, attacker: CreatureId, target: CreatureId, hit: &mut Hit) {
    const NAME: &str = "creatureOnCombat";
    let Some(lua) = world.lua.as_ref().map(|lua| lua.0.clone()) else {
        return;
    };
    for function in callbacks(&lua, NAME) {
        let mut args = vec![creature(&lua, attacker), creature(&lua, target)];
        args.extend(damage_values(hit));
        if let Some(values) = call(&function, NAME, args) {
            read_damage(hit, &values);
            merge_spell_elements(world, attacker, hit);
        }
    }
}

/// `Player:onCombat(target, item, damage...)` and `playerOnCombat`.
pub fn on_player_combat(world: &GameWorld, attacker: CreatureId, target: CreatureId, hit: &mut Hit) {
    let Some(lua) = world.lua.as_ref().map(|lua| lua.0.clone()) else {
        return;
    };
    let mut handlers: Vec<(LuaFunction, &str)> =
        class_event(&lua, "Player:onCombat").map(|event| (event, "Player:onCombat")).into_iter().collect();
    let from_events = handlers.len();
    handlers.extend(callbacks(&lua, "playerOnCombat").into_iter().map(|f| (f, "playerOnCombat")));
    if handlers.is_empty() {
        return;
    }
    let weapon = world.players.get(&attacker).and_then(|player| player.get_weapon());
    let position = world.creatures.get(&attacker).map(|creature| creature.position);
    let item = match (weapon, position) {
        (Some(item), Some(at)) => crate::lua::event_dispatch::make_item_ref_pub(
            &lua,
            item.type_id,
            (at.x, at.y, at.z),
        ),
        _ => LuaNil,
    };
    for (index, (function, name)) in handlers.into_iter().enumerate() {
        let mut args =
            vec![make_player_ref_pub(&lua, attacker), creature(&lua, target), item.clone()];
        args.extend(damage_values(hit));
        if let Some(values) = call(&function, name, args) {
            read_damage(hit, &values);
            if index >= from_events {
                merge_spell_elements(world, attacker, hit);
            }
        }
    }
}

/// `monsterType.onPlayerAttack(monster, player)`.
pub fn on_monster_attacked(world: &GameWorld, target: CreatureId, attacker: CreatureId) {
    if let Some(lua) = &world.lua {
        crate::lua::monster_events::attacked(lua, target, attacker);
    }
}

/// `onHealthChange`: returns whether some script saw the hit, which then has no
/// origin so that no script sees it twice.
pub fn on_health_change(
    world: &GameWorld,
    target: CreatureId,
    attacker: CreatureId,
    hit: &mut Hit,
) -> bool {
    watch_change(world, "healthchange", target, attacker, hit)
}

/// `onManaChange`, called for the mana lost to a hit.
pub fn on_mana_change(
    world: &GameWorld,
    target: CreatureId,
    attacker: CreatureId,
    hit: &mut Hit,
) -> bool {
    watch_change(world, "manachange", target, attacker, hit)
}

fn watch_change(
    world: &GameWorld,
    event_type: &str,
    target: CreatureId,
    attacker: CreatureId,
    hit: &mut Hit,
) -> bool {
    let Some(lua) = world.lua.as_ref().map(|lua| lua.0.clone()) else {
        return false;
    };
    let handlers = registered(world, &lua, target, event_type);
    for function in &handlers {
        let mut args = vec![creature(&lua, target), creature(&lua, attacker)];
        args.extend(damage_values(hit));
        match call(function, event_type, args) {
            Some(values) if number(values.front()).is_some() => read_damage(hit, &values),
            // C++ reads the missing values as zero, which cancels the change.
            Some(_) => {
                hit.primary = 0;
                hit.secondary = 0;
            }
            None => {}
        }
    }
    !handlers.is_empty()
}

/// `Creature:onDrainHealth(attacker, type, damage, type, damage, colors)` and
/// `creatureOnDrainHealth`. The colours are sent but not read back.
pub fn on_drain_health(world: &GameWorld, target: CreatureId, attacker: CreatureId, hit: &mut Hit) {
    // Not for a `creature:addHealth`, which holds the world and has no attacker.
    let can_run = crate::lua::world_bridge::scripts_can_run();
    let Some(lua) = world.lua.as_ref().filter(|_| can_run).map(|lua| lua.0.clone()) else {
        return;
    };
    let mut handlers: Vec<LuaFunction> =
        class_event(&lua, "Creature:onDrainHealth").into_iter().collect();
    handlers.extend(callbacks(&lua, "creatureOnDrainHealth"));
    for function in handlers {
        let color = |kind| i64::from(crate::game::hit::type_info(world, target, kind).0);
        let args = vec![
            creature(&lua, target),
            creature(&lua, attacker),
            LuaValue::Integer(hit.primary_type as i64),
            LuaValue::Integer(i64::from(hit.primary)),
            LuaValue::Integer(hit.secondary_type as i64),
            LuaValue::Integer(i64::from(hit.secondary)),
            LuaValue::Integer(color(hit.primary_type)),
            LuaValue::Integer(color(hit.secondary_type)),
        ];
        let Some(values) = call(&function, "onDrainHealth", args) else {
            continue;
        };
        if let (Some(primary), Some(secondary)) = (number(values.get(1)), number(values.get(3))) {
            hit.primary_type = combat_type(values.front()).unwrap_or(hit.primary_type);
            hit.primary = clamp(primary).max(0);
            hit.secondary_type = combat_type(values.get(2)).unwrap_or(hit.secondary_type);
            hit.secondary = clamp(secondary).max(0);
        }
    }
}

/// `Creature:onTargetCombat(target)` and `creatureOnTargetCombat`. An answer
/// other than `RETURNVALUE_NOERROR` refuses the hit.
pub fn on_target_combat(world: &GameWorld, attacker: CreatureId, target: CreatureId) -> bool {
    let Some(lua) = world.lua.as_ref().map(|lua| lua.0.clone()) else {
        return true;
    };
    let args = [creature(&lua, attacker), creature(&lua, target)];
    allowed(&lua, "Creature:onTargetCombat", "creatureOnTargetCombat", &args)
}

/// `Creature:onAreaCombat(tile, aggressive)` and `creatureOnAreaCombat`.
pub fn on_area_combat(
    world: &GameWorld,
    caster: CreatureId,
    position: Position,
    aggressive: bool,
) -> bool {
    let Some(lua) = world.lua.as_ref().map(|lua| lua.0.clone()) else {
        return true;
    };
    let tile = lua
        .create_userdata(crate::lua::refs::LuaTileRef {
            x: position.x,
            y: position.y,
            z: position.z,
        })
        .map_or(LuaNil, LuaValue::UserData);
    let args = [creature(&lua, caster), tile, LuaValue::Boolean(aggressive)];
    allowed(&lua, "Creature:onAreaCombat", "creatureOnAreaCombat", &args)
}

fn allowed(lua: &Lua, class_name: &str, callback_name: &str, args: &[LuaValue]) -> bool {
    let mut handlers: Vec<LuaFunction> = class_event(lua, class_name).into_iter().collect();
    handlers.extend(callbacks(lua, callback_name));
    handlers.iter().all(|function| {
        // C++ takes a script error as "not possible".
        call(function, callback_name, args.to_vec()).is_some_and(|values| match values.front() {
            Some(LuaValue::Boolean(answer)) => *answer,
            other => number(other).unwrap_or(0) == 0,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::creature::Creature;
    use crate::enums::creature::CreatureType;

    const TARGET: CreatureId = 7;

    fn world_with(event_type: &str, registered: bool, handler: &str) -> GameWorld {
        let lua = Lua::new();
        let event = lua.create_table().expect("table");
        event.set("_name", "Watcher").expect("name");
        let function: LuaFunction = lua.load(handler).eval().expect("handler");
        event.set("_handler", function).expect("handler");
        let list = lua.create_table().expect("table");
        list.push(event).expect("push");
        let by_type = lua.create_table().expect("table");
        by_type.set(event_type, list).expect("set");
        lua.set_named_registry_value("__creature_events_by_type", by_type).expect("registry");
        let all = lua.create_table().expect("table");
        if registered {
            let own = lua.create_table().expect("table");
            own.set("Watcher", true).expect("set");
            all.raw_set(TARGET.to_string(), own).expect("set");
        }
        lua.set_named_registry_value("__registered_events_by_creature", all).expect("registry");

        let mut world = GameWorld::default();
        world.lua = Some(crate::game::game::SendLua(lua));
        world.creatures.insert(TARGET, Creature::new(TARGET, "T".into(), CreatureType::Monster));
        world
    }

    fn physical(value: i32) -> Hit {
        Hit::new(CombatType::PhysicalDamage, value, CombatOrigin::Melee)
    }

    #[test]
    fn health_change_sees_negative_damage_and_changes_it() {
        let world = world_with(
            "healthchange",
            true,
            "return function(c, a, p, pt, s, st, o) assert(p == -100 and o == 3) return p / 2, 3, -7, 9 end",
        );
        let mut hit = physical(100);
        assert!(on_health_change(&world, TARGET, NOBODY, &mut hit));
        assert_eq!((hit.primary, hit.primary_type), (50, CombatType::FireDamage));
        assert_eq!((hit.secondary, hit.secondary_type), (7, CombatType::IceDamage));
    }

    #[test]
    fn only_registered_creatures_are_watched() {
        let world = world_with("healthchange", false, "return function() return 0, 0, 0, 0 end");
        let mut hit = physical(100);
        assert!(!on_health_change(&world, TARGET, NOBODY, &mut hit));
        assert_eq!(hit.primary, 100);
    }
}
