//! What a [`TileItem`] cannot hold: the contents of containers on the ground and
//! the attributes of dropped items.
//!
//! A `TileItem` is small because the map has millions of them. The few items
//! with more state keep the whole [`Item`] here, and `TileItem::slot` says which
//! one of its tile it is (0: none).

use fxhash::FxHashMap;

use crate::items::item::{Item, ItemAttribute, ItemBehavior};
use crate::items::item_type::get_item_type;
use crate::utils::definitions::Position;
use crate::world::map::Map;
use crate::world::tile::{NestedItem, TileItem, TileItemExtras};

#[derive(Debug, Clone, Default)]
pub struct GroundItems {
    items: FxHashMap<(u16, u16, u8), Vec<(u8, Item)>>,
    /// State of the ground itself (`Tile::ground` is only a type).
    floors: FxHashMap<(u16, u16, u8), Item>,
}

fn key(position: &Position) -> (u16, u16, u8) {
    (position.x, position.y, position.z)
}

impl GroundItems {
    pub fn get(&self, position: &Position, slot: u8) -> Option<&Item> {
        let items = self.items.get(&key(position))?;
        items.iter().find(|(other, _)| *other == slot).map(|(_, item)| item)
    }

    pub fn get_mut(&mut self, position: &Position, slot: u8) -> Option<&mut Item> {
        let items = self.items.get_mut(&key(position))?;
        items.iter_mut().find(|(other, _)| *other == slot).map(|(_, item)| item)
    }

    /// Keep an item and return its slot, or 0 when the tile has no slot left.
    pub fn insert(&mut self, position: &Position, mut item: Item) -> u8 {
        let items = self.items.entry(key(position)).or_default();
        let used = |slot: u8| items.iter().any(|(other, _)| *other == slot);
        let wanted = item.ground_slot;
        let slot = if wanted != 0 && !used(wanted) {
            wanted
        } else {
            (1..=u8::MAX).find(|slot| !used(*slot)).unwrap_or(0)
        };
        if slot != 0 {
            item.ground_slot = slot;
            items.push((slot, item));
        }
        slot
    }

    pub fn remove(&mut self, position: &Position, slot: u8) -> Option<Item> {
        let items = self.items.get_mut(&key(position))?;
        let index = items.iter().position(|(other, _)| *other == slot)?;
        let (_, item) = items.remove(index);
        if items.is_empty() {
            self.items.remove(&key(position));
        }
        Some(item)
    }

    /// Drop everything of a tile.
    pub fn clear(&mut self, position: &Position) {
        self.items.remove(&key(position));
    }
}

/// The item needs more than the fields of a `TileItem`.
fn has_more_state(item: &Item) -> bool {
    let default_charges = get_item_type(item.type_id).map_or(0, |kind| kind.charges);
    item.ground_slot != 0
        || item.tier > 0
        || !item.attributes.is_empty()
        || !item.custom_attributes.is_empty()
        || item.count > u16::from(u8::MAX)
        || (item.charges > 0 && item.charges != default_charges)
        || item.loaded_from_map
        || matches!(item.behavior, ItemBehavior::Teleport { .. })
        || item.container.as_ref().is_some_and(|container| !container.items.is_empty())
}

fn subtype_of(item: &Item) -> u8 {
    if item.is_stackable() {
        item.count.clamp(1, u16::from(u8::MAX)) as u8
    } else if item.is_fluid() {
        item.fluid_type
    } else {
        1
    }
}

fn set_subtype(item: &mut Item, subtype: u8) {
    if item.is_stackable() {
        item.count = u16::from(subtype.max(1));
    } else if item.is_fluid() {
        item.fluid_type = subtype;
    }
}

fn from_nested(nested: &NestedItem) -> Item {
    let mut item = Item::new(0, nested.type_id);
    set_subtype(&mut item, nested.subtype);
    item.action_id = nested.action_id;
    item.unique_id = nested.unique_id;
    if nested.charges > 0 {
        item.charges = nested.charges;
    }
    if nested.duration > 0 {
        item.duration = nested.duration.min(i32::MAX as u32) as i32;
    }
    if let Some(text) = &nested.text {
        item.set_attribute_string(ItemAttribute::Text, text.clone());
    }
    if let Some(container) = item.container.as_mut() {
        container.items = nested.children.iter().map(from_nested).collect();
    }
    item
}

impl Map {
    /// The whole item behind an entry of a tile.
    pub fn full_item(&self, position: &Position, entry: &TileItem) -> Item {
        let mut item = match self.ground_items.get(position, entry.slot) {
            Some(item) => {
                let mut item = item.clone();
                // Transformed in place, for example by decay.
                item.type_id = entry.type_id;
                item
            }
            None => Item::new(0, entry.type_id),
        };
        // A stack above 255 does not fit in the entry.
        if item.count <= u16::from(u8::MAX) || entry.subtype != u8::MAX {
            set_subtype(&mut item, entry.subtype);
        }
        item.ground_slot = entry.slot;
        item.house_door_id = entry.house_door_id;
        item.action_id = entry.action_id;
        item.unique_id = entry.unique_id;
        if let Some(text) = &entry.text {
            item.set_attribute_string(ItemAttribute::Text, text.clone());
        }
        item
    }

    /// The entry of an item, whose extra state is kept aside.
    pub fn tile_item_of(&mut self, position: &Position, item: &Item) -> TileItem {
        let mut entry =
            TileItem::with_subtype_and_house_door(item.type_id, subtype_of(item), item.house_door_id);
        entry.action_id = item.action_id;
        entry.unique_id = item.unique_id;
        entry.text = item.get_attribute_string(ItemAttribute::Text).map(str::to_string);
        if has_more_state(item) {
            entry.slot = self.ground_items.insert(position, item.clone());
        }
        entry
    }

    /// The ground of a tile as an item.
    pub fn floor(&self, position: &Position) -> Option<Item> {
        let type_id = self.get_tile(position)?.ground? as u16;
        let mut item = match self.ground_items.floors.get(&key(position)) {
            Some(item) => item.clone(),
            None => Item::new(0, type_id),
        };
        item.type_id = type_id;
        Some(item)
    }

    /// Change the ground of a tile; `None` leaves the tile without one.
    pub fn set_floor(&mut self, position: &Position, item: Option<Item>) {
        let Some(tile) = self.get_tile_mut(position) else {
            return;
        };
        tile.ground = item.as_ref().map(|item| u32::from(item.type_id));
        match item {
            Some(item) if item.action_id != 0 || item.unique_id != 0 || has_more_state(&item) => {
                self.ground_items.floors.insert(key(position), item);
            }
            _ => {
                self.ground_items.floors.remove(&key(position));
            }
        }
    }

    /// Action id and unique id of the ground.
    pub fn floor_ids(&self, position: &Position) -> (u16, u16) {
        let floor = self.ground_items.floors.get(&key(position));
        floor.map_or((0, 0), |item| (item.action_id, item.unique_id))
    }

    /// Where the teleport at `index` of a tile leads: what a script set, or the
    /// destination of the map file.
    pub fn teleport_destination(&self, position: &Position, index: usize) -> Option<Position> {
        let entry = self.get_tile(position)?.items.get(index)?;
        match self.ground_items.get(position, entry.slot)?.behavior {
            ItemBehavior::Teleport { dest_x, dest_y, dest_z } => Some(Position::new(dest_x, dest_y, dest_z)),
            _ => None,
        }
    }

    /// Give an item what the map file says of it besides its `TileItem`.
    pub fn set_loaded_extras(&mut self, position: &Position, index: usize, extras: &TileItemExtras) {
        if extras.teleport_dest.is_none() && extras.charges == 0 {
            return;
        }
        let slot = self.ensure_slot(position, index);
        let Some(item) = self.ground_items.get_mut(position, slot) else { return };
        if let Some(to) = extras.teleport_dest {
            item.behavior = ItemBehavior::Teleport { dest_x: to.x, dest_y: to.y, dest_z: to.z };
        }
        if extras.charges != 0 {
            item.charges = extras.charges;
        }
    }

    /// Replace the items of a tile.
    pub fn set_ground(&mut self, position: &Position, items: &[Item]) {
        if self.get_tile(position).is_none() {
            return;
        }
        self.ground_items.clear(position);
        let entries: Vec<TileItem> =
            items.iter().map(|item| self.tile_item_of(position, item)).collect();
        if let Some(tile) = self.get_tile_mut(position) {
            tile.items = entries;
        }
    }

    /// Give a slot to the item at `index`, so that a window can follow it.
    pub fn ensure_slot(&mut self, position: &Position, index: usize) -> u8 {
        let Some(entry) = self.get_tile(position).and_then(|tile| tile.items.get(index)) else {
            return 0;
        };
        if entry.slot != 0 {
            return entry.slot;
        }
        let item = self.full_item(position, entry);
        let slot = self.ground_items.insert(position, item);
        if let Some(entry) = self.get_tile_mut(position).and_then(|tile| tile.items.get_mut(index)) {
            entry.slot = slot;
        }
        slot
    }

    /// Forget the state of items that left the tile some other way.
    pub fn prune_ground(&mut self, position: &Position) {
        let used: Vec<u8> = self
            .get_tile(position)
            .map(|tile| tile.items.iter().map(|item| item.slot).collect())
            .unwrap_or_default();
        if let Some(items) = self.ground_items.items.get_mut(&key(position)) {
            items.retain(|(slot, _)| used.contains(slot));
            if items.is_empty() {
                self.ground_items.items.remove(&key(position));
            }
        }
    }

    /// Turn the container contents read from the map file and from the house
    /// tables into items. Needs the item types.
    pub fn adopt_loaded_contents(&mut self) -> usize {
        let loaded = std::mem::take(&mut self.tile_item_contents);
        let count = loaded.len();
        for ((x, y, z, index), nested) in loaded {
            let position = Position::new(x, y, z);
            let slot = self.ensure_slot(&position, usize::from(index));
            if let Some(container) =
                self.ground_items.get_mut(&position, slot).and_then(|item| item.container.as_mut())
            {
                container.items = nested.iter().map(from_nested).collect();
            }
        }
        self.index_unique_items();
        count
    }

    fn index_unique_items(&mut self) {
        let of_items = self.tiles.values().flat_map(|tile| {
            tile.items.iter().map(|item| (item.unique_id, tile.position))
        });
        let of_floors = self.ground_items.floors.iter();
        let of_floors = of_floors.map(|(&(x, y, z), item)| (item.unique_id, Position::new(x, y, z)));
        self.unique_items = of_items.chain(of_floors).filter(|(id, _)| *id != 0).collect();
    }

    /// Where the item with a unique id is: its tile, and its index there (none
    /// for the ground).
    pub fn unique_item(&self, unique_id: u16) -> Option<(Position, Option<usize>)> {
        let position = *self.unique_items.get(&unique_id)?;
        if self.floor_ids(&position).1 == unique_id {
            return Some((position, None));
        }
        let items = &self.get_tile(&position)?.items;
        let index = items.iter().position(|item| item.unique_id == unique_id)?;
        Some((position, Some(index)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::tile::Tile;

    #[test]
    fn the_ground_keeps_what_a_script_wrote() {
        let position = Position::new(10, 10, 7);
        let mut map = Map::new();
        let mut tile = Tile::new(position);
        tile.ground = Some(4526);
        map.set_tile(tile);

        let mut floor = map.floor(&position).unwrap();
        floor.action_id = 5000;
        map.set_floor(&position, Some(floor.clone()));
        assert_eq!(map.floor_ids(&position), (5000, 0));

        floor.type_id = 4527;
        map.set_floor(&position, Some(floor));
        assert_eq!(map.get_tile(&position).unwrap().ground, Some(4527));
        assert_eq!(map.floor(&position).unwrap().action_id, 5000);

        map.set_floor(&position, None);
        assert!(map.floor(&position).is_none());
        assert_eq!(map.floor_ids(&position), (0, 0));
    }

    #[test]
    fn two_items_of_one_tile_keep_their_own_state() {
        let position = Position::new(10, 10, 7);
        let mut map = Map::new();
        map.set_tile(Tile::new(position));

        let item = |tier: u8| {
            let mut item = Item::new(0, 3000);
            item.tier = tier;
            item
        };
        map.set_ground(&position, &[item(1), item(0), item(3)]);
        let entries = map.get_tile(&position).unwrap().items.clone();
        assert_eq!(entries.iter().map(|e| e.slot).collect::<Vec<_>>(), [1, 0, 2]);
        let tiers: Vec<u8> =
            entries.iter().map(|entry| map.full_item(&position, entry).tier).collect();
        assert_eq!(tiers, [1, 0, 3]);

        // The first one goes away: the other keeps its slot.
        map.get_tile_mut(&position).unwrap().items.remove(0);
        map.prune_ground(&position);
        assert!(map.ground_items.get(&position, 1).is_none());
        assert_eq!(map.ground_items.get(&position, 2).unwrap().tier, 3);
    }
}
