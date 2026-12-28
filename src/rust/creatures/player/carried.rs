//! What the player carries: item counts, money and the balances the client
//! shows (0xEE). Containers inside containers count too.

use crate::creatures::player::Player;
use crate::enums::network::Resource;
use crate::items::item::Item;

const ITEM_GOLD_COIN: u16 = 3031;
const ITEM_PLATINUM_COIN: u16 = 3035;
const ITEM_CRYSTAL_COIN: u16 = 3043;
const ITEM_FORGE_SLIVER: u16 = 37109;
const ITEM_FORGE_CORE: u16 = 37110;
const ITEM_LESSER_FRAGMENT: u16 = 46625;
const ITEM_GREATER_FRAGMENT: u16 = 46626;
/// Task hunting points live in a storage (see `advanced_systems`).
const STORAGE_TASK_HUNTING_POINTS: i32 = 530_100;

fn coin_value(item_id: u16) -> u64 {
    match item_id {
        ITEM_GOLD_COIN => 1,
        ITEM_PLATINUM_COIN => 100,
        ITEM_CRYSTAL_COIN => 10_000,
        _ => 0,
    }
}

fn visit<'a>(items: impl Iterator<Item = &'a Item>, visitor: &mut impl FnMut(&Item)) {
    for item in items {
        visitor(item);
        if let Some(container) = &item.container {
            visit(container.items.iter(), visitor);
        }
    }
}

/// Take up to `missing` units of `item_id` out of `item`; true when it is used up.
fn take_from(item: &mut Item, item_id: u16, missing: &mut u32) -> bool {
    if *missing == 0 {
        return false;
    }
    if item.type_id == item_id {
        let units = u32::from(item.count.max(1));
        if units <= *missing {
            *missing -= units;
            return true;
        }
        item.count = (units - *missing) as u16;
        *missing = 0;
    } else if let Some(container) = &mut item.container {
        container
            .items
            .retain_mut(|inner| !take_from(inner, item_id, missing));
    }
    false
}

impl Player {
    fn visit_carried(&self, mut visitor: impl FnMut(&Item)) {
        visit(self.inventory.iter().flatten(), &mut visitor);
    }

    /// C++ `Player::getItemTypeCount`.
    pub fn carried_item_count(&self, item_id: u16) -> u32 {
        let mut count = 0u32;
        self.visit_carried(|item| {
            if item.type_id == item_id {
                count = count.saturating_add(u32::from(item.count.max(1)));
            }
        });
        count
    }

    /// C++ `Player::getMoney`: the coins, without the bank.
    pub fn carried_money(&self) -> u64 {
        let mut money = 0u64;
        self.visit_carried(|item| {
            money += coin_value(item.type_id) * u64::from(item.count.max(1));
        });
        money
    }

    /// Open windows of the inventory, the ones closest to it first.
    pub(super) fn held_windows(&self) -> Vec<u8> {
        let mut windows: Vec<(usize, u8)> = Vec::new();
        for &cid in self.open_containers.keys() {
            let (mut depth, mut current) = (0, cid);
            while let Some(window) = self.open_containers.get(&current) {
                if window.inventory_slot.is_some() {
                    windows.push((depth, cid));
                    break;
                }
                depth += 1;
                match window.parent_cid {
                    Some(parent) if depth <= self.open_containers.len() => current = parent,
                    _ => break,
                }
            }
        }
        windows.sort_unstable();
        windows.into_iter().map(|(_, cid)| cid).collect()
    }

    /// An open window is a copy of its container. Write what changed in the
    /// windows back to the inventory.
    pub(super) fn store_open_windows(&mut self) {
        for cid in self.held_windows().into_iter().rev() {
            let window = &self.open_containers[&cid];
            let items = window.items.clone();
            let owner = match (window.inventory_slot, window.parent_cid, window.parent_index) {
                (Some(slot), _, _) => self.inventory.get_mut(usize::from(slot)).and_then(Option::as_mut),
                (None, Some(parent), Some(index)) => self
                    .open_containers
                    .get_mut(&parent)
                    .and_then(|parent| parent.items.get_mut(index)),
                _ => None,
            };
            if let Some(container) = owner.and_then(|item| item.container.as_mut()) {
                container.items = items;
            }
        }
    }

    /// The other way round, after the inventory changed. Only loose items may
    /// have come or gone: the containers inside a container keep their order.
    pub(super) fn reload_open_windows(&mut self) {
        let before = self.open_containers.clone();
        for cid in self.held_windows() {
            let window = &before[&cid];
            let mut index = window.parent_index;
            let owner = match (window.inventory_slot, window.parent_cid, window.parent_index) {
                (Some(slot), _, _) => self.inventory.get(usize::from(slot)).and_then(Option::as_ref),
                (None, Some(parent), Some(old_index)) => {
                    let order = before[&parent]
                        .items
                        .iter()
                        .take(old_index)
                        .filter(|item| item.container.is_some())
                        .count();
                    let found = self.open_containers[&parent]
                        .items
                        .iter()
                        .enumerate()
                        .filter(|(_, item)| item.container.is_some())
                        .nth(order);
                    index = found.map(|(index, _)| index);
                    found.map(|(_, item)| item)
                }
                _ => None,
            };
            let items = owner.and_then(|item| item.container.as_ref()).map(|c| c.items.clone());
            if let (Some(items), Some(window)) = (items, self.open_containers.get_mut(&cid)) {
                window.items = items;
                window.parent_index = index;
            }
        }
    }

    /// Remove `count` units, or nothing at all when there are not enough.
    pub fn remove_carried_items(&mut self, item_id: u16, count: u32) -> bool {
        self.store_open_windows();
        let removed = self.take_carried(item_id, count);
        self.reload_open_windows();
        removed
    }

    fn take_carried(&mut self, item_id: u16, count: u32) -> bool {
        if self.carried_item_count(item_id) < count {
            return false;
        }
        let mut missing = count;
        for slot in self.inventory.iter_mut() {
            if slot
                .as_mut()
                .is_some_and(|item| take_from(item, item_id, &mut missing))
            {
                *slot = None;
            }
        }
        true
    }

    /// Pay with the carried coins first and the bank for the rest (C++
    /// `Game::removeMoney` with `useBalance`). Nothing is taken when the player
    /// does not have it all.
    pub fn pay_with_bank(&mut self, amount: u64) -> bool {
        self.store_open_windows();
        let paid = self.pay(amount);
        self.reload_open_windows();
        paid
    }

    fn pay(&mut self, amount: u64) -> bool {
        let carried = self.carried_money();
        if carried.saturating_add(self.balance) < amount {
            return false;
        }
        if amount >= carried {
            for coin in [ITEM_GOLD_COIN, ITEM_PLATINUM_COIN, ITEM_CRYSTAL_COIN] {
                self.take_carried(coin, self.carried_item_count(coin));
            }
            self.balance -= amount - carried;
            return true;
        }
        // Smallest coins first; the last coin broken comes back as change.
        let mut due = amount;
        for coin in [ITEM_GOLD_COIN, ITEM_PLATINUM_COIN, ITEM_CRYSTAL_COIN] {
            let value = coin_value(coin);
            let coins = due
                .div_ceil(value)
                .min(u64::from(self.carried_item_count(coin)));
            self.take_carried(coin, coins as u32);
            let paid = coins * value;
            if paid >= due {
                crate::game::bank_system::gold_to_inventory(self, paid - due);
                break;
            }
            due -= paid;
        }
        true
    }

    /// C++ `ProtocolGame::sendResourceBalance(Resource_t)`. The guild bank is
    /// not the player's: the caller has to look it up.
    pub fn resource_balance(&self, resource: Resource) -> u64 {
        let item = |id| u64::from(self.carried_item_count(id));
        let item_and_stash = |id| item(id) + u64::from(self.get_stash_item_count(id));
        match resource {
            Resource::Bank => self.balance,
            Resource::InventoryMoney => self.carried_money(),
            Resource::PreyCards => self.prey_wildcard.max(0) as u64,
            Resource::TaskHunting => self.get_storage(STORAGE_TASK_HUNTING_POINTS).max(0) as u64,
            Resource::ForgeDust => self.forge.dust,
            // The forge keeps its own counters besides the items.
            Resource::ForgeSliver => self.forge.slivers + item(ITEM_FORGE_SLIVER),
            Resource::ForgeCores => self.forge.cores + item(ITEM_FORGE_CORE),
            Resource::LunarAscensionOrbs => {
                item(super::systems::proficiency_shape::ITEM_LUNAR_ASCENSION_ORB)
            }
            Resource::LesserFragment => item_and_stash(ITEM_LESSER_FRAGMENT),
            Resource::GreaterFragment => item_and_stash(ITEM_GREATER_FRAGMENT),
            Resource::BountyPoints => self.bounty_points,
            Resource::SoulSealsPoints => self.soulseal_points,
            Resource::GuildBank
            | Resource::NpcTradeCurrency
            | Resource::LesserGems
            | Resource::RegularGems
            | Resource::GreaterGems => 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::items::container::Container;

    fn player_with(items: &[(u16, u16)]) -> Player {
        let mut player = Player::new(1, 1);
        let mut backpack = Item::new(2854, 1);
        let mut container = Container::new(2854, 20);
        container.items = items
            .iter()
            .map(|&(id, count)| Item::from_type_with_id(0, id, count))
            .collect();
        backpack.container = Some(Box::new(container));
        player.inventory[3] = Some(backpack);
        player
    }

    #[test]
    fn open_windows_follow_the_inventory() {
        let mut player = player_with(&[(3031, 30), (2853, 1), (2853, 1)]);
        let bags = &mut player.inventory[3].as_mut().unwrap().container.as_mut().unwrap().items;
        for (bag, coins) in bags[1..].iter_mut().zip([10, 20]) {
            let mut inside = Container::new(2853, 8);
            inside.items.push(Item::from_type_with_id(0, 3031, coins));
            bag.container = Some(Box::new(inside));
        }
        let mut window = *player.inventory[3].as_ref().unwrap().container.clone().unwrap();
        window.inventory_slot = Some(3);
        let mut inner = *window.items[2].container.clone().unwrap();
        (inner.parent_cid, inner.parent_index) = (Some(0), Some(2));
        // Something that only the window knows yet.
        inner.items.push(Item::from_type_with_id(0, 3035, 1));
        player.open_containers.insert(0, window);
        player.open_containers.insert(1, inner);

        assert!(player.remove_carried_items(3031, 35));
        assert_eq!((player.carried_item_count(3031), player.carried_item_count(3035)), (25, 1));
        assert_eq!(player.open_containers[&0].items.len(), 2);
        assert_eq!(player.open_containers[&1].parent_index, Some(1));
        assert_eq!(player.open_containers[&1].items.len(), 2);
        // The copies do not bring the coins back.
        assert!(player.pay_with_bank(125));
        assert_eq!(player.carried_money(), 0);
        assert!(player.open_containers[&1].items.is_empty());
    }

    #[test]
    fn counts_and_removes_inside_containers() {
        let mut player = player_with(&[(3031, 30), (3035, 2), (3031, 50)]);
        player.inventory[10] = Some(Item::new(3031, 5));
        assert_eq!(player.carried_item_count(3031), 85);
        assert_eq!(player.carried_money(), 285);
        assert!(!player.remove_carried_items(3031, 86));
        assert_eq!(player.carried_item_count(3031), 85);
        assert!(player.remove_carried_items(3031, 40));
        assert_eq!(player.carried_item_count(3031), 45);
        assert_eq!(player.carried_item_count(3035), 2);
    }

    #[test]
    fn pays_with_coins_then_bank() {
        let mut player = player_with(&[(3031, 50), (3035, 1), (3043, 1)]);
        player.balance = 1_000;
        assert!(player.pay_with_bank(160));
        assert_eq!(
            player.carried_money() + player.balance,
            10_150 + 1_000 - 160
        );
        assert_eq!(
            player.balance, 1_000,
            "the bank is only for what is missing"
        );
        assert!(!player.pay_with_bank(20_000));
        assert_eq!(player.carried_money(), 9_990);
        assert!(player.pay_with_bank(10_000));
        assert_eq!((player.carried_money(), player.balance), (0, 990));
    }

    #[test]
    fn balances_come_from_the_player() {
        let mut player = player_with(&[(53695, 2), (46625, 3), (3035, 4)]);
        player.balance = 7;
        player.forge.dust = 9;
        player.add_item_on_stash(46625, 10);
        assert_eq!(player.resource_balance(Resource::Bank), 7);
        assert_eq!(player.resource_balance(Resource::InventoryMoney), 400);
        assert_eq!(player.resource_balance(Resource::ForgeDust), 9);
        assert_eq!(player.resource_balance(Resource::LunarAscensionOrbs), 2);
        assert_eq!(player.resource_balance(Resource::LesserFragment), 13);
    }
}
