//! The `Item` and `Teleport` classes of the scripts
//! (C++ `item_functions.cpp` and `teleport_functions.cpp`).
//!
//! Where the item of a reference is, and how it changes: [`super::item_ref`].
//! What only containers have: [`super::item_container`].

use mlua::prelude::*;

use crate::lua::event_index::{self, By};
use rand::Rng;

use super::game_functions::push_tile_ref;
use super::item_functions::{attribute_from_key, position_from_value};
use super::item_ref::{self, change, read, Place};
use super::position_functions::make_position_table;
use crate::enums::item::{ItemAttribute, ItemDecayState};
use crate::game::container_windows::{is_depot_box, ITEM_DEPOT_CHEST, ITEM_INBOX, ITEM_LOCKER};
use crate::game::game::GameWorld;
use crate::io::appearances::get_appearance_flags;
use crate::items::item::{AttributeValue, Item, ItemBehavior};
use crate::items::item_type::{get_item_id_by_name, get_item_type, ItemType};
use crate::lua::refs::{creature_id_of, LuaPlayerRef};
use crate::lua::world_bridge::{with_world, with_world_mut};
use crate::utils::definitions::Position;

const SHADER: &str = "shader";

pub(super) fn type_id(item: &LuaTable) -> u16 {
    item.raw_get("_item_type_id").unwrap_or(0)
}

fn kind(item: &LuaTable) -> Option<&'static ItemType> {
    get_item_type(type_id(item))
}

fn plural_name(kind: &ItemType) -> String {
    if !kind.plural.is_empty() {
        kind.plural.clone()
    } else if kind.flags.show_count {
        format!("{}s", kind.name)
    } else {
        kind.name.clone()
    }
}

pub(crate) fn number(value: &LuaValue) -> Option<i64> {
    match value {
        LuaValue::Integer(number) => Some(*number),
        LuaValue::Number(number) => Some(*number as i64),
        LuaValue::String(text) => text.to_string_lossy().trim().parse().ok(),
        _ => None,
    }
}

/// C++ `Lua::getNumber` of an unsigned type: clamped, 0 without a number.
pub(crate) fn unsigned(value: &LuaValue, max: u64) -> u64 {
    let value = match value {
        LuaValue::Integer(value) => return u64::try_from(*value).unwrap_or(0).min(max),
        LuaValue::Number(value) => *value,
        LuaValue::String(text) => text.to_string_lossy().trim().parse().unwrap_or(0.0),
        _ => 0.0,
    };
    // The cast already goes to 0 below it and to the maximum above it.
    (value as u64).min(max)
}

/// An item id, or the id of a name.
pub(crate) fn id_or_name(value: &LuaValue) -> Option<u16> {
    if let LuaValue::String(name) = value {
        return get_item_id_by_name(&name.to_string_lossy());
    }
    number(value).and_then(|id| u16::try_from(id).ok())
}

/// The appearances have more ids than the item types.
fn exists(type_id: u16) -> bool {
    get_item_type(type_id).is_some() || get_appearance_flags(type_id).is_some()
}

fn is_text(attribute: ItemAttribute) -> bool {
    use ItemAttribute::*;
    matches!(
        attribute,
        Description | Text | Writer | Name | Article | PluralName | Special | LootMessageSuffix
            | StoreInboxCategory
    )
}

/// `None` when the item does not have it.
fn number_of(item: &Item, attribute: ItemAttribute) -> Option<i64> {
    let some = |value: i64| (value != 0).then_some(value);
    match attribute {
        ItemAttribute::ActionId => some(item.action_id.into()),
        ItemAttribute::UniqueId => some(item.unique_id.into()),
        ItemAttribute::Charges => some(item.charges.into()),
        ItemAttribute::FluidType => some(item.fluid_type.into()),
        ItemAttribute::Tier => some(item.tier.into()),
        ItemAttribute::DoorId => item.house_door_id.map(i64::from),
        ItemAttribute::DecayState => some(item.decay_state as i64),
        ItemAttribute::Duration => own_duration(item),
        _ => item.get_attribute_int(attribute),
    }
}

/// The time an item has left. All the time of its type is no attribute yet.
fn own_duration(item: &Item) -> Option<i64> {
    let default = get_item_type(item.type_id).map_or(0, |kind| i64::from(kind.decay_time) * 1000);
    Some(i64::from(item.duration)).filter(|left| *left > 0 && *left != default)
}

fn set_number(item: &mut Item, attribute: ItemAttribute, value: i64) {
    let short = value.clamp(0, u16::MAX.into()) as u16;
    match attribute {
        ItemAttribute::ActionId => item.action_id = short,
        ItemAttribute::UniqueId => {
            item.set_unique_id(short);
        }
        ItemAttribute::Charges => item.charges = short,
        ItemAttribute::FluidType => item.fluid_type = value.clamp(0, u8::MAX.into()) as u8,
        ItemAttribute::Tier => item.set_attribute("tier", AttributeValue::Int(value)),
        ItemAttribute::DoorId => item.house_door_id = u32::try_from(value).ok(),
        _ => item.set_attribute_int(attribute, value),
    }
}

fn clear_attribute(item: &mut Item, attribute: ItemAttribute) {
    match attribute {
        ItemAttribute::ActionId => item.action_id = 0,
        ItemAttribute::Charges => item.charges = 0,
        ItemAttribute::FluidType => item.fluid_type = 0,
        ItemAttribute::Tier => item.tier = 0,
        ItemAttribute::DoorId => item.house_door_id = None,
        ItemAttribute::DecayState => item.decay_state = ItemDecayState::False,
        ItemAttribute::Duration => item.duration = 0,
        _ => item.remove_attribute(attribute),
    }
}

fn get_attribute(lua: &Lua, (item, key): (LuaTable, LuaValue)) -> LuaResult<LuaValue> {
    let Some(attribute) = attribute_from_key(&key) else {
        return Ok(LuaNil);
    };
    if is_text(attribute) {
        let text = read(&item, |item| item.get_attribute_string(attribute).map(str::to_string));
        return text.unwrap_or_default().into_lua(lua);
    }
    let left = (attribute == ItemAttribute::Duration).then(|| item_ref::time_left(&item)).flatten();
    let value = left.or_else(|| read(&item, |item| number_of(item, attribute)));
    value.unwrap_or(0).into_lua(lua)
}

fn set_attribute(
    _: &Lua,
    (item, key, value): (LuaTable, LuaValue, LuaValue),
) -> LuaResult<Option<bool>> {
    let Some(attribute) = attribute_from_key(&key) else {
        return Ok(None);
    };
    if is_text(attribute) {
        let text = value.to_string()?;
        change(&item, |item| item.set_attribute_string(attribute, text));
        return Ok(Some(true));
    }
    let value = number(&value).unwrap_or(0);
    match attribute {
        ItemAttribute::DecayState => {
            let stops = [ItemDecayState::False as i64, ItemDecayState::Stopping as i64];
            if stops.contains(&value) {
                item_ref::stop_decay(&item);
            } else {
                item_ref::start_decay(&item, None, None);
            }
        }
        ItemAttribute::Duration => {
            let milliseconds = value.clamp(0, i32::MAX.into()) as u32;
            item_ref::start_decay(&item, None, Some(milliseconds.div_ceil(1000)));
        }
        ItemAttribute::DurationTimestamp => {
            tracing::error!("Attempt to set protected key \"duration timestamp\"");
            return Ok(Some(false));
        }
        _ => {
            change(&item, |item| set_number(item, attribute, value));
        }
    }
    Ok(Some(true))
}

fn remove_attribute(_: &Lua, (item, key): (LuaTable, LuaValue)) -> LuaResult<bool> {
    let protected = match attribute_from_key(&key) {
        Some(ItemAttribute::UniqueId) => "uid",
        Some(ItemAttribute::DurationTimestamp) => "duration timestamp",
        Some(attribute) => {
            change(&item, |item| clear_attribute(item, attribute));
            return Ok(true);
        }
        None => return Ok(true),
    };
    tracing::error!("Attempt to erase protected key \"{protected}\"");
    Ok(false)
}

/// Keys of custom attributes are numbers or strings.
fn custom_key(key: &LuaValue) -> Option<String> {
    match key {
        LuaValue::String(key) => Some(key.to_string_lossy()),
        _ => number(key).map(|key| key.to_string()),
    }
}

fn get_custom_attribute(lua: &Lua, (item, key): (LuaTable, LuaValue)) -> LuaResult<LuaValue> {
    let Some(key) = custom_key(&key) else {
        return Ok(LuaNil);
    };
    match read(&item, |item| item.custom_attributes.get(&key).cloned()) {
        Some(AttributeValue::Int(value)) => value.into_lua(lua),
        Some(AttributeValue::Float(value)) => value.into_lua(lua),
        Some(AttributeValue::String(value)) => value.into_lua(lua),
        Some(AttributeValue::Bool(value)) => value.into_lua(lua),
        None => Ok(LuaNil),
    }
}

fn set_custom_attribute(
    _: &Lua,
    (item, key, value): (LuaTable, LuaValue, LuaValue),
) -> LuaResult<Option<bool>> {
    let Some(key) = custom_key(&key) else {
        return Ok(None);
    };
    let value = match value {
        LuaValue::Integer(value) => AttributeValue::Int(value),
        LuaValue::Number(value) if value.fract() == 0.0 => AttributeValue::Int(value as i64),
        LuaValue::Number(value) => AttributeValue::Float(value),
        LuaValue::String(value) => AttributeValue::String(value.to_string_lossy()),
        LuaValue::Boolean(value) => AttributeValue::Bool(value),
        _ => return Ok(None),
    };
    change(&item, |item| item.set_custom_attribute(key, value));
    Ok(Some(true))
}

fn remove_custom_attribute(
    _: &Lua,
    (item, key): (LuaTable, LuaValue),
) -> LuaResult<Option<bool>> {
    let Some(key) = custom_key(&key) else {
        return Ok(None);
    };
    let mut removed = false;
    change(&item, |item| removed = item.custom_attributes.remove(&key).is_some());
    Ok(Some(removed))
}

/// item:remove([count = -1]): `false` when it is gone or there are fewer.
fn remove(_: &Lua, (item, count): (LuaTable, Option<f64>)) -> LuaResult<bool> {
    let count = count.unwrap_or(-1.0) as i64;
    let mut removed = false;
    let found = item_ref::reshape(&item, |item| {
        removed = true;
        let have = i64::from(item.count);
        if count < 0 || !item.is_stackable() || count == have {
            return false;
        }
        if count > have {
            removed = false;
        } else {
            item.count -= count as u16;
        }
        true
    });
    Ok(found && removed)
}

/// item:transform(id | name[, subType = -1])
fn transform(
    _: &Lua,
    (item, target, sub_type): (LuaTable, LuaValue, Option<f64>),
) -> LuaResult<Option<bool>> {
    let Some(target) = id_or_name(&target) else {
        return Ok(None);
    };
    let mut sub_type = sub_type.map(|value| value as i64).filter(|value| *value >= 0);
    if type_id(&item) == target {
        let same = read(&item, |item| Some(i64::from(item.get_sub_type()))) == sub_type;
        if same || sub_type.is_none() {
            return Ok(Some(true));
        }
    }
    if let Some(kind) = get_item_type(target).filter(|kind| kind.is_stackable()) {
        sub_type = sub_type.map(|value| value.min(kind.max_stack_size().into()));
    }
    if exists(target) {
        let sub_type = sub_type.map(|value| value.min(u16::MAX.into()) as u16);
        item_ref::reshape(&item, |item| item.turn_into(target, sub_type));
    }
    Ok(Some(true))
}

/// item:split([count = 1]): the units taken, as an item of its own.
fn split(lua: &Lua, (item, count): (LuaTable, Option<f64>)) -> LuaResult<LuaValue> {
    if item_ref::is_removed(&item) || !kind(&item).is_some_and(ItemType::is_stackable) {
        return Ok(LuaNil);
    }
    let count = count.unwrap_or(1.0).clamp(0.0, u16::MAX.into()) as u16;
    let mut taken = None;
    item_ref::reshape(&item, |item| {
        let mut part = item.clone();
        part.id = 0;
        part.ground_slot = 0;
        part.count = count.min(item.count);
        item.count -= part.count;
        taken = Some(part);
        item.count > 0
    });
    taken.map_or(Ok(LuaNil), |part| item_ref::push_loose(lua, part))
}

/// item:setDuration(min[, max[, decayTo = 0[, showDuration = true]]]), seconds.
fn set_duration(
    _: &Lua,
    (item, min, max, target, _show): (LuaTable, f64, Option<f64>, Option<f64>, Option<bool>),
) -> LuaResult<bool> {
    let min = min.clamp(0.0, u32::MAX.into()) as u32;
    let max = max.map_or(min, |max| max.clamp(0.0, u32::MAX.into()) as u32);
    let (low, high) = (min.min(max), min.max(max));
    let seconds = rand::thread_rng().gen_range(low..=high);
    let target = target.unwrap_or(0.0) as i32;
    item_ref::start_decay(&item, Some(target), Some(seconds));
    Ok(true)
}

fn guid_of(world: &GameWorld, id: u32) -> Option<u32> {
    world.players.get(&id).map(|player| player.id)
}

/// Owners are guids for players and ids for other creatures.
fn owner_from(value: &LuaValue) -> Option<u32> {
    let id = if value.is_userdata() {
        let id = creature_id_of(value)?;
        with_world(|world| guid_of(world, id)).flatten().unwrap_or(id)
    } else {
        u32::try_from(number(value)?).ok()?
    };
    Some(id).filter(|id| *id != 0)
}

fn owner_id(item: &LuaTable) -> u32 {
    read(item, |item| Some(item.get_owner_id())).unwrap_or(0)
}

fn is_owner(_: &Lua, (item, who): (LuaTable, LuaValue)) -> LuaResult<bool> {
    let owner = owner_id(&item);
    let Some(id) = owner_from(&who) else {
        return Ok(false);
    };
    let related = with_world(|world| {
        let by_guid = world.guid_to_cid.get(&id).copied();
        [guid_of(world, id), by_guid].into_iter().flatten().any(|other| other == owner)
    });
    Ok(owner == id || (owner != 0 && related.unwrap_or(false)))
}

fn owner_name(_: &Lua, item: LuaTable) -> LuaResult<Option<String>> {
    let owner = owner_id(&item);
    if owner == 0 {
        return Ok(None);
    }
    let online = with_world(|world| {
        let id = world.guid_to_cid.get(&owner).copied().unwrap_or(owner);
        world.creatures.get(&id).map(|creature| creature.name.clone())
    });
    if let Some(name) = online.flatten() {
        return Ok(Some(name));
    }
    let stored = GameWorld::db_context().and_then(|(pool, handle)| {
        let query = sqlx::query_scalar::<_, String>("SELECT `name` FROM `players` WHERE `id` = ?");
        match handle.block_on(query.bind(owner).fetch_optional(pool)) {
            Ok(name) => name,
            Err(error) => {
                tracing::error!("Item.getOwnerName: {error}");
                None
            }
        }
    });
    Ok(Some(stored.unwrap_or_else(|| "someone else".to_string())))
}

/// item:actor([value]): a training weapon is using it.
fn actor(_: &Lua, (item, busy): (LuaTable, Option<bool>)) -> LuaResult<bool> {
    let Some(Place::Ground { position, .. }) = item_ref::place(&item) else {
        return match busy {
            Some(busy) => item.raw_set("_actor", busy).map(|()| true),
            None => Ok(item.raw_get("_actor").unwrap_or(false)),
        };
    };
    let key = (position, type_id(&item));
    let answer = with_world_mut(|world| match busy {
        None => world.busy_items.contains(&key),
        Some(true) => {
            world.busy_items.insert(key);
            true
        }
        Some(false) => {
            world.busy_items.remove(&key);
            true
        }
    });
    Ok(answer.unwrap_or(false))
}

/// The last imbuement of the item, nil without one.
fn get_imbuement(lua: &Lua, item: LuaTable) -> LuaResult<LuaValue> {
    let slots = imbuement_slots(&item);
    let last = read(&item, |item| (0..slots).rev().find_map(|slot| item.get_imbuement(slot)));
    let Some((id, duration)) = last else {
        return Ok(LuaNil);
    };
    let Some(imbuement) = crate::game::imbuement_system::get_imbuement(id.into()) else {
        return Ok(LuaNil);
    };
    let result = lua.create_table()?;
    result.set("id", id)?;
    result.set("name", imbuement.name.as_str())?;
    result.set("duration", duration)?;
    Ok(LuaValue::Table(result))
}

fn imbuement_slots(item: &LuaTable) -> u8 {
    read(item, |item| Some(item.imbuement_slot_count())).unwrap_or(0)
}

/// item:isInsideDepot([includeInbox = false])
fn is_inside_depot(_: &Lua, (item, inbox): (LuaTable, Option<bool>)) -> LuaResult<bool> {
    let depot = |id: u16| {
        let is_locker = get_item_type(id).is_some_and(|kind| kind.flags.depot);
        let is_inbox = id == ITEM_INBOX && inbox.unwrap_or(false);
        is_locker || is_inbox || id == ITEM_LOCKER || id == ITEM_DEPOT_CHEST || is_depot_box(id)
    };
    let holders: Vec<u16> = item.raw_get("_holders").unwrap_or_default();
    Ok(depot(type_id(&item)) || holders.into_iter().any(depot))
}

fn binding(
    lua: &Lua,
    event: &LuaTable,
    (kind, source, name): (&str, &str, Option<&str>),
    shadowed: bool,
) -> LuaResult<Option<LuaTable>> {
    let Ok(handler) = event.raw_get::<LuaFunction>("_handler") else {
        return Ok(None);
    };
    let Some(script) = handler.info().source else {
        return Ok(None);
    };
    let entry = lua.create_table()?;
    entry.set("kind", kind)?;
    entry.set("source", source)?;
    entry.set("script", script.trim_start_matches('@'))?;
    entry.set("event", name.unwrap_or(""))?;
    entry.set("shadowed", shadowed)?;
    Ok(Some(entry))
}

/// The scripts of the item, the one that answers first and then the ones it
/// hides. Move events are resolved for each moment on its own.
fn script_bindings(lua: &Lua, item: LuaTable) -> LuaResult<LuaTable> {
    const MOMENTS: [(&str, &str); 6] = [
        ("stepin", "onStepIn"),
        ("stepout", "onStepOut"),
        ("equip", "onEquip"),
        ("deequip", "onDeEquip"),
        ("additem", "onAddItem"),
        ("removeitem", "onRemoveItem"),
    ];
    let (action_id, unique_id) =
        read(&item, |item| Some((item.action_id, item.unique_id))).unwrap_or((0, 0));
    let result = lua.create_table()?;
    let sources = [
        ("unique id", By::Unique, unique_id),
        ("action id", By::Action, action_id),
        ("item id", By::Item, type_id(&item)),
    ];
    let collect = |kind: &str, name: Option<&str>, moment: &str| -> LuaResult<()> {
        let mut found = 0;
        for (source, by, id) in sources.into_iter().filter(|(_, _, id)| *id != 0) {
            let events = event_index::events(lua, moment, by, id.into());
            let Some(event) = events.first() else { continue };
            if let Some(entry) = binding(lua, event, (kind, source, name), found > 0)? {
                result.push(entry)?;
                found += 1;
            }
        }
        Ok(())
    };
    collect("Action", None, event_index::USE)?;
    for (moment, name) in MOMENTS {
        collect("MoveEvent", Some(name), moment)?;
    }
    Ok(result)
}

fn position_value(lua: &Lua, item: LuaTable) -> LuaResult<LuaTable> {
    make_position_table(lua, item_ref::position(&item))
}

/// What the scripts read as fields of an item.
fn field(lua: &Lua, item: &LuaTable, key: &str) -> LuaResult<Option<LuaValue>> {
    let number = match key {
        "itemid" => type_id(item).into(),
        "uid" => item_ref::uid(lua, item)?,
        "actionid" => read(item, |item| Some(item.action_id)).unwrap_or(0).into(),
        "uniqueid" => read(item, |item| Some(item.unique_id)).unwrap_or(0).into(),
        "type" => sub_type(item).into(),
        _ => return Ok(None),
    };
    Ok(Some(LuaValue::Integer(number.into())))
}

fn sub_type(item: &LuaTable) -> u16 {
    item_ref::snapshot(item).get_sub_type()
}

pub(super) fn is_container(item: &LuaTable) -> bool {
    read(item, |item| Some(item.container.is_some())).unwrap_or(false)
        || kind(item).is_some_and(ItemType::is_container)
}

fn is_teleport(item: &LuaTable) -> bool {
    kind(item).is_some_and(|kind| kind.flags.teleport)
}

fn index(lua: &Lua, (item, key): (LuaTable, LuaValue)) -> LuaResult<LuaValue> {
    let LuaValue::String(key) = &key else {
        return Ok(LuaNil);
    };
    let name = key.to_str()?;
    if let Some(value) = field(lua, &item, &name)? {
        return Ok(value);
    }
    let own = if is_container(&item) {
        Some("Container")
    } else if is_teleport(&item) {
        Some("Teleport")
    } else {
        None
    };
    for class in own.into_iter().chain(["Item"]) {
        let method: LuaValue = lua.globals().get::<LuaTable>(class)?.raw_get(key)?;
        if !method.is_nil() {
            return Ok(method);
        }
    }
    Ok(LuaNil)
}

/// A class table whose call `Class(uid)` gives the item when `accepts` it.
pub(super) fn new_class(
    lua: &Lua,
    name: &str,
    accepts: fn(&LuaTable) -> bool,
) -> LuaResult<LuaTable> {
    // The datapack adds the fields of the old API here; `field` already has them.
    let class_metatables: LuaTable = lua.named_registry_value("__class_metatables")?;
    class_metatables.set(name, lua.create_table()?)?;
    let meta = lua.create_table()?;
    meta.set(
        "__call",
        lua.create_function(move |lua, (_, uid): (LuaValue, f64)| {
            match item_ref::by_uid(lua, uid.clamp(0.0, u32::MAX.into()) as u32)? {
                LuaValue::Table(item) if accepts(&item) => Ok(LuaValue::Table(item)),
                _ => Ok(LuaNil),
            }
        })?,
    )?;
    let class = lua.create_table()?;
    class.set_metatable(Some(meta));
    Ok(class)
}

pub fn register(lua: &Lua) -> LuaResult<()> {
    // The item itself, held by the reference of a loose item.
    lua.register_userdata_type::<Item>(|_| {})?;

    let item_mt = lua.create_table()?;
    item_mt.set("__index", lua.create_function(index)?)?;
    item_mt.set(
        "__eq",
        lua.create_function(|_, (a, b): (LuaTable, LuaTable)| Ok(item_ref::same(&a, &b)))?,
    )?;
    lua.set_named_registry_value("__item_mt", item_mt)?;
    item_ref::override_type(lua)?;

    let class = new_class(lua, "Item", |_| true)?;
    register_queries(lua, &class)?;
    register_places(lua, &class)?;
    register_attributes(lua, &class)?;
    lua.globals().set("Item", class)?;
    super::item_container::register(lua)?;
    register_teleport(lua)
}

/// What a door of a house says about it.
fn door_text(item: &LuaTable) -> Option<String> {
    let Some(item_ref::Place::Ground { position, .. }) = item_ref::place(item) else { return None };
    if !kind(item).is_some_and(ItemType::is_door) {
        return None;
    }
    with_world(|world| {
        let house = world.map.read().get_tile(&position)?.house_id?;
        world.house_system.get_house(house).map(|house| house.door_text())
    })
    .flatten()
}

fn register_queries(lua: &Lua, class: &LuaTable) -> LuaResult<()> {
    let text = |attribute: ItemAttribute, default: fn(&ItemType) -> String| {
        lua.create_function(move |_, item: LuaTable| {
            let own = read(&item, |item| item.get_attribute_string(attribute).map(str::to_string));
            Ok(own.or_else(|| kind(&item).map(default)).unwrap_or_default())
        })
    };
    class.set("getName", text(ItemAttribute::Name, |kind| kind.name.clone())?)?;
    class.set("getArticle", text(ItemAttribute::Article, |kind| kind.article.clone())?)?;
    class.set("getPluralName", text(ItemAttribute::PluralName, plural_name)?)?;
    // item:getDescription(distance): what follows "You see ".
    class.set(
        "getDescription",
        lua.create_function(|_, (item, distance): (LuaTable, Option<f64>)| {
            let door = door_text(&item);
            let mut item = item_ref::snapshot(&item);
            if let Some(text) = door {
                item.set_attribute_string(ItemAttribute::Description, text);
            }
            Ok(crate::items::description::look_at(&item, distance.unwrap_or(0.0) as i32))
        })?,
    )?;

    let number = |get: fn(&Item) -> u32| {
        lua.create_function(move |_, item: LuaTable| Ok(get(&item_ref::snapshot(&item))))
    };
    class.set("getId", number(|item| item.type_id.into())?)?;
    class.set("getActionId", number(|item| item.action_id.into())?)?;
    class.set("getCount", number(|item| item.count.into())?)?;
    class.set("getCharges", number(|item| item.charges.into())?)?;
    class.set("getFluidType", number(|item| item.fluid_type.into())?)?;
    class.set("getWeight", number(Item::total_weight)?)?;
    class.set("getSubType", number(|item| item.get_sub_type().into())?)?;
    class.set("getTier", number(|item| item.tier.into())?)?;
    class.set(
        "getClassification",
        number(|item| get_item_type(item.type_id).map_or(0, |kind| kind.upgrade_classification.into()))?,
    )?;
    class.set("getUniqueId", lua.create_function(|lua, item: LuaTable| item_ref::uid(lua, &item))?)?;

    let test = |ask: fn(&Item) -> bool| {
        lua.create_function(move |_, item: LuaTable| Ok(ask(&item_ref::snapshot(&item))))
    };
    class.set("canBeMoved", test(Item::can_be_moved)?)?;
    class.set("hasOwner", test(Item::has_owner)?)?;
    class.set("hasShader", test(|item| item.custom_attributes.contains_key(SHADER))?)?;
    class.set(
        "canReceiveAutoCarpet",
        test(|item| {
            let always_on_top = crate::io::appearances::is_item_on_top(item.type_id);
            always_on_top
                && get_item_type(item.type_id)
                    .is_some_and(|kind| kind.flags.block_solid && !kind.flags.has_height)
        })?,
    )?;
    class.set("isItem", lua.create_function(|_, _: LuaValue| Ok(true))?)?;
    class.set("isContainer", lua.create_function(|_, item: LuaTable| Ok(is_container(&item)))?)?;
    class.set(
        "hasProperty",
        lua.create_function(|_, (item, property): (LuaTable, u8)| {
            Ok(item_ref::snapshot(&item).has_property(property))
        })?,
    )?;
    class.set(
        "serializeAttributes",
        lua.create_function(|lua, item: LuaTable| {
            lua.create_string(item_ref::snapshot(&item).attributes_blob())
        })?,
    )?;
    class.set(
        "getImbuementSlot",
        lua.create_function(|_, item: LuaTable| Ok(imbuement_slots(&item)))?,
    )?;
    class.set("getImbuement", lua.create_function(get_imbuement)?)?;
    class.set("getScriptBindings", lua.create_function(script_bindings)?)
}

fn register_places(lua: &Lua, class: &LuaTable) -> LuaResult<()> {
    class.set(
        "getContainer",
        lua.create_function(|_, item: LuaTable| {
            Ok(if is_container(&item) { LuaValue::Table(item) } else { LuaValue::Boolean(false) })
        })?,
    )?;
    class.set(
        "getParent",
        lua.create_function(|lua, item: LuaTable| item_ref::parent(lua, &item, false))?,
    )?;
    class.set(
        "getTopParent",
        lua.create_function(|lua, item: LuaTable| item_ref::parent(lua, &item, true))?,
    )?;
    class.set("getPosition", lua.create_function(position_value)?)?;
    class.set(
        "getTile",
        lua.create_function(|lua, item: LuaTable| push_tile_ref(lua, item_ref::position(&item)))?,
    )?;
    class.set(
        "clone",
        lua.create_function(|lua, item: LuaTable| {
            let mut copy = item_ref::snapshot(&item);
            copy.id = 0;
            copy.ground_slot = 0;
            item_ref::push_loose(lua, copy)
        })?,
    )?;
    class.set("split", lua.create_function(split)?)?;
    class.set("remove", lua.create_function(remove)?)?;
    class.set(
        "moveTo",
        lua.create_function(|_, (item, target, _flags): (LuaTable, LuaValue, Option<f64>)| {
            if item_ref::is_removed(&item) {
                return Ok(None);
            }
            item_ref::move_to(&item, &target)
        })?,
    )?;
    class.set(
        "moveToSlot",
        lua.create_function(|_, (item, player, slot): (LuaTable, LuaValue, Option<f64>)| {
            let player = player
                .as_userdata()
                .and_then(|player| player.borrow::<LuaPlayerRef>().ok().map(|player| player.0));
            match player {
                Some(player) if !item_ref::is_removed(&item) => {
                    item_ref::give_to(&item, player, slot.unwrap_or(0.0) as usize).map(Some)
                }
                _ => Ok(None),
            }
        })?,
    )?;
    class.set("transform", lua.create_function(transform)?)?;
    class.set(
        "decay",
        lua.create_function(|_, (item, target): (LuaTable, Option<f64>)| {
            item_ref::start_decay(&item, target.map(|target| target as i32), None);
            Ok(true)
        })?,
    )?;
    class.set("setDuration", lua.create_function(set_duration)?)?;
    class.set("isInsideDepot", lua.create_function(is_inside_depot)?)?;
    class.set("actor", lua.create_function(actor)?)
}

fn register_attributes(lua: &Lua, class: &LuaTable) -> LuaResult<()> {
    class.set(
        "hasAttribute",
        lua.create_function(|_, (item, key): (LuaTable, LuaValue)| {
            let has = |item: &Item, attribute| {
                item.get_attribute_string(attribute).is_some()
                    || number_of(item, attribute).is_some()
            };
            Ok(attribute_from_key(&key)
                .and_then(|attribute| read(&item, |item| Some(has(item, attribute))))
                .unwrap_or(false))
        })?,
    )?;
    class.set("getAttribute", lua.create_function(get_attribute)?)?;
    class.set("setAttribute", lua.create_function(set_attribute)?)?;
    class.set("removeAttribute", lua.create_function(remove_attribute)?)?;
    class.set("getCustomAttribute", lua.create_function(get_custom_attribute)?)?;
    class.set("setCustomAttribute", lua.create_function(set_custom_attribute)?)?;
    class.set("removeCustomAttribute", lua.create_function(remove_custom_attribute)?)?;
    class.set(
        "setActionId",
        lua.create_function(|_, (item, id): (LuaTable, f64)| {
            change(&item, |item| set_number(item, ItemAttribute::ActionId, id as i64));
            Ok(true)
        })?,
    )?;
    class.set(
        "setTier",
        lua.create_function(|_, (item, tier): (LuaTable, f64)| {
            change(&item, |item| set_number(item, ItemAttribute::Tier, tier as i64));
            Ok(true)
        })?,
    )?;
    class.set(
        "setLoadedFromMap",
        lua.create_function(|_, (item, loaded): (LuaTable, bool)| {
            change(&item, |item| item.loaded_from_map = loaded);
            Ok(true)
        })?,
    )?;
    class.set(
        "setOwner",
        lua.create_function(|_, (item, owner): (LuaTable, LuaValue)| {
            let Some(owner) = owner_from(&owner) else {
                return Ok(false);
            };
            change(&item, |item| item.set_owner(owner));
            Ok(true)
        })?,
    )?;
    class.set(
        "getOwnerId",
        lua.create_function(|_, item: LuaTable| Ok(Some(owner_id(&item)).filter(|id| *id != 0)))?,
    )?;
    class.set("isOwner", lua.create_function(is_owner)?)?;
    class.set("getOwnerName", lua.create_function(owner_name)?)?;
    class.set(
        "setShader",
        lua.create_function(|_, (item, shader): (LuaTable, String)| {
            change(&item, |item| {
                if shader.is_empty() {
                    item.custom_attributes.remove(SHADER);
                } else {
                    item.custom_attributes.insert(SHADER.into(), AttributeValue::String(shader));
                }
            });
            Ok(true)
        })?,
    )?;
    class.set(
        "getShader",
        lua.create_function(|_, item: LuaTable| {
            Ok(match read(&item, |item| item.custom_attributes.get(SHADER).cloned()) {
                Some(AttributeValue::String(shader)) => shader,
                _ => String::new(),
            })
        })?,
    )
}

fn register_teleport(lua: &Lua) -> LuaResult<()> {
    let class = new_class(lua, "Teleport", is_teleport)?;
    class.set(
        "getDestination",
        lua.create_function(|lua, item: LuaTable| {
            let place = item_ref::place(&item);
            let on_map = match place {
                Some(Place::Ground { position, stack }) => with_world(|world| {
                    let map = world.map.read();
                    let index = item_ref::index_on_tile(&map, &position, type_id(&item), stack)?;
                    map.teleport_destination(&position, index)
                })
                .flatten(),
                _ => None,
            };
            let own = || match item_ref::snapshot(&item).behavior {
                ItemBehavior::Teleport { dest_x, dest_y, dest_z } => {
                    Position::new(dest_x, dest_y, dest_z)
                }
                _ => Position::new(0, 0, 0),
            };
            make_position_table(lua, on_map.unwrap_or_else(own))
        })?,
    )?;
    class.set(
        "setDestination",
        lua.create_function(|_, (item, position): (LuaTable, LuaValue)| {
            let to = position_from_value(&position)?;
            change(&item, |item| {
                item.behavior = ItemBehavior::Teleport { dest_x: to.x, dest_y: to.y, dest_z: to.z };
            });
            Ok(true)
        })?,
    )?;
    lua.globals().set("Teleport", class)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::creatures::creature::Creature;
    use crate::creatures::player::Player;
    use crate::enums::creature::CreatureType;
    use crate::game::game::{GameWorld, SendLua};
    use crate::items::item_type::use_item_types;
    use crate::lua::environment::create_lua_state;
    use crate::lua::world_bridge::{clear_world, set_world};
    use crate::world::tile::Tile;

    pub(crate) const GRASS: u16 = 4526;
    pub(crate) const LEVER: u16 = 2772;
    pub(crate) const PULLED: u16 = 2773;
    pub(crate) const COIN: u16 = 3031;
    pub(crate) const BAG: u16 = 2853;
    const PORTAL: u16 = 1949;
    pub(crate) const PLAYER: u32 = 0x1000_0001;

    fn kinds() {
        let kind = |id, name: &str| ItemType { id, name: name.into(), ..ItemType::default() };
        let mut coin = kind(COIN, "gold coin");
        coin.flags.stackable = true;
        coin.flags.pickupable = true;
        coin.flags.moveable = true;
        let mut bag = kind(BAG, "bag");
        bag.max_items = 8;
        bag.flags.container = true;
        bag.flags.pickupable = true;
        let mut portal = kind(PORTAL, "magic forcefield");
        portal.flags.teleport = true;
        let grass = kind(GRASS, "grass");
        use_item_types([grass, kind(LEVER, "lever"), kind(PULLED, "lever"), coin, bag, portal]);
    }

    /// Runs a script with a tile at 100, 100, 7 and a player, `player`, on it.
    pub(crate) fn with_script(check: impl FnOnce(&Lua, &mut GameWorld)) {
        kinds();
        let lua = create_lua_state().unwrap();
        let mut world = GameWorld::new(tokio::sync::mpsc::unbounded_channel().1);
        let position = Position::new(100, 100, 7);
        let mut tile = Tile::new(position);
        tile.ground = Some(GRASS.into());
        world.map.write().set_tile(tile);
        let mut creature = Creature::new(PLAYER, "Knight".into(), CreatureType::Player);
        creature.position = position;
        world.creatures.insert(PLAYER, creature);
        let mut player = Player::new(PLAYER, 1);
        player.id = 7;
        player.capacity = 100_000;
        let mut bag = Item::from_type_with_id(50, BAG, 1);
        bag.ensure_container().unwrap().items.push(Item::from_type_with_id(51, COIN, 30));
        player.inventory[3] = Some(bag);
        world.players.insert(PLAYER, player);
        world.guid_to_cid.insert(7, PLAYER);
        world.lua = Some(SendLua::new(lua.clone()));
        set_world(&mut world);
        lua.globals().set("player", lua.create_userdata(LuaPlayerRef(PLAYER)).unwrap()).unwrap();
        lua.load("here = { x = 100, y = 100, z = 7 }").exec().unwrap();
        check(&lua, &mut world);
        clear_world();
    }

    pub(crate) fn run(lua: &Lua, script: &str) {
        lua.load(script).exec().unwrap_or_else(|error| panic!("{error}"));
    }

    #[test]
    fn the_ground_of_a_tile_takes_attributes() {
        with_script(|lua, world| {
            run(
                lua,
                r#"
                local ground = Tile(here):getGround()
                assert(ground:setAttribute(ITEM_ATTRIBUTE_ACTIONID, 4001))
                assert(ground:setAttribute("uid", 4002))
                assert(Tile(here):getGround():getActionId() == 4001)
                assert(Tile(here):getGround() == ground)
                assert(Item(4002) == ground, "by unique id")
                assert(ground.uid == 4002 and ground.actionid == 4001)
                assert(ground:transform(2772) and Tile(here):getGround():getId() == 2772)
                "#,
            );
            assert_eq!(world.map.read().floor_ids(&Position::new(100, 100, 7)), (4001, 4002));
        });
    }

    #[test]
    fn an_item_on_a_tile_changes_in_place() {
        with_script(|lua, _| {
            run(
                lua,
                r#"
                local lever = Game.createItem(2772, 1, here)
                assert(lever:setActionId(10) and lever:setCustomAttribute("step", 3))
                assert(lever:transform(2773))
                local found = Tile(here):getItemById(2773)
                assert(found == lever and found:getActionId() == 10)
                assert(found:getCustomAttribute("step") == 3)
                assert(found:removeCustomAttribute("step") and not found:removeCustomAttribute("step"))
                assert(found:getCustomAttribute("step") == nil)
                assert(Item(lever.uid) == lever, "token")
                assert(lever:remove() and not lever:remove(), "only once")
                assert(Tile(here):getItemById(2773) == nil and Item(lever.uid) == nil)
                "#,
            );
        });
    }

    #[test]
    fn a_carried_item_is_found_again_after_another_came_before_it() {
        with_script(|lua, world| {
            let bag = world.players.get_mut(&PLAYER).unwrap().inventory[3].as_mut().unwrap();
            bag.container.as_mut().unwrap().items[0].id = 0;
            run(
                lua,
                r#"
                local coins = player:getSlotItem(3):getItem(0)
                player:addItem(2772, 1)
                assert(coins:remove(1) and coins:getCount() == 29)
                assert(player:getItemCount(3031) == 29)
                "#,
            );
        });
    }

    #[test]
    fn stacks_split_move_and_run_out() {
        with_script(|lua, world| {
            run(
                lua,
                r#"
                local coins = Game.createItem(3031, 50)
                assert(coins:getParent() == true and coins:getPosition().x == 0xFFFF)
                local part = coins:split(20)
                assert(coins:getCount() == 30 and part:getCount() == 20)
                assert(part:moveTo(here) and part:getParent() == Tile(here))
                assert(Tile(here):getItemCountById("gold coin") == 20)
                assert(part:remove(5) and part:getCount() == 15)
                assert(not part:remove(16), "more than there is")
                assert(part:moveTo(player) and part:getPosition().x == 100)
                assert(coins:clone():getCount() == 30)
                "#,
            );
            assert_eq!(world.players[&PLAYER].carried_item_count(COIN), 45);
        });
    }

    #[test]
    fn containers_know_what_they_hold() {
        with_script(|lua, world| {
            run(
                lua,
                r#"
                local bag = player:getSlotItem(CONST_SLOT_BACKPACK)
                assert(bag:isContainer() and bag:getSize() == 1 and bag:getEmptySlots() == 7)
                local coins = bag:getItem(0)
                assert(coins:getParent() == bag and coins:getTopParent():getId() == player:getId())
                assert(bag:hasItem(coins) and bag:getItemCountById("gold coin") == 30)
                assert(bag:getItemCountById("no such thing") == nil)
                local loose = Game.createItem(2772, 1)
                assert(bag:addItemEx(loose) == RETURNVALUE_NOERROR and loose:getParent() == bag)
                assert(bag:addItemEx(loose) == nil, "it has a parent now")
                assert(coins:remove(10) and coins:getCount() == 20)
                assert(Container(bag.uid) == bag and Container(coins.uid) == nil)
                "#,
            );
            let player = &world.players[&PLAYER];
            assert_eq!(player.carried_item_count(COIN), 20);
            assert_eq!(player.carried_item_count(LEVER), 1);
        });
    }

    #[test]
    fn the_inboxes_of_a_player_hold_items() {
        with_script(|lua, world| {
            run(
                lua,
                r#"
                local store = player:getStoreInbox()
                assert(#store:getItems(true) == 0)
                assert(store:addItem(3031, 5) and #player:getStoreInbox():getItems(true) == 1)
                assert(store:getItem(0):remove() and player:getStoreInbox():getSize() == 0)
                local receipt = Game.createItem(2772, 1)
                assert(player:getInbox():addItemEx(receipt, INDEX_WHEREEVER, FLAG_NOLIMIT) == RETURNVALUE_NOERROR)
                assert(#player:getInbox():getItems() == 1)
                "#,
            );
            assert_eq!(world.players[&PLAYER].depot_inbox.items[0].type_id, LEVER);
        });
    }

    #[test]
    fn owners_and_attributes() {
        with_script(|lua, _| {
            run(
                lua,
                r#"
                local item = Game.createItem(2772, 1)
                assert(not item:hasOwner() and item:getOwnerId() == nil and not item:isOwner(0))
                assert(item:setOwner(player) and item:getOwnerId() == 7)
                assert(item:isOwner(player) and item:isOwner(player:getId()) and item:isOwner(7))
                assert(not item:isOwner(8) and item:getOwnerName() == "Knight")
                assert(item:getAttribute("text") == "" and item:getAttribute("attack") == 0)
                assert(item:getAttribute("nothing") == nil and not item:hasAttribute("text"))
                assert(item:setAttribute("text", "hi") and item:getAttribute(ITEM_ATTRIBUTE_TEXT) == "hi")
                assert(item:removeAttribute("text") and not item:hasAttribute("text"))
                assert(not item:removeAttribute("uid"))
                assert(not item:hasShader() and item:setShader("glow") and item:getShader() == "glow")
                assert(item:setShader("") and not item:hasShader())
                assert(item.noSuchMethod == nil)
                "#,
            );
        });
    }

    #[test]
    fn teleports_lead_where_the_script_says() {
        with_script(|lua, world| {
            run(
                lua,
                r#"
                local portal = Game.createItem(1949, 1, here)
                assert(portal:setDestination({ x = 5, y = 6, z = 8 }))
                assert(Teleport(portal.uid):getDestination().y == 6)
                assert(Teleport(Game.createItem(2772, 1).uid) == nil)
                "#,
            );
            let map = world.map.read();
            let leads = map.teleport_destination(&Position::new(100, 100, 7), 0);
            assert_eq!(leads, Some(Position::new(5, 6, 8)));
        });
    }

    #[test]
    fn a_tile_answers_about_its_things() {
        with_script(|lua, _| {
            run(
                lua,
                r#"
                local tile = Tile(100, 100, 7)
                assert(tile == Tile(here) and Tile(1, 1, 7) == nil)
                local coins = tile:addItem("gold coin", 5)
                assert(tile:getThingCount() == 2 and tile:getThing(0) == tile:getGround())
                assert(tile:getThingIndex(coins) == 1 and tile:getThing(1) == coins)
                assert(tile:getThingIndex(player) == -1)
                assert(tile:getDownItemCount() == 1 and tile:getTopItemCount() == 0)
                assert(tile:getTopVisibleThing() == coins and tile:getTopDownItem() == coins)
                assert(tile:getItemById(3031, 5) == coins and tile:getItemById(3031, 6) == nil)
                assert(tile:getFieldItem() == nil and tile:getHouse() == nil)
                assert(tile:queryAdd(coins) == RETURNVALUE_NOERROR)
                assert(tile:addItemEx(coins) == nil and tile:sweep(player) == nil)
                "#,
            );
        });
    }

    #[test]
    fn a_player_is_found_by_the_id_of_the_database() {
        with_script(|lua, _| {
            crate::lua::runtime_bindings::register_runtime_bindings(lua).unwrap();
            run(
                lua,
                r#"
                assert(Player(7):getId() == player:getId() and Player(player:getId()):getGuid() == 7)
                assert(Player(8) == nil)
                "#,
            );
        });
    }

    #[test]
    fn a_mount_that_does_not_exist_is_nil() {
        with_script(|lua, _| run(lua, "assert(Mount(60000) == nil and Mount('No Such Mount') == nil)"));
    }
}
