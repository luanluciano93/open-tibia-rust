//! Where the tiles of the map are kept.
//!
//! Tiles are grouped in sectors of 16x16, so a tile and its neighbors are close
//! in memory, and a sector is found by indexing, without a hash. Only sectors
//! with tiles exist. Same idea as the sectors of C++ `src/map/mapcache.hpp`.

use crate::utils::constants::SECTOR_SIZE;
use crate::utils::definitions::Position;
use crate::world::tile::Tile;

const SIDE: usize = SECTOR_SIZE as usize;
const SECTOR_TILES: usize = SIDE * SIDE;
/// Sectors on the side of a region, and regions on the side of a floor.
const REGION_SIDE: usize = 16;
const FLOOR_SIDE: usize = 65_536 / (SIDE * REGION_SIDE);
/// Value of an index that points nowhere.
const NONE: u32 = u32::MAX;
const NO_TILE: u16 = u16::MAX;

#[derive(Clone)]
struct Sector {
    /// Place in `tiles` of each tile, `NO_TILE` when there is none.
    places: [u16; SECTOR_TILES],
    tiles: Vec<Tile>,
}

#[derive(Clone, Default)]
pub struct TileStore {
    /// Region of each part of a floor. A floor without tiles is empty.
    floors: Vec<Vec<u32>>,
    /// Sector of each part of a region.
    regions: Vec<[u32; REGION_SIDE * REGION_SIDE]>,
    sectors: Vec<Sector>,
    count: usize,
}

/// Place in the floor, in the region and in the sector.
fn split(position: &Position) -> (usize, usize, usize) {
    let (x, y) = (usize::from(position.x), usize::from(position.y));
    let region = SIDE * REGION_SIDE;
    (
        x / region * FLOOR_SIDE + y / region,
        x / SIDE % REGION_SIDE * REGION_SIDE + y / SIDE % REGION_SIDE,
        x % SIDE * SIDE + y % SIDE,
    )
}

impl TileStore {
    fn sector_index(&self, position: &Position) -> Option<usize> {
        let (in_floor, in_region, _) = split(position);
        let region = *self.floors.get(usize::from(position.z))?.get(in_floor)?;
        let sector = self.regions.get(region as usize)?[in_region];
        (sector != NONE).then_some(sector as usize)
    }

    pub fn get(&self, position: &Position) -> Option<&Tile> {
        let sector = &self.sectors[self.sector_index(position)?];
        sector.tiles.get(usize::from(sector.places[split(position).2]))
    }

    pub fn get_mut(&mut self, position: &Position) -> Option<&mut Tile> {
        let index = self.sector_index(position)?;
        let sector = &mut self.sectors[index];
        sector.tiles.get_mut(usize::from(sector.places[split(position).2]))
    }

    fn sector_or_new(&mut self, position: &Position) -> &mut Sector {
        let (in_floor, in_region, _) = split(position);
        let z = usize::from(position.z);
        if self.floors.len() <= z {
            self.floors.resize_with(z + 1, Vec::new);
        }
        let floor = &mut self.floors[z];
        if floor.is_empty() {
            floor.resize(FLOOR_SIDE * FLOOR_SIDE, NONE);
        }
        let region = &mut floor[in_floor];
        if *region == NONE {
            *region = self.regions.len() as u32;
            self.regions.push([NONE; REGION_SIDE * REGION_SIDE]);
        }
        let sector = &mut self.regions[*region as usize][in_region];
        if *sector == NONE {
            *sector = self.sectors.len() as u32;
            self.sectors.push(Sector { places: [NO_TILE; SECTOR_TILES], tiles: Vec::new() });
        }
        &mut self.sectors[*sector as usize]
    }

    /// Put a tile in its position, in the place of the one that is there.
    pub fn insert(&mut self, tile: Tile) {
        let in_sector = split(&tile.position).2;
        let sector = self.sector_or_new(&tile.position);
        let place = usize::from(sector.places[in_sector]);
        if let Some(old) = sector.tiles.get_mut(place) {
            *old = tile;
        } else {
            sector.places[in_sector] = sector.tiles.len() as u16;
            sector.tiles.push(tile);
            self.count += 1;
        }
    }

    pub fn get_or_create(&mut self, position: Position) -> &mut Tile {
        if self.get(&position).is_none() {
            self.insert(Tile::new(position));
        }
        let sector = self.sector_or_new(&position);
        let place = usize::from(sector.places[split(&position).2]);
        &mut sector.tiles[place]
    }

    pub fn len(&self) -> usize {
        self.count
    }

    /// Every tile, sector by sector.
    pub fn iter(&self) -> impl Iterator<Item = &Tile> {
        self.sectors.iter().flat_map(|sector| &sector.tiles)
    }

    /// Give back the memory reserved for tiles that did not come.
    pub fn shrink(&mut self) {
        for sector in &mut self.sectors {
            sector.tiles.shrink_to_fit();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tile(x: u16, y: u16, z: u8, ground: u32) -> Tile {
        let mut tile = Tile::new(Position::new(x, y, z));
        tile.ground = Some(ground);
        tile
    }

    #[test]
    fn finds_each_tile_at_its_own_position() {
        let corners = [0, 1, 15, 16, 17, 255, 256, 32_000, u16::MAX - 1, u16::MAX];
        let mut store = TileStore::default();
        let mut ground = 0;
        for z in [0, 7, 15] {
            for x in corners {
                for y in corners {
                    ground += 1;
                    store.insert(tile(x, y, z, ground));
                }
            }
        }
        assert_eq!(store.len(), ground as usize);
        assert_eq!(store.iter().count(), ground as usize);
        let mut expected = 0;
        for z in [0, 7, 15] {
            for x in corners {
                for y in corners {
                    expected += 1;
                    let position = Position::new(x, y, z);
                    assert_eq!(store.get(&position).and_then(|tile| tile.ground), Some(expected));
                }
            }
        }
        for missing in [(2, 2, 7), (0, 0, 8), (0, 0, 200), (400, 400, 7)] {
            assert!(store.get(&Position::new(missing.0, missing.1, missing.2)).is_none());
        }
    }

    #[test]
    fn a_new_tile_replaces_the_old_one() {
        let mut store = TileStore::default();
        store.insert(tile(10, 10, 7, 1));
        store.insert(tile(10, 10, 7, 2));
        assert_eq!(store.len(), 1);
        assert_eq!(store.get(&Position::new(10, 10, 7)).and_then(|tile| tile.ground), Some(2));
        store.get_or_create(Position::new(10, 10, 7)).ground = Some(3);
        assert!(store.get_or_create(Position::new(11, 10, 7)).ground.is_none());
        store.shrink();
        assert_eq!(store.len(), 2);
        assert_eq!(store.get(&Position::new(10, 10, 7)).and_then(|tile| tile.ground), Some(3));
    }
}
