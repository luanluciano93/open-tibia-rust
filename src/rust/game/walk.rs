//! The steps of the players, one after the other (C++ `Creature::startAutoWalk`,
//! `addEventWalk` and `onCreatureWalk`).

use crate::game::game::{GameWorld, WorldToPlayerMessage};
use crate::game::movement::get_ground_speed;
use crate::utils::definitions::{CreatureId, Direction};

const TICK_MS: u32 = 50;

/// When the walk of a player goes on.
#[derive(Debug, Clone, Copy, Default)]
pub struct Walk {
    next_tick: Option<u64>,
    /// The player asked to stop; the next step is still taken.
    ends: bool,
}

impl GameWorld {
    /// Walk to where `path` leads, in place of where the player was going.
    pub(crate) fn start_walk(&mut self, id: CreatureId, path: impl IntoIterator<Item = Direction>) {
        let Some(player) = self.players.get_mut(&id) else { return };
        player.walk_queue = path.into_iter().collect();
        if !player.walk_queue.is_empty() {
            let alone = player.walk_queue.len() == 1;
            self.plan_step(id, alone);
        }
    }

    /// A single step goes right away; of a longer way even the first one waits.
    fn plan_step(&mut self, id: CreatureId, alone: bool) {
        let (Some(player), Some(creature)) = (self.players.get_mut(&id), self.creatures.get(&id)) else { return };
        player.walk.ends = false;
        if creature.speed == 0 || player.walk.next_tick.is_some() {
            return;
        }
        let ground = get_ground_speed(&self.map.read(), &creature.position);
        let ticks = match creature.get_walk_delay(self.tick_count, ground, None) {
            0 if alone => {
                self.walk_on(id);
                1
            }
            0 => u64::from((creature.step_duration(ground, None) * creature.last_step_cost).div_ceil(TICK_MS)),
            delay => delay,
        };
        if let Some(player) = self.players.get_mut(&id) {
            player.walk.next_tick = Some(self.tick_count + ticks.max(1));
        }
    }

    /// The time of a step has come.
    fn walk_on(&mut self, id: CreatureId) {
        let Some(creature) = self.creatures.get(&id) else { return };
        let ground = get_ground_speed(&self.map.read(), &creature.position);
        if creature.get_walk_delay(self.tick_count, ground, None) == 0 {
            let Some(player) = self.players.get_mut(&id) else { return };
            match player.walk_queue.pop_front() {
                Some(direction) => self.handle_walk(id, direction),
                None => player.walk.next_tick = None,
            }
        }
        let Some(player) = self.players.get_mut(&id) else { return };
        if std::mem::take(&mut player.walk.ends) {
            player.walk_queue.clear();
            self.cancel_walk(id);
        }
    }

    /// C++ `Player::stopWalk`.
    pub(crate) fn stop_walk(&mut self, id: CreatureId) {
        if let Some(player) = self.players.get_mut(&id) {
            player.walk.ends = true;
        }
    }

    /// The client has to give up the step it is showing already.
    pub(crate) fn cancel_walk(&self, id: CreatureId) {
        if let Some(creature) = self.creatures.get(&id) {
            let direction = creature.direction as u8;
            self.send_to_player(id, WorldToPlayerMessage::CancelWalk { direction });
        }
    }

    pub(crate) fn process_walks(&mut self) {
        let now = self.tick_count;
        let due = |walk: &Walk| walk.next_tick.is_some_and(|tick| tick <= now);
        let walking = self.players.iter().filter(|(_, player)| {
            due(&player.walk) || (player.walk.next_tick.is_none() && !player.walk_queue.is_empty())
        });
        let walking = walking.map(|(id, player)| (*id, due(&player.walk), player.walk_queue.len() == 1));
        for (id, due, alone) in walking.collect::<Vec<_>>() {
            if !due {
                self.plan_step(id, alone);
                continue;
            }
            self.walk_on(id);
            // After a step comes another turn, which may find the way done.
            let Some(player) = self.players.get_mut(&id) else { continue };
            if player.walk.next_tick.take().is_some() {
                self.plan_step(id, false);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::creature::Creature;
    use crate::creatures::player::Player;
    use crate::enums::creature::CreatureType;
    use crate::utils::definitions::Position;
    use crate::world::tile::Tile;
    use Direction::{East, North, West};

    const ID: CreatureId = 1;

    fn world() -> GameWorld {
        let mut world = GameWorld::default();
        for (x, y) in (98..104).flat_map(|x| (98..104).map(move |y| (x, y))) {
            let mut tile = Tile::new(Position::new(x, y, 7));
            tile.ground = Some(100);
            world.map.write().set_tile(tile);
        }
        let mut creature = Creature::new(ID, "Ana".into(), CreatureType::Player);
        creature.position = Position::new(100, 100, 7);
        (creature.base_speed, creature.speed) = (220, 220);
        world.add_creature(creature);
        world.players.insert(ID, Player::new(ID, ID));
        world.tick_count = 1000;
        world
    }

    fn at(world: &GameWorld) -> (u16, u16) {
        let position = world.creatures[&ID].position;
        (position.x, position.y)
    }

    fn pass(world: &mut GameWorld, ticks: u64) {
        for _ in 0..ticks {
            world.tick_count += 1;
            world.process_walks();
        }
    }

    #[test]
    fn a_long_way_starts_after_the_time_of_a_step() {
        let mut world = world();
        world.start_walk(ID, [East, East, North]);
        assert_eq!(at(&world), (100, 100));
        pass(&mut world, 200);
        assert_eq!(at(&world), (102, 99));
        assert_eq!(world.players[&ID].walk.next_tick, None);
        // Alone, a step does not wait.
        world.start_walk(ID, [West]);
        assert_eq!(at(&world), (101, 99));
    }

    #[test]
    fn who_stops_still_takes_the_step_that_was_due() {
        let mut world = world();
        let (sender, mut screen) = tokio::sync::mpsc::unbounded_channel();
        world.player_senders.insert(ID, sender);
        world.start_walk(ID, [East, East, North]);
        world.stop_walk(ID);
        assert!(screen.try_recv().is_err());
        pass(&mut world, 200);
        assert_eq!(at(&world), (101, 100));
        let mut cancelled = 0;
        while let Ok(message) = screen.try_recv() {
            cancelled += usize::from(matches!(message, WorldToPlayerMessage::CancelWalk { .. }));
        }
        assert_eq!(cancelled, 1);
    }
}
