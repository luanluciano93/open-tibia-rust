//! Lua class `Mount` (C++ `MountFunctions`).

use mlua::prelude::*;

use crate::io::{get_all_mounts, MountData};

#[derive(Debug, Clone, Copy)]
pub struct LuaMount(&'static MountData);

impl mlua::UserData for LuaMount {
    fn add_methods<M: LuaUserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("getId", |_, mount, ()| Ok(mount.0.id));
        methods.add_method("getName", |_, mount, ()| Ok(mount.0.name.clone()));
        methods.add_method("getSpeed", |_, mount, ()| Ok(mount.0.speed));
        methods.add_method("getClientId", |_, mount, ()| Ok(mount.0.client_id));
        methods.add_meta_method(LuaMetaMethod::Eq, |_, mount, other: LuaAnyUserData| {
            Ok(other.borrow::<Self>().is_ok_and(|other| other.0.id == mount.0.id))
        });
    }
}

fn find(key: &LuaValue) -> Option<LuaMount> {
    let mounts = get_all_mounts().iter();
    let found = match key {
        LuaValue::Integer(id) => mounts.into_iter().find(|mount| i64::from(mount.id) == *id),
        LuaValue::Number(id) => mounts.into_iter().find(|mount| f64::from(mount.id) == *id),
        LuaValue::String(name) => {
            let name = name.to_string_lossy();
            mounts.into_iter().find(|mount| mount.name.eq_ignore_ascii_case(&name))
        }
        _ => None,
    };
    found.map(LuaMount)
}

pub fn register_mount(lua: &Lua) -> LuaResult<()> {
    lua.globals().set("Mount", lua.create_function(|_, key: LuaValue| Ok(find(&key)))?)
}
