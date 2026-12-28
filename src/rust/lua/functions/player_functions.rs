//! The `Player` class: constructor and static functions. The methods of a player
//! are in `lua/refs.rs` and `lua/player_bindings.rs`.

use mlua::prelude::*;
use mlua::ObjectLike;

use crate::game::rates;
use crate::lua::creature_events::SKILL_MAGLEVEL;
use crate::lua::refs::LuaPlayerRef;

pub fn register_player(lua: &Lua) -> LuaResult<()> {
    // Metatable para rawgetmetatable("Player")
    let class_mt = lua.create_table()?;
    class_mt.set("__index", class_mt.clone())?;
    let registry: LuaTable = lua.named_registry_value("__class_metatables")?;
    registry.set("Player", class_mt)?;

    // Player() constructor + static methods
    let player_meta = lua.create_table()?;
    player_meta.set(
        "__call",
        lua.create_function(|lua, (_self, id): (LuaValue, LuaValue)| {
            use crate::lua::world_bridge::with_world;
            let cid = match id {
                LuaValue::Integer(i) => Some(i as u32),
                LuaValue::Number(n) => Some(n as u32),
                _ => None,
            };
            if let Some(cid) = cid {
                let is_player = with_world(|w| w.players.contains_key(&cid)).unwrap_or(false);
                if is_player {
                    return Ok(LuaValue::UserData(
                        lua.create_userdata(LuaPlayerRef(cid))?,
                    ));
                }
            }
            Ok(LuaNil)
        })?,
    )?;
    // `Player.getName(player)`: the method of the object. The global table does
    // not have the native ones.
    player_meta.set(
        "__index",
        lua.create_function(|lua, (_class, key): (LuaValue, String)| {
            lua.create_function(move |lua, args: LuaMultiValue| match args.front() {
                Some(LuaValue::UserData(player)) => {
                    player.get::<LuaFunction>(key.as_str())?.call::<LuaMultiValue>(args.clone())
                }
                _ => LuaNil.into_lua_multi(lua),
            })
        })?,
    )?;
    let player_table = lua.create_table()?;
    // `data/libs/functions/player.lua` replaces these two and calls the
    // originals, so they can not be methods of the object.
    player_table.set(
        "addSkillTries",
        lua.create_function(|lua, (player, skill, tries): (LuaAnyUserData, u8, f64)| {
            let id = player.borrow::<LuaPlayerRef>()?.0;
            rates::add_script_tries(lua, id, skill, tries as u64);
            Ok(true)
        })?,
    )?;
    player_table.set(
        "addManaSpent",
        lua.create_function(|lua, (player, amount): (LuaAnyUserData, f64)| {
            let id = player.borrow::<LuaPlayerRef>()?.0;
            rates::add_script_tries(lua, id, SKILL_MAGLEVEL, amount as u64);
            Ok(true)
        })?,
    )?;
    player_table.set(
        "getById",
        lua.create_function(|lua, id: u32| {
            use crate::lua::world_bridge::with_world;
            let is_player = with_world(|w| w.players.contains_key(&id)).unwrap_or(false);
            if is_player {
                Ok(LuaValue::UserData(
                    lua.create_userdata(LuaPlayerRef(id))?,
                ))
            } else {
                Ok(LuaNil)
            }
        })?,
    )?;
    player_table.set(
        "getByName",
        lua.create_function(|lua, name: String| {
            use crate::lua::world_bridge::with_world;
            let id = with_world(|w| {
                w.creatures
                    .iter()
                    .find(|(id, c)| {
                        c.name.eq_ignore_ascii_case(&name) && w.players.contains_key(id)
                    })
                    .map(|(&id, _)| id)
            })
            .flatten();
            if let Some(id) = id {
                Ok(LuaValue::UserData(
                    lua.create_userdata(LuaPlayerRef(id))?,
                ))
            } else {
                Ok(LuaNil)
            }
        })?,
    )?;
    player_table.set_metatable(Some(player_meta));
    lua.globals().set("Player", player_table)?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::player::player::Player;
    use mlua::Lua;

    /// Setup a Lua VM with Player class registered. No GameWorld is created,
    /// so any binding that uses `with_world` will fall back to defaults.
    fn setup_lua() -> Lua {
        let lua = Lua::new();
        // Class metatable registry (required by register_player)
        let class_mt = lua.create_table().expect("create class mt registry");
        lua.set_named_registry_value("__class_metatables", class_mt)
            .expect("set class mt registry");
        register_player(&lua).expect("register Player class");
        lua
    }

    // ── Constructor + static getters (no world → nil) ────────────────────

    #[test]
    fn player_constructor_with_invalid_id_returns_nil() {
        let lua = setup_lua();
        let is_nil: bool = lua
            .load("return Player(99999999) == nil")
            .eval()
            .unwrap();
        assert!(is_nil);
    }

    #[test]
    fn player_constructor_with_zero_id_returns_nil() {
        let lua = setup_lua();
        let is_nil: bool = lua.load("return Player(0) == nil").eval().unwrap();
        assert!(is_nil);
    }

    #[test]
    fn player_constructor_with_string_returns_nil_without_world() {
        let lua = setup_lua();
        // Lua passes string -> matches `_ => None` arm in __call -> nil
        let is_nil: bool = lua
            .load("return Player('Lookup') == nil")
            .eval()
            .unwrap();
        assert!(is_nil);
    }

    #[test]
    fn player_get_by_id_static_returns_nil_without_world() {
        let lua = setup_lua();
        let is_nil: bool = lua
            .load("return Player.getById(42) == nil")
            .eval()
            .unwrap();
        assert!(is_nil);
    }

    #[test]
    fn player_get_by_name_static_returns_nil_without_world() {
        let lua = setup_lua();
        let is_nil: bool = lua
            .load("return Player.getByName('Bob') == nil")
            .eval()
            .unwrap();
        assert!(is_nil);
    }

    #[test]
    fn player_meta_index_returns_callable_returning_nil() {
        let lua = setup_lua();
        // The __index fallback on the Player table returns a function
        // that returns nil for any unknown member.
        let v: bool = lua
            .load("return Player.someUnknownMember(1, 2, 3) == nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    // ── Static helpers ───────────────────────────────────────────────────

    #[test]
    fn exp_for_level_increases_monotonically() {
        // Direct Rust API check — function used by Player:addExperience.
        let e1 = Player::exp_for_level(1);
        let e2 = Player::exp_for_level(2);
        let e10 = Player::exp_for_level(10);
        assert!(e1 <= e2);
        assert!(e2 <= e10);
    }
}
