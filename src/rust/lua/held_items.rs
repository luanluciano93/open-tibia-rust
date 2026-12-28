//! `container:getItems([recursive])` for the depot and the inbox of a character.
//! They are no items of the inventory, so these containers carry a method that
//! looks into the player again.

use super::functions::item_ref::push_loose;
use super::world_bridge::with_world;
use crate::creatures::player::player::Player;
use crate::items::item::Item;
use crate::utils::definitions::CreatureId;
use mlua::prelude::*;

/// Where the items of a held container are.
pub(crate) type HeldItems = Box<dyn Fn(&Player) -> &[Item] + Send>;

fn collect(items: &[Item], recursive: bool, found: &mut Vec<Item>) {
    for item in items {
        found.push(item.clone());
        if let (true, Some(container)) = (recursive, &item.container) {
            collect(&container.items, true, found);
        }
    }
}

/// Give the reference of the container `type_id` a `getItems` that sees `items`.
pub(crate) fn set_get_items(
    lua: &Lua,
    container: &LuaTable,
    player_id: CreatureId,
    type_id: u16,
    items: HeldItems,
) -> LuaResult<()> {
    let get_items = lua.create_function(move |lua, (_, recursive): (LuaValue, Option<bool>)| {
        let mut found = Vec::new();
        with_world(|world| {
            if let Some(player) = world.players.get(&player_id) {
                collect(items(player), recursive.unwrap_or(false), &mut found);
            }
        });
        let list = lua.create_table()?;
        for item in found {
            let item = push_loose(lua, item)?;
            if let LuaValue::Table(item) = &item {
                item.raw_set("_holders", [type_id])?;
            }
            list.push(item)?;
        }
        Ok(list)
    })?;
    container.set("getItems", get_items)
}
