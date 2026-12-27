//! Lua bindings for Charm class.

use crate::{lua_getters, lua_nil_index_fallback};
use mlua::prelude::*;

#[derive(Debug, Clone)]
pub struct LuaCharm {
    pub id: u8,
    pub name: String,
    pub description: String,
    pub charm_type: u8,
    pub points: u16,
    pub damage_type: u8,
    pub percent: u8,
}

impl Default for LuaCharm {
    fn default() -> Self {
        Self {
            id: 0,
            name: String::new(),
            description: String::new(),
            charm_type: 0,
            points: 0,
            damage_type: 0,
            percent: 0,
        }
    }
}

impl mlua::UserData for LuaCharm {
    fn add_methods<M: LuaUserDataMethods<Self>>(methods: &mut M) {
        lua_getters!(methods,
            "getId" => id,
            "getName" => name,
            "getDescription" => description,
            "getType" => charm_type,
            "getPoints" => points,
            "getDamageType" => damage_type,
            "getPercent" => percent,
        );
    }
}

pub fn register_charm(lua: &Lua) -> LuaResult<()> {
    // Charm precisa ser callable (__call) E indexavel (__index)
    // Scripts fazem: Charm(id) e tambem Charm.xxx
    let charm_table = lua.create_table()?;
    let charm_meta = lua.create_table()?;
    charm_meta.set(
        "__call",
        lua.create_function(|_, (_self, id): (LuaValue, u8)| {
            Ok(LuaCharm {
                id,
                ..Default::default()
            })
        })?,
    )?;
    charm_meta.set("__index", lua_nil_index_fallback!(lua)?)?;
    charm_table.set_metatable(Some(charm_meta));
    lua.globals().set("Charm", charm_table)?;
    Ok(())
}
