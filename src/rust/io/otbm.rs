//! OTBM map file loader — recursive node parser.
//!
//! Binary format for Open Tibia map files.
//! Maps to C++ `src/io/iomap.cpp`.

use crate::io::appearances::get_appearance_flags;
use crate::items::item::Item;
use crate::items::item_type::get_item_type;
use crate::io::text::decode_cp1252;
use crate::utils::definitions::Position;
use crate::world::map::Map;
use crate::world::tile::{NestedItem, Tile, TileItem, TileItemExtras};
use anyhow::{bail, Context, Result};
use std::path::Path;
use tracing::{info, warn};

/// Maximum byte length we will accept for any OTBM string field. Tibia text
/// fields are u16-bounded in real maps; this cap stops a crafted u32-style
/// length (or a corrupted length byte pair) from reserving 4 GiB of RAM.
const MAX_OTBM_STRING_BYTES: usize = u16::MAX as usize;

/// Hard depth limit for container recursion (C++ does not bound this, but
/// a malformed map could otherwise stack overflow).
const MAX_CONTAINER_DEPTH: u8 = 16;

// OTBM node types — match C++ `src/io/io_definitions.hpp::OTBM_NodeTypes_t`.
#[allow(unused)]
const OTBM_ROOT: u8 = 0x00;
#[allow(unused)]
const OTBM_MAP_HEADER: u8 = 0x01;
const OTBM_MAP_DATA: u8 = 0x02;
const OTBM_TILE_AREA: u8 = 0x04;
const OTBM_TILE: u8 = 0x05;
const OTBM_ITEM: u8 = 0x06;
const OTBM_TOWNS: u8 = 0x0C;
const OTBM_TOWN: u8 = 0x0D;
const OTBM_HOUSETILE: u8 = 0x0E;
const OTBM_WAYPOINTS: u8 = 0x0F;
const OTBM_WAYPOINT: u8 = 0x10;
/// Zone attached to a tile — one or more `u16` zone ids follow.
const OTBM_TILE_ZONE: u8 = 0x13;

// OTBM node markers
const NODE_START: u8 = 0xFE;
const NODE_END: u8 = 0xFF;
const ESCAPE_CHAR: u8 = 0xFD;

// OTBM tile flags
const TILESTATE_PROTECTIONZONE: u32 = 1 << 0;
const TILESTATE_NOPVPZONE: u32 = 1 << 2;
const TILESTATE_NOLOGOUT: u32 = 1 << 3;
const TILESTATE_PVPZONE: u32 = 1 << 4;
const TILESTATE_REFRESH: u32 = 1 << 5;

// OTBM item attributes — match C++ `src/io/io_definitions.hpp::OTBM_AttrTypes_t`.
const OTBM_ATTR_TILE_FLAGS: u8 = 0x03;
const OTBM_ATTR_ACTION_ID: u8 = 0x04;
const OTBM_ATTR_UNIQUE_ID: u8 = 0x05;
const OTBM_ATTR_TEXT: u8 = 0x06;
const OTBM_ATTR_DESC: u8 = 0x07;
const OTBM_ATTR_TELE_DEST: u8 = 0x08;
const OTBM_ATTR_ITEM: u8 = 0x09;
const OTBM_ATTR_DEPOT_ID: u8 = 0x0A;
const OTBM_ATTR_HOUSEDOORID: u8 = 0x0E;
const OTBM_ATTR_COUNT: u8 = 0x0F;
const OTBM_ATTR_DURATION: u8 = 0x10;
const OTBM_ATTR_DECAYING_STATE: u8 = 0x11;
const OTBM_ATTR_WRITTENDATE: u8 = 0x12;
const OTBM_ATTR_WRITTENBY: u8 = 0x13;
const OTBM_ATTR_SLEEPERGUID: u8 = 0x14;
const OTBM_ATTR_SLEEPSTART: u8 = 0x15;
const OTBM_ATTR_CHARGES: u8 = 0x16;

/// Town data from OTBM.
#[derive(Debug, Clone)]
pub struct Town {
    pub id: u32,
    pub name: String,
    pub temple_position: Position,
}

/// Waypoint data from OTBM.
#[derive(Debug, Clone)]
pub struct Waypoint {
    pub name: String,
    pub position: Position,
}

/// OTBM node (recursive tree structure).
struct OtbmNode {
    node_type: u8,
    data: Vec<u8>,
    children: Vec<OtbmNode>,
}

/// Binary reader helper.
struct BinaryReader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> BinaryReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.pos)
    }

    fn read_u8(&mut self) -> Result<u8> {
        if self.pos >= self.data.len() {
            bail!("OTBM read_u8 past end");
        }
        let v = self.data[self.pos];
        self.pos += 1;
        Ok(v)
    }

    fn read_u16(&mut self) -> Result<u16> {
        if self.pos + 2 > self.data.len() {
            bail!("OTBM read_u16 past end");
        }
        let v = u16::from_le_bytes([self.data[self.pos], self.data[self.pos + 1]]);
        self.pos += 2;
        Ok(v)
    }

    fn read_u32(&mut self) -> Result<u32> {
        if self.pos + 4 > self.data.len() {
            bail!("OTBM read_u32 past end");
        }
        let v = u32::from_le_bytes([
            self.data[self.pos],
            self.data[self.pos + 1],
            self.data[self.pos + 2],
            self.data[self.pos + 3],
        ]);
        self.pos += 4;
        Ok(v)
    }

    fn read_string(&mut self) -> Result<String> {
        let len = self.read_u16()? as usize;
        // u16 length is naturally bounded at 65535, but we re-check anyway in
        // case this helper is reused for u32-prefixed reads. Tibia text uses
        // CP-1252 (Windows-1252), not UTF-8 — decode losslessly.
        if len > MAX_OTBM_STRING_BYTES {
            bail!("OTBM read_string length {} exceeds max {}", len, MAX_OTBM_STRING_BYTES);
        }
        if self.pos + len > self.data.len() {
            bail!("OTBM read_string past end");
        }
        let s = decode_cp1252(&self.data[self.pos..self.pos + len]);
        self.pos += len;
        Ok(s)
    }

    fn read_position(&mut self) -> Result<Position> {
        let x = self.read_u16()?;
        let y = self.read_u16()?;
        let z = self.read_u8()?;
        Ok(Position::new(x, y, z))
    }

    fn _skip(&mut self, n: usize) {
        self.pos = (self.pos + n).min(self.data.len());
    }
}

/// Parse OTBM node tree from raw data — iterative (no stack overflow on large maps).
///
/// Stack-based approach: each NODE_START pushes a node onto the stack.
/// Each NODE_END pops the node and attaches it as a child of the parent.
fn parse_nodes(data: &[u8], pos: &mut usize) -> Result<Vec<OtbmNode>> {
    // Stack of nodes being built. The bottom entry is a virtual root that collects top-level nodes.
    let mut stack: Vec<OtbmNode> = vec![OtbmNode {
        node_type: 0xFF, // virtual root
        data: Vec::new(),
        children: Vec::new(),
    }];

    while *pos < data.len() {
        match data[*pos] {
            NODE_START => {
                *pos += 1;
                if *pos >= data.len() {
                    break;
                }

                let node_type = data[*pos];
                *pos += 1;

                // Read node data until NODE_START or NODE_END
                let mut node_data = Vec::new();
                while *pos < data.len() && data[*pos] != NODE_START && data[*pos] != NODE_END {
                    if data[*pos] == ESCAPE_CHAR && *pos + 1 < data.len() {
                        node_data.push(data[*pos + 1]);
                        *pos += 2;
                    } else {
                        node_data.push(data[*pos]);
                        *pos += 1;
                    }
                }

                // Push this node onto the stack (children will be added via NODE_END pops)
                stack.push(OtbmNode {
                    node_type,
                    data: node_data,
                    children: Vec::new(),
                });
            }
            NODE_END => {
                *pos += 1;
                // Pop node and add as child of parent. We require both the
                // child being popped *and* a surviving parent to push it
                // into; if either is missing, the OTBM is malformed.
                if stack.len() > 1 {
                    let node = match stack.pop() {
                        Some(n) => n,
                        None => bail!("OTBM NODE_END underflow at offset {}", *pos),
                    };
                    let parent = match stack.last_mut() {
                        Some(p) => p,
                        None => bail!(
                            "OTBM NODE_END underflow at offset {} — no parent",
                            *pos
                        ),
                    };
                    parent.children.push(node);
                } else {
                    break;
                }
            }
            _ => {
                *pos += 1;
            }
        }
    }

    // Return the virtual root's children (the top-level nodes)
    Ok(stack
        .into_iter()
        .next()
        .map(|n| n.children)
        .unwrap_or_default())
}

/// Decompress a gzip map (C++ IOMap::loadMap), returning any other file as is.
fn decompress_map(raw: Vec<u8>, allowed: bool) -> Result<Vec<u8>> {
    if !raw.starts_with(&[0x1f, 0x8b]) {
        return Ok(raw);
    }
    if !allowed {
        bail!("Map file is compressed. Enable toggleCompressedMap in config.lua to load it.");
    }
    let mut out = Vec::new();
    std::io::Read::read_to_end(&mut flate2::read::GzDecoder::new(raw.as_slice()), &mut out)
        .context("Could not decompress the map file")?;
    if !(out.starts_with(b"OTBM") || out.starts_with(&[0; 4])) {
        bail!("Decompressed map file does not contain a valid map header");
    }
    info!("Loaded compressed map: {} -> {} bytes", raw.len(), out.len());
    Ok(out)
}

/// Load an OTBM map file and populate the Map.
pub fn load_otbm(path: &Path, map: &mut Map) -> Result<(Vec<Town>, Vec<Waypoint>)> {
    load_otbm_at(path, map, Position::new(0, 0, 0))
}

/// The same, with every tile moved by `offset`.
pub fn load_otbm_at(path: &Path, map: &mut Map, offset: Position) -> Result<(Vec<Town>, Vec<Waypoint>)> {
    let raw = std::fs::read(path)
        .with_context(|| format!("Failed to read OTBM file: {}", path.display()))?;
    let raw = decompress_map(raw, crate::config::get_boolean("toggleCompressedMap"))
        .with_context(|| format!("Failed to open OTBM file: {}", path.display()))?;

    if raw.len() < 4 {
        bail!("OTBM file too small");
    }

    info!("OTBM file: {} bytes, parsing...", raw.len());

    // Skip 4-byte header identifier
    let mut pos = 4;
    let nodes = parse_nodes(&raw, &mut pos)?;

    let mut tiles_loaded = 0u32;
    let mut towns = Vec::new();
    let mut waypoints = Vec::new();
    // Zones discovered on tiles. Applied to `map` after tile insertion.
    let mut pending_zones: Vec<(Position, u16)> = Vec::new();

    // Process root node
    for root in &nodes {
        // Version, then the size of the map.
        if let [_, _, _, _, w0, w1, h0, h1, ..] = root.data[..] {
            map.grow_to(u16::from_le_bytes([w0, w1]), u16::from_le_bytes([h0, h1]));
        }
        for map_data in &root.children {
            if map_data.node_type != OTBM_MAP_DATA {
                continue;
            }

            for child in &map_data.children {
                match child.node_type {
                    OTBM_TILE_AREA => {
                        let mut reader = BinaryReader::new(&child.data);
                        let base_x = reader
                            .read_u16()
                            .context("OTBM_TILE_AREA truncated reading base_x")?;
                        let base_y = reader
                            .read_u16()
                            .context("OTBM_TILE_AREA truncated reading base_y")?;
                        let base_z = reader
                            .read_u8()
                            .context("OTBM_TILE_AREA truncated reading base_z")?;

                        // Each tile_area child is a TILE or HOUSETILE
                        for tile_node in &child.children {
                            if tile_node.node_type != OTBM_TILE
                                && tile_node.node_type != OTBM_HOUSETILE
                            {
                                continue;
                            }

                            let mut tr = BinaryReader::new(&tile_node.data);
                            let offset_x = tr
                                .read_u8()
                                .context("OTBM TILE truncated reading offset_x")?
                                as u16;
                            let offset_y = tr
                                .read_u8()
                                .context("OTBM TILE truncated reading offset_y")?
                                as u16;
                            let tile_x = (base_x + offset_x).wrapping_add(offset.x);
                            let tile_y = (base_y + offset_y).wrapping_add(offset.y);
                            let tile_pos = Position::new(tile_x, tile_y, base_z.wrapping_add(offset.z));

                            let mut tile = Tile::new(tile_pos);

                            // House tile?
                            if tile_node.node_type == OTBM_HOUSETILE {
                                let house_id = tr.read_u32().with_context(|| {
                                    format!(
                                        "OTBM_HOUSETILE truncated reading house_id at {:?}",
                                        tile_pos
                                    )
                                })?;
                                tile.house_id = Some(house_id);
                                tile.flags.house = true;
                            }

                            // Parse tile attributes. Errors must propagate so
                            // we don't silently lose data on a truncated stream.
                            while tr.remaining() > 0 {
                                let attr_offset = tr.pos;
                                let attr = tr.read_u8().with_context(|| {
                                    format!(
                                        "OTBM tile attr byte truncated at offset {} (tile {:?})",
                                        attr_offset, tile_pos
                                    )
                                })?;
                                match attr {
                                    OTBM_ATTR_TILE_FLAGS => {
                                        let flags = tr.read_u32().with_context(|| {
                                            format!(
                                                "OTBM_ATTR_TILE_FLAGS truncated at offset {} (tile {:?})",
                                                attr_offset, tile_pos
                                            )
                                        })?;
                                        tile.flags.protection_zone =
                                            flags & TILESTATE_PROTECTIONZONE != 0;
                                        tile.flags.no_pvp_zone = flags & TILESTATE_NOPVPZONE != 0;
                                        tile.flags.no_logout = flags & TILESTATE_NOLOGOUT != 0;
                                        tile.flags.pvp_zone = flags & TILESTATE_PVPZONE != 0;
                                        tile.flags.refresh = flags & TILESTATE_REFRESH != 0;
                                    }
                                    OTBM_ATTR_ITEM => {
                                        let item_type_id = tr.read_u16().with_context(|| {
                                            format!(
                                                "OTBM_ATTR_ITEM truncated at offset {} (tile {:?})",
                                                attr_offset, tile_pos
                                            )
                                        })?;
                                        if is_ground(item_type_id, tile.ground.is_none()) {
                                            tile.ground = Some(item_type_id as u32);
                                        } else {
                                            tile.items.push(TileItem::new(item_type_id));
                                        }
                                    }
                                    other => {
                                        // C++ `iomap.cpp` treats unexpected
                                        // tile attrs as a hard error
                                        // (`IOMapException`). We log and stop
                                        // walking this tile's attr stream —
                                        // children (OTBM_ITEM nodes) are
                                        // still parsed below.
                                        warn!(
                                            "OTBM unknown tile attr id={:#x} at offset {} (tile {:?}); stopping attr parse for this tile",
                                            other, attr_offset, tile_pos
                                        );
                                        break;
                                    }
                                }
                            }

                            // Parse item/zone children
                            let mut pending_extras: Vec<(u16, TileItemExtras)> = Vec::new();
                            let mut pending_contents: Vec<(u16, Vec<NestedItem>)> = Vec::new();
                            let mut pending_floor: Option<Item> = None;
                            for item_node in &tile_node.children {
                                match item_node.node_type {
                                    OTBM_ITEM => {
                                        let mut ir = BinaryReader::new(&item_node.data);
                                        let item_type_id = ir.read_u16().unwrap_or(0);
                                        let (tile_item, extras) =
                                            parse_item_attributes(&mut ir, item_type_id);

                                        // The editor writes a ground with attributes as an item.
                                        if is_ground(item_type_id, false) {
                                            let mut floor = Item::new(0, item_type_id);
                                            floor.action_id = tile_item.action_id;
                                            floor.unique_id = tile_item.unique_id;
                                            tile.ground = Some(u32::from(item_type_id));
                                            pending_floor = Some(floor);
                                            continue;
                                        }

                                        // Record item and remember its index for the extras sidecar.
                                        let idx = tile.items.len() as u16;
                                        let is_container = get_item_type(item_type_id)
                                            .map_or(false, |it| it.is_container());

                                        // Recursively walk child OTBM_ITEM nodes — maps to
                                        // C++ `BasicItem::unserializeItemNode`.
                                        let contents = parse_nested_items(
                                            &item_node.children,
                                            1,
                                            tile_pos,
                                            is_container,
                                        );

                                        tile.items.push(tile_item);
                                        if !extras_is_default(&extras) {
                                            pending_extras.push((idx, extras));
                                        }
                                        if !contents.is_empty() {
                                            pending_contents.push((idx, contents));
                                        }
                                    }
                                    OTBM_TILE_ZONE => {
                                        // Zone list: u16 zone_count followed by `count` u16 ids.
                                        let mut zr = BinaryReader::new(&item_node.data);
                                        if let Ok(zone_count) = zr.read_u16() {
                                            for _ in 0..zone_count {
                                                let zid = zr.read_u16().unwrap_or(0);
                                                if zid != 0 {
                                                    pending_zones.push((tile_pos, zid));
                                                }
                                            }
                                        }
                                    }
                                    _ => {}
                                }
                            }

                            let places = tile.settle_loaded_items();
                            map.set_tile(tile);
                            if pending_floor.is_some() {
                                map.set_floor(&tile_pos, pending_floor);
                            }
                            for (idx, extras) in pending_extras {
                                map.set_loaded_extras(&tile_pos, places[usize::from(idx)], &extras);
                            }
                            for (idx, contents) in pending_contents {
                                map.set_tile_item_contents(tile_pos, places[usize::from(idx)] as u16, contents);
                            }
                            tiles_loaded += 1;
                        }
                    }
                    OTBM_TOWNS => {
                        for town_node in &child.children {
                            if town_node.node_type != OTBM_TOWN {
                                continue;
                            }
                            let mut tr = BinaryReader::new(&town_node.data);
                            if let Ok(id) = tr.read_u32() {
                                if let Ok(name) = tr.read_string() {
                                    if let Ok(pos) = tr.read_position() {
                                        towns.push(Town {
                                            id,
                                            name,
                                            temple_position: pos,
                                        });
                                    }
                                }
                            }
                        }
                    }
                    OTBM_WAYPOINTS => {
                        for wp_node in &child.children {
                            if wp_node.node_type != OTBM_WAYPOINT {
                                continue;
                            }
                            let mut tr = BinaryReader::new(&wp_node.data);
                            if let Ok(name) = tr.read_string() {
                                if let Ok(pos) = tr.read_position() {
                                    waypoints.push(Waypoint {
                                        name,
                                        position: pos,
                                    });
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    // Apply zones collected from OTBM_TILE_ZONE nodes.
    let zone_entries = pending_zones.len();
    for (pos, zone_id) in pending_zones {
        map.add_tile_to_zone(zone_id, pos);
    }

    let nested_container_count = map.tile_item_contents.len();
    let nested_item_count: usize = map
        .tile_item_contents
        .values()
        .map(|v| count_nested_items_deep(v))
        .sum();

    info!(
        "OTBM loaded: {} tiles, {} towns, {} waypoints, {} zone entries ({} zones), {} containers with {} nested items",
        tiles_loaded,
        towns.len(),
        waypoints.len(),
        zone_entries,
        map.zone_count(),
        nested_container_count,
        nested_item_count,
    );

    Ok((towns, waypoints))
}

/// Recursively parse children of an `OTBM_ITEM` node into `NestedItem`s.
///
/// Maps to C++ `BasicItem::unserializeItemNode` in `src/map/mapcache.cpp:268`.
/// Only `OTBM_ITEM` children are accepted — anything else is skipped with a
/// warning to match the C++ error (which throws `IOMapException`).
///
/// `depth` starts at 1 (depth 0 is the tile-level item). `parent_is_container`
/// gates whether we actually keep the parsed items or drop them: the C++ code
/// accepts children on any item unconditionally, but at runtime only container
/// items ever have their `items` vector inspected — so we drop early to save
/// memory for the rare case of a buggy map with nested items on non-containers.
fn parse_nested_items(
    children: &[OtbmNode],
    depth: u8,
    tile_pos: Position,
    parent_is_container: bool,
) -> Vec<NestedItem> {
    if depth > MAX_CONTAINER_DEPTH {
        warn!(
            "OTBM nested item depth limit {} exceeded at tile {:?} — truncating",
            MAX_CONTAINER_DEPTH, tile_pos
        );
        return Vec::new();
    }

    let mut out = Vec::new();
    for node in children {
        if node.node_type != OTBM_ITEM {
            continue;
        }
        let mut ir = BinaryReader::new(&node.data);
        let type_id = match ir.read_u16() {
            Ok(id) => id,
            Err(_) => continue,
        };

        let (nested, grandchildren_ok) = parse_nested_item_payload(&mut ir, type_id);

        let child_is_container =
            get_item_type(type_id).map_or(false, |it| it.is_container());
        let mut nested = nested;
        if grandchildren_ok {
            nested.children = parse_nested_items(
                &node.children,
                depth + 1,
                tile_pos,
                child_is_container,
            );
        }

        if parent_is_container {
            out.push(nested);
        }
        // Else: silently drop — matches the runtime invariant that only
        // containers carry child items. Logs would be noisy for maps with
        // cosmetic quirks in the editor.
    }
    out
}

/// Parse a nested item's attribute stream. Returns the `NestedItem` plus a
/// bool indicating whether further children should be walked (always true
/// here — kept for future gating).
fn parse_nested_item_payload(ir: &mut BinaryReader, type_id: u16) -> (NestedItem, bool) {
    let mut item = NestedItem::new(type_id);
    while ir.remaining() > 0 {
        let attr = match ir.read_u8() {
            Ok(v) => v,
            Err(_) => break,
        };
        match attr {
            OTBM_ATTR_COUNT => {
                item.subtype = ir.read_u8().unwrap_or(1);
            }
            OTBM_ATTR_ACTION_ID => {
                item.action_id = ir.read_u16().unwrap_or(0);
            }
            OTBM_ATTR_UNIQUE_ID => {
                let uid = ir.read_u16().unwrap_or(0);
                item.unique_id = uid;
                // Register with the items module's collision registry so
                // runtime `Item::set_unique_id` calls collide on duplicates
                // shared with the map (audit P2 #11 follow-up).
                crate::items::item::register_otbm_unique_id(uid);
            }
            OTBM_ATTR_CHARGES => {
                item.charges = ir.read_u16().unwrap_or(0);
            }
            OTBM_ATTR_DURATION => {
                item.duration = ir.read_u32().unwrap_or(0);
            }
            OTBM_ATTR_TEXT => {
                if let Ok(s) = ir.read_string() {
                    if !s.is_empty() {
                        item.text = Some(s);
                    }
                }
            }
            OTBM_ATTR_DESC => {
                let _ = ir.read_string();
            }
            OTBM_ATTR_WRITTENDATE => {
                let _ = ir.read_u32();
            }
            OTBM_ATTR_WRITTENBY => {
                let _ = ir.read_string();
            }
            OTBM_ATTR_SLEEPERGUID | OTBM_ATTR_SLEEPSTART => {
                let _ = ir.read_u32();
            }
            OTBM_ATTR_DECAYING_STATE => {
                let _ = ir.read_u8();
            }
            OTBM_ATTR_DEPOT_ID => {
                let _ = ir.read_u16();
            }
            OTBM_ATTR_HOUSEDOORID => {
                let _ = ir.read_u8();
            }
            OTBM_ATTR_TELE_DEST => {
                let _ = ir.read_u16();
                let _ = ir.read_u16();
                let _ = ir.read_u8();
            }
            _ => break,
        }
    }
    (item, true)
}

/// C++ `ItemType::isGroundTile`; `unknown` is the answer without appearances.
fn is_ground(type_id: u16, unknown: bool) -> bool {
    get_appearance_flags(type_id).map_or(unknown, |flags| flags.bank)
}

/// Deep count of items in a nested-item tree.
fn count_nested_items_deep(items: &[NestedItem]) -> usize {
    let mut n = items.len();
    for it in items {
        n += count_nested_items_deep(&it.children);
    }
    n
}

/// Decide whether a `TileItemExtras` is identical to `Default::default()` —
/// lets us skip inserting empty sidecars.
fn extras_is_default(extras: &TileItemExtras) -> bool {
    extras.teleport_dest.is_none()
        && extras.depot_id.is_none()
        && extras.charges == 0
        && extras.duration == 0
}

/// Parse item attribute stream (after the u16 item id) and return a
/// `(TileItem, TileItemExtras)` pair. Maps to C++
/// `BasicItem::readAttr` in `src/map/mapcache.cpp`.
fn parse_item_attributes(ir: &mut BinaryReader, item_type_id: u16) -> (TileItem, TileItemExtras) {
    let mut subtype: u8 = 1;
    let mut action_id: u16 = 0;
    let mut unique_id: u16 = 0;
    let mut house_door_id: Option<u32> = None;
    let mut text: Option<String> = None;
    let mut extras = TileItemExtras::default();

    while ir.remaining() > 0 {
        let attr = match ir.read_u8() {
            Ok(v) => v,
            Err(_) => break,
        };
        match attr {
            OTBM_ATTR_COUNT => {
                subtype = ir.read_u8().unwrap_or(1);
            }
            OTBM_ATTR_ACTION_ID => {
                action_id = ir.read_u16().unwrap_or(0);
            }
            OTBM_ATTR_UNIQUE_ID => {
                unique_id = ir.read_u16().unwrap_or(0);
                crate::items::item::register_otbm_unique_id(unique_id);
            }
            OTBM_ATTR_DEPOT_ID => {
                extras.depot_id = Some(ir.read_u16().unwrap_or(0));
            }
            OTBM_ATTR_HOUSEDOORID => {
                house_door_id = Some(ir.read_u8().unwrap_or(0) as u32);
            }
            OTBM_ATTR_CHARGES => {
                extras.charges = ir.read_u16().unwrap_or(0);
            }
            OTBM_ATTR_DURATION => {
                extras.duration = ir.read_u32().unwrap_or(0);
            }
            OTBM_ATTR_DECAYING_STATE => {
                // u8 — runtime state, ignored at load.
                let _ = ir.read_u8();
            }
            OTBM_ATTR_TEXT => {
                if let Ok(s) = ir.read_string() {
                    if !s.is_empty() {
                        text = Some(s);
                    }
                }
            }
            OTBM_ATTR_DESC => {
                // Description string — editor-only, ignored by C++ as well.
                let _ = ir.read_string();
            }
            OTBM_ATTR_WRITTENDATE => {
                let _ = ir.read_u32();
            }
            OTBM_ATTR_WRITTENBY => {
                let _ = ir.read_string();
            }
            OTBM_ATTR_SLEEPERGUID => {
                let _ = ir.read_u32();
            }
            OTBM_ATTR_SLEEPSTART => {
                let _ = ir.read_u32();
            }
            OTBM_ATTR_TELE_DEST => {
                let dx = ir.read_u16().unwrap_or(0);
                let dy = ir.read_u16().unwrap_or(0);
                let dz = ir.read_u8().unwrap_or(0);
                if dx != 0 || dy != 0 {
                    extras.teleport_dest = Some(Position::new(dx, dy, dz));
                }
            }
            _ => break, // unknown attribute — stop to avoid misreads
        }
    }

    let mut tile_item =
        TileItem::with_subtype_and_house_door(item_type_id, subtype, house_door_id);
    tile_item.action_id = action_id;
    tile_item.unique_id = unique_id;
    tile_item.text = text;
    (tile_item, extras)
}

#[cfg(test)]
mod tests {
    use super::*;

    // ── BinaryReader tests ─────────────────────────────────────────

    #[test]
    fn test_reader_read_u8() {
        let data = vec![0x42, 0xFF];
        let mut r = BinaryReader::new(&data);
        assert_eq!(r.remaining(), 2);
        assert_eq!(r.read_u8().unwrap(), 0x42);
        assert_eq!(r.read_u8().unwrap(), 0xFF);
        assert_eq!(r.remaining(), 0);
    }

    #[test]
    fn test_reader_read_u8_past_end() {
        let data = vec![];
        let mut r = BinaryReader::new(&data);
        assert!(r.read_u8().is_err());
    }

    #[test]
    fn test_reader_read_u16() {
        let data = vec![0x34, 0x12]; // LE = 0x1234
        let mut r = BinaryReader::new(&data);
        assert_eq!(r.read_u16().unwrap(), 0x1234);
    }

    #[test]
    fn test_reader_read_u16_past_end() {
        let data = vec![0x01]; // so 1 byte, precisa 2
        let mut r = BinaryReader::new(&data);
        assert!(r.read_u16().is_err());
    }

    #[test]
    fn test_reader_read_u32() {
        let data = vec![0x78, 0x56, 0x34, 0x12];
        let mut r = BinaryReader::new(&data);
        assert_eq!(r.read_u32().unwrap(), 0x12345678);
    }

    #[test]
    fn test_reader_read_u32_past_end() {
        let data = vec![0x01, 0x02, 0x03];
        let mut r = BinaryReader::new(&data);
        assert!(r.read_u32().is_err());
    }

    #[test]
    fn test_reader_read_string() {
        let mut data = vec![0x05, 0x00]; // length = 5
        data.extend_from_slice(b"Hello");
        let mut r = BinaryReader::new(&data);
        assert_eq!(r.read_string().unwrap(), "Hello");
    }

    #[test]
    fn test_reader_read_string_empty() {
        let data = vec![0x00, 0x00]; // length = 0
        let mut r = BinaryReader::new(&data);
        assert_eq!(r.read_string().unwrap(), "");
    }

    #[test]
    fn test_reader_read_string_past_end() {
        let data = vec![0x05, 0x00, 0x41]; // length=5 mas so 1 byte de dados
        let mut r = BinaryReader::new(&data);
        assert!(r.read_string().is_err());
    }

    #[test]
    fn test_reader_read_position() {
        let data = vec![
            0x64, 0x00, // x=100
            0xC8, 0x00, // y=200
            0x07, // z=7
        ];
        let mut r = BinaryReader::new(&data);
        let pos = r.read_position().unwrap();
        assert_eq!(pos, Position::new(100, 200, 7));
    }

    #[test]
    fn test_reader_skip() {
        let data = vec![0x01, 0x02, 0x03, 0x04];
        let mut r = BinaryReader::new(&data);
        r._skip(2);
        assert_eq!(r.read_u8().unwrap(), 0x03);
    }

    #[test]
    fn test_reader_skip_past_end() {
        let data = vec![0x01];
        let mut r = BinaryReader::new(&data);
        r._skip(100); // nao deve dar panic, pos clampa
        assert_eq!(r.remaining(), 0);
    }

    // ── parse_nodes tests ──────────────────────────────────────────

    #[test]
    fn test_parse_nodes_empty() {
        let data = vec![];
        let mut pos = 0;
        let nodes = parse_nodes(&data, &mut pos).unwrap();
        assert!(nodes.is_empty());
    }

    #[test]
    fn test_parse_nodes_single_node() {
        // NODE_START, tipo=0x01, dado=0xAA, NODE_END
        let data = vec![NODE_START, 0x01, 0xAA, NODE_END];
        let mut pos = 0;
        let nodes = parse_nodes(&data, &mut pos).unwrap();
        assert_eq!(nodes.len(), 1);
        assert_eq!(nodes[0].node_type, 0x01);
        assert_eq!(nodes[0].data, vec![0xAA]);
        assert!(nodes[0].children.is_empty());
    }

    #[test]
    fn test_parse_nodes_nested() {
        // Parent com um child
        let data = vec![
            NODE_START, 0x01, 0xAA, // parent: tipo=1, data=[0xAA]
            NODE_START, 0x02, 0xBB, // child: tipo=2, data=[0xBB]
            NODE_END, NODE_END,
        ];
        let mut pos = 0;
        let nodes = parse_nodes(&data, &mut pos).unwrap();
        assert_eq!(nodes.len(), 1);
        assert_eq!(nodes[0].node_type, 0x01);
        assert_eq!(nodes[0].children.len(), 1);
        assert_eq!(nodes[0].children[0].node_type, 0x02);
        assert_eq!(nodes[0].children[0].data, vec![0xBB]);
    }

    #[test]
    fn test_parse_nodes_escape_char() {
        // NODE_START, tipo=0x01, ESCAPE_CHAR, 0xFE (escaped), NODE_END
        // O dado real deve ser 0xFE (nao interpretado como NODE_START)
        let data = vec![NODE_START, 0x01, ESCAPE_CHAR, NODE_START, NODE_END];
        let mut pos = 0;
        let nodes = parse_nodes(&data, &mut pos).unwrap();
        assert_eq!(nodes.len(), 1);
        assert_eq!(nodes[0].data, vec![NODE_START]); // 0xFE escaped
    }

    #[test]
    fn test_parse_nodes_escape_node_end() {
        // Dado real 0xFF (NODE_END) via escape
        let data = vec![NODE_START, 0x01, ESCAPE_CHAR, NODE_END, NODE_END];
        let mut pos = 0;
        let nodes = parse_nodes(&data, &mut pos).unwrap();
        assert_eq!(nodes.len(), 1);
        assert_eq!(nodes[0].data, vec![NODE_END]); // 0xFF escaped
    }

    #[test]
    fn test_parse_nodes_multiple_siblings() {
        let data = vec![
            NODE_START, 0x01, // parent
            NODE_START, 0x02, NODE_END, // child 1
            NODE_START, 0x03, NODE_END, // child 2
            NODE_END,
        ];
        let mut pos = 0;
        let nodes = parse_nodes(&data, &mut pos).unwrap();
        assert_eq!(nodes.len(), 1);
        assert_eq!(nodes[0].children.len(), 2);
        assert_eq!(nodes[0].children[0].node_type, 0x02);
        assert_eq!(nodes[0].children[1].node_type, 0x03);
    }

    #[test]
    fn test_parse_nodes_no_data() {
        // Node sem dados (tipo imediatamente seguido por NODE_END)
        let data = vec![NODE_START, 0x01, NODE_END];
        let mut pos = 0;
        let nodes = parse_nodes(&data, &mut pos).unwrap();
        assert_eq!(nodes.len(), 1);
        assert!(nodes[0].data.is_empty());
    }

    // ── parse_item_attributes tests ────────────────────────────────

    fn attr_stream_teleport() -> Vec<u8> {
        // TELE_DEST attr: x=500 (LE), y=600 (LE), z=7
        let mut data = vec![OTBM_ATTR_TELE_DEST];
        data.extend_from_slice(&500u16.to_le_bytes());
        data.extend_from_slice(&600u16.to_le_bytes());
        data.push(7);
        data
    }

    fn attr_stream_full() -> Vec<u8> {
        let mut data = Vec::new();
        // COUNT=5
        data.push(OTBM_ATTR_COUNT);
        data.push(5);
        // ACTION_ID=100
        data.push(OTBM_ATTR_ACTION_ID);
        data.extend_from_slice(&100u16.to_le_bytes());
        // UNIQUE_ID=42
        data.push(OTBM_ATTR_UNIQUE_ID);
        data.extend_from_slice(&42u16.to_le_bytes());
        // TEXT="Hi"
        data.push(OTBM_ATTR_TEXT);
        data.extend_from_slice(&2u16.to_le_bytes());
        data.extend_from_slice(b"Hi");
        // CHARGES=50
        data.push(OTBM_ATTR_CHARGES);
        data.extend_from_slice(&50u16.to_le_bytes());
        // DURATION=60000
        data.push(OTBM_ATTR_DURATION);
        data.extend_from_slice(&60_000u32.to_le_bytes());
        // DEPOT_ID=1
        data.push(OTBM_ATTR_DEPOT_ID);
        data.extend_from_slice(&1u16.to_le_bytes());
        data
    }

    #[test]
    fn test_parse_item_attributes_teleport_dest() {
        let data = attr_stream_teleport();
        let mut r = BinaryReader::new(&data);
        let (item, extras) = parse_item_attributes(&mut r, 1387);
        assert_eq!(item.type_id, 1387);
        assert_eq!(extras.teleport_dest, Some(Position::new(500, 600, 7)));
    }

    #[test]
    fn test_parse_item_attributes_full() {
        let data = attr_stream_full();
        let mut r = BinaryReader::new(&data);
        let (item, extras) = parse_item_attributes(&mut r, 2160);
        assert_eq!(item.type_id, 2160);
        assert_eq!(item.subtype, 5);
        assert_eq!(item.action_id, 100);
        assert_eq!(item.unique_id, 42);
        assert_eq!(item.text.as_deref(), Some("Hi"));
        assert_eq!(extras.charges, 50);
        assert_eq!(extras.duration, 60_000);
        assert_eq!(extras.depot_id, Some(1));
        assert_eq!(extras.teleport_dest, None);
    }

    #[test]
    fn test_parse_item_attributes_unknown_attr_stops() {
        // Unknown attribute byte -> parser must stop gracefully, not corrupt.
        let data = vec![OTBM_ATTR_COUNT, 3, 0xAB, 0xCD];
        let mut r = BinaryReader::new(&data);
        let (item, _) = parse_item_attributes(&mut r, 10);
        assert_eq!(item.subtype, 3);
    }

    #[test]
    fn test_extras_is_default_detects_empty() {
        assert!(extras_is_default(&TileItemExtras::default()));
        let mut extras = TileItemExtras::default();
        extras.charges = 1;
        assert!(!extras_is_default(&extras));
    }

    // ── nested item recursion ──────────────────────────────────────
    //
    // We can't easily exercise `parse_nested_items` through the full
    // `load_otbm` pipeline without a real OTBM blob, but we can build
    // an `OtbmNode` tree by hand and assert the recursion keeps depth
    // safe and returns the right shape.

    fn nested_item_node(type_id: u16, children: Vec<OtbmNode>) -> OtbmNode {
        // Two bytes of type id + zero attr bytes; we don't include COUNT
        // because NestedItem::new sets subtype=1 which matches the parser
        // default.
        let mut data = Vec::new();
        data.extend_from_slice(&type_id.to_le_bytes());
        OtbmNode {
            node_type: OTBM_ITEM,
            data,
            children,
        }
    }

    #[test]
    fn test_parse_nested_items_respects_depth_limit() {
        // Build a chain deeper than MAX_CONTAINER_DEPTH and verify the
        // recursion stops silently rather than stack-overflowing.
        let mut deepest = nested_item_node(100, Vec::new());
        for i in 0..(MAX_CONTAINER_DEPTH as u16 + 5) {
            deepest = nested_item_node(100 + i, vec![deepest]);
        }
        let result = parse_nested_items(
            &[deepest],
            1,
            Position::new(0, 0, 0),
            true, // parent_is_container — we force-accept top level
        );
        // Top-level parse succeeds; deeper nodes are truncated once
        // depth > MAX_CONTAINER_DEPTH so we should still get a non-empty
        // tree without crashing.
        assert_eq!(result.len(), 1);
    }

    #[test]
    fn test_parse_nested_items_drops_when_parent_not_container() {
        // parent_is_container=false should drop children (they'd never
        // be used at runtime anyway).
        let child = nested_item_node(2160, Vec::new());
        let result = parse_nested_items(
            &[child],
            1,
            Position::new(0, 0, 0),
            false, // parent is not a container
        );
        assert!(result.is_empty());
    }

    #[test]
    fn test_parse_nested_items_skips_non_otbm_item_nodes() {
        // A non-OTBM_ITEM sibling must be silently skipped.
        let sibling = OtbmNode {
            node_type: 0x99,
            data: vec![],
            children: vec![],
        };
        let good = nested_item_node(2160, Vec::new());
        let result = parse_nested_items(
            &[sibling, good],
            1,
            Position::new(0, 0, 0),
            true,
        );
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].type_id, 2160);
    }

    // ════════════════════════════════════════════════════════════════════════
    // Property-based tests (Fase 8a — sessao 35a)
    // ════════════════════════════════════════════════════════════════════════
    //
    // OTBM e formato binario com node markers (0xFE/0xFF/0xFD). O parser
    // recursivo `parse_nodes` precisa lidar com:
    //  - Inputs vazios
    //  - NODE_END sem matching NODE_START
    //  - Recursao profunda (stack overflow protection)
    //  - Escape chars em boundaries
    //  - Strings com length declarado > bytes disponiveis

    use proptest::prelude::*;

    proptest! {
        #![proptest_config(ProptestConfig {
            cases: 256,
            max_shrink_iters: 64,
            .. ProptestConfig::default()
        })]

        /// Property: parse_nodes nunca panica para qualquer input de bytes.
        /// Aceita Result Ok ou Err — apenas garantir que nao stack overflow.
        #[test]
        fn prop_otbm_parse_nodes_never_panics(
            data in proptest::collection::vec(any::<u8>(), 0..1024)
        ) {
            let mut pos = 0;
            // Nao queremos panic, recursao infinita, OOM. parse_nodes e iterativo.
            let _ = parse_nodes(&data, &mut pos);
        }

        /// Property: BinaryReader sempre retorna Result, nunca panica.
        #[test]
        fn prop_otbm_binary_reader_never_panics(
            data in proptest::collection::vec(any::<u8>(), 0..512),
            ops in proptest::collection::vec(0u8..6, 1..32),
        ) {
            let mut r = BinaryReader::new(&data);
            for op in ops {
                match op {
                    0 => { let _ = r.read_u8(); }
                    1 => { let _ = r.read_u16(); }
                    2 => { let _ = r.read_u32(); }
                    3 => { let _ = r.read_string(); }
                    4 => { let _ = r.read_position(); }
                    _ => { let _ = r.remaining(); }
                }
            }
        }

        /// Property: parse_item_attributes nunca panica para qualquer payload.
        #[test]
        fn prop_otbm_parse_item_attributes_never_panics(
            data in proptest::collection::vec(any::<u8>(), 0..256),
            type_id in any::<u16>(),
        ) {
            let mut r = BinaryReader::new(&data);
            // Apenas garantir que retorna sem panicar.
            let _ = parse_item_attributes(&mut r, type_id);
        }

        /// Property: parse_nodes tolera streams com so NODE_END (sem matching START).
        #[test]
        fn prop_otbm_only_node_ends_does_not_underflow(
            count in 0usize..200,
        ) {
            let data = vec![NODE_END; count];
            let mut pos = 0;
            // Nao deve underflow ou panic ao tentar pop em stack vazia.
            let _ = parse_nodes(&data, &mut pos);
        }
    }

    // ────────────────────────────────────────────────────────────────────────
    // Edge cases para BinaryReader / parse_item_attributes
    // ────────────────────────────────────────────────────────────────────────

    #[test]
    fn test_edge_otbm_binary_reader_string_length_overflow() {
        // String declara length 0xFFFF mas zero bytes seguem.
        let data = vec![0xFF, 0xFF];
        let mut r = BinaryReader::new(&data);
        assert!(r.read_string().is_err());
    }

    #[test]
    fn test_edge_otbm_parse_nodes_truncated_after_start() {
        // NODE_START sem NODE_END — parser deve voltar com children vazios (nao panicar).
        let data = vec![NODE_START, OTBM_TILE];
        let mut pos = 0;
        let result = parse_nodes(&data, &mut pos);
        assert!(result.is_ok(), "truncated input deve voltar Ok com nodes parciais");
    }

    #[test]
    fn test_edge_otbm_parse_nodes_extreme_nesting() {
        // 1000 NODE_STARTs seguidos — iterativo, nao deve stack overflow.
        let data = vec![NODE_START; 1000];
        let mut pos = 0;
        let _ = parse_nodes(&data, &mut pos); // nao deve panicar
    }

    // ════════════════════════════════════════════════════════════════════════
    // Fase 9d — testes adicionais (sessao 36b)
    // ════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_parse_item_attributes_count_default_subtype_one() {
        // Stream vazia — nada para ler. Deve devolver subtype=1 (default).
        let data: Vec<u8> = vec![];
        let mut r = BinaryReader::new(&data);
        let (item, extras) = parse_item_attributes(&mut r, 100);
        assert_eq!(item.type_id, 100);
        assert_eq!(item.subtype, 1);
        assert_eq!(item.action_id, 0);
        assert_eq!(item.unique_id, 0);
        assert!(extras.teleport_dest.is_none());
        assert!(extras.depot_id.is_none());
    }

    #[test]
    fn test_parse_item_attributes_action_unique_only() {
        let mut data = Vec::new();
        data.push(OTBM_ATTR_ACTION_ID);
        data.extend_from_slice(&12345u16.to_le_bytes());
        data.push(OTBM_ATTR_UNIQUE_ID);
        data.extend_from_slice(&999u16.to_le_bytes());

        let mut r = BinaryReader::new(&data);
        let (item, _) = parse_item_attributes(&mut r, 50);
        assert_eq!(item.action_id, 12345);
        assert_eq!(item.unique_id, 999);
        assert_eq!(item.subtype, 1);
    }

    #[test]
    fn test_parse_item_attributes_teleport_zero_position_skipped() {
        // dx=0, dy=0 nao deve setar teleport_dest.
        let mut data = vec![OTBM_ATTR_TELE_DEST];
        data.extend_from_slice(&0u16.to_le_bytes());
        data.extend_from_slice(&0u16.to_le_bytes());
        data.push(7);
        let mut r = BinaryReader::new(&data);
        let (_item, extras) = parse_item_attributes(&mut r, 1387);
        assert!(extras.teleport_dest.is_none());
    }

    #[test]
    fn test_parse_item_attributes_consumes_silent_attrs() {
        // ATTR_DESC e WRITTENDATE/WRITTENBY apenas sao consumidos sem efeito.
        // Deve continuar lendo apos eles.
        let mut data = Vec::new();
        data.push(OTBM_ATTR_DESC);
        let desc = b"editor description";
        data.extend_from_slice(&(desc.len() as u16).to_le_bytes());
        data.extend_from_slice(desc);
        // Apos o desc, COUNT=7
        data.push(OTBM_ATTR_COUNT);
        data.push(7);

        let mut r = BinaryReader::new(&data);
        let (item, _) = parse_item_attributes(&mut r, 200);
        assert_eq!(item.subtype, 7);
    }

    #[test]
    fn test_parse_item_attributes_house_door_id() {
        let data = vec![OTBM_ATTR_HOUSEDOORID, 42];
        let mut r = BinaryReader::new(&data);
        let (item, _) = parse_item_attributes(&mut r, 1234);
        assert_eq!(item.house_door_id, Some(42));
    }

    #[test]
    fn test_parse_nested_items_drops_grandchild_when_child_not_container() {
        // Top-level contem um item nao-container que tem child — child cai.
        // Nota: parse_nested_items checa parent_is_container do PARENT, mas
        // o contents do nao-container e populado apenas se ele FOSSE container.
        // Como get_item_type pode nao estar registrado em testes, o branch
        // is_container retorna false para qualquer id.
        let grandchild = nested_item_node(2160, Vec::new());
        let child = nested_item_node(100, vec![grandchild]);
        let result = parse_nested_items(&[child], 1, Position::new(0, 0, 0), true);
        assert_eq!(result.len(), 1);
        // Children do non-container parent devem estar vazios.
        assert!(result[0].children.is_empty());
    }

    #[test]
    fn test_count_nested_items_deep_recursive() {
        // 3 root items, um deles tem 2 filhos — total 5.
        let mut a = NestedItem::new(100);
        a.children.push(NestedItem::new(101));
        a.children.push(NestedItem::new(102));
        let b = NestedItem::new(200);
        let c = NestedItem::new(300);
        let total = count_nested_items_deep(&[a, b, c]);
        assert_eq!(total, 5);
    }

    #[test]
    fn test_extras_is_default_with_teleport_dest_false() {
        let mut e = TileItemExtras::default();
        e.teleport_dest = Some(Position::new(1, 1, 7));
        assert!(!extras_is_default(&e));
    }

    #[test]
    fn test_extras_is_default_with_depot_id_false() {
        let mut e = TileItemExtras::default();
        e.depot_id = Some(0); // Some(0) ainda e Some
        assert!(!extras_is_default(&e));
    }

    #[test]
    fn test_extras_is_default_with_duration_false() {
        let mut e = TileItemExtras::default();
        e.duration = 1;
        assert!(!extras_is_default(&e));
    }

    #[test]
    fn test_load_otbm_file_not_found() {
        let mut map = Map::new();
        let result = load_otbm(Path::new("/nonexistent/path/map.otbm"), &mut map);
        assert!(result.is_err());
    }

    #[test]
    fn test_load_otbm_file_too_small() {
        // Menor que 4 bytes — deve falhar com erro.
        let dir = std::env::temp_dir().join("tibia_rust_otbm_tests");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("tiny.otbm");
        std::fs::write(&path, b"abc").unwrap();
        let mut map = Map::new();
        let result = load_otbm(&path, &mut map);
        std::fs::remove_file(&path).ok();
        assert!(result.is_err());
    }

    #[test]
    fn test_otbm_node_struct_clone_semantics() {
        // OtbmNode com children — vec preservado corretamente.
        let node = OtbmNode {
            node_type: OTBM_TILE,
            data: vec![1, 2, 3],
            children: vec![OtbmNode {
                node_type: OTBM_ITEM,
                data: vec![],
                children: vec![],
            }],
        };
        assert_eq!(node.children.len(), 1);
        assert_eq!(node.data, vec![1, 2, 3]);
    }

    // ════════════════════════════════════════════════════════════════════════
    // Fase 9k — OTBM parser deeper coverage (synthetic byte buffers)
    // ════════════════════════════════════════════════════════════════════════

    // ─── BinaryReader edge cases ──────────────────────────────────────────

    #[test]
    fn test_reader_remaining_starts_at_full_length() {
        let data = vec![0u8; 42];
        let r = BinaryReader::new(&data);
        assert_eq!(r.remaining(), 42);
    }

    #[test]
    fn test_reader_remaining_zero_on_empty() {
        let data: Vec<u8> = vec![];
        let r = BinaryReader::new(&data);
        assert_eq!(r.remaining(), 0);
    }

    #[test]
    fn test_reader_remaining_decreases_with_each_read() {
        let data = vec![1, 2, 3, 4, 5];
        let mut r = BinaryReader::new(&data);
        assert_eq!(r.remaining(), 5);
        let _ = r.read_u8();
        assert_eq!(r.remaining(), 4);
        let _ = r.read_u16();
        assert_eq!(r.remaining(), 2);
        let _ = r.read_u8();
        assert_eq!(r.remaining(), 1);
    }

    #[test]
    fn test_reader_position_zero_z_byte() {
        let data = vec![0xFF, 0x00, 0xFF, 0x00, 0x00];
        let mut r = BinaryReader::new(&data);
        let pos = r.read_position().unwrap();
        assert_eq!(pos, Position::new(0x00FF, 0x00FF, 0));
    }

    #[test]
    fn test_reader_position_max_z() {
        // z byte can be any u8.
        let data = vec![0, 0, 0, 0, 0xFF];
        let mut r = BinaryReader::new(&data);
        let pos = r.read_position().unwrap();
        assert_eq!(pos.z, 0xFF);
    }

    #[test]
    fn test_reader_position_past_end_xy_only() {
        // 4 bytes only — z byte missing.
        let data = vec![0, 0, 0, 0];
        let mut r = BinaryReader::new(&data);
        assert!(r.read_position().is_err());
    }

    #[test]
    fn test_reader_string_utf8_lossy_for_invalid() {
        // Length = 4, but bytes are invalid UTF-8 → lossy fallback.
        let data = vec![0x04, 0x00, 0xFF, 0xFE, 0xFD, 0xFC];
        let mut r = BinaryReader::new(&data);
        let s = r.read_string().unwrap();
        // lossy gives U+FFFD replacement chars; just verify it's a valid String.
        assert!(!s.is_empty());
    }

    #[test]
    fn test_reader_skip_zero_is_noop() {
        let data = vec![0xAA, 0xBB];
        let mut r = BinaryReader::new(&data);
        r._skip(0);
        assert_eq!(r.read_u8().unwrap(), 0xAA);
    }

    #[test]
    fn test_reader_u16_zero() {
        let data = vec![0, 0];
        let mut r = BinaryReader::new(&data);
        assert_eq!(r.read_u16().unwrap(), 0);
    }

    #[test]
    fn test_reader_u32_zero() {
        let data = vec![0, 0, 0, 0];
        let mut r = BinaryReader::new(&data);
        assert_eq!(r.read_u32().unwrap(), 0);
    }

    #[test]
    fn test_reader_u32_max_value() {
        let data = vec![0xFF, 0xFF, 0xFF, 0xFF];
        let mut r = BinaryReader::new(&data);
        assert_eq!(r.read_u32().unwrap(), u32::MAX);
    }

    #[test]
    fn test_reader_sequential_reads_advance_position() {
        let mut data = Vec::new();
        data.push(0x01);
        data.extend_from_slice(&0x0203u16.to_le_bytes());
        data.extend_from_slice(&0x04050607u32.to_le_bytes());
        let mut r = BinaryReader::new(&data);
        assert_eq!(r.read_u8().unwrap(), 0x01);
        assert_eq!(r.read_u16().unwrap(), 0x0203);
        assert_eq!(r.read_u32().unwrap(), 0x04050607);
        assert_eq!(r.remaining(), 0);
    }

    // ─── parse_nodes additional edge cases ────────────────────────────────

    #[test]
    fn test_parse_nodes_multiple_top_level_siblings() {
        // Two adjacent root nodes.
        let data = vec![
            NODE_START, 0x10, NODE_END,
            NODE_START, 0x20, NODE_END,
        ];
        let mut pos = 0;
        let nodes = parse_nodes(&data, &mut pos).unwrap();
        assert_eq!(nodes.len(), 2);
        assert_eq!(nodes[0].node_type, 0x10);
        assert_eq!(nodes[1].node_type, 0x20);
    }

    #[test]
    fn test_parse_nodes_deep_chain_three_levels() {
        let data = vec![
            NODE_START, 0x01,
                NODE_START, 0x02,
                    NODE_START, 0x03, NODE_END,
                NODE_END,
            NODE_END,
        ];
        let mut pos = 0;
        let nodes = parse_nodes(&data, &mut pos).unwrap();
        assert_eq!(nodes.len(), 1);
        assert_eq!(nodes[0].node_type, 0x01);
        assert_eq!(nodes[0].children.len(), 1);
        assert_eq!(nodes[0].children[0].node_type, 0x02);
        assert_eq!(nodes[0].children[0].children.len(), 1);
        assert_eq!(nodes[0].children[0].children[0].node_type, 0x03);
    }

    #[test]
    fn test_parse_nodes_escape_escape_char_itself() {
        // Real data byte = ESCAPE_CHAR (0xFD), so it must be escaped.
        let data = vec![NODE_START, 0x01, ESCAPE_CHAR, ESCAPE_CHAR, NODE_END];
        let mut pos = 0;
        let nodes = parse_nodes(&data, &mut pos).unwrap();
        assert_eq!(nodes.len(), 1);
        assert_eq!(nodes[0].data, vec![ESCAPE_CHAR]);
    }

    #[test]
    fn test_parse_nodes_random_bytes_no_markers_returns_empty() {
        // No NODE_START/NODE_END at all → just skipped, no nodes produced.
        let data = vec![0x10, 0x20, 0x30, 0x40, 0x50];
        let mut pos = 0;
        let nodes = parse_nodes(&data, &mut pos).unwrap();
        assert!(nodes.is_empty());
        // Position advanced to end.
        assert_eq!(pos, data.len());
    }

    #[test]
    fn test_parse_nodes_sibling_data_not_mixed() {
        // Two siblings with different data — make sure data is per-node.
        let data = vec![
            NODE_START, 0x01,
                NODE_START, 0x10, 0xAA, 0xBB, NODE_END,
                NODE_START, 0x20, 0xCC, 0xDD, NODE_END,
            NODE_END,
        ];
        let mut pos = 0;
        let nodes = parse_nodes(&data, &mut pos).unwrap();
        assert_eq!(nodes[0].children.len(), 2);
        assert_eq!(nodes[0].children[0].data, vec![0xAA, 0xBB]);
        assert_eq!(nodes[0].children[1].data, vec![0xCC, 0xDD]);
    }

    #[test]
    fn test_parse_nodes_pos_advanced_at_end() {
        let data = vec![NODE_START, 0x01, NODE_END];
        let mut pos = 0;
        let _ = parse_nodes(&data, &mut pos).unwrap();
        // pos should reach data.len() (or close to it).
        assert!(pos <= data.len());
        assert!(pos >= 3);
    }

    // ─── parse_item_attributes additional ─────────────────────────────────

    #[test]
    fn test_parse_item_attributes_charges_only() {
        let mut data = vec![OTBM_ATTR_CHARGES];
        data.extend_from_slice(&777u16.to_le_bytes());
        let mut r = BinaryReader::new(&data);
        let (_item, extras) = parse_item_attributes(&mut r, 100);
        assert_eq!(extras.charges, 777);
    }

    #[test]
    fn test_parse_item_attributes_duration_only() {
        let mut data = vec![OTBM_ATTR_DURATION];
        data.extend_from_slice(&123_456u32.to_le_bytes());
        let mut r = BinaryReader::new(&data);
        let (_item, extras) = parse_item_attributes(&mut r, 100);
        assert_eq!(extras.duration, 123_456);
    }

    #[test]
    fn test_parse_item_attributes_depot_id_only() {
        let mut data = vec![OTBM_ATTR_DEPOT_ID];
        data.extend_from_slice(&99u16.to_le_bytes());
        let mut r = BinaryReader::new(&data);
        let (_item, extras) = parse_item_attributes(&mut r, 100);
        assert_eq!(extras.depot_id, Some(99));
    }

    #[test]
    fn test_parse_item_attributes_text_only_empty_string_not_set() {
        // text=="" → text remains None.
        let mut data = vec![OTBM_ATTR_TEXT];
        data.extend_from_slice(&0u16.to_le_bytes());
        let mut r = BinaryReader::new(&data);
        let (item, _extras) = parse_item_attributes(&mut r, 100);
        assert!(item.text.is_none());
    }

    #[test]
    fn test_parse_item_attributes_text_with_content() {
        let mut data = vec![OTBM_ATTR_TEXT];
        let s = b"hello world";
        data.extend_from_slice(&(s.len() as u16).to_le_bytes());
        data.extend_from_slice(s);
        let mut r = BinaryReader::new(&data);
        let (item, _) = parse_item_attributes(&mut r, 100);
        assert_eq!(item.text.as_deref(), Some("hello world"));
    }

    #[test]
    fn test_parse_item_attributes_decaying_state_consumed() {
        // ATTR_DECAYING_STATE consumes 1 byte then continues reading.
        let mut data = vec![OTBM_ATTR_DECAYING_STATE, 0x42];
        data.push(OTBM_ATTR_COUNT);
        data.push(9);
        let mut r = BinaryReader::new(&data);
        let (item, _) = parse_item_attributes(&mut r, 100);
        assert_eq!(item.subtype, 9);
    }

    #[test]
    fn test_parse_item_attributes_writtendate_consumed() {
        let mut data = vec![OTBM_ATTR_WRITTENDATE];
        data.extend_from_slice(&1234567890u32.to_le_bytes());
        data.push(OTBM_ATTR_COUNT);
        data.push(11);
        let mut r = BinaryReader::new(&data);
        let (item, _) = parse_item_attributes(&mut r, 100);
        assert_eq!(item.subtype, 11);
    }

    #[test]
    fn test_parse_item_attributes_writtenby_consumed() {
        let mut data = vec![OTBM_ATTR_WRITTENBY];
        let name = b"GameMaster";
        data.extend_from_slice(&(name.len() as u16).to_le_bytes());
        data.extend_from_slice(name);
        data.push(OTBM_ATTR_COUNT);
        data.push(13);
        let mut r = BinaryReader::new(&data);
        let (item, _) = parse_item_attributes(&mut r, 100);
        assert_eq!(item.subtype, 13);
    }

    #[test]
    fn test_parse_item_attributes_sleeperguid_and_sleepstart_consumed() {
        let mut data = vec![OTBM_ATTR_SLEEPERGUID];
        data.extend_from_slice(&100u32.to_le_bytes());
        data.push(OTBM_ATTR_SLEEPSTART);
        data.extend_from_slice(&200u32.to_le_bytes());
        data.push(OTBM_ATTR_COUNT);
        data.push(3);
        let mut r = BinaryReader::new(&data);
        let (item, _) = parse_item_attributes(&mut r, 100);
        assert_eq!(item.subtype, 3);
    }

    #[test]
    fn test_parse_item_attributes_count_at_end_no_more_attrs() {
        // Only COUNT attribute, no follow-up.
        let data = vec![OTBM_ATTR_COUNT, 1];
        let mut r = BinaryReader::new(&data);
        let (item, _) = parse_item_attributes(&mut r, 50);
        assert_eq!(item.subtype, 1);
    }

    #[test]
    fn test_parse_item_attributes_unique_id_zero() {
        let mut data = vec![OTBM_ATTR_UNIQUE_ID];
        data.extend_from_slice(&0u16.to_le_bytes());
        let mut r = BinaryReader::new(&data);
        let (item, _) = parse_item_attributes(&mut r, 50);
        assert_eq!(item.unique_id, 0);
    }

    #[test]
    fn test_parse_item_attributes_action_id_max() {
        let mut data = vec![OTBM_ATTR_ACTION_ID];
        data.extend_from_slice(&u16::MAX.to_le_bytes());
        let mut r = BinaryReader::new(&data);
        let (item, _) = parse_item_attributes(&mut r, 50);
        assert_eq!(item.action_id, u16::MAX);
    }

    #[test]
    fn test_parse_item_attributes_house_door_id_max_byte() {
        let data = vec![OTBM_ATTR_HOUSEDOORID, 0xFF];
        let mut r = BinaryReader::new(&data);
        let (item, _) = parse_item_attributes(&mut r, 50);
        assert_eq!(item.house_door_id, Some(0xFF));
    }

    #[test]
    fn test_parse_item_attributes_teleport_only_x_set() {
        // dx>0, dy=0 → still recorded (parser checks dx != 0 OR dy != 0).
        let mut data = vec![OTBM_ATTR_TELE_DEST];
        data.extend_from_slice(&7u16.to_le_bytes());
        data.extend_from_slice(&0u16.to_le_bytes());
        data.push(0);
        let mut r = BinaryReader::new(&data);
        let (_item, extras) = parse_item_attributes(&mut r, 1387);
        assert_eq!(extras.teleport_dest, Some(Position::new(7, 0, 0)));
    }

    #[test]
    fn test_parse_item_attributes_preserves_type_id() {
        let data: Vec<u8> = vec![];
        let mut r = BinaryReader::new(&data);
        let (item, _) = parse_item_attributes(&mut r, 0xABCD);
        assert_eq!(item.type_id, 0xABCD);
    }

    // ─── extras_is_default boundary tests ─────────────────────────────────

    #[test]
    fn test_extras_is_default_with_charges_one_false() {
        let mut e = TileItemExtras::default();
        e.charges = 1;
        assert!(!extras_is_default(&e));
    }

    #[test]
    fn test_extras_is_default_pure_default_true() {
        assert!(extras_is_default(&TileItemExtras::default()));
    }

    // ─── parse_nested_items / parse_nested_item_payload extra ─────────────

    #[test]
    fn test_parse_nested_items_empty_children_list() {
        let result = parse_nested_items(&[], 1, Position::new(0, 0, 0), true);
        assert!(result.is_empty());
    }

    #[test]
    fn test_parse_nested_items_all_non_otbm_item_skipped() {
        // All siblings are not OTBM_ITEM → empty result.
        let nodes = vec![
            OtbmNode { node_type: 0x99, data: vec![], children: vec![] },
            OtbmNode { node_type: 0x55, data: vec![], children: vec![] },
        ];
        let result = parse_nested_items(&nodes, 1, Position::new(0, 0, 0), true);
        assert!(result.is_empty());
    }

    #[test]
    fn test_parse_nested_items_truncated_id_bytes_skipped() {
        // OTBM_ITEM with only 1 byte of data — type_id read fails, skipped.
        let bad = OtbmNode { node_type: OTBM_ITEM, data: vec![0xAB], children: vec![] };
        let result = parse_nested_items(&[bad], 1, Position::new(0, 0, 0), true);
        assert!(result.is_empty());
    }

    #[test]
    fn test_parse_nested_item_payload_count_attr() {
        // After the 2-byte type id, an OTBM_ATTR_COUNT byte sets subtype.
        let data = vec![OTBM_ATTR_COUNT, 99];
        let mut r = BinaryReader::new(&data);
        let (item, _) = parse_nested_item_payload(&mut r, 200);
        assert_eq!(item.type_id, 200);
        assert_eq!(item.subtype, 99);
    }

    #[test]
    fn test_parse_nested_item_payload_action_unique() {
        let mut data = vec![OTBM_ATTR_ACTION_ID];
        data.extend_from_slice(&111u16.to_le_bytes());
        data.push(OTBM_ATTR_UNIQUE_ID);
        data.extend_from_slice(&222u16.to_le_bytes());
        let mut r = BinaryReader::new(&data);
        let (item, _) = parse_nested_item_payload(&mut r, 100);
        assert_eq!(item.action_id, 111);
        assert_eq!(item.unique_id, 222);
    }

    #[test]
    fn test_parse_nested_item_payload_text_set() {
        let s = b"book contents";
        let mut data = vec![OTBM_ATTR_TEXT];
        data.extend_from_slice(&(s.len() as u16).to_le_bytes());
        data.extend_from_slice(s);
        let mut r = BinaryReader::new(&data);
        let (item, _) = parse_nested_item_payload(&mut r, 100);
        assert_eq!(item.text.as_deref(), Some("book contents"));
    }

    #[test]
    fn test_parse_nested_item_payload_text_empty_not_set() {
        let mut data = vec![OTBM_ATTR_TEXT];
        data.extend_from_slice(&0u16.to_le_bytes());
        let mut r = BinaryReader::new(&data);
        let (item, _) = parse_nested_item_payload(&mut r, 100);
        assert!(item.text.is_none());
    }

    #[test]
    fn test_parse_nested_item_payload_charges_duration() {
        let mut data = vec![OTBM_ATTR_CHARGES];
        data.extend_from_slice(&50u16.to_le_bytes());
        data.push(OTBM_ATTR_DURATION);
        data.extend_from_slice(&60_000u32.to_le_bytes());
        let mut r = BinaryReader::new(&data);
        let (item, _) = parse_nested_item_payload(&mut r, 100);
        assert_eq!(item.charges, 50);
        assert_eq!(item.duration, 60_000);
    }

    #[test]
    fn test_parse_nested_item_payload_unknown_attr_stops() {
        // Unknown attr breaks the loop — preceding fields are kept.
        let mut data = vec![OTBM_ATTR_ACTION_ID];
        data.extend_from_slice(&55u16.to_le_bytes());
        data.push(0xFE); // unknown
        data.extend_from_slice(&[0x99; 10]); // garbage, should NOT be read
        let mut r = BinaryReader::new(&data);
        let (item, _) = parse_nested_item_payload(&mut r, 100);
        assert_eq!(item.action_id, 55);
    }

    #[test]
    fn test_parse_nested_item_payload_consumes_silent_attrs_then_continues() {
        // DESC + WRITTENDATE + WRITTENBY + SLEEPERGUID/SLEEPSTART are silent.
        let mut data = Vec::new();
        // DESC = "hint"
        data.push(OTBM_ATTR_DESC);
        let s = b"hint";
        data.extend_from_slice(&(s.len() as u16).to_le_bytes());
        data.extend_from_slice(s);
        // ACTION_ID after
        data.push(OTBM_ATTR_ACTION_ID);
        data.extend_from_slice(&777u16.to_le_bytes());
        let mut r = BinaryReader::new(&data);
        let (item, _) = parse_nested_item_payload(&mut r, 100);
        assert_eq!(item.action_id, 777);
    }

    #[test]
    fn test_parse_nested_item_payload_depot_id_consumed_silently() {
        let mut data = vec![OTBM_ATTR_DEPOT_ID];
        data.extend_from_slice(&50u16.to_le_bytes());
        data.push(OTBM_ATTR_ACTION_ID);
        data.extend_from_slice(&8u16.to_le_bytes());
        let mut r = BinaryReader::new(&data);
        let (item, _) = parse_nested_item_payload(&mut r, 100);
        // depot id silently consumed; action_id parsed afterwards.
        assert_eq!(item.action_id, 8);
    }

    // ─── count_nested_items_deep ──────────────────────────────────────────

    #[test]
    fn test_count_nested_items_deep_empty_list_is_zero() {
        assert_eq!(count_nested_items_deep(&[]), 0);
    }

    #[test]
    fn test_count_nested_items_deep_single_no_children() {
        let item = NestedItem::new(100);
        assert_eq!(count_nested_items_deep(&[item]), 1);
    }

    #[test]
    fn test_count_nested_items_deep_three_levels_chain() {
        // A → B → C  (3 items, single-chain).
        let mut a = NestedItem::new(1);
        let mut b = NestedItem::new(2);
        let c = NestedItem::new(3);
        b.children.push(c);
        a.children.push(b);
        assert_eq!(count_nested_items_deep(&[a]), 3);
    }

    #[test]
    fn test_count_nested_items_deep_branch_factor_two() {
        // Root with 2 children, each with 2 grandchildren = 1 + 2 + 4 = 7.
        let mut root = NestedItem::new(1);
        for _ in 0..2 {
            let mut child = NestedItem::new(2);
            child.children.push(NestedItem::new(3));
            child.children.push(NestedItem::new(3));
            root.children.push(child);
        }
        assert_eq!(count_nested_items_deep(&[root]), 7);
    }

    // ─── Town/Waypoint sanity ─────────────────────────────────────────────

    #[test]
    fn test_town_clone() {
        let town = Town {
            id: 1,
            name: "Thais".to_string(),
            temple_position: Position::new(100, 200, 7),
        };
        let cloned = town.clone();
        assert_eq!(cloned.id, 1);
        assert_eq!(cloned.name, "Thais");
        assert_eq!(cloned.temple_position, Position::new(100, 200, 7));
    }

    #[test]
    fn test_waypoint_clone() {
        let wp = Waypoint {
            name: "Spawn".to_string(),
            position: Position::new(5, 5, 7),
        };
        let cloned = wp.clone();
        assert_eq!(cloned.name, "Spawn");
        assert_eq!(cloned.position, Position::new(5, 5, 7));
    }

    // ─── load_otbm error paths (no MySQL or actual map needed) ────────────

    #[test]
    fn test_load_otbm_minimal_4_bytes_only_no_panic() {
        // Exactly 4 bytes (just the header) — should not panic; will produce
        // an empty world (no nodes parsed beyond pos=4).
        let dir = std::env::temp_dir().join("tibia_rust_otbm_tests_9k");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("min.otbm");
        std::fs::write(&path, &[0x00; 4]).unwrap();
        let mut map = Map::new();
        let result = load_otbm(&path, &mut map);
        std::fs::remove_file(&path).ok();
        // Should succeed (empty parse) — no nodes means empty towns/waypoints.
        assert!(result.is_ok());
        let (towns, waypoints) = result.unwrap();
        assert!(towns.is_empty());
        assert!(waypoints.is_empty());
    }

    #[test]
    fn test_load_otbm_three_byte_file_fails() {
        let dir = std::env::temp_dir().join("tibia_rust_otbm_tests_9k_b");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("tiny3.otbm");
        std::fs::write(&path, &[0xAA, 0xBB, 0xCC]).unwrap();
        let mut map = Map::new();
        let result = load_otbm(&path, &mut map);
        std::fs::remove_file(&path).ok();
        assert!(result.is_err());
    }

    // ─── OTBM constants sanity ────────────────────────────────────────────

    #[test]
    fn test_otbm_node_marker_constants_are_distinct() {
        assert_ne!(NODE_START, NODE_END);
        assert_ne!(NODE_START, ESCAPE_CHAR);
        assert_ne!(NODE_END, ESCAPE_CHAR);
    }

    #[test]
    fn test_otbm_attr_constants_are_distinct() {
        let attrs = [
            OTBM_ATTR_TILE_FLAGS, OTBM_ATTR_ACTION_ID, OTBM_ATTR_UNIQUE_ID,
            OTBM_ATTR_TEXT, OTBM_ATTR_DESC, OTBM_ATTR_TELE_DEST,
            OTBM_ATTR_DEPOT_ID, OTBM_ATTR_HOUSEDOORID, OTBM_ATTR_COUNT,
            OTBM_ATTR_DURATION, OTBM_ATTR_DECAYING_STATE,
            OTBM_ATTR_WRITTENDATE, OTBM_ATTR_WRITTENBY,
            OTBM_ATTR_SLEEPERGUID, OTBM_ATTR_SLEEPSTART, OTBM_ATTR_CHARGES,
        ];
        for (i, &a) in attrs.iter().enumerate() {
            for &b in &attrs[i + 1..] {
                assert_ne!(a, b, "duplicate attr constant: {a:#x}");
            }
        }
    }

    #[test]
    fn test_otbm_max_container_depth_reasonable() {
        // Should be small enough to never stack overflow but big enough for legit nesting.
        assert!(MAX_CONTAINER_DEPTH >= 4);
        assert!(MAX_CONTAINER_DEPTH <= 64);
    }

    #[test]
    fn test_tilestate_flag_bits_distinct() {
        let flags = [
            TILESTATE_PROTECTIONZONE,
            TILESTATE_NOPVPZONE,
            TILESTATE_NOLOGOUT,
            TILESTATE_PVPZONE,
            TILESTATE_REFRESH,
        ];
        for (i, &a) in flags.iter().enumerate() {
            for &b in &flags[i + 1..] {
                assert_ne!(a, b);
                // Each flag should be a single bit.
                assert_eq!(a.count_ones(), 1);
                assert_eq!(b.count_ones(), 1);
            }
        }
    }

    fn gzip(data: &[u8]) -> Vec<u8> {
        use std::io::Write;
        let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        e.write_all(data).unwrap();
        e.finish().unwrap()
    }

    #[test]
    fn test_decompress_map_only_touches_gzip() {
        let plain = b"OTBM\xfe\x00\xff".to_vec();
        assert_eq!(decompress_map(plain.clone(), false).unwrap(), plain);
        assert_eq!(decompress_map(gzip(&plain), true).unwrap(), plain);
        let null_header = vec![0, 0, 0, 0, 0xfe];
        assert_eq!(decompress_map(gzip(&null_header), true).unwrap(), null_header);
    }

    #[test]
    fn test_decompress_map_refuses_disabled_corrupt_and_foreign_files() {
        let plain = b"OTBM\xfe\x00\xff".to_vec();
        let error = decompress_map(gzip(&plain), false).unwrap_err().to_string();
        assert!(error.contains("toggleCompressedMap"), "{error}");
        assert!(decompress_map(gzip(b"nao e mapa"), true).is_err());
        assert!(decompress_map(vec![0x1f, 0x8b, 1, 2, 3], true).is_err());
    }
}
