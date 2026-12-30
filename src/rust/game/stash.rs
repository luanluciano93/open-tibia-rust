//! Supply stash: storing and withdrawing.
//!
//! C++ side: `Game::playerStowItem`, `Game::playerStashWithdraw` and `Player::stowItem`.

use std::collections::BTreeMap;

use crate::creatures::player::Player;
use crate::game::depot_search::is_searched;
use crate::game::game::GameWorld;
use crate::game::quick_loot::Collected;
use crate::game::stance_system::send_packet;
use crate::game::store_items::is_store_item;
use crate::items::item::Item;
use crate::items::item_type::get_item_type;
use crate::server::protocol::protocolgame::send;
use crate::utils::definitions::{CreatureId, Position};

const MESSAGE_EVENT_ADVANCE: u8 = 19;
const MESSAGE_FAILURE: u8 = 21;
const MESSAGE_STATUS: u8 = 22;

const STOW_ITEM: u8 = 0;
const STOW_CONTAINER: u8 = 1;
const STOW_STACK: u8 = 2;
const WITHDRAW: u8 = 3;

const DEPOT_BOX_RANGE: i32 = 1;

/// The stash only keeps an id and an amount, so nothing with more than that goes in.
fn is_stowable(item_id: u16) -> bool {
    get_item_type(item_id).is_some_and(|it| it.is_stackable() && it.ware_id != 0)
}

/// Take `count` units out of the depot chest or the inbox.
fn take_loose(items: &mut Vec<Item>, item_id: u16, missing: &mut u32) {
    items.retain_mut(|item| {
        if *missing == 0 || item.type_id != item_id {
            return true;
        }
        let units = u32::from(item.count.max(1));
        let taken = units.min(*missing);
        *missing -= taken;
        item.count = (units - taken) as u16;
        taken < units
    });
}

fn count_loose(items: &[Item], item_id: u16) -> u32 {
    items
        .iter()
        .filter(|item| item.type_id == item_id)
        .map(|item| u32::from(item.count.max(1)))
        .sum()
}

/// Take what the stash accepts out of a container, up to `left` units.
fn take_stowable(items: &mut Vec<Item>, left: &mut u32, taken: &mut BTreeMap<u16, u32>) {
    items.retain_mut(|item| {
        if let Some(inside) = &mut item.container {
            take_stowable(&mut inside.items, left, taken);
            return true;
        }
        if *left == 0 || !is_stowable(item.type_id) || item.has_owner() || is_store_item(item) {
            return true;
        }
        let units = u32::from(item.count.max(1));
        let some = units.min(*left);
        *left -= some;
        *taken.entry(item.type_id).or_default() += some;
        item.count = (units - some) as u16;
        some < units
    });
}

impl Player {
    /// Whether a client position points to something the player carries, and
    /// not to the window of the depot.
    fn is_carried_position(&self, position: Position) -> bool {
        if position.x != 0xFFFF {
            return false;
        }
        let Some(cid) = position.window() else { return true };
        self.open_containers.get(&cid).is_some_and(|window| window.held_by_player)
    }

    /// How many units are at `position`.
    fn count_at(&self, position: Position, item_id: u16) -> u32 {
        if position.x != 0xFFFF {
            return 0;
        }
        let item = match position.window() {
            None => self.inventory.get(usize::from(position.y)).and_then(Option::as_ref),
            Some(cid) => {
                let window = self.open_containers.get(&cid);
                window.and_then(|window| window.items.get(window.index_of_slot(position.z)))
            }
        };
        item.filter(|item| item.type_id == item_id)
            .map_or(0, |item| u32::from(item.count.max(1)))
    }

    /// Move up to `count` units to the stash; returns how many went.
    fn stow(&mut self, item_id: u16, count: u32, carried: bool) -> u32 {
        let available = if carried {
            self.carried_item_count(item_id)
        } else {
            self.depot().map(|items| count_loose(items, item_id)).sum::<u32>() + count_loose(&self.depot_inbox.items, item_id)
        };
        let count = count.min(available);
        if count == 0 {
            return 0;
        }
        if carried {
            self.remove_carried_items(item_id, count);
        } else {
            let mut missing = count;
            self.depot_mut().for_each(|items| take_loose(items, item_id, &mut missing));
            take_loose(&mut self.depot_inbox.items, item_id, &mut missing);
            self.refresh_depot_windows();
        }
        self.add_item_on_stash(item_id, count);
        count
    }
}

impl GameWorld {
    pub(crate) fn is_near_depot_box(&self, player_id: CreatureId) -> bool {
        let Some(position) = self.creatures.get(&player_id).map(|c| c.position) else {
            return false;
        };
        let map = self.map.read();
        (-DEPOT_BOX_RANGE..=DEPOT_BOX_RANGE).any(|dx| {
            (-DEPOT_BOX_RANGE..=DEPOT_BOX_RANGE).any(|dy| {
                let x = i32::from(position.x) + dx;
                let y = i32::from(position.y) + dy;
                let near = Position::new(x as u16, y as u16, position.z);
                map.get_tile(&near).is_some_and(|tile| {
                    tile.items.iter().any(|item| {
                        get_item_type(item.type_id).is_some_and(|it| it.flags.depot)
                    })
                })
            })
        })
    }

    /// Send again every open window of the player's own containers.
    pub(crate) fn refresh_held_windows(&mut self, player_id: CreatureId) {
        let windows: Vec<u8> = self
            .players
            .get(&player_id)
            .map(|player| {
                let held = player.open_containers.iter().filter(|(_, window)| window.held_by_player);
                held.map(|(&cid, _)| cid).collect()
            })
            .unwrap_or_default();
        for cid in windows {
            self.refresh_container(player_id, cid);
        }
        for slot in 1..=10u8 {
            self.refresh_slot(player_id, slot);
        }
    }

    fn dispatch_stash_event(&self, name: &str, player_id: CreatureId, args: [mlua::Value; 2]) {
        let Some(lua) = self.lua.as_ref() else { return };
        let player = crate::lua::event_dispatch::make_player_ref_pub(lua, player_id);
        let [first, second] = args;
        crate::lua::event_dispatch::dispatch_event_callback(lua, name, &[player, first, second]);
    }

    pub(crate) fn handle_stash_action(&mut self, player_id: CreatureId, action: u8, data: Vec<u8>) {
        match action {
            WITHDRAW if data.len() >= 6 => {
                let item_id = u16::from_le_bytes([data[0], data[1]]);
                let count = u32::from_le_bytes([data[2], data[3], data[4], data[5]]);
                self.withdraw_from_stash(player_id, item_id, count);
            }
            STOW_ITEM | STOW_CONTAINER | STOW_STACK if data.len() >= 8 => {
                let position = Position::new(
                    u16::from_le_bytes([data[0], data[1]]),
                    u16::from_le_bytes([data[2], data[3]]) & if data[..2] == [0xFF, 0xFF] { 0xFF } else { u16::MAX },
                    data[4],
                );
                let position = if is_searched(&position) { self.place_searched(player_id, position) } else { Some(position) };
                let Some(position) = position else {
                    return self.send_text_message(player_id, MESSAGE_FAILURE, "Sorry, not possible.");
                };
                let item_id = u16::from_le_bytes([data[5], data[6]]);
                let count = data.get(8).copied().unwrap_or(1);
                self.stow_item(player_id, action, position, item_id, u32::from(count));
            }
            _ => tracing::debug!("Unknown stash action: {action}"),
        }
    }

    fn stow_item(
        &mut self,
        player_id: CreatureId,
        action: u8,
        position: Position,
        item_id: u16,
        count: u32,
    ) {
        if !self.is_near_depot_box(player_id) {
            self.send_text_message(
                player_id,
                MESSAGE_FAILURE,
                "You need to be close to the deposit box to stow items.",
            );
            return;
        }
        let Some(player) = self.players.get_mut(&player_id) else { return };
        if !player.is_premium() {
            self.send_text_message(player_id, MESSAGE_FAILURE, "You need a premium account.");
            return;
        }
        if get_item_type(item_id).is_some_and(|it| it.is_container()) {
            if action == STOW_STACK {
                self.send_text_message(player_id, MESSAGE_FAILURE, "You cannot stow containers.");
            } else {
                self.stow_container(player_id, position, item_id);
            }
            return;
        }
        if !is_stowable(item_id) {
            self.send_text_message(player_id, MESSAGE_FAILURE, "This item cannot be stowed here.");
            return;
        }
        let at_position = player.count_at(position, item_id);
        if at_position == 0 {
            return;
        }
        if action == STOW_ITEM && (count == 0 || count > at_position) {
            self.send_text_message(player_id, MESSAGE_FAILURE, "Sorry, not possible.");
            return;
        }
        let limit = crate::config::get_unsigned("stashManageAmount").min(u64::from(u32::MAX)) as u32;
        let wanted = if action == STOW_STACK { limit } else { count.min(limit) };
        let carried = player.is_carried_position(position);
        let stowed = player.stow(item_id, wanted, carried);
        if stowed == 0 {
            return;
        }
        self.refresh_held_windows(player_id);
        if !carried {
            self.send_depot_windows(player_id);
        }
        crate::game::game::send_stats_update(self, player_id);
        self.stowed(player_id, item_id, stowed);
    }

    /// Something was dropped on the stash of the locker.
    pub(crate) fn drop_on_stash(&mut self, player_id: CreatureId, from: Position, item_id: u16, count: u8) {
        if from.x == 0xFFFF {
            self.stow_item(player_id, STOW_ITEM, from, item_id, u32::from(count.max(1)));
        } else {
            self.send_text_message(player_id, MESSAGE_FAILURE, "This item cannot be stowed here.");
        }
    }

    /// What is inside a container the player carries.
    fn stow_container(&mut self, player_id: CreatureId, position: Position, item_id: u16) {
        let limit = crate::config::get_unsigned("stashManageAmount").min(u64::from(u32::MAX)) as u32;
        let taken = self.change_carried(player_id, |player| {
            let path = player.is_carried_position(position).then(|| player.held_path(position)).flatten()?;
            let mut taken = BTreeMap::new();
            player.change_held(|player| {
                player.held_item(&path, item_id)?;
                player.change_item_at(&path, |item| {
                    if let Some(inside) = &mut item.container {
                        let mut left = limit;
                        take_stowable(&mut inside.items, &mut left, &mut taken);
                    }
                });
                Some(())
            })?;
            for (&item_id, &count) in &taken {
                player.add_item_on_stash(item_id, count);
            }
            Some(taken)
        });
        let Some(taken) = taken.flatten() else {
            self.send_text_message(player_id, MESSAGE_FAILURE, "This item cannot be stowed here.");
            return;
        };
        let total = taken.values().sum();
        if total == 0 {
            let text = "There are no stowable items in this container.";
            self.send_text_message(player_id, MESSAGE_FAILURE, text);
            return;
        }
        if total == limit {
            let text = format!("You have reached the maximum stow limit of {limit} items. Try to stow again.");
            self.send_text_message(player_id, MESSAGE_EVENT_ADVANCE, &text);
        }
        self.stowed(player_id, item_id, total);
    }

    fn stowed(&mut self, player_id: CreatureId, item_id: u16, stowed: u32) {
        let text = format!("Stowed {stowed} object{}.", if stowed == 1 { "" } else { "s" });
        self.send_text_message(player_id, MESSAGE_STATUS, &text);
        if let Some(lua) = self.lua.as_ref() {
            let item = crate::lua::event_dispatch::make_stowed_item_ref(lua, item_id, stowed);
            self.dispatch_stash_event(
                "playerOnStowItem",
                player_id,
                [item, mlua::Value::Integer(i64::from(stowed))],
            );
        }
    }

    fn stash_dialog(&self, player_id: CreatureId, text: &str) {
        send_packet(self, player_id, |msg| send::send_message_dialog(msg, text));
    }

    fn withdraw_from_stash(&mut self, player_id: CreatureId, item_id: u16, count: u32) {
        let Some(it) = get_item_type(item_id) else { return };
        let Some(player) = self.players.get(&player_id) else { return };
        if count == 0 {
            return;
        }
        let free = player.get_free_capacity();
        if free < 100 {
            self.send_text_message(player_id, MESSAGE_FAILURE, "You do not have enough capacity.");
            return;
        }
        let available = player.get_stash_item_count(item_id);
        if available == 0 {
            self.send_text_message(player_id, MESSAGE_FAILURE, "Sorry, not possible.");
            return self.send_open_stash(player_id);
        }
        let limit = crate::config::get_unsigned("stashManageAmount").min(u64::from(u32::MAX)) as u32;
        if count > limit {
            self.send_text_message(
                player_id,
                MESSAGE_EVENT_ADVANCE,
                &format!("You can only withdraw up to {limit} items at a time from the stash."),
            );
        }
        let count = count.min(available).min(limit);
        let stack = if it.is_stackable() { u32::from(it.max_stack_size().max(1)) } else { 1 };
        let bearable = u32::try_from(free).unwrap_or(0) / it.weight.max(1);
        if bearable == 0 {
            self.stash_dialog(player_id, "Not enough capacity. You could not retrieve any items.");
            return;
        }
        // What does not fit stays in the stash.
        let taken = self.change_carried(player_id, |player| {
            player.change_held(|player| {
                let wanted = count.min(bearable);
                let mut left = wanted;
                while left > 0 {
                    let units = left.min(stack);
                    let mut item = Item::from_type(item_id, units as u16);
                    let missed = match player.collect(&mut item, false) {
                        Collected::All => 0,
                        _ => u32::from(item.count),
                    };
                    left -= units - missed.min(units);
                    if missed > 0 {
                        break;
                    }
                }
                let taken = wanted - left;
                (taken > 0 && player.withdraw_item(item_id, taken)).then_some(taken)
            })
        });
        let Some(count) = taken.flatten() else {
            self.stash_dialog(player_id, "Not enough space. You could not retrieve any items.");
            return;
        };
        self.dispatch_stash_event(
            "playerOnStashWithdraw",
            player_id,
            [mlua::Value::Integer(i64::from(item_id)), mlua::Value::Integer(i64::from(count))],
        );
        self.send_open_stash(player_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_only_what_is_asked_from_loose_stacks() {
        let mut items = vec![
            Item::from_type_with_id(0, 3031, 60),
            Item::from_type_with_id(0, 3035, 5),
            Item::from_type_with_id(0, 3031, 60),
        ];
        let mut missing = 100;
        take_loose(&mut items, 3031, &mut missing);
        assert_eq!(missing, 0);
        assert_eq!(count_loose(&items, 3031), 20);
        assert_eq!(count_loose(&items, 3035), 5);
    }

    #[test]
    fn a_container_is_emptied_and_what_is_withdrawn_goes_to_the_backpack() {
        use crate::items::container::Container;
        use crate::items::item_type::{use_item_types, ItemType};
        const PLAYER: CreatureId = 1;
        const BAG: u16 = 63_101;
        const BONE: u16 = 63_102;
        let mut bone = ItemType { id: BONE, weight: 10, ware_id: BONE, ..ItemType::default() };
        bone.flags.stackable = true;
        let mut bag = ItemType { id: BAG, max_items: 2, ..ItemType::default() };
        bag.flags.container = true;
        use_item_types([bone, bag]);

        let mut world = GameWorld::new(tokio::sync::mpsc::unbounded_channel().1);
        let mut player = Player::new(PLAYER, PLAYER);
        player.capacity = 10_000;
        let mut backpack = Item::from_type(BAG, 1);
        let mut inside = Container::new(BAG.into(), 2);
        inside.items = vec![Item::from_type(BONE, 100), Item::from_type(BONE, 30)];
        backpack.container = Some(Box::new(inside));
        player.inventory[3] = Some(backpack);
        world.players.insert(PLAYER, player);

        world.stow_container(PLAYER, Position::new(0xFFFF, 3, 0), BAG);
        let player = |world: &GameWorld| {
            let player = &world.players[&PLAYER];
            (player.get_stash_item_count(BONE), player.carried_item_count(BONE))
        };
        assert_eq!(player(&world), (130, 0));
        world.withdraw_from_stash(PLAYER, BONE, 120);
        assert_eq!(player(&world), (10, 120));

        // Again with the backpack open.
        let held = world.players[&PLAYER].inventory[3].as_ref().unwrap();
        let mut window = held.container.as_deref().unwrap().clone();
        (window.item_id, window.inventory_slot) = (BAG.into(), Some(3));
        window.parent_cid = None;
        world.players.get_mut(&PLAYER).unwrap().open_containers.insert(0, window);
        world.withdraw_from_stash(PLAYER, BONE, 5);
        world.players.get_mut(&PLAYER).unwrap().change_held(|_| {});
        assert_eq!(player(&world), (5, 125));
    }
}
