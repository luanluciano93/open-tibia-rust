//! Lua bindings for Tile class.
//!
//! Maps to C++ `src/lua/functions/map/tile_functions.cpp`.

use crate::world::tile::Tile;
use mlua::prelude::*;

pub fn register_tile(lua: &Lua) -> LuaResult<()> {
    lua.register_userdata_type::<Tile>(|reg| {
        reg.add_method("getPosition", |lua, tile, ()| {
            let pos = lua.create_table()?;
            pos.set("x", tile.position.x)?;
            pos.set("y", tile.position.y)?;
            pos.set("z", tile.position.z)?;
            Ok(pos)
        });
        reg.add_method("getGround", |_, tile, ()| Ok(tile.ground));
        reg.add_method("getItemCount", |_, tile, ()| Ok(tile.items.len() as u32));
        reg.add_method("getCreatureCount", |_, tile, ()| Ok(tile.creatures.len()));
        reg.add_method("isWalkable", |_, tile, ()| Ok(tile.is_walkable()));
        reg.add_method("isProtectionZone", |_, tile, ()| {
            Ok(tile.is_protection_zone())
        });
        reg.add_method("hasFlag", |_, tile, flag: String| {
            Ok(match flag.as_str() {
                "protection" => tile.flags.protection_zone,
                "nopvp" => tile.flags.no_pvp_zone,
                "nologout" => tile.flags.no_logout,
                "pvp" => tile.flags.pvp_zone,
                "house" => tile.flags.house,
                _ => false,
            })
        });
        reg.add_method("getHouseId", |_, tile, ()| Ok(tile.house_id));
        reg.add_method("getItems", |lua, tile, ()| {
            let items = lua.create_table()?;
            for (i, item) in tile.items.iter().enumerate() {
                items.set(i + 1, item.type_id as u32)?;
            }
            Ok(items)
        });
        reg.add_method("getCreatures", |lua, tile, ()| {
            let creatures = lua.create_table()?;
            for (i, &id) in tile.creatures.iter().enumerate() {
                creatures.set(i + 1, id)?;
            }
            Ok(creatures)
        });
    })?;

    // Metatable para rawgetmetatable
    let registry: LuaTable = lua.named_registry_value("__class_metatables")?;
    let class_mt = lua.create_table()?;
    class_mt.set("__index", class_mt.clone())?;
    registry.set("Tile", class_mt)?;

    // Tile() constructor + static methods
    let tile_meta = lua.create_table()?;
    tile_meta.set(
        "__call",
        lua.create_function(|lua, (_self, pos): (LuaValue, LuaValue)| {
            // Tile(position) — accept a table with x, y, z
            if let LuaValue::Table(t) = pos {
                let x: u16 = t.get("x").unwrap_or(0);
                let y: u16 = t.get("y").unwrap_or(0);
                let z: u8 = t.get("z").unwrap_or(0);
                use crate::lua::world_bridge::with_world;
                let pos = crate::utils::definitions::Position { x, y, z };
                let exists = with_world(|w| w.map.read().get_tile(&pos).is_some()).unwrap_or(false);
                if exists {
                    return Ok(LuaValue::UserData(
                        lua.create_userdata(crate::lua::refs::LuaTileRef { x, y, z })?,
                    ));
                }
            }
            Ok(LuaNil)
        })?,
    )?;
    tile_meta.set(
        "__index",
        lua.create_function(|lua, (_self, key): (LuaValue, String)| match key.as_str() {
            _ => Ok(lua
                .create_function(|_, _args: mlua::Variadic<LuaValue>| Ok(LuaNil))?
                .into_lua(lua)?),
        })?,
    )?;
    let tile_table = lua.create_table()?;
    tile_table.set(
        "getById",
        lua.create_function(|_, _id: u32| {
            // Tiles don't have IDs — return nil
            Ok(LuaNil)
        })?,
    )?;
    tile_table.set(
        "getByName",
        lua.create_function(|_, _name: String| {
            // Tiles don't have names — return nil
            Ok(LuaNil)
        })?,
    )?;
    tile_table.set_metatable(Some(tile_meta));
    lua.globals().set("Tile", tile_table)?;

    Ok(())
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

    #[test]
    fn tile_get_by_id_static_returns_nil() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("return Tile.getById(1) == nil")
            .eval()
            .unwrap();
        assert!(v, "tiles have no IDs — always nil");
    }

    #[test]
    fn tile_get_by_name_static_returns_nil() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("return Tile.getByName('any') == nil")
            .eval()
            .unwrap();
        assert!(v, "tiles have no names — always nil");
    }

    #[test]
    fn tile_unknown_method_returns_nil_via_index_fallback() {
        let lua = create_lua_state().unwrap();
        // The class metatable __index returns a fallback function returning nil.
        let v: bool = lua
            .load(
                r#"
                local fn = getmetatable(Tile).__index(Tile, 'unknownMethod')
                return fn() == nil
            "#,
            )
            .eval()
            .unwrap();
        assert!(v);
    }
}
