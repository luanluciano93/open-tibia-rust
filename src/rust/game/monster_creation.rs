//! New monsters, for scripts, raids and the monsters that call others.
//!
//! C++ side: `Monster::createMonster`, `Map::placeCreature` and
//! `Monster::setSoulPitStack`.

use rand::seq::SliceRandom;

use crate::creatures::creature::Creature;
use crate::creatures::monster::monster::{get_monster_type, Monster};
use crate::enums::creature::CreatureType;
use crate::game::creature_control;
use crate::game::game::GameWorld;
use crate::utils::definitions::{CreatureId, Position};

const ICON_CATEGORY_MODIFICATIONS: u8 = 1;
const ICON_REDUCED_HEALTH: u8 = 6;
const ICON_REDUCED_HEALTH_EXCLAMATION: u8 = 7;
const SOUL_PIT_BOSS: u8 = 40;

pub(crate) const NEXT_TO: [(i32, i32); 8] = [(-1, -1), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1)];
/// The first four are tried before the others.
const FARTHER: [(i32, i32); 12] = [
    (0, -2),
    (-1, -1),
    (0, -1),
    (1, -1),
    (-2, 0),
    (-1, 0),
    (1, 0),
    (2, 0),
    (-1, 1),
    (0, 1),
    (1, 1),
    (0, 2),
];

/// Put a new monster on the map. It does not come back when it dies.
pub(crate) fn create(world: &mut GameWorld, name: &str, position: Position) -> Option<CreatureId> {
    let kind = get_monster_type(name)?;
    let id = world.next_creature_id();
    let mut creature = Creature::new(id, kind.name.clone(), CreatureType::Monster);
    creature.position = position;
    creature.outfit = world.monster_outfit(name).unwrap_or(kind.outfit);
    creature.default_outfit = creature.outfit;
    crate::game::rates::apply_monster_type(&mut creature, kind);
    let mut monster = Monster::new(id, kind.type_name());
    monster.spawn_position = position;
    monster.from_spawn = false;
    world.monsters.insert(id, monster);
    world.add_creature(creature);
    world.show_arrival(id);
    Some(id)
}

/// What a script may ask for when it creates a monster.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Placing {
    /// Look for a tile up to two away, instead of only next to the place.
    pub extended: bool,
    /// Use the place itself, whatever is there.
    pub force: bool,
    pub master: Option<CreatureId>,
}

/// Put a new monster on a place, or near it when it is taken.
pub(crate) fn create_near(
    world: &mut GameWorld,
    name: &str,
    center: Position,
    placing: Placing,
) -> Option<CreatureId> {
    let place = place_near(world, center, placing.extended, placing.force)?;
    let id = create(world, name, place)?;
    if placing.master.is_some() {
        creature_control::set_master(world, id, placing.master);
    }
    Some(id)
}

fn place_near(world: &GameWorld, center: Position, extended: bool, force: bool) -> Option<Position> {
    let map = world.map.read();
    let is_ghost = |id: &CreatureId| world.players.get(id).is_some_and(|player| player.ghost_mode);
    let is_free = |position: &Position| {
        map.get_tile(position).is_some_and(|tile| {
            tile.is_walkable() && !tile.flags.protection_zone && tile.creatures.iter().all(is_ghost)
        })
    };
    if is_free(&center) || (force && map.get_tile(&center).is_some()) {
        return Some(center);
    }
    let mut around = if extended { FARTHER.to_vec() } else { NEXT_TO.to_vec() };
    let first = if extended { 4 } else { 0 };
    let mut rng = rand::thread_rng();
    around[..first].shuffle(&mut rng);
    around[first..].shuffle(&mut rng);
    let places = around.into_iter().filter_map(|(x, y)| {
        let x = u16::try_from(i32::from(center.x) + x).ok()?;
        let y = u16::try_from(i32::from(center.y) + y).ok()?;
        Some(Position::new(x, y, center.z))
    });
    let mut free = places.filter(is_free);
    free.find(|&place| !extended || map.is_sight_clear(center, place))
}

/// A monster of the Soul Pit: stronger with each stack, 40 for its boss.
pub(crate) fn enter_soul_pit(world: &mut GameWorld, id: CreatureId, stack: u8, is_summon: bool) {
    let is_boss = stack == SOUL_PIT_BOSS;
    crate::game::forge_monsters::stack_up(world, id, stack.into());
    if let Some(monster) = world.monsters.get_mut(&id) {
        monster.soul_pit = true;
    }
    let Some(creature) = world.creatures.get_mut(&id) else { return };
    let (icon, count) =
        if is_boss { (ICON_REDUCED_HEALTH_EXCLAMATION, 0) } else { (ICON_REDUCED_HEALTH, stack) };
    creature.set_icon_keyed("soulpit".into(), icon, ICON_CATEGORY_MODIFICATIONS, count.into());
    creature.drop_loot = false;
    creature.skill_loss = is_boss && !is_summon;
    creature_control::reload(world, id);
}
