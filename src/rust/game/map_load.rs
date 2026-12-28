//! Maps loaded while the server runs (`Game.loadMap`): quest rooms and world
//! changes. C++ `Game::loadMap`.

use std::path::Path;

use crate::game::game::{GameWorld, WorldToPlayerMessage};
use crate::game::ground_containers;
use crate::io::otbm::load_otbm_at;
use crate::utils::constants::{MAP_MAX_CLIENT_VIEW_PORT_X, MAP_MAX_CLIENT_VIEW_PORT_Y};
use crate::utils::definitions::Position;
use crate::world::map::Map;

/// The box of the tiles of a loaded file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Area {
    from: Position,
    to: Position,
}

impl Area {
    fn of(map: &Map) -> Option<Self> {
        let mut tiles = map.tiles().map(|tile| tile.position);
        let first = tiles.next()?;
        Some(tiles.fold(Self { from: first, to: first }, |Self { from, to }, at| Self {
            from: Position::new(from.x.min(at.x), from.y.min(at.y), from.z.min(at.z)),
            to: Position::new(to.x.max(at.x), to.y.max(at.y), to.z.max(at.z)),
        }))
    }

    /// The client draws the other floors shifted, hence the extra border.
    fn is_seen_from(&self, at: Position) -> bool {
        const LAYERS: i32 = 16;
        const SURFACE: u8 = 7;
        const UNDERGROUND_VIEW: u8 = 2;
        let near = |at: u16, from: u16, to: u16, view: i32| {
            let border = view + 1 + LAYERS;
            (i32::from(from) - border..=i32::from(to) + border).contains(&i32::from(at))
        };
        let floors = if at.z > SURFACE {
            at.z - UNDERGROUND_VIEW..=(at.z + UNDERGROUND_VIEW).min(LAYERS as u8 - 1)
        } else {
            0..=SURFACE
        };
        near(at.x, self.from.x, self.to.x, MAP_MAX_CLIENT_VIEW_PORT_X)
            && near(at.y, self.from.y, self.to.y, MAP_MAX_CLIENT_VIEW_PORT_Y)
            && self.to.z >= *floors.start()
            && self.from.z <= *floors.end()
    }
}

/// Put the tiles of a file, moved by `offset`, in the place of what is there.
/// The creatures stay. `None` when the file has no tile.
pub fn load(world: &mut GameWorld, path: &Path, offset: Position) -> anyhow::Result<Option<Area>> {
    let mut part = Map::new();
    load_otbm_at(path, &mut part, offset)?;
    part.adopt_loaded_contents();
    world.decay_system.forget(|position| part.get_tile(&position).is_some());
    merge(&mut world.map.write(), &part);
    world.decay_system.add_map_items(&part);

    let windows: Vec<Position> = world
        .players
        .values()
        .flat_map(|player| player.open_containers.values().filter_map(|window| window.position))
        .filter(|position| part.get_tile(position).is_some())
        .collect();
    for position in windows {
        ground_containers::refresh_windows(world, position);
    }
    Ok(Area::of(&part))
}

fn merge(map: &mut Map, part: &Map) {
    for tile in part.tiles() {
        let position = tile.position;
        let mut tile = tile.clone();
        let mut old_items = 0;
        if let Some(old) = map.get_tile(&position) {
            tile.creatures = old.creatures.clone();
            old_items = old.items.len();
        }
        for index in tile.items.len()..old_items {
            map.tile_item_extras.remove(&(position.x, position.y, position.z, index as u16));
        }
        for index in 0..tile.items.len() as u16 {
            let key = (position.x, position.y, position.z, index);
            match part.tile_item_extras.get(&key) {
                Some(extras) => map.tile_item_extras.insert(key, extras.clone()),
                None => map.tile_item_extras.remove(&key),
            };
        }
        let items: Vec<_> = tile.items.iter().map(|entry| part.full_item(&position, entry)).collect();
        map.set_tile(tile);
        map.set_ground(&position, &items);
        map.set_floor(&position, part.floor(&position));
    }
    for (&zone, tiles) in &part.zones {
        for &(x, y, z) in tiles {
            map.add_tile_to_zone(zone, Position::new(x, y, z));
        }
    }
    map.unique_items.extend(&part.unique_items);
    map.invalidate_house_tile_index();
}

/// Show the new tiles to who can see them.
pub fn show(world: &GameWorld, area: Area) {
    for id in world.players.keys() {
        let Some(center) = world.creatures.get(id).map(|creature| creature.position) else { continue };
        if area.is_seen_from(center) {
            world.send_to_player(*id, WorldToPlayerMessage::MapDescription { center });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::items::item::Item;
    use crate::world::tile::{Tile, TileItem};

    #[test]
    fn loaded_tiles_replace_all_but_the_creatures() {
        let position = Position::new(100, 100, 7);
        let mut map = Map::new();
        let mut tile = Tile::new(position);
        tile.ground = Some(4526);
        tile.add_tile_item(TileItem::new(2000));
        tile.add_creature(1);
        map.set_tile(tile);
        let mut old = Item::new(0, 2000);
        old.tier = 3;
        map.set_ground(&position, &[old.clone(), old]);
        map.tile_item_extras.insert((100, 100, 7, 1), Default::default());

        let mut part = Map::new();
        let mut tile = Tile::new(position);
        tile.ground = Some(4527);
        part.set_tile(tile);
        let mut item = Item::new(0, 2001);
        item.tier = 5;
        part.set_ground(&position, &[item]);
        part.add_tile_to_zone(9, position);

        merge(&mut map, &part);
        let tile = map.get_tile(&position).unwrap();
        assert_eq!((tile.ground, tile.creatures.as_slice()), (Some(4527), &[1][..]));
        assert_eq!(tile.items.len(), 1);
        let item = map.full_item(&position, &tile.items[0]);
        assert_eq!((item.type_id, item.tier), (2001, 5));
        assert!(map.tile_item_extras.is_empty());
        assert_eq!(map.zones_for_tile(&position), [9]);
    }

    #[test]
    fn the_map_is_shown_to_who_is_near() {
        let area = Area { from: Position::new(200, 200, 6), to: Position::new(210, 205, 7) };
        assert!(area.is_seen_from(Position::new(205, 202, 7)));
        assert!(area.is_seen_from(Position::new(220, 202, 3)));
        assert!(!area.is_seen_from(Position::new(300, 202, 7)));
        assert!(!area.is_seen_from(Position::new(205, 202, 10)), "underground");
        assert!(area.is_seen_from(Position::new(205, 202, 9)));
    }
}
