//! Health and mana of the companions in the party list of the client.
//!
//! C++ side: `Party::updatePlayerStatus`, `updatePlayerHealth` and
//! `updatePlayerMana` (`creatures/players/grouping/party.cpp`). Instead of a call
//! for each change, what each player was told is compared with how it is.

use std::collections::HashMap;

use crate::creatures::creature::Creature;
use crate::game::game::{GameWorld, WorldToPlayerMessage};
use crate::utils::definitions::CreatureId;

/// In ticks.
const INTERVAL: u64 = 4;

/// What a player was told about a companion, or a summon of it. The mana is
/// only of the players.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Seen {
    shown: bool,
    health: u8,
    mana: Option<u8>,
}

/// By who sees and who is seen.
#[derive(Debug, Default)]
pub struct PartyLists(HashMap<(CreatureId, CreatureId), Seen>);

fn percent(now: i64, max: i64) -> u8 {
    let max = max.max(1);
    ((now.clamp(0, max) * 100 + max - 1) / max) as u8
}

fn near(one: &Creature, other: &Creature) -> bool {
    let most = crate::config::get_unsigned("partyListMaxDistance");
    let (one, other) = (one.position, other.position);
    most == 0 || u64::from(one.x.abs_diff(other.x).max(one.y.abs_diff(other.y))) <= most
}

fn seen_now(world: &GameWorld) -> HashMap<(CreatureId, CreatureId), Seen> {
    let mut all = HashMap::new();
    for party in world.parties.values() {
        for &viewer in &party.members {
            let Some(from) = world.creatures.get(&viewer) else { continue };
            for &member in party.members.iter().filter(|&&member| member != viewer) {
                let Some(creature) = world.creatures.get(&member) else { continue };
                let shown = near(from, creature);
                let summons = creature.summons.iter().filter_map(|id| world.creatures.get(id));
                for one in std::iter::once(creature).chain(summons) {
                    let health = percent(one.health.into(), one.health_max.into());
                    let mana = (one.id == member).then(|| percent(one.mana.into(), one.mana_max.into()));
                    all.insert((viewer, one.id), Seen { shown, health, mana });
                }
            }
        }
    }
    all
}

/// Tell each player what changed in the list. Called every tick.
pub fn update(world: &mut GameWorld) {
    if world.tick_count % INTERVAL != 0 || (world.parties.is_empty() && world.party_lists.0.is_empty()) {
        return;
    }
    let now = seen_now(world);
    let before = std::mem::take(&mut world.party_lists.0);
    for (&(viewer, id), seen) in &now {
        let old = before.get(&(viewer, id));
        // Far companions only have their bars hidden.
        let told = old.is_none_or(|old| old != seen) && (seen.shown || old.is_some_and(|old| old.shown));
        let Some(creature) = world.creatures.get(&id).filter(|_| told) else { continue };
        world.send_to_player(viewer, WorldToPlayerMessage::PartyMember {
            creature: Box::new(creature.clone()),
            shown: seen.shown,
            health: seen.health,
            mana: seen.mana,
        });
    }
    for ((viewer, id), _) in before.iter().filter(|(pair, seen)| seen.shown && !now.contains_key(pair)) {
        let Some(creature) = world.creatures.get(id) else { continue };
        world.send_to_player(*viewer, WorldToPlayerMessage::PartyMember {
            creature: Box::new(creature.clone()),
            shown: false,
            health: percent(creature.health.into(), creature.health_max.into()),
            mana: None,
        });
    }
    world.party_lists.0 = now;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::player::party::Party;
    use crate::creatures::player::Player;
    use crate::enums::creature::CreatureType;
    use crate::utils::definitions::Position;

    #[test]
    fn the_list_tells_only_what_changed() {
        let mut world = GameWorld::default();
        let mut receivers = Vec::new();
        for id in [1, 2] {
            let mut creature = Creature::new(id, format!("Companion {id}"), CreatureType::Player);
            creature.position = Position::new(100, 100, 7);
            (creature.health, creature.health_max) = (100, 100);
            (creature.mana, creature.mana_max) = (100, 100);
            world.creatures.insert(id, creature);
            world.players.insert(id, Player::new(id, id));
            let (sender, receiver) = tokio::sync::mpsc::unbounded_channel();
            world.player_senders.insert(id, sender);
            receivers.push(receiver);
        }
        let mut party = Party::new(1);
        party.members.push(2);
        world.parties.insert(1, party);
        let mut told = |world: &mut GameWorld| {
            update(world);
            match receivers[0].try_recv() {
                Ok(WorldToPlayerMessage::PartyMember { creature, shown, health, mana }) => {
                    Some((creature.id, shown, health, mana))
                }
                _ => None,
            }
        };
        assert_eq!(told(&mut world), Some((2, true, 100, Some(100))));
        assert_eq!(told(&mut world), None);
        world.creatures.get_mut(&2).expect("creature").health = 1;
        assert_eq!(told(&mut world), Some((2, true, 1, Some(100))));
        world.parties.clear();
        assert_eq!(told(&mut world), Some((2, false, 1, None)));
        assert_eq!(told(&mut world), None);
    }
}
