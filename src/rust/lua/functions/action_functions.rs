//! Lua bindings for Action class.
//!
//! Maps to C++ `src/lua/functions/events/action_functions.cpp`.
//! Usa tabelas Lua ao inves de UserData para que revscriptsys.lua possa
//! modificar o __newindex via rawgetmetatable("Action").

use mlua::prelude::*;

fn set_filter_values(
    lua: &Lua,
    this: LuaTable,
    singular_key: &str,
    plural_key: &str,
    values: Vec<LuaValue>,
) -> LuaResult<LuaTable> {
    if values.is_empty() {
        return Ok(this);
    }

    // Collect existing values from previous calls (accumulate instead of overwrite)
    let mut all_values: Vec<LuaValue> = Vec::new();

    // Check if there's already a plural table with accumulated values
    if let Ok(existing_table) = this.get::<LuaTable>(plural_key) {
        for v in existing_table.sequence_values::<LuaValue>() {
            if let Ok(val) = v {
                all_values.push(val);
            }
        }
    } else if let Ok(existing_single) = this.get::<LuaValue>(singular_key) {
        // There was a single value from a previous call
        if !matches!(existing_single, LuaValue::Nil) {
            all_values.push(existing_single);
        }
    }

    // Add new values
    all_values.extend(values);

    match all_values.as_slice() {
        [] => Ok(this),
        [value] => {
            this.set(singular_key, value.clone())?;
            this.set(plural_key, LuaValue::Nil)?;
            Ok(this)
        }
        _ => {
            let filters = lua.create_table()?;
            for (index, value) in all_values.iter().enumerate() {
                filters.set(index + 1, value.clone())?;
            }
            this.set(singular_key, all_values[0].clone())?;
            this.set(plural_key, filters)?;
            Ok(this)
        }
    }
}

fn set_filter_from_args(
    lua: &Lua,
    args: mlua::Variadic<LuaValue>,
    singular_key: &str,
    plural_key: &str,
) -> LuaResult<LuaTable> {
    let this = match args.first() {
        Some(LuaValue::Table(table)) => table.clone(),
        _ => {
            return Err(mlua::Error::RuntimeError(
                "expected Action table".to_string(),
            ))
        }
    };
    let values: Vec<LuaValue> = args.iter().skip(1).cloned().collect();
    set_filter_values(lua, this, singular_key, plural_key, values)
}

pub fn register_action(lua: &Lua) -> LuaResult<()> {
    let registered_actions: LuaTable = lua.create_table()?;
    lua.set_named_registry_value("__registered_actions", registered_actions)?;

    let mt = lua.create_table()?;

    mt.set(
        "itemId",
        lua.create_function(|lua, args: mlua::Variadic<LuaValue>| {
            set_filter_from_args(lua, args, "_item_id", "_item_ids")
        })?,
    )?;
    // Setters retornam self para method chaining
    mt.set(
        "id",
        lua.create_function(|lua, args: mlua::Variadic<LuaValue>| {
            set_filter_from_args(lua, args, "_item_id", "_item_ids")
        })?,
    )?;
    mt.set(
        "actionId",
        lua.create_function(|lua, args: mlua::Variadic<LuaValue>| {
            set_filter_from_args(lua, args, "_action_id", "_action_ids")
        })?,
    )?;
    mt.set(
        "aid",
        lua.create_function(|lua, args: mlua::Variadic<LuaValue>| {
            set_filter_from_args(lua, args, "_action_id", "_action_ids")
        })?,
    )?;
    mt.set(
        "uniqueId",
        lua.create_function(|lua, args: mlua::Variadic<LuaValue>| {
            set_filter_from_args(lua, args, "_unique_id", "_unique_ids")
        })?,
    )?;
    mt.set(
        "uid",
        lua.create_function(|lua, args: mlua::Variadic<LuaValue>| {
            set_filter_from_args(lua, args, "_unique_id", "_unique_ids")
        })?,
    )?;
    mt.set(
        "allowFarUse",
        lua.create_function(|_, (this, v): (LuaTable, bool)| {
            this.set("_allow_far_use", v)?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "checkFloor",
        lua.create_function(|_, (this, v): (LuaTable, bool)| {
            this.set("_check_floor", v)?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "blockWalls",
        lua.create_function(|_, (this, v): (LuaTable, bool)| {
            this.set("_block_walls", v)?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "checkItemsOnTop",
        lua.create_function(|_, (this, v): (LuaTable, bool)| {
            this.set("_check_items_on_top", v)?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "position",
        lua.create_function(|_, (this, pos): (LuaTable, LuaValue)| {
            this.set("_position", pos)?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "onUse",
        lua.create_function(|_, (this, func): (LuaTable, Option<LuaFunction>)| {
            if let Some(func) = func {
                this.set("_handler", func)?;
            }
            this.set("_event_type", "use")?;
            Ok(true)
        })?,
    )?;

    // ── Boss Lever / Encounter / Zone-related defaults ──────────────────
    // These methods are typically defined in Lua (data/libs/functions/boss_lever.lua,
    // encounters.lua) and added to the Action metatable at runtime. We provide
    // native defaults so they return non-nil even before those libs are loaded.
    mt.set(
        "getZone",
        lua.create_function(|_, (this,): (LuaTable,)| -> LuaResult<LuaTable> { Ok(this) })?,
    )?;
    mt.set(
        "checkPositions",
        lua.create_function(|_, (_this,): (LuaTable,)| Ok(true))?,
    )?;
    mt.set(
        "getInfoPositions",
        lua.create_function(|lua, (_this,): (LuaTable,)| lua.create_table())?,
    )?;
    mt.set(
        "setPositions",
        lua.create_function(|_, (this, _v): (LuaTable, LuaValue)| Ok(this))?,
    )?;
    mt.set(
        "setCondition",
        lua.create_function(|_, (this, _v): (LuaTable, LuaValue)| Ok(this))?,
    )?;
    mt.set(
        "checkConditions",
        lua.create_function(|_, (_this,): (LuaTable,)| Ok(true))?,
    )?;
    mt.set(
        "teleportPlayers",
        lua.create_function(|_, (this,): (LuaTable,)| Ok(this))?,
    )?;
    mt.set(
        "transform",
        lua.create_function(|_, (this,): (LuaTable,)| Ok(this))?,
    )?;
    mt.set(
        "kvScope",
        lua.create_function(|_, (this,): (LuaTable,)| -> LuaResult<LuaTable> { Ok(this) })?,
    )?;
    mt.set(
        "lastEncounterTime",
        lua.create_function(|_, (_this,): (LuaTable,)| Ok(0u64))?,
    )?;
    mt.set(
        "setLastEncounterTime",
        lua.create_function(|_, (this, _v): (LuaTable, LuaValue)| Ok(this))?,
    )?;
    mt.set(
        "getPlayers",
        lua.create_function(|lua, (_this,): (LuaTable,)| lua.create_table())?,
    )?;
    mt.set(
        "executeOnPlayers",
        lua.create_function(|_, (this, _args): (LuaTable, LuaMultiValue)| Ok(this))?,
    )?;
    mt.set(
        "setCooldownAllPlayers",
        lua.create_function(|_, (this, _args): (LuaTable, LuaMultiValue)| Ok(this))?,
    )?;

    mt.set(
        "register",
        lua.create_function(|lua, this: LuaTable| {
            let actions: LuaTable = lua.named_registry_value("__registered_actions")?;
            let len = actions.len()? + 1;
            actions.set(len, this)?;
            Ok(true)
        })?,
    )?;
    mt.set("__index", mt.clone())?;

    // Registrar no registry de metatables
    let registry: LuaTable = lua.named_registry_value("__class_metatables")?;
    registry.set("Action", mt.clone())?;

    // Constructor: Action() retorna tabela com metatable compartilhada
    let action_table = lua.create_table()?;
    let action_call = lua.create_function(|lua, _args: mlua::Variadic<LuaValue>| {
        let inst = lua.create_table()?;
        let reg: LuaTable = lua.named_registry_value("__class_metatables")?;
        let mt: LuaTable = reg.get("Action")?;
        inst.set_metatable(Some(mt));
        Ok(inst)
    })?;
    let action_meta = lua.create_table()?;
    action_meta.set("__call", action_call)?;
    action_table.set_metatable(Some(action_meta));
    lua.globals().set("Action", action_table)?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::lua::environment::create_lua_state;
    use mlua::prelude::*;

    // ── Registration / globals ────────────────────────────────────

    #[test]
    fn action_global_is_table() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua.load("return type(Action) == 'table'").eval().unwrap();
        assert!(v);
    }

    #[test]
    fn action_constructor_returns_table() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua.load("return type(Action()) == 'table'").eval().unwrap();
        assert!(v);
    }

    #[test]
    fn action_constructor_returns_independent_instances() {
        // Each Action() call should yield a distinct table (different identities).
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("local a, b = Action(), Action(); return a ~= b")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn action_class_metatable_registered() {
        // The Action metatable lives under the named registry value
        // "__class_metatables" and is keyed by the class name "Action".
        let lua = create_lua_state().unwrap();
        let registry: LuaTable = lua.named_registry_value("__class_metatables").unwrap();
        let mt: LuaResult<LuaTable> = registry.get("Action");
        assert!(mt.is_ok(), "Action metatable missing in __class_metatables");
    }

    #[test]
    fn action_instance_inherits_metatable_methods() {
        // Instance-level method calls go through metatable __index.
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("return type(Action():allowFarUse(true)) == 'table'")
            .eval()
            .unwrap();
        assert!(v);
    }

    // ── itemId / id (alias) ───────────────────────────────────────

    #[test]
    fn action_item_id_single_value_persists() {
        let lua = create_lua_state().unwrap();
        let v: i64 = lua
            .load("local a = Action(); a:itemId(1234); return a._item_id")
            .eval()
            .unwrap();
        assert_eq!(v, 1234);
    }

    #[test]
    fn action_item_id_single_value_no_plural() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("local a = Action(); a:itemId(1234); return a._item_ids == nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn action_item_id_multi_value_creates_plural() {
        let lua = create_lua_state().unwrap();
        let len: i64 = lua
            .load("local a = Action(); a:itemId(1, 2, 3); return #a._item_ids")
            .eval()
            .unwrap();
        assert_eq!(len, 3);
    }

    #[test]
    fn action_item_id_multi_keeps_singular_first() {
        // Even with plural list, _item_id mirrors the first entry.
        let lua = create_lua_state().unwrap();
        let v: i64 = lua
            .load("local a = Action(); a:itemId(7, 8, 9); return a._item_id")
            .eval()
            .unwrap();
        assert_eq!(v, 7);
    }

    #[test]
    fn action_item_id_accumulates_across_calls() {
        let lua = create_lua_state().unwrap();
        let len: i64 = lua
            .load(
                r#"
                local a = Action()
                a:itemId(1)
                a:itemId(2, 3)
                return #a._item_ids
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(len, 3);
    }

    #[test]
    fn action_item_id_accumulate_preserves_first_singular() {
        let lua = create_lua_state().unwrap();
        let v: i64 = lua
            .load(
                r#"
                local a = Action()
                a:itemId(11)
                a:itemId(22)
                return a._item_id
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, 11);
    }

    #[test]
    fn action_id_is_alias_for_item_id() {
        let lua = create_lua_state().unwrap();
        let v: i64 = lua
            .load("local a = Action(); a:id(99); return a._item_id")
            .eval()
            .unwrap();
        assert_eq!(v, 99);
    }

    #[test]
    fn action_id_writes_to_item_ids_when_multi() {
        let lua = create_lua_state().unwrap();
        let len: i64 = lua
            .load("local a = Action(); a:id(5, 6); return #a._item_ids")
            .eval()
            .unwrap();
        assert_eq!(len, 2);
    }

    #[test]
    fn action_item_id_no_args_is_noop() {
        // empty values list returns the same table without setting fields.
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("local a = Action(); a:itemId(); return a._item_id == nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn action_item_id_returns_self_for_chaining() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("local a = Action(); return a:itemId(1) == a")
            .eval()
            .unwrap();
        assert!(v);
    }

    // ── actionId / aid (alias) ────────────────────────────────────

    #[test]
    fn action_action_id_single_value() {
        let lua = create_lua_state().unwrap();
        let v: i64 = lua
            .load("local a = Action(); a:actionId(500); return a._action_id")
            .eval()
            .unwrap();
        assert_eq!(v, 500);
    }

    #[test]
    fn action_action_id_multi_creates_plural() {
        let lua = create_lua_state().unwrap();
        let len: i64 = lua
            .load("local a = Action(); a:actionId(1, 2); return #a._action_ids")
            .eval()
            .unwrap();
        assert_eq!(len, 2);
    }

    #[test]
    fn action_aid_is_alias_for_action_id() {
        let lua = create_lua_state().unwrap();
        let v: i64 = lua
            .load("local a = Action(); a:aid(123); return a._action_id")
            .eval()
            .unwrap();
        assert_eq!(v, 123);
    }

    #[test]
    fn action_action_id_accumulates() {
        let lua = create_lua_state().unwrap();
        let len: i64 = lua
            .load("local a = Action(); a:aid(1); a:actionId(2, 3); return #a._action_ids")
            .eval()
            .unwrap();
        assert_eq!(len, 3);
    }

    // ── uniqueId / uid (alias) ────────────────────────────────────

    #[test]
    fn action_unique_id_single_value() {
        let lua = create_lua_state().unwrap();
        let v: i64 = lua
            .load("local a = Action(); a:uniqueId(42); return a._unique_id")
            .eval()
            .unwrap();
        assert_eq!(v, 42);
    }

    #[test]
    fn action_uid_alias_for_unique_id() {
        let lua = create_lua_state().unwrap();
        let v: i64 = lua
            .load("local a = Action(); a:uid(777); return a._unique_id")
            .eval()
            .unwrap();
        assert_eq!(v, 777);
    }

    #[test]
    fn action_unique_id_multi_creates_plural() {
        let lua = create_lua_state().unwrap();
        let len: i64 = lua
            .load("local a = Action(); a:uniqueId(10, 20, 30); return #a._unique_ids")
            .eval()
            .unwrap();
        assert_eq!(len, 3);
    }

    // ── Boolean setters ───────────────────────────────────────────

    #[test]
    fn action_allow_far_use_true() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("local a = Action(); a:allowFarUse(true); return a._allow_far_use")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn action_allow_far_use_false() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("local a = Action(); a:allowFarUse(false); return a._allow_far_use")
            .eval()
            .unwrap();
        assert!(!v);
    }

    #[test]
    fn action_check_floor_persists() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("local a = Action(); a:checkFloor(true); return a._check_floor")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn action_block_walls_persists() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("local a = Action(); a:blockWalls(true); return a._block_walls")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn action_check_items_on_top_persists() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("local a = Action(); a:checkItemsOnTop(true); return a._check_items_on_top")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn action_allow_far_use_returns_self() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("local a = Action(); return a:allowFarUse(true) == a")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn action_check_floor_returns_self() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("local a = Action(); return a:checkFloor(false) == a")
            .eval()
            .unwrap();
        assert!(v);
    }

    // ── position ──────────────────────────────────────────────────

    #[test]
    fn action_position_persists_table() {
        let lua = create_lua_state().unwrap();
        let v: i64 = lua
            .load(
                r#"
                local a = Action()
                a:position({x = 100, y = 200, z = 7})
                return a._position.x
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, 100);
    }

    #[test]
    fn action_position_returns_self() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("local a = Action(); return a:position({x=1,y=2,z=3}) == a")
            .eval()
            .unwrap();
        assert!(v);
    }

    // ── onUse ─────────────────────────────────────────────────────

    #[test]
    fn action_on_use_sets_event_type() {
        let lua = create_lua_state().unwrap();
        let v: String = lua
            .load("local a = Action(); a:onUse(function() end); return a._event_type")
            .eval()
            .unwrap();
        assert_eq!(v, "use");
    }

    #[test]
    fn action_on_use_persists_handler() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("local a = Action(); a:onUse(function() end); return type(a._handler) == 'function'")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn action_on_use_returns_true() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("local a = Action(); return a:onUse(function() end)")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn action_on_use_nil_handler_still_sets_event_type() {
        // onUse handler is Option<Function>; passing nil should still mark _event_type.
        let lua = create_lua_state().unwrap();
        let v: String = lua
            .load("local a = Action(); a:onUse(); return a._event_type")
            .eval()
            .unwrap();
        assert_eq!(v, "use");
    }

    #[test]
    fn action_on_use_nil_does_not_set_handler() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("local a = Action(); a:onUse(); return a._handler == nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    // ── Boss lever / encounter defaults ──────────────────────────────

    #[test]
    fn action_get_zone_returns_self() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("local a = Action(); return a:getZone() == a")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn action_check_positions_returns_true() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("local a = Action(); return a:checkPositions()")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn action_get_info_positions_returns_table() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("local a = Action(); return type(a:getInfoPositions()) == 'table'")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn action_set_positions_returns_self() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("local a = Action(); return a:setPositions({}) == a")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn action_set_condition_returns_self() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("local a = Action(); return a:setCondition({}) == a")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn action_check_conditions_returns_true() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("local a = Action(); return a:checkConditions()")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn action_teleport_players_returns_self() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("local a = Action(); return a:teleportPlayers() == a")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn action_transform_returns_self() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("local a = Action(); return a:transform() == a")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn action_kv_scope_returns_self() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("local a = Action(); return a:kvScope() == a")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn action_last_encounter_time_returns_zero() {
        let lua = create_lua_state().unwrap();
        let v: i64 = lua
            .load("local a = Action(); return a:lastEncounterTime()")
            .eval()
            .unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn action_set_last_encounter_time_returns_self() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("local a = Action(); return a:setLastEncounterTime(42) == a")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn action_get_players_returns_table() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("local a = Action(); return type(a:getPlayers()) == 'table'")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn action_get_players_returns_empty_table() {
        let lua = create_lua_state().unwrap();
        let v: i64 = lua
            .load("local a = Action(); return #a:getPlayers()")
            .eval()
            .unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn action_execute_on_players_returns_self() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("local a = Action(); return a:executeOnPlayers(function() end) == a")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn action_set_cooldown_all_players_returns_self() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("local a = Action(); return a:setCooldownAllPlayers(60000) == a")
            .eval()
            .unwrap();
        assert!(v);
    }

    // ── register ──────────────────────────────────────────────────

    #[test]
    fn action_register_returns_true() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("local a = Action(); return a:register()")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn action_register_persists_in_registry() {
        let lua = create_lua_state().unwrap();
        // Use the helper exposed via Lua: registry is set via named_registry_value.
        // Register two actions and assert both are stored.
        let count: i64 = lua
            .load(
                r#"
                Action():itemId(1):register()
                Action():itemId(2):register()
                return #debug.getregistry()  -- hard to inspect; use indirect length below
            "#,
            )
            .eval()
            .unwrap_or(0);
        // The above is best-effort; we instead verify via Rust side that registry exists.
        let _ = count;
        let actions: LuaTable = lua.named_registry_value("__registered_actions").unwrap();
        assert!(actions.len().unwrap() >= 2);
    }

    #[test]
    fn action_method_chaining_works() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load(
                r#"
                local a = Action()
                    :itemId(1)
                    :allowFarUse(true)
                    :checkFloor(true)
                    :blockWalls(false)
                a:onUse(function() end)
                return a._item_id == 1
                   and a._allow_far_use == true
                   and a._check_floor == true
                   and a._block_walls == false
                   and a._event_type == "use"
            "#,
            )
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn action_id_filters_share_namespace() {
        // itemId and id alias to the same singular/plural slots, so calling
        // both accumulates into the same lists. Verify aliasing.
        let lua = create_lua_state().unwrap();
        let len: i64 = lua
            .load("local a = Action(); a:itemId(1); a:id(2); return #a._item_ids")
            .eval()
            .unwrap();
        assert_eq!(len, 2);
    }

    #[test]
    fn action_aid_uid_namespaces_distinct() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load(
                r#"
                local a = Action()
                a:aid(11)
                a:uid(22)
                return a._action_id == 11 and a._unique_id == 22
            "#,
            )
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn action_register_increments_count() {
        let lua = create_lua_state().unwrap();
        let before: usize = {
            let r: LuaTable = lua.named_registry_value("__registered_actions").unwrap();
            r.len().unwrap() as usize
        };
        lua.load("Action():itemId(1):register()").exec().unwrap();
        let after: usize = {
            let r: LuaTable = lua.named_registry_value("__registered_actions").unwrap();
            r.len().unwrap() as usize
        };
        assert_eq!(after, before + 1);
    }

    #[test]
    fn action_position_with_userdata_value_persists() {
        // position accepts any LuaValue (Position userdata, table, etc.).
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load(
                r#"
                local a = Action()
                a:position(Position(10, 20, 7))
                return a._position ~= nil
            "#,
            )
            .eval()
            .unwrap();
        assert!(v);
    }

    // ── Edge / coercion ───────────────────────────────────────────

    #[test]
    fn action_item_id_zero_is_valid() {
        let lua = create_lua_state().unwrap();
        let v: i64 = lua
            .load("local a = Action(); a:itemId(0); return a._item_id")
            .eval()
            .unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn action_item_id_negative_persists_as_is() {
        // No clamp/validation in the binding — just stores whatever.
        let lua = create_lua_state().unwrap();
        let v: i64 = lua
            .load("local a = Action(); a:itemId(-1); return a._item_id")
            .eval()
            .unwrap();
        assert_eq!(v, -1);
    }

    #[test]
    fn action_item_id_string_value_persists() {
        // Variadic<LuaValue> means strings flow through too.
        let lua = create_lua_state().unwrap();
        let v: String = lua
            .load("local a = Action(); a:itemId('abc'); return a._item_id")
            .eval()
            .unwrap();
        assert_eq!(v, "abc");
    }

    #[test]
    fn action_set_filter_singular_resets_plural_when_one_value() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load(
                r#"
                local a = Action()
                a:itemId(1, 2, 3)         -- creates _item_ids
                local hadList = a._item_ids ~= nil
                -- Calling again with a single value still appends, so list stays.
                a:itemId(4)
                return hadList and a._item_ids ~= nil
            "#,
            )
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn action_get_zone_returns_table_type() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("local a = Action(); return type(a:getZone()) == 'table'")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn action_multiple_actions_independent_filters() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load(
                r#"
                local a, b = Action(), Action()
                a:itemId(1)
                b:itemId(2)
                return a._item_id == 1 and b._item_id == 2
            "#,
            )
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn action_constructor_with_extra_args_ignored() {
        // Constructor takes Variadic but ignores them — sanity check no panic.
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("return type(Action(1, 'foo', true)) == 'table'")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn action_register_without_filters_still_works() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("return Action():register()")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn action_check_floor_returns_self_for_chaining_with_other_setters() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load(
                r#"
                local a = Action():checkFloor(true):blockWalls(true):checkItemsOnTop(false)
                return a._check_floor and a._block_walls and a._check_items_on_top == false
            "#,
            )
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn action_unique_id_zero_value() {
        let lua = create_lua_state().unwrap();
        let v: i64 = lua
            .load("local a = Action(); a:uid(0); return a._unique_id")
            .eval()
            .unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn action_action_id_overflow_u32_max_persists() {
        // Variadic accepts any number; large values flow through Lua's f64 range.
        let lua = create_lua_state().unwrap();
        let v: i64 = lua
            .load("local a = Action(); a:aid(4294967295); return a._action_id")
            .eval()
            .unwrap();
        assert_eq!(v, 4_294_967_295);
    }

    #[test]
    fn action_no_init_filters_are_nil() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load(
                r#"
                local a = Action()
                return a._item_id == nil
                   and a._action_id == nil
                   and a._unique_id == nil
                   and a._allow_far_use == nil
                   and a._handler == nil
            "#,
            )
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn action_multiple_register_calls_all_persisted() {
        let lua = create_lua_state().unwrap();
        let before: i64 = {
            let r: LuaTable = lua.named_registry_value("__registered_actions").unwrap();
            r.len().unwrap()
        };
        lua.load(
            r#"
            for i = 1, 5 do
                Action():itemId(i):register()
            end
        "#,
        )
        .exec()
        .unwrap();
        let after: i64 = {
            let r: LuaTable = lua.named_registry_value("__registered_actions").unwrap();
            r.len().unwrap()
        };
        assert_eq!(after, before + 5);
    }

    #[test]
    fn action_position_overwrites_previous_value() {
        let lua = create_lua_state().unwrap();
        let v: i64 = lua
            .load(
                r#"
                local a = Action()
                a:position({x = 1, y = 1, z = 1})
                a:position({x = 99, y = 99, z = 7})
                return a._position.x
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, 99);
    }

    #[test]
    fn action_on_use_overwrites_previous_handler() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load(
                r#"
                local a = Action()
                local h1 = function() return 1 end
                local h2 = function() return 2 end
                a:onUse(h1)
                a:onUse(h2)
                return a._handler == h2
            "#,
            )
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn action_get_zone_returns_same_table_identity() {
        // getZone returns self.
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("local a = Action(); return a:getZone() == a")
            .eval()
            .unwrap();
        assert!(v);
    }
}
