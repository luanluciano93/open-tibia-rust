//! Containers lying on the ground: who may open them, and the windows that show
//! them.
//!
//! The items are in `Map::ground_items`. An open window is a copy, so whoever
//! changes a tile calls [`refresh_windows`] for the other viewers.

use crate::game::browse_field::{browsed_items, ITEM_BROWSE_FIELD};
use crate::game::game::{GameWorld, WorldToPlayerMessage};
use crate::game::item_system::{send_container_diff, send_open_container};
use crate::game::rewards::REWARD_CORPSE_OWNER;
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

/// The owner of a corpse that nobody looked into yet; the client makes it shine
/// for who may open it (C++ `ContainerSpecial_t::LootHighlight`).
pub(crate) fn loot_owner(corpse: &Item) -> Option<CreatureId> {
    let owner = corpse_owner(corpse);
    let content = corpse.container.as_ref()?;
    let shines = !content.items.is_empty() && !content.loot_seen && owner != REWARD_CORPSE_OWNER;
    (shines && corpse.is_corpse()).then_some(owner)
}

/// C++ `Container::clearLootHighlight`.
pub(crate) fn stop_shining(world: &mut GameWorld, position: Position, slot: u8) {
    let before = world.tile_look(position);
    let mut map = world.map.write();
    let corpse = map.ground_items.get_mut(&position, slot).filter(|item| item.is_corpse());
    let Some(content) = corpse.and_then(|corpse| corpse.container.as_mut()) else { return };
    content.loot_seen = true;
    drop(map);
    world.show_tile_changes(position, &before);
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

/// Close what is on the ground out of the reach of who has walked away.
pub(crate) fn close_far_windows(world: &mut GameWorld, id: CreatureId, from: Position) {
    let Some(player) = world.players.get_mut(&id) else { return };
    let far = |there: Position| there.z != from.z || there.x.abs_diff(from.x).max(there.y.abs_diff(from.y)) > 1;
    // The locker and the reward chest are at a tile, though what is in them is not there.
    let place = |cid: u8| player.root_window(ContainerId(cid)).and_then(|root| root.position.or(root.lies_at));
    let mut closed: Vec<u8> = player.open_containers.keys().copied().filter(|&cid| place(cid).is_some_and(far)).collect();
    closed.sort_unstable();
    for cid in &closed {
        player.open_containers.remove(cid);
    }
    for cid in closed {
        world.send_to_player(id, WorldToPlayerMessage::CloseContainer { cid });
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
            if window.item_id == u32::from(ITEM_BROWSE_FIELD) {
                let after = Container { items: browsed_items(&map, &position), ..window.clone() };
                changed.push((cid, window, after.clone()));
                updated.push((cid, after));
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

    #[test]
    fn who_walks_away_leaves_the_windows_of_the_ground() {
        let mut world = GameWorld::default();
        let mut player = Player::new(1, 1);
        let here = Position::new(100, 100, 7);
        for (cid, position) in [(0, None), (1, Some(here)), (2, Some(Position::new(102, 100, 7)))] {
            player.open_containers.insert(cid, Container { position, ..Container::new(2853, 8) });
        }
        world.players.insert(1, player);
        close_far_windows(&mut world, 1, here);
        let mut open: Vec<u8> = world.players[&1].open_containers.keys().copied().collect();
        open.sort_unstable();
        assert_eq!(open, [0, 1]);
    }
}
