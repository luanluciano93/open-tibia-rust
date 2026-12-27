//! Map serialization for dirty tiles and persisted house items.
//!
//! Maps to C++ `src/io/iomapserialize.cpp`.

use crate::items::item_type::get_item_type;
use crate::io::text::decode_cp1252;
use crate::utils::definitions::Position;
use crate::world::map::Map;
use crate::world::tile::{NestedItem, Tile, TileItem};
use std::collections::HashSet;
use std::io::{self, Cursor, ErrorKind, Read, Write};
use tracing::{info, warn};

const TILE_ITEM_FLAG_HOUSE_DOOR: u8 = 1 << 0;
const TILE_ITEM_FLAG_TEXT: u8 = 1 << 1;
const TILE_ITEM_FLAG_CONTENTS: u8 = 1 << 2;

/// Maximum byte length accepted for any text field on disk. Tibia text is
/// u16-bounded by protocol; the on-disk format uses a u32 prefix so a
/// crafted/corrupt save could otherwise reserve 4 GiB. Matches the OTBM cap.
const MAX_TILE_TEXT_BYTES: usize = u16::MAX as usize;

/// Hard depth limit to match the OTBM loader — guards against runaway writes
/// on malformed data. Matches `MAX_CONTAINER_DEPTH` in `otbm.rs`.
const MAX_NESTED_DEPTH: u8 = 16;

/// Save all dirty tiles to a binary file.
/// Format: [u32 count][for each: u16 x, u16 y, u8 z, u16 ground_id, u16 item_count, [u16 item_type_id]...]
pub fn save_dirty_tiles(
    map: &Map,
    dirty: &HashSet<(u16, u16, u8)>,
    path: &str,
) -> std::io::Result<usize> {
    if dirty.is_empty() {
        return Ok(0);
    }

    let mut file = std::fs::File::create(path)?;
    let mut count = 0u32;

    file.write_all(&0u32.to_le_bytes())?;

    for &(x, y, z) in dirty {
        let pos = crate::utils::definitions::Position { x, y, z };
        if let Some(tile) = map.get_tile(&pos) {
            file.write_all(&x.to_le_bytes())?;
            file.write_all(&y.to_le_bytes())?;
            file.write_all(&[z])?;

            let ground_id = tile.ground.unwrap_or(0) as u16;
            file.write_all(&ground_id.to_le_bytes())?;

            let item_count = tile.items.len() as u16;
            file.write_all(&item_count.to_le_bytes())?;
            for item in &tile.items {
                file.write_all(&item.type_id.to_le_bytes())?;
            }

            count += 1;
        }
    }

    file.flush()?;
    let mut file = std::fs::OpenOptions::new().write(true).open(path)?;
    file.write_all(&count.to_le_bytes())?;

    info!("Saved {} dirty tiles to {}", count, path);
    Ok(count as usize)
}

/// Load saved tiles and apply modifications to the map.
pub fn load_saved_tiles(map: &mut Map, path: &str) -> std::io::Result<usize> {
    let data = match std::fs::read(path) {
        Ok(d) => d,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(e) => return Err(e),
    };

    if data.len() < 4 {
        return Ok(0);
    }

    let count = u32::from_le_bytes([data[0], data[1], data[2], data[3]]) as usize;
    let mut pos = 4;
    let mut loaded = 0;

    for _ in 0..count {
        if pos + 9 > data.len() {
            break;
        }

        let x = u16::from_le_bytes([data[pos], data[pos + 1]]);
        let y = u16::from_le_bytes([data[pos + 2], data[pos + 3]]);
        let z = data[pos + 4];
        let ground_id = u16::from_le_bytes([data[pos + 5], data[pos + 6]]);
        let item_count = u16::from_le_bytes([data[pos + 7], data[pos + 8]]) as usize;
        pos += 9;

        let tile_pos = crate::utils::definitions::Position { x, y, z };
        if let Some(tile) = map.get_tile_mut(&tile_pos) {
            tile.ground = if ground_id > 0 {
                Some(ground_id as u32)
            } else {
                None
            };
            tile.items.clear();
            for _ in 0..item_count {
                if pos + 2 > data.len() {
                    break;
                }
                let item_type = u16::from_le_bytes([data[pos], data[pos + 1]]);
                pos += 2;
                tile.items.push(TileItem::new(item_type));
            }
            loaded += 1;
        }
    }

    if loaded > 0 {
        info!("Loaded {} saved tile modifications from {}", loaded, path);
    }
    Ok(loaded)
}

/// Collects house tiles into `tile_store` rows.
pub fn collect_house_tile_store_rows(map: &Map) -> Vec<(u32, Vec<u8>)> {
    // Use the cached house-tile index instead of scanning all ~18M tiles.
    // Built lazily on first call via `Map::house_tile_positions()`; rebuilt
    // only when a house_id changes at runtime (rare — house purchase).
    let positions = map.house_tile_positions();
    let mut house_tiles: Vec<&Tile> = positions
        .iter()
        .filter_map(|&(x, y, z)| map.get_tile(&Position::new(x, y, z)))
        .collect();
    house_tiles.sort_by_key(|tile| {
        (
            tile.house_id.unwrap_or_default(),
            tile.position.z,
            tile.position.y,
            tile.position.x,
        )
    });

    let mut rows = Vec::new();

    for tile in house_tiles {
        let Some(house_id) = tile.house_id else {
            continue;
        };

        // Keep the original indices so we can look up nested contents in the
        // sidecar while we filter.
        let kept: Vec<(u16, &TileItem)> = tile
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| should_save_house_item(item))
            .map(|(idx, item)| (idx as u16, item))
            .collect();

        if kept.is_empty() {
            continue;
        }

        let mut data = Vec::with_capacity(16 + kept.len() * 32);
        data.extend_from_slice(&tile.position.x.to_le_bytes());
        data.extend_from_slice(&tile.position.y.to_le_bytes());
        data.push(tile.position.z);
        data.extend_from_slice(&(kept.len() as u32).to_le_bytes());

        for (idx, item) in &kept {
            let contents = map
                .get_tile_item_contents(&tile.position, *idx)
                .unwrap_or(&[]);
            write_tile_item(&mut data, item, contents);
        }

        rows.push((house_id, data));
    }

    rows
}

/// Applies `tile_store` rows to the current map.
pub fn apply_house_tile_store_rows(map: &mut Map, rows: &[(u32, Vec<u8>)]) -> io::Result<usize> {
    let mut applied = 0usize;

    for (house_id, data) in rows {
        let (position, items) = read_house_tile_row(data)?;

        let Some(tile) = map.get_tile_mut(&position) else {
            warn!(
                "apply_house_tile_store: skipping row house_id={} at {:?} — \
                 tile not present in target map",
                house_id, position
            );
            continue;
        };
        if let Some(tile_house_id) = tile.house_id {
            if tile_house_id != *house_id {
                warn!(
                    "apply_house_tile_store: skipping row house_id={} at {:?} — \
                     tile is now owned by house_id={} (probably moved/destroyed)",
                    house_id, position, tile_house_id
                );
                continue;
            }
        }

        // Drop dynamic items (they'll be re-added) and also scrub any stale
        // nested-item sidecar rows for this tile — the incoming rows are the
        // new source of truth.
        let dynamic_indices: Vec<u16> = tile
            .items
            .iter()
            .enumerate()
            .filter(|(_, i)| is_dynamic_house_item(i))
            .map(|(idx, _)| idx as u16)
            .collect();
        tile.items.retain(|item| !is_dynamic_house_item(item));
        for idx in dynamic_indices {
            map.tile_item_contents
                .remove(&(position.x, position.y, position.z, idx));
        }

        // Fetch tile again mutably after the sidecar scrub.
        let Some(tile) = map.get_tile_mut(&position) else {
            continue;
        };

        // Plan inserts so we know each item's final index in `tile.items`
        // before we touch the sidecar.
        let mut planned: Vec<(usize, Vec<NestedItem>)> = Vec::new();
        for (item, contents) in items {
            if is_stationary_house_item(&item) {
                if let Some(existing_idx) = tile.items.iter().position(|current| {
                    current.type_id == item.type_id && is_stationary_house_item(current)
                }) {
                    copy_tile_item_state(&mut tile.items[existing_idx], &item);
                    planned.push((existing_idx, contents));
                } else {
                    tile.items.push(item);
                    planned.push((tile.items.len() - 1, contents));
                }
            } else {
                tile.items.push(item);
                planned.push((tile.items.len() - 1, contents));
            }
        }

        for (idx, contents) in planned {
            if contents.is_empty() {
                map.tile_item_contents
                    .remove(&(position.x, position.y, position.z, idx as u16));
            } else {
                map.set_tile_item_contents(position, idx as u16, contents);
            }
        }

        applied += 1;
    }

    Ok(applied)
}

fn write_tile_item(data: &mut Vec<u8>, item: &TileItem, contents: &[NestedItem]) {
    data.extend_from_slice(&item.type_id.to_le_bytes());
    data.push(item.subtype);
    data.extend_from_slice(&item.action_id.to_le_bytes());
    data.extend_from_slice(&item.unique_id.to_le_bytes());

    let mut flags = 0u8;
    if item.house_door_id.is_some() {
        flags |= TILE_ITEM_FLAG_HOUSE_DOOR;
    }
    if item.text.is_some() {
        flags |= TILE_ITEM_FLAG_TEXT;
    }
    if !contents.is_empty() {
        flags |= TILE_ITEM_FLAG_CONTENTS;
    }
    data.push(flags);

    if let Some(house_door_id) = item.house_door_id {
        data.extend_from_slice(&house_door_id.to_le_bytes());
    }
    if let Some(text) = &item.text {
        let bytes = text.as_bytes();
        data.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        data.extend_from_slice(bytes);
    }
    if !contents.is_empty() {
        write_nested_items(data, contents, 0);
    }
}

fn write_nested_items(data: &mut Vec<u8>, items: &[NestedItem], depth: u8) {
    if depth > MAX_NESTED_DEPTH {
        data.extend_from_slice(&0u32.to_le_bytes());
        return;
    }
    data.extend_from_slice(&(items.len() as u32).to_le_bytes());
    for item in items {
        data.extend_from_slice(&item.type_id.to_le_bytes());
        data.push(item.subtype);
        data.extend_from_slice(&item.action_id.to_le_bytes());
        data.extend_from_slice(&item.unique_id.to_le_bytes());
        data.extend_from_slice(&item.charges.to_le_bytes());
        data.extend_from_slice(&item.duration.to_le_bytes());

        let has_text = item.text.is_some();
        let has_children = !item.children.is_empty();
        let mut nested_flags = 0u8;
        if has_text {
            nested_flags |= TILE_ITEM_FLAG_TEXT;
        }
        if has_children {
            nested_flags |= TILE_ITEM_FLAG_CONTENTS;
        }
        data.push(nested_flags);

        if let Some(text) = &item.text {
            let bytes = text.as_bytes();
            data.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
            data.extend_from_slice(bytes);
        }
        if has_children {
            write_nested_items(data, &item.children, depth + 1);
        }
    }
}

fn read_nested_items(
    cursor: &mut Cursor<&[u8]>,
    depth: u8,
) -> io::Result<Vec<NestedItem>> {
    if depth > MAX_NESTED_DEPTH {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            "nested item depth exceeded",
        ));
    }
    let count = read_u32(cursor)? as usize;
    let mut items = Vec::with_capacity(count);
    for _ in 0..count {
        let type_id = read_u16(cursor)?;
        let subtype = read_u8(cursor)?;
        let action_id = read_u16(cursor)?;
        let unique_id = read_u16(cursor)?;
        let charges = read_u16(cursor)?;
        let duration = read_u32(cursor)?;
        let nested_flags = read_u8(cursor)?;

        let text = if nested_flags & TILE_ITEM_FLAG_TEXT != 0 {
            let len = read_u32(cursor)? as usize;
            if len > MAX_TILE_TEXT_BYTES {
                return Err(io::Error::new(
                    ErrorKind::InvalidData,
                    format!(
                        "nested item text length {} exceeds max {}",
                        len, MAX_TILE_TEXT_BYTES
                    ),
                ));
            }
            let mut bytes = vec![0u8; len];
            cursor.read_exact(&mut bytes)?;
            // Tibia text is CP-1252. decode_cp1252 is total — never fails.
            Some(decode_cp1252(&bytes))
        } else {
            None
        };

        let children = if nested_flags & TILE_ITEM_FLAG_CONTENTS != 0 {
            read_nested_items(cursor, depth + 1)?
        } else {
            Vec::new()
        };

        items.push(NestedItem {
            type_id,
            subtype,
            action_id,
            unique_id,
            text,
            charges,
            duration,
            children,
        });
    }
    Ok(items)
}

fn read_house_tile_row(
    data: &[u8],
) -> io::Result<(
    crate::utils::definitions::Position,
    Vec<(TileItem, Vec<NestedItem>)>,
)> {
    let mut cursor = Cursor::new(data);
    let x = read_u16(&mut cursor)?;
    let y = read_u16(&mut cursor)?;
    let z = read_u8(&mut cursor)?;
    let item_count = read_u32(&mut cursor)? as usize;

    let mut items = Vec::with_capacity(item_count);
    for _ in 0..item_count {
        let type_id = read_u16(&mut cursor)?;
        let subtype = read_u8(&mut cursor)?;
        let action_id = read_u16(&mut cursor)?;
        let unique_id = read_u16(&mut cursor)?;
        let flags = read_u8(&mut cursor)?;
        let house_door_id = if flags & TILE_ITEM_FLAG_HOUSE_DOOR != 0 {
            Some(read_u32(&mut cursor)?)
        } else {
            None
        };
        let text = if flags & TILE_ITEM_FLAG_TEXT != 0 {
            let len = read_u32(&mut cursor)? as usize;
            if len > MAX_TILE_TEXT_BYTES {
                return Err(io::Error::new(
                    ErrorKind::InvalidData,
                    format!(
                        "tile item text length {} exceeds max {}",
                        len, MAX_TILE_TEXT_BYTES
                    ),
                ));
            }
            let mut bytes = vec![0u8; len];
            cursor.read_exact(&mut bytes)?;
            // Tibia text is CP-1252. decode_cp1252 is total — never fails.
            Some(decode_cp1252(&bytes))
        } else {
            None
        };
        let contents = if flags & TILE_ITEM_FLAG_CONTENTS != 0 {
            read_nested_items(&mut cursor, 0)?
        } else {
            Vec::new()
        };

        items.push((
            TileItem {
                type_id,
                subtype,
                action_id,
                unique_id,
                house_door_id,
                text,
            },
            contents,
        ));
    }

    Ok((crate::utils::definitions::Position::new(x, y, z), items))
}

fn should_save_house_item(item: &TileItem) -> bool {
    let Some(item_type) = get_item_type(item.type_id) else {
        return true;
    };

    item_type.flags.moveable
        || item_type.flags.container
        || item_type.flags.wrapable
        || item_type.flags.door
        || item_type.flags.bed
        || item_type.flags.writable
        || item_type.flags.readable
        || item.text.is_some()
        || item.action_id != 0
        || item.unique_id != 0
}

fn is_stationary_house_item(item: &TileItem) -> bool {
    match get_item_type(item.type_id) {
        Some(item_type) => {
            item_type.flags.door
                || item_type.flags.bed
                || item_type.flags.writable
                || item_type.flags.readable
        }
        None => item.house_door_id.is_some() || item.text.is_some(),
    }
}

fn is_dynamic_house_item(item: &TileItem) -> bool {
    should_save_house_item(item) && !is_stationary_house_item(item)
}

fn copy_tile_item_state(dst: &mut TileItem, src: &TileItem) {
    dst.subtype = src.subtype;
    dst.action_id = src.action_id;
    dst.unique_id = src.unique_id;
    dst.house_door_id = src.house_door_id;
    dst.text = src.text.clone();
}

fn read_u8(cursor: &mut Cursor<&[u8]>) -> io::Result<u8> {
    let mut buf = [0u8; 1];
    cursor.read_exact(&mut buf)?;
    Ok(buf[0])
}

fn read_u16(cursor: &mut Cursor<&[u8]>) -> io::Result<u16> {
    let mut buf = [0u8; 2];
    cursor.read_exact(&mut buf)?;
    Ok(u16::from_le_bytes(buf))
}

fn read_u32(cursor: &mut Cursor<&[u8]>) -> io::Result<u32> {
    let mut buf = [0u8; 4];
    cursor.read_exact(&mut buf)?;
    Ok(u32::from_le_bytes(buf))
}

#[cfg(test)]
mod tests {
    use super::{apply_house_tile_store_rows, collect_house_tile_store_rows};
    use crate::utils::definitions::Position;
    use crate::world::map::Map;
    use crate::world::tile::{NestedItem, Tile, TileItem};

    #[test]
    fn house_tile_store_round_trip_restores_tile_items() {
        let pos = Position::new(100, 200, 7);

        let mut source_tile = Tile::new(pos);
        source_tile.house_id = Some(7);
        source_tile.items.push(TileItem {
            type_id: 2160,
            subtype: 8,
            action_id: 77,
            unique_id: 88,
            house_door_id: None,
            text: None,
        });
        source_tile.items.push(TileItem {
            type_id: 1234,
            subtype: 1,
            action_id: 0,
            unique_id: 0,
            house_door_id: Some(55),
            text: Some("Owner access".to_string()),
        });

        let mut source_map = Map::new();
        source_map.set_tile(source_tile);

        let rows = collect_house_tile_store_rows(&source_map);
        assert_eq!(rows.len(), 1);

        let mut target_tile = Tile::new(pos);
        target_tile.house_id = Some(7);
        target_tile.items.push(TileItem::new(9999));
        target_tile.items.push(TileItem {
            type_id: 1234,
            subtype: 1,
            action_id: 0,
            unique_id: 0,
            house_door_id: Some(55),
            text: None,
        });

        let mut target_map = Map::new();
        target_map.set_tile(target_tile);

        let applied = apply_house_tile_store_rows(&mut target_map, &rows).unwrap();
        assert_eq!(applied, 1);

        let tile = target_map.get_tile(&pos).unwrap();
        assert!(tile.items.iter().any(|item| {
            item.type_id == 2160
                && item.subtype == 8
                && item.action_id == 77
                && item.unique_id == 88
        }));
        assert!(tile.items.iter().any(|item| {
            item.type_id == 1234
                && item.house_door_id == Some(55)
                && item.text.as_deref() == Some("Owner access")
        }));
        assert!(!tile.items.iter().any(|item| item.type_id == 9999));
    }

    // ════════════════════════════════════════════════════════════════════
    // Fase 9v — extra coverage (sessao 19/20 wiring + low-level helpers)
    // ════════════════════════════════════════════════════════════════════

    #[test]
    fn save_dirty_tiles_empty_set_writes_no_file() {
        // Spec: empty dirty set returns Ok(0) and skips IO entirely.
        let map = Map::new();
        let dirty: std::collections::HashSet<(u16, u16, u8)> = std::collections::HashSet::new();
        let path = std::env::temp_dir().join("dirty_empty_test.bin");
        let path_str = path.to_str().unwrap();
        let _ = std::fs::remove_file(&path);
        let count = super::save_dirty_tiles(&map, &dirty, path_str).unwrap();
        assert_eq!(count, 0);
        assert!(!path.exists(), "no file should be created for empty set");
    }

    #[test]
    fn load_saved_tiles_missing_file_returns_zero() {
        let mut map = Map::new();
        let path = std::env::temp_dir().join("__nonexistent_tiles_file_xyz.bin");
        let _ = std::fs::remove_file(&path);
        let loaded = super::load_saved_tiles(&mut map, path.to_str().unwrap()).unwrap();
        assert_eq!(loaded, 0);
    }

    #[test]
    fn load_saved_tiles_truncated_header_returns_zero() {
        // Spec: data shorter than 4 bytes is treated as "nothing to load".
        let path = std::env::temp_dir().join("dirty_truncated.bin");
        std::fs::write(&path, b"ab").unwrap();
        let mut map = Map::new();
        let loaded = super::load_saved_tiles(&mut map, path.to_str().unwrap()).unwrap();
        assert_eq!(loaded, 0);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn save_and_load_dirty_tiles_round_trip() {
        let pos = Position::new(500, 600, 7);
        let mut tile = Tile::new(pos);
        tile.ground = Some(4567);
        tile.items.push(TileItem::new(1234));
        tile.items.push(TileItem::new(5678));

        let mut source = Map::new();
        source.set_tile(tile);

        let mut dirty = std::collections::HashSet::new();
        dirty.insert((pos.x, pos.y, pos.z));

        let path = std::env::temp_dir().join("dirty_rt.bin");
        let path_str = path.to_str().unwrap();

        let saved = super::save_dirty_tiles(&source, &dirty, path_str).unwrap();
        assert_eq!(saved, 1);

        // Apply onto a fresh map that already has the tile shell.
        let mut target = Map::new();
        target.set_tile(Tile::new(pos));
        let loaded = super::load_saved_tiles(&mut target, path_str).unwrap();
        assert_eq!(loaded, 1);

        let restored = target.get_tile(&pos).unwrap();
        assert_eq!(restored.ground, Some(4567));
        assert_eq!(restored.items.len(), 2);
        assert_eq!(restored.items[0].type_id, 1234);
        assert_eq!(restored.items[1].type_id, 5678);

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn save_dirty_tiles_skips_unknown_positions() {
        // Spec: dirty entries that have no tile in the map are silently skipped
        // (they don't appear in the count and don't write data).
        let pos_real = Position::new(10, 20, 7);
        let mut tile = Tile::new(pos_real);
        tile.ground = Some(100);
        let mut source = Map::new();
        source.set_tile(tile);

        let mut dirty = std::collections::HashSet::new();
        dirty.insert((pos_real.x, pos_real.y, pos_real.z));
        dirty.insert((9999, 9999, 7)); // ghost — no tile here

        let path = std::env::temp_dir().join("dirty_skip.bin");
        let path_str = path.to_str().unwrap();
        let saved = super::save_dirty_tiles(&source, &dirty, path_str).unwrap();
        assert_eq!(saved, 1, "ghost dirty entries should not be persisted");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn save_dirty_tiles_persists_ground_zero_as_none() {
        // Tile with no ground writes ground_id=0; on load that becomes None.
        let pos = Position::new(11, 22, 5);
        let tile = Tile::new(pos);
        // tile.ground is None by default
        let mut source = Map::new();
        source.set_tile(tile);

        let mut dirty = std::collections::HashSet::new();
        dirty.insert((pos.x, pos.y, pos.z));

        let path = std::env::temp_dir().join("dirty_no_ground.bin");
        let path_str = path.to_str().unwrap();
        super::save_dirty_tiles(&source, &dirty, path_str).unwrap();

        let mut target = Map::new();
        let mut shell = Tile::new(pos);
        shell.ground = Some(99); // dummy starting ground
        target.set_tile(shell);

        super::load_saved_tiles(&mut target, path_str).unwrap();
        let restored = target.get_tile(&pos).unwrap();
        assert_eq!(restored.ground, None, "ground_id 0 should map back to None");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn apply_house_tile_store_rows_skips_when_house_id_mismatches() {
        let pos = Position::new(1, 1, 7);

        // Build a row that claims to belong to house 7.
        let mut source_tile = Tile::new(pos);
        source_tile.house_id = Some(7);
        source_tile.items.push(TileItem {
            type_id: 2160,
            subtype: 1,
            action_id: 0,
            unique_id: 0,
            house_door_id: None,
            text: None,
        });
        let mut source_map = Map::new();
        source_map.set_tile(source_tile);

        let rows = collect_house_tile_store_rows(&source_map);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].0, 7);

        // Target tile claims to belong to a DIFFERENT house — mismatch must
        // skip the apply.
        let mut target_tile = Tile::new(pos);
        target_tile.house_id = Some(99);
        let mut target_map = Map::new();
        target_map.set_tile(target_tile);

        let applied = apply_house_tile_store_rows(&mut target_map, &rows).unwrap();
        assert_eq!(applied, 0);
        let restored = target_map.get_tile(&pos).unwrap();
        assert!(
            restored.items.is_empty(),
            "mismatched house_id must not inject items"
        );
    }

    #[test]
    fn apply_house_tile_store_rows_skips_unknown_positions() {
        let pos = Position::new(50, 60, 4);

        // Build a row from a source map that has the tile.
        let mut source_tile = Tile::new(pos);
        source_tile.house_id = Some(3);
        source_tile.items.push(TileItem::new(1500));
        let mut source_map = Map::new();
        source_map.set_tile(source_tile);
        let rows = collect_house_tile_store_rows(&source_map);

        // Target map has no tile at that position at all — must skip.
        let mut target_map = Map::new();
        let applied = apply_house_tile_store_rows(&mut target_map, &rows).unwrap();
        assert_eq!(applied, 0);
    }

    #[test]
    fn collect_house_tile_store_rows_skips_kept_empty_tile() {
        // Tile with only ground (no movable/dynamic items) must NOT produce a row.
        let pos = Position::new(7, 7, 6);
        let mut tile = Tile::new(pos);
        tile.house_id = Some(11);
        tile.ground = Some(101);
        let mut map = Map::new();
        map.set_tile(tile);

        let rows = collect_house_tile_store_rows(&map);
        assert!(
            rows.is_empty(),
            "ground-only house tile produces no row (nothing to persist)"
        );
    }

    #[test]
    fn apply_house_tile_store_rows_drops_stale_dynamic_items() {
        // Tile starts with a stale dynamic item that is NOT in the incoming row.
        // Apply must remove it.
        let pos = Position::new(2, 2, 7);

        // Source has a single dynamic moveable. Check item type is moveable
        // (we use a known stackable with moveable flag — gold coin 2148).
        let mut src_tile = Tile::new(pos);
        src_tile.house_id = Some(8);
        src_tile.items.push(TileItem {
            type_id: 2148,
            subtype: 5,
            action_id: 0,
            unique_id: 0,
            house_door_id: None,
            text: None,
        });
        let mut source_map = Map::new();
        source_map.set_tile(src_tile);
        let rows = collect_house_tile_store_rows(&source_map);

        // Target has a STALE dynamic gold coin that is not in the row.
        let mut tgt_tile = Tile::new(pos);
        tgt_tile.house_id = Some(8);
        tgt_tile.items.push(TileItem {
            type_id: 2148,
            subtype: 99, // pretends to be 99 stale gold
            action_id: 0,
            unique_id: 0,
            house_door_id: None,
            text: None,
        });
        let mut target_map = Map::new();
        target_map.set_tile(tgt_tile);

        let applied = apply_house_tile_store_rows(&mut target_map, &rows).unwrap();
        assert_eq!(applied, 1);

        let tile = target_map.get_tile(&pos).unwrap();
        // Gold should now be the source value, not the stale 99.
        let gold = tile.items.iter().find(|i| i.type_id == 2148).unwrap();
        assert_eq!(gold.subtype, 5);
        // Only one entry — stale dropped.
        assert_eq!(tile.items.len(), 1);
    }

    #[test]
    fn empty_rows_apply_returns_zero() {
        let mut map = Map::new();
        let applied = apply_house_tile_store_rows(&mut map, &[]).unwrap();
        assert_eq!(applied, 0);
    }

    #[test]
    fn apply_house_tile_store_rows_rejects_truncated_data() {
        // A row with completely truncated data should error out.
        let mut map = Map::new();
        let rows = vec![(1u32, vec![0u8; 3])]; // < 5 bytes → cant read x/y/z
        let result = apply_house_tile_store_rows(&mut map, &rows);
        assert!(result.is_err());
    }

    #[test]
    fn round_trip_preserves_action_and_unique_ids() {
        let pos = Position::new(13, 13, 7);
        let mut src = Tile::new(pos);
        src.house_id = Some(2);
        src.items.push(TileItem {
            type_id: 1987,
            subtype: 1,
            action_id: 12345,
            unique_id: 54321,
            house_door_id: None,
            text: None,
        });
        let mut sm = Map::new();
        sm.set_tile(src);

        let rows = collect_house_tile_store_rows(&sm);
        assert_eq!(rows.len(), 1);

        let mut tm = Map::new();
        let mut shell = Tile::new(pos);
        shell.house_id = Some(2);
        tm.set_tile(shell);
        apply_house_tile_store_rows(&mut tm, &rows).unwrap();

        let tile = tm.get_tile(&pos).unwrap();
        let item = tile.items.iter().find(|i| i.type_id == 1987).unwrap();
        assert_eq!(item.action_id, 12345);
        assert_eq!(item.unique_id, 54321);
    }

    #[test]
    fn round_trip_preserves_text_attribute() {
        let pos = Position::new(20, 20, 7);
        let mut src = Tile::new(pos);
        src.house_id = Some(50);
        // Use a "writable" item; sign id 1949 is conventionally writable in
        // datapacks. The test merely round-trips text bytes; if no item-type
        // is registered, `should_save_house_item` falls back to text.is_some().
        src.items.push(TileItem {
            type_id: 1949,
            subtype: 1,
            action_id: 0,
            unique_id: 0,
            house_door_id: None,
            text: Some("My quest letter".to_string()),
        });
        let mut sm = Map::new();
        sm.set_tile(src);
        let rows = collect_house_tile_store_rows(&sm);
        assert_eq!(rows.len(), 1);

        let mut tm = Map::new();
        let mut shell = Tile::new(pos);
        shell.house_id = Some(50);
        tm.set_tile(shell);
        apply_house_tile_store_rows(&mut tm, &rows).unwrap();
        let tile = tm.get_tile(&pos).unwrap();
        let it = tile
            .items
            .iter()
            .find(|i| i.type_id == 1949)
            .expect("text-bearing item missing after apply");
        assert_eq!(it.text.as_deref(), Some("My quest letter"));
    }

    #[test]
    fn round_trip_preserves_house_door_id() {
        let pos = Position::new(31, 32, 7);
        let mut src = Tile::new(pos);
        src.house_id = Some(101);
        src.items.push(TileItem {
            type_id: 2000,
            subtype: 1,
            action_id: 0,
            unique_id: 0,
            house_door_id: Some(7),
            text: None,
        });
        let mut sm = Map::new();
        sm.set_tile(src);
        let rows = collect_house_tile_store_rows(&sm);
        assert_eq!(rows.len(), 1);

        let mut tm = Map::new();
        let mut shell = Tile::new(pos);
        shell.house_id = Some(101);
        // A pre-existing stationary entry (door) with same door id stays in place.
        shell.items.push(TileItem {
            type_id: 2000,
            subtype: 1,
            action_id: 0,
            unique_id: 0,
            house_door_id: Some(7),
            text: None,
        });
        tm.set_tile(shell);

        apply_house_tile_store_rows(&mut tm, &rows).unwrap();
        let tile = tm.get_tile(&pos).unwrap();
        // Should still have exactly one door, with door_id 7 preserved.
        let doors: Vec<_> = tile
            .items
            .iter()
            .filter(|i| i.house_door_id == Some(7))
            .collect();
        assert_eq!(doors.len(), 1);
    }

    #[test]
    fn round_trip_via_intermediate_buffer_preserves_nested_text() {
        // Round-trips a single nested text node through write/read helpers.
        let pos = Position::new(40, 40, 7);
        let mut src = Tile::new(pos);
        src.house_id = Some(7);
        src.items.push(TileItem::new(1987));
        let mut sm = Map::new();
        sm.set_tile(src);

        let nested = vec![NestedItem {
            type_id: 2376,
            subtype: 1,
            action_id: 9,
            unique_id: 19,
            text: Some("hi".to_string()),
            charges: 5,
            duration: 12345,
            children: Vec::new(),
        }];
        sm.set_tile_item_contents(pos, 0, nested);

        let rows = collect_house_tile_store_rows(&sm);
        assert_eq!(rows.len(), 1);

        let mut tm = Map::new();
        let mut shell = Tile::new(pos);
        shell.house_id = Some(7);
        tm.set_tile(shell);
        apply_house_tile_store_rows(&mut tm, &rows).unwrap();

        let tile = tm.get_tile(&pos).unwrap();
        let (idx, _) = tile
            .items
            .iter()
            .enumerate()
            .find(|(_, it)| it.type_id == 1987)
            .expect("container missing after round-trip");
        let contents = tm.get_tile_item_contents(&pos, idx as u16).unwrap();
        assert_eq!(contents.len(), 1);
        assert_eq!(contents[0].type_id, 2376);
        assert_eq!(contents[0].text.as_deref(), Some("hi"));
        assert_eq!(contents[0].charges, 5);
        assert_eq!(contents[0].duration, 12345);
    }

    #[test]
    fn collect_rows_sorts_by_house_then_position() {
        // Two tiles in different houses; rows should come back sorted by
        // (house_id, z, y, x).
        let pos_a = Position::new(50, 50, 7);
        let pos_b = Position::new(10, 10, 7);
        let pos_c = Position::new(60, 60, 6);

        let mut tile_a = Tile::new(pos_a);
        tile_a.house_id = Some(20);
        tile_a.items.push(TileItem::new(2148));
        let mut tile_b = Tile::new(pos_b);
        tile_b.house_id = Some(10);
        tile_b.items.push(TileItem::new(2148));
        let mut tile_c = Tile::new(pos_c);
        tile_c.house_id = Some(20);
        tile_c.items.push(TileItem::new(2148));

        let mut map = Map::new();
        map.set_tile(tile_a);
        map.set_tile(tile_b);
        map.set_tile(tile_c);

        let rows = collect_house_tile_store_rows(&map);
        assert_eq!(rows.len(), 3);
        // First row should be house 10 (lower id).
        assert_eq!(rows[0].0, 10);
        // Then house 20, with z=6 before z=7.
        assert_eq!(rows[1].0, 20);
        assert_eq!(rows[2].0, 20);
    }

    #[test]
    fn house_tile_store_round_trip_preserves_nested_items() {
        // Source tile with a container carrying a sword + a stacked gold bag.
        let pos = Position::new(300, 400, 6);

        let mut source_tile = Tile::new(pos);
        source_tile.house_id = Some(42);
        source_tile.items.push(TileItem {
            type_id: 1987, // a "bag" — we treat index 0 as the container
            subtype: 1,
            action_id: 123,
            unique_id: 0,
            house_door_id: None,
            text: None,
        });

        let mut source_map = Map::new();
        source_map.set_tile(source_tile);

        // Bag contents: a sword and a gold-coin stack.
        let bag_contents = vec![
            NestedItem {
                type_id: 2376,
                subtype: 1,
                action_id: 0,
                unique_id: 0,
                text: None,
                charges: 0,
                duration: 0,
                children: Vec::new(),
            },
            NestedItem {
                type_id: 2148,
                subtype: 87, // gold pile of 87
                action_id: 0,
                unique_id: 0,
                text: None,
                charges: 0,
                duration: 0,
                // Nested again: a tiny note inside a secondary bag.
                children: vec![NestedItem {
                    type_id: 1950, // "parchment" letter
                    subtype: 1,
                    action_id: 0,
                    unique_id: 0,
                    text: Some("Hidden treasure".to_string()),
                    charges: 0,
                    duration: 0,
                    children: Vec::new(),
                }],
            },
        ];
        source_map.set_tile_item_contents(pos, 0, bag_contents);

        let rows = collect_house_tile_store_rows(&source_map);
        assert_eq!(rows.len(), 1, "expected a single tile_store row");

        // Fresh target map with the same tile shell.
        let mut target_tile = Tile::new(pos);
        target_tile.house_id = Some(42);
        let mut target_map = Map::new();
        target_map.set_tile(target_tile);

        let applied = apply_house_tile_store_rows(&mut target_map, &rows).unwrap();
        assert_eq!(applied, 1);

        // Find the bag in target.
        let tile = target_map.get_tile(&pos).unwrap();
        let (bag_idx, _bag) = tile
            .items
            .iter()
            .enumerate()
            .find(|(_, it)| it.type_id == 1987)
            .expect("bag missing after apply");

        let contents = target_map
            .get_tile_item_contents(&pos, bag_idx as u16)
            .expect("bag contents sidecar missing");

        assert_eq!(contents.len(), 2);
        assert_eq!(contents[0].type_id, 2376);
        assert_eq!(contents[1].type_id, 2148);
        assert_eq!(contents[1].subtype, 87);
        assert_eq!(contents[1].children.len(), 1);
        assert_eq!(contents[1].children[0].type_id, 1950);
        assert_eq!(
            contents[1].children[0].text.as_deref(),
            Some("Hidden treasure")
        );
    }

    // ─────────────────────────────────────────────────────────────────────
    // Sessao 54 — Additional coverage (NOT in sessao 9v)
    // ─────────────────────────────────────────────────────────────────────
    use super::{
        is_dynamic_house_item, is_stationary_house_item, save_dirty_tiles, should_save_house_item,
        load_saved_tiles,
    };
    use std::collections::HashSet;

    fn make_test_item(type_id: u16) -> TileItem {
        TileItem::new(type_id)
    }

    #[test]
    fn test_session54_save_dirty_tiles_empty_set_returns_zero() {
        let map = Map::new();
        let dirty: HashSet<(u16, u16, u8)> = HashSet::new();
        let tmp = std::env::temp_dir().join("session54_empty.bin");
        let r = save_dirty_tiles(&map, &dirty, tmp.to_str().unwrap()).unwrap();
        assert_eq!(r, 0);
        // File should not have been created (early return).
        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn test_session54_save_dirty_tiles_skips_missing_tiles() {
        // Dirty position not in map → skipped (0 saved).
        let map = Map::new();
        let mut dirty = HashSet::new();
        dirty.insert((100u16, 200u16, 7u8));
        let tmp = std::env::temp_dir().join("session54_missing.bin");
        let r = save_dirty_tiles(&map, &dirty, tmp.to_str().unwrap()).unwrap();
        assert_eq!(r, 0);
        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn test_session54_save_load_round_trip_one_tile() {
        // Build a map with a single tile carrying ground+items, save, then load
        // into a fresh map (with tile shell already present) and verify.
        let pos = Position::new(50, 60, 5);
        let mut tile = Tile::new(pos);
        tile.ground = Some(456);
        tile.items.push(TileItem::new(2160));
        tile.items.push(TileItem::new(2300));

        let mut source_map = Map::new();
        source_map.set_tile(tile);

        let mut dirty = HashSet::new();
        dirty.insert((50u16, 60u16, 5u8));

        let tmp = std::env::temp_dir().join("session54_round_trip.bin");
        let saved =
            save_dirty_tiles(&source_map, &dirty, tmp.to_str().unwrap()).unwrap();
        assert_eq!(saved, 1);

        // Target map needs the tile to exist before load_saved_tiles writes into it.
        let mut target_tile = Tile::new(pos);
        target_tile.items.push(TileItem::new(9999)); // will be cleared on load
        let mut target_map = Map::new();
        target_map.set_tile(target_tile);

        let loaded = load_saved_tiles(&mut target_map, tmp.to_str().unwrap()).unwrap();
        assert_eq!(loaded, 1);

        let restored = target_map.get_tile(&pos).unwrap();
        assert_eq!(restored.ground, Some(456));
        assert_eq!(restored.items.len(), 2);
        assert_eq!(restored.items[0].type_id, 2160);
        assert_eq!(restored.items[1].type_id, 2300);
        // Old item 9999 cleared.
        assert!(!restored.items.iter().any(|i| i.type_id == 9999));

        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn test_session54_load_saved_tiles_missing_file_returns_zero() {
        let mut map = Map::new();
        let r = load_saved_tiles(
            &mut map,
            "this/path/should/never/exist/nopnopnop_session54.bin",
        )
        .unwrap();
        assert_eq!(r, 0);
    }

    #[test]
    fn test_session54_load_saved_tiles_truncated_data_returns_zero() {
        // Write a file with < 4 bytes (no count header) → loader returns 0.
        let tmp = std::env::temp_dir().join("session54_truncated.bin");
        std::fs::write(&tmp, &[0u8, 1u8]).unwrap();
        let mut map = Map::new();
        let r = load_saved_tiles(&mut map, tmp.to_str().unwrap()).unwrap();
        assert_eq!(r, 0);
        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn test_session54_load_saved_tiles_zero_count_returns_zero() {
        let tmp = std::env::temp_dir().join("session54_zero_count.bin");
        std::fs::write(&tmp, &0u32.to_le_bytes()).unwrap();
        let mut map = Map::new();
        let r = load_saved_tiles(&mut map, tmp.to_str().unwrap()).unwrap();
        assert_eq!(r, 0);
        let _ = std::fs::remove_file(&tmp);
    }

    // ── should_save_house_item / is_stationary / is_dynamic ──────────────

    #[test]
    fn test_session54_should_save_house_item_with_unknown_type_saves() {
        // Unknown type_id → should_save_house_item retorna true (defensivo).
        let item = make_test_item(64321);
        assert!(should_save_house_item(&item));
    }

    #[test]
    fn test_session54_should_save_house_item_with_text_attribute() {
        let mut item = make_test_item(50000);
        item.text = Some("Player note".into());
        assert!(should_save_house_item(&item));
    }

    #[test]
    fn test_session54_should_save_house_item_with_action_id() {
        let mut item = make_test_item(60000);
        item.action_id = 42;
        assert!(should_save_house_item(&item));
    }

    #[test]
    fn test_session54_should_save_house_item_with_unique_id() {
        let mut item = make_test_item(60001);
        item.unique_id = 99;
        assert!(should_save_house_item(&item));
    }

    #[test]
    fn test_session54_is_stationary_house_item_unknown_type_with_door_id() {
        let mut item = make_test_item(60002);
        item.house_door_id = Some(7);
        assert!(is_stationary_house_item(&item));
    }

    #[test]
    fn test_session54_is_stationary_house_item_unknown_type_with_text() {
        let mut item = make_test_item(60003);
        item.text = Some("Sign text".into());
        assert!(is_stationary_house_item(&item));
    }

    #[test]
    fn test_session54_is_stationary_house_item_unknown_plain_is_false() {
        // Unknown type, no text, no door_id → not stationary.
        let item = make_test_item(60004);
        assert!(!is_stationary_house_item(&item));
    }

    #[test]
    fn test_session54_is_dynamic_house_item_text_is_stationary_not_dynamic() {
        // text → both should_save (true) and is_stationary (true) → dynamic = false.
        let mut item = make_test_item(60005);
        item.text = Some("hi".into());
        assert!(!is_dynamic_house_item(&item));
    }

    #[test]
    fn test_session54_is_dynamic_house_item_action_id_only_is_dynamic() {
        // action_id → should_save (true) and not stationary (no text/door) → dynamic = true.
        let mut item = make_test_item(60006);
        item.action_id = 7;
        assert!(is_dynamic_house_item(&item));
    }

    // ── apply_house_tile_store_rows edge cases ───────────────────────────

    #[test]
    fn test_session54_apply_house_tile_skips_tile_with_wrong_house_id() {
        // Source tile w/ house_id=10 produces row, target tile has house_id=99 → row dropped.
        let pos = Position::new(10, 20, 7);

        let mut source_tile = Tile::new(pos);
        source_tile.house_id = Some(10);
        source_tile.items.push(TileItem {
            type_id: 1234,
            subtype: 0,
            action_id: 5,
            unique_id: 0,
            house_door_id: None,
            text: None,
        });

        let mut source_map = Map::new();
        source_map.set_tile(source_tile);

        let rows = collect_house_tile_store_rows(&source_map);
        assert_eq!(rows.len(), 1);

        let mut target_tile = Tile::new(pos);
        target_tile.house_id = Some(99); // different house!
        let mut target_map = Map::new();
        target_map.set_tile(target_tile);

        let applied = apply_house_tile_store_rows(&mut target_map, &rows).unwrap();
        // Mismatch → no rows applied.
        assert_eq!(applied, 0);
    }

    #[test]
    fn test_session54_apply_house_tile_skips_missing_tile_in_target() {
        // Same row but target has no tile at the position.
        let pos = Position::new(11, 21, 7);

        let mut source_tile = Tile::new(pos);
        source_tile.house_id = Some(11);
        source_tile.items.push(TileItem {
            type_id: 4321,
            subtype: 0,
            action_id: 1,
            unique_id: 0,
            house_door_id: None,
            text: None,
        });

        let mut source_map = Map::new();
        source_map.set_tile(source_tile);

        let rows = collect_house_tile_store_rows(&source_map);
        assert_eq!(rows.len(), 1);

        // Target map has no tile at pos.
        let mut target_map = Map::new();
        let applied = apply_house_tile_store_rows(&mut target_map, &rows).unwrap();
        assert_eq!(applied, 0);
    }

    #[test]
    fn test_session54_collect_house_tile_store_rows_empty_map() {
        let map = Map::new();
        let rows = collect_house_tile_store_rows(&map);
        assert!(rows.is_empty());
    }

    #[test]
    fn test_session54_collect_house_tile_store_rows_no_savable_items() {
        // Tile has house_id but unknown items → still saved (should_save defaults true).
        // Use known-empty conditions: a tile with just a house_id and no items.
        let pos = Position::new(12, 22, 7);
        let mut tile = Tile::new(pos);
        tile.house_id = Some(5);
        // Empty items vec.
        let mut map = Map::new();
        map.set_tile(tile);

        let rows = collect_house_tile_store_rows(&map);
        // No items → no row produced.
        assert!(rows.is_empty());
    }

    #[test]
    fn test_session54_apply_rows_with_corrupted_data_returns_err() {
        // Hand-craft an invalid row: just 3 bytes (less than position header).
        let mut map = Map::new();
        // Insert a valid tile (won't matter — read fails first).
        let mut tile = Tile::new(Position::new(0, 0, 0));
        tile.house_id = Some(1);
        map.set_tile(tile);
        let rows = vec![(1u32, vec![0u8, 0u8, 0u8])];
        let result = apply_house_tile_store_rows(&mut map, &rows);
        assert!(result.is_err());
    }

    #[test]
    fn test_session54_round_trip_preserves_text_and_door_flags() {
        // Special test: items with house_door_id AND text set together.
        let pos = Position::new(150, 250, 4);
        let mut source_tile = Tile::new(pos);
        source_tile.house_id = Some(33);
        source_tile.items.push(TileItem {
            type_id: 5000,
            subtype: 1,
            action_id: 0,
            unique_id: 0,
            house_door_id: Some(7),
            text: Some("Owner only".into()),
        });
        let mut source_map = Map::new();
        source_map.set_tile(source_tile);

        let rows = collect_house_tile_store_rows(&source_map);
        assert_eq!(rows.len(), 1);

        let mut target_tile = Tile::new(pos);
        target_tile.house_id = Some(33);
        let mut target_map = Map::new();
        target_map.set_tile(target_tile);

        let applied = apply_house_tile_store_rows(&mut target_map, &rows).unwrap();
        assert_eq!(applied, 1);

        let tile = target_map.get_tile(&pos).unwrap();
        let item = tile
            .items
            .iter()
            .find(|i| i.type_id == 5000)
            .expect("item should be present");
        assert_eq!(item.house_door_id, Some(7));
        assert_eq!(item.text.as_deref(), Some("Owner only"));
    }

    #[test]
    fn test_session54_round_trip_with_subtype_and_ids() {
        let pos = Position::new(1, 2, 3);
        let mut source_tile = Tile::new(pos);
        source_tile.house_id = Some(8);
        source_tile.items.push(TileItem {
            type_id: 8000,
            subtype: 99,
            action_id: 12345,
            unique_id: 23456,
            house_door_id: None,
            text: None,
        });
        let mut source_map = Map::new();
        source_map.set_tile(source_tile);

        let rows = collect_house_tile_store_rows(&source_map);
        assert_eq!(rows.len(), 1);

        let mut target_tile = Tile::new(pos);
        target_tile.house_id = Some(8);
        let mut target_map = Map::new();
        target_map.set_tile(target_tile);

        let applied = apply_house_tile_store_rows(&mut target_map, &rows).unwrap();
        assert_eq!(applied, 1);

        let tile = target_map.get_tile(&pos).unwrap();
        let item = tile.items.iter().find(|i| i.type_id == 8000).unwrap();
        assert_eq!(item.subtype, 99);
        assert_eq!(item.action_id, 12345);
        assert_eq!(item.unique_id, 23456);
    }

    #[test]
    fn test_session54_collect_returns_multiple_rows_for_multiple_tiles() {
        let p1 = Position::new(10, 10, 7);
        let p2 = Position::new(20, 20, 7);
        let p3 = Position::new(30, 30, 7);

        let mut t1 = Tile::new(p1);
        t1.house_id = Some(1);
        t1.items.push(TileItem {
            type_id: 1000,
            subtype: 0,
            action_id: 1,
            unique_id: 0,
            house_door_id: None,
            text: None,
        });
        let mut t2 = Tile::new(p2);
        t2.house_id = Some(2);
        t2.items.push(TileItem {
            type_id: 2000,
            subtype: 0,
            action_id: 2,
            unique_id: 0,
            house_door_id: None,
            text: None,
        });
        let mut t3 = Tile::new(p3);
        t3.house_id = Some(3);
        t3.items.push(TileItem {
            type_id: 3000,
            subtype: 0,
            action_id: 3,
            unique_id: 0,
            house_door_id: None,
            text: None,
        });

        let mut map = Map::new();
        map.set_tile(t1);
        map.set_tile(t2);
        map.set_tile(t3);

        let rows = collect_house_tile_store_rows(&map);
        assert_eq!(rows.len(), 3);
        // House ids should appear (sorted by house_id).
        let house_ids: Vec<u32> = rows.iter().map(|(h, _)| *h).collect();
        assert!(house_ids.contains(&1));
        assert!(house_ids.contains(&2));
        assert!(house_ids.contains(&3));
    }

    #[test]
    fn test_session54_apply_house_tile_handles_empty_rows() {
        let mut map = Map::new();
        let applied = apply_house_tile_store_rows(&mut map, &[]).unwrap();
        assert_eq!(applied, 0);
    }
}
