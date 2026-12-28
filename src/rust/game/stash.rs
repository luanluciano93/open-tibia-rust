//! Supply stash: storing and withdrawing.
//!
//! C++ side: `Game::playerStowItem`, `Game::playerStashWithdraw` and `Player::stowItem`.

use crate::creatures::player::Player;
use crate::game::game::{GameWorld, WorldToPlayerMessage};
use crate::items::item::Item;
use crate::items::item_type::get_item_type;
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

impl Player {
    /// Whether a client position points to something the player carries, and
    /// not to the window of the depot.
    fn is_carried_position(&self, position: Position) -> bool {
        if position.x != 0xFFFF {
            return false;
        }
        if position.y & 0x40 == 0 {
            return true;
        }
        let cid = (position.y & 0x0F) as u8;
        self.open_containers
            .get(&cid)
            .is_some_and(|window| window.held_by_player)
    }

    /// How many units are at `position`.
    fn count_at(&self, position: Position, item_id: u16) -> u32 {
        if position.x != 0xFFFF {
            return 0;
        }
        let item = if position.y & 0x40 == 0 {
            self.inventory.get(usize::from(position.y)).and_then(Option::as_ref)
        } else {
            self.open_containers
                .get(&((position.y & 0x0F) as u8))
                .and_then(|window| window.items.get(usize::from(position.z)))
        };
        item.filter(|item| item.type_id == item_id)
            .map_or(0, |item| u32::from(item.count.max(1)))
    }

    /// Move up to `count` units to the stash; returns how many went.
    fn stow(&mut self, item_id: u16, count: u32, carried: bool) -> u32 {
        let available = if carried {
            self.carried_item_count(item_id)
        } else {
            count_loose(&self.depot_items, item_id) + count_loose(&self.depot_inbox.items, item_id)
        };
        let count = count.min(available);
        if count == 0 {
            return 0;
        }
        if carried {
            self.remove_carried_items(item_id, count);
        } else {
            let mut missing = count;
            take_loose(&mut self.depot_items, item_id, &mut missing);
            take_loose(&mut self.depot_inbox.items, item_id, &mut missing);
            // The window of the depot is a copy.
            let mut missing = count;
            for window in self.open_containers.values_mut() {
                if !window.held_by_player && window.position.is_none() && window.parent_cid.is_none() {
                    take_loose(&mut window.items, item_id, &mut missing);
                }
            }
        }
        self.add_item_on_stash(item_id, count);
        count
    }
}

impl GameWorld {
    fn is_near_depot_box(&self, player_id: CreatureId) -> bool {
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
            crate::game::item_system::handle_refresh_container(self, player_id, cid);
        }
        for slot in 1..=10u8 {
            let Some(player) = self.players.get(&player_id) else { return };
            let item = player.inventory[usize::from(slot)].clone();
            self.send_to_player(player_id, WorldToPlayerMessage::InventoryUpdate { slot, item });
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
                    u16::from_le_bytes([data[2], data[3]]),
                    data[4],
                );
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
        if action == STOW_CONTAINER || !is_stowable(item_id) {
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
        crate::game::game::send_stats_update(self, player_id);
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

    fn withdraw_from_stash(&mut self, player_id: CreatureId, item_id: u16, count: u32) {
        let Some(it) = get_item_type(item_id) else { return };
        let Some(player) = self.players.get(&player_id) else { return };
        if count == 0 {
            return;
        }
        let available = player.get_stash_item_count(item_id);
        if available == 0 {
            self.send_text_message(player_id, MESSAGE_FAILURE, "Sorry, not possible.");
            return;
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
        let Some(player) = self.players.get_mut(&player_id) else { return };
        let room = u32::from(player.depot_inbox.max_size)
            .saturating_sub(player.depot_inbox.items.len() as u32)
            .saturating_mul(stack);
        // What does not fit stays in the stash.
        let count = count.min(room);
        if count == 0 || !player.withdraw_item(item_id, count) {
            return;
        }
        let mut left = count;
        while left > 0 {
            let units = left.min(stack);
            player.depot_inbox.items.push(Item::from_type(item_id, units as u16));
            left -= units;
        }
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
}
