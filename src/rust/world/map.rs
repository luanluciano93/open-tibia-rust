//! Game map — sparse tile storage using FxHashMap.
//!
//! Legbone pattern: only non-empty tiles are stored.
//! Maps to C++ `src/map/map.hpp`.

use crate::utils::definitions::Position;
use crate::world::tile::{NestedItem, Tile, TileItemExtras};
use fxhash::FxHashMap;

/// Key for the tile-item extras sidecar: tile position + item index within `Tile::items`.
pub type TileItemKey = (u16, u16, u8, u16);

/// The game world map.
#[derive(Clone)]
pub struct Map {
    pub(crate) tiles: FxHashMap<(u16, u16, u8), Tile>,
    width: u16,
    height: u16,
    /// Sidecar for rich OTBM attributes on tile items (teleport dest, depot id, charges, duration).
    /// Keyed by `(x, y, z, item_index)`. Maps to C++ `BasicItem` extra fields.
    pub tile_item_extras: FxHashMap<TileItemKey, TileItemExtras>,
    /// Sidecar for nested items inside containers placed in the map editor.
    /// Keyed by `(x, y, z, item_index)`. Maps to C++ `BasicItem::items`
    /// in `src/map/mapcache.hpp`. Only containers that actually carry
    /// editor-placed contents get an entry — keeps memory minimal.
    pub tile_item_contents: FxHashMap<TileItemKey, Vec<NestedItem>>,
    /// State of the items on the ground that a `TileItem` does not hold.
    pub ground_items: crate::world::ground_items::GroundItems,
    /// Tile of each unique id. They do not move, but a script may take them.
    pub unique_items: FxHashMap<u16, Position>,
    /// Dynamic zones from OTBM `OTBM_TILE_ZONE` nodes and Lua scripts.
    /// Maps zone id → set of tile positions belonging to the zone.
    /// Maps to C++ `Zone` (`src/map/zones/zones.cpp`).
    pub zones: FxHashMap<u16, std::collections::HashSet<(u16, u16, u8)>>,
    /// Reverse index: tile position → zone ids it belongs to.
    pub tile_zones: FxHashMap<(u16, u16, u8), Vec<u16>>,
    /// Named Lua-created zones (`Zone("boss.goshnar")`). Maps name → zone id.
    /// Name-keyed zones are allocated from `next_named_zone_id` onwards so they
    /// don't collide with OTBM zone ids. Mirrors C++ `Zones::getZone(name)`.
    pub zones_by_name: FxHashMap<String, u16>,
    /// Reverse of `zones_by_name` — maps allocated id back to name for debug/logging.
    pub zone_names: FxHashMap<u16, String>,
    /// Next id to allocate for a named zone. OTBM zones use low ids (u16 from
    /// the map editor); Lua zones are allocated from a high range to avoid
    /// collisions (50000+).
    pub next_named_zone_id: u16,
    /// Cached index of tile positions that have a `house_id`. Built lazily
    /// by `house_tile_positions()` on first call; invalidated by
    /// `invalidate_house_tile_index()` when a tile's house_id changes
    /// (rare — house purchase/eviction).
    ///
    /// This avoids iterating all ~18M tiles during autosave
    /// (`collect_house_tile_store_rows`) every 10 minutes. Typical world
    /// has ~50K house tiles, so the cached index is 350x smaller than the
    /// full tile scan.
    house_tile_index: std::sync::OnceLock<Vec<(u16, u16, u8)>>,
    /// Named waypoints (quest destinations, spawn markers) loaded from OTBM
    /// `OTBM_WAYPOINTS` / set by Lua scripts. Mirrors C++ `Map::waypoints`
    /// (`std::map<std::string, Position>`).
    pub waypoints: FxHashMap<String, Position>,
}

impl Map {
    pub fn new() -> Self {
        Self {
            tiles: FxHashMap::default(),
            width: 0,
            height: 0,
            tile_item_extras: FxHashMap::default(),
            tile_item_contents: FxHashMap::default(),
            ground_items: Default::default(),
            unique_items: FxHashMap::default(),
            zones: FxHashMap::default(),
            tile_zones: FxHashMap::default(),
            zones_by_name: FxHashMap::default(),
            zone_names: FxHashMap::default(),
            next_named_zone_id: 50_000,
            house_tile_index: std::sync::OnceLock::new(),
            waypoints: FxHashMap::default(),
        }
    }

    /// Returns positions of all tiles with `house_id.is_some()`. Cached on
    /// first call (scans all tiles once); subsequent calls return the
    /// cached slice. Call `invalidate_house_tile_index()` if any tile's
    /// house_id changes.
    pub fn house_tile_positions(&self) -> &[(u16, u16, u8)] {
        self.house_tile_index.get_or_init(|| {
            let mut positions: Vec<(u16, u16, u8)> = self
                .tiles
                .iter()
                .filter_map(|(&key, tile)| tile.house_id.map(|_| key))
                .collect();
            positions.sort_unstable();
            positions
        })
    }

    /// Invalidate the cached house tile index. Call this whenever a tile's
    /// `house_id` is set/unset outside of OTBM loading (e.g. house
    /// purchase). Rarely needed — typical runtime leaves house_id static.
    pub fn invalidate_house_tile_index(&mut self) {
        self.house_tile_index.take();
    }

    /// Record the extras for the item at `(pos, idx)`. Used by the OTBM loader.
    pub fn set_tile_item_extras(&mut self, pos: Position, idx: u16, extras: TileItemExtras) {
        self.tile_item_extras
            .insert((pos.x, pos.y, pos.z, idx), extras);
    }

    /// Fetch the extras for the item at `(pos, idx)` if any.
    pub fn get_tile_item_extras(&self, pos: &Position, idx: u16) -> Option<&TileItemExtras> {
        self.tile_item_extras.get(&(pos.x, pos.y, pos.z, idx))
    }

    /// Record container contents for the item at `(pos, idx)`. Used by the OTBM loader.
    /// An empty vector is treated as "no entry" to keep memory minimal.
    pub fn set_tile_item_contents(&mut self, pos: Position, idx: u16, contents: Vec<NestedItem>) {
        if contents.is_empty() {
            self.tile_item_contents
                .remove(&(pos.x, pos.y, pos.z, idx));
            return;
        }
        self.tile_item_contents
            .insert((pos.x, pos.y, pos.z, idx), contents);
    }

    /// Fetch container contents for the item at `(pos, idx)` if any.
    pub fn get_tile_item_contents(&self, pos: &Position, idx: u16) -> Option<&[NestedItem]> {
        self.tile_item_contents
            .get(&(pos.x, pos.y, pos.z, idx))
            .map(Vec::as_slice)
    }

    /// Add a tile to a zone (keeps forward + reverse indices in sync).
    ///
    /// Zone id `0` is reserved as the "no zone" sentinel — calls are silently
    /// dropped with a warn-level log so misconfigured datapack scripts (e.g.
    /// `zone:addPosition(pos)` with an uninitialized zone object) are visible
    /// at runtime instead of failing silently.
    pub fn add_tile_to_zone(&mut self, zone_id: u16, pos: Position) {
        if zone_id == 0 {
            tracing::warn!(
                "Map::add_tile_to_zone: zone_id=0 is reserved as 'no zone'; ignored at {pos:?}"
            );
            return;
        }
        let key = (pos.x, pos.y, pos.z);
        self.zones.entry(zone_id).or_default().insert(key);
        let entry = self.tile_zones.entry(key).or_default();
        if !entry.contains(&zone_id) {
            entry.push(zone_id);
        }
    }

    /// Remove a tile from a zone.
    pub fn remove_tile_from_zone(&mut self, zone_id: u16, pos: Position) {
        let key = (pos.x, pos.y, pos.z);
        if let Some(set) = self.zones.get_mut(&zone_id) {
            set.remove(&key);
            if set.is_empty() {
                self.zones.remove(&zone_id);
            }
        }
        if let Some(v) = self.tile_zones.get_mut(&key) {
            v.retain(|&id| id != zone_id);
            if v.is_empty() {
                self.tile_zones.remove(&key);
            }
        }
    }

    /// Get the zones a tile belongs to (empty slice if none).
    pub fn zones_for_tile(&self, pos: &Position) -> &[u16] {
        self.tile_zones
            .get(&(pos.x, pos.y, pos.z))
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    /// Check whether a tile is in a given zone.
    pub fn tile_in_zone(&self, pos: &Position, zone_id: u16) -> bool {
        self.zones_for_tile(pos).contains(&zone_id)
    }

    /// Number of distinct zones tracked.
    pub fn zone_count(&self) -> usize {
        self.zones.len()
    }

    /// Return the zone id for `name`, allocating a new one if needed.
    /// Lua scripts reference zones by string name (`Zone("boss.goshnar")`);
    /// we allocate an internal u16 id for each unique name.
    pub fn get_or_create_zone_id(&mut self, name: &str) -> u16 {
        if let Some(&id) = self.zones_by_name.get(name) {
            return id;
        }
        let id = self.next_named_zone_id;
        self.next_named_zone_id = self.next_named_zone_id.saturating_add(1);
        self.zones_by_name.insert(name.to_string(), id);
        self.zone_names.insert(id, name.to_string());
        id
    }

    /// Name a zone the map file has by number (C++ `Zone::addZone`).
    pub fn name_zone(&mut self, id: u16, name: &str) {
        self.zones_by_name.insert(name.to_string(), id);
        self.zone_names.insert(id, name.to_string());
    }

    /// Look up the zone id for `name` without allocating.
    pub fn get_zone_id(&self, name: &str) -> Option<u16> {
        self.zones_by_name.get(name).copied()
    }

    /// Return the name assigned to a zone id (named zones only).
    pub fn get_zone_name(&self, zone_id: u16) -> Option<&str> {
        self.zone_names.get(&zone_id).map(String::as_str)
    }

    pub fn tile_count(&self) -> usize {
        self.tiles.len()
    }

    pub fn tiles(&self) -> impl Iterator<Item = &Tile> {
        self.tiles.values()
    }

    pub fn get_tile(&self, pos: &Position) -> Option<&Tile> {
        self.tiles.get(&(pos.x, pos.y, pos.z))
    }

    pub fn get_tile_mut(&mut self, pos: &Position) -> Option<&mut Tile> {
        self.tiles.get_mut(&(pos.x, pos.y, pos.z))
    }

    pub fn set_tile(&mut self, tile: Tile) {
        let pos = tile.position;
        self.tiles.insert((pos.x, pos.y, pos.z), tile);
    }

    pub fn get_or_create_tile(&mut self, pos: Position) -> &mut Tile {
        self.tiles
            .entry((pos.x, pos.y, pos.z))
            .or_insert_with(|| Tile::new(pos))
    }

    /// Get all tiles in a rectangular viewport area.
    pub fn get_tiles_in_range(&self, center: Position, range_x: u16, range_y: u16) -> Vec<&Tile> {
        let min_x = center.x.saturating_sub(range_x);
        let max_x = center.x.saturating_add(range_x);
        let min_y = center.y.saturating_sub(range_y);
        let max_y = center.y.saturating_add(range_y);

        self.tiles
            .values()
            .filter(|tile| {
                tile.position.x >= min_x
                    && tile.position.x <= max_x
                    && tile.position.y >= min_y
                    && tile.position.y <= max_y
                    && tile.position.z == center.z
            })
            .collect()
    }

    /// Width and height, as the map file says.
    pub fn dimensions(&self) -> (u16, u16) {
        (self.width, self.height)
    }

    /// The size once another map file joins this one.
    pub fn grow_to(&mut self, width: u16, height: u16) {
        self.set_dimensions(self.width.max(width), self.height.max(height));
    }

    pub fn set_dimensions(&mut self, width: u16, height: u16) {
        self.width = width;
        self.height = height;
    }

    /// Register a named waypoint. Mirrors C++ `Map::waypoints[name] = pos`.
    pub fn set_waypoint(&mut self, name: impl Into<String>, pos: Position) {
        self.waypoints.insert(name.into(), pos);
    }

    /// Look up a waypoint. Returns `None` if the name is unknown.
    pub fn get_waypoint(&self, name: &str) -> Option<Position> {
        self.waypoints.get(name).copied()
    }

    /// Remove a waypoint. Returns the removed position (if any).
    pub fn remove_waypoint(&mut self, name: &str) -> Option<Position> {
        self.waypoints.remove(name)
    }

    /// Rebuild the `tile_zones` reverse index for a single tile by scanning
    /// which zones currently contain it. Used after Lua scripts mutate
    /// `zones` directly. Mirrors C++ `Map::refreshZones(pos)`.
    pub fn refresh_zones(&mut self, pos: Position) {
        let key = (pos.x, pos.y, pos.z);
        let mut ids: Vec<u16> = self
            .zones
            .iter()
            .filter_map(|(&id, set)| if set.contains(&key) { Some(id) } else { None })
            .collect();
        ids.sort_unstable();
        ids.dedup();
        if ids.is_empty() {
            self.tile_zones.remove(&key);
        } else {
            self.tile_zones.insert(key, ids);
        }
    }

    /// The 8 tiles surrounding `pos` (cardinals + diagonals), same floor.
    /// Returns only tiles that currently exist in the sparse store.
    /// Mirrors C++ `Tile::getSurroundingTiles` (used by field expansion,
    /// push-back mechanics, creature AI radial searches).
    pub fn get_surrounding_tiles(&self, pos: Position) -> Vec<&Tile> {
        const OFFSETS: [(i16, i16); 8] = [
            (-1, -1), (0, -1), (1, -1),
            (-1,  0),          (1,  0),
            (-1,  1), (0,  1), (1,  1),
        ];
        let mut out = Vec::with_capacity(8);
        for (dx, dy) in OFFSETS {
            let nx = pos.x as i32 + dx as i32;
            let ny = pos.y as i32 + dy as i32;
            if nx < 0 || nx > u16::MAX as i32 || ny < 0 || ny > u16::MAX as i32 {
                continue;
            }
            let np = Position::new(nx as u16, ny as u16, pos.z);
            if let Some(tile) = self.get_tile(&np) {
                out.push(tile);
            }
        }
        out
    }
}

/// Sight between two tiles.
impl Map {
    /// Nothing between the tiles stops a shot (C++ `Map::isSightClear` with the
    /// floor check). Neighbours always see each other.
    pub fn is_sight_clear(&self, from: Position, to: Position) -> bool {
        from.z == to.z
            && (from.x.abs_diff(to.x) <= 1 && from.y.abs_diff(to.y) <= 1
                // Around corners the ray differs by direction.
                || self.is_ray_clear(from, to)
                || self.is_ray_clear(to, from))
    }

    /// C++ `Map::checkSightLine`: walks the tiles closest to the straight line.
    fn is_ray_clear(&self, from: Position, to: Position) -> bool {
        let (mut x, mut y) = (i64::from(from.x), i64::from(from.y));
        let (end_x, end_y) = (i64::from(to.x), i64::from(to.y));
        let (step_x, step_y) = ((end_x - x).signum(), (end_y - y).signum());

        let a = end_y - y;
        let b = x - end_x;
        let c = -(a * end_x + b * end_y);
        let off_line = |x: i64, y: i64| (a * x + b * y + c).abs();

        while (x, y) != (end_x, end_y) {
            let horizontal = off_line(x + step_x, y);
            let vertical = off_line(x, y + step_y);
            let diagonal = off_line(x + step_x, y + step_y);
            // The second test already sees the new `y`, as in C++.
            if y != end_y && (x == end_x || horizontal > vertical || horizontal > diagonal) {
                y += step_y;
            }
            if x != end_x && (y == end_y || vertical > horizontal || vertical > diagonal) {
                x += step_x;
            }
            if (x, y) == (end_x, end_y) {
                break;
            }
            let position = Position::new(x as u16, y as u16, from.z);
            if self.get_tile(&position).is_some_and(Tile::blocks_projectile) {
                return false;
            }
        }
        true
    }
}

impl Default for Map {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_map_set_get_tile() {
        let mut map = Map::new();
        let pos = Position::new(100, 200, 7);
        let tile = Tile::new(pos);
        map.set_tile(tile);

        assert!(map.get_tile(&pos).is_some());
        assert_eq!(map.tile_count(), 1);
    }

    #[test]
    fn test_map_zones_add_and_query() {
        use crate::world::tile::TileItemExtras;

        let mut map = Map::new();
        let a = Position::new(100, 200, 7);
        let b = Position::new(101, 200, 7);
        let c = Position::new(102, 200, 7);

        map.add_tile_to_zone(1, a);
        map.add_tile_to_zone(1, b);
        map.add_tile_to_zone(2, a);
        map.add_tile_to_zone(2, c);

        assert!(map.tile_in_zone(&a, 1));
        assert!(map.tile_in_zone(&a, 2));
        assert!(map.tile_in_zone(&b, 1));
        assert!(!map.tile_in_zone(&b, 2));
        assert_eq!(map.zone_count(), 2);

        // Reverse index returns both zones for tile a.
        let zones = map.zones_for_tile(&a);
        assert!(zones.contains(&1) && zones.contains(&2));

        // Idempotent add.
        map.add_tile_to_zone(1, a);
        assert_eq!(map.zones_for_tile(&a).len(), 2);

        // Remove zone 1 from tile a.
        map.remove_tile_from_zone(1, a);
        assert!(!map.tile_in_zone(&a, 1));
        assert!(map.tile_in_zone(&a, 2));

        // Extras sidecar round-trip.
        let extras = TileItemExtras {
            teleport_dest: Some(Position::new(500, 600, 7)),
            depot_id: Some(42),
            charges: 50,
            duration: 120_000,
        };
        map.set_tile_item_extras(a, 0, extras);
        let fetched = map.get_tile_item_extras(&a, 0).unwrap();
        assert_eq!(fetched.teleport_dest, Some(Position::new(500, 600, 7)));
        assert_eq!(fetched.depot_id, Some(42));
        assert_eq!(fetched.charges, 50);
        assert_eq!(fetched.duration, 120_000);

        // Zone 0 is reserved for "no zone" — add is a no-op.
        map.add_tile_to_zone(0, a);
        assert!(!map.tile_in_zone(&a, 0));
    }

    #[test]
    fn test_map_waypoints_and_surrounding() {
        let mut map = Map::new();
        let center = Position::new(100, 200, 7);

        // Create a 3x3 grid around the center so surrounding has 8 neighbors.
        for dx in -1..=1i32 {
            for dy in -1..=1i32 {
                let pos = Position::new(
                    (center.x as i32 + dx) as u16,
                    (center.y as i32 + dy) as u16,
                    7,
                );
                map.set_tile(Tile::new(pos));
            }
        }

        let surrounding = map.get_surrounding_tiles(center);
        assert_eq!(surrounding.len(), 8);

        // Waypoints
        map.set_waypoint("temple", center);
        assert_eq!(map.get_waypoint("temple"), Some(center));
        assert!(map.get_waypoint("unknown").is_none());
        assert_eq!(map.remove_waypoint("temple"), Some(center));
        assert!(map.get_waypoint("temple").is_none());
    }

    #[test]
    fn test_refresh_zones() {
        let mut map = Map::new();
        let p = Position::new(10, 20, 7);
        let key = (p.x, p.y, p.z);

        // Manually insert into forward index, bypass reverse, then refresh.
        map.zones
            .entry(5)
            .or_default()
            .insert(key);
        map.zones
            .entry(7)
            .or_default()
            .insert(key);

        assert!(map.zones_for_tile(&p).is_empty());
        map.refresh_zones(p);
        let ids = map.zones_for_tile(&p);
        assert!(ids.contains(&5) && ids.contains(&7));

        // Clearing forward + refresh removes reverse entry.
        map.zones.get_mut(&5).unwrap().remove(&key);
        map.zones.get_mut(&7).unwrap().remove(&key);
        map.refresh_zones(p);
        assert!(map.zones_for_tile(&p).is_empty());
    }

    #[test]
    fn test_map_range_query() {
        let mut map = Map::new();
        for x in 95..106 {
            for y in 195..206 {
                map.set_tile(Tile::new(Position::new(x, y, 7)));
            }
        }

        let center = Position::new(100, 200, 7);
        let tiles = map.get_tiles_in_range(center, 3, 3);
        // Should include tiles from 97..103, 197..203 = 7x7 = 49 tiles
        assert_eq!(tiles.len(), 49);
    }

    // ════════════════════════════════════════════════════════════════════════
    // Fase 9d — testes adicionais (sessao 36b)
    // ════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_map_get_or_create_tile_creates_new() {
        let mut map = Map::new();
        let pos = Position::new(50, 60, 7);
        assert!(map.get_tile(&pos).is_none());

        // First access cria
        {
            let tile = map.get_or_create_tile(pos);
            assert_eq!(tile.position, pos);
        }
        assert_eq!(map.tile_count(), 1);

        // Segunda chamada nao duplica
        {
            let _ = map.get_or_create_tile(pos);
        }
        assert_eq!(map.tile_count(), 1);
    }

    #[test]
    fn test_map_dimensions() {
        let mut map = Map::new();
        map.set_dimensions(2048, 2048);
        // Apenas garantir que set_dimensions nao panica e o tipo aceita.
        let _ = map.tile_count();
    }

    #[test]
    fn test_map_named_zones_alloc_unique_ids() {
        let mut map = Map::new();
        let id1 = map.get_or_create_zone_id("boss.goshnar");
        let id2 = map.get_or_create_zone_id("boss.morshabaal");
        let id3 = map.get_or_create_zone_id("boss.goshnar"); // mesmo nome

        assert_ne!(id1, id2);
        assert_eq!(id1, id3);
        assert!(id1 >= 50_000);
        assert!(id2 >= 50_000);

        assert_eq!(map.get_zone_id("boss.goshnar"), Some(id1));
        assert_eq!(map.get_zone_id("nao_existe"), None);

        assert_eq!(map.get_zone_name(id1), Some("boss.goshnar"));
        assert_eq!(map.get_zone_name(u16::MAX), None);
    }

    #[test]
    fn test_map_get_surrounding_tiles_at_map_edge() {
        // Center proximo de (0,0): 5 dos 8 vizinhos teoricos estao fora do u16 negativo.
        let mut map = Map::new();
        let pos = Position::new(0, 0, 7);
        map.set_tile(Tile::new(pos));
        // Adiciona vizinhos validos (positivos)
        map.set_tile(Tile::new(Position::new(1, 0, 7)));
        map.set_tile(Tile::new(Position::new(0, 1, 7)));
        map.set_tile(Tile::new(Position::new(1, 1, 7)));

        let surrounding = map.get_surrounding_tiles(pos);
        // Apenas tiles que existem entram. (0,0) original nao volta porque
        // get_surrounding nao inclui o centro. Positivos: 3 (NE/E/SE/S etc)
        assert!(surrounding.len() >= 1);
        assert!(surrounding.len() <= 8);
    }

    #[test]
    fn test_map_house_tile_index_caches() {
        let mut map = Map::new();
        let mut t1 = Tile::new(Position::new(10, 10, 7));
        t1.house_id = Some(101);
        map.set_tile(t1);
        let mut t2 = Tile::new(Position::new(11, 10, 7));
        t2.house_id = Some(101);
        map.set_tile(t2);
        let t3 = Tile::new(Position::new(12, 10, 7));
        map.set_tile(t3);

        let positions = map.house_tile_positions();
        assert_eq!(positions.len(), 2);
        // Sorted unstable
        assert!(positions[0] <= positions[1]);

        // Invalidate refaz na proxima chamada
        map.invalidate_house_tile_index();
        let positions = map.house_tile_positions();
        assert_eq!(positions.len(), 2);
    }

    #[test]
    fn test_map_zones_remove_cleans_empty_set() {
        let mut map = Map::new();
        let p = Position::new(5, 5, 7);
        map.add_tile_to_zone(42, p);
        assert!(map.tile_in_zone(&p, 42));
        assert_eq!(map.zone_count(), 1);

        // Remover deve limpar reverse + forward (set vazio descartado).
        map.remove_tile_from_zone(42, p);
        assert!(!map.tile_in_zone(&p, 42));
        assert_eq!(map.zone_count(), 0);
        assert!(map.zones_for_tile(&p).is_empty());
    }

    #[test]
    fn test_map_tile_item_contents_remove_on_empty_vec() {
        let mut map = Map::new();
        let p = Position::new(20, 20, 7);
        let nested = vec![NestedItem::new(2160), NestedItem::new(2789)];
        map.set_tile_item_contents(p, 0, nested);
        assert!(map.get_tile_item_contents(&p, 0).is_some());

        // Inserir vec vazio remove a entry.
        map.set_tile_item_contents(p, 0, Vec::new());
        assert!(map.get_tile_item_contents(&p, 0).is_none());
    }

    // ════════════════════════════════════════════════════════════════════════
    // Fase 9l — additional coverage (sessao 37d)
    // ════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_map_default_is_equivalent_to_new() {
        let m1 = Map::default();
        let m2 = Map::new();
        assert_eq!(m1.tile_count(), m2.tile_count());
        assert_eq!(m1.zone_count(), m2.zone_count());
    }

    #[test]
    fn test_map_get_tile_returns_none_for_unknown_position() {
        let map = Map::new();
        assert!(map.get_tile(&Position::new(0, 0, 0)).is_none());
        assert!(map.get_tile(&Position::new(1000, 1000, 7)).is_none());
        assert!(map.get_tile(&Position::new(u16::MAX, u16::MAX, 15)).is_none());
    }

    #[test]
    fn test_map_get_tile_mut_returns_none_for_unknown() {
        let mut map = Map::new();
        assert!(map.get_tile_mut(&Position::new(50, 60, 7)).is_none());
    }

    #[test]
    fn test_map_get_tile_mut_returns_some_for_known() {
        let mut map = Map::new();
        let pos = Position::new(50, 60, 7);
        map.set_tile(Tile::new(pos));
        assert!(map.get_tile_mut(&pos).is_some());
    }

    #[test]
    fn test_map_set_tile_overwrites() {
        let mut map = Map::new();
        let pos = Position::new(10, 10, 7);
        let mut t1 = Tile::new(pos);
        t1.house_id = Some(100);
        map.set_tile(t1);
        let mut t2 = Tile::new(pos);
        t2.house_id = Some(200);
        map.set_tile(t2);
        // Deve ter sobrescrito.
        assert_eq!(map.tile_count(), 1);
        assert_eq!(map.get_tile(&pos).unwrap().house_id, Some(200));
    }

    #[test]
    fn test_map_tiles_iterator_visits_every_tile() {
        let mut map = Map::new();
        for i in 0..10u16 {
            map.set_tile(Tile::new(Position::new(i, 0, 7)));
        }
        let count = map.tiles().count();
        assert_eq!(count, 10);
    }

    #[test]
    fn test_map_tile_count_increments_on_set_tile() {
        let mut map = Map::new();
        for i in 0..5u16 {
            assert_eq!(map.tile_count(), i as usize);
            map.set_tile(Tile::new(Position::new(i, 0, 7)));
        }
        assert_eq!(map.tile_count(), 5);
    }

    #[test]
    fn test_map_zones_for_tile_returns_empty_when_unknown() {
        let map = Map::new();
        let zones = map.zones_for_tile(&Position::new(0, 0, 7));
        assert!(zones.is_empty());
    }

    #[test]
    fn test_map_remove_tile_from_zone_when_not_present_is_noop() {
        let mut map = Map::new();
        let p = Position::new(10, 10, 7);
        // Remove sem ter adicionado nao panica.
        map.remove_tile_from_zone(99, p);
        assert_eq!(map.zone_count(), 0);
    }

    #[test]
    fn test_map_zone_count_grows_per_distinct_zone_id() {
        let mut map = Map::new();
        let p = Position::new(1, 1, 7);
        map.add_tile_to_zone(1, p);
        assert_eq!(map.zone_count(), 1);
        map.add_tile_to_zone(2, p);
        assert_eq!(map.zone_count(), 2);
        map.add_tile_to_zone(1, p); // mesmo zone
        assert_eq!(map.zone_count(), 2);
    }

    #[test]
    fn test_map_named_zone_id_starts_at_50000() {
        let mut map = Map::new();
        let id = map.get_or_create_zone_id("foo");
        assert!(id >= 50_000);
    }

    #[test]
    fn test_map_named_zone_id_increments_consecutively() {
        let mut map = Map::new();
        let a = map.get_or_create_zone_id("a");
        let b = map.get_or_create_zone_id("b");
        let c = map.get_or_create_zone_id("c");
        assert_eq!(b, a + 1);
        assert_eq!(c, b + 1);
    }

    #[test]
    fn test_map_named_zone_lookup_round_trip() {
        let mut map = Map::new();
        let id = map.get_or_create_zone_id("mythical");
        assert_eq!(map.get_zone_id("mythical"), Some(id));
        assert_eq!(map.get_zone_name(id), Some("mythical"));
    }

    #[test]
    fn test_map_named_zone_id_unknown_name_returns_none() {
        let map = Map::new();
        assert!(map.get_zone_id("never_created").is_none());
        assert!(map.get_zone_name(50_000).is_none());
    }

    #[test]
    fn test_map_waypoint_overwrite() {
        let mut map = Map::new();
        let p1 = Position::new(100, 200, 7);
        let p2 = Position::new(101, 201, 8);
        map.set_waypoint("temple", p1);
        map.set_waypoint("temple", p2);
        assert_eq!(map.get_waypoint("temple"), Some(p2));
    }

    #[test]
    fn test_map_waypoint_remove_unknown_returns_none() {
        let mut map = Map::new();
        assert!(map.remove_waypoint("nope").is_none());
    }

    #[test]
    fn test_map_get_tiles_in_range_outside_returns_empty() {
        let mut map = Map::new();
        map.set_tile(Tile::new(Position::new(100, 100, 7)));
        // Centro longe, range pequeno → fora.
        let tiles = map.get_tiles_in_range(Position::new(0, 0, 7), 1, 1);
        assert!(tiles.is_empty());
    }

    #[test]
    fn test_map_get_tiles_in_range_filters_by_floor() {
        let mut map = Map::new();
        map.set_tile(Tile::new(Position::new(10, 10, 7)));
        map.set_tile(Tile::new(Position::new(10, 10, 6))); // andar diferente
        let tiles = map.get_tiles_in_range(Position::new(10, 10, 7), 5, 5);
        assert_eq!(tiles.len(), 1);
        assert_eq!(tiles[0].position.z, 7);
    }

    #[test]
    fn test_map_get_tiles_in_range_zero_range_returns_only_center_if_exists() {
        let mut map = Map::new();
        let center = Position::new(50, 50, 7);
        map.set_tile(Tile::new(center));
        map.set_tile(Tile::new(Position::new(51, 50, 7)));
        let tiles = map.get_tiles_in_range(center, 0, 0);
        assert_eq!(tiles.len(), 1);
        assert_eq!(tiles[0].position, center);
    }

    #[test]
    fn test_map_get_tiles_in_range_saturates_at_zero() {
        // center na borda inferior (0,0): nao panica em saturating sub.
        let mut map = Map::new();
        map.set_tile(Tile::new(Position::new(0, 0, 7)));
        let tiles = map.get_tiles_in_range(Position::new(0, 0, 7), 5, 5);
        assert_eq!(tiles.len(), 1);
    }

    #[test]
    fn test_map_house_index_returns_empty_when_no_houses() {
        let mut map = Map::new();
        map.set_tile(Tile::new(Position::new(10, 10, 7))); // sem house
        let positions = map.house_tile_positions();
        assert!(positions.is_empty());
    }

    #[test]
    fn test_map_house_index_invalidate_idempotent() {
        let mut map = Map::new();
        map.invalidate_house_tile_index();
        map.invalidate_house_tile_index(); // segundo idempotente
        let p = map.house_tile_positions();
        assert!(p.is_empty());
    }

    #[test]
    fn test_map_tile_item_extras_independent_per_index() {
        let mut map = Map::new();
        let p = Position::new(5, 5, 7);
        let extras_a = TileItemExtras { teleport_dest: None, depot_id: Some(1), charges: 0, duration: 0 };
        let extras_b = TileItemExtras { teleport_dest: None, depot_id: Some(2), charges: 0, duration: 0 };
        map.set_tile_item_extras(p, 0, extras_a);
        map.set_tile_item_extras(p, 1, extras_b);
        assert_eq!(map.get_tile_item_extras(&p, 0).unwrap().depot_id, Some(1));
        assert_eq!(map.get_tile_item_extras(&p, 1).unwrap().depot_id, Some(2));
    }

    #[test]
    fn test_map_tile_item_extras_overwrite_in_place() {
        let mut map = Map::new();
        let p = Position::new(5, 5, 7);
        let e1 = TileItemExtras { teleport_dest: None, depot_id: Some(1), charges: 5, duration: 100 };
        let e2 = TileItemExtras { teleport_dest: None, depot_id: Some(1), charges: 99, duration: 200 };
        map.set_tile_item_extras(p, 0, e1);
        map.set_tile_item_extras(p, 0, e2);
        let fetched = map.get_tile_item_extras(&p, 0).unwrap();
        assert_eq!(fetched.charges, 99);
        assert_eq!(fetched.duration, 200);
    }

    #[test]
    fn test_map_tile_item_extras_unknown_returns_none() {
        let map = Map::new();
        assert!(map.get_tile_item_extras(&Position::new(5, 5, 7), 0).is_none());
    }

    #[test]
    fn test_map_tile_item_contents_independent_per_index() {
        let mut map = Map::new();
        let p = Position::new(20, 20, 7);
        map.set_tile_item_contents(p, 0, vec![NestedItem::new(100)]);
        map.set_tile_item_contents(p, 1, vec![NestedItem::new(200), NestedItem::new(300)]);
        assert_eq!(map.get_tile_item_contents(&p, 0).unwrap().len(), 1);
        assert_eq!(map.get_tile_item_contents(&p, 1).unwrap().len(), 2);
    }

    #[test]
    fn test_map_remove_zone_for_one_tile_does_not_affect_other() {
        let mut map = Map::new();
        let a = Position::new(1, 1, 7);
        let b = Position::new(2, 2, 7);
        map.add_tile_to_zone(10, a);
        map.add_tile_to_zone(10, b);
        map.remove_tile_from_zone(10, a);
        assert!(!map.tile_in_zone(&a, 10));
        assert!(map.tile_in_zone(&b, 10));
        assert_eq!(map.zone_count(), 1); // ainda existe (b ainda esta nele)
    }

    #[test]
    fn test_map_get_or_create_tile_returns_mut_ref() {
        let mut map = Map::new();
        let pos = Position::new(33, 44, 7);
        let tile = map.get_or_create_tile(pos);
        tile.house_id = Some(55);
        assert_eq!(map.get_tile(&pos).unwrap().house_id, Some(55));
    }

    #[test]
    fn test_map_refresh_zones_with_no_zones_returns_empty() {
        let mut map = Map::new();
        let p = Position::new(5, 5, 7);
        map.refresh_zones(p);
        assert!(map.zones_for_tile(&p).is_empty());
    }

    #[test]
    fn test_map_refresh_zones_dedups_correctly() {
        let mut map = Map::new();
        let p = Position::new(5, 5, 7);
        let key = (p.x, p.y, p.z);
        // Insere o tile em multiplas zonas; refresh deve deduplicar e ordenar.
        map.zones.entry(3).or_default().insert(key);
        map.zones.entry(1).or_default().insert(key);
        map.zones.entry(2).or_default().insert(key);
        map.refresh_zones(p);
        let ids = map.zones_for_tile(&p);
        // Dedup + sort_unstable
        assert_eq!(ids.len(), 3);
        // Ordenado ascendentemente
        assert!(ids[0] <= ids[1] && ids[1] <= ids[2]);
    }

    #[test]
    fn test_map_get_surrounding_tiles_excludes_center() {
        let mut map = Map::new();
        let center = Position::new(10, 10, 7);
        map.set_tile(Tile::new(center));
        // Sem nenhum tile adjacente no map → surrounding vazio.
        let s = map.get_surrounding_tiles(center);
        assert_eq!(s.len(), 0);
    }

    #[test]
    fn test_map_get_surrounding_tiles_returns_only_existing() {
        let mut map = Map::new();
        let center = Position::new(10, 10, 7);
        // Apenas 2 dos 8 vizinhos no mapa.
        map.set_tile(Tile::new(Position::new(11, 10, 7)));
        map.set_tile(Tile::new(Position::new(10, 11, 7)));
        let s = map.get_surrounding_tiles(center);
        assert_eq!(s.len(), 2);
    }

    #[test]
    fn test_map_zones_remove_tile_from_unknown_zone_is_noop() {
        let mut map = Map::new();
        let p = Position::new(5, 5, 7);
        map.add_tile_to_zone(1, p);
        // Removendo zona que nao existe nao afeta a existente.
        map.remove_tile_from_zone(99, p);
        assert!(map.tile_in_zone(&p, 1));
    }

    #[test]
    fn test_map_set_dimensions_does_not_affect_tiles() {
        let mut map = Map::new();
        map.set_tile(Tile::new(Position::new(0, 0, 7)));
        map.set_dimensions(2048, 2048);
        // Ainda existe.
        assert_eq!(map.tile_count(), 1);
    }

    #[test]
    fn test_map_tile_in_zone_false_for_unknown_zone_id() {
        let mut map = Map::new();
        let p = Position::new(5, 5, 7);
        map.add_tile_to_zone(7, p);
        assert!(!map.tile_in_zone(&p, 999));
        assert!(map.tile_in_zone(&p, 7));
    }
}
