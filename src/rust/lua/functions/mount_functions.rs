//! Lua bindings for Mount class.

use mlua::prelude::*;

#[derive(Debug, Clone)]
pub struct LuaMount {
    pub id: u16,
    pub name: String,
    pub speed: u16,
    pub client_id: u16,
    pub premium: bool,
}

impl Default for LuaMount {
    fn default() -> Self {
        Self {
            id: 0,
            name: String::new(),
            speed: 0,
            client_id: 0,
            premium: false,
        }
    }
}

impl mlua::UserData for LuaMount {
    fn add_methods<M: LuaUserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("getId", |_, m, ()| Ok(m.id));
        methods.add_method("getName", |_, m, ()| Ok(m.name.clone()));
        methods.add_method("getSpeed", |_, m, ()| Ok(m.speed));
        methods.add_method("getClientId", |_, m, ()| Ok(m.client_id));
        methods.add_method("isPremium", |_, m, ()| Ok(m.premium));
    }
}

pub fn register_mount(lua: &Lua) -> LuaResult<()> {
    let mount_new = lua.create_function(|_, id: u16| {
        Ok(LuaMount {
            id,
            ..Default::default()
        })
    })?;
    lua.globals().set("Mount", mount_new)?;
    Ok(())
}
