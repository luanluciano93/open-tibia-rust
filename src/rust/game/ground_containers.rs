//! Containers lying on the ground: who may open them, and the windows that show
//! them.
//!
//! The items are in `Map::ground_items`. An open window is a copy, so whoever
//! changes a tile calls [`refresh_windows`] for the other viewers.

use crate::game::game::{GameWorld, WorldToPlayerMessage};
use crate::game::item_system::{send_container_diff, send_open_container};
use crate::items::container::{Container, ContainerId};
use crate::items::item::{Item, ItemAttribute};
use crate::utils::definitions::{CreatureId, Position};

pub fn corpse_owner(item: &Item) -> CreatureId {
    item.get_attribute_int(ItemAttribute::CorpseOwner).unwrap_or(0) as CreatureId
}

/// C++ `Player::canOpenCorpse`: the owner, and the owner's party.
pub fn can_open_corpse(world: &GameWorld, player_id: CreatureId, owner: CreatureId) -> bool {
    if owner == 0 || owner == player_id {
        return true;
    }
    let party = world
        .players
        .get(&player_id)
        .and_then(|player| player.party_id)
        .and_then(|id| world.parties.get(&id));
    party.is_some_and(|party| party.leader == owner || party.members.contains(&owner))
}

/// The container a window shows, `None` once it is gone.
fn current<'a>(windows: &'a [(u8, Container)], root: Option<&'a Item>, window: &Container) -> Option<&'a Item> {
    match (window.parent_cid, window.parent_index) {
        (Some(parent), Some(index)) => {
            let (_, parent) = windows.iter().find(|(cid, _)| *cid == parent)?;
            parent.items.get(index).filter(|item| u32::from(item.type_id) == window.item_id)
        }
        _ => root,
    }
}

/// Bring the windows of a tile up to date, and close those whose container left.
pub fn refresh_windows(world: &mut GameWorld, position: Position) {
    let viewers: Vec<CreatureId> = world
        .players
        .iter()
        .filter(|(_, player)| {
            player.open_containers.values().any(|window| window.position == Some(position))
        })
        .map(|(&id, _)| id)
        .collect();
    for player_id in viewers {
        refresh_viewer(world, player_id, position);
    }
}

fn refresh_viewer(world: &mut GameWorld, player_id: CreatureId, position: Position) {
    let Some(player) = world.players.get(&player_id) else {
        return;
    };
    let mut windows: Vec<(u8, Container)> = player
        .open_containers
        .iter()
        .filter(|(_, window)| window.position == Some(position))
        .map(|(&cid, window)| (cid, window.clone()))
        .collect();
    // Parents first: a child is found inside its parent.
    windows.sort_by_key(|(_, window)| window.depth);

    let mut updated: Vec<(u8, Container)> = Vec::new();
    let mut closed = Vec::new();
    let mut changed = Vec::new();
    {
        let map = world.map.read();
        for (cid, window) in windows {
            // Browse field has no item behind it.
            if window.ground_slot == 0 && window.parent_cid.is_none() {
                continue;
            }
            let root = map.ground_items.get(&position, window.ground_slot);
            let items = current(&updated, root, &window)
                .and_then(|item| Some((item.type_id, item.container.as_ref()?.items.clone())));
            match items {
                Some((type_id, items)) => {
                    let mut after = window.clone();
                    after.items = items;
                    if window.parent_cid.is_none() {
                        after.item_id = u32::from(type_id);
                    }
                    changed.push((cid, window, after.clone()));
                    updated.push((cid, after));
                }
                None => closed.push(cid),
            }
        }
    }
    if let Some(player) = world.players.get_mut(&player_id) {
        for cid in &closed {
            player.open_containers.remove(cid);
        }
        for (cid, window) in updated {
            player.open_containers.insert(cid, window);
        }
    }
    for cid in closed {
        world.send_to_player(player_id, WorldToPlayerMessage::CloseContainer { cid });
    }
    for (cid, before, after) in changed {
        let Ok(id) = ContainerId::try_from(cid) else {
            continue;
        };
        if before.item_id == after.item_id {
            send_container_diff(world, player_id, id, &before, &after);
        } else {
            send_open_container(world, player_id, id, &after);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::player::party::Party;
    use crate::creatures::player::player::Player;

    #[test]
    fn a_corpse_opens_for_its_owner_and_their_party() {
        let mut world = GameWorld::default();
        for id in [1, 2, 3] {
            world.players.insert(id, Player::new(id, id));
        }
        assert!(can_open_corpse(&world, 2, 0));
        assert!(can_open_corpse(&world, 2, 2));
        assert!(!can_open_corpse(&world, 2, 1));

        let mut party = Party::new(1);
        party.members.push(2);
        world.parties.insert(9, party);
        if let Some(player) = world.players.get_mut(&2) {
            player.party_id = Some(9);
        }
        assert!(can_open_corpse(&world, 2, 1));
        assert!(!can_open_corpse(&world, 3, 1));
    }
}
