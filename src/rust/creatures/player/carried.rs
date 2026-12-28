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

    /// Remove `count` units, or nothing at all when there are not enough.
    pub fn remove_carried_items(&mut self, item_id: u16, count: u32) -> bool {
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
        let carried = self.carried_money();
        if carried.saturating_add(self.balance) < amount {
            return false;
        }
        if amount >= carried {
            for coin in [ITEM_GOLD_COIN, ITEM_PLATINUM_COIN, ITEM_CRYSTAL_COIN] {
                self.remove_carried_items(coin, self.carried_item_count(coin));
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
            self.remove_carried_items(coin, coins as u32);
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
