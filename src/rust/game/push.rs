//! Creatures dragged by a player to another tile. C++ `Game::playerMoveThing`
//! and `Game::playerMoveCreature`.

use crate::config::{get_boolean, get_unsigned};
use crate::creatures::monster::monster::get_monster_type;
use crate::game::condition_system::ms_to_ticks;
use crate::game::creature_control;
use crate::game::game::GameWorld;
use crate::game::npc_events::position_to_lua;
use crate::game::return_message::return_message;
use crate::game::use_target::walk_beside;
use crate::items::item_type::get_item_type;
use crate::lua::creature_events::creature_value;
use crate::lua::{event_dispatch, events_xml};
use crate::utils::definitions::{CreatureId, Position};
use crate::world::tile::{ReturnValue, Tile, ZoneType};

/// What the client sends as the item id of a creature.
pub const CREATURE_SPRITE: u16 = 99;
const MESSAGE_FAILURE: u8 = 21;
const FLAG_CANNOT_BE_PUSHED: u64 = 1 << 20;
const FLAG_CAN_PUSH_ALL: u64 = 1 << 22;
const FLAG_CAN_MOVE_FROM_FAR: u64 = 1 << 42;
const RETRY_MS: i32 = 600;
const NPC_TALK_RANGE: u32 = 4;

const NOT_POSSIBLE: u16 = 4;
const NOT_ENOUGH_ROOM: u16 = 5;
const NO_WAY: u16 = 9;
const OUT_OF_REACH: u16 = 10;
const NOT_MOVABLE: u16 = 12;

/// A push that waits for its time, or for the player to get there.
#[derive(Debug, Clone, Copy)]
pub struct Push {
    tick: u64,
    creature: CreatureId,
    /// Where the creature was when the player dragged it.
    from: Position,
    to: Position,
    walking: bool,
}

fn beside(a: Position, b: Position) -> bool {
    a.z == b.z && a.x.abs_diff(b.x) <= 1 && a.y.abs_diff(b.y) <= 1
}

fn ticks(ms: i32) -> u64 {
    u64::from(ms_to_ticks(ms)).max(1)
}

/// The player did something else: C++ `Player::cancelPush`.
pub fn cancel(world: &mut GameWorld, id: CreatureId) {
    world.pushes.remove(&id);
}

/// The player acted, which only cancels a push while they stand still
/// (C++ `Player::setNextActionTask`).
pub fn interrupt(world: &mut GameWorld, id: CreatureId) {
    if world.pushes.get(&id).is_some_and(|push| !push.walking) && !get_boolean("pushWhenAttacking") {
        world.pushes.remove(&id);
    }
}

/// A player dragged the creature on a tile.
pub fn drag(world: &mut GameWorld, id: CreatureId, from: Position, to: Position) {
    let there = world.map.read().get_tile(&from).map(|tile| tile.creatures.to_vec());
    let creature = there
        .into_iter()
        .flatten()
        .rev()
        .find(|other| creature_control::can_see_creature(world, id, *other));
    let Some(creature) = creature.filter(|_| world.map.read().get_tile(&to).is_some()) else {
        return refuse(world, id, NOT_POSSIBLE);
    };
    let Some(at) = world.creatures.get(&id).map(|player| player.position) else { return };
    let push = Push { tick: world.tick_count, creature, from, to, walking: false };
    if beside(at, from) {
        let tick = push.tick + ticks(get_unsigned("pushDelay") as i32);
        world.pushes.insert(id, Push { tick, ..push });
    } else {
        run(world, id, push);
    }
}

/// Run the pushes whose time has come. Called every tick.
pub fn run_delayed(world: &mut GameWorld) {
    let now = world.tick_count;
    let ready: Vec<(CreatureId, Push)> = world
        .pushes
        .iter()
        .filter(|(id, push)| {
            let walks = world.players.get(id).is_some_and(|player| !player.walk_queue.is_empty());
            push.tick <= now && !(push.walking && walks)
        })
        .map(|(id, push)| (*id, *push))
        .collect();
    for (id, push) in ready {
        world.pushes.remove(&id);
        run(world, id, push);
    }
}

fn refuse(world: &GameWorld, id: CreatureId, code: u16) {
    world.send_text_message(id, MESSAGE_FAILURE, return_message(code));
}

fn run(world: &mut GameWorld, id: CreatureId, push: Push) {
    let Some(at) = world.creatures.get(&id).map(|player| player.position) else { return };
    let Some(player) = world.players.get(&id) else { return };
    if !world.creatures.contains_key(&push.creature) {
        return;
    }
    let far = !beside(at, push.from) && !player.has_flag(FLAG_CAN_MOVE_FROM_FAR);
    if player.next_action_time > world.tick_count || far {
        let walking = far && player.next_action_time <= world.tick_count;
        if walking && !walk_beside(world, id, push.from) {
            return refuse(world, id, NO_WAY);
        }
        let tick = world.tick_count + ticks(RETRY_MS);
        world.pushes.insert(id, Push { tick, walking, ..push });
        return;
    }
    if let Err(code) = check(world, id, &push, at) {
        return refuse(world, id, code);
    }
    if !scripts_allow(world, id, &push) {
        return;
    }
    let result = creature_control::step_to(world, push.creature, push.to, step_flags(world, push.creature));
    if result != ReturnValue::NoError {
        world.send_text_message(id, MESSAGE_FAILURE, crate::game::movement::return_value_message(&result));
    }
}

fn is_pushable(world: &GameWorld, id: CreatureId) -> bool {
    match (world.players.get(&id), world.monsters.get(&id)) {
        (Some(player), _) => !player.has_flag(FLAG_CANNOT_BE_PUSHED),
        (_, Some(monster)) => {
            monster.is_pushable()
                || get_monster_type(&monster.type_name).is_some_and(|kind| kind.is_familiar)
        }
        _ => true,
    }
}

fn is_ghost(world: &GameWorld, id: CreatureId) -> bool {
    world.players.get(&id).is_some_and(|player| player.ghost_mode)
}

fn blocks_path(tile: &Tile) -> bool {
    let blocks = |id: u16| get_item_type(id).is_some_and(|it| it.flags.block_path);
    tile.flags.immovable_block_path || tile.items.iter().any(|item| blocks(item.type_id))
}

fn check(world: &GameWorld, id: CreatureId, push: &Push, at: Position) -> Result<(), u16> {
    let Push { creature, to, .. } = *push;
    let Some(player) = world.players.get(&id) else { return Err(NOT_POSSIBLE) };
    let hidden = is_ghost(world, creature) && !player.is_access();
    if hidden || !(is_pushable(world, creature) || player.has_flag(FLAG_CAN_PUSH_ALL)) {
        return Err(NOT_MOVABLE);
    }
    let from = world.creatures.get(&creature).map(|creature| creature.position).ok_or(NOT_POSSIBLE)?;
    if !beside(from, to) {
        return Err(OUT_OF_REACH);
    }
    if !beside(from, at) {
        return Err(NOT_POSSIBLE);
    }
    if creature == id {
        return Ok(());
    }
    let map = world.map.read();
    let (Some(here), Some(there)) = (map.get_tile(&from), map.get_tile(&to)) else {
        return Err(NOT_POSSIBLE);
    };
    if blocks_path(there) {
        return Err(NOT_ENOUGH_ROOM);
    }
    let leaves_zone = match here.get_zone_type() {
        ZoneType::Protection => !there.flags.protection_zone,
        ZoneType::NoPvp => !there.flags.no_pvp_zone,
        _ => false,
    };
    if leaves_zone {
        return Err(NOT_POSSIBLE);
    }
    let taken = there.creatures.iter().any(|other| !is_ghost(world, *other));
    drop(map);
    let talks = world.npcs.contains_key(&creature) && world.npc_can_interact(creature, to, NPC_TALK_RANGE);
    if taken || talks { Err(NOT_ENOUGH_ROOM) } else { Ok(()) }
}

/// What the tile does not have to check again, or does not know about.
fn step_flags(world: &GameWorld, creature: CreatureId) -> u32 {
    let Some(monster) = world.monsters.get(&creature) else { return 0 };
    let Some(kind) = get_monster_type(&monster.type_name) else { return 0 };
    if kind.can_push_items { Tile::FLAG_IGNOREBLOCKITEM } else { 0 }
}

fn scripts_allow(world: &GameWorld, id: CreatureId, push: &Push) -> bool {
    let Some(lua) = world.lua.as_ref() else { return true };
    let places = position_to_lua(lua, push.from).and_then(|from| Ok((from, position_to_lua(lua, push.to)?)));
    let (from, to) = match places {
        Ok(places) => places,
        Err(e) => {
            tracing::error!("Player:onMoveCreature: {e:?}");
            return false;
        }
    };
    let args = [creature_value(lua, Some(id)), creature_value(lua, Some(push.creature)), from, to];
    if let Some(event) = events_xml::event(lua, "Player:onMoveCreature") {
        match event.call::<mlua::Value>(mlua::MultiValue::from_iter(args.clone())) {
            Ok(mlua::Value::Nil | mlua::Value::Boolean(false)) => return false,
            Ok(_) => {}
            Err(e) => {
                tracing::error!("Player:onMoveCreature: {e:?}");
                return false;
            }
        }
    }
    event_dispatch::event_callback_allows(lua, "playerOnMoveCreature", &args)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::monster::monster::{add_monster_type, Monster};
    use crate::creatures::player::Player;
    use crate::creatures::Creature;
    use crate::enums::creature::CreatureType;
    use crate::game::game::PlayerToWorldMessage;
    use crate::game::house_system::House;
    use crate::utils::definitions::Direction;

    const ANA: CreatureId = 0x1000_0001;
    const BIA: CreatureId = 0x1000_0002;
    const RAT: CreatureId = 0x4000_0001;
    const PLACED: u16 = 100;

    fn at(x: u16) -> Position {
        Position::new(x, PLACED, 7)
    }

    fn put(world: &mut GameWorld, id: CreatureId, x: u16, kind: CreatureType) {
        let mut creature = Creature::new(id, format!("{id}"), kind);
        creature.position = at(x);
        creature.base_speed = 200;
        world.creatures.insert(id, creature);
        world.position_add(id, &at(x));
        world.spatial.insert(id, &at(x));
    }

    /// Ana at 100, Bia at 101; a protection zone from 105 on.
    fn world() -> GameWorld {
        let mut world = GameWorld::default();
        for x in 90..=110 {
            let mut tile = Tile::new(at(x));
            tile.ground = Some(100);
            tile.flags.protection_zone = x >= 105;
            world.map.write().set_tile(tile);
        }
        for (id, x) in [(ANA, 100), (BIA, 101)] {
            put(&mut world, id, x, CreatureType::Player);
            world.players.insert(id, Player::new(id & 0xFF, 1));
        }
        world
    }

    fn drag_to(world: &mut GameWorld, from: u16, to: u16) {
        world.handle_message(PlayerToWorldMessage::MoveObject {
            player_id: ANA,
            from_pos: at(from),
            from_sprite: CREATURE_SPRITE,
            from_stack: 1,
            to_pos: at(to),
            to_sprite: 0,
            to_stack: 0,
            count: 1,
        });
    }

    fn wait(world: &mut GameWorld, ticks: u64) {
        world.tick_count += ticks;
        run_delayed(world);
    }

    fn place(world: &GameWorld, id: CreatureId) -> u16 {
        world.creatures[&id].position.x
    }

    #[test]
    fn a_push_waits_for_its_delay() {
        let mut world = world();
        drag_to(&mut world, 101, 102);
        wait(&mut world, 1);
        let waits = get_unsigned("pushDelay") > 50;
        assert_eq!(place(&world, BIA), if waits { 101 } else { 102 });
        wait(&mut world, 20);
        assert_eq!(place(&world, BIA), 102);
        assert_eq!(world.map.read().get_tile(&at(102)).expect("tile").creatures.to_vec(), [BIA]);
    }

    #[test]
    fn walking_and_turning_cancel_a_push() {
        for message in [
            PlayerToWorldMessage::Walk { player_id: ANA, direction: Direction::West },
            PlayerToWorldMessage::Turn { player_id: ANA, direction: Direction::West },
        ] {
            let mut world = world();
            drag_to(&mut world, 101, 102);
            world.handle_message(message);
            wait(&mut world, 20);
            assert_eq!(place(&world, BIA), 101);
        }
    }

    #[test]
    fn who_is_far_walks_there_first() {
        let mut world = world();
        world.position_move_pub(ANA, &at(100), &at(96));
        world.creatures.get_mut(&ANA).expect("Ana").position = at(96);
        drag_to(&mut world, 101, 102);
        assert_eq!(world.players[&ANA].walk_queue.len(), 4);
        wait(&mut world, 20);
        assert_eq!(place(&world, BIA), 101, "still walking");
        world.players.get_mut(&ANA).expect("Ana").walk_queue.clear();
        world.position_move_pub(ANA, &at(96), &at(100));
        world.creatures.get_mut(&ANA).expect("Ana").position = at(100);
        wait(&mut world, 20);
        assert_eq!(place(&world, BIA), 102);
    }

    #[test]
    fn some_pushes_are_refused() {
        let mut world = world();
        let push = |to: u16| Push { tick: 0, creature: BIA, from: at(101), to: at(to), walking: false };
        let checked = |world: &GameWorld, to: u16| check(world, ANA, &push(to), at(100));
        assert_eq!(checked(&world, 102), Ok(()));
        assert_eq!(checked(&world, 103), Err(OUT_OF_REACH));
        assert_eq!(checked(&world, 100), Err(NOT_ENOUGH_ROOM), "somebody is there");
        world.players.get_mut(&BIA).expect("Bia").group_flags = FLAG_CANNOT_BE_PUSHED;
        assert_eq!(checked(&world, 102), Err(NOT_MOVABLE));
        world.players.get_mut(&ANA).expect("Ana").group_flags = FLAG_CAN_PUSH_ALL;
        assert_eq!(checked(&world, 102), Ok(()));
        world.map.write().get_tile_mut(&at(101)).expect("tile").flags.protection_zone = true;
        assert_eq!(checked(&world, 102), Err(NOT_POSSIBLE), "out of the protection zone");
    }

    #[test]
    fn nobody_enters_a_house_uninvited() {
        let mut world = world();
        let house = House { id: 9, entry_pos: at(99), owner_guid: 77, ..House::default() };
        world.house_system.insert_house(house);
        world.map.write().get_tile_mut(&at(102)).expect("tile").house_id = Some(9);
        let step = |world: &mut GameWorld| creature_control::step_to(world, BIA, at(102), 0);
        assert_eq!(step(&mut world), ReturnValue::PlayerIsNotInvited);
        world.handle_message(PlayerToWorldMessage::Walk { player_id: BIA, direction: Direction::East });
        assert_eq!(place(&world, BIA), 101);
        world.players.get_mut(&BIA).expect("Bia").id = 77;
        assert_eq!(step(&mut world), ReturnValue::NoError);
    }

    #[test]
    fn a_monster_stays_out_of_the_protection_zone() {
        let mut world = world();
        add_monster_type("Push Rat", |kind| (kind.pushable, kind.speed) = (true, 100));
        put(&mut world, RAT, 104, CreatureType::Monster);
        world.monsters.insert(RAT, Monster::new(RAT, "Push Rat".into()));
        assert!(creature_control::can_step_on(&world, RAT, at(103), false));
        assert!(!creature_control::can_step_on(&world, RAT, at(105), false));
        assert!(!creature_control::can_step_on(&world, RAT, at(105), true));
        let push = Push { tick: 0, creature: RAT, from: at(104), to: at(105), walking: false };
        run(&mut world, ANA, push);
        assert_eq!(place(&world, RAT), 104);
    }
}
