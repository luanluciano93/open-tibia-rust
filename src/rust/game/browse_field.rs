//! The window with the items of a tile ("Browse Field").
//!
//! C++ side: `Game::playerBrowseField` and `Container::createBrowseField`. The
//! window is a copy: what is done to a slot of it is done to the tile.

use crate::game::game::{GameWorld, PlayerToWorldMessage};
use crate::game::movement::MESSAGE_FAILURE;
use crate::game::npc_events::position_to_lua;
use crate::game::use_target;
use crate::items::container::Container;
use crate::items::item::Item;
use crate::items::item_type::get_item_type;
use crate::lua::creature_events::creature_value;
use crate::lua::event_dispatch::event_callback_allows;
use crate::utils::definitions::{CreatureId, Position};
use crate::world::map::Map;
use crate::world::tile::TileItem;

/// The container behind the window; no client sees it.
pub(crate) const ITEM_BROWSE_FIELD: u16 = 470;
const BROWSE_FIELD_SIZE: u16 = 30;

/// Where the items that a browse field shows are on their tile: what can be
/// taken or opened, the last one first (C++ `Container::createBrowseField`).
fn browsed(map: &Map, position: &Position) -> Vec<usize> {
    let Some(tile) = map.get_tile(position) else { return Vec::new() };
    let shown = |item: &TileItem| {
        item.unique_id == 0
            && get_item_type(item.type_id).is_some_and(|it| {
                let wraps = it.is_wrapable() && !it.flags.block_path;
                it.is_container() || it.flags.moveable || wraps
            })
    };
    (0..tile.items.len()).rev().filter(|&index| shown(&tile.items[index])).collect()
}

/// The index on the tile of what is at an index of its browse field.
pub(crate) fn browsed_index(map: &Map, position: &Position, index: usize) -> Option<usize> {
    browsed(map, position).get(index).copied()
}

/// The items of a browse field.
pub(crate) fn browsed_items(map: &Map, position: &Position) -> Vec<Item> {
    let Some(tile) = map.get_tile(position) else { return Vec::new() };
    browsed(map, position).into_iter().map(|index| map.full_item(position, &tile.items[index])).collect()
}

impl GameWorld {
    /// C++ `Game::playerBrowseField`.
    pub(crate) fn browse_field(&mut self, player_id: CreatureId, position: Position) {
        let Some(at) = self.creatures.get(&player_id).map(|creature| creature.position) else { return };
        if at.z != position.z {
            let text = use_target::floor_message(at, position);
            return self.send_text_message(player_id, MESSAGE_FAILURE, text);
        }
        if at.x.abs_diff(position.x) > 1 || at.y.abs_diff(position.y) > 1 {
            let again = PlayerToWorldMessage::BrowseField { player_id, pos: position };
            return use_target::walk_and_then(self, player_id, position, again);
        }
        // One window for each of the tiles around.
        let cid = 0xF - ((position.x % 3) * 3 + position.y % 3) as u8;
        if self.map.read().get_tile(&position).is_none() || !self.may_browse(player_id, position) {
            return;
        }
        if self.players.get(&player_id).is_none_or(|player| player.open_containers.contains_key(&cid)) {
            return self.close_window(player_id, cid);
        }
        self.show_browse_field(player_id, cid, position);
    }

    fn may_browse(&self, player_id: CreatureId, position: Position) -> bool {
        self.lua.as_ref().is_none_or(|lua| match position_to_lua(lua, position) {
            Ok(position) => {
                event_callback_allows(lua, "playerOnBrowseField", &[creature_value(lua, Some(player_id)), position])
            }
            Err(e) => {
                tracing::error!("playerOnBrowseField: {e:?}");
                false
            }
        })
    }

    fn show_browse_field(&mut self, player_id: CreatureId, cid: u8, position: Position) {
        let mut window = Container::new(ITEM_BROWSE_FIELD.into(), BROWSE_FIELD_SIZE);
        window.items = browsed_items(&self.map.read(), &position);
        window.position = Some(position);
        let Some(player) = self.players.get_mut(&player_id) else { return };
        player.place_window(cid, window.clone());
        self.send_container_page(player_id, cid, &window);
    }

    /// The tile that a container lies on, seen from inside of it.
    pub(crate) fn browse_around(&mut self, player_id: CreatureId, cid: u8) {
        let window = self.players.get(&player_id).and_then(|player| player.open_containers.get(&cid));
        // What the player carries lies where they stand.
        let own_place = || self.creatures.get(&player_id).map(|creature| creature.position);
        let place = window.and_then(|window| if window.held_by_player { own_place() } else { window.position.or(window.lies_at) });
        let Some(position) = place else { return };
        if self.may_browse(player_id, position) {
            self.show_browse_field(player_id, cid, position);
        }
    }

    /// The tile behind a slot of a browse field, and the index of the item on it.
    pub(crate) fn browsed_place(&self, player_id: CreatureId, from: Position) -> Option<(Position, Option<usize>)> {
        let window = self.players.get(&player_id)?.open_containers.get(&from.window()?)?;
        let position = window.position.filter(|_| window.item_id == u32::from(ITEM_BROWSE_FIELD))?;
        let index = window.index_of_slot(from.z);
        Some((position, browsed(&self.map.read(), &position).get(index).copied()))
    }
}
