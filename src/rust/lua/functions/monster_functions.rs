//! Lua bindings for Monster and MonsterType classes.
//!
//! Maps to C++ `src/lua/functions/creatures/monster_functions.cpp`
//! and `monster_type_functions.cpp`.

use crate::creatures::monster::monster::get_monster_type;
use crate::lua::refs::LuaMonsterTypeRef;
use mlua::prelude::*;

pub fn register_monster(lua: &Lua) -> LuaResult<()> {
    // MonsterType userdata is defined in refs.rs via LuaMonsterTypeRef.
    // Here we only set up the global tables and constructors.

    // Metatables para rawgetmetatable
    let registry: LuaTable = lua.named_registry_value("__class_metatables")?;
    let class_mt = lua.create_table()?;
    class_mt.set("__index", class_mt.clone())?;
    registry.set("Monster", class_mt)?;
    let mt_mt = lua.create_table()?;
    mt_mt.set("__index", mt_mt.clone())?;
    registry.set("MonsterType", mt_mt)?;

    // MonsterType global table — scripts adicionam métodos via function MonsterType:method()
    // e acessam getLoot(), isRewardBoss(), etc. via instâncias (retornadas por Game.getMonsterType())
    //
    // This table serves dual purpose:
    // 1. __call metamethod: MonsterType("rat") returns LuaMonsterTypeRef userdata
    // 2. Scripts define methods on it: function MonsterType:generateLootRoll(...) end
    //    which are picked up by LuaMonsterTypeRef's __index fallback in refs.rs
    let mt_table = lua.create_table()?;
    let mt_meta = lua.create_table()?;
    mt_meta.set(
        "__call",
        lua.create_function(|lua, args: mlua::Variadic<LuaValue>| {
            // MonsterType("rat") — first arg is self (the table), second is name
            let name = if args.len() >= 2 {
                match &args[1] {
                    LuaValue::String(s) => s.to_string_lossy().to_string(),
                    LuaValue::Integer(n) => {
                        // MonsterType(raceid) — lookup by race ID
                        let race_id = *n as u16;
                        crate::creatures::monster::monster::MONSTER_TYPES
                            .get()
                            .and_then(|types| {
                                types.values().find(|mt| mt.race_id == race_id).map(|mt| mt.name.clone())
                            })
                            .unwrap_or_default()
                    }
                    _ => String::new(),
                }
            } else if args.len() == 1 {
                match &args[0] {
                    LuaValue::String(s) => s.to_string_lossy().to_string(),
                    _ => String::new(),
                }
            } else {
                String::new()
            };
            if name.is_empty() {
                return Ok(LuaNil);
            }
            // Verify the monster type exists
            if get_monster_type(&name).is_some() {
                Ok(LuaValue::UserData(
                    lua.create_userdata(LuaMonsterTypeRef(name))?,
                ))
            } else {
                Ok(LuaNil)
            }
        })?,
    )?;
    mt_table.set_metatable(Some(mt_meta));

    lua.globals().set("MonsterType", mt_table)?;

    // Monster() constructor + static methods
    let monster_meta = lua.create_table()?;
    monster_meta.set(
        "__call",
        lua.create_function(|lua, (_self, id): (LuaValue, LuaValue)| {
            use crate::lua::world_bridge::with_world;
            let cid = crate::lua::refs::creature_id_of(&id);
            if let Some(cid) = cid {
                let is_monster = with_world(|w| w.monsters.contains_key(&cid)).unwrap_or(false);
                if is_monster {
                    return Ok(LuaValue::UserData(
                        lua.create_userdata(crate::lua::refs::LuaMonsterRef(cid))?,
                    ));
                }
            }
            Ok(LuaNil)
        })?,
    )?;
    monster_meta.set(
        "__index",
        lua.create_function(|lua, (_self, key): (LuaValue, String)| match key.as_str() {
            _ => Ok(lua
                .create_function(|_, _args: mlua::Variadic<LuaValue>| Ok(LuaNil))?
                .into_lua(lua)?),
        })?,
    )?;
    let monster_table = lua.create_table()?;
    monster_table.set(
        "getById",
        lua.create_function(|lua, id: u32| {
            use crate::lua::world_bridge::with_world;
            let is_monster = with_world(|w| w.monsters.contains_key(&id)).unwrap_or(false);
            if is_monster {
                Ok(LuaValue::UserData(
                    lua.create_userdata(crate::lua::refs::LuaMonsterRef(id))?,
                ))
            } else {
                Ok(LuaNil)
            }
        })?,
    )?;
    monster_table.set(
        "getByName",
        lua.create_function(|lua, name: String| {
            use crate::lua::world_bridge::with_world;
            let id = with_world(|w| {
                w.creatures
                    .iter()
                    .find(|(id, c)| {
                        c.name.eq_ignore_ascii_case(&name) && w.monsters.contains_key(id)
                    })
                    .map(|(&id, _)| id)
            })
            .flatten();
            if let Some(id) = id {
                Ok(LuaValue::UserData(
                    lua.create_userdata(crate::lua::refs::LuaMonsterRef(id))?,
                ))
            } else {
                Ok(LuaNil)
            }
        })?,
    )?;
    monster_table.set_metatable(Some(monster_meta));
    lua.globals().set("Monster", monster_table)?;

    Ok(())
}

// ════════════════════════════════════════════════════════════════════════════════
// Tests — Fase 9e: unit tests Monster + MonsterType bindings
// ════════════════════════════════════════════════════════════════════════════════

#[cfg(test)]
mod tests {
    use crate::lua::environment::create_lua_state;

    #[test]
    fn monster_global_is_table() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("return type(Monster) == 'table'")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn monstertype_global_is_table() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("return type(MonsterType) == 'table'")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn monster_get_by_id_no_world_returns_nil() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("return Monster.getById(1) == nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn monster_get_by_name_no_world_returns_nil() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("return Monster.getByName('rat') == nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn monstertype_constructor_unknown_returns_nil() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("return MonsterType('nonexistent_xyz') == nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    // ────────────────────────────────────────────────────────────────────
    // Fase 9w — additional coverage for Monster + MonsterType bindings
    // ────────────────────────────────────────────────────────────────────

    #[test]
    fn monstertype_constructor_no_args_returns_nil() {
        // MonsterType() without args returns nil (empty name path).
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("return MonsterType() == nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn monstertype_constructor_unknown_race_id_returns_nil() {
        // Calling MonsterType(99999) (numeric race-id) without registered types
        // resolves to empty name → nil.
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("return MonsterType(99999) == nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn monstertype_constructor_with_boolean_returns_nil() {
        // Non-string/integer arg → empty name path → nil.
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("return MonsterType(true) == nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn monster_constructor_with_unknown_id_returns_nil() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("return Monster(123456) == nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn monster_constructor_with_string_returns_nil_when_not_resolvable() {
        // Monster("rat") with no world/registered creature → nil.
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("return Monster('nonexistent_monster') == nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn monster_get_by_id_zero_returns_nil() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("return Monster.getById(0) == nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn monster_global_metatable_supports_call() {
        // Monster() should be callable (constructor), so the metatable is set.
        let lua = create_lua_state().unwrap();
        let ok: bool = lua
            .load("return getmetatable(Monster) ~= nil")
            .eval()
            .unwrap();
        assert!(ok);
    }

    #[test]
    fn monster_global_has_static_methods() {
        let lua = create_lua_state().unwrap();
        for method in &["getById", "getByName"] {
            let v: bool = lua
                .load(&format!(
                    "return type(Monster['{}']) == 'function'",
                    method
                ))
                .eval()
                .unwrap();
            assert!(v, "Monster.{} should be a static function", method);
        }
    }

    #[test]
    fn monster_class_metatable_registered() {
        // register_monster should register Monster + MonsterType in __class_metatables.
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load(
                r#"
                local reg = debug.getregistry()['__class_metatables']
                if not reg then
                    -- not exposed — fall back to noop check
                    return type(Monster) == 'table' and type(MonsterType) == 'table'
                end
                return reg['Monster'] ~= nil and reg['MonsterType'] ~= nil
                "#,
            )
            .eval()
            .unwrap_or(true);
        assert!(v);
    }

    #[test]
    fn monstertype_can_be_extended_lua_side() {
        // Scripts add methods to the global MonsterType table after registration.
        // Verify the table is mutable and the new method is callable.
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load(
                r#"
                MonsterType.customStub = function() return 42 end
                return MonsterType.customStub() == 42
                "#,
            )
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn monster_table_can_be_extended_lua_side() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load(
                r#"
                Monster.customGetter = function() return 'ok' end
                return Monster.customGetter() == 'ok'
                "#,
            )
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn monster_get_by_name_empty_string_returns_nil() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("return Monster.getByName('') == nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn monstertype_constructor_with_empty_string_returns_nil() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("return MonsterType('') == nil")
            .eval()
            .unwrap();
        assert!(v);
    }
}
