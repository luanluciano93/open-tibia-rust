//! What a Lua `Item` stands for. C++ hands out a pointer; here the table keeps
//! how to find the item again:
//!
//! - `_item_uid`: an item of `GameWorld::items`;
//! - `_root_uid` + `_inner_id`: an item inside one of those (loot in a corpse);
//! - `_held_by` + `_held_path`: an item the player carries, and its runtime id
//!   in `_held_id` when it has one;
//! - `_item_x`, `_item_y`, `_item_z`: an item on the ground (`TileItem`, with
//!   the rest in `Map::ground_items`). `_item_floor` marks the ground itself;
//! - `_root` + `_root_path`: an item inside the container on the ground that
//!   the table `_root` stands for;
//! - `_reward_of`, `_reward` + `_reward_path`: an item in the reward chest of a
//!   player, the path starting in the reward;
//! - `_loose`: an item that is nowhere, kept as userdata in the table.
//!
//! `item.uid` is a token that `Item(uid)` understands, see [`uid`].

use mlua::prelude::*;
use mlua::AnyUserData;

use super::item_functions::push_item_ref;
use crate::creatures::player::Player;
use crate::enums::item::ItemDecayState;
use crate::game::game::{GameWorld, WorldToPlayerMessage};
use crate::game::{ground_containers, monster_death};
use crate::io::appearances::is_item_on_top;
use crate::items::item::Item;
use crate::items::item_type::get_item_type;
use crate::lua::refs::{LuaPlayerRef, LuaTileRef};
use crate::lua::world_bridge::{with_world, with_world_mut};
use crate::game::browse_field::ITEM_BROWSE_FIELD;
use crate::game::container_windows::{ITEM_LOCKER, ITEM_REWARD_CHEST};
use crate::utils::definitions::Position;
use crate::world::map::Map;

pub enum Place {
    World(u32),
    Inside { root: u32, id: u32 },
    Held { player: u32, path: Vec<u16>, id: u32 },
    Ground { position: Position, stack: Option<usize> },
    Floor(Position),
    InGround { position: Position, stack: Option<usize>, root_type: u16, path: Vec<u16> },
    Reward { player: u32, reward: i64, path: Vec<u16> },
    /// `path` starts at the locker.
    Depot { player: u32, path: Vec<u16>, id: u32 },
    Loose(AnyUserData),
}

/// Every key that says where an item is.
const PLACE_KEYS: [&str; 19] = [
    "_item_uid", "_root_uid", "_inner_id", "_held_by", "_held_path", "_held_id", "_item_x",
    "_item_y", "_item_z", "_item_stack", "_item_floor", "_root", "_root_path",
    "_reward_of", "_reward", "_reward_path", "_depot_of", "_depot_path", "_depot_id",
];

pub fn place(table: &LuaTable) -> Option<Place> {
    if let Ok(uid) = table.raw_get::<u32>("_item_uid") {
        return Some(Place::World(uid));
    }
    if let (Ok(root), Ok(id)) = (table.raw_get("_root_uid"), table.raw_get("_inner_id")) {
        return Some(Place::Inside { root, id });
    }
    if let (Ok(player), Ok(path)) = (table.raw_get("_held_by"), table.raw_get("_held_path")) {
        let id = table.raw_get("_held_id").unwrap_or(0);
        return Some(Place::Held { player, path, id });
    }
    if let (Ok(root), Ok(path)) = (table.raw_get::<LuaTable>("_root"), table.raw_get("_root_path")) {
        let root_type = root.raw_get("_item_type_id").ok()?;
        return match place(&root)? {
            Place::Ground { position, stack } => {
                Some(Place::InGround { position, stack, root_type, path })
            }
            _ => None,
        };
    }
    if let (Ok(player), Ok(path)) = (table.raw_get("_reward_of"), table.raw_get("_reward_path")) {
        return Some(Place::Reward { player, reward: table.raw_get("_reward").ok()?, path });
    }
    if let (Ok(player), Ok(path)) = (table.raw_get("_depot_of"), table.raw_get("_depot_path")) {
        return Some(Place::Depot { player, path, id: table.raw_get("_depot_id").unwrap_or(0) });
    }
    if let Ok(item) = table.raw_get::<AnyUserData>("_loose") {
        return Some(Place::Loose(item));
    }
    let position = Position {
        x: table.raw_get("_item_x").ok()?,
        y: table.raw_get("_item_y").ok()?,
        z: table.raw_get("_item_z").ok()?,
    };
    if table.raw_get("_item_floor").unwrap_or(false) {
        return Some(Place::Floor(position));
    }
    let stack = table.raw_get::<usize>("_item_stack").ok();
    (position.x != 0xFFFF).then_some(Place::Ground { position, stack })
}

/// Two references of one item (C++ compares the pointers).
pub fn same(a: &LuaTable, b: &LuaTable) -> bool {
    let type_id = |table: &LuaTable| table.raw_get::<u16>("_item_type_id").ok();
    let index = |position: &Position, stack| {
        let type_id = type_id(a).unwrap_or(0);
        with_world(|world| index_on_tile(&world.map.read(), position, type_id, stack))
    };
    match (place(a), place(b)) {
        (Some(Place::World(a)), Some(Place::World(b))) => a == b,
        (Some(Place::Inside { root: a, id }), Some(Place::Inside { root: b, id: other })) => {
            a == b && id == other
        }
        (
            Some(Place::Held { player: owner, path, .. }),
            Some(Place::Held { player: other, path: other_path, .. }),
        ) => owner == other && path == other_path && type_id(a) == type_id(b),
        (
            Some(Place::Ground { position, stack }),
            Some(Place::Ground { position: other, stack: other_stack }),
        ) => {
            position == other
                && type_id(a) == type_id(b)
                && index(&position, stack) == index(&position, other_stack)
        }
        (Some(Place::Floor(a)), Some(Place::Floor(b))) => a == b,
        (
            Some(Place::InGround { position, path, .. }),
            Some(Place::InGround { position: other, path: other_path, .. }),
        ) => position == other && path == other_path && type_id(a) == type_id(b),
        (
            Some(Place::Reward { player, reward, path }),
            Some(Place::Reward { player: other, reward: other_reward, path: other_path }),
        ) => player == other && reward == other_reward && path == other_path,
        (
            Some(Place::Depot { player, path, id }),
            Some(Place::Depot { player: other, path: other_path, id: other_id }),
        ) => player == other && id == other_id && path == other_path,
        (Some(Place::Loose(a)), Some(Place::Loose(b))) => a.to_pointer() == b.to_pointer(),
        _ => false,
    }
}

/// The path of a held item now: the inventory may have changed under it.
fn held_now(player: &Player, path: &[u16], type_id: u16, id: u32) -> Option<Vec<u16>> {
    let there = player.held_item(path, type_id).filter(|item| id == 0 || item.id == id);
    if there.is_some() || id == 0 {
        return there.map(|_| path.to_vec());
    }
    player.held_path_of(id)
}

/// The way to an item of the depot now.
fn stored_now(player: &Player, path: &[u16], id: u32) -> Option<Vec<u16>> {
    match player.depot_item(path) {
        Some(item) if item.id == id => Some(path.to_vec()),
        _ => player.depot_path_of(id),
    }
}

/// Where in the inventory of this player the item is.
pub fn held_by(table: &LuaTable, player_id: u32) -> Option<Vec<u16>> {
    let Place::Held { player, path, id } = place(table)? else { return None };
    let type_id = table.raw_get::<u16>("_item_type_id").ok()?;
    let holder = || with_world(|world| held_now(world.players.get(&player)?, &path, type_id, id));
    (player == player_id).then(holder).flatten().flatten()
}

fn at_path<'a>(mut item: &'a Item, path: &[u16]) -> Option<&'a Item> {
    for index in path {
        item = item.container.as_ref()?.items.get(usize::from(*index))?;
    }
    Some(item)
}

/// Change the item at a path inside `root`, or take it when `change` says no.
fn change_at_path(
    root: &mut Item,
    path: &[u16],
    type_id: u16,
    change: impl FnOnce(&mut Item) -> bool,
) -> bool {
    let Some((last, parents)) = path.split_last() else {
        return false;
    };
    let mut parent = root;
    for index in parents {
        let Some(next) =
            parent.container.as_mut().and_then(|c| c.items.get_mut(usize::from(*index)))
        else {
            return false;
        };
        parent = next;
    }
    let Some(items) = parent.container.as_mut().map(|container| &mut container.items) else {
        return false;
    };
    let last = usize::from(*last);
    let Some(item) = items.get_mut(last).filter(|item| item.type_id == type_id) else {
        return false;
    };
    if !change(item) {
        items.remove(last);
    }
    true
}

/// Index of a ground item on its tile: where it was, or the first of its type.
pub fn index_on_tile(map: &Map, position: &Position, type_id: u16, stack: Option<usize>) -> Option<usize> {
    let items = &map.get_tile(position)?.items;
    stack
        .filter(|index| items.get(*index).is_some_and(|item| item.type_id == type_id))
        .or_else(|| items.iter().position(|item| item.type_id == type_id))
}

fn find_inside(items: &[Item], id: u32) -> Option<&Item> {
    items.iter().find_map(|item| {
        if item.id == id {
            return Some(item);
        }
        item.container.as_ref().and_then(|c| find_inside(&c.items, id))
    })
}

fn find_inside_mut(items: &mut [Item], id: u32) -> Option<&mut Item> {
    items.iter_mut().find_map(|item| {
        if item.id == id {
            return Some(item);
        }
        item.container.as_mut().and_then(|c| find_inside_mut(&mut c.items, id))
    })
}

fn take_inside(items: &mut Vec<Item>, id: u32) -> bool {
    if let Some(index) = items.iter().position(|item| item.id == id) {
        items.remove(index);
        return true;
    }
    items
        .iter_mut()
        .any(|item| item.container.as_mut().is_some_and(|c| take_inside(&mut c.items, id)))
}

/// Read the item. `None` when the table has no `Item` behind it.
pub fn read<T>(table: &LuaTable, read: impl FnOnce(&Item) -> Option<T>) -> Option<T> {
    let place = place(table)?;
    if let Place::Loose(item) = &place {
        return item.borrow::<Item>().ok().and_then(|item| read(&item));
    }
    let type_id = table.raw_get::<u16>("_item_type_id").unwrap_or(0);
    with_world(|world| {
        let item = match &place {
            Place::World(uid) => world.items.get(uid),
            Place::Inside { root, id } => {
                let root = world.items.get(root)?.container.as_ref()?;
                find_inside(&root.items, *id)
            }
            Place::Held { player, path, id } => {
                let player = world.players.get(player)?;
                player.item_at(&held_now(player, path, type_id, *id)?)
            }
            Place::Ground { position, stack } => {
                let map = world.map.read();
                let index = index_on_tile(&map, position, type_id, *stack)?;
                let item = map.full_item(position, &map.get_tile(position)?.items[index]);
                drop(map);
                return read(&item);
            }
            Place::Floor(position) => {
                let item = world.map.read().floor(position)?;
                return read(&item);
            }
            Place::InGround { position, stack, root_type, path } => {
                let map = world.map.read();
                let index = index_on_tile(&map, position, *root_type, *stack)?;
                let root = map.full_item(position, &map.get_tile(position)?.items[index]);
                drop(map);
                return at_path(&root, path).filter(|item| item.type_id == type_id).and_then(read);
            }
            Place::Reward { player, reward, path } => {
                let reward = world.players.get(player)?.reward(*reward)?;
                at_path(reward, path).filter(|item| item.type_id == type_id)
            }
            Place::Depot { player, path, id } => {
                let player = world.players.get(player)?;
                player.depot_item(&stored_now(player, path, *id)?)
            }
            Place::Loose(_) => None,
        };
        item.and_then(read)
    })
    .flatten()
}

/// The item as it is now. One that is gone is still known by its type.
pub fn snapshot(table: &LuaTable) -> Item {
    read(table, |item| Some(item.clone())).unwrap_or_else(|| {
        let type_id = table.raw_get("_item_type_id").unwrap_or(0);
        Item::from_type(type_id, table.raw_get("_item_count").unwrap_or(1))
    })
}

/// The item belongs to no tile, container or player (C++ `VirtualCylinder`).
pub fn is_loose(table: &LuaTable) -> bool {
    !is_removed(table) && matches!(place(table), Some(Place::Loose(_) | Place::World(_)))
}

pub fn is_removed(table: &LuaTable) -> bool {
    table.raw_get("_removed").unwrap_or(false)
}

/// Change the item; returns false when there is no `Item` behind the table.
pub fn change(table: &LuaTable, change: impl FnOnce(&mut Item)) -> bool {
    change_or_take(table, false, |item| {
        change(item);
        true
    })
}

/// Change the type or the count of the item, or take it away when `change`
/// returns false.
pub fn reshape(table: &LuaTable, change: impl FnOnce(&mut Item) -> bool) -> bool {
    let mut kept = true;
    let found = change_or_take(table, true, |item| {
        kept = change(item);
        kept
    });
    if found && !kept {
        let _ = table.raw_set("_removed", true);
    }
    found
}

/// Take the item from wherever it is and hand it over. The table keeps standing
/// for it, as something that is nowhere.
pub fn detach(table: &LuaTable) -> Option<Item> {
    if is_removed(table) {
        return None;
    }
    let mut taken = None;
    change_or_take(table, true, |item| {
        taken = Some(item.clone());
        false
    });
    let mut item = taken?;
    item.ground_slot = 0;
    let _ = table.raw_set("_removed", true);
    Some(item)
}

/// Point the table at an item that was put somewhere.
fn settle(table: &LuaTable) -> LuaResult<()> {
    for key in PLACE_KEYS {
        table.raw_set(key, LuaNil)?;
    }
    table.raw_set("_loose", LuaNil)?;
    table.raw_set("_removed", LuaNil)
}

/// The table stands for the item at an index of a tile.
pub fn settle_on_ground(table: &LuaTable, position: Position, stack: Option<usize>) -> LuaResult<()> {
    settle(table)?;
    table.raw_set("_item_x", position.x)?;
    table.raw_set("_item_y", position.y)?;
    table.raw_set("_item_z", position.z)?;
    table.raw_set("_item_stack", stack)
}

/// The table stands for an item the player carries.
pub fn settle_held(table: &LuaTable, player: u32, path: Vec<u16>, id: u32) -> LuaResult<()> {
    settle(table)?;
    table.raw_set("_held_by", player)?;
    table.raw_set("_held_path", path)?;
    table.raw_set("_held_id", id)
}

/// Change a ground item, keeping its place, or take it off the tile. Returns
/// its new index.
fn change_on_ground(
    world: &mut GameWorld,
    position: Position,
    type_id: u16,
    stack: Option<usize>,
    change: impl FnOnce(&mut Item) -> bool,
) -> Option<usize> {
    let mut map = world.map.write();
    let mut index = index_on_tile(&map, &position, type_id, stack)?;
    let entry = map.get_tile(&position)?.items[index].clone();
    let mut item = map.full_item(&position, &entry);
    let had_contents = item.container.is_some();
    let old_uid = item.unique_id;
    let keep = change(&mut item);
    map.ground_items.remove(&position, entry.slot);
    if item.unique_id != old_uid {
        map.unique_items.remove(&old_uid);
        if item.unique_id != 0 {
            map.unique_items.insert(item.unique_id, position);
        }
    }
    let mut reshaped = !keep;
    if keep {
        let changed = map.tile_item_of(&position, &item);
        reshaped = (changed.type_id, changed.subtype) != (entry.type_id, entry.subtype);
        let tile = map.get_tile_mut(&position)?;
        if is_item_on_top(entry.type_id) == is_item_on_top(changed.type_id) {
            tile.items[index] = changed;
        } else {
            // Between the items above and below the creatures the order changes.
            tile.items.remove(index);
            index = tile.add_tile_item(changed);
        }
    } else {
        map.get_tile_mut(&position)?.items.remove(index);
    }
    drop(map);
    if !keep || item.type_id != type_id {
        world.decay_system.remove_decay(position, stack.unwrap_or(index), type_id);
        if keep {
            world.decay_system.add_decay_for_item(position, index, &item);
        }
    }
    if reshaped {
        monster_death::show_tile(world, position);
    }
    if had_contents || item.container.is_some() {
        ground_containers::refresh_windows(world, position);
    }
    Some(index)
}

/// `reshaped` says the change can alter what the player wears or weighs.
fn change_or_take(
    table: &LuaTable,
    reshaped: bool,
    change: impl FnOnce(&mut Item) -> bool,
) -> bool {
    let Some(place) = place(table).filter(|_| !is_removed(table)) else {
        return false;
    };
    let type_id = table.raw_get::<u16>("_item_type_id").unwrap_or(0);
    let mut after = None;
    let change = |item: &mut Item| {
        let keep = change(item);
        after = Some((item.type_id, item.count));
        keep
    };
    let mut new_stack = None;
    let changed = if let Place::Loose(item) = &place {
        item.borrow_mut::<Item>().map(|mut item| change(&mut item)).is_ok()
    } else {
        with_world_mut(|world| {
            change_in_world(world, &place, type_id, reshaped, change, &mut new_stack)
        })
        .unwrap_or(false)
    };
    if let Some((type_id, count)) = after {
        let _ = table.raw_set("_item_type_id", type_id);
        let _ = table.raw_set("_item_count", count);
    }
    if new_stack.is_some() {
        let _ = table.raw_set("_item_stack", new_stack);
    }
    changed
}

fn change_in_world(
    world: &mut GameWorld,
    place: &Place,
    type_id: u16,
    reshaped: bool,
    change: impl FnOnce(&mut Item) -> bool,
    new_stack: &mut Option<usize>,
) -> bool {
    match place {
        Place::World(uid) => {
            let keep = world.items.get_mut(uid).map(change);
            if keep == Some(false) {
                world.items.remove(uid);
            }
            keep.is_some()
        }
        Place::Inside { root, id } => {
            let Some(root) = world.items.get_mut(root).and_then(|i| i.container.as_mut()) else {
                return false;
            };
            let keep = find_inside_mut(&mut root.items, *id).map(change);
            if keep == Some(false) {
                take_inside(&mut root.items, *id);
            }
            keep.is_some()
        }
        Place::Held { player: player_id, path, id } => {
            let apply = |player: &mut Player| {
                let Some(path) = held_now(player, path, type_id, *id) else {
                    return false;
                };
                player.change_held_item(&path, type_id, change)
            };
            if reshaped {
                return world.change_carried(*player_id, apply).unwrap_or(false);
            }
            let changed = world.players.get_mut(player_id).is_some_and(apply);
            if changed {
                refresh_held(world, *player_id, path);
            }
            changed
        }
        Place::Ground { position, stack } => {
            *new_stack = change_on_ground(world, *position, type_id, *stack, change);
            new_stack.is_some()
        }
        Place::Floor(position) => {
            let Some(mut item) = world.map.read().floor(position) else {
                return false;
            };
            let old_uid = item.unique_id;
            let item = change(&mut item).then_some(item);
            let shows = item.as_ref().map(|item| item.type_id) != Some(type_id);
            {
                let mut map = world.map.write();
                let new_uid = item.as_ref().map_or(0, |item| item.unique_id);
                if new_uid != old_uid {
                    map.unique_items.remove(&old_uid);
                    if new_uid != 0 {
                        map.unique_items.insert(new_uid, *position);
                    }
                }
                map.set_floor(position, item);
            }
            if shows {
                monster_death::show_tile(world, *position);
            }
            true
        }
        Place::InGround { position, stack, root_type, path } => {
            let mut changed = false;
            change_on_ground(world, *position, *root_type, *stack, |root| {
                changed = change_at_path(root, path, type_id, change);
                true
            });
            changed
        }
        Place::Reward { player: player_id, reward, path } => {
            let Some(player) = world.players.get_mut(player_id) else { return false };
            let changed = if path.is_empty() {
                let keep = player.reward_mut(*reward).map(change);
                if keep == Some(false) {
                    player.rewards.retain(|item| crate::game::rewards::id_of(item) != *reward);
                }
                keep.is_some()
            } else {
                player.reward_mut(*reward).is_some_and(|root| change_at_path(root, path, type_id, change))
            };
            if changed {
                world.send_depot_windows(*player_id);
            }
            changed
        }
        Place::Depot { player: player_id, path, id } => {
            let Some(player) = world.players.get_mut(player_id) else { return false };
            let changed = stored_now(player, path, *id).is_some_and(|path| player.change_depot_item(&path, change));
            if changed {
                world.send_depot_windows(*player_id);
            }
            changed
        }
        Place::Loose(_) => false,
    }
}

fn refresh_held(world: &mut GameWorld, player_id: u32, path: &[u16]) {
    if let [slot] = path {
        let item = world
            .players
            .get(&player_id)
            .and_then(|player| player.inventory.get(usize::from(*slot)).cloned().flatten());
        let message = WorldToPlayerMessage::InventoryUpdate { slot: *slot as u8, item };
        world.send_to_player(player_id, message);
    } else {
        world.refresh_held_windows(player_id);
    }
}

/// Where a decay runs: only what lies on the ground changes with time.
fn ground_place(table: &LuaTable) -> Option<(Position, usize, u16)> {
    let type_id = table.raw_get("_item_type_id").ok()?;
    let Some(Place::Ground { position, stack }) = place(table).filter(|_| !is_removed(table)) else {
        return None;
    };
    let index = with_world(|world| index_on_tile(&world.map.read(), &position, type_id, stack));
    index.flatten().map(|index| (position, index, type_id))
}

/// Milliseconds left until the item decays, `None` when it is not decaying.
pub fn time_left(table: &LuaTable) -> Option<i64> {
    let (position, index, type_id) = ground_place(table)?;
    let seconds = with_world(|world| world.decay_system.time_left(position, index, type_id));
    seconds.flatten().map(|seconds| i64::from(seconds) * 1000)
}

/// C++ `Item::startDecaying`. `target` and `seconds` replace those of the type.
pub fn start_decay(table: &LuaTable, target: Option<i32>, seconds: Option<u32>) {
    let restart = target.is_some() || seconds.is_some();
    let Some((position, index, type_id)) = ground_place(table) else {
        change(table, |item| {
            item.decay_state = ItemDecayState::Pending;
            if let Some(seconds) = seconds {
                item.duration = seconds.saturating_mul(1000).min(i32::MAX as u32) as i32;
            }
        });
        return;
    };
    let unique = read(table, |item| Some(item.unique_id != 0)).unwrap_or(false);
    let kind = get_item_type(type_id);
    let target = target.unwrap_or_else(|| kind.map_or(-1, |kind| kind.decay_to));
    let seconds = seconds.unwrap_or_else(|| kind.map_or(0, |kind| kind.decay_time));
    if unique || target < 0 || seconds == 0 {
        return;
    }
    with_world_mut(|world| {
        if world.decay_system.time_left(position, index, type_id).is_some() {
            if !restart {
                return;
            }
            world.decay_system.remove_decay(position, index, type_id);
        }
        let target = u16::try_from(target).ok().filter(|target| *target > 0);
        world.decay_system.schedule_decay(position, Some(index), type_id, target, seconds);
    });
}

pub fn stop_decay(table: &LuaTable) {
    change(table, |item| item.decay_state = ItemDecayState::Stopping);
    if let Some((position, index, type_id)) = ground_place(table) {
        with_world_mut(|world| world.decay_system.remove_decay(position, index, type_id));
    }
}

/// What holds the item: C++ `Item::getParent`, or `getTopParent` with `top`.
pub fn parent(lua: &Lua, table: &LuaTable, top: bool) -> LuaResult<LuaValue> {
    let tile = |position: Position| {
        let Position { x, y, z } = position;
        lua.create_userdata(LuaTileRef { x, y, z })?.into_lua(lua)
    };
    if is_removed(table) {
        return Ok(LuaNil);
    }
    match place(table) {
        None => Ok(LuaNil),
        Some(Place::Ground { position, .. } | Place::Floor(position)) => tile(position),
        Some(Place::InGround { position, .. }) if top => tile(position),
        Some(Place::InGround { path, .. }) => {
            let root: LuaTable = table.raw_get("_root")?;
            match path.split_last() {
                Some((_, rest)) if !rest.is_empty() => {
                    let item = read(&root, |root| at_path(root, rest).map(ChildItem::from));
                    item.map_or(Ok(LuaNil), |item| child(lua, &root, rest, &item))
                }
                _ => Ok(LuaValue::Table(root)),
            }
        }
        Some(Place::Held { player, path, id }) => {
            let type_id = table.raw_get("_item_type_id")?;
            let path = with_world(|world| held_now(world.players.get(&player)?, &path, type_id, id));
            match path.flatten().as_deref().and_then(<[u16]>::split_last) {
                Some((_, rest)) if !rest.is_empty() && !top => push_held(lua, player, rest),
                Some(_) => lua.create_userdata(LuaPlayerRef(player))?.into_lua(lua),
                None => Ok(LuaNil),
            }
        }
        Some(Place::Reward { player, reward, path }) if !top && !path.is_empty() => {
            push_reward(lua, player, reward, &path[..path.len() - 1])
        }
        Some(Place::Reward { player, .. }) => lua.create_userdata(LuaPlayerRef(player))?.into_lua(lua),
        Some(Place::Depot { player, path, id }) => {
            let path = with_world(|world| stored_now(world.players.get(&player)?, &path, id)).flatten();
            match path.as_deref().and_then(<[u16]>::split_last) {
                Some((_, holder)) if holder.len() > 1 && !top => push_stored(lua, player, holder),
                Some(_) => push_item_ref(lua, None, ITEM_LOCKER, None, None, 1),
                None => Ok(LuaNil),
            }
        }
        Some(Place::Inside { root, id }) if !top => {
            let holder = with_world(|world| {
                holder_of(world.items.get(&root)?, id).map(ChildItem::from)
            });
            let Some(holder) = holder.flatten() else {
                return Ok(LuaNil);
            };
            let value = push_item_ref(lua, Some(root), holder.type_id, None, None, holder.count)?;
            match &value {
                LuaValue::Table(table) if holder.id != root => child(lua, table, &[], &holder),
                _ => Ok(value),
            }
        }
        // C++ answers `true` for what is in no cylinder.
        Some(Place::Inside { .. } | Place::World(_) | Place::Loose(_)) => Ok(LuaValue::Boolean(true)),
    }
}

fn holder_of(item: &Item, id: u32) -> Option<&Item> {
    let items = &item.container.as_ref()?.items;
    if items.iter().any(|inner| inner.id == id) {
        return Some(item);
    }
    items.iter().find_map(|inner| holder_of(inner, id))
}

/// Position of the item, or of who carries it. C++ gives this far corner for
/// what is nowhere.
pub fn position(table: &LuaTable) -> Position {
    const NOWHERE: Position = Position { x: 0xFFFF, y: 0xFFFF, z: 0xFF };
    match place(table) {
        Some(Place::Ground { position, .. } | Place::Floor(position)) => position,
        Some(Place::InGround { position, .. }) => position,
        Some(Place::Held { player, .. } | Place::Reward { player, .. } | Place::Depot { player, .. }) => {
            with_world(|world| world.creatures.get(&player).map(|creature| creature.position))
                .flatten()
                .unwrap_or(NOWHERE)
        }
        _ => NOWHERE,
    }
}

/// Put the item somewhere else (C++ `Game::internalMoveItem`). `None` when the
/// destination does not exist.
pub fn move_to(item: &LuaTable, destination: &LuaValue) -> LuaResult<Option<bool>> {
    if let LuaValue::Table(container) = destination {
        if container.raw_get::<u16>("_item_type_id").is_ok() {
            return put_inside(item, container, false);
        }
    }
    let userdata = destination.as_userdata();
    if let Some(player) = userdata.and_then(|data| data.borrow::<LuaPlayerRef>().ok()) {
        return give_to(item, player.0, 0).map(Some);
    }
    let tile = userdata.and_then(|data| data.borrow::<LuaTileRef>().ok());
    let position = match tile {
        Some(tile) => Position { x: tile.x, y: tile.y, z: tile.z },
        None => match super::item_functions::position_from_value(destination) {
            Ok(position) => position,
            Err(_) => return Ok(None),
        },
    };
    let exists = with_world(|world| world.map.read().get_tile(&position).is_some());
    if exists != Some(true) {
        return Ok(None);
    }
    if matches!(place(item), Some(Place::Ground { position: at, .. }) if at == position) {
        return Ok(Some(true));
    }
    let Some(moved) = detach(item) else {
        return Ok(None);
    };
    drop_on(item, position, &moved)?;
    Ok(Some(true))
}

/// Leave a detached item on a tile, with the table following it.
pub fn drop_on(table: &LuaTable, position: Position, item: &Item) -> LuaResult<()> {
    let stack = with_world_mut(|world| {
        let stack = monster_death::place_on_ground(world, position, item);
        monster_death::show_tile(world, position);
        stack
    });
    settle_on_ground(table, position, stack.flatten())
}

/// Put the item in a container. `None` when one of them does not exist.
pub fn put_inside(
    item: &LuaTable,
    container: &LuaTable,
    no_limit: bool,
) -> LuaResult<Option<bool>> {
    let candidate = snapshot(item);
    let fits = read(container, |target| {
        target.container.as_ref()?;
        Some(super::item_container::add(&mut target.clone(), candidate, no_limit).is_ok())
    });
    let Some(fits) = fits else {
        return Ok(None);
    };
    if !fits || same(item, container) {
        return Ok(Some(false));
    }
    let Some(mut moved) = detach(item) else {
        return Ok(None);
    };
    let id = with_world(|world| world.next_item_id()).unwrap_or(0);
    moved.id = id;
    let mut merged = false;
    let done = change_or_take(container, true, |target| {
        merged = matches!(super::item_container::add(target, moved, no_limit), Ok(None));
        true
    });
    if done && !merged {
        settle(item)?;
        point_inside(item, container, &[0], id)?;
    }
    Ok(Some(done))
}

/// Hand the item to a player, in a slot or (0) wherever it fits.
pub fn give_to(item: &LuaTable, player_id: u32, slot: usize) -> LuaResult<bool> {
    let candidate = snapshot(item);
    let fits = with_world(|world| {
        let mut player = world.players.get(&player_id)?.clone();
        Some(player.add_carried_item_to(slot, candidate).is_ok())
    });
    if fits.flatten() != Some(true) {
        return Ok(false);
    }
    let Some(mut moved) = detach(item) else {
        return Ok(false);
    };
    let path = with_world_mut(|world| {
        let id = world.next_item_id();
        moved.id = id;
        world.change_carried(player_id, |player| {
            if let Err(refused) = player.add_carried_item_to(slot, moved) {
                player.floor_drops.push(refused.item);
            }
        });
        world.players.get(&player_id).and_then(|player| player.held_path_of(id)).map(|path| (path, id))
    });
    if let Some((path, id)) = path.flatten() {
        settle_held(item, player_id, path, id)?;
    }
    Ok(true)
}

/// The reference of an item inside the container `table` stands for, `path`
/// being the way to it. Without a way back to it, only its type and count.
pub fn child(lua: &Lua, table: &LuaTable, path: &[u16], item: &ChildItem) -> LuaResult<LuaValue> {
    let child = new_table(lua, item.type_id, item.count)?;
    if !point_inside(&child, table, path, item.id)? {
        return push_loose(lua, Item::from_type(item.type_id, item.count));
    }
    Ok(LuaValue::Table(child))
}

/// Make `child` stand for what is at `path` inside `table`.
fn point_inside(child: &LuaTable, table: &LuaTable, path: &[u16], id: u32) -> LuaResult<bool> {
    let below = |parent: &[u16]| [parent, path].concat();
    match place(table) {
        Some(Place::World(root) | Place::Inside { root, .. }) if id != 0 => {
            child.raw_set("_root_uid", root)?;
            child.raw_set("_inner_id", id)?;
        }
        Some(Place::Held { player, path: parent, .. }) if !path.is_empty() => {
            let path = below(&parent);
            let id = if id == 0 { identify(player, &path).map_or(0, |item| item.id) } else { id };
            child.raw_set("_held_by", player)?;
            child.raw_set("_held_path", path)?;
            child.raw_set("_held_id", id)?;
        }
        Some(Place::Ground { .. }) if !path.is_empty() => {
            child.raw_set("_root", table)?;
            child.raw_set("_root_path", path)?;
        }
        Some(Place::InGround { path: parent, .. }) if !path.is_empty() => {
            child.raw_set("_root", table.raw_get::<LuaTable>("_root")?)?;
            child.raw_set("_root_path", below(&parent))?;
        }
        Some(Place::Reward { player, reward, path: parent }) if !path.is_empty() => {
            settle_reward(child, player, reward, &below(&parent))?;
        }
        Some(Place::Depot { player, path: parent, .. }) if !path.is_empty() => {
            let path = below(&parent);
            let Some(item) = identify_stored(player, &path) else { return Ok(false) };
            settle_stored(child, player, path, item.id)?;
        }
        _ => return Ok(false),
    }
    Ok(true)
}

fn settle_reward(table: &LuaTable, player: u32, reward: i64, path: &[u16]) -> LuaResult<()> {
    table.raw_set("_reward_of", player)?;
    table.raw_set("_reward", reward)?;
    table.raw_set("_reward_path", path)
}

/// What is at `path` in a reward of the player, nil when there is nothing.
pub fn push_reward(lua: &Lua, player: u32, reward: i64, path: &[u16]) -> LuaResult<LuaValue> {
    let item = with_world(|world| at_path(world.players.get(&player)?.reward(reward)?, path).map(ChildItem::from));
    let Some(item) = item.flatten() else { return Ok(LuaNil) };
    let table = new_table(lua, item.type_id, item.count)?;
    settle_reward(&table, player, reward, path)?;
    Ok(LuaValue::Table(table))
}

fn settle_stored(table: &LuaTable, player: u32, path: Vec<u16>, id: u32) -> LuaResult<()> {
    table.raw_set("_depot_of", player)?;
    table.raw_set("_depot_path", path)?;
    table.raw_set("_depot_id", id)
}

/// The same as [`identify`] for what is in the depot.
fn identify_stored(player_id: u32, path: &[u16]) -> Option<ChildItem> {
    with_world_mut(|world| {
        let id = world.next_item_id();
        let player = world.players.get_mut(&player_id)?;
        if player.depot_item(path)?.id == 0 {
            player.change_depot_item(path, |item| {
                item.id = id;
                true
            });
            player.refresh_depot_windows();
        }
        player.depot_item(path).map(ChildItem::from)
    })
    .flatten()
}

/// What is in the depot of the player, by the way from the locker.
fn push_stored(lua: &Lua, player: u32, path: &[u16]) -> LuaResult<LuaValue> {
    let Some(item) = identify_stored(player, path) else { return Ok(LuaNil) };
    let table = new_table(lua, item.type_id, item.count)?;
    settle_stored(&table, player, path.to_vec(), item.id)?;
    Ok(LuaValue::Table(table))
}

/// What the reference of an item inside a container shows of it.
pub struct ChildItem {
    pub id: u32,
    pub type_id: u16,
    pub count: u16,
}

impl From<&Item> for ChildItem {
    fn from(item: &Item) -> Self {
        Self { id: item.id, type_id: item.type_id, count: item.count }
    }
}

/// A reference that does not say yet where its item is.
pub fn new_table(lua: &Lua, type_id: u16, count: u16) -> LuaResult<LuaTable> {
    let table = lua.create_table()?;
    table.raw_set("_type", "Item")?;
    table.raw_set("_item_type_id", type_id)?;
    table.raw_set("_item_count", count.max(1))?;
    table.set_metatable(lua.named_registry_value("__item_mt")?);
    Ok(table)
}

/// An item that is nowhere, kept by its reference.
pub fn push_loose(lua: &Lua, item: Item) -> LuaResult<LuaValue> {
    let table = new_table(lua, item.type_id, item.count)?;
    table.raw_set("_loose", lua.create_any_userdata(item)?)?;
    Ok(LuaValue::Table(table))
}

/// The ground of a tile as an `Item`, nil when it has none.
pub fn push_floor(lua: &Lua, position: Position) -> LuaResult<LuaValue> {
    let Some(floor) = with_world(|world| world.map.read().floor(&position)).flatten() else {
        return Ok(LuaNil);
    };
    let table = new_table(lua, floor.type_id, floor.count)?;
    settle_on_ground(&table, position, None)?;
    table.raw_set("_item_floor", true)?;
    Ok(LuaValue::Table(table))
}

/// The item at an index of a tile, nil when there is none.
pub fn push_ground(lua: &Lua, position: Position, index: usize) -> LuaResult<LuaValue> {
    let item = with_world(|world| {
        let map = world.map.read();
        let entry = map.get_tile(&position)?.items.get(index)?;
        let item = map.full_item(&position, entry);
        Some((item.type_id, item.count))
    });
    let Some((type_id, count)) = item.flatten() else {
        return Ok(LuaNil);
    };
    let table = new_table(lua, type_id, count)?;
    settle_on_ground(&table, position, Some(index))?;
    Ok(LuaValue::Table(table))
}

/// What the player carries at `path`. It gets a runtime id, by which it is
/// found again after what comes and goes around it has moved it.
fn identify(player_id: u32, path: &[u16]) -> Option<ChildItem> {
    with_world_mut(|world| {
        let id = world.next_item_id();
        let player = world.players.get_mut(&player_id)?;
        if player.item_at(path)?.id == 0 {
            player.store_open_windows();
            player.change_item_at(path, |item| item.id = id);
            player.reload_open_windows();
        }
        player.item_at(path).map(ChildItem::from)
    })
    .flatten()
}

/// The item a player carries at `path`, nil when there is none.
pub fn push_held(lua: &Lua, player_id: u32, path: &[u16]) -> LuaResult<LuaValue> {
    let Some(item) = identify(player_id, path) else {
        return Ok(LuaNil);
    };
    let table = new_table(lua, item.type_id, item.count)?;
    settle_held(&table, player_id, path.to_vec(), item.id)?;
    Ok(LuaValue::Table(table))
}

/// The item of an event: `position` is where the client says it is, on the
/// ground or (x = 0xFFFF) with `owner`.
pub fn push_at(lua: &Lua, owner: u32, type_id: u16, position: Position) -> LuaResult<LuaValue> {
    if position.x == 0xFFFF {
        let path = with_world_mut(|world| {
            let player = world.players.get_mut(&owner)?;
            // Slot 0 is a hotkey: it says what, not which one.
            if position.y == 0 {
                return player.find_held_item(type_id, true);
            }
            player.store_open_windows();
            player.held_path(position).filter(|path| player.held_item(path, type_id).is_some())
        });
        return match path.flatten() {
            Some(path) => push_held(lua, owner, &path),
            None => match push_in_window(lua, owner, position)? {
                Some(LuaValue::Table(item)) if item.raw_get::<u16>("_item_type_id")? == type_id => {
                    Ok(LuaValue::Table(item))
                }
                _ => push_item_ref(lua, None, type_id, None, None, 1),
            },
        };
    }
    let index = with_world(|world| {
        let map = world.map.read();
        let index = index_on_tile(&map, &position, type_id, None);
        let is_floor = map.get_tile(&position)?.ground == Some(u32::from(type_id));
        (index.is_some() || is_floor).then_some(index)
    });
    match index.flatten() {
        Some(Some(index)) => push_ground(lua, position, index),
        Some(None) => push_floor(lua, position),
        None => push_item_ref(lua, None, type_id, None, None, 1),
    }
}

/// What is in a window that is not of something the player carries.
fn push_in_window(lua: &Lua, owner: u32, position: Position) -> LuaResult<Option<LuaValue>> {
    let index = position.window().and_then(|cid| {
        with_world(|world| {
            let window = world.players.get(&owner)?.open_containers.get(&cid)?;
            u16::try_from(window.index_of_slot(position.z)).ok()
        })
    });
    match (position.window(), index.flatten()) {
        (Some(cid), Some(index)) => push_by_window(lua, owner, cid, Some(index)),
        _ => Ok(None),
    }
}

/// The container of a window that is not of something the player carries, or what
/// is at an index in it.
fn push_by_window(lua: &Lua, owner: u32, cid: u8, index: Option<u16>) -> LuaResult<Option<LuaValue>> {
    enum Root {
        Locker,
        Reward(i64),
        Ground(Position, usize),
    }
    let found = with_world(|world| {
        let player = world.players.get(&owner)?;
        let (root, mut path) = player.way_to_window(cid)?;
        path.extend(index);
        if root.item_id == u32::from(ITEM_LOCKER) {
            return Some((Root::Locker, path));
        }
        if let Some(reward) = root.reward {
            return Some((Root::Reward(reward), path));
        }
        if root.item_id == u32::from(ITEM_REWARD_CHEST) {
            let reward = player.rewards.get(usize::from(*path.first()?))?;
            return Some((Root::Reward(crate::game::rewards::id_of(reward)), path.split_off(1)));
        }
        let position = root.position?;
        let map = world.map.read();
        if root.item_id == u32::from(ITEM_BROWSE_FIELD) {
            if path.is_empty() {
                return None;
            }
            let index = crate::game::browse_field::browsed_index(&map, &position, path.remove(0).into())?;
            return Some((Root::Ground(position, index), path));
        }
        let index = map.get_tile(&position)?.items.iter().position(|item| item.slot == root.ground_slot)?;
        Some((Root::Ground(position, index), path))
    });
    let Some((root, path)) = found.flatten() else { return Ok(None) };
    let item = match root {
        // The locker, its chest and its inbox are not items of their own.
        Root::Locker if path.len() < 2 => return Ok(None),
        Root::Locker => push_stored(lua, owner, &path)?,
        Root::Reward(reward) => push_reward(lua, owner, reward, &path)?,
        Root::Ground(position, index) => match push_ground(lua, position, index)? {
            LuaValue::Table(root) if !path.is_empty() => {
                let item = read(&root, |root| at_path(root, &path).map(ChildItem::from));
                item.map_or(Ok(LuaNil), |item| child(lua, &root, &path, &item))?
            }
            root => root,
        },
    };
    Ok(Some(item).filter(|item| !item.is_nil()))
}

/// The container of an open window.
pub fn push_window(lua: &Lua, owner: u32, cid: u8) -> LuaResult<LuaValue> {
    let shown = with_world_mut(|world| {
        let player = world.players.get_mut(&owner)?;
        player.store_open_windows();
        let type_id = player.open_containers.get(&cid)?.item_id as u16;
        let path = player.held_path(Position::in_window(cid, 0)).map(|mut path| {
            path.pop();
            path
        });
        Some((type_id, path))
    });
    match shown.flatten() {
        Some((_, Some(path))) => push_held(lua, owner, &path),
        Some((type_id, None)) => match push_by_window(lua, owner, cid, None)? {
            Some(container) => Ok(container),
            None => push_item_ref(lua, None, type_id, None, None, 1),
        },
        None => Ok(LuaNil),
    }
}

/// Above any unique id of the map.
const FIRST_TOKEN: u32 = 0x7000_0000;
const TOKENS: u32 = 8192;
const TOKEN_TABLE: &str = "__item_tokens";

/// The `uid` of an item: its unique id, or a token as C++
/// `ScriptEnvironment::addThing` gives. Old tokens are reused, long after the
/// script that asked for them ended.
pub fn uid(lua: &Lua, table: &LuaTable) -> LuaResult<u32> {
    let unique = read(table, |item| Some(item.unique_id)).unwrap_or(0);
    if unique != 0 {
        return Ok(unique.into());
    }
    let tokens = match lua.named_registry_value::<LuaTable>(TOKEN_TABLE) {
        Ok(tokens) => tokens,
        Err(_) => {
            let tokens = lua.create_table()?;
            lua.set_named_registry_value(TOKEN_TABLE, &tokens)?;
            tokens
        }
    };
    if let Ok(token) = table.raw_get::<u32>("_token") {
        let index = token - FIRST_TOKEN;
        if tokens.raw_get::<LuaTable>(index).is_ok_and(|other| other == *table) {
            return Ok(token);
        }
    }
    let index: u32 = tokens.raw_get("next").unwrap_or(0);
    tokens.raw_set("next", (index + 1) % TOKENS)?;
    tokens.raw_set(index, table)?;
    table.raw_set("_token", FIRST_TOKEN + index)?;
    Ok(FIRST_TOKEN + index)
}

/// The item of a `uid`, nil when it is gone.
pub fn by_uid(lua: &Lua, uid: u32) -> LuaResult<LuaValue> {
    if let Some(index) = uid.checked_sub(FIRST_TOKEN) {
        let tokens = lua.named_registry_value::<LuaTable>(TOKEN_TABLE);
        let table = tokens.and_then(|tokens| tokens.raw_get::<LuaTable>(index));
        return Ok(match table {
            Ok(table) if !is_removed(&table) && read(&table, |_| Some(())).is_some() => {
                LuaValue::Table(table)
            }
            _ => LuaNil,
        });
    }
    let place = with_world(|world| world.map.read().unique_item(u16::try_from(uid).ok()?));
    match place.flatten() {
        Some((position, Some(index))) => push_ground(lua, position, index),
        Some((position, None)) => push_floor(lua, position),
        None => Ok(LuaNil),
    }
}

/// `type()` answers "userdata" for an item, as in C++: many scripts check it.
pub fn override_type(lua: &Lua) -> LuaResult<()> {
    lua.load(
        r#"
        local item_mt = ...
        local raw_type, raw_metatable = type, getmetatable
        function type(...)
            local name = raw_type(...)
            if name == "table" and raw_metatable((...)) == item_mt then
                return "userdata"
            end
            return name
        end
        "#,
    )
    .set_name("type")
    .call(lua.named_registry_value::<LuaTable>("__item_mt")?)
}

#[cfg(test)]
mod tests {
    use crate::lua::environment::create_lua_state;
    use crate::lua::functions::item_functions::push_item_ref;

    #[test]
    fn an_item_is_userdata_for_scripts() {
        let lua = create_lua_state().unwrap();
        let item = push_item_ref(&lua, None, 100, None, None, 1).unwrap();
        lua.globals().set("item", item).unwrap();
        let kinds: Vec<String> = lua
            .load("return { type(item), type({}), type(nil), type(1) }")
            .eval()
            .unwrap();
        assert_eq!(kinds, ["userdata", "table", "nil", "number"]);
    }

    /// What a script takes is taken from where the client saw it.
    #[test]
    fn what_is_in_any_window_is_not_a_copy() {
        use super::*;
        use crate::game::game::PlayerToWorldMessage;
        use crate::lua::functions::item_methods::tests::{run, with_script, BAG, COIN, PLAYER};
        let here = Position::new(100, 100, 7);
        let coins = |count| Item::from_type(COIN, count);
        let holding = |items: Vec<Item>| {
            let mut bag = Item::from_type(BAG, 1);
            bag.ensure_container().unwrap().items = items;
            bag
        };
        // Takes the coins of a slot in two times.
        let spend = |lua: &Lua, cid: u8, slot: u8| {
            for script in [
                "assert(coins:getCount() == 30, coins:getCount()) assert(coins:remove(5) and coins:getCount() == 25, 'some')",
                "assert(coins:getCount() == 25, coins:getCount()) assert(coins:getParent(), 'nowhere') assert(coins:remove(), 'all')",
            ] {
                let item = push_at(lua, PLAYER, COIN, Position::in_window(cid, slot)).unwrap();
                lua.globals().set("coins", item).unwrap();
                run(lua, script);
            }
        };
        let shown = |world: &GameWorld, cid: u8| world.players[&PLAYER].open_containers[&cid].items.len();
        with_script(|lua, world| {
            let player = world.players.get_mut(&PLAYER).unwrap();
            player.depot_boxes.clear();
            player.fill_depot_box(1, vec![coins(1), holding(vec![coins(2), coins(30)]), coins(30)]);
            player.depot_inbox.items = vec![coins(30), coins(4)];
            for (cid, path) in [(1, vec![0, 0]), (2, vec![0, 0, 1]), (3, vec![2])] {
                let hidden = player.window_along(&path, None).unwrap();
                let window = player.open_containers[&hidden].clone();
                player.place_window(cid, window);
            }
            spend(lua, 2, 1);
            spend(lua, 1, 2);
            spend(lua, 3, 0);
            assert_eq!([shown(world, 1), shown(world, 2), shown(world, 3)], [2, 1, 1]);
            let player = &world.players[&PLAYER];
            assert_eq!(player.depot_item(&[0, 0, 1, 0]).unwrap().count, 2);
            assert!(player.depot_item(&[0, 0, 2]).is_none() && player.depot_inbox.items.len() == 1);
        });
        with_script(|lua, world| {
            let player = world.players.get_mut(&PLAYER).unwrap();
            player.add_reward(77);
            let inside = crate::items::container::Container::new(19202, 32);
            player.rewards[0].container = Some(Box::new(inside));
            player.rewards[0].container.as_mut().unwrap().items = vec![coins(1), coins(30)];
            let reward = player.rewards[0].clone();
            world.open_reward_window(PLAYER, Some(77), 4, here);
            spend(lua, 4, 1);
            assert_eq!(world.players[&PLAYER].rewards[0].container.as_ref().unwrap().items.len(), 1);
            assert_eq!(reward.container.unwrap().items.len(), 2);
        });
        with_script(|lua, world| {
            monster_death::place_on_ground(world, here, &holding(vec![coins(1), holding(vec![coins(30)]), coins(30)]));
            let player_id = PLAYER;
            world.handle_message(PlayerToWorldMessage::UseItem { player_id, pos: here, sprite_id: BAG, stack_pos: 1, index: 5 });
            world.tick_count += 100;
            let pos = Position::in_window(5, 1);
            world.handle_message(PlayerToWorldMessage::UseItem { player_id, pos, sprite_id: BAG, stack_pos: 0, index: 6 });
            spend(lua, 6, 0);
            spend(lua, 5, 2);
            assert_eq!([shown(world, 5), shown(world, 6)], [2, 0]);

            monster_death::place_on_ground(world, here, &coins(30));
            world.browse_field(PLAYER, here);
            let is_field = |window: &crate::items::container::Container| window.item_id == u32::from(ITEM_BROWSE_FIELD);
            let windows = &world.players[&PLAYER].open_containers;
            let (&field, window) = windows.iter().find(|(_, window)| is_field(window)).unwrap();
            let slot = window.items.iter().position(|item| item.type_id == COIN).unwrap();
            spend(lua, field, slot as u8);
            assert_eq!(world.map.read().get_tile(&here).unwrap().items.len(), 1);
        });
    }
}
