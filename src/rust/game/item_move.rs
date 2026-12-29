//! An item dragged from a place to another (C++ `Game::playerMoveItem`).
//!
//! What may go where is decided here and by the scripts; `item_system.rs` moves
//! the item and tells who sees it.

use mlua::prelude::*;

use crate::game::cast::play_sounds;
use crate::game::game::{GameWorld, PlayerToWorldMessage, WorldToPlayerMessage};
use crate::game::item_system::{handle_throw_item, used_item};
use crate::game::movement::MESSAGE_FAILURE;
use crate::game::npc_events::position_to_lua;
use crate::game::return_message::return_message;
use crate::game::stance_system::send_packet;
use crate::game::{push, use_target};
use crate::items::item::Item;
use crate::items::item_type::{get_item_type, ItemType};
use crate::lua::creature_events::creature_value;
use crate::lua::event_dispatch::{dispatch_event_callback, event_callback_allows};
use crate::lua::functions::item_ref;
use crate::lua::events_xml;
use crate::lua::refs::LuaTileRef;
use crate::server::protocol::protocolgame::send;
use crate::utils::definitions::{CreatureId, Position};
use crate::world::tile::{Tile, TileItem};

/// Position of what the player carries, and of the open windows.
const HELD: u16 = 0xFFFF;
const WINDOW: u16 = 0x40;
const SLOTS: std::ops::RangeInclusive<u16> = 1..=10;

const NOT_POSSIBLE: u16 = 4;
const NOT_ENOUGH_ROOM: u16 = 5;
const CANNOT_THROW: u16 = 8;
const OUT_OF_REACH: u16 = 10;

/// What the client asked to move.
#[derive(Debug, Clone, Copy)]
pub struct Drag {
    pub from: Position,
    pub item_id: u16,
    pub stack: u8,
    pub to: Position,
    pub count: u8,
    /// Index of the item on its tile, when a browse field says which one it is.
    pub on_tile: Option<usize>,
}

impl Drag {
    fn message(self, player_id: CreatureId) -> PlayerToWorldMessage {
        PlayerToWorldMessage::MoveObject {
            player_id,
            from_pos: self.from,
            from_sprite: self.item_id,
            from_stack: self.stack,
            to_pos: self.to,
            to_sprite: 0,
            to_stack: 0,
            count: self.count,
        }
    }
}

fn is_window(position: Position) -> bool {
    position.x == HELD && position.y & WINDOW != 0
}

/// Where a position of the client is on the map.
fn on_map(world: &GameWorld, id: CreatureId, position: Position) -> Option<Position> {
    if position.x != HELD {
        return Some(position);
    }
    let window = (position.y & WINDOW != 0).then_some((position.y & 0x0F) as u8);
    let window = window.and_then(|cid| world.players.get(&id)?.open_containers.get(&cid));
    let ground = window.and_then(|window| window.position);
    ground.or_else(|| world.creatures.get(&id).map(|creature| creature.position))
}

/// C++ `Tile::queryAdd` of an item.
fn tile_refuses(tile: &Tile, it: &ItemType) -> Option<u16> {
    const MOST: usize = 1000;
    if tile.items.len() >= MOST || (tile.ground.is_none() && !it.flags.hangable) {
        return Some(NOT_POSSIBLE);
    }
    if it.flags.block_solid && !tile.creatures.is_empty() {
        return Some(NOT_ENOUGH_ROOM);
    }
    let solid = |id: u16| get_item_type(id).filter(|below| below.flags.block_solid && below.kind_name() != "TRASHHOLDER");
    let ground = tile.ground.and_then(|ground| solid(ground as u16));
    let (pickupable, blocking) = (it.flags.pickupable, it.flags.block_solid || it.is_magic_field());
    let on_ground = ground.is_some_and(|ground| {
        (!ground.flags.pickupable || blocking) && (!pickupable && it.kind_name() != "CARPET" || !ground.flags.has_height)
    });
    let on_item = tile.items.iter().filter_map(|item| solid(item.type_id)).any(|below| {
        let lies_on = below.flags.pickupable && !blocking;
        !lies_on && (!pickupable || !below.flags.has_height || below.flags.pickupable)
    });
    (on_ground || on_item).then_some(NOT_ENOUGH_ROOM)
}

pub fn drag(world: &mut GameWorld, id: CreatureId, drag: Drag) {
    let Some(player) = world.players.get(&id) else { return };
    // The item of the imbuing window stays where it is.
    if player.imbuing.is_some() {
        return;
    }
    if drag.item_id == push::CREATURE_SPRITE {
        return push::drag(world, id, drag.from, drag.to);
    }
    if use_target::waits_for_action(world, id, drag.message(id)) {
        return;
    }
    push::cancel(world, id);
    world.refresh_depot_windows(id);
    if let Err(code) = try_drag(world, id, drag) {
        world.send_text_message(id, MESSAGE_FAILURE, return_message(code));
    }
}

fn try_drag(world: &mut GameWorld, id: CreatureId, mut drag: Drag) -> Result<(), u16> {
    let asked = drag;
    // The slots of a browse field are items of its tile.
    if let Some((position, index)) = world.browsed_place(id, drag.from) {
        drag.from = position;
        drag.on_tile = Some(index.ok_or(NOT_POSSIBLE)?);
    }
    if let Some((position, _)) = world.browsed_place(id, drag.to) {
        drag.to = position;
    }
    let item = match drag.on_tile {
        Some(index) => item_on_tile(world, &drag, index),
        None => used_item(world, id, drag.from, drag.item_id),
    };
    let item = item.ok_or(NOT_POSSIBLE)?;
    let at = world.creatures.get(&id).ok_or(NOT_POSSIBLE)?.position;
    let from = on_map(world, id, drag.from).ok_or(NOT_POSSIBLE)?;
    let to = on_map(world, id, drag.to).ok_or(NOT_POSSIBLE)?;
    if world.map.read().get_tile(&to).is_none() {
        return Err(NOT_POSSIBLE);
    }

    if at.z != from.z {
        let text = use_target::floor_message(at, from);
        world.send_text_message(id, MESSAGE_FAILURE, text);
        return Ok(());
    }
    if at.x.abs_diff(from.x) > 1 || at.y.abs_diff(from.y) > 1 {
        use_target::walk_and_then(world, id, from, asked.message(id));
        return Ok(());
    }
    let it = get_item_type(item.type_id).ok_or(NOT_POSSIBLE)?;
    let range = if it.flags.pickupable { 15 } else { 2 };
    let floors = from.z.abs_diff(to.z);
    if at.x.abs_diff(to.x) > range || at.y.abs_diff(to.y) > range || u16::from(floors) * 4 > range {
        return Err(OUT_OF_REACH);
    }
    if !world.map.read().can_throw(from, to) {
        return Err(CANNOT_THROW);
    }
    if !scripts_allow(world, id, &drag) {
        return Ok(());
    }
    // The scripts may have put something in front of it.
    let browsed = drag.on_tile.is_some();
    follow(world, id, &mut drag, &item);
    if browsed && drag.on_tile.is_none() {
        return Err(NOT_POSSIBLE);
    }
    if drag.to.x != HELD {
        let refusal = world.map.read().get_tile(&drag.to).map_or(Some(NOT_POSSIBLE), |tile| tile_refuses(tile, it));
        if let Some(code) = refusal {
            return Err(code);
        }
    }

    let moved = match worn_exchange(world, id, &drag) {
        Some(result) => result.map(|()| true)?,
        None => handle_throw_item(world, id, drag.from, drag.item_id, drag.stack, drag.on_tile, drag.to, drag.count),
    };
    if moved {
        play_move(world, Some(id), id, it, drag.to);
    }
    // It is no longer at this index.
    drag.on_tile = None;
    tell_scripts(world, id, &drag);
    Ok(())
}

fn item_on_tile(world: &GameWorld, drag: &Drag, index: usize) -> Option<Item> {
    let map = world.map.read();
    let entry = map.get_tile(&drag.from)?.items.get(index).filter(|entry| entry.type_id == drag.item_id)?;
    Some(map.full_item(&drag.from, entry))
}

/// Point again at the item when its slot changed.
fn follow(world: &GameWorld, id: CreatureId, drag: &mut Drag, item: &Item) {
    if let Some(index) = drag.on_tile {
        let map = world.map.read();
        let items = map.get_tile(&drag.from).map_or(&[][..], |tile| &tile.items);
        let is_it = |entry: &TileItem| entry.type_id == item.type_id && entry.slot == item.ground_slot;
        if !items.get(index).is_some_and(is_it) {
            drag.on_tile = items.iter().position(is_it);
        }
        return;
    }
    if !is_window(drag.from) {
        return;
    }
    let window = world.players.get(&id).and_then(|player| player.open_containers.get(&((drag.from.y & 0x0F) as u8)));
    let Some(window) = window else { return };
    let is_it = |slot: &u8| window.items.get(window.index_of_slot(*slot)).is_some_and(|other| other.id == item.id);
    if item.id != 0 && !is_it(&drag.from.z) {
        if let Some(slot) = (0..=u8::MAX).find(is_it) {
            (drag.from.z, drag.stack) = (slot, slot);
        }
    }
}

/// Two slots of the player trade their items. `None` when it is another kind of
/// move.
fn worn_exchange(world: &mut GameWorld, id: CreatureId, drag: &Drag) -> Option<Result<(), u16>> {
    let (from, to) = (drag.from, drag.to);
    let slots = [from, to].map(|place| (place.x == HELD && SLOTS.contains(&place.y)).then_some(usize::from(place.y)));
    let [Some(from), Some(to)] = slots else { return None };
    let player = world.players.get(&id)?;
    // Dropped on a worn container, it goes inside.
    if from != to && player.inventory[to].as_ref().is_some_and(Item::is_container) {
        return None;
    }
    // What was there goes to the slot the item left.
    let check = |slot: usize, item: Option<&Item>| {
        let it = item.and_then(|item| get_item_type(item.type_id));
        it.map_or(Ok(()), |it| player.equip_check(slot, it))
    };
    let checked = check(to, player.inventory[from].as_ref())
        .and_then(|()| check(from, player.inventory[to].as_ref()));
    if let Err(code) = checked {
        return Some(Err(code));
    }
    let worn = world.worn_by(id);
    world.players.get_mut(&id)?.inventory.swap(from, to);
    world.worn_changed(id, &worn);
    for slot in [from, to] {
        let item = world.players.get(&id)?.inventory[slot].clone();
        world.send_to_player(id, WorldToPlayerMessage::InventoryUpdate { slot: slot as u8, item });
    }
    Some(Ok(()))
}

// ── Sounds ───────────────────────────────────────────────────────────────────

/// C++ `Item::getMovementSound`.
fn movement_sound(it: &ItemType) -> u16 {
    match it.kind_name() {
        "CONTAINER" => 2786,
        "AMULET" => 2788,
        "ARMOR" => 2789,
        "AXE" | "SWORD" | "CLUB" | "FIST" => 2790,
        "DISTANCE" => 2791,
        "WAND" | "SHIELD" | "TOOLS" | "AMMO" => 2792,
        "VALUABLE" => 2793,
        "LEGS" => 2795,
        "HELMET" => 2796,
        "QUIVER" => 2797,
        "RING" => 2798,
        "BOOTS" => 2801,
        _ => 2794,
    }
}

/// The sound of an item that `owner` has moved to a place of theirs, or to a
/// tile. Without `actor` it comes from nobody.
pub(crate) fn play_move(world: &GameWorld, actor: Option<CreatureId>, owner: CreatureId, it: &ItemType, to: Position) {
    const IN_BACKPACK: u16 = 2786;
    const MAIN_EFFECT: u8 = 6;
    const OWN: u8 = 1;
    let Some(player) = world.players.get(&owner) else { return };
    let Some(place) = on_map(world, owner, to) else { return };
    let window = is_window(to).then(|| player.open_containers.get(&((to.y & 0x0F) as u8))).flatten();
    let slot = (to.x == HELD && window.is_none()).then(|| player.inventory.get(usize::from(to.y))).flatten();
    let in_worn_container = slot.and_then(Option::as_ref).is_some_and(|worn| worn.is_container() && !it.is_container());
    let held = in_worn_container || window.is_some_and(|window| window.held_by_player);
    let sound = if held { IN_BACKPACK } else { movement_sound(it) };
    // What goes to the depot or to a container of the player only they hear.
    let private = held || window.is_some_and(|window| window.position.is_none());
    match actor.filter(|_| private) {
        Some(actor) => {
            send_packet(world, actor, |msg| send::send_single_sound_effect(msg, &place, MAIN_EFFECT, OWN, sound));
        }
        None => play_sounds(world, actor.unwrap_or(0), place, sound, 0),
    }
}

// ── Scripts ──────────────────────────────────────────────────────────────────

/// C++ `LuaScriptInterface::pushCylinder`.
fn holder(lua: &Lua, world_player: CreatureId, place: Position, on_map: Position) -> LuaResult<LuaValue> {
    match place {
        place if place.x != HELD => {
            let Position { x, y, z } = on_map;
            lua.create_userdata(LuaTileRef { x, y, z })?.into_lua(lua)
        }
        place if is_window(place) => item_ref::push_window(lua, world_player, (place.y & 0x0F) as u8),
        _ => Ok(creature_value(lua, Some(world_player))),
    }
}

fn event_args(world: &GameWorld, lua: &Lua, id: CreatureId, drag: &Drag) -> LuaResult<Vec<LuaValue>> {
    let place = |position| on_map(world, id, position).unwrap_or(position);
    let item = match drag.on_tile {
        Some(index) => item_ref::push_ground(lua, drag.from, index)?,
        None => item_ref::push_at(lua, id, drag.item_id, drag.from)?,
    };
    Ok(vec![
        creature_value(lua, Some(id)),
        item,
        LuaValue::Integer(drag.count.into()),
        position_to_lua(lua, drag.from)?,
        position_to_lua(lua, drag.to)?,
        holder(lua, id, drag.from, place(drag.from))?,
        holder(lua, id, drag.to, place(drag.to))?,
    ])
}

fn scripts_allow(world: &mut GameWorld, id: CreatureId, drag: &Drag) -> bool {
    let Some(lua) = world.lua.as_ref().map(|lua| lua.0.clone()) else { return true };
    let args = match event_args(world, &lua, id, drag) {
        Ok(args) => args,
        Err(e) => {
            tracing::error!("Player:onMoveItem: {e:?}");
            return false;
        }
    };
    if !event_callback_allows(&lua, "playerOnMoveItem", &args) {
        return false;
    }
    let Some(event) = events_xml::event(&lua, "Player:onMoveItem") else { return true };
    match event.call::<LuaValue>(LuaMultiValue::from_vec(args)) {
        Ok(value) => matches!(value, LuaValue::Boolean(true)),
        Err(e) => {
            tracing::error!("Player:onMoveItem: {e:?}");
            false
        }
    }
}

/// The item is where it went.
fn tell_scripts(world: &GameWorld, id: CreatureId, drag: &Drag) {
    let Some(lua) = world.lua.as_ref() else { return };
    let event = events_xml::event(lua, "Player:onItemMoved");
    let has_callback = lua
        .named_registry_value::<LuaTable>("__event_callbacks_by_name")
        .is_ok_and(|names| names.contains_key("playerOnItemMoved").unwrap_or(false));
    if event.is_none() && !has_callback {
        return;
    }
    let args = match event_args(world, lua, id, drag) {
        Ok(args) => args,
        Err(e) => return tracing::error!("Player:onItemMoved: {e:?}"),
    };
    if let Some(event) = event {
        if let Err(e) = event.call::<()>(LuaMultiValue::from_vec(args.clone())) {
            tracing::error!("Player:onItemMoved: {e:?}");
        }
    }
    dispatch_event_callback(lua, "playerOnItemMoved", &args);
}
