//! Lua Town bindings.
//!
//! Maps to C++ `src/lua/functions/map/town_functions.cpp`.
//! Provides Town() constructor and methods.

use crate::lua_nil_index_fallback;
use mlua::prelude::*;

/// Register Town Lua functions.
pub fn register_town(lua: &Lua) -> LuaResult<()> {
    let town_table = lua.create_table()?;
    let town_meta = lua.create_table()?;

    town_meta.set(
        "__call",
        lua.create_function(|lua, (_self, id): (LuaValue, u32)| {
            use crate::lua::world_bridge::with_world;
            let town_info = with_world(|w| {
                w.house_system
                    .towns
                    .get(&id)
                    .map(|t| (t.id, t.name.clone(), t.temple_position))
            })
            .flatten();

            if let Some((tid, name, pos)) = town_info {
                let t = lua.create_table()?;
                t.set("_type", "Town")?;
                t.set("_id", tid)?;
                t.set("_name", name.clone())?;
                let px = pos.x;
                let py = pos.y;
                let pz = pos.z;
                t.set("getId", lua.create_function(move |_, _: ()| Ok(tid))?)?;
                t.set(
                    "getName",
                    lua.create_function(move |_, _: ()| Ok(name.clone()))?,
                )?;
                t.set(
                    "getTemplePosition",
                    lua.create_function(move |lua, _: ()| {
                        let pos = lua.create_table()?;
                        pos.set("x", px)?;
                        pos.set("y", py)?;
                        pos.set("z", pz)?;
                        Ok(pos)
                    })?,
                )?;
                Ok(LuaValue::Table(t))
            } else {
                Ok(LuaNil)
            }
        })?,
    )?;

    town_meta.set("__index", lua_nil_index_fallback!(lua)?)?;

    town_table.set_metatable(Some(town_meta));
    lua.globals().set("Town", town_table)?;

    Ok(())
}
