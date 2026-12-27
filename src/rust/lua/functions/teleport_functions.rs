//! Lua Teleport bindings.
//!
//! Maps to C++ `src/lua/functions/map/teleport_functions.cpp`.
//! Provides Teleport() constructor and methods for teleportation items.

use crate::items::item::ItemBehavior;
use crate::lua::world_bridge::{with_world, with_world_mut};
use crate::utils::definitions::Position;
use mlua::prelude::*;

/// Register Teleport Lua functions.
pub fn register_teleport(lua: &Lua) -> LuaResult<()> {
    let teleport_table = lua.create_table()?;
    let teleport_meta = lua.create_table()?;

    teleport_meta.set(
        "__call",
        lua.create_function(|lua, (_self, id): (LuaValue, Option<u32>)| {
            let uid = id.unwrap_or(0);
            // Verify the item exists in world and is a teleport
            let is_teleport = with_world(|w| {
                w.items
                    .get(&uid)
                    .map(|i| matches!(i.behavior, ItemBehavior::Teleport { .. }))
                    .unwrap_or(false)
            })
            .unwrap_or(false);

            if !is_teleport {
                return Ok(LuaNil);
            }

            // Build item proxy table with uid, mirroring the C++ Teleport userdata
            let t = lua.create_table()?;
            t.set("_type", "Teleport")?;
            t.set("_item_uid", uid)?;

            // getDestination reads from world state
            t.set(
                "getDestination",
                lua.create_function(|lua, this: LuaTable| {
                    let uid: u32 = this.get("_item_uid")?;
                    let dest = with_world(|w| {
                        w.items.get(&uid).and_then(|i| {
                            if let ItemBehavior::Teleport {
                                dest_x,
                                dest_y,
                                dest_z,
                            } = &i.behavior
                            {
                                Some(Position::new(*dest_x, *dest_y, *dest_z))
                            } else {
                                None
                            }
                        })
                    })
                    .flatten();
                    match dest {
                        Some(pos) => Ok(LuaValue::Table(
                            crate::lua::functions::position_functions::make_position_table(
                                lua, pos,
                            )?,
                        )),
                        None => {
                            let pos = lua.create_table()?;
                            pos.set("x", 0u16)?;
                            pos.set("y", 0u16)?;
                            pos.set("z", 0u8)?;
                            Ok(LuaValue::Table(pos))
                        }
                    }
                })?,
            )?;

            // setDestination writes to world state
            t.set(
                "setDestination",
                lua.create_function(|_, (this, pos_val): (LuaTable, LuaValue)| {
                    let uid: u32 = this.get("_item_uid")?;
                    let dest = crate::lua::functions::item_functions::position_from_value(&pos_val)?;
                    with_world_mut(|w| {
                        if let Some(world_item) = w.items.get_mut(&uid) {
                            // Audit P1 #10: validate map bounds.
                            let _ = world_item.set_teleport_destination(
                                dest.x, dest.y, dest.z,
                            );
                        }
                    });
                    Ok(())
                })?,
            )?;

            Ok(LuaValue::Table(t))
        })?,
    )?;

    teleport_table.set_metatable(Some(teleport_meta));
    lua.globals().set("Teleport", teleport_table)?;

    Ok(())
}
