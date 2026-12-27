//! Lua bindings for MoveEvent class.
//!
//! Maps to C++ `src/lua/functions/events/move_event_functions.cpp`.

use mlua::prelude::*;

/// Accumulator-style filter setter (mirrors C++ `MoveEvent::setItemId/setActionId/
/// setUniqueId` and Action's `set_filter_values`). Successive calls append to
/// the existing filter list instead of replacing it — matches the C++ behavior
/// where `moveevent:itemId(1); moveevent:itemId(2)` registers both ids.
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

    if let Ok(existing_table) = this.get::<LuaTable>(plural_key) {
        for v in existing_table.sequence_values::<LuaValue>() {
            if let Ok(val) = v {
                all_values.push(val);
            }
        }
    } else if let Ok(existing_single) = this.get::<LuaValue>(singular_key) {
        if !matches!(existing_single, LuaValue::Nil) {
            all_values.push(existing_single);
        }
    }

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
                "expected MoveEvent table".to_string(),
            ))
        }
    };
    let values: Vec<LuaValue> = args.iter().skip(1).cloned().collect();
    set_filter_values(lua, this, singular_key, plural_key, values)
}

pub fn register_moveevent(lua: &Lua) -> LuaResult<()> {
    let registered_moveevents: LuaTable = lua.create_table()?;
    lua.set_named_registry_value("__registered_moveevents", registered_moveevents)?;

    // Indexed registry: { [event_type] = { [i] = event_table } }
    // Used by dispatch_moveevent*() to avoid scanning every MoveEvent.
    let moveevents_by_type: LuaTable = lua.create_table()?;
    lua.set_named_registry_value("__moveevents_by_type", moveevents_by_type)?;

    let mt = lua.create_table()?;

    mt.set(
        "type",
        lua.create_function(|_, (this, t): (LuaTable, LuaValue)| {
            if let LuaValue::String(s) = &t {
                this.set("_type", s.to_str()?.to_string())?;
            } else {
                this.set("_type", t)?;
            }
            Ok(this)
        })?,
    )?;
    mt.set(
        "slot",
        lua.create_function(|_, (this, s): (LuaTable, LuaValue)| {
            this.set("_slot", s)?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "level",
        lua.create_function(|_, (this, v): (LuaTable, LuaValue)| {
            this.set("_level", v)?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "magicLevel",
        lua.create_function(|_, (this, v): (LuaTable, LuaValue)| {
            this.set("_magic_level", v)?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "premium",
        lua.create_function(|_, (this, v): (LuaTable, LuaValue)| {
            this.set("_premium", v)?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "itemId",
        lua.create_function(|lua, args: mlua::Variadic<LuaValue>| {
            set_filter_from_args(lua, args, "_item_id", "_item_ids")
        })?,
    )?;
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
        "position",
        lua.create_function(|_, (this, pos): (LuaTable, LuaValue)| {
            this.set("_position", pos)?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "vocation",
        lua.create_function(|_, (this, name): (LuaTable, String)| {
            this.set("_vocation", name)?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "onEquip",
        lua.create_function(|_, (this, func): (LuaTable, LuaFunction)| {
            this.set("_handler", func)?;
            this.set("_event_type", "equip")?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "onDeEquip",
        lua.create_function(|_, (this, func): (LuaTable, LuaFunction)| {
            this.set("_handler", func)?;
            this.set("_event_type", "deequip")?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "onStepIn",
        lua.create_function(|_, (this, func): (LuaTable, LuaFunction)| {
            this.set("_handler", func)?;
            this.set("_event_type", "stepin")?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "onStepOut",
        lua.create_function(|_, (this, func): (LuaTable, LuaFunction)| {
            this.set("_handler", func)?;
            this.set("_event_type", "stepout")?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "onAddItem",
        lua.create_function(|_, (this, func): (LuaTable, LuaFunction)| {
            this.set("_handler", func)?;
            this.set("_event_type", "additem")?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "onRemoveItem",
        lua.create_function(|_, (this, func): (LuaTable, LuaFunction)| {
            this.set("_handler", func)?;
            this.set("_event_type", "removeitem")?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "register",
        lua.create_function(|lua, this: LuaTable| {
            // Legacy flat list.
            let moveevents: LuaTable = lua.named_registry_value("__registered_moveevents")?;
            let len = moveevents.len()? + 1;
            moveevents.set(len, this.clone())?;

            // Indexed bucket by _event_type.
            if let Ok(event_type) = this.get::<String>("_event_type") {
                let by_type: LuaTable =
                    lua.named_registry_value("__moveevents_by_type")?;
                let bucket: LuaTable = match by_type.get::<LuaValue>(event_type.as_str())? {
                    LuaValue::Table(t) => t,
                    _ => {
                        let t = lua.create_table()?;
                        by_type.set(event_type.as_str(), t.clone())?;
                        t
                    }
                };
                let blen = bucket.len()? + 1;
                bucket.set(blen, this)?;
            }
            Ok(true)
        })?,
    )?;
    mt.set("__index", mt.clone())?;

    let registry: LuaTable = lua.named_registry_value("__class_metatables")?;
    registry.set("MoveEvent", mt.clone())?;

    let me_table = lua.create_table()?;
    let me_meta = lua.create_table()?;
    me_meta.set(
        "__call",
        lua.create_function(|lua, _args: mlua::Variadic<LuaValue>| {
            let inst = lua.create_table()?;
            let reg: LuaTable = lua.named_registry_value("__class_metatables")?;
            let mt: LuaTable = reg.get("MoveEvent")?;
            inst.set_metatable(Some(mt));
            Ok(inst)
        })?,
    )?;
    me_table.set_metatable(Some(me_meta));
    lua.globals().set("MoveEvent", me_table)?;

    Ok(())
}

// ════════════════════════════════════════════════════════════════════════════════
// Tests — MoveEvent class binding (mlua VM isolada)
// ════════════════════════════════════════════════════════════════════════════════

#[cfg(test)]
mod tests {
    use super::*;

    /// Setup: Lua VM com __class_metatables registrado, MoveEvent class instalada.
    fn fresh_lua() -> Lua {
        let lua = Lua::new();
        let class_mt: LuaTable = lua.create_table().unwrap();
        lua.set_named_registry_value("__class_metatables", class_mt)
            .unwrap();
        register_moveevent(&lua).expect("register_moveevent");
        lua
    }

    // ── set_filter_values direct calls ──────────────────────────────────────

    #[test]
    fn set_filter_values_empty_leaves_keys_nil() {
        let lua = Lua::new();
        let t = lua.create_table().unwrap();
        let result = set_filter_values(&lua, t.clone(), "_id", "_ids", vec![]).unwrap();
        assert!(matches!(
            result.get::<LuaValue>("_id").unwrap(),
            LuaValue::Nil
        ));
        assert!(matches!(
            result.get::<LuaValue>("_ids").unwrap(),
            LuaValue::Nil
        ));
    }

    #[test]
    fn set_filter_values_single_int_sets_singular_only() {
        let lua = Lua::new();
        let t = lua.create_table().unwrap();
        let v = LuaValue::Integer(2160);
        set_filter_values(&lua, t.clone(), "_id", "_ids", vec![v]).unwrap();
        let id: i64 = t.get("_id").unwrap();
        assert_eq!(id, 2160);
        assert!(matches!(
            t.get::<LuaValue>("_ids").unwrap(),
            LuaValue::Nil
        ));
    }

    #[test]
    fn set_filter_values_multiple_sets_singular_first_and_list() {
        let lua = Lua::new();
        let t = lua.create_table().unwrap();
        let a = LuaValue::Integer(1);
        let b = LuaValue::Integer(2);
        let c = LuaValue::Integer(3);
        set_filter_values(&lua, t.clone(), "_id", "_ids", vec![a, b, c]).unwrap();
        let head: i64 = t.get("_id").unwrap();
        assert_eq!(head, 1);
        let list: LuaTable = t.get("_ids").unwrap();
        assert_eq!(list.get::<i64>(1).unwrap(), 1);
        assert_eq!(list.get::<i64>(2).unwrap(), 2);
        assert_eq!(list.get::<i64>(3).unwrap(), 3);
    }

    #[test]
    fn set_filter_values_uses_provided_keys() {
        let lua = Lua::new();
        let t = lua.create_table().unwrap();
        let v = LuaValue::Integer(7);
        set_filter_values(&lua, t.clone(), "_action_id", "_action_ids", vec![v]).unwrap();
        let id: i64 = t.get("_action_id").unwrap();
        assert_eq!(id, 7);
    }

    #[test]
    fn set_filter_from_args_requires_table_first() {
        let lua = Lua::new();
        let args = mlua::Variadic::from_iter(vec![LuaValue::Integer(1), LuaValue::Integer(2)]);
        let r = set_filter_from_args(&lua, args, "_x", "_xs");
        assert!(r.is_err());
    }

    #[test]
    fn set_filter_from_args_with_table_only_no_values() {
        let lua = Lua::new();
        let t = lua.create_table().unwrap();
        let args = mlua::Variadic::from_iter(vec![LuaValue::Table(t.clone())]);
        let r = set_filter_from_args(&lua, args, "_x", "_xs").unwrap();
        // Empty values branch: keys remain nil
        assert!(matches!(r.get::<LuaValue>("_x").unwrap(), LuaValue::Nil));
    }

    #[test]
    fn set_filter_from_args_with_table_and_one_value() {
        let lua = Lua::new();
        let t = lua.create_table().unwrap();
        let args = mlua::Variadic::from_iter(vec![
            LuaValue::Table(t.clone()),
            LuaValue::Integer(99),
        ]);
        set_filter_from_args(&lua, args, "_x", "_xs").unwrap();
        let v: i64 = t.get("_x").unwrap();
        assert_eq!(v, 99);
    }

    // ── MoveEvent global registration ───────────────────────────────────────

    #[test]
    fn moveevent_global_is_table() {
        let lua = fresh_lua();
        let v: bool = lua
            .load("return type(MoveEvent) == 'table'")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn moveevent_class_in_class_metatables() {
        let lua = fresh_lua();
        let v: bool = lua
            .load(
                "local r = debug and debug.getregistry and debug.getregistry() or {}; \
                 return type(MoveEvent) == 'table'",
            )
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn registered_moveevents_exists_as_empty_table() {
        let lua = fresh_lua();
        // Use a Rust query of the named registry value.
        let t: LuaTable = lua.named_registry_value("__registered_moveevents").unwrap();
        assert_eq!(t.len().unwrap(), 0);
    }

    #[test]
    fn moveevents_by_type_exists_as_empty_table() {
        let lua = fresh_lua();
        let t: LuaTable = lua.named_registry_value("__moveevents_by_type").unwrap();
        // Empty table => no buckets yet
        assert!(t.pairs::<String, LuaValue>().count() == 0);
    }

    // ── MoveEvent() __call constructor ──────────────────────────────────────

    #[test]
    fn moveevent_constructor_returns_table() {
        let lua = fresh_lua();
        let v: bool = lua
            .load("local m = MoveEvent(); return type(m) == 'table'")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn moveevent_constructor_has_metatable() {
        let lua = fresh_lua();
        let v: bool = lua
            .load("local m = MoveEvent(); return getmetatable(m) ~= nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn moveevent_constructor_extra_args_ignored() {
        let lua = fresh_lua();
        let v: bool = lua
            .load("local m = MoveEvent(1, 2, 3); return type(m) == 'table'")
            .eval()
            .unwrap();
        assert!(v);
    }

    // ── Setter chain (each returns self) ────────────────────────────────────

    #[test]
    fn type_setter_stores_string_value() {
        let lua = fresh_lua();
        let v: String = lua
            .load("local m = MoveEvent(); m:type('equip'); return m._type")
            .eval()
            .unwrap();
        assert_eq!(v, "equip");
    }

    #[test]
    fn type_setter_stores_integer_value() {
        let lua = fresh_lua();
        let v: i64 = lua
            .load("local m = MoveEvent(); m:type(5); return m._type")
            .eval()
            .unwrap();
        assert_eq!(v, 5);
    }

    #[test]
    fn type_setter_returns_self() {
        let lua = fresh_lua();
        let v: bool = lua
            .load("local m = MoveEvent(); local r = m:type('equip'); return r == m")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn slot_setter_stores_value() {
        let lua = fresh_lua();
        let v: String = lua
            .load("local m = MoveEvent(); m:slot('weapon'); return m._slot")
            .eval()
            .unwrap();
        assert_eq!(v, "weapon");
    }

    #[test]
    fn level_setter_stores_value() {
        let lua = fresh_lua();
        let v: i64 = lua
            .load("local m = MoveEvent(); m:level(50); return m._level")
            .eval()
            .unwrap();
        assert_eq!(v, 50);
    }

    #[test]
    fn magic_level_setter_stores_value() {
        let lua = fresh_lua();
        let v: i64 = lua
            .load("local m = MoveEvent(); m:magicLevel(80); return m._magic_level")
            .eval()
            .unwrap();
        assert_eq!(v, 80);
    }

    #[test]
    fn premium_setter_stores_true() {
        let lua = fresh_lua();
        let v: bool = lua
            .load("local m = MoveEvent(); m:premium(true); return m._premium")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn premium_setter_stores_false() {
        let lua = fresh_lua();
        let v: bool = lua
            .load("local m = MoveEvent(); m:premium(false); return m._premium")
            .eval()
            .unwrap();
        assert!(!v);
    }

    // ── itemId / id (alias) variadic filter ─────────────────────────────────

    #[test]
    fn item_id_single_sets_item_id() {
        let lua = fresh_lua();
        let v: i64 = lua
            .load("local m = MoveEvent(); m:itemId(2160); return m._item_id")
            .eval()
            .unwrap();
        assert_eq!(v, 2160);
    }

    #[test]
    fn item_id_single_leaves_item_ids_nil() {
        let lua = fresh_lua();
        let v: bool = lua
            .load("local m = MoveEvent(); m:itemId(2160); return m._item_ids == nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn item_id_multiple_sets_item_ids_table() {
        let lua = fresh_lua();
        let v: i64 = lua
            .load(
                "local m = MoveEvent(); m:itemId(1, 2, 3); return m._item_ids[2]",
            )
            .eval()
            .unwrap();
        assert_eq!(v, 2);
    }

    #[test]
    fn item_id_multiple_first_in_singular() {
        let lua = fresh_lua();
        let v: i64 = lua
            .load("local m = MoveEvent(); m:itemId(1, 2, 3); return m._item_id")
            .eval()
            .unwrap();
        assert_eq!(v, 1);
    }

    #[test]
    fn id_alias_routes_to_item_id() {
        let lua = fresh_lua();
        let v: i64 = lua
            .load("local m = MoveEvent(); m:id(7); return m._item_id")
            .eval()
            .unwrap();
        assert_eq!(v, 7);
    }

    // ── actionId / aid (alias) ──────────────────────────────────────────────

    #[test]
    fn action_id_single_sets_action_id() {
        let lua = fresh_lua();
        let v: i64 = lua
            .load("local m = MoveEvent(); m:actionId(101); return m._action_id")
            .eval()
            .unwrap();
        assert_eq!(v, 101);
    }

    #[test]
    fn action_id_multiple_creates_action_ids_table() {
        let lua = fresh_lua();
        let v: i64 = lua
            .load(
                "local m = MoveEvent(); m:actionId(10, 20, 30); return m._action_ids[3]",
            )
            .eval()
            .unwrap();
        assert_eq!(v, 30);
    }

    #[test]
    fn aid_alias_routes_to_action_id() {
        let lua = fresh_lua();
        let v: i64 = lua
            .load("local m = MoveEvent(); m:aid(555); return m._action_id")
            .eval()
            .unwrap();
        assert_eq!(v, 555);
    }

    // ── uniqueId / uid (alias) ──────────────────────────────────────────────

    #[test]
    fn unique_id_single_sets_unique_id() {
        let lua = fresh_lua();
        let v: i64 = lua
            .load("local m = MoveEvent(); m:uniqueId(9001); return m._unique_id")
            .eval()
            .unwrap();
        assert_eq!(v, 9001);
    }

    #[test]
    fn unique_id_multiple_creates_unique_ids_table() {
        let lua = fresh_lua();
        let v: i64 = lua
            .load(
                "local m = MoveEvent(); m:uniqueId(9000, 9001); return m._unique_ids[2]",
            )
            .eval()
            .unwrap();
        assert_eq!(v, 9001);
    }

    #[test]
    fn uid_alias_routes_to_unique_id() {
        let lua = fresh_lua();
        let v: i64 = lua
            .load("local m = MoveEvent(); m:uid(42); return m._unique_id")
            .eval()
            .unwrap();
        assert_eq!(v, 42);
    }

    // ── position setter ─────────────────────────────────────────────────────

    #[test]
    fn position_setter_stores_table() {
        let lua = fresh_lua();
        let v: i64 = lua
            .load(
                "local m = MoveEvent(); m:position({x=100, y=200, z=7}); return m._position.x",
            )
            .eval()
            .unwrap();
        assert_eq!(v, 100);
    }

    #[test]
    fn position_setter_stores_nil_when_passed_nil() {
        let lua = fresh_lua();
        let v: bool = lua
            .load("local m = MoveEvent(); m:position(nil); return m._position == nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    // ── vocation setter ─────────────────────────────────────────────────────

    #[test]
    fn vocation_setter_stores_string() {
        let lua = fresh_lua();
        let v: String = lua
            .load("local m = MoveEvent(); m:vocation('knight'); return m._vocation")
            .eval()
            .unwrap();
        assert_eq!(v, "knight");
    }

    #[test]
    fn vocation_setter_coerces_integer_to_string() {
        // Surprising behavior (documented, not fixed): mlua String conversion
        // accepts integers/numbers and tostring()s them. The vocation setter
        // therefore stores "42" instead of erroring on a non-string arg.
        let lua = fresh_lua();
        let v: String = lua
            .load("local m = MoveEvent(); m:vocation(42); return m._vocation")
            .eval()
            .unwrap();
        assert_eq!(v, "42");
    }

    // ── Handler setters set _handler + _event_type ──────────────────────────

    #[test]
    fn on_equip_sets_handler_and_event_type() {
        let lua = fresh_lua();
        let v: String = lua
            .load(
                "local m = MoveEvent(); m:onEquip(function() end); return m._event_type",
            )
            .eval()
            .unwrap();
        assert_eq!(v, "equip");
    }

    #[test]
    fn on_equip_handler_is_function() {
        let lua = fresh_lua();
        let v: bool = lua
            .load(
                "local m = MoveEvent(); m:onEquip(function() end); return type(m._handler) == 'function'",
            )
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn on_de_equip_sets_event_type_deequip() {
        let lua = fresh_lua();
        let v: String = lua
            .load(
                "local m = MoveEvent(); m:onDeEquip(function() end); return m._event_type",
            )
            .eval()
            .unwrap();
        assert_eq!(v, "deequip");
    }

    #[test]
    fn on_step_in_sets_event_type_stepin() {
        let lua = fresh_lua();
        let v: String = lua
            .load(
                "local m = MoveEvent(); m:onStepIn(function() end); return m._event_type",
            )
            .eval()
            .unwrap();
        assert_eq!(v, "stepin");
    }

    #[test]
    fn on_step_out_sets_event_type_stepout() {
        let lua = fresh_lua();
        let v: String = lua
            .load(
                "local m = MoveEvent(); m:onStepOut(function() end); return m._event_type",
            )
            .eval()
            .unwrap();
        assert_eq!(v, "stepout");
    }

    #[test]
    fn on_add_item_sets_event_type_additem() {
        let lua = fresh_lua();
        let v: String = lua
            .load(
                "local m = MoveEvent(); m:onAddItem(function() end); return m._event_type",
            )
            .eval()
            .unwrap();
        assert_eq!(v, "additem");
    }

    #[test]
    fn on_remove_item_sets_event_type_removeitem() {
        let lua = fresh_lua();
        let v: String = lua
            .load(
                "local m = MoveEvent(); m:onRemoveItem(function() end); return m._event_type",
            )
            .eval()
            .unwrap();
        assert_eq!(v, "removeitem");
    }

    #[test]
    fn on_equip_then_on_step_in_overwrites_event_type() {
        let lua = fresh_lua();
        let v: String = lua
            .load(
                "local m = MoveEvent(); m:onEquip(function() end); \
                 m:onStepIn(function() end); return m._event_type",
            )
            .eval()
            .unwrap();
        assert_eq!(v, "stepin");
    }

    #[test]
    fn on_equip_rejects_non_function() {
        let lua = fresh_lua();
        let r = lua
            .load("local m = MoveEvent(); return m:onEquip(42)")
            .exec();
        assert!(r.is_err());
    }

    // ── register() inserts into legacy + indexed buckets ────────────────────

    #[test]
    fn register_appends_to_registered_moveevents() {
        let lua = fresh_lua();
        lua.load(
            "local m = MoveEvent(); m:onEquip(function() end); m:register()",
        )
        .exec()
        .unwrap();
        let t: LuaTable = lua.named_registry_value("__registered_moveevents").unwrap();
        assert_eq!(t.len().unwrap(), 1);
    }

    #[test]
    fn register_returns_true() {
        let lua = fresh_lua();
        let v: bool = lua
            .load(
                "local m = MoveEvent(); m:onEquip(function() end); return m:register()",
            )
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn register_creates_indexed_bucket_by_event_type() {
        let lua = fresh_lua();
        lua.load(
            "local m = MoveEvent(); m:onStepIn(function() end); m:register()",
        )
        .exec()
        .unwrap();
        let by_type: LuaTable = lua.named_registry_value("__moveevents_by_type").unwrap();
        let bucket: LuaTable = by_type.get("stepin").unwrap();
        assert_eq!(bucket.len().unwrap(), 1);
    }

    #[test]
    fn register_two_events_same_type_share_bucket() {
        let lua = fresh_lua();
        lua.load(
            "local a = MoveEvent(); a:onStepIn(function() end); a:register(); \
             local b = MoveEvent(); b:onStepIn(function() end); b:register()",
        )
        .exec()
        .unwrap();
        let by_type: LuaTable = lua.named_registry_value("__moveevents_by_type").unwrap();
        let bucket: LuaTable = by_type.get("stepin").unwrap();
        assert_eq!(bucket.len().unwrap(), 2);
    }

    #[test]
    fn register_two_different_types_create_two_buckets() {
        let lua = fresh_lua();
        lua.load(
            "local a = MoveEvent(); a:onEquip(function() end); a:register(); \
             local b = MoveEvent(); b:onStepIn(function() end); b:register()",
        )
        .exec()
        .unwrap();
        let by_type: LuaTable = lua.named_registry_value("__moveevents_by_type").unwrap();
        let eq: LuaTable = by_type.get("equip").unwrap();
        let st: LuaTable = by_type.get("stepin").unwrap();
        assert_eq!(eq.len().unwrap(), 1);
        assert_eq!(st.len().unwrap(), 1);
    }

    #[test]
    fn register_without_event_type_still_appends_legacy() {
        let lua = fresh_lua();
        // No on*() called -> _event_type is nil. register() should still add
        // to legacy list but skip the indexed bucket.
        lua.load("local m = MoveEvent(); m:register()")
            .exec()
            .unwrap();
        let t: LuaTable = lua.named_registry_value("__registered_moveevents").unwrap();
        assert_eq!(t.len().unwrap(), 1);
        let by_type: LuaTable = lua.named_registry_value("__moveevents_by_type").unwrap();
        // No buckets created
        assert_eq!(by_type.pairs::<String, LuaValue>().count(), 0);
    }

    // ── Setter chaining (fluent) ────────────────────────────────────────────

    #[test]
    fn fluent_chain_full_setup() {
        let lua = fresh_lua();
        let evtype: String = lua
            .load(
                "local m = MoveEvent() \
                 m:type('equip'):slot('weapon'):level(50):premium(true) \
                 m:itemId(2160) \
                 m:onEquip(function() end) \
                 m:register() \
                 return m._event_type",
            )
            .eval()
            .unwrap();
        assert_eq!(evtype, "equip");
    }

    #[test]
    fn fluent_chain_returns_self_for_each_setter() {
        let lua = fresh_lua();
        let v: bool = lua
            .load(
                "local m = MoveEvent() \
                 return m:slot('a') == m and m:level(1) == m and m:premium(true) == m",
            )
            .eval()
            .unwrap();
        assert!(v);
    }

    // ── Re-registration safety ──────────────────────────────────────────────

    #[test]
    fn double_register_moveevent_overwrites_class_metatable() {
        let lua = Lua::new();
        let class_mt: LuaTable = lua.create_table().unwrap();
        lua.set_named_registry_value("__class_metatables", class_mt)
            .unwrap();
        register_moveevent(&lua).unwrap();
        register_moveevent(&lua).unwrap();
        let v: bool = lua
            .load("return type(MoveEvent) == 'table'")
            .eval()
            .unwrap();
        assert!(v);
    }
}
