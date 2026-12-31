//! Container logic.
//!
//! A container is an item that holds other items (backpacks, chests, corpses).
//! Maps to C++ `src/items/containers/container.hpp`.

use crate::creatures::player::carried::GOLD_POUCH;
use crate::creatures::player::Player;
use crate::items::item::Item;
use crate::utils::constants::{MAX_CONTAINER_DEPTH, MAX_CONTAINER_SIZE};
use crate::utils::definitions::ItemId;
use thiserror::Error;

/// Open container identifier used by the client (0-15).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ContainerId(pub u8);

impl ContainerId {
    pub const MAX_OPEN_CONTAINERS: u8 = 16;

    pub fn value(self) -> u8 {
        self.0
    }
}

impl TryFrom<u8> for ContainerId {
    type Error = ItemError;

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        if value < Self::MAX_OPEN_CONTAINERS {
            Ok(Self(value))
        } else {
            Err(ItemError::InvalidContainerId(value))
        }
    }
}

impl From<ContainerId> for u8 {
    fn from(value: ContainerId) -> Self {
        value.0
    }
}

/// Item/container operation failures.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ItemError {
    #[error("item not found")]
    ItemNotFound,
    #[error("invalid slot {0}")]
    InvalidSlot(u8),
    #[error("invalid container id {0}")]
    InvalidContainerId(u8),
    #[error("container is full")]
    ContainerFull,
    #[error("container nesting exceeds 16 levels")]
    MaxContainerDepth,
    #[error("item cannot be moved")]
    NotMoveable,
    #[error("item cannot be picked up")]
    NotPickupable,
    #[error("destination is too far away")]
    TooFarAway,
    #[error("item does not fit in this slot")]
    InvalidSlotPosition,
    /// The `RETURNVALUE_*` of what the player cannot wear.
    #[error("item cannot be worn: {0}")]
    NotWearable(u16),
    #[error("not enough free capacity")]
    CapacityExceeded,
    #[error("open container not found")]
    ContainerNotOpen,
    #[error("there is no free container window")]
    NoFreeContainerId,
    #[error("stack operation is invalid")]
    InvalidCount,
    #[error("cannot use this object")]
    CannotUse,
    #[error("target is invalid")]
    InvalidTarget,
    #[error("not possible")]
    NotPossible,
    #[error("item was not bought in the store")]
    NotBoughtInStore,
    #[error("item cannot be moved there")]
    CannotBeMovedThere,
    #[error("item belongs to somebody else")]
    NotYours,
    #[error("the gold pouch only takes coins")]
    CannotBeMovedToPouch,
    #[error("the depot is full")]
    DepotFull,
    #[error("item cannot leave the house")]
    BoundToHouse,
}

/// Container metadata plus runtime contents.
#[derive(Debug, Clone)]
pub struct Container {
    pub item_id: ItemId,
    pub max_size: u16,
    pub items: Vec<Item>,
    /// Root position on the ground. Propagated to nested open containers from the same root.
    pub position: Option<crate::utils::definitions::Position>,
    /// Which item of that tile the root is (`TileItem::slot`).
    pub ground_slot: u8,
    /// Root inventory slot when the container belongs directly to the player.
    pub inventory_slot: Option<u8>,
    /// Parent open-container id when this is a nested container window.
    pub parent_cid: Option<u8>,
    /// Index of the item-container inside the parent open container.
    pub parent_index: Option<usize>,
    /// Nesting depth from the opened root container.
    pub depth: u8,
    /// Whether this container ultimately belongs to the player inventory.
    pub held_by_player: bool,
    /// First item of the page on screen.
    pub first_index: u16,
    /// Category that the store inbox is filtered by, see `store_category`.
    pub category: Option<u8>,
    /// Somebody already looked into this corpse, see `ground_containers::loot_owner`.
    pub loot_seen: bool,
    /// The reward this window shows, see `game/rewards.rs`.
    pub reward: Option<i64>,
    /// Tile of the locker or of the reward chest that this window was opened at.
    pub lies_at: Option<crate::utils::definitions::Position>,
}

impl Container {
    /// Maximum nesting depth — sourced from `utils::constants::MAX_CONTAINER_DEPTH`
    /// so the OTBM parser, the Lua bindings, and Container::add_item all agree.
    pub const MAX_NESTING_DEPTH: u8 = MAX_CONTAINER_DEPTH as u8;

    pub fn new(item_id: ItemId, max_size: u16) -> Self {
        // Clamp into [1, MAX_CONTAINER_SIZE]. Mirrors the Crystal protocol
        // ceiling — a single container window can never report more than 32
        // visible slots regardless of what items.xml claims. Lower-than-1
        // is a malformed XML attribute and we treat it as 1.
        let clamped = (max_size as usize).clamp(1, MAX_CONTAINER_SIZE) as u16;
        Self {
            item_id,
            max_size: clamped,
            items: Vec::new(),
            position: None,
            ground_slot: 0,
            inventory_slot: None,
            parent_cid: None,
            parent_index: None,
            depth: 1,
            held_by_player: false,
            first_index: 0,
            category: None,
            loot_seen: false,
            reward: None,
            lies_at: None,
        }
    }

    pub fn with_capacity(capacity: u8) -> Self {
        Self::new(0, capacity.max(1) as u16)
    }

    pub fn size(&self) -> u16 {
        self.items.len() as u16
    }

    pub fn is_full(&self) -> bool {
        self.items.len() >= self.limit()
    }

    /// How many items fit. The paged containers of the player have a limit of
    /// their own, beyond what a page shows.
    pub fn limit(&self) -> usize {
        let key = match self.item_id as u16 {
            Player::STORE_INBOX_ITEM_ID => "storeInboxMaxLimit",
            GOLD_POUCH => "lootPouchMaxLimit",
            _ => return usize::from(self.max_size),
        };
        usize::from(self.max_size).max(crate::config::get_unsigned(key) as usize)
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn add_item(&mut self, mut item: Item) -> Result<u8, ItemError> {
        // Audit P1 #7: explicit depth check BEFORE saturating_add. If
        // `self.depth` is already at or beyond the cap, refuse outright
        // instead of silently saturating (which masks the overflow).
        if self.depth >= Self::MAX_NESTING_DEPTH {
            return Err(ItemError::MaxContainerDepth);
        }
        if self.depth.saturating_add(item.container_depth()) > Self::MAX_NESTING_DEPTH {
            return Err(ItemError::MaxContainerDepth);
        }

        if item.is_stackable() {
            // Atomic capacity pre-check: se NAO ha free slots, calcular o quanto
            // de `item` cabe nos stacks parciais existentes. Se item.count >
            // capacidade, retornar Err SEM mutar nada. Antes este metodo
            // mutava merge parcial e depois retornava Err, deixando o caller
            // (bank withdraw, quick loot, trade) re-tentar com clone full →
            // duplicacao real de gold/loot. (sessao 61 audit, agente paralelo
            // achou em game.rs:4836/4845.)
            let free_slots = self.limit().saturating_sub(self.items.len());
            if free_slots == 0 {
                let existing_room: u32 = self
                    .items
                    .iter()
                    .filter(|existing| existing.can_stack_with(&item))
                    .map(|existing| {
                        let max_stack = crate::items::item_type::get_item_type(existing.type_id)
                            .map(|it| it.max_stack_size() as u32)
                            .unwrap_or(100);
                        max_stack.saturating_sub(existing.count as u32)
                    })
                    .sum();
                if (item.count as u32) > existing_room {
                    return Err(ItemError::ContainerFull);
                }
            }

            for (index, existing) in self.items.iter_mut().enumerate() {
                if existing.can_stack_with(&item) {
                    let moved = existing.merge_stacks(&mut item);
                    if moved > 0 && item.count == 0 {
                        return Ok(index as u8);
                    }
                }
            }
        }

        if self.is_full() {
            return Err(ItemError::ContainerFull);
        }

        self.items.push(item);
        Ok(self.items.len().saturating_sub(1) as u8)
    }

    pub fn remove_item<T>(&mut self, slot: T) -> Option<Item>
    where
        T: TryInto<usize>,
    {
        let index = slot_index(slot)?;
        (index < self.items.len()).then(|| self.items.remove(index))
    }

    pub fn move_item<F, T>(&mut self, from_slot: F, to_slot: T) -> Result<(), ItemError>
    where
        F: TryInto<usize>,
        T: TryInto<usize>,
    {
        let from_index = slot_index(from_slot).ok_or(ItemError::InvalidCount)?;
        let mut to_index = slot_index(to_slot).ok_or(ItemError::InvalidCount)?;

        if from_index >= self.items.len() {
            return Err(ItemError::InvalidSlot(
                from_index.min(u8::MAX as usize) as u8
            ));
        }
        if to_index > self.items.len() {
            return Err(ItemError::InvalidSlot(to_index.min(u8::MAX as usize) as u8));
        }
        if from_index == to_index || from_index + 1 == to_index {
            return Ok(());
        }

        let mut merged = false;
        let mut source_empty = false;
        if to_index < self.items.len() {
            let (left, right) = if from_index < to_index {
                let (left, right) = self.items.split_at_mut(to_index);
                (&mut left[from_index], &mut right[0])
            } else {
                let (left, right) = self.items.split_at_mut(from_index);
                (&mut right[0], &mut left[to_index])
            };

            if left.can_stack_with(right) {
                let moved = right.merge_stacks(left);
                merged = moved > 0;
                source_empty = left.count == 0;
            }
        }

        if merged {
            if source_empty {
                self.items.remove(from_index);
            }
            return Ok(());
        }

        let item = self.items.remove(from_index);
        if from_index < to_index {
            to_index = to_index.saturating_sub(1);
        }
        let target_index = to_index.min(self.items.len());
        self.items.insert(target_index, item);
        Ok(())
    }

    pub fn get_item<T>(&self, slot: T) -> Option<&Item>
    where
        T: TryInto<usize>,
    {
        self.items.get(slot_index(slot)?)
    }

    pub fn get_items(&self) -> &[Item] {
        &self.items
    }

    pub fn total_weight(&self) -> f32 {
        self.weight_total() as f32 / 100.0
    }

    pub fn free_slots(&self) -> u8 {
        self.limit().saturating_sub(self.items.len()).min(usize::from(u8::MAX)) as u8
    }

    pub fn get_item_by_index(&self, index: usize) -> Option<&Item> {
        self.get_item(index)
    }

    pub fn get_item_by_index_mut(&mut self, index: usize) -> Option<&mut Item> {
        self.items.get_mut(index)
    }

    pub fn weight_total(&self) -> u32 {
        self.items.iter().map(Item::total_weight).sum()
    }

    // ════════════════════════════════════════════════════════════════════════
    // P0 — Item counting (C++ Container::getItemTypeCount)
    // ════════════════════════════════════════════════════════════════════════

    /// Count items of a specific type in this container (non-recursive).
    /// C++ Container::getItemTypeCount(itemId, subType).
    pub fn get_item_count_by_id(&self, item_id: u16, sub_type: i32) -> u32 {
        let mut count = 0u32;
        for item in &self.items {
            if item.type_id == item_id {
                if sub_type < 0 || item.get_sub_type() as i32 == sub_type {
                    count += item.count.max(1) as u32;
                }
            }
        }
        count
    }

    /// Count items recursively (including nested containers).
    pub fn get_item_count_by_id_recursive(&self, item_id: u16, sub_type: i32) -> u32 {
        let mut count = self.get_item_count_by_id(item_id, sub_type);
        for item in &self.items {
            if let Some(ref container) = item.container {
                count += container.get_item_count_by_id_recursive(item_id, sub_type);
            }
        }
        count
    }

    // ════════════════════════════════════════════════════════════════════════
    // P1 — Search & navigation
    // ════════════════════════════════════════════════════════════════════════

    /// Get the index of an item in this container by its runtime ID.
    /// C++ Container::getThingIndex(thing).
    pub fn get_index_of_item(&self, item_id: crate::utils::definitions::ItemId) -> Option<usize> {
        self.items.iter().position(|i| i.id == item_id)
    }

    /// Check if this container holds an item (by runtime ID), recursively.
    /// C++ Container::isHoldingItem(item).
    pub fn is_holding_item(&self, item_id: crate::utils::definitions::ItemId) -> bool {
        for item in &self.items {
            if item.id == item_id {
                return true;
            }
            if let Some(ref container) = item.container {
                if container.is_holding_item(item_id) {
                    return true;
                }
            }
        }
        false
    }

    /// Check if this container holds an item with a specific type_id, recursively.
    /// C++ Container::isHoldingItemWithId(id).
    pub fn is_holding_item_with_type(&self, type_id: u16) -> bool {
        for item in &self.items {
            if item.type_id == type_id {
                return true;
            }
            if let Some(ref container) = item.container {
                if container.is_holding_item_with_type(type_id) {
                    return true;
                }
            }
        }
        false
    }

    // ════════════════════════════════════════════════════════════════════════
    // P1 — queryAdd pre-flight validation (C++ Container::queryAdd)
    // ════════════════════════════════════════════════════════════════════════

    /// Pre-flight check whether an item can be added to this container.
    /// Returns Ok(()) if allowed, Err(reason) if not.
    /// C++ Container::queryAdd(index, thing, count, flags, actor).
    pub fn query_add(&self, item: &Item, player_id: Option<u32>) -> Result<(), ItemError> {
        // 1. Must be pickupable
        if !item.is_pickupable() {
            return Err(ItemError::NotPickupable);
        }

        // 2. Can't add container to itself (circular reference)
        if item.id != 0 && item.id == self.item_id as u32 {
            return Err(ItemError::NotPossible);
        }

        // 3. Owner check
        if item.has_owner() {
            if let Some(pid) = player_id {
                if !item.is_owner(pid) {
                    return Err(ItemError::NotMoveable);
                }
            }
        }

        // 4. Check nesting depth
        if item.container_depth().saturating_add(self.depth) > Container::MAX_NESTING_DEPTH {
            return Err(ItemError::MaxContainerDepth);
        }

        // 5. Check capacity
        if self.is_full() && !item.is_stackable() {
            return Err(ItemError::ContainerFull);
        }

        // 6. If stackable, check if there's room (either merge or new slot)
        if item.is_stackable() {
            let has_merge_target = self.items.iter().any(|existing| {
                existing.can_stack_with(item) && existing.count < 100
            });
            if !has_merge_target && self.is_full() {
                return Err(ItemError::ContainerFull);
            }
        }

        Ok(())
    }

    /// Get total count of items held (including nested containers).
    /// C++ Container::getItemHoldingCount().
    pub fn get_item_holding_count(&self) -> u32 {
        let mut count = self.items.len() as u32;
        for item in &self.items {
            if let Some(ref container) = item.container {
                count += container.get_item_holding_count();
            }
        }
        count
    }
}

fn slot_index<T>(slot: T) -> Option<usize>
where
    T: TryInto<usize>,
{
    slot.try_into().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::enums::item::ItemAttribute;
    use crate::enums::item::ObjectCategory;
    use crate::io::appearances::{AppearanceItemFlags, APPEARANCE_FLAGS};
    use crate::items::item_type::{ItemFlags, ItemType, ITEM_TYPES};
    use std::collections::HashMap;

    fn ensure_item_registry() {
        ITEM_TYPES.get_or_init(|| {
            let mut map = fxhash::FxHashMap::default();

            let mut helmet = ItemType::new(100);
            helmet.weight = 100;
            helmet.flags = ItemFlags {
                pickupable: true,
                moveable: true,
                ..Default::default()
            };
            helmet.slot_position = 1;
            map.insert(helmet.id, helmet);

            let mut gold = ItemType::new(3031);
            gold.weight = 25;
            gold.flags = ItemFlags {
                stackable: true,
                pickupable: true,
                moveable: true,
                ..Default::default()
            };
            gold.category = ObjectCategory::Gold;
            map.insert(gold.id, gold);

            let mut backpack = ItemType::new(1988);
            backpack.weight = 180;
            backpack.max_items = 3;
            backpack.flags = ItemFlags {
                container: true,
                pickupable: true,
                moveable: true,
                ..Default::default()
            };
            map.insert(backpack.id, backpack);

            let mut potion = ItemType::new(266);
            potion.weight = 120;
            potion.flags = ItemFlags {
                useable: true,
                pickupable: true,
                moveable: true,
                ..Default::default()
            };
            potion.category = ObjectCategory::Potions;
            map.insert(potion.id, potion);

            let mut corpse = ItemType::new(500);
            corpse.flags = ItemFlags {
                pickupable: true,
                moveable: true,
                ..Default::default()
            };
            corpse.category = ObjectCategory::Others;
            corpse.decay_time = 1;
            corpse.decay_to = 501;
            map.insert(corpse.id, corpse);

            let mut skeleton = ItemType::new(501);
            skeleton.flags = ItemFlags {
                pickupable: true,
                moveable: true,
                ..Default::default()
            };
            skeleton.category = ObjectCategory::Others;
            skeleton.decay_time = 1;
            skeleton.decay_to = 0;
            map.insert(skeleton.id, skeleton);

            map
        });

        APPEARANCE_FLAGS.get_or_init(|| {
            let mut map = HashMap::new();
            map.insert(
                100,
                AppearanceItemFlags {
                    pickupable: true,
                    ..Default::default()
                },
            );
            map.insert(
                3031,
                AppearanceItemFlags {
                    stackable: true,
                    pickupable: true,
                    ..Default::default()
                },
            );
            map.insert(
                1988,
                AppearanceItemFlags {
                    container: true,
                    pickupable: true,
                    ..Default::default()
                },
            );
            map.insert(
                266,
                AppearanceItemFlags {
                    pickupable: true,
                    ..Default::default()
                },
            );
            map
        });
    }

    #[test]
    fn test_container_add_remove_and_weight() {
        ensure_item_registry();

        let mut container = Container::new(1988, 3);
        let mut gold = Item::from_type(3031, 2);
        gold.set_attribute_int(ItemAttribute::Weight, 25);
        let mut backpack = Item::from_type(1988, 1);
        backpack.set_attribute_int(ItemAttribute::Weight, 180);
        let slot_a = container
            .add_item(gold)
            .expect("first item should be added");
        let slot_b = container
            .add_item(backpack)
            .expect("second item should be added");

        assert_eq!(slot_a, 0);
        assert_eq!(slot_b, 1);
        assert_eq!(container.size(), 2);
        assert_eq!(container.weight_total(), 230);
        assert_eq!(container.free_slots(), 1);
        assert_eq!(
            container.remove_item(0).map(|item| item.type_id),
            Some(3031)
        );
        assert_eq!(container.size(), 1);
    }

    #[test]
    fn test_container_merges_stackables() {
        ensure_item_registry();

        let mut container = Container::new(1988, 3);
        let first_slot = container
            .add_item(Item::from_type(3031, 70))
            .expect("first stack should be added");
        let merged_slot = container
            .add_item(Item::from_type(3031, 20))
            .expect("second stack should merge");

        assert_eq!(first_slot, 0);
        assert_eq!(merged_slot, 0);
        assert_eq!(container.items.len(), 1);
        assert_eq!(container.items[0].count, 90);
    }

    #[test]
    fn test_container_rejects_nested_depth_overflow() {
        ensure_item_registry();

        let mut root = Container::new(1988, 3);
        root.depth = 16;
        let nested = Item::from_type(1988, 1);

        assert_eq!(root.add_item(nested), Err(ItemError::MaxContainerDepth));
    }

    // ── Sessao 35b — additional coverage ────────────────────────────────

    #[test]
    fn test_container_id_try_from_bounds() {
        // Valid range: 0..16 (MAX_OPEN_CONTAINERS).
        for v in 0..ContainerId::MAX_OPEN_CONTAINERS {
            assert_eq!(ContainerId::try_from(v).map(u8::from), Ok(v));
        }
        // 16 is out of range — must error with InvalidContainerId(16).
        // Audit P2 #15: `unreachable!` documents that any other arm is a
        // logic bug, not a runtime condition.
        match ContainerId::try_from(ContainerId::MAX_OPEN_CONTAINERS) {
            Err(ItemError::InvalidContainerId(16)) => {}
            other => unreachable!("expected InvalidContainerId(16), got {:?}", other),
        }
        match ContainerId::try_from(255) {
            Err(ItemError::InvalidContainerId(255)) => {}
            other => unreachable!("expected InvalidContainerId(255), got {:?}", other),
        }
    }

    #[test]
    fn test_container_full_blocks_non_stackable_add() {
        ensure_item_registry();

        let mut c = Container::new(1988, 2);
        c.add_item(Item::from_type(100, 1)).unwrap(); // helmet (non-stackable)
        c.add_item(Item::from_type(266, 1)).unwrap(); // potion (non-stackable)

        assert!(c.is_full());
        let third = Item::from_type(100, 1);
        assert_eq!(c.add_item(third), Err(ItemError::ContainerFull));
    }

    #[test]
    fn test_container_full_can_still_merge_stackable() {
        ensure_item_registry();

        // Container max=1, already holds 50 gold. Adding more gold must
        // merge into the existing slot even when "is_full".
        let mut c = Container::new(1988, 1);
        c.add_item(Item::from_type(3031, 50)).unwrap();
        assert!(c.is_full());

        let slot = c.add_item(Item::from_type(3031, 30)).expect("must merge");
        assert_eq!(slot, 0);
        assert_eq!(c.items.len(), 1);
        assert_eq!(c.items[0].count, 80);
    }

    // ─────────────────────────────────────────────────────────────────────
    // Sessao 61 iter 3 — atomic add_item: pre-check de capacidade impede
    // partial-merge-then-Err que causava duplicacao de gold/loot
    // ─────────────────────────────────────────────────────────────────────

    #[test]
    fn test_add_item_full_partial_merge_does_not_mutate_on_err() {
        ensure_item_registry();

        // Container max=2, slot 0 = 80 gold (room=20), slot 1 = potion.
        // Try to add 50 gold: ANTES merge_stacks subia slot 0 para 100 e
        // descartava 30 gold via Err(ContainerFull) sem rollback. Caller
        // tentava de novo com clone full -> duplicacao.
        let mut c = Container::new(1988, 2);
        c.add_item(Item::from_type(3031, 80)).unwrap();
        c.add_item(Item::from_type(266, 1)).unwrap();
        assert!(c.is_full());

        let result = c.add_item(Item::from_type(3031, 50));
        assert_eq!(result, Err(ItemError::ContainerFull));
        // Slot 0 NAO foi mutado: ainda tem os 80 gold originais.
        assert_eq!(c.items[0].count, 80, "partial merge must roll back");
        // Total no container = 80 (slot 0) + 0 (potion nao stack) = 80.
        // Caller perdeu 0 gold; pode redirecionar os 50 gold completos.
    }

    #[test]
    fn test_add_item_full_partial_merge_succeeds_when_fits() {
        ensure_item_registry();

        // Container max=2, slot 0 = 80 gold (room=20), slot 1 = potion.
        // Add 20 gold: cabe inteiro no slot 0 — deve fundir e retornar Ok.
        let mut c = Container::new(1988, 2);
        c.add_item(Item::from_type(3031, 80)).unwrap();
        c.add_item(Item::from_type(266, 1)).unwrap();
        assert!(c.is_full());

        let slot = c.add_item(Item::from_type(3031, 20)).expect("must merge");
        assert_eq!(slot, 0);
        assert_eq!(c.items[0].count, 100);
    }

    #[test]
    fn test_add_item_full_multiple_partial_stacks_combined_room() {
        ensure_item_registry();

        // Container max=2 com dois stacks parciais (push direto p/ evitar
        // merge durante setup). Slot 0 = 90 gold (room=10), slot 1 = 95 gold
        // (room=5). Add 15 gold: cabe exatamente nos dois (10+5=15) → Ok.
        let mut c = Container::new(1988, 2);
        c.items.push(Item::from_type(3031, 90));
        c.items.push(Item::from_type(3031, 95));
        assert!(c.is_full());

        let result = c.add_item(Item::from_type(3031, 15));
        assert!(result.is_ok());
        assert_eq!(c.items[0].count, 100);
        assert_eq!(c.items[1].count, 100);
    }

    #[test]
    fn test_add_item_full_multiple_partial_stacks_excess_refused() {
        ensure_item_registry();

        // Slot 0 = 90 gold (room=10), slot 1 = 95 gold (room=5). Total room=15.
        // Add 20 gold (5 a mais): pre-check detecta 20 > 15 e refusa SEM mutar.
        // ANTES (sem pre-check): merge_stacks subia slot 0 → 100, slot 1 → 100,
        // depois is_full → Err. 15 gold ja consumidos do clone, 20 originais
        // intactos no caller → duplicacao de 15 gold.
        let mut c = Container::new(1988, 2);
        c.items.push(Item::from_type(3031, 90));
        c.items.push(Item::from_type(3031, 95));

        let result = c.add_item(Item::from_type(3031, 20));
        assert_eq!(result, Err(ItemError::ContainerFull));
        // Nada foi mutado — defesa contra dup.
        assert_eq!(c.items[0].count, 90);
        assert_eq!(c.items[1].count, 95);
    }

    #[test]
    fn test_add_item_with_free_slot_still_pushes_remainder() {
        ensure_item_registry();

        // Container max=3, slot 0 = 90 gold (room=10). Add 50 gold.
        // 10 funde em slot 0, restante 40 vai para slot novo (semantica
        // existente: free_slot recebe o remainder inteiro sem split).
        let mut c = Container::new(1988, 3);
        c.add_item(Item::from_type(3031, 90)).unwrap();

        let result = c.add_item(Item::from_type(3031, 50));
        assert!(result.is_ok());
        assert_eq!(c.items.len(), 2);
        assert_eq!(c.items[0].count, 100);
        assert_eq!(c.items[1].count, 40);
    }

    #[test]
    fn test_container_remove_item_out_of_bounds_returns_none() {
        ensure_item_registry();

        let mut c = Container::new(1988, 3);
        c.add_item(Item::from_type(100, 1)).unwrap();
        assert!(c.remove_item(99usize).is_none());
        // Container untouched.
        assert_eq!(c.size(), 1);
    }

    #[test]
    fn test_container_get_item_count_by_id_with_subtype_filter() {
        ensure_item_registry();

        let mut c = Container::new(1988, 4);
        c.add_item(Item::from_type(3031, 50)).unwrap(); // 50 gold
        c.add_item(Item::from_type(100, 1)).unwrap();   // helmet
        c.add_item(Item::from_type(100, 1)).unwrap();   // helmet

        assert_eq!(c.get_item_count_by_id(3031, -1), 50);
        assert_eq!(c.get_item_count_by_id(100, -1), 2);
        // Unknown id → 0.
        assert_eq!(c.get_item_count_by_id(9999, -1), 0);
        // Subtype that doesn't match any item — non-stackables don't have
        // a meaningful subtype; the 0-subtype matches via get_sub_type.
        assert_eq!(c.get_item_count_by_id(100, 5), 0);
    }

    #[test]
    fn test_container_recursive_count_descends_nested() {
        ensure_item_registry();

        // Outer backpack contains an inner backpack; inner has 30 gold.
        let mut inner = Item::from_type(1988, 1);
        let inner_bag = inner.ensure_container().expect("backpack must spawn container");
        inner_bag.add_item(Item::from_type(3031, 30)).unwrap();

        let mut outer = Container::new(1988, 4);
        outer.add_item(Item::from_type(3031, 5)).unwrap(); // 5 gold at top level
        outer.add_item(inner).unwrap();

        // Non-recursive: only top-level matches.
        assert_eq!(outer.get_item_count_by_id(3031, -1), 5);
        // Recursive: 5 + 30 = 35.
        assert_eq!(outer.get_item_count_by_id_recursive(3031, -1), 35);
    }

    #[test]
    fn test_container_query_add_rejects_non_pickupable() {
        ensure_item_registry();

        let c = Container::new(1988, 3);
        // Build an item from a registered type but with pickupable cleared.
        // Easiest path: construct a fresh ItemType row was already done, but
        // we cannot mutate the static map; instead use type_id 0 which has
        // no item type → is_pickupable returns false.
        let bogus = Item::from_type(0, 1);
        assert!(!bogus.is_pickupable());
        assert_eq!(c.query_add(&bogus, None), Err(ItemError::NotPickupable));
    }

    #[test]
    fn test_container_query_add_owner_check_blocks_strangers() {
        ensure_item_registry();

        let c = Container::new(1988, 3);
        let mut helmet = Item::from_type(100, 1);
        helmet.set_owner(7777);

        // Player 1234 cannot add another player's owned item.
        assert_eq!(
            c.query_add(&helmet, Some(1234)),
            Err(ItemError::NotMoveable)
        );
        // Owner can.
        assert_eq!(c.query_add(&helmet, Some(7777)), Ok(()));
        // No actor (None) bypasses ownership — system contexts.
        assert_eq!(c.query_add(&helmet, None), Ok(()));
    }

    #[test]
    fn test_container_get_item_holding_count_recursive() {
        ensure_item_registry();

        // outer { helmet, inner_bp { potion, gold } } = 4 things
        let mut inner = Item::from_type(1988, 1);
        let bag = inner.ensure_container().unwrap();
        bag.add_item(Item::from_type(266, 1)).unwrap();
        bag.add_item(Item::from_type(3031, 5)).unwrap();

        let mut outer = Container::new(1988, 3);
        outer.add_item(Item::from_type(100, 1)).unwrap();
        outer.add_item(inner).unwrap();

        assert_eq!(outer.get_item_holding_count(), 4);
    }

    #[test]
    fn test_container_move_item_same_slot_is_noop() {
        ensure_item_registry();

        let mut c = Container::new(1988, 3);
        c.add_item(Item::from_type(100, 1)).unwrap();
        c.add_item(Item::from_type(266, 1)).unwrap();

        // Moving slot 0 → 0 must succeed and leave layout unchanged.
        assert_eq!(c.move_item(0u8, 0u8), Ok(()));
        assert_eq!(c.items[0].type_id, 100);
        assert_eq!(c.items[1].type_id, 266);

        // Moving from invalid source must error.
        assert_eq!(
            c.move_item(99u8, 0u8),
            Err(ItemError::InvalidSlot(99))
        );
    }

    #[test]
    fn test_get_index_of_item_and_is_holding() {
        ensure_item_registry();

        let mut helmet = Item::from_type(100, 1);
        helmet.id = 0xABCD; // runtime id
        let mut c = Container::new(1988, 3);
        c.add_item(helmet).unwrap();
        c.add_item(Item::from_type(266, 1)).unwrap();

        assert_eq!(c.get_index_of_item(0xABCD), Some(0));
        assert_eq!(c.get_index_of_item(0xDEAD), None);
        assert!(c.is_holding_item(0xABCD));
        assert!(!c.is_holding_item(0xDEAD));
        assert!(c.is_holding_item_with_type(266));
        assert!(!c.is_holding_item_with_type(9999));
    }

    // ════════════════════════════════════════════════════════════════════════
    // Fase 9m — testes adicionais
    // ════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_container_id_value_round_trip() {
        for v in 0..ContainerId::MAX_OPEN_CONTAINERS {
            let cid = ContainerId::try_from(v).unwrap();
            assert_eq!(cid.value(), v);
            // From<ContainerId> for u8
            assert_eq!(u8::from(cid), v);
        }
    }

    #[test]
    fn test_container_id_max_open_containers_const() {
        assert_eq!(ContainerId::MAX_OPEN_CONTAINERS, 16);
    }

    #[test]
    fn test_container_max_nesting_depth_const() {
        assert_eq!(Container::MAX_NESTING_DEPTH, 16);
    }

    #[test]
    fn test_container_new_max_size_clamped_to_min_1() {
        let c = Container::new(100, 0);
        // max_size foi clampado para 1.
        assert_eq!(c.max_size, 1);
    }

    #[test]
    fn test_container_with_capacity_clamps_zero() {
        let c = Container::with_capacity(0);
        assert_eq!(c.max_size, 1);
        assert_eq!(c.item_id, 0);
    }

    #[test]
    fn test_container_with_capacity_normal() {
        let c = Container::with_capacity(20);
        assert_eq!(c.max_size, 20);
    }

    #[test]
    fn test_container_size_zero_when_empty() {
        let c = Container::new(1988, 3);
        assert_eq!(c.size(), 0);
        assert!(c.is_empty());
        assert!(!c.is_full());
    }

    #[test]
    fn test_container_size_increments_with_add() {
        ensure_item_registry();
        let mut c = Container::new(1988, 3);
        c.add_item(Item::from_type(100, 1)).unwrap();
        assert_eq!(c.size(), 1);
        c.add_item(Item::from_type(266, 1)).unwrap();
        assert_eq!(c.size(), 2);
    }

    #[test]
    fn test_container_free_slots_decreases_with_add() {
        ensure_item_registry();
        let mut c = Container::new(1988, 5);
        assert_eq!(c.free_slots(), 5);
        c.add_item(Item::from_type(100, 1)).unwrap();
        assert_eq!(c.free_slots(), 4);
    }

    #[test]
    fn test_container_get_item_returns_some() {
        ensure_item_registry();
        let mut c = Container::new(1988, 3);
        c.add_item(Item::from_type(100, 1)).unwrap();
        assert!(c.get_item(0usize).is_some());
        assert!(c.get_item(99usize).is_none());
    }

    #[test]
    fn test_container_get_item_by_index_alias() {
        ensure_item_registry();
        let mut c = Container::new(1988, 3);
        c.add_item(Item::from_type(100, 1)).unwrap();
        // get_item_by_index e alias para get_item.
        let a = c.get_item(0usize).unwrap().type_id;
        let b = c.get_item_by_index(0).unwrap().type_id;
        assert_eq!(a, b);
    }

    #[test]
    fn test_container_get_item_by_index_mut_allows_mutation() {
        ensure_item_registry();
        let mut c = Container::new(1988, 3);
        c.add_item(Item::from_type(100, 1)).unwrap();
        let item = c.get_item_by_index_mut(0).unwrap();
        item.action_id = 42;
        assert_eq!(c.items[0].action_id, 42);
    }

    #[test]
    fn test_container_get_items_returns_slice() {
        ensure_item_registry();
        let mut c = Container::new(1988, 3);
        c.add_item(Item::from_type(100, 1)).unwrap();
        c.add_item(Item::from_type(266, 1)).unwrap();
        let items = c.get_items();
        assert_eq!(items.len(), 2);
    }

    #[test]
    fn test_container_total_weight_in_units() {
        ensure_item_registry();
        let mut c = Container::new(1988, 3);
        c.add_item(Item::from_type(100, 1)).unwrap(); // helmet weight=100 (hundredths)
        // total_weight returns float in standard units (oz).
        let w = c.total_weight();
        assert!((w - 1.0).abs() < 1e-3);
    }

    #[test]
    fn test_container_remove_item_decrements_size() {
        ensure_item_registry();
        let mut c = Container::new(1988, 3);
        c.add_item(Item::from_type(100, 1)).unwrap();
        c.add_item(Item::from_type(266, 1)).unwrap();
        assert_eq!(c.size(), 2);
        let _ = c.remove_item(0usize);
        assert_eq!(c.size(), 1);
    }

    #[test]
    fn test_container_remove_item_signed_negative_returns_none() {
        ensure_item_registry();
        let mut c = Container::new(1988, 3);
        c.add_item(Item::from_type(100, 1)).unwrap();
        // -1 as i32 → TryInto<usize> fails.
        assert!(c.remove_item(-1i32).is_none());
        assert_eq!(c.size(), 1);
    }

    #[test]
    fn test_container_get_item_signed_negative_returns_none() {
        ensure_item_registry();
        let mut c = Container::new(1988, 3);
        c.add_item(Item::from_type(100, 1)).unwrap();
        assert!(c.get_item(-5i32).is_none());
    }

    #[test]
    fn test_container_move_item_swap_adjacent() {
        ensure_item_registry();
        let mut c = Container::new(1988, 3);
        c.add_item(Item::from_type(100, 1)).unwrap(); // 0: helmet
        c.add_item(Item::from_type(266, 1)).unwrap(); // 1: potion
        c.add_item(Item::from_type(3031, 5)).unwrap(); // 2: gold

        // Move slot 0 to position 2.
        assert!(c.move_item(0u8, 2u8).is_ok());
        // Layout reorganized.
        assert_eq!(c.items.len(), 3);
    }

    #[test]
    fn test_container_move_item_destination_out_of_bounds() {
        ensure_item_registry();
        let mut c = Container::new(1988, 3);
        c.add_item(Item::from_type(100, 1)).unwrap();
        // to_index > items.len() (size=1, to=99) — error.
        let r = c.move_item(0u8, 99u8);
        assert!(matches!(r, Err(ItemError::InvalidSlot(99))));
    }

    #[test]
    fn test_container_move_item_consecutive_is_noop() {
        ensure_item_registry();
        let mut c = Container::new(1988, 3);
        c.add_item(Item::from_type(100, 1)).unwrap();
        c.add_item(Item::from_type(266, 1)).unwrap();
        // Moving 0 → 1 is consecutive (from + 1 == to) → noop.
        assert_eq!(c.move_item(0u8, 1u8), Ok(()));
        assert_eq!(c.items[0].type_id, 100);
        assert_eq!(c.items[1].type_id, 266);
    }

    #[test]
    fn test_container_query_add_self_reference_blocked() {
        ensure_item_registry();
        // Set container.item_id non-zero, then build an Item with same id.
        let c = Container::new(1988, 3);
        let mut bp = Item::from_type(1988, 1);
        bp.id = 1988; // runtime id matches container's item_id
        let r = c.query_add(&bp, None);
        assert_eq!(r, Err(ItemError::NotPossible));
    }

    #[test]
    fn test_container_query_add_max_depth_overflow() {
        ensure_item_registry();
        // For a container that already has depth=16, adding ANOTHER container
        // child (its own depth=1) overflows: 1 + 16 = 17 > 16 → MaxContainerDepth.
        let mut c = Container::new(1988, 3);
        c.depth = 16;
        // A new backpack has container_depth() = 1 (it's a container).
        let nested_bp = Item::from_type(1988, 1);
        assert_eq!(nested_bp.container_depth(), 1);
        let r = c.query_add(&nested_bp, None);
        assert_eq!(r, Err(ItemError::MaxContainerDepth));
    }

    #[test]
    fn test_container_query_add_full_non_stackable_blocked() {
        ensure_item_registry();
        let mut c = Container::new(1988, 1);
        c.add_item(Item::from_type(100, 1)).unwrap();
        let item = Item::from_type(266, 1);
        // Container full + non-stackable → ContainerFull.
        let r = c.query_add(&item, None);
        assert_eq!(r, Err(ItemError::ContainerFull));
    }

    #[test]
    fn test_container_query_add_full_stackable_can_merge_passes() {
        ensure_item_registry();
        let mut c = Container::new(1988, 1);
        c.add_item(Item::from_type(3031, 50)).unwrap();
        // Stackable, target has room (count=50 < 100).
        let r = c.query_add(&Item::from_type(3031, 30), None);
        assert!(r.is_ok());
    }

    #[test]
    fn test_container_query_add_full_stackable_no_merge_fails() {
        ensure_item_registry();
        let mut c = Container::new(1988, 1);
        // Fill the only slot to count=100.
        c.add_item(Item::from_type(3031, 100)).unwrap();
        // Stackable, but cannot merge (count=100 already), no free slot.
        let r = c.query_add(&Item::from_type(3031, 1), None);
        assert_eq!(r, Err(ItemError::ContainerFull));
    }

    #[test]
    fn test_item_error_display_messages() {
        // Each variant must produce a non-empty message.
        let cases = [
            ItemError::ItemNotFound,
            ItemError::InvalidSlot(5),
            ItemError::InvalidContainerId(99),
            ItemError::ContainerFull,
            ItemError::MaxContainerDepth,
            ItemError::NotMoveable,
            ItemError::NotPickupable,
            ItemError::TooFarAway,
            ItemError::InvalidSlotPosition,
            ItemError::CapacityExceeded,
            ItemError::ContainerNotOpen,
            ItemError::NoFreeContainerId,
            ItemError::InvalidCount,
            ItemError::CannotUse,
            ItemError::InvalidTarget,
            ItemError::NotPossible,
        ];
        for e in cases {
            let msg = e.to_string();
            assert!(!msg.is_empty(), "empty message for {:?}", e);
        }
    }

    #[test]
    fn test_item_error_clone_eq() {
        let a = ItemError::InvalidSlot(7);
        let b = a.clone();
        assert_eq!(a, b);
    }

    #[test]
    fn test_container_get_item_count_by_id_subtype_negative_one_matches_all() {
        ensure_item_registry();
        let mut c = Container::new(1988, 3);
        c.add_item(Item::from_type(100, 1)).unwrap();
        c.add_item(Item::from_type(100, 1)).unwrap();
        // sub_type == -1 → ignora subtype, conta todos.
        assert_eq!(c.get_item_count_by_id(100, -1), 2);
    }

    #[test]
    fn test_container_get_item_count_by_id_no_match_returns_zero() {
        ensure_item_registry();
        let c = Container::new(1988, 3);
        assert_eq!(c.get_item_count_by_id(100, -1), 0);
    }

    #[test]
    fn test_container_recursive_count_returns_zero_for_unknown() {
        ensure_item_registry();
        let mut c = Container::new(1988, 3);
        c.add_item(Item::from_type(100, 1)).unwrap();
        assert_eq!(c.get_item_count_by_id_recursive(9999, -1), 0);
    }

    #[test]
    fn test_container_holding_item_recursive_finds_deep() {
        ensure_item_registry();
        let mut leaf = Item::from_type(1988, 1);
        let leaf_bag = leaf.ensure_container().unwrap();
        let mut sentinel = Item::from_type(100, 1);
        sentinel.id = 0xC0DE;
        leaf_bag.add_item(sentinel).unwrap();

        let mut middle = Item::from_type(1988, 1);
        let middle_bag = middle.ensure_container().unwrap();
        middle_bag.add_item(leaf).unwrap();

        let mut root = Container::new(1988, 3);
        root.add_item(middle).unwrap();

        assert!(root.is_holding_item(0xC0DE));
        assert!(!root.is_holding_item(0xDEAD));
        assert!(root.is_holding_item_with_type(100));
    }

    #[test]
    fn test_container_get_index_of_item_returns_none_for_empty() {
        let c = Container::new(1988, 3);
        assert!(c.get_index_of_item(0).is_none());
        assert!(c.get_index_of_item(12345).is_none());
    }

    #[test]
    fn test_container_get_item_holding_count_zero_when_empty() {
        let c = Container::new(1988, 3);
        assert_eq!(c.get_item_holding_count(), 0);
    }

    #[test]
    fn test_container_get_item_holding_count_no_nested() {
        ensure_item_registry();
        let mut c = Container::new(1988, 3);
        c.add_item(Item::from_type(100, 1)).unwrap();
        c.add_item(Item::from_type(266, 1)).unwrap();
        assert_eq!(c.get_item_holding_count(), 2);
    }

    #[test]
    fn test_container_clone_independent_items() {
        ensure_item_registry();
        let mut c = Container::new(1988, 3);
        c.add_item(Item::from_type(100, 1)).unwrap();
        let mut cloned = c.clone();
        cloned.add_item(Item::from_type(266, 1)).unwrap();
        assert_eq!(c.size(), 1);
        assert_eq!(cloned.size(), 2);
    }

    #[test]
    fn test_container_position_field_set() {
        let mut c = Container::new(1988, 3);
        assert!(c.position.is_none());
        c.position = Some(crate::utils::definitions::Position::new(10, 20, 7));
        assert!(c.position.is_some());
    }

    #[test]
    fn test_container_inventory_slot_field_set() {
        let mut c = Container::new(1988, 3);
        assert!(c.inventory_slot.is_none());
        c.inventory_slot = Some(3);
        assert_eq!(c.inventory_slot, Some(3));
    }

    #[test]
    fn test_container_held_by_player_default_false() {
        let c = Container::new(1988, 3);
        assert!(!c.held_by_player);
    }

    #[test]
    fn test_container_default_depth_is_one() {
        let c = Container::new(1988, 3);
        assert_eq!(c.depth, 1);
    }

    #[test]
    fn test_container_parent_cid_default_none() {
        let c = Container::new(1988, 3);
        assert!(c.parent_cid.is_none());
        assert!(c.parent_index.is_none());
    }

    #[test]
    fn test_container_full_after_filling() {
        ensure_item_registry();
        let mut c = Container::new(1988, 2);
        c.add_item(Item::from_type(100, 1)).unwrap();
        c.add_item(Item::from_type(266, 1)).unwrap();
        assert!(c.is_full());
        assert!(!c.is_empty());
    }

    #[test]
    fn test_container_id_from_value_zero() {
        let cid = ContainerId(0);
        assert_eq!(cid.value(), 0);
    }

    #[test]
    fn test_container_query_add_owner_with_no_actor_passes() {
        ensure_item_registry();
        let c = Container::new(1988, 3);
        let mut helmet = Item::from_type(100, 1);
        helmet.set_owner(99);
        // Sem actor (None) — bypassa ownership.
        assert_eq!(c.query_add(&helmet, None), Ok(()));
    }

    #[test]
    fn test_container_query_add_owner_self_passes() {
        ensure_item_registry();
        let c = Container::new(1988, 3);
        let mut helmet = Item::from_type(100, 1);
        helmet.set_owner(99);
        assert_eq!(c.query_add(&helmet, Some(99)), Ok(()));
    }

    #[test]
    fn test_container_remove_item_index_at_boundary() {
        ensure_item_registry();
        let mut c = Container::new(1988, 3);
        c.add_item(Item::from_type(100, 1)).unwrap();
        // Remove last (index = len - 1).
        let r = c.remove_item(0usize);
        assert!(r.is_some());
        assert!(c.is_empty());
    }

    #[test]
    fn test_container_size_after_remove() {
        ensure_item_registry();
        let mut c = Container::new(1988, 3);
        c.add_item(Item::from_type(100, 1)).unwrap();
        c.add_item(Item::from_type(266, 1)).unwrap();
        let _ = c.remove_item(0usize);
        assert_eq!(c.size(), 1);
        // First slot now contains potion (formerly slot 1).
        assert_eq!(c.items[0].type_id, 266);
    }

    #[test]
    fn test_container_weight_total_empty_zero() {
        let c = Container::new(1988, 3);
        assert_eq!(c.weight_total(), 0);
    }

    #[test]
    fn test_container_weight_total_sums_items() {
        ensure_item_registry();
        let mut c = Container::new(1988, 3);
        // Stack two helmets (both type 100, non-stackable so each gets its own slot)
        // — total weight = 100 + 100 = 200 hundredths.
        c.add_item(Item::from_type(100, 1)).unwrap();
        c.add_item(Item::from_type(100, 1)).unwrap();
        // Each helmet is 100 (hundredths). Sum = 200.
        assert_eq!(c.weight_total(), 200);
    }

    #[test]
    fn test_container_id_hash_works() {
        // ContainerId is Hash — usable as HashMap key.
        use std::collections::HashMap;
        let mut m: HashMap<ContainerId, &'static str> = HashMap::new();
        m.insert(ContainerId(0), "first");
        m.insert(ContainerId(1), "second");
        assert_eq!(m.get(&ContainerId(0)).copied(), Some("first"));
        assert_eq!(m.get(&ContainerId(1)).copied(), Some("second"));
    }

    #[test]
    fn test_container_add_item_fills_in_order() {
        ensure_item_registry();
        let mut c = Container::new(1988, 3);
        let s0 = c.add_item(Item::from_type(100, 1)).unwrap();
        let s1 = c.add_item(Item::from_type(266, 1)).unwrap();
        assert_eq!(s0, 0);
        assert_eq!(s1, 1);
    }

    #[test]
    fn test_container_add_at_max_size_returns_full() {
        ensure_item_registry();
        let mut c = Container::new(1988, 1);
        c.add_item(Item::from_type(100, 1)).unwrap();
        // Add another non-stackable -> ContainerFull.
        let r = c.add_item(Item::from_type(266, 1));
        assert_eq!(r, Err(ItemError::ContainerFull));
    }

    #[test]
    fn test_container_id_try_from_zero_works() {
        // Edge: 0 is valid (lowest CID).
        let r = ContainerId::try_from(0u8);
        assert!(r.is_ok());
    }

    // ────────────────────────────────────────────────────────────────────────
    // Sessao audit (items) — coverage for the audited container fixes
    // ────────────────────────────────────────────────────────────────────────

    #[test]
    fn test_audit_p1_add_item_at_max_depth_bails() {
        ensure_item_registry();

        // self.depth == MAX_NESTING_DEPTH must refuse new children outright,
        // BEFORE saturating_add masks the overflow.
        let mut c = Container::new(1988, 3);
        c.depth = Container::MAX_NESTING_DEPTH;
        let leaf = Item::from_type(100, 1);
        assert_eq!(c.add_item(leaf), Err(ItemError::MaxContainerDepth));
    }

    #[test]
    fn test_audit_p1_max_nesting_depth_uses_constants_module() {
        // The Container's depth cap must be the same constant used by the
        // OTBM parser and the rest of the codebase — wire via utils::constants.
        use crate::utils::constants::MAX_CONTAINER_DEPTH;
        assert_eq!(Container::MAX_NESTING_DEPTH as usize, MAX_CONTAINER_DEPTH);
    }
}
