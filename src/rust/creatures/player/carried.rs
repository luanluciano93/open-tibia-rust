//! What the player carries: item counts, money and the balances the client
//! shows (0xEE). Containers inside containers count too.

use std::collections::BTreeMap;

use crate::creatures::player::Player;
use crate::enums::item::ItemAttribute;
use crate::enums::network::Resource;
use crate::items::container::Container;
use crate::items::item::Item;
use crate::items::item_type::get_item_type;

pub(crate) const ITEM_GOLD_COIN: u16 = 3031;
pub(crate) const ITEM_PLATINUM_COIN: u16 = 3035;
pub(crate) const ITEM_CRYSTAL_COIN: u16 = 3043;
const ITEM_FORGE_SLIVER: u16 = 37109;
const ITEM_FORGE_CORE: u16 = 37110;
/// The loot pouch.
pub(crate) const GOLD_POUCH: u16 = 23721;
pub(super) const ITEM_LESSER_FRAGMENT: u16 = 46625;
pub(super) const ITEM_GREATER_FRAGMENT: u16 = 46626;

fn coin_value(item_id: u16) -> u64 {
    match item_id {
        ITEM_GOLD_COIN => 1,
        ITEM_PLATINUM_COIN => 100,
        ITEM_CRYSTAL_COIN => 10_000,
        _ => 0,
    }
}

pub(crate) fn visit<'a>(items: impl Iterator<Item = &'a Item>, visitor: &mut impl FnMut(&Item)) {
    for item in items {
        visitor(item);
        if let Some(container) = &item.container {
            visit(container.items.iter(), visitor);
        }
    }
}

/// C++ `Item::hasMarketAttributes`: as good as new and bound to nobody.
pub(crate) fn has_market_attributes(item: &Item) -> bool {
    let Some(it) = get_item_type(item.type_id) else { return false };
    let full_duration = [0, i64::from(it.decay_time) * 1000];
    (item.charges == 0 || item.charges == it.charges)
        && full_duration.contains(&i64::from(item.duration))
        && !item.has_imbuements()
        && item.get_attribute_int(ItemAttribute::Store).unwrap_or(0) <= 0
        && item.get_owner_id() == 0
}

/// Where the container of an open window is.
#[derive(Clone, Copy)]
enum Place {
    Slot(u8),
    /// In the container of another window, at this index.
    Inside(u8, usize),
    /// In a container without a window.
    Closed,
}

fn collect_marked(container: &mut Container, place: Place, found: &mut Vec<(u8, Place, Vec<Item>)>) {
    let cid = container.parent_cid.take();
    for (index, item) in container.items.iter_mut().enumerate() {
        if let Some(inner) = item.container.as_mut() {
            let place = cid.map_or(Place::Closed, |cid| Place::Inside(cid, index));
            collect_marked(inner, place, found);
        }
    }
    if let Some(cid) = cid {
        found.push((cid, place, container.items.clone()));
    }
}

/// Take up to `missing` units of `item_id` out of `item`; true when it is used up.
pub(crate) fn take_from(item: &mut Item, item_id: u16, missing: &mut u32) -> bool {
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

fn fill_stacks(item: &mut Item, item_id: u16, stack: u32, left: &mut u32) {
    if item.type_id == item_id {
        let units = stack.saturating_sub(u32::from(item.count)).min(*left);
        item.count += units as u16;
        *left -= units;
    }
    if let Some(container) = &mut item.container {
        for inner in &mut container.items {
            fill_stacks(inner, item_id, stack, left);
        }
    }
}

/// New stacks go at the end: the open windows find their container by order.
fn fill_free_slots(item: &mut Item, item_id: u16, stack: u32, left: &mut u32) {
    let Some(container) = &mut item.container else { return };
    while *left > 0 && container.items.len() < usize::from(container.max_size) {
        let units = (*left).min(stack);
        container.items.push(Item::from_type(item_id, units as u16));
        *left -= units;
    }
    for inner in &mut container.items {
        fill_free_slots(inner, item_id, stack, left);
    }
}

impl Player {
    pub(crate) fn visit_carried(&self, mut visitor: impl FnMut(&Item)) {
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

    /// C++ `Player::getInventoryItemsId`: how many of each item and tier.
    pub fn carried_by_tier(&self) -> BTreeMap<(u16, u8), u32> {
        let mut counts = BTreeMap::new();
        self.visit_carried(|item| {
            if item.type_id == Self::STORE_INBOX_ITEM_ID {
                return;
            }
            let count = counts.entry((item.type_id, item.tier)).or_insert(0u32);
            *count = count.saturating_add(u32::from(item.count.max(1)));
        });
        counts
    }

    /// C++ `Player::getMoney`: the coins, without the bank.
    pub fn carried_money(&self) -> u64 {
        let mut money = 0u64;
        self.visit_carried(|item| {
            money += coin_value(item.type_id) * u64::from(item.count.max(1));
        });
        money
    }

    /// Open windows of the inventory, the ones closest to it first. Of two
    /// windows of the same container only the first counts.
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
        let mut seen = std::collections::HashSet::new();
        windows.retain(|(_, cid)| {
            let window = &self.open_containers[cid];
            seen.insert((window.inventory_slot, window.parent_cid, window.parent_index))
        });
        windows.into_iter().map(|(_, cid)| cid).collect()
    }

    fn window_owner(&mut self, cid: u8) -> Option<&mut Item> {
        let window = self.open_containers.get(&cid)?;
        match (window.inventory_slot, window.parent_cid, window.parent_index) {
            (Some(slot), _, _) => self.inventory.get_mut(usize::from(slot))?.as_mut(),
            (None, Some(parent), Some(index)) => {
                self.open_containers.get_mut(&parent)?.items.get_mut(index)
            }
            _ => None,
        }
    }

    /// An open window is a copy of its container. Write what changed in the
    /// windows back to the inventory, and mark each container with its window
    /// so that [`Self::reload_open_windows`] finds it wherever it goes.
    pub(crate) fn store_open_windows(&mut self) {
        for cid in self.held_windows().into_iter().rev() {
            let items = self.open_containers[&cid].items.clone();
            if let Some(container) = self.window_owner(cid).and_then(|item| item.container.as_mut()) {
                container.items = items;
                container.parent_cid = Some(cid);
            }
        }
    }

    /// The other way round, after the inventory changed. The windows of the
    /// containers that are gone go to `lost_windows`.
    pub(crate) fn reload_open_windows(&mut self) {
        let twins = self.twin_windows();
        let mut found = Vec::new();
        for (slot, item) in self.inventory.iter_mut().enumerate() {
            if let Some(container) = item.as_mut().and_then(|item| item.container.as_mut()) {
                collect_marked(container, Place::Slot(slot as u8), &mut found);
            }
        }
        let mut lost = self.held_windows();
        for (cid, place, items) in found {
            let Some(window) = self.open_containers.get_mut(&cid) else { continue };
            (window.inventory_slot, window.parent_cid, window.parent_index) = match place {
                Place::Slot(slot) => (Some(slot), None, None),
                Place::Inside(parent, index) => (None, Some(parent), Some(index)),
                Place::Closed => continue,
            };
            window.items = items;
            lost.retain(|&other| other != cid);
        }
        for cid in lost {
            self.open_containers.remove(&cid);
            self.lost_windows.push(cid);
        }
        let lost = self.update_twins(&twins);
        self.lost_windows.extend(lost);
        self.settle_windows();
    }

    /// Run `change` on the inventory with the open windows in step.
    pub(crate) fn change_held<R>(&mut self, change: impl FnOnce(&mut Self) -> R) -> R {
        self.store_open_windows();
        let result = change(self);
        self.reload_open_windows();
        result
    }

    /// Remove `count` units, or nothing at all when there are not enough.
    pub fn remove_carried_items(&mut self, item_id: u16, count: u32) -> bool {
        self.change_held(|player| player.take_carried(item_id, count))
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

    /// Put `count` units in the stacks and containers the player carries, or
    /// nothing at all when there is no room.
    pub fn add_carried_items(&mut self, item_id: u16, count: u32) -> bool {
        self.store_open_windows();
        let stack = crate::items::item_type::get_item_type(item_id)
            .filter(|it| it.is_stackable())
            .map_or(1, |it| u32::from(it.max_stack_size().max(1)));
        let mut stored = self.inventory.clone();
        let mut left = count;
        if stack > 1 {
            for item in stored.iter_mut().flatten() {
                fill_stacks(item, item_id, stack, &mut left);
            }
        }
        for item in stored.iter_mut().flatten() {
            fill_free_slots(item, item_id, stack, &mut left);
        }
        if left == 0 {
            self.inventory = stored;
        }
        self.reload_open_windows();
        left == 0
    }

    /// Pay with the carried coins first and the bank for the rest (C++
    /// `Game::removeMoney` with `useBalance`). Nothing is taken when the player
    /// does not have it all.
    pub fn pay_with_bank(&mut self, amount: u64) -> bool {
        self.change_held(|player| player.pay(amount))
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
                let left = self.place_money(paid - due);
                self.floor_drops.extend(left);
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
            Resource::PreyCards => u64::from(self.prey_cards),
            Resource::TaskHunting => self.task_points,
            Resource::ForgeDust => self.forge.dust,
            Resource::ForgeSliver => item_and_stash(ITEM_FORGE_SLIVER),
            Resource::ForgeCores => item_and_stash(ITEM_FORGE_CORE),
            Resource::LunarAscensionOrbs => {
                item(super::systems::proficiency_shape::ITEM_LUNAR_ASCENSION_ORB)
            }
            Resource::LesserFragment => item_and_stash(ITEM_LESSER_FRAGMENT),
            Resource::GreaterFragment => item_and_stash(ITEM_GREATER_FRAGMENT),
            Resource::BountyPoints => u64::from(self.bounty_tasks.points),
            Resource::SoulSealsPoints => self.soulseal_points,
            Resource::LesserGems => self.wheel_gem_id(0).map_or(0, item),
            Resource::RegularGems => self.wheel_gem_id(1).map_or(0, item),
            Resource::GreaterGems => self.wheel_gem_id(2).map_or(0, item),
            Resource::GuildBank | Resource::NpcTradeCurrency => 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn player_with(items: &[(u16, u16)]) -> Player {
        crate::items::item_type::use_item_types([3031, 3035, 3043].map(|id| {
            let mut coin = crate::items::item_type::ItemType { id, ..Default::default() };
            (coin.flags.pickupable, coin.flags.stackable) = (true, true);
            coin
        }));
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
