//! What each client shows of the creatures around it (C++ `Spectators`,
//! `Tile::getStackposOfCreature` and `ProtocolGame::sendMoveCreature`).
//!
//! The client keeps its own copy of every tile and names a creature by its place
//! in the stack: the ground, the items below it and the creatures that stand
//! there for longer. So the place depends on whom that player can see.

use crate::creatures::creature::Creature;
use crate::creatures::player::combat_state::FLAG_HAS_FULL_LIGHT;
use crate::game::combat_validation;
use crate::game::game::{GameWorld, WorldToPlayerMessage};
use crate::game::player_moves::may_walk_over;
use crate::game::vip::{self, VipStatus};
use crate::utils::definitions::{CreatureId, LightInfo, Outfit, Position};

/// Farthest a tile can be from the middle of the screen, on another floor.
const REACH_X: i32 = 16;
const REACH_Y: i32 = 14;
/// The client ignores what is deeper in the stack.
pub(crate) const STACK_LIMIT: u8 = 10;
/// `CONST_ME_TELEPORT`.
const EFFECT_TELEPORT: u16 = 11;
/// What a member of the staff sees around everybody.
pub(crate) const FULL_LIGHT: LightInfo = LightInfo { level: 0xFF, color: 215 };

/// C++ `Player::getGuildEmblem`.
fn guild_emblem(world: &GameWorld, viewer: CreatureId, id: CreatureId) -> u8 {
    const NONE: u8 = 0;
    const ALLY: u8 = 1;
    const ENEMY: u8 = 2;
    const NEUTRAL: u8 = 3;
    const MEMBER: u8 = 4;
    const OTHER: u8 = 5;
    let guild_of = |id: &CreatureId| world.players.get(id).and_then(|player| player.guild_id);
    let Some(guild) = guild_of(&id) else { return NONE };
    let same = guild_of(&viewer) == Some(guild);
    let at_war = world.guild_system.get(guild).is_some_and(|guild| !guild.active_wars.is_empty());
    match (at_war, same) {
        (false, true) => MEMBER,
        (false, false) => OTHER,
        (true, true) => ALLY,
        _ if combat_validation::are_at_war(world, viewer, id) => ENEMY,
        _ => NEUTRAL,
    }
}

/// A creature as one player sees it, with the icons of the tasks of that player.
#[derive(Debug, Clone)]
pub struct SeenCreature {
    pub creature: Creature,
    pub icons: Vec<(u8, u8, u16)>,
}

/// What a player has to know of the world to draw some tiles.
#[derive(Debug, Clone, Default)]
pub struct Sight {
    /// Those that stand there for longer first.
    pub creatures: Vec<SeenCreature>,
    /// The party of the player, whose corpses are open to it.
    pub party: Vec<CreatureId>,
}

impl Sight {
    pub(crate) fn may_loot(&self, viewer: CreatureId, owner: CreatureId) -> bool {
        owner == 0 || owner == viewer || self.party.contains(&owner)
    }
}

/// Where each player saw a creature just before it moved.
pub(crate) struct Departure {
    id: CreatureId,
    from: Position,
    places: Vec<(CreatureId, u8)>,
}

impl Departure {
    /// The place of the creature on the screen of `viewer`; the limit when it had none.
    pub(crate) fn place_for(&self, viewer: CreatureId) -> u8 {
        let mut places = self.places.iter();
        places.find(|(id, _)| *id == viewer).map_or(STACK_LIMIT, |(_, place)| *place)
    }
}

impl GameWorld {
    /// The players that have `position` on their screen.
    pub(crate) fn watchers(&self, position: Position) -> Vec<CreatureId> {
        let mut near = self.spatial.get_in_range_multifloor(&position, REACH_X, REACH_Y);
        near.retain(|id| {
            self.player_senders.contains_key(id)
                && self.creatures.get(id).is_some_and(|viewer| Self::can_see_position(&viewer.position, &position))
        });
        near
    }

    /// C++ `Tile::getStackposOfCreature`; `STACK_LIMIT` when it is too deep.
    pub(crate) fn stack_place(&self, viewer: CreatureId, id: CreatureId, position: Position) -> u8 {
        let map = self.map.read();
        let Some(tile) = map.get_tile(&position) else { return 1 };
        let below = tile.items.iter().filter(|item| crate::io::appearances::is_item_on_top(item.type_id)).count();
        let longer = tile.creatures.iter().take_while(|other| **other != id);
        let longer = longer.filter(|other| self.can_see_creature(viewer, **other)).count();
        (usize::from(tile.ground.is_some()) + below + longer).min(usize::from(STACK_LIMIT)) as u8
    }

    pub(crate) fn seen_creature(&self, viewer: CreatureId, id: CreatureId) -> Option<SeenCreature> {
        let creature = self.creature_for(viewer, id)?;
        Some(SeenCreature { creature, icons: self.compute_creature_appear_augment(viewer, id) })
    }

    /// The creature with what depends on who looks at it (C++ `AddCreature`).
    pub(crate) fn creature_for(&self, viewer: CreatureId, id: CreatureId) -> Option<Creature> {
        let mut creature = self.creatures.get(&id)?.to_show();
        if self.players.get(&id).is_some_and(|player| player.ghost_mode) {
            creature.outfit = Outfit::default();
        }
        creature.light = creature.shown_light();
        if self.players.get(&viewer).is_some_and(|player| player.has_flag(FLAG_HAS_FULL_LIGHT)) {
            creature.light = FULL_LIGHT;
        }
        creature.items_light = LightInfo::default();
        creature.mount_light = LightInfo::default();
        creature.skull = combat_validation::skull_seen_by(self, viewer, id);
        creature.party_shield = self.player_party_shield(viewer, id);
        creature.guild_emblem = guild_emblem(self, viewer, id);
        creature.walkable = may_walk_over(self, viewer, id);
        Some(creature)
    }

    /// What `viewer` sees on the tiles around `center`, those that stand there
    /// for longer first.
    pub(crate) fn creatures_around(&self, viewer: CreatureId, center: Position) -> Vec<SeenCreature> {
        let near = self.spatial.get_in_range_multifloor(&center, REACH_X, REACH_Y);
        let tiles = near.iter().filter_map(|id| Some(self.creatures.get(id)?.position));
        let mut tiles: Vec<Position> = tiles.filter(|at| Self::can_see_position(&center, at)).collect();
        tiles.sort_unstable_by_key(|at| (at.z, at.x, at.y));
        tiles.dedup();
        tiles.into_iter().flat_map(|at| self.creatures_on(viewer, at)).collect()
    }

    /// What `viewer` sees on one tile.
    pub(crate) fn creatures_on(&self, viewer: CreatureId, position: Position) -> Vec<SeenCreature> {
        let there = self.map.read().get_tile(&position).map(|tile| tile.creatures.clone()).unwrap_or_default();
        let seen = there.into_iter().filter(|id| self.can_see_creature(viewer, *id));
        seen.filter_map(|id| self.seen_creature(viewer, id)).collect()
    }

    fn sight(&self, viewer: CreatureId, creatures: Vec<SeenCreature>) -> Sight {
        let party = self.players.get(&viewer).and_then(|player| self.parties.get(&player.party_id?));
        let party = party.map(|party| party.members.iter().copied().chain([party.leader]).collect());
        Sight { creatures, party: party.unwrap_or_default() }
    }

    /// The start of the session (C++ `sendAddCreature` of the player itself).
    pub(crate) fn show_world(&self, id: CreatureId) {
        let Some(position) = self.creatures.get(&id).map(|creature| creature.position) else { return };
        let sight = self.sight(id, self.creatures_around(id, position));
        self.send_to_player(id, WorldToPlayerMessage::EnterWorld { position, sight });
        self.send_to_player(id, WorldToPlayerMessage::MagicEffect { position, effect_id: EFFECT_TELEPORT, actor: 0 });
    }

    /// The map around the player, all over again.
    pub(crate) fn show_map(&self, id: CreatureId) {
        let Some(center) = self.creatures.get(&id).map(|creature| creature.position) else { return };
        let sight = self.sight(id, self.creatures_around(id, center));
        self.send_to_player(id, WorldToPlayerMessage::MapDescription { center, sight });
    }

    /// The whole tile again, to everybody that has it on the screen.
    pub(crate) fn show_tile(&self, position: Position) {
        for viewer in self.watchers(position) {
            self.show_tile_to(viewer, position);
        }
    }

    pub(crate) fn show_tile_to(&self, viewer: CreatureId, position: Position) {
        let tile = self.map.read().get_tile(&position).cloned();
        let sight = self.sight(viewer, self.creatures_on(viewer, position));
        self.send_to_player(viewer, WorldToPlayerMessage::TileUpdate { position, tile, sight });
    }

    fn appear_to(&self, viewer: CreatureId, id: CreatureId, position: Position) {
        let place = self.stack_place(viewer, id, position);
        if place >= STACK_LIMIT || !self.can_see_creature(viewer, id) {
            return;
        }
        if let Some(seen) = self.seen_creature(viewer, id) {
            self.send_to_player(
                viewer,
                WorldToPlayerMessage::CreatureAppear {
                    creature: Box::new(seen.creature),
                    stack_pos: place,
                    viewer_augment_icons: seen.icons,
                },
            );
        }
    }

    /// Show a creature that was just put on the map to everybody else (C++
    /// `sendCreatureAppear`), with the effect of who arrives.
    pub(crate) fn show_arrival(&self, id: CreatureId) {
        self.show_arrival_to(id, |_| true);
    }

    fn show_arrival_except_staff(&self, id: CreatureId) {
        self.show_arrival_to(id, |viewer| !self.players.get(&viewer).is_some_and(|player| player.is_access()));
    }

    fn show_arrival_to(&self, id: CreatureId, wanted: impl Fn(CreatureId) -> bool) {
        let Some(position) = self.creatures.get(&id).map(|creature| creature.position) else { return };
        let quiet = self.players.get(&id).is_some_and(|player| player.is_access());
        for viewer in self.watchers(position) {
            if viewer == id || !wanted(viewer) || !self.can_see_creature(viewer, id) {
                continue;
            }
            self.appear_to(viewer, id, position);
            if !quiet {
                let effect = WorldToPlayerMessage::MagicEffect { position, effect_id: EFFECT_TELEPORT, actor: 0 };
                self.send_to_player(viewer, effect);
            }
        }
    }

    /// The creature looks another way (C++ `sendCreatureTurn`).
    pub(crate) fn show_turn(&self, id: CreatureId) {
        let Some(creature) = self.creatures.get(&id) else { return };
        let (position, direction) = (creature.position, creature.direction);
        for viewer in self.watchers(position) {
            if self.can_see_creature(viewer, id) {
                let stack_pos = self.stack_place(viewer, id, position);
                let walkable = may_walk_over(self, viewer, id);
                let turn =
                    WorldToPlayerMessage::CreatureTurn { creature_id: id, position, direction, stack_pos, walkable };
                self.send_to_player(viewer, turn);
            }
        }
    }

    /// Take the creature off the screen of the others and show it again, with
    /// what changed (C++ `Game::reloadCreature`).
    pub(crate) fn show_again(&self, viewer: CreatureId, id: CreatureId) {
        let Some(position) = self.creatures.get(&id).map(|creature| creature.position) else { return };
        let in_view = self.creatures.get(&viewer).is_some_and(|c| Self::can_see_position(&c.position, &position));
        if !in_view || !self.can_see_creature(viewer, id) {
            return;
        }
        let stack_pos = self.stack_place(viewer, id, position);
        self.send_to_player(viewer, WorldToPlayerMessage::CreatureDisappear { creature_id: id, position, stack_pos });
        self.appear_to(viewer, id, position);
    }

    /// Where everybody sees the creature now. To call before it leaves the tile.
    pub(crate) fn departure(&self, id: CreatureId) -> Departure {
        let from = self.creatures.get(&id).map(|creature| creature.position).unwrap_or_default();
        let mut watchers = self.watchers(from);
        watchers.retain(|viewer| self.can_see_creature(*viewer, id));
        let places = watchers.into_iter().map(|viewer| (viewer, self.stack_place(viewer, id, from))).collect();
        Departure { id, from, places }
    }

    /// The effects of a forced teleport, for who went (C++ `Map::moveCreature`).
    pub(crate) fn show_teleport(&self, id: CreatureId, from: Position, to: Position) {
        for position in [from, to] {
            if Self::can_see_position(&to, &position) {
                let effect = WorldToPlayerMessage::MagicEffect { position, effect_id: EFFECT_TELEPORT, actor: 0 };
                self.send_to_player(id, effect);
            }
        }
    }

    /// C++ `Player:setGhostMode`: only the staff still sees who becomes a ghost.
    pub(crate) fn set_ghost_mode(&mut self, id: CreatureId, enabled: bool) {
        let departure = self.departure(id);
        let Some(player) = self.players.get_mut(&id).filter(|player| player.ghost_mode != enabled) else { return };
        player.ghost_mode = enabled;
        let outfit = if enabled { Outfit::default() } else { player.outfit };
        let is_staff = |viewer: &CreatureId| self.players.get(viewer).is_some_and(|player| player.is_access());
        for viewer in self.watchers(departure.from) {
            if viewer == id || is_staff(&viewer) {
                self.send_to_player(viewer, WorldToPlayerMessage::CreatureOutfit { creature_id: id, outfit });
            }
        }
        if enabled {
            let Departure { from, mut places, .. } = departure;
            places.retain(|(viewer, _)| *viewer != id && !is_staff(viewer));
            self.show_removal(&Departure { id, from, places });
            vip::tell_friends(self, id, VipStatus::Offline, false);
        } else {
            self.show_arrival_except_staff(id);
            vip::tell_friends(self, id, VipStatus::Online, false);
        }
        vip::save_online(self, id, !enabled);
    }

    /// The creature is no longer in the world.
    pub(crate) fn show_removal(&self, departure: &Departure) {
        for &(viewer, stack_pos) in departure.places.iter().filter(|(viewer, _)| *viewer != departure.id) {
            let Departure { id, from, .. } = *departure;
            let gone = WorldToPlayerMessage::CreatureDisappear { creature_id: id, position: from, stack_pos };
            self.send_to_player(viewer, gone);
        }
    }

    /// The new tiles, to the player that moved.
    fn show_own_move(&self, departure: &Departure, to: Position, teleport: bool) {
        let Departure { id, from, .. } = *departure;
        let old_stack = departure.place_for(id);
        let mut creatures = self.creatures_around(id, to);
        if !teleport && old_stack < STACK_LIMIT {
            creatures.retain(|seen| !Self::can_see_position(&from, &seen.creature.position));
        }
        let sight = self.sight(id, creatures);
        let step = WorldToPlayerMessage::SelfMove { old_pos: from, new_pos: to, old_stack, teleport, sight };
        self.send_to_player(id, step);
    }

    /// Show a creature that is on its new tile already (C++ `Map::moveCreature`).
    /// The client only follows a step to the next tile of the same floor.
    pub(crate) fn show_move(&self, departure: &Departure) {
        let Departure { id, from, .. } = *departure;
        let Some(to) = self.creatures.get(&id).map(|creature| creature.position) else { return };
        let teleport = from.distance_to(&to) > 1 || from.z != to.z;
        if self.player_senders.contains_key(&id) {
            self.show_own_move(departure, to, teleport);
        }
        let arriving = self.watchers(to);
        for &(viewer, old_stack) in departure.places.iter().filter(|(viewer, _)| *viewer != id) {
            let stays = arriving.contains(&viewer);
            if stays && !teleport && old_stack < STACK_LIMIT {
                let step = WorldToPlayerMessage::CreatureMove { creature_id: id, old_pos: from, new_pos: to, old_stack };
                self.send_to_player(viewer, step);
                continue;
            }
            let gone = WorldToPlayerMessage::CreatureDisappear { creature_id: id, position: from, stack_pos: old_stack };
            self.send_to_player(viewer, gone);
            if stays {
                self.appear_to(viewer, id, to);
            }
        }
        for viewer in arriving {
            if viewer != id && !departure.places.iter().any(|(known, _)| *known == viewer) {
                self.appear_to(viewer, id, to);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::player::Player;
    use crate::enums::creature::CreatureType;
    use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver};

    type Screen = UnboundedReceiver<WorldToPlayerMessage>;

    fn place(world: &mut GameWorld, id: CreatureId, x: u16, z: u8) -> Screen {
        let mut creature = Creature::new(id, format!("p{id}"), CreatureType::Player);
        creature.position = Position::new(x, 100, z);
        world.add_creature(creature);
        world.players.insert(id, Player::new(id, id));
        let (sender, receiver) = unbounded_channel();
        world.player_senders.insert(id, sender);
        receiver
    }

    fn walk(world: &mut GameWorld, id: CreatureId, x: u16, z: u8) {
        let east = crate::utils::definitions::Direction::East;
        world.move_creature_for_spectators_with_force(id, Position::new(x, 100, z), east, true);
    }

    /// `+` for who appears, `-` for who leaves and `>` for a step, with the place.
    fn seen(screen: &mut Screen) -> String {
        let mut seen = String::new();
        while let Ok(message) = screen.try_recv() {
            match message {
                WorldToPlayerMessage::CreatureAppear { stack_pos, .. } => seen += &format!("+{stack_pos}"),
                WorldToPlayerMessage::CreatureDisappear { stack_pos, .. } => seen += &format!("-{stack_pos}"),
                WorldToPlayerMessage::CreatureMove { old_stack, .. } => seen += &format!(">{old_stack}"),
                WorldToPlayerMessage::MagicEffect { .. } => seen += "*",
                _ => {}
            }
        }
        seen
    }

    fn world() -> GameWorld {
        let world = GameWorld::default();
        for (x, z) in [(100, 7), (101, 7), (100, 6)] {
            let mut tile = crate::world::tile::Tile::new(Position::new(x, 100, z));
            tile.ground = Some(100);
            world.map.write().set_tile(tile);
        }
        world
    }

    #[test]
    fn who_arrives_shows_once_to_each_that_sees_the_tile() {
        let mut world = world();
        let mut near = place(&mut world, 1, 100, 7);
        let mut far = place(&mut world, 2, 300, 7);
        let _own = place(&mut world, 3, 100, 7);
        world.show_arrival(3);
        // Above the floor and the one that is there for longer.
        assert_eq!(seen(&mut near), "+2*");
        assert_eq!(seen(&mut far), "");
    }

    #[test]
    fn a_change_of_floor_is_not_a_step() {
        let mut world = world();
        let mut viewer = place(&mut world, 1, 105, 7);
        let _own = place(&mut world, 2, 100, 7);
        walk(&mut world, 2, 101, 7);
        assert_eq!(seen(&mut viewer), ">1");
        walk(&mut world, 2, 100, 6);
        assert_eq!(seen(&mut viewer), "-1+1");
        walk(&mut world, 2, 300, 7);
        assert_eq!(seen(&mut viewer), "-1");
        walk(&mut world, 2, 100, 7);
        assert_eq!(seen(&mut viewer), "+1");
    }

    #[test]
    fn who_is_not_seen_takes_no_place() {
        let mut world = world();
        let mut viewer = place(&mut world, 1, 105, 7);
        let _hidden = place(&mut world, 2, 100, 7);
        let _own = place(&mut world, 3, 100, 7);
        world.players.get_mut(&2).unwrap().ghost_mode = true;
        world.show_turn(2);
        assert!(viewer.try_recv().is_err());
        assert_eq!(world.stack_place(1, 3, Position::new(100, 100, 7)), 1);
        world.show_removal(&world.departure(3));
        assert_eq!(seen(&mut viewer), "-1");
    }
}
