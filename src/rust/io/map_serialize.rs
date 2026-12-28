//! The items of the houses in `tile_store`.
//!
//! C++ `IOMapSerialize`.

use std::collections::HashSet;

use tracing::warn;

use crate::items::item::{Item, ItemAttribute};
use crate::items::item_stream::Reader;
use crate::items::item_type::{get_item_type, ItemType};
use crate::utils::constants::MAX_CONTAINER_DEPTH;
use crate::utils::definitions::Position;
use crate::world::map::Map;

const KIND_TRASH_HOLDER: u8 = 30;
const KIND_CARPET: u8 = 38;

/// Rows of `tile_store`: the house and the items of one tile.
pub fn collect_house_tile_store_rows(map: &Map) -> Vec<(u32, Vec<u8>)> {
    let mut rows = Vec::new();
    for &(x, y, z) in map.house_tile_positions() {
        let position = Position::new(x, y, z);
        let Some((tile, house_id)) = map.get_tile(&position).and_then(|tile| Some((tile, tile.house_id?))) else {
            continue;
        };
        let items: Vec<Item> = tile
            .items
            .iter()
            .map(|entry| map.full_item(&position, entry))
            .filter(is_saved_to_houses)
            .collect();
        if items.is_empty() {
            continue;
        }
        let mut data = Vec::new();
        data.extend(x.to_le_bytes());
        data.extend(y.to_le_bytes());
        data.push(z);
        data.extend((items.len() as u32).to_le_bytes());
        for item in items.iter().rev() {
            item.write_to(&mut data);
        }
        rows.push((house_id, data));
    }
    rows
}

/// Put the stored items on the tiles of the houses that have an owner.
/// Returns how many tiles received them.
pub fn apply_house_tile_store_rows(
    map: &mut Map,
    rows: &[(u32, Vec<u8>)],
    owned_houses: &HashSet<u32>,
) -> usize {
    clear_houses(map);
    let mut applied = 0;
    for (house_id, data) in rows.iter().filter(|(house_id, _)| owned_houses.contains(house_id)) {
        let Some((position, items)) = read_row(data).or_else(|| read_old_row(data)) else {
            warn!("tile_store: a row of house {house_id} is broken");
            continue;
        };
        if map.get_tile(&position).is_none_or(|tile| tile.house_id != Some(*house_id)) {
            warn!("tile_store: {position:?} is no longer in house {house_id}");
            continue;
        }
        put_back(map, position, items);
        applied += 1;
    }
    applied
}

/// What the players can move does not come from the map file.
fn clear_houses(map: &mut Map) {
    let positions: Vec<_> = map.house_tile_positions().to_vec();
    for (x, y, z) in positions {
        let position = Position::new(x, y, z);
        let Some(tile) = map.get_tile(&position) else { continue };
        let stays = |type_id: u16| {
            get_item_type(type_id).is_none_or(|kind| {
                !kind.flags.moveable && !kind.is_bed() && kind.kind() != KIND_TRASH_HOLDER
            })
        };
        if tile.items.iter().all(|item| stays(item.type_id)) {
            continue;
        }
        let kept: Vec<Item> = tile
            .items
            .iter()
            .filter(|item| stays(item.type_id))
            .map(|entry| map.full_item(&position, entry))
            .collect();
        map.set_ground(&position, &kept);
    }
}

fn put_back(map: &mut Map, position: Position, stored: Vec<Item>) {
    let Some(tile) = map.get_tile(&position) else { return };
    let mut items: Vec<Item> = tile.items.iter().map(|entry| map.full_item(&position, entry)).collect();
    for item in stored {
        let Some(kind) = get_item_type(item.type_id) else { continue };
        if is_fixed(kind) {
            // The map changed since it was saved when there is none.
            if let Some(there) = items.iter_mut().find(|there| is_same_fixture(there, &item, kind)) {
                let from_map = (there.house_door_id, there.action_id, there.unique_id);
                *there = item;
                (there.house_door_id, there.action_id, there.unique_id) = from_map;
            }
        } else {
            items.push(item);
        }
    }
    map.set_ground(&position, &items);
}

/// Doors, blackboards and bookcases: part of the building.
fn is_fixed(kind: &ItemType) -> bool {
    !(kind.is_bed()
        || kind.flags.moveable
        || kind.is_wrapable()
        || matches!(kind.kind(), KIND_CARPET | KIND_TRASH_HOLDER))
}

fn is_same_fixture(there: &Item, stored: &Item, kind: &ItemType) -> bool {
    there.type_id == stored.type_id
        || kind.transform_to != 0 && there.type_id == kind.transform_to
        || kind.is_door() && get_item_type(there.type_id).is_some_and(ItemType::is_door)
}

/// C++ `Item::isSavedToHouses`.
fn is_saved_to_houses(item: &Item) -> bool {
    get_item_type(item.type_id).is_some_and(|kind| {
        !is_fixed(kind)
            || kind.is_door()
            || item.container.as_ref().is_some_and(|container| !container.items.is_empty())
            || kind.flags.writable
            || kind.transform_to != 0
    })
}

fn read_position(reader: &mut Reader) -> Option<Position> {
    Some(Position::new(reader.u16()?, reader.u16()?, reader.u8()?))
}

fn read_row(data: &[u8]) -> Option<(Position, Vec<Item>)> {
    let mut reader = Reader::new(data);
    let position = read_position(&mut reader)?;
    let mut items = Vec::new();
    for _ in 0..reader.u32()? {
        items.push(Item::read_from(&mut reader)?);
    }
    items.reverse();
    reader.is_empty().then_some((position, items))
}

// ── Rows written by this server before it had the format of the C++ one ──────

const OLD_HOUSE_DOOR: u8 = 1 << 0;
const OLD_TEXT: u8 = 1 << 1;
const OLD_CONTENTS: u8 = 1 << 2;

fn read_old_row(data: &[u8]) -> Option<(Position, Vec<Item>)> {
    let mut reader = Reader::new(data);
    let position = read_position(&mut reader)?;
    let items = read_old_items(&mut reader, 0)?;
    reader.is_empty().then_some((position, items))
}

fn read_old_items(reader: &mut Reader, depth: usize) -> Option<Vec<Item>> {
    if depth > MAX_CONTAINER_DEPTH {
        return None;
    }
    let mut items = Vec::new();
    for _ in 0..reader.u32()? {
        let mut item = Item::new(0, reader.u16()?);
        item.set_sub_type(reader.u8()?.into());
        item.action_id = reader.u16()?;
        item.unique_id = reader.u16()?;
        if depth > 0 {
            item.charges = reader.u16()?;
            item.duration = reader.u32()? as i32;
        }
        let flags = reader.u8()?;
        if flags & OLD_HOUSE_DOOR != 0 {
            item.house_door_id = Some(reader.u32()?);
        }
        if flags & OLD_TEXT != 0 {
            item.set_attribute_string(ItemAttribute::Text, reader.long_string()?);
        }
        if flags & OLD_CONTENTS != 0 {
            let contents = read_old_items(reader, depth + 1)?;
            if let Some(container) = item.ensure_container() {
                container.items = contents;
            }
        }
        items.push(item);
    }
    Some(items)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::items::item_type::use_item_types;
    use crate::world::tile::{Tile, TileItem};

    const HERE: Position = Position { x: 100, y: 200, z: 7 };
    const HOUSE: u32 = 7;
    const BAG: u16 = 2853;
    const SWORD: u16 = 3264;
    const CLOSED_DOOR: u16 = 1628;
    const OPEN_DOOR: u16 = 1629;
    const BOARD: u16 = 2598;
    const STATUE: u16 = 2025;

    /// A house of one tile with a door, a blackboard and a statue.
    fn house() -> Map {
        let kind = |id| ItemType { id, ..ItemType::default() };
        let mut kinds = [BAG, SWORD, CLOSED_DOOR, OPEN_DOOR, BOARD, STATUE].map(kind);
        for kind in &mut kinds {
            kind.flags.container = kind.id == BAG;
            kind.flags.moveable = matches!(kind.id, BAG | SWORD);
            kind.flags.door = matches!(kind.id, CLOSED_DOOR | OPEN_DOOR);
            kind.flags.writable = kind.id == BOARD;
        }
        use_item_types(kinds);
        let mut tile = Tile::new(HERE);
        tile.house_id = Some(HOUSE);
        tile.items = [CLOSED_DOOR, BOARD, STATUE].map(TileItem::new).to_vec();
        tile.items[0].house_door_id = Some(3);
        let mut map = Map::new();
        map.set_tile(tile);
        map
    }

    fn items(map: &Map) -> Vec<Item> {
        let entries = map.get_tile(&HERE).expect("tile").items.iter();
        entries.map(|entry| map.full_item(&HERE, entry)).collect()
    }

    fn ids(map: &Map) -> Vec<u16> {
        items(map).iter().map(|item| item.type_id).collect()
    }

    fn owned() -> HashSet<u32> {
        [HOUSE].into()
    }

    /// The house after somebody lived there.
    fn furnished() -> Map {
        let mut map = house();
        let mut items = items(&map);
        items[0].type_id = OPEN_DOOR;
        items[1].set_attribute_string(ItemAttribute::Text, "Olá".into());
        let mut sword = Item::new(0, SWORD);
        sword.tier = 4;
        sword.set_imbuement(1, 9, 3600);
        let mut bag = Item::new(0, BAG);
        bag.ensure_container().expect("bag").items = vec![sword.clone(), Item::new(0, BAG)];
        items.extend([sword, bag]);
        map.set_ground(&HERE, &items);
        map
    }

    #[test]
    fn the_house_comes_back_as_it_was() {
        let rows = collect_house_tile_store_rows(&furnished());
        assert_eq!(rows.len(), 1);
        let mut map = house();
        assert_eq!(apply_house_tile_store_rows(&mut map, &rows, &owned()), 1);
        assert_eq!(ids(&map), [OPEN_DOOR, BOARD, STATUE, SWORD, BAG]);
        let items = items(&map);
        assert_eq!(items[0].house_door_id, Some(3));
        assert_eq!(items[1].get_attribute_string(ItemAttribute::Text), Some("Olá"));
        assert_eq!((items[3].tier, items[3].get_imbuement(1)), (4, Some((9, 3600))));
        let inside = &items[4].container.as_ref().expect("bag").items;
        assert_eq!((inside[0].type_id, inside[0].tier, inside[1].type_id), (SWORD, 4, BAG));
        // Saving again gives the same bytes.
        assert_eq!(collect_house_tile_store_rows(&map), rows);
    }

    #[test]
    fn a_house_without_an_owner_is_empty() {
        let rows = collect_house_tile_store_rows(&furnished());
        let mut map = furnished();
        assert_eq!(apply_house_tile_store_rows(&mut map, &rows, &HashSet::new()), 0);
        assert_eq!(ids(&map), [OPEN_DOOR, BOARD, STATUE]);
    }

    #[test]
    fn a_broken_row_does_not_stop_the_others() {
        let mut rows = vec![(HOUSE, vec![0; 3]), (HOUSE, Vec::new())];
        rows.extend(collect_house_tile_store_rows(&furnished()));
        assert_eq!(apply_house_tile_store_rows(&mut house(), &rows, &owned()), 1);
        let mut elsewhere = house();
        elsewhere.get_tile_mut(&HERE).expect("tile").house_id = Some(99);
        assert_eq!(apply_house_tile_store_rows(&mut elsewhere, &rows, &owned()), 0);
    }

    #[test]
    fn a_row_of_the_old_format_is_read() {
        let mut data = Vec::new();
        data.extend(HERE.x.to_le_bytes());
        data.extend(HERE.y.to_le_bytes());
        data.push(HERE.z);
        data.extend(1u32.to_le_bytes());
        // A bag with action id 77 and a sword with a text inside.
        data.extend(BAG.to_le_bytes());
        data.extend([1, 77, 0, 0, 0, OLD_CONTENTS]);
        data.extend(1u32.to_le_bytes());
        data.extend(SWORD.to_le_bytes());
        data.extend([1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, OLD_TEXT]);
        data.extend(2u32.to_le_bytes());
        data.extend(b"hi");

        let mut map = house();
        assert_eq!(apply_house_tile_store_rows(&mut map, &[(HOUSE, data)], &owned()), 1);
        let bag = items(&map).pop().expect("bag");
        assert_eq!((bag.type_id, bag.action_id), (BAG, 77));
        let sword = &bag.container.as_ref().expect("bag").items[0];
        assert_eq!(sword.get_attribute_string(ItemAttribute::Text), Some("hi"));
    }
}
