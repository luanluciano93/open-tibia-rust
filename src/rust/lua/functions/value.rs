//! Arguments converted the way the C++ bindings do (`Lua::getNumber`,
//! `Lua::getString`, `Lua::getBoolean`), for the classes kept as tables.

use mlua::prelude::*;

/// `Lua::getNumber`: a number or a string with one, otherwise 0.
pub fn number(value: &LuaValue) -> i64 {
    match value {
        LuaValue::Integer(value) => *value as i64,
        LuaValue::Number(value) => *value as i64,
        LuaValue::String(value) => {
            value.to_string_lossy().trim().parse::<f64>().map_or(0, |value| value as i64)
        }
        _ => 0,
    }
}

/// `Lua::getString`: a string or a number, otherwise empty.
pub fn text(value: &LuaValue) -> String {
    match value {
        LuaValue::String(value) => value.to_string_lossy(),
        LuaValue::Integer(value) => value.to_string(),
        LuaValue::Number(value) => value.to_string(),
        _ => String::new(),
    }
}

/// `Lua::getBoolean`.
pub fn truthy(value: &LuaValue) -> bool {
    !matches!(value, LuaValue::Nil | LuaValue::Boolean(false))
}

/// Type of a field, with the value it has before a script sets it.
#[derive(Clone, Copy)]
pub enum Kind {
    Number(i64),
    Flag(bool),
    Text,
}

impl Kind {
    pub fn convert(self, lua: &Lua, value: &LuaValue) -> LuaResult<LuaValue> {
        match self {
            Self::Number(_) => number(value).into_lua(lua),
            Self::Flag(_) => truthy(value).into_lua(lua),
            Self::Text => text(value).into_lua(lua),
        }
    }

    pub fn read(self, lua: &Lua, object: &LuaTable, field: &str) -> LuaResult<LuaValue> {
        let value: LuaValue = object.raw_get(field)?;
        if !value.is_nil() {
            return Ok(value);
        }
        match self {
            Self::Number(value) => value.into_lua(lua),
            Self::Flag(value) => value.into_lua(lua),
            Self::Text => "".into_lua(lua),
        }
    }
}
