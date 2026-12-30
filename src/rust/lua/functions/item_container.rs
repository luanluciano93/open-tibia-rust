//! `Container` methods on an item reference (C++ `container_functions.cpp`).
//!
//! They work on any container that has an `Item` behind it: a corpse while its
//! loot is made, a new item, or something the player carries.

use mlua::prelude::*;

use crate::items::item::{Item, ItemAttribute};
use crate::items::item_type::get_item_type;
use crate::lua::functions::item_methods::{id_or_name, is_container, new_class, type_id};
use crate::lua::functions::item_ref::{self, ChildItem, Place};
use crate::lua::world_bridge::with_world;

/// C++ `cylinderflags_t::FLAG_NOLIMIT`.
const FLAG_NOLIMIT: u32 = 1 << 0;

fn contents(item: &Item) -> &[Item] {
    item.container.as_ref().map_or(&[], |container| &container.items)
}

/// Every item inside and the way to it, a container before what it holds.
fn holding_with_paths(item: &Item) -> Vec<(Vec<u16>, &Item)> {
    let mut found = Vec::new();
    let mut queue = std::collections::VecDeque::from([(Vec::new(), contents(item))]);
    while let Some((parent, items)) = queue.pop_front() {
        for (index, item) in (0u16..).zip(items) {
            let path = [parent.as_slice(), &[index]].concat();
            if !contents(item).is_empty() {
                queue.push_back((path.clone(), contents(item)));
            }
            found.push((path, item));
        }
    }
    found
}

fn holding(item: &Item) -> Vec<&Item> {
    holding_with_paths(item).into_iter().map(|(_, item)| item).collect()
}

/// C++ `Item::getNameDescription`.
pub fn name_description(item: &Item) -> String {
    let Some(kind) = get_item_type(item.type_id) else {
        return format!("an item of type {}", item.type_id);
    };
    let attribute = |attribute, default: &str| {
        item.get_attribute_string(attribute).map_or_else(|| default.to_string(), str::to_string)
    };
    let name = attribute(ItemAttribute::Name, &kind.name);
    if name.is_empty() {
        return format!("an item of type {}", item.type_id);
    }
    if item.is_stackable() && item.count > 1 {
        let plural = if kind.plural.is_empty() { format!("{name}s") } else { kind.plural.clone() };
        return format!("{} {}", item.count, attribute(ItemAttribute::PluralName, &plural));
    }
    match attribute(ItemAttribute::Article, &kind.article).as_str() {
        "" => name,
        article => format!("{article} {name}"),
    }
}

/// C++ `Container::getContentDescription`: containers count only when empty.
pub fn content_description(item: &Item, colored: bool) -> String {
    let names: Vec<String> = holding(item)
        .into_iter()
        .filter(|item| contents(item).is_empty())
        .map(|item| {
            let name = name_description(item);
            if colored { format!("{{{}|{name}}}", item.type_id) } else { name }
        })
        .collect();
    if names.is_empty() { "nothing".to_string() } else { names.join(", ") }
}

/// Put an item in, first on top of stacks of the same type. Returns its index,
/// `None` when all of it went to other stacks. Gives it back when there is no
/// room, unless `no_limit`.
pub fn add(container: &mut Item, mut item: Item, no_limit: bool) -> Result<Option<usize>, Item> {
    let Some(container) = container.ensure_container() else {
        return Err(item);
    };
    let room = no_limit || !container.is_full();
    if item.is_stackable() {
        let max = get_item_type(item.type_id).map_or(100, |kind| kind.max_stack_size());
        let stacks = container.items.iter().filter(|other| other.can_stack_with(&item));
        let free: u32 = stacks.map(|other| u32::from(max.saturating_sub(other.count))).sum();
        if !room && free < u32::from(item.count) {
            return Err(item);
        }
        for other in &mut container.items {
            if other.can_stack_with(&item) && other.merge_stacks(&mut item) > 0 && item.count == 0 {
                return Ok(None);
            }
        }
    }
    if !room {
        return Err(item);
    }
    container.items.insert(0, item);
    Ok(Some(0))
}

fn new_item_id() -> u32 {
    with_world(|world| world.next_item_id()).unwrap_or(0)
}

/// container:addItem(itemId | name[, count = 1[, index[, flags = 0]]])
fn add_item(lua: &Lua, (table, item, count, _index, flags): AddArgs) -> LuaResult<LuaValue> {
    let Some(kind) = id_or_name(&item).and_then(get_item_type) else {
        return Ok(LuaNil);
    };
    let mut count = count.unwrap_or(1.0).clamp(0.0, 65_535.0) as u16;
    if kind.is_stackable() {
        count = count.min(kind.max_stack_size());
    }
    let new_item = Item::from_type_with_id(new_item_id(), kind.id, count);
    let shown = ChildItem::from(&new_item);
    let no_limit = flags.unwrap_or(0) & FLAG_NOLIMIT != 0;

    let mut index = None;
    let mut found = false;
    item_ref::change(&table, |container| {
        found = container.is_container();
        // On top of a stack the item is the stack.
        index = add(container, new_item, no_limit).ok().map(|index| {
            let stack = || contents(container).iter().position(|item| item.type_id == kind.id);
            index.or_else(stack).unwrap_or(0)
        });
    });
    match index {
        Some(index) => item_ref::child(lua, &table, &[index as u16], &shown),
        None if found => Ok(LuaValue::Boolean(false)),
        None => Ok(LuaNil),
    }
}

type AddArgs = (LuaTable, LuaValue, Option<f64>, Option<i64>, Option<u32>);

/// container:addItemEx(item[, index[, flags = 0]]): a `RETURNVALUE_*`.
fn add_item_ex(
    _: &Lua,
    (table, item, _index, flags): (LuaTable, LuaTable, Option<i64>, Option<u32>),
) -> LuaResult<Option<u32>> {
    const RETURNVALUE_NOERROR: u32 = 0;
    const RETURNVALUE_CONTAINERNOTENOUGHROOM: u32 = 23;
    if !item_ref::is_loose(&item) {
        tracing::error!("Container.addItemEx: the item already has a parent");
        return Ok(None);
    }
    let no_limit = flags.unwrap_or(0) & FLAG_NOLIMIT != 0;
    Ok(Some(match item_ref::put_inside(&item, &table, no_limit)? {
        Some(true) => RETURNVALUE_NOERROR,
        _ => RETURNVALUE_CONTAINERNOTENOUGHROOM,
    }))
}

fn get_items(lua: &Lua, (table, recursive): (LuaTable, Option<bool>)) -> LuaResult<LuaTable> {
    let recursive = recursive.unwrap_or(false);
    let items: Vec<(Vec<u16>, ChildItem)> = item_ref::read(&table, |container| {
        let items = holding_with_paths(container).into_iter();
        Some(
            items
                .filter(|(path, _)| recursive || path.len() == 1)
                .map(|(path, item)| (path, item.into()))
                .collect(),
        )
    })
    .unwrap_or_default();
    let result = lua.create_table()?;
    for (path, item) in items {
        result.push(item_ref::child(lua, &table, &path, &item)?)?;
    }
    Ok(result)
}

fn get_item(lua: &Lua, (table, index): (LuaTable, f64)) -> LuaResult<LuaValue> {
    let found = item_ref::read(&table, |container| {
        contents(container).get(index as usize).map(ChildItem::from)
    });
    match found {
        Some(item) => item_ref::child(lua, &table, &[index as u16], &item),
        None => Ok(LuaNil),
    }
}

fn capacity(table: &LuaTable) -> u32 {
    let own = item_ref::read(table, |item| item.container.as_ref().map(|c| u32::from(c.max_size)));
    let default = || get_item_type(type_id(table)).map(|kind| kind.effective_container_size().into());
    own.or_else(default).unwrap_or(0)
}

/// container:getItemCountById(itemId | name[, subType = -1])
fn count_by_id(
    _: &Lua,
    (table, item, sub_type): (LuaTable, LuaValue, Option<f64>),
) -> LuaResult<Option<u32>> {
    let Some(id) = id_or_name(&item) else {
        return Ok(None);
    };
    let sub_type = sub_type.unwrap_or(-1.0) as i32;
    let count = item_ref::read(&table, |item| {
        let same = holding(item).into_iter().filter(|item| item.type_id == id);
        Some(same.map(|item| item.count_by_type(sub_type)).sum())
    });
    Ok(Some(count.unwrap_or(0)))
}

/// The item is somewhere below the container.
fn has_item(_: &Lua, (table, item): (LuaTable, LuaTable)) -> LuaResult<bool> {
    Ok(match (item_ref::place(&table), item_ref::place(&item)) {
        (Some(Place::World(root)), Some(Place::Inside { root: other, .. })) => root == other,
        (Some(Place::Inside { root, .. }), Some(Place::Inside { root: other, id })) => {
            let inside = |container: &Item| Some(holding(container).iter().any(|i| i.id == id));
            root == other && item_ref::read(&table, inside).unwrap_or(false)
        }
        (Some(Place::Held { player, path, .. }), Some(Place::Held { player: other, path: inner, .. })) => {
            player == other && inner.len() > path.len() && inner.starts_with(&path)
        }
        (Some(Place::Depot { player, path, .. }), Some(Place::Depot { player: other, path: inner, .. })) => {
            player == other && inner.len() > path.len() && inner.starts_with(&path)
        }
        (Some(Place::Ground { .. }), Some(Place::InGround { .. })) => {
            item.raw_get::<LuaTable>("_root").is_ok_and(|root| item_ref::same(&root, &table))
        }
        (Some(Place::InGround { path, .. }), Some(Place::InGround { path: inner, .. })) => {
            let root = |table: &LuaTable| table.raw_get::<LuaTable>("_root");
            let same = item_ref::same(&root(&table)?, &root(&item)?);
            same && inner.len() > path.len() && inner.starts_with(&path)
        }
        _ => false,
    })
}

/// container:registerReward(): the corpse of a boss, whose loot is in the
/// reward chest of each player.
fn register_reward(_: &Lua, table: LuaTable) -> LuaResult<bool> {
    const ITEM_REWARD_CONTAINER: u16 = 19202;
    const NOBODY: i64 = i32::MAX as i64;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let reward_id = now.map_or(0, |now| now.as_millis() as i64);
    let id = new_item_id();
    Ok(item_ref::change(&table, |container| {
        let mut reward = Item::from_type_with_id(id, ITEM_REWARD_CONTAINER, 1);
        reward.set_attribute_int(ItemAttribute::Date, reward_id);
        container.set_attribute_int(ItemAttribute::Date, reward_id);
        let _ = add(container, reward, true);
        container.set_attribute_int(ItemAttribute::CorpseOwner, NOBODY);
    }))
}

pub(super) fn register(lua: &Lua) -> LuaResult<()> {
    let class = new_class(lua, "Container", is_container)?;
    let number = |get: fn(&Item) -> u32| {
        lua.create_function(move |_, table: LuaTable| {
            Ok(item_ref::read(&table, |item| Some(get(item))).unwrap_or(0))
        })
    };
    class.set("getSize", number(|item| contents(item).len() as u32)?)?;
    class.set("getItemHoldingCount", number(|item| holding(item).len() as u32)?)?;
    class.set("getCorpseOwner", number(crate::game::ground_containers::corpse_owner)?)?;
    class.set("getCapacity", lua.create_function(|_, table: LuaTable| Ok(capacity(&table)))?)?;
    class.set("getMaxCapacity", lua.create_function(|_, table: LuaTable| Ok(capacity(&table)))?)?;
    class.set(
        "getEmptySlots",
        lua.create_function(|_, (table, recursive): (LuaTable, Option<bool>)| {
            let free = |item: &Item| item.container.as_ref().map_or(0, |c| u32::from(c.free_slots()));
            let slots = item_ref::read(&table, |item| {
                let below = recursive.unwrap_or(false).then(|| holding(item)).unwrap_or_default();
                Some(free(item) + below.into_iter().map(free).sum::<u32>())
            });
            Ok(slots.unwrap_or_else(|| capacity(&table)))
        })?,
    )?;
    class.set(
        "getContentDescription",
        lua.create_function(|_, (table, colored): (LuaTable, Option<bool>)| {
            Ok(item_ref::read(&table, |item| {
                Some(content_description(item, colored.unwrap_or(false)))
            })
            .unwrap_or_else(|| "nothing".to_string()))
        })?,
    )?;
    class.set("addItem", lua.create_function(add_item)?)?;
    class.set("addItemEx", lua.create_function(add_item_ex)?)?;
    class.set("getItem", lua.create_function(get_item)?)?;
    class.set("getItems", lua.create_function(get_items)?)?;
    class.set("getItemCountById", lua.create_function(count_by_id)?)?;
    class.set("hasItem", lua.create_function(has_item)?)?;
    class.set("registerReward", lua.create_function(register_reward)?)?;
    lua.globals().set("Container", class)
}
