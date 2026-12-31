//! Scripts of the tiles: stepping on them, leaving them, putting items there
//! and taking them away.
//!
//! C++ side: `MoveEvents::onCreatureMove` and `MoveEvents::onItemMove`
//! (`lua/creature/movement.cpp`). Steps wait in `GameWorld::steps` until the
//! server is between two things it does, so a script always finds the world free.

use mlua::prelude::*;

use crate::game::condition_system::{self, ConditionType};
use crate::game::equipment::Worn;
use crate::game::game::GameWorld;
use crate::game::hit::show_effect;
use crate::game::movement::MESSAGE_FAILURE;
use crate::items::item::Item;
use crate::items::item_type::get_item_type;
use crate::lua::event_index::{self, Ids};
use crate::lua::functions::item_ref;
use crate::lua::functions::position_functions::make_position_table;
use crate::lua::world_bridge::scripts_can_run;
use crate::utils::definitions::{CreatureId, Position};

const TELEPORT_EFFECT: u16 = 11;
const CONTACT_ADMINISTRATOR: &str = "There was a problem requesting your teleport. Please contact the administrator.";

/// A creature went from one tile to another. Who enters the world does it from
/// where it stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Step {
    pub id: CreatureId,
    pub from: Position,
    pub to: Position,
}

/// Scripts about something a script did itself. They wait until it lets the
/// world go: inside of it they would find nothing.
pub(crate) enum LateScript {
    Worn { id: CreatureId, changed: Vec<usize>, before: Worn, now: Worn },
    ItemAdded { position: Position, item_id: u16 },
    /// First round of a condition that hurts.
    ConditionHit { owner: CreatureId, id: CreatureId, kind: ConditionType, value: i32, field: bool },
    /// A creature that came to be there: the scripts of the zones.
    Entered { id: CreatureId, position: Position },
}

fn run_late_scripts(world: &mut GameWorld) {
    for script in std::mem::take(&mut world.late_scripts) {
        match script {
            LateScript::Worn { id, changed, before, now } => world.wear_scripts(id, changed, &before, &now),
            LateScript::Entered { id, position } => {
                if world.creatures.contains_key(&id) {
                    world.dispatch_zone_enter_only(id, &position);
                }
            }
            LateScript::ConditionHit { owner, id, kind, value, field } => {
                let alive = world.creatures.get(&id).is_some_and(|creature| creature.health > 0);
                if alive && !crate::game::hit::condition_damage(world, owner, id, kind, value, field) {
                    condition_system::remove_where(world, id, |condition| condition.condition_type == kind);
                }
            }
            LateScript::ItemAdded { position, item_id } => {
                let index = {
                    let map = world.map.read();
                    let items = map.get_tile(&position).map_or(&[][..], |tile| &tile.items);
                    items.iter().position(|item| item.type_id == item_id)
                };
                if let Some(index) = index {
                    item_added(world, position, index);
                }
            }
        }
    }
}

/// Run the scripts of the steps since the last time.
pub fn process(world: &mut GameWorld) {
    crate::game::offline_players::forget(world);
    /// Teleports of scripts are steps too: two that lead to each other stop here.
    const MAX_ROUNDS: usize = 16;
    for _ in 0..MAX_ROUNDS {
        run_late_scripts(world);
        if world.steps.is_empty() {
            return;
        }
        let steps = std::mem::take(&mut world.steps);
        for step in steps.iter().filter(|step| step.from != step.to) {
            crate::game::summons::follow(world, *step);
        }
        let Some(lua) = world.lua.as_ref().map(|lua| lua.0.clone()) else { return };
        for step in steps {
            if step.from != step.to {
                walk_over(world, &lua, "stepout", step, step.from);
            }
            walk_over(world, &lua, "stepin", step, step.to);
        }
        crate::game::cast::process_script_casts(world);
    }
    tracing::error!("step scripts keep moving creatures: the rest waits for the next tick");
}

/// Ids of a thing on a tile: 0 is the ground, the others are its items.
fn ids_at(world: &GameWorld, position: Position, thing: usize) -> Option<Ids> {
    let map = world.map.read();
    let tile = map.get_tile(&position)?;
    match thing.checked_sub(1) {
        None => {
            let (action, unique) = map.floor_ids(&position);
            Some(Ids { item: tile.ground.unwrap_or(0) as u16, action, unique })
        }
        Some(index) => tile.items.get(index).map(|item| Ids {
            item: item.type_id,
            action: item.action_id,
            unique: item.unique_id,
        }),
    }
}

fn things_on(world: &GameWorld, position: Position) -> usize {
    world.map.read().get_tile(&position).map_or(0, |tile| tile.items.len() + 1)
}

fn push_thing(lua: &Lua, position: Position, thing: usize) -> LuaResult<LuaValue> {
    match thing.checked_sub(1) {
        None => item_ref::push_floor(lua, position),
        Some(index) => item_ref::push_ground(lua, position, index),
    }
}

/// What C++ `Lua::pushThing` gives for nothing.
fn push_nothing(lua: &Lua) -> LuaResult<LuaValue> {
    let table = lua.create_table()?;
    for name in ["uid", "itemid", "actionid", "type"] {
        table.raw_set(name, 0)?;
    }
    Ok(LuaValue::Table(table))
}

/// Call the handler of an event. A script that fails counts as one that refused.
fn call(event: &LuaTable, args: LuaResult<impl IntoLuaMulti>) -> bool {
    let result = args.and_then(|args| {
        event.raw_get::<Option<LuaFunction>>("_handler")?.map_or(Ok(true), |handler| handler.call(args))
    });
    result.unwrap_or_else(|error| {
        tracing::error!("Move event of {}: {error:?}", event_index::script_of(event));
        false
    })
}

fn walk_over(world: &mut GameWorld, lua: &Lua, moment: &str, step: Step, on: Position) {
    if !world.creatures.contains_key(&step.id) {
        return;
    }
    let fire = |event: &LuaTable, thing: LuaResult<LuaValue>| {
        call(event, (|| {
            let creature = crate::lua::creature_events::creature_value(lua, Some(step.id));
            let from = make_position_table(lua, step.from)?;
            Ok((creature, thing?, make_position_table(lua, on)?, from))
        })())
    };
    if let Some(event) = event_index::find_at(lua, moment, on) {
        fire(&event, push_nothing(lua));
    }
    for thing in 0..things_on(world, on) {
        let Some(ids) = ids_at(world, on, thing) else { return };
        let Some(event) = event_index::find(lua, moment, ids) else { continue };
        if step.from == step.to {
            // Also when entering the world: nobody leaves it by the tile he is on.
            send_home(world, step.id, ids.item);
            return;
        }
        if !fire(&event, push_thing(lua, on, thing)) {
            return;
        }
    }
}

/// A teleport that would keep the player where he is.
fn send_home(world: &mut GameWorld, id: CreatureId, item_id: u16) {
    let Some(town) = world.players.get(&id).map(|player| player.town_id) else { return };
    if !get_item_type(item_id).is_some_and(|kind| kind.flags.teleport) {
        return;
    }
    let temple = world.temple_position(town);
    tracing::warn!("player {id} stands on a teleport that leads to itself");
    world.teleport_player(id, temple);
    show_effect(world, temple, TELEPORT_EFFECT);
    world.send_text_message(id, MESSAGE_FAILURE, CONTACT_ADMINISTRATOR);
}

/// An item was put on a tile: the other things there may have a script for it.
pub fn item_added(world: &mut GameWorld, position: Position, index: usize) {
    if !scripts_can_run() {
        if let Some(ids) = ids_at(world, position, index + 1) {
            world.late_scripts.push(LateScript::ItemAdded { position, item_id: ids.item });
        }
        return;
    }
    let Some(lua) = world.lua.as_ref().map(|lua| lua.0.clone()) else { return };
    for thing in 0..things_on(world, position) {
        let Some(ids) = ids_at(world, position, thing) else { return };
        let Some(event) = event_index::find(&lua, "additem", ids) else { continue };
        let done = call(&event, (|| {
            let moved = item_ref::push_ground(&lua, position, index)?;
            Ok((moved, push_thing(&lua, position, thing)?, make_position_table(&lua, position)?))
        })());
        if !done {
            return;
        }
    }
}

/// An item was taken from a tile.
pub fn item_removed(world: &GameWorld, position: Position, item: &Item) {
    let Some(lua) = world.lua.as_ref().map(|lua| lua.0.clone()) else { return };
    let ids = Ids { item: item.type_id, action: item.action_id, unique: item.unique_id };
    if let Some(event) = event_index::find(&lua, "removeitem", ids) {
        call(&event, (|| {
            let item = item_ref::push_loose(&lua, item.clone())?;
            Ok((item, make_position_table(&lua, position)?))
        })());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::{player::Player, Creature};
    use crate::enums::creature::CreatureType;
    use crate::game::game::SendLua;
    use crate::items::item_type::{use_item_types, ItemType};
    use crate::lua::world_bridge::{clear_world, set_world};
    use crate::world::tile::{Tile, TileItem};

    const ID: CreatureId = 0x1000_0001;
    const GRASS: u16 = 100;
    const TILE: u16 = 200;
    const COIN: u16 = 300;

    const START: Position = Position { x: 100, y: 100, z: 7 };
    const NEXT: Position = Position { x: 101, y: 100, z: 7 };
    const FAR: Position = Position { x: 110, y: 100, z: 7 };

    /// Runs `script`, puts a player on `START` and forgets that he came in.
    fn scene(script: &str) -> (Box<GameWorld>, Lua) {
        use_item_types([GRASS, TILE, COIN].map(ItemType::new));
        let lua = crate::lua::environment::create_lua_state().unwrap();
        lua.load("log = {}").exec().unwrap();
        lua.load(script).exec().unwrap();
        let mut world = Box::new(GameWorld::default());
        for position in [START, NEXT, FAR] {
            let mut tile = Tile::new(position);
            tile.ground = Some(GRASS.into());
            world.map.write().set_tile(tile);
        }
        let mut item = TileItem::new(TILE);
        item.action_id = 5000;
        world.map.write().get_tile_mut(&NEXT).unwrap().items.push(item);
        world.players.insert(ID, Player::new(ID, 1));
        let mut creature = Creature::new(ID, "Walker".into(), CreatureType::Player);
        creature.position = START;
        world.add_creature(creature);
        world.steps.clear();
        world.lua = Some(SendLua(lua.clone()));
        set_world(&mut world);
        (world, lua)
    }

    fn walk(world: &mut GameWorld, from: Position, to: Position) {
        world.creatures.get_mut(&ID).unwrap().position = to;
        world.position_move_pub(ID, &from, &to);
        process(world);
    }

    fn log(lua: &Lua) -> String {
        lua.load("return table.concat(log, ' ')").eval().unwrap()
    }

    #[test]
    fn position_ground_and_items_answer_a_step_in_this_order() {
        let (mut world, lua) = scene(
            r#"
            local spot = MoveEvent()
            spot:onStepIn(function(creature, item, position, from)
                log[#log + 1] = "spot" .. item.itemid .. ":" .. from.x .. ">" .. position.x
                return true
            end)
            spot:position({ x = 101, y = 100, z = 7 })
            spot:register()
            local grass = MoveEvent()
            grass:onStepIn(function(_, item) log[#log + 1] = "grass" .. item:getId() return true end)
            grass:id(100)
            grass:register()
            local action = MoveEvent()
            action:onStepIn(function(creature, item)
                log[#log + 1] = "aid" .. item.actionid .. creature:getName()
                return true
            end)
            action:aid(5000)
            action:register()
            local out = MoveEvent()
            out:onStepOut(function(_, item, position) log[#log + 1] = "out" .. position.x return true end)
            out:aid(5000)
            out:register()
            "#,
        );
        walk(&mut world, START, NEXT);
        assert_eq!(log(&lua), "spot0:100>101 grass100 aid5000Walker");
        walk(&mut world, NEXT, FAR);
        assert!(log(&lua).ends_with("out101 grass100"), "{}", log(&lua));
        clear_world();
    }

    #[test]
    fn a_script_that_refuses_ends_the_others_and_a_teleport_is_a_step_too() {
        let (mut world, lua) = scene(
            r#"
            local grass = MoveEvent()
            grass:onStepIn(function(creature, _, position)
                log[#log + 1] = "grass" .. position.x
                if position.x == 101 then
                    creature:teleportTo({ x = 110, y = 100, z = 7 })
                    return false
                end
                return true
            end)
            grass:id(100)
            grass:register()
            local action = MoveEvent()
            action:onStepIn(function() log[#log + 1] = "never" return true end)
            action:aid(5000)
            action:register()
            "#,
        );
        walk(&mut world, START, NEXT);
        assert_eq!(log(&lua), "grass101 grass110");
        assert_eq!(world.creatures[&ID].position, FAR);
        clear_world();
    }

    #[test]
    fn who_enters_the_world_only_wakes_the_scripts_of_the_position() {
        let (mut world, lua) = scene(
            r#"
            local grass = MoveEvent()
            grass:onStepIn(function() log[#log + 1] = "grass" return true end)
            grass:id(100)
            grass:register()
            local spot = MoveEvent()
            spot:onStepIn(function() log[#log + 1] = "spot" return true end)
            spot:position({ x = 100, y = 100, z = 7 })
            spot:register()
            "#,
        );
        world.steps.push(Step { id: ID, from: START, to: START });
        process(&mut world);
        assert_eq!(log(&lua), "spot");
        clear_world();
    }

    #[test]
    fn items_put_on_a_tile_and_taken_from_it() {
        let (mut world, lua) = scene(
            r#"
            local basin = MoveEvent()
            basin:onAddItem(function(moved, tileitem, position)
                log[#log + 1] = moved:getId() .. "on" .. tileitem:getId() .. "at" .. position.x
                return true
            end)
            basin:aid(5000)
            basin:register()
            local coin = MoveEvent()
            coin:onRemoveItem(function(item, position) log[#log + 1] = item:getId() .. "from" .. position.x return true end)
            coin:id(300)
            coin:register()
            "#,
        );
        world.put_on_floor(NEXT, vec![Item::from_type(COIN, 1)]);
        item_removed(&world, NEXT, &Item::from_type(COIN, 1));
        assert_eq!(log(&lua), "300on200at101 300from101");
        clear_world();
    }
}
