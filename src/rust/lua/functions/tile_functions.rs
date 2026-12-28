//! The `Tile` class of the scripts. The methods are in [`crate::lua::tile_ref`].

use mlua::prelude::*;

use crate::lua::functions::game_functions::push_tile_ref;
use crate::lua::functions::item_functions::position_from_value;
use crate::utils::definitions::Position;

pub fn register_tile(lua: &Lua) -> LuaResult<()> {
    let meta = lua.create_table()?;
    // Tile(position) or Tile(x, y, z): nil when the map has no such tile.
    meta.set(
        "__call",
        lua.create_function(
            |lua, (_, place, y, z): (LuaValue, LuaValue, Option<u16>, Option<u8>)| {
                let position = match &place {
                    LuaValue::Table(_) | LuaValue::UserData(_) => position_from_value(&place)?,
                    _ => {
                        let x = u16::from_lua(place, lua).unwrap_or(0);
                        Position::new(x, y.unwrap_or(0), z.unwrap_or(0))
                    }
                };
                push_tile_ref(lua, position)
            },
        )?,
    )?;
    let class = lua.create_table()?;
    class.set_metatable(Some(meta));
    lua.globals().set("Tile", class)
}

// ════════════════════════════════════════════════════════════════════════════════
// Tests — Fase 9e: unit tests Tile bindings (sem GameWorld populado)
// ════════════════════════════════════════════════════════════════════════════════

#[cfg(test)]
mod tests {
    use crate::lua::environment::create_lua_state;

    #[test]
    fn tile_global_is_table() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("return type(Tile) == 'table'")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn tile_constructor_without_world_returns_nil() {
        let lua = create_lua_state().unwrap();
        // Without a world setup, Tile({x=,y=,z=}) returns nil since the tile doesn't exist.
        let v: bool = lua
            .load("return Tile({x=100, y=100, z=7}) == nil")
            .eval()
            .unwrap();
        assert!(v);
    }
}
