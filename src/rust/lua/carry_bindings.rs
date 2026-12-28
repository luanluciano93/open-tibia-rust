//! `player:` methods about what the player carries: items, money and weight.
//!
//! C++ side: `src/lua/functions/creatures/player/player_functions.cpp`.

use crate::creatures::player::carry_add::Refusal;
use crate::creatures::player::Player;
use crate::items::item::Item;
use crate::items::item_type::{get_item_id_by_name, get_item_type};
use crate::lua::functions::item_ref;
use crate::lua::world_bridge::{with_world, with_world_mut};
use crate::utils::definitions::CreatureId;
use mlua::prelude::*;

const RETURNVALUE_NOERROR: i64 = 0;
const RETURNVALUE_NOTPOSSIBLE: i64 = 4;

const MESSAGE_FAILURE: u8 = 21;

impl Refusal {
    /// `RETURNVALUE_*` of the scripts.
    fn return_value(self) -> i64 {
        match self {
            Refusal::NoRoom => 5,
            Refusal::TooHeavy => 25,
            Refusal::NotPickupable => 26,
        }
    }
}

/// Item id, or name of an item.
fn item_id_of(value: &LuaValue) -> Option<u16> {
    match value {
        LuaValue::Integer(id) => u16::try_from(*id).ok(),
        LuaValue::Number(id) => Some(*id as u16),
        LuaValue::String(name) => get_item_id_by_name(&name.to_string_lossy()),
        _ => None,
    }
    .filter(|&id| get_item_type(id).is_some())
}

fn read<R>(player_id: CreatureId, read: impl FnOnce(&Player) -> R) -> Option<R> {
    with_world(|world| world.players.get(&player_id).map(read)).flatten()
}

fn change<R>(player_id: CreatureId, change: impl FnOnce(&mut Player) -> R) -> Option<R> {
    with_world_mut(|world| world.change_carried(player_id, change)).flatten()
}

/// What became of an item that was given.
enum Given {
    /// Carried at a path, or added to the stacks that were there.
    Carried(Option<Vec<u16>>),
    Dropped,
}

/// C++ `Game::internalPlayerAddItem`: what does not fit goes to the floor
/// under the player when `drop` allows it.
fn give(player_id: CreatureId, item: Item, slot: usize, drop: bool) -> Option<Result<Given, Refusal>> {
    let id = item.id;
    let given = change(player_id, |player| {
        let refused = match player.add_carried_item_to(slot, item) {
            Ok(()) => return Ok(Given::Carried(None)),
            Err(refused) => refused,
        };
        if drop || refused.partial {
            player.floor_drops.push(refused.item);
            return Ok(Given::Dropped);
        }
        Err(refused.reason)
    })?;
    Some(given.map(|given| match given {
        Given::Carried(_) => {
            Given::Carried(read(player_id, |player| item_ref::path_of_id(player, id)).flatten())
        }
        Given::Dropped => Given::Dropped,
    }))
}

/// A reference to an item that was given.
fn push_given(lua: &Lua, player_id: CreatureId, given: Given, item: Item) -> LuaResult<LuaValue> {
    match given {
        Given::Carried(Some(path)) => item_ref::push_held(lua, player_id, &path),
        Given::Carried(None) => item_ref::push_loose(lua, item),
        Given::Dropped => {
            let position = with_world(|world| Some(world.creatures.get(&player_id)?.position));
            match position.flatten() {
                Some(position) => item_ref::push_at(lua, player_id, item.type_id, position),
                None => item_ref::push_loose(lua, item),
            }
        }
    }
}

fn new_item_id() -> u32 {
    with_world(|world| world.next_item_id()).unwrap_or(0)
}

/// How many items `player:addItem` makes, and the units it spreads over them.
fn split_added(it: &crate::items::item_type::ItemType, count: i32, sub_type: i32, short_call: bool) -> (i32, i32) {
    if !short_call {
        return (count.max(1), sub_type);
    }
    let has_sub_type = it.is_stackable() || it.is_fluid() || it.charges > 0;
    if !has_sub_type {
        return (count.max(1), sub_type);
    }
    let items = if it.is_stackable() {
        (count.max(0) as u32).div_ceil(u32::from(it.max_stack_size())) as i32
    } else {
        1
    };
    (items, count)
}

/// player:addItem(itemId, count = 1, canDropOnMap = true, subType = 1, slot, tier = 0)
#[allow(clippy::type_complexity)]
fn add_item(
    lua: &Lua,
    player_id: CreatureId,
    args: mlua::Variadic<LuaValue>,
) -> LuaResult<LuaValue> {
    let number = |index: usize, default: i64| match args.get(index) {
        Some(LuaValue::Integer(number)) => *number,
        Some(LuaValue::Number(number)) => *number as i64,
        _ => default,
    };
    let Some(it) = args.first().and_then(item_id_of).and_then(get_item_type) else { return Ok(LuaNil) };
    let count = number(1, 1).clamp(0, i64::from(i32::MAX)) as i32;
    let sub_type = number(3, 1).clamp(0, i64::from(i32::MAX)) as i32;
    let can_drop = !matches!(args.get(2), Some(LuaValue::Boolean(false)));
    let slot = number(4, 0).clamp(0, 11) as usize;
    let tier = number(5, 0).clamp(0, i64::from(u8::MAX)) as u8;

    let (items, mut units) = split_added(it, count, sub_type, args.len() < 3);
    if items == 0 {
        return Ok(LuaNil);
    }
    let mut added = Vec::new();
    for _ in 0..items {
        let mut stack = units;
        if it.is_stackable() {
            stack = units.min(i32::from(it.max_stack_size()));
            units -= stack;
        }
        let stack = stack.clamp(0, i32::from(u16::MAX)) as u16;
        let mut item = Item::from_type_with_id(new_item_id(), it.id, if it.is_stackable() { stack.max(1) } else { 1 });
        if !it.is_stackable() {
            item.charges = it.charges;
            if it.is_fluid() || (it.charges > 0 && stack != 0) {
                item.set_sub_type(stack);
            }
            item.ensure_container();
        }
        if tier > 0 {
            item.tier = tier;
        }
        match give(player_id, item.clone(), slot, can_drop) {
            Some(Ok(given)) => added.push(push_given(lua, player_id, given, item)?),
            Some(Err(refusal)) => {
                with_world(|world| world.send_text_message(player_id, MESSAGE_FAILURE, refusal.message()));
                break;
            }
            None => break,
        }
    }
    if items > 1 {
        return lua.create_sequence_from(added)?.into_lua(lua);
    }
    Ok(added.pop().unwrap_or(LuaNil))
}

/// Register the methods on the userdata `T` of a player.
pub(crate) fn add_carry_methods<T, M>(methods: &mut M, id: fn(&T) -> CreatureId)
where
    T: LuaUserData + 'static,
    M: LuaUserDataMethods<T>,
{
    let player_of = id;
    methods.add_method("getFreeCapacity", move |_, this, ()| {
        Ok(read(id(this), |player| player.get_free_capacity().max(0)))
    });
    methods.add_method("getFreeBackpackSlots", move |_, this, ()| {
        Ok(read(id(this), Player::free_backpack_slots))
    });
    methods.add_method("getItemCount", move |_, this, (item, _sub_type): (LuaValue, Option<i32>)| {
        let Some(item_id) = item_id_of(&item) else { return Ok(None) };
        Ok(read(id(this), |player| player.carried_item_count(item_id)))
    });
    methods.add_method(
        "removeItem",
        move |_, this, (item, count, _sub_type, ignore_equipped): (LuaValue, Option<f64>, Option<i32>, Option<bool>)| {
            let Some(item_id) = item_id_of(&item) else { return Ok(None) };
            let count = count.unwrap_or(0.0).clamp(0.0, f64::from(u32::MAX)) as u32;
            let removed = change(id(this), |player| {
                if ignore_equipped.unwrap_or(false) {
                    player.sellable_count(item_id, true) >= count
                        && player.take_sellable(item_id, count, true) == count
                } else {
                    player.remove_carried_items(item_id, count)
                }
            });
            Ok(removed)
        },
    );
    methods.add_method("addItem", move |lua, this, args: mlua::Variadic<LuaValue>| {
        add_item(lua, id(this), args)
    });
    // player:addItemEx(item[, canDropOnMap = false[, slot]])
    methods.add_method(
        "addItemEx",
        move |_, this, (item, can_drop, place): (LuaValue, Option<bool>, Option<i32>)| {
            let LuaValue::Table(table) = item else { return Ok(None) };
            if !item_ref::is_loose(&table) {
                tracing::error!("Player.addItemEx: the item already has a parent");
                return Ok(None);
            }
            let mut item = item_ref::snapshot(&table);
            item.id = new_item_id();
            let id = item.id;
            let can_drop = can_drop.unwrap_or(false);
            let slot = if can_drop { place.unwrap_or(0).clamp(0, 11) as usize } else { 0 };
            let player_id = player_of(this);
            match give(player_id, item, slot, can_drop) {
                Some(Ok(given)) => {
                    item_ref::detach(&table);
                    if let Given::Carried(Some(path)) = given {
                        item_ref::settle_held(&table, player_id, path, id)?;
                    }
                    Ok(Some(RETURNVALUE_NOERROR))
                }
                Some(Err(refusal)) => Ok(Some(refusal.return_value())),
                None => Ok(Some(RETURNVALUE_NOTPOSSIBLE)),
            }
        },
    );
    methods.add_method("getMoney", move |_, this, ()| Ok(read(id(this), Player::carried_money)));
    methods.add_method("addMoney", move |_, this, amount: f64| {
        let given = change(id(this), |player| {
            let left = player.add_carried_money(amount.max(0.0) as u64);
            player.floor_drops.extend(left);
            true
        });
        Ok(given)
    });
    // player:removeMoney(money[, flags = 0[, useBank = true]])
    methods.add_method(
        "removeMoney",
        move |_, this, (amount, _flags, use_bank): (f64, Option<i32>, Option<bool>)| {
            let amount = amount.max(0.0) as u64;
            let paid = change(id(this), |player| {
                let covered = use_bank.unwrap_or(true) || player.carried_money() >= amount;
                covered && player.pay_with_bank(amount)
            });
            Ok(paid)
        },
    );
}
