//! Where NPCs come from and their strolls around the place they belong to.
//!
//! Maps to C++ `Npc::Npc`, `onThinkWalk`, `getRandomStep` and `canWalkTo`.

use rand::seq::SliceRandom;

use crate::creatures::creature::Creature;
use crate::creatures::npc::{Npc, NpcType};
use crate::enums::creature::CreatureType;
use crate::game::floor_takers::is_water;
use crate::game::game::GameWorld;
use crate::items::item_type::get_item_type;
use crate::utils::definitions::{CreatureId, Direction, Position};
use crate::world::tile::Tile;

const STEPS: [Direction; 4] = [Direction::North, Direction::South, Direction::East, Direction::West];

impl GameWorld {
    /// An NPC that is nowhere until `place_npc`.
    pub fn new_npc(&mut self, kind: NpcType) -> CreatureId {
        let id = self.next_npc_id();
        let mut creature = Creature::new(id, kind.name.clone(), CreatureType::Npc);
        let health = f64::from(kind.health) * crate::config::get_float("rateNpcHealth");
        creature.health = (health as i32).max(1);
        creature.health_max = creature.health;
        creature.speed = kind.speed;
        creature.base_speed = kind.speed;
        creature.outfit = kind.outfit;
        creature.default_outfit = kind.outfit;
        creature.light = kind.light;
        self.creatures.insert(id, creature);
        self.insert_npc(Npc::new(id, kind));
        id
    }

    /// One more think of `interval_ms`: who talks to nobody takes a step now and then.
    pub(crate) fn npc_strolls(&mut self, id: CreatureId, interval_ms: u32) {
        let Some(npc) = self.npcs.get_mut(&id) else { return };
        let Some(creature) = self.creatures.get(&id) else { return };
        if npc.kind.walk_interval_ms == 0 || creature.base_speed == 0 {
            return;
        }
        if !npc.player_interactions.is_empty() {
            npc.walk_ticks_ms = 0;
            return;
        }
        npc.walk_ticks_ms += interval_ms;
        if npc.walk_ticks_ms < npc.kind.walk_interval_ms {
            return;
        }
        npc.walk_ticks_ms = 0;
        let from = creature.position;
        if creature.speed == 0 || creature.move_locked || self.is_rooted(id) {
            return;
        }
        let ways: Vec<Direction> =
            STEPS.into_iter().filter(|way| self.npc_may_step(id, from, from + *way)).collect();
        if let Some(&way) = ways.choose(&mut rand::thread_rng()) {
            self.move_creature_for_spectators(id, from + way, way);
        }
    }

    fn npc_may_step(&self, id: CreatureId, from: Position, to: Position) -> bool {
        let Some(npc) = self.npcs.get(&id) else { return false };
        let (home, radius) = (npc.master_pos, npc.kind.walk_radius);
        // C++ `SpawnsNpc::isInZone`: a negative radius is no limit.
        let far = |a: u16, b: u16| i32::from(a.abs_diff(b)) > radius;
        if radius == 0 || (radius > 0 && (far(to.x, home.x) || far(to.y, home.y))) {
            return false;
        }
        let map = self.map.read();
        let (Some(here), Some(there)) = (map.get_tile(&from), map.get_tile(&to)) else {
            return false;
        };
        let is_ghost = |id| self.players.get(id).is_some_and(|player| player.ghost_mode);
        there.creatures.iter().all(is_ghost)
            && !hurts(there)
            && there.query_add_creature(0, false, true).is_ok()
            && is_water(here) == is_water(there)
            && (npc.kind.floor_change || !(there.has_floor_change() || there.has_teleport()))
            && !there.has_height(1)
    }
}

/// C++ `Tile::hasHarmfulField`.
fn hurts(tile: &Tile) -> bool {
    tile.items.iter().filter_map(|item| get_item_type(item.type_id)).any(|kind| {
        !kind.flags.block_solid
            && kind.field.as_ref().is_some_and(|field| field.condition_type.damage_type().is_some())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::items::item_type::{use_item_types, ItemType};

    const FLOOR: u32 = 4_526;
    const HOME: Position = Position { x: 100, y: 100, z: 7 };

    /// An NPC in the middle of a room of three by three.
    fn world(kind: NpcType) -> (GameWorld, CreatureId) {
        use_item_types([ItemType { id: FLOOR as u16, ..Default::default() }]);
        let mut world = GameWorld::default();
        for (x, y) in (99..=101).flat_map(|x| (99..=101).map(move |y| (x, y))) {
            let mut tile = Tile::new(Position::new(x, y, 7));
            tile.ground = Some(FLOOR);
            world.map.write().set_tile(tile);
        }
        let id = world.new_npc(kind);
        assert!(world.place_npc(id, HOME, Direction::South, true));
        (world, id)
    }

    fn walker() -> NpcType {
        NpcType { walk_interval_ms: 2000, walk_radius: 1, speed: 55, health: 100, ..NpcType::default() }
    }

    #[test]
    fn who_talks_to_nobody_strolls_near_home() {
        let (mut world, id) = world(walker());
        assert_eq!(world.creatures[&id].direction, Direction::South);
        world.npc_strolls(id, 1000);
        assert_eq!(world.creatures[&id].position, HOME, "too early");
        world.npc_strolls(id, 1000);
        assert_ne!(world.creatures[&id].position, HOME);
        for _ in 0..50 {
            world.npc_strolls(id, 2000);
            assert!(world.creatures[&id].position.distance_to(&HOME) <= 1);
        }

        let talking = world.creatures[&id].position;
        world.npcs.get_mut(&id).unwrap().player_interactions.insert(1, 0);
        world.npc_strolls(id, 5000);
        assert_eq!(world.creatures[&id].position, talking);
    }

    #[test]
    fn some_never_leave_their_place() {
        for still in [
            NpcType { walk_interval_ms: 0, ..walker() },
            NpcType { walk_radius: 0, ..walker() },
            NpcType { speed: 0, ..walker() },
        ] {
            let (mut world, id) = world(still);
            world.npc_strolls(id, 5000);
            assert_eq!(world.creatures[&id].position, HOME);
        }
    }
}
