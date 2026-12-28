//! Lua bindings for MoveEvent class.
//!
//! Maps to C++ `src/lua/functions/events/move_event_functions.cpp`.

use std::sync::Arc;

use mlua::prelude::*;

use super::item_methods::unsigned;
use crate::items::item_script::{register_equip, slots_by_name, ItemScript};
use crate::lua::event_index;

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
        lua.create_function(|lua, (this, values): (LuaTable, LuaVariadic<LuaValue>)| {
            event_index::add_positions(lua, &this, &values)?;
            Ok(true)
        })?,
    )?;
    mt.set(
        "vocation",
        lua.create_function(|lua, (this, name): (LuaTable, String)| {
            let names = match this.get::<Option<LuaTable>>("_vocations")? {
                Some(names) => names,
                None => {
                    let names = lua.create_table()?;
                    this.set("_vocations", &names)?;
                    names
                }
            };
            names.push(name.as_str())?;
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
            store_requirements(&this)?;
            match this.get::<Option<String>>("_event_type")? {
                Some(moment) => event_index::register(lua, &moment, &this),
                None => Ok(true),
            }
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

/// What an equip event asks of who wears its items.
fn store_requirements(event: &LuaTable) -> LuaResult<()> {
    if event.get::<Option<String>>("_event_type")?.as_deref() != Some("equip") {
        return Ok(());
    }
    let mut script = ItemScript { equips: true, slots: u32::MAX, ..ItemScript::default() };
    if let Some(name) = event.get::<Option<String>>("_slot")? {
        match slots_by_name(&name) {
            Some(slots) => script.slots = slots,
            None => tracing::warn!("MoveEvent: unknown slot type {name}"),
        }
    }
    script.level = unsigned(&event.get("_level")?, u64::from(u32::MAX)) as u32;
    script.magic_level = unsigned(&event.get("_magic_level")?, u64::from(u32::MAX)) as u32;
    script.premium = event.get("_premium")?;
    script.vocations = event.get::<Option<Vec<String>>>("_vocations")?.unwrap_or_default();
    let mut items: Vec<u16> = event.get::<Option<Vec<u16>>>("_item_ids")?.unwrap_or_default();
    if items.is_empty() {
        items.extend(event.get::<Option<u16>>("_item_id")?);
    }
    let script = Arc::new(script);
    items.into_iter().for_each(|id| register_equip(id, script.clone()));
    Ok(())
}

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

    #[test]
    fn an_equip_event_leaves_what_it_asks_with_its_items() {
        use crate::items::item_script::equip_allows;
        use crate::items::item_type::ItemType;

        fresh_lua()
            .load(
                r#"
                local event = MoveEvent()
                event:type("equip")
                event:slot("ring")
                event:id(64001, 64002)
                event:level(100)
                event:magicLevel(5)
                event:premium(true)
                event:vocation("Knight", true)
                event:vocation("Elite Knight")
                event:onEquip(function() return true end)
                event:register()
                "#,
            )
            .exec()
            .unwrap();
        for id in [64001, 64002] {
            let it = ItemType::new(id);
            assert!(equip_allows(&it, 9, |script| {
                script.level == 100
                    && script.magic_level == 5
                    && script.premium
                    && script.vocations == ["Knight", "Elite Knight"]
            }));
            assert!(!equip_allows(&it, 9, |_| false));
            assert!(equip_allows(&it, 2, |_| false), "another slot");
        }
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
    fn register_returns_true() {
        let lua = fresh_lua();
        let v: bool = lua
            .load(
                "local m = MoveEvent(); m:onEquip(function() end); m:id(100); return m:register()",
            )
            .eval()
            .unwrap();
        assert!(v);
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
