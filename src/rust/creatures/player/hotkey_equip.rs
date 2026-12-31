//! Equipping and taking off with an action bar key (0x77).
//!
//! C++ side: `Game::playerEquipItem`. All or nothing: when something does not
//! fit, the inventory stays as it was.

use crate::creatures::player::equip_rules::NOT_ENOUGH_ROOM;
use crate::creatures::player::Player;
use crate::items::container::Container;
use crate::items::item::Item;
use crate::items::item_type::{get_item_type, ItemType};

const SLOT_BACKPACK: usize = 3;
const SLOT_RIGHT: usize = 5;
const SLOT_LEFT: usize = 6;

/// Slot where the key puts an item of this type.
pub fn slot_of(it: &ItemType) -> usize {
    if it.weapon_type == ItemType::WEAPON_SHIELD {
        return SLOT_RIGHT;
    }
    [
        (ItemType::SLOTP_HEAD, 1),
        (ItemType::SLOTP_NECKLACE, 2),
        (ItemType::SLOTP_ARMOR, 4),
        (ItemType::SLOTP_LEGS, 7),
        (ItemType::SLOTP_FEET, 8),
        (ItemType::SLOTP_RING, 9),
        (ItemType::SLOTP_AMMO, 10),
        (ItemType::SLOTP_LEFT, SLOT_LEFT),
    ]
    .into_iter()
    .find(|(position, _)| it.slot_position & position != 0)
    .map_or(SLOT_RIGHT, |(_, slot)| slot)
}

/// The type and its worn or taken off form (rings, soft boots...).
fn forms(it: &ItemType) -> impl Iterator<Item = u16> {
    [it.id, it.transform_equip_to, it.transform_deequip_to].into_iter().filter(|&id| id != 0)
}

fn take(items: &mut Vec<Item>, wanted: &impl Fn(&Item) -> bool) -> Option<Item> {
    if let Some(index) = items.iter().position(wanted) {
        return Some(items.remove(index));
    }
    let mut inside = items.iter_mut().filter_map(|item| item.container.as_mut());
    inside.find_map(|container| take(&mut container.items, wanted))
}

/// First container with room, from the outside in.
fn put(container: &mut Container, item: &Item) -> Result<(), u16> {
    if container.add_item(item.clone()).is_ok() {
        return Ok(());
    }
    let mut inside = container.items.iter_mut().filter_map(|item| item.container.as_mut());
    inside.find_map(|container| put(container, item).ok()).ok_or(NOT_ENOUGH_ROOM)
}

impl Player {
    fn to_backpack(&mut self, slot: usize) -> Result<(), u16> {
        let Some(item) = self.inventory[slot].take() else { return Ok(()) };
        let backpack = self.inventory[SLOT_BACKPACK].as_mut().and_then(|item| item.container.as_mut());
        put(backpack.ok_or(NOT_ENOUGH_ROOM)?, &item)
    }

    /// Equips the item, or takes it off when it is already in its slot. `tier`
    /// is `None` for types without tiers. Returns the windows that must close, or
    /// the `RETURNVALUE_*` of the refusal.
    pub fn equip_by_hotkey(&mut self, it: &ItemType, tier: Option<u8>) -> Result<Vec<u8>, u16> {
        self.store_open_windows();
        let before = self.inventory.clone();
        let changed = self.swap_by_hotkey(it, tier);
        if changed.is_err() {
            self.inventory = before;
        }
        let closed = match changed {
            // The windows inside a container are found by its order.
            Ok(()) if it.is_quiver() => self.close_inner_windows(),
            _ => Vec::new(),
        };
        self.reload_open_windows();
        changed.map(|()| closed)
    }

    fn close_inner_windows(&mut self) -> Vec<u8> {
        let mut closed = self.held_windows();
        closed.retain(|cid| self.open_containers[cid].inventory_slot != Some(SLOT_BACKPACK as u8));
        let twins = self.twin_windows();
        for cid in &closed {
            self.open_containers.remove(cid);
        }
        closed.extend(self.update_twins(&twins));
        closed
    }

    fn swap_by_hotkey(&mut self, it: &ItemType, tier: Option<u8>) -> Result<(), u16> {
        let slot = slot_of(it);
        let same_tier = |item: &Item| tier.is_none_or(|tier| item.tier == tier);
        if self.inventory[slot]
            .as_ref()
            .is_some_and(|worn| forms(it).any(|id| id == worn.type_id) && same_tier(worn))
        {
            return self.to_backpack(slot);
        }

        // Ammunition goes into the quiver.
        let ammo = it.weapon_type == ItemType::WEAPON_AMMO;
        let has_quiver = self.inventory[SLOT_RIGHT].as_ref().is_some_and(Item::is_quiver);
        if ammo && !has_quiver {
            return Ok(());
        }

        let Some(backpack) = self.inventory[SLOT_BACKPACK].as_mut().and_then(|item| item.container.as_mut())
        else {
            return Ok(());
        };
        let Some(item) = forms(it).find_map(|id| {
            take(&mut backpack.items, &|item: &Item| item.type_id == id && same_tier(item))
        }) else {
            return Ok(());
        };

        if ammo {
            let quiver = self.inventory[SLOT_RIGHT].as_mut().and_then(|item| item.container.as_mut());
            return quiver.ok_or(NOT_ENOUGH_ROOM)?.add_item(item).map(|_| ()).map_err(|_| NOT_ENOUGH_ROOM);
        }
        let two_handed = |item: &Item| {
            get_item_type(item.type_id).is_some_and(ItemType::is_two_handed)
        };
        if slot == SLOT_LEFT && it.is_two_handed() && !has_quiver {
            self.to_backpack(SLOT_RIGHT)?;
        }
        if slot == SLOT_RIGHT
            && !it.is_quiver()
            && self.inventory[SLOT_LEFT].as_ref().is_some_and(two_handed)
        {
            self.to_backpack(SLOT_LEFT)?;
        }
        self.equip_check(slot, get_item_type(item.type_id).unwrap_or(it))?;
        self.to_backpack(slot)?;
        self.inventory[slot] = Some(item);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RING: u16 = 3052;
    const RING_WORN: u16 = 3089;

    fn ring() -> ItemType {
        ItemType {
            id: RING,
            slot_position: ItemType::SLOTP_RING,
            transform_equip_to: RING_WORN,
            ..ItemType::default()
        }
    }

    /// Backpack with `size` places and an open window of it.
    fn player_with(size: u16, items: &[u16]) -> Player {
        let mut player = Player::new(1, 1);
        let mut container = Container::new(2854, size);
        container.items = items.iter().map(|&id| Item::from_type_with_id(0, id, 1)).collect();
        let mut window = container.clone();
        window.inventory_slot = Some(SLOT_BACKPACK as u8);
        player.open_containers.insert(0, window);
        let mut backpack = Item::new(2854, 1);
        backpack.container = Some(Box::new(container));
        player.inventory[SLOT_BACKPACK] = Some(backpack);
        player
    }

    fn worn(player: &Player, slot: usize) -> Option<u16> {
        player.inventory[slot].as_ref().map(|item| item.type_id)
    }

    #[test]
    fn the_item_leaves_the_backpack_and_comes_back() {
        let mut player = player_with(8, &[3031, RING]);
        assert_eq!(player.equip_by_hotkey(&ring(), None), Ok(vec![]));
        assert_eq!(worn(&player, 9), Some(RING));
        assert_eq!(player.carried_item_count(RING), 1, "not copied");
        assert_eq!(player.open_containers[&0].items.len(), 1);

        // Worn, it may have the other id.
        player.inventory[9].as_mut().unwrap().type_id = RING_WORN;
        assert_eq!(player.equip_by_hotkey(&ring(), None), Ok(vec![]));
        assert_eq!(worn(&player, 9), None);
        assert_eq!(player.open_containers[&0].items.len(), 2);
    }

    #[test]
    fn what_was_worn_takes_the_free_place() {
        let mut player = player_with(1, &[RING]);
        player.inventory[9] = Some(Item::from_type_with_id(0, 3004, 1));
        assert_eq!(player.equip_by_hotkey(&ring(), None), Ok(vec![]));
        assert_eq!(worn(&player, 9), Some(RING));
        assert_eq!(player.open_containers[&0].items[0].type_id, 3004);
    }

    #[test]
    fn a_full_backpack_changes_nothing() {
        let mut player = player_with(1, &[3031]);
        player.inventory[9] = Some(Item::from_type_with_id(0, RING, 1));
        assert_eq!(player.equip_by_hotkey(&ring(), None), Err(NOT_ENOUGH_ROOM));
        assert_eq!(worn(&player, 9), Some(RING));
        assert_eq!(player.open_containers[&0].items.len(), 1);
    }

    #[test]
    fn the_tier_has_to_match() {
        let mut player = player_with(8, &[RING]);
        assert_eq!(player.equip_by_hotkey(&ring(), Some(2)), Ok(vec![]));
        assert_eq!(worn(&player, 9), None);
        assert_eq!(player.equip_by_hotkey(&ring(), Some(0)), Ok(vec![]));
        assert_eq!(worn(&player, 9), Some(RING));
    }

    #[test]
    fn a_two_handed_weapon_frees_the_shield_hand() {
        let bow = ItemType {
            id: 3350,
            slot_position: ItemType::SLOTP_HAND | ItemType::SLOTP_TWO_HAND,
            weapon_type: ItemType::WEAPON_DISTANCE,
            ..ItemType::default()
        };
        let mut player = player_with(8, &[3350]);
        player.inventory[SLOT_RIGHT] = Some(Item::from_type_with_id(0, 3412, 1));
        assert_eq!(player.equip_by_hotkey(&bow, None), Ok(vec![]));
        assert_eq!((worn(&player, SLOT_LEFT), worn(&player, SLOT_RIGHT)), (Some(3350), None));
        assert_eq!(player.carried_item_count(3412), 1);
    }
}
