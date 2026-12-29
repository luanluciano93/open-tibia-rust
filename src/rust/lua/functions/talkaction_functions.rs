//! Lua bindings for TalkAction class.
//!
//! Maps to C++ `src/lua/functions/events/talk_action_functions.cpp`.

use mlua::prelude::*;

/// Accumulator-style filter setter (mirrors C++ `TalkAction::setWords` and
/// Action's `set_filter_values`). Successive calls append words to the existing
/// list instead of replacing — matches C++ behavior where
/// `talkaction:words("/a"); talkaction:words("/b")` registers both phrases.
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

fn set_words_from_args(lua: &Lua, args: mlua::Variadic<LuaValue>) -> LuaResult<LuaTable> {
    let this = match args.first() {
        Some(LuaValue::Table(table)) => table.clone(),
        _ => {
            return Err(mlua::Error::RuntimeError(
                "expected TalkAction table".to_string(),
            ))
        }
    };
    let values: Vec<LuaValue> = args.iter().skip(1).cloned().collect();
    set_filter_values(lua, this, "_words", "_words_list", values)
}

/// `GroupType` by number or by name.
fn group_from_value(value: &LuaValue) -> Option<i64> {
    let group = match value {
        LuaValue::Integer(group) => *group,
        LuaValue::Number(group) => *group as i64,
        LuaValue::String(name) => match &*name.to_string_lossy() {
            "normal" => 1,
            "tutor" => 2,
            "senior tutor" | "seniortutor" => 3,
            "gamemaster" | "gm" => 4,
            "community manager" | "communitymanager" | "cm" => 5,
            "god" => 6,
            "tester" | "test" => 7,
            _ => return None,
        },
        _ => return None,
    };
    (1..=7).contains(&group).then_some(group)
}

pub fn register_talkaction(lua: &Lua) -> LuaResult<()> {
    let registered_talkactions: LuaTable = lua.create_table()?;
    lua.set_named_registry_value("__registered_talkactions", registered_talkactions)?;

    let mt = lua.create_table()?;

    mt.set(
        "words",
        lua.create_function(|lua, args: mlua::Variadic<LuaValue>| set_words_from_args(lua, args))?,
    )?;
    mt.set(
        "separator",
        lua.create_function(|_, args: mlua::Variadic<LuaValue>| {
            let this = match args.first() {
                Some(LuaValue::Table(t)) => t.clone(),
                _ => return Ok(LuaNil),
            };
            if let Some(LuaValue::String(s)) = args.get(1) {
                this.set("_separator", s.to_string_lossy().to_string())?;
            }
            Ok(LuaValue::Table(this))
        })?,
    )?;
    mt.set(
        "groupType",
        lua.create_function(|_, args: mlua::Variadic<LuaValue>| {
            let this = match args.first() {
                Some(LuaValue::Table(t)) => t.clone(),
                _ => return Ok(LuaNil),
            };
            let group = args.get(1).and_then(group_from_value).ok_or_else(|| {
                LuaError::runtime(format!("Invalid group type: {:?}", args.get(1)))
            })?;
            this.set("_group_type", group)?;
            Ok(LuaValue::Table(this))
        })?,
    )?;
    mt.set(
        "channel",
        lua.create_function(|_, (this, channel): (LuaTable, i32)| {
            this.set("_channel", channel)?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "getGroupType",
        lua.create_function(|_, this: LuaTable| {
            match this.get::<LuaValue>("_group_type") {
                Ok(LuaValue::Nil) | Err(_) => Ok(LuaValue::Integer(0)),
                Ok(v) => Ok(v),
            }
        })?,
    )?;
    mt.set(
        "getDescription",
        lua.create_function(|_, this: LuaTable| {
            Ok(this.get::<String>("_description").unwrap_or_default())
        })?,
    )?;
    mt.set(
        "getName",
        lua.create_function(|_, this: LuaTable| {
            // C++ `TalkAction::setWords` joins them.
            match this.get::<Option<Vec<String>>>("_words_list")? {
                Some(words) => Ok(words.join(", ")),
                None => Ok(this.get::<Option<String>>("_words")?.unwrap_or_default()),
            }
        })?,
    )?;
    mt.set(
        "access",
        lua.create_function(|_, (this, v): (LuaTable, LuaValue)| {
            this.set("_access", v)?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "accountType",
        lua.create_function(|_, (this, v): (LuaTable, LuaValue)| {
            this.set("_account_type", v)?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "onSay",
        lua.create_function(|_, (this, func): (LuaTable, LuaFunction)| {
            this.set("_handler", func)?;
            this.set("_event_type", "say")?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "setDescription",
        lua.create_function(|_, (this, v): (LuaTable, LuaValue)| {
            this.set("_description", v)?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "register",
        lua.create_function(|lua, this: LuaTable| {
            let talkactions: LuaTable = lua.named_registry_value("__registered_talkactions")?;
            let len = talkactions.len()? + 1;
            talkactions.set(len, this)?;
            Ok(true)
        })?,
    )?;
    mt.set("__index", mt.clone())?;

    let registry: LuaTable = lua.named_registry_value("__class_metatables")?;
    registry.set("TalkAction", mt.clone())?;

    let ta_table = lua.create_table()?;
    let ta_meta = lua.create_table()?;
    ta_meta.set(
        "__call",
        lua.create_function(|lua, args: mlua::Variadic<LuaValue>| {
            let inst = lua.create_table()?;
            // args[0] is the TalkAction class table itself (Lua __call passes
            // the callee as the first argument). Skip it so `_words` ends up
            // as the actual "/command" string rather than the class table —
            // otherwise extract_param() finds a non-string in `_words` and
            // returns an empty param to every onSay handler.
            let values: Vec<LuaValue> = args.iter().skip(1).cloned().collect();
            set_filter_values(lua, inst.clone(), "_words", "_words_list", values)?;
            let reg: LuaTable = lua.named_registry_value("__class_metatables")?;
            let mt: LuaTable = reg.get("TalkAction")?;
            inst.set_metatable(Some(mt));
            Ok(inst)
        })?,
    )?;
    ta_table.set_metatable(Some(ta_meta));
    lua.globals().set("TalkAction", ta_table)?;

    Ok(())
}

// ════════════════════════════════════════════════════════════════════════════════
// Tests — TalkAction class binding
// ════════════════════════════════════════════════════════════════════════════════

#[cfg(test)]
mod tests {
    use super::*;

    /// Setup: Lua VM com __class_metatables registrado, TalkAction class instalada.
    fn fresh_lua() -> Lua {
        let lua = Lua::new();
        let class_mt: LuaTable = lua.create_table().unwrap();
        lua.set_named_registry_value("__class_metatables", class_mt)
            .unwrap();
        register_talkaction(&lua).unwrap();
        lua
    }

    // ── set_filter_values direct calls ──────────────────────────────────────

    #[test]
    fn set_filter_values_empty_returns_unchanged() {
        let lua = Lua::new();
        let t = lua.create_table().unwrap();
        let result = set_filter_values(&lua, t.clone(), "_words", "_words_list", vec![]).unwrap();
        // No keys set
        assert!(matches!(result.get::<LuaValue>("_words").unwrap(), LuaValue::Nil));
        assert!(matches!(result.get::<LuaValue>("_words_list").unwrap(), LuaValue::Nil));
    }

    #[test]
    fn set_filter_values_single_value_sets_singular_only() {
        let lua = Lua::new();
        let t = lua.create_table().unwrap();
        let v = LuaValue::String(lua.create_string("/cmd").unwrap());
        set_filter_values(&lua, t.clone(), "_words", "_words_list", vec![v]).unwrap();
        let s: String = t.get("_words").unwrap();
        assert_eq!(s, "/cmd");
        assert!(matches!(t.get::<LuaValue>("_words_list").unwrap(), LuaValue::Nil));
    }

    #[test]
    fn set_filter_values_multiple_values_sets_both() {
        let lua = Lua::new();
        let t = lua.create_table().unwrap();
        let a = LuaValue::String(lua.create_string("/foo").unwrap());
        let b = LuaValue::String(lua.create_string("/bar").unwrap());
        set_filter_values(&lua, t.clone(), "_words", "_words_list", vec![a, b]).unwrap();
        let head: String = t.get("_words").unwrap();
        assert_eq!(head, "/foo");
        let list: LuaTable = t.get("_words_list").unwrap();
        let first: String = list.get(1).unwrap();
        let second: String = list.get(2).unwrap();
        assert_eq!(first, "/foo");
        assert_eq!(second, "/bar");
    }

    #[test]
    fn set_filter_values_uses_provided_keys() {
        let lua = Lua::new();
        let t = lua.create_table().unwrap();
        let v = LuaValue::String(lua.create_string("anything").unwrap());
        set_filter_values(&lua, t.clone(), "_custom", "_custom_list", vec![v]).unwrap();
        let s: String = t.get("_custom").unwrap();
        assert_eq!(s, "anything");
    }

    #[test]
    fn set_filter_values_three_values_list_indexed_from_one() {
        let lua = Lua::new();
        let t = lua.create_table().unwrap();
        let vs = vec![
            LuaValue::String(lua.create_string("a").unwrap()),
            LuaValue::String(lua.create_string("b").unwrap()),
            LuaValue::String(lua.create_string("c").unwrap()),
        ];
        set_filter_values(&lua, t.clone(), "_x", "_xs", vs).unwrap();
        let list: LuaTable = t.get("_xs").unwrap();
        assert_eq!(list.len().unwrap(), 3);
        let third: String = list.get(3).unwrap();
        assert_eq!(third, "c");
    }

    // ── set_words_from_args ─────────────────────────────────────────────────

    #[test]
    fn set_words_from_args_with_table_sets_words() {
        let lua = Lua::new();
        let t = lua.create_table().unwrap();
        let mut args = mlua::Variadic::new();
        args.push(LuaValue::Table(t.clone()));
        args.push(LuaValue::String(lua.create_string("/cmd").unwrap()));
        let result = set_words_from_args(&lua, args).unwrap();
        let s: String = result.get("_words").unwrap();
        assert_eq!(s, "/cmd");
    }

    #[test]
    fn set_words_from_args_no_table_errors() {
        let lua = Lua::new();
        let args = mlua::Variadic::new();
        let r = set_words_from_args(&lua, args);
        assert!(r.is_err());
    }

    #[test]
    fn set_words_from_args_first_non_table_errors() {
        let lua = Lua::new();
        let mut args = mlua::Variadic::new();
        args.push(LuaValue::Integer(42));
        let r = set_words_from_args(&lua, args);
        assert!(r.is_err());
    }

    // ── register_talkaction sets up globals/registry ────────────────────────

    #[test]
    fn register_creates_global_talkaction_table() {
        let lua = fresh_lua();
        let exists: bool = lua.load("return TalkAction ~= nil").eval().unwrap();
        assert!(exists);
    }

    #[test]
    fn register_creates_registered_talkactions_registry() {
        let lua = fresh_lua();
        let t: LuaTable = lua.named_registry_value("__registered_talkactions").unwrap();
        assert_eq!(t.len().unwrap(), 0);
    }

    #[test]
    fn register_sets_talkaction_in_class_metatables() {
        let lua = fresh_lua();
        let reg: LuaTable = lua.named_registry_value("__class_metatables").unwrap();
        let mt: LuaValue = reg.get("TalkAction").unwrap();
        assert!(matches!(mt, LuaValue::Table(_)));
    }

    // ── TalkAction("/cmd") constructor ──────────────────────────────────────

    #[test]
    fn constructor_with_one_word_sets_words() {
        let lua = fresh_lua();
        let s: String = lua
            .load("local t = TalkAction('/foo'); return t._words")
            .eval()
            .unwrap();
        assert_eq!(s, "/foo");
    }

    #[test]
    fn constructor_with_no_args_creates_empty_instance() {
        let lua = fresh_lua();
        let is_table: bool = lua
            .load("local t = TalkAction(); return type(t) == 'table'")
            .eval()
            .unwrap();
        assert!(is_table);
    }

    #[test]
    fn constructor_with_multiple_words_sets_list() {
        let lua = fresh_lua();
        let head: String = lua
            .load("local t = TalkAction('/a', '/b', '/c'); return t._words")
            .eval()
            .unwrap();
        assert_eq!(head, "/a");
        let third: String = lua
            .load("local t = TalkAction('/a', '/b', '/c'); return t._words_list[3]")
            .eval()
            .unwrap();
        assert_eq!(third, "/c");
    }

    #[test]
    fn constructor_returns_instance_with_metatable() {
        let lua = fresh_lua();
        let has_mt: bool = lua
            .load("local t = TalkAction('/x'); return getmetatable(t) ~= nil")
            .eval()
            .unwrap();
        assert!(has_mt);
    }

    // ── method: words() chaining (with separator scenarios) ─────────────────

    #[test]
    fn words_method_accumulates_with_existing() {
        // After accumulator change (mirrors C++ TalkAction::setWords), a
        // second words() call appends instead of replacing. The first
        // registered word stays in `_words` (singular head), and both end
        // up listed in `_words_list`.
        let lua = fresh_lua();
        let head: String = lua
            .load("local t = TalkAction('/old'); t:words('/new'); return t._words")
            .eval()
            .unwrap();
        assert_eq!(head, "/old");
        let len: i64 = lua
            .load("local t = TalkAction('/old'); t:words('/new'); return #t._words_list")
            .eval()
            .unwrap();
        assert_eq!(len, 2);
    }

    #[test]
    fn words_method_with_no_value_keeps_empty() {
        let lua = fresh_lua();
        let is_nil: bool = lua
            .load("local t = TalkAction(); t:words(); return t._words == nil")
            .eval()
            .unwrap();
        assert!(is_nil);
    }

    #[test]
    fn words_method_returns_table() {
        let lua = fresh_lua();
        let same: bool = lua
            .load("local t = TalkAction('/a'); local r = t:words('/b'); return r == t")
            .eval()
            .unwrap();
        assert!(same);
    }

    // ── separator ───────────────────────────────────────────────────────────

    #[test]
    fn separator_sets_field() {
        let lua = fresh_lua();
        let s: String = lua
            .load("local t = TalkAction('/x'); t:separator(','); return t._separator")
            .eval()
            .unwrap();
        assert_eq!(s, ",");
    }

    #[test]
    fn separator_returns_self_for_chaining() {
        let lua = fresh_lua();
        let same: bool = lua
            .load("local t = TalkAction('/x'); local r = t:separator(' '); return r == t")
            .eval()
            .unwrap();
        assert!(same);
    }

    #[test]
    fn separator_with_non_string_value_does_not_set() {
        let lua = fresh_lua();
        let is_nil: bool = lua
            .load("local t = TalkAction('/x'); t:separator(42); return t._separator == nil")
            .eval()
            .unwrap();
        assert!(is_nil);
    }

    // ── groupType / getGroupType ────────────────────────────────────────────

    #[test]
    fn group_type_sets_field() {
        let lua = fresh_lua();
        let v: i64 = lua
            .load("local t = TalkAction('/x'); t:groupType(2); return t._group_type")
            .eval()
            .unwrap();
        assert_eq!(v, 2);
    }

    #[test]
    fn get_group_type_default_returns_zero() {
        let lua = fresh_lua();
        let v: i64 = lua
            .load("local t = TalkAction('/x'); return t:getGroupType()")
            .eval()
            .unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn get_group_type_returns_set_value() {
        let lua = fresh_lua();
        let v: i64 = lua
            .load("local t = TalkAction('/x'); t:groupType(5); return t:getGroupType()")
            .eval()
            .unwrap();
        assert_eq!(v, 5);
    }

    // ── description ─────────────────────────────────────────────────────────

    #[test]
    fn set_description_persists() {
        let lua = fresh_lua();
        let s: String = lua
            .load("local t = TalkAction('/x'); t:setDescription('does stuff'); return t._description")
            .eval()
            .unwrap();
        assert_eq!(s, "does stuff");
    }

    #[test]
    fn get_description_default_empty() {
        let lua = fresh_lua();
        let s: String = lua
            .load("local t = TalkAction('/x'); return t:getDescription()")
            .eval()
            .unwrap();
        assert_eq!(s, "");
    }

    #[test]
    fn get_description_returns_set_value() {
        let lua = fresh_lua();
        let s: String = lua
            .load("local t = TalkAction('/x'); t:setDescription('hello'); return t:getDescription()")
            .eval()
            .unwrap();
        assert_eq!(s, "hello");
    }

    // ── getName ─────────────────────────────────────────────────────────────

    #[test]
    fn get_name_returns_words_string() {
        let lua = fresh_lua();
        let s: String = lua
            .load("local t = TalkAction('/foo'); return t:getName()")
            .eval()
            .unwrap();
        assert_eq!(s, "/foo");
    }

    #[test]
    fn get_name_default_empty() {
        let lua = fresh_lua();
        let s: String = lua
            .load("local t = TalkAction(); return t:getName()")
            .eval()
            .unwrap();
        assert_eq!(s, "");
    }

    // ── access / accountType ────────────────────────────────────────────────

    #[test]
    fn access_sets_field() {
        let lua = fresh_lua();
        let v: bool = lua
            .load("local t = TalkAction('/x'); t:access(true); return t._access")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn access_returns_self() {
        let lua = fresh_lua();
        let same: bool = lua
            .load("local t = TalkAction('/x'); local r = t:access(true); return r == t")
            .eval()
            .unwrap();
        assert!(same);
    }

    #[test]
    fn account_type_sets_field() {
        let lua = fresh_lua();
        let v: i64 = lua
            .load("local t = TalkAction('/x'); t:accountType(3); return t._account_type")
            .eval()
            .unwrap();
        assert_eq!(v, 3);
    }

    #[test]
    fn account_type_returns_self() {
        let lua = fresh_lua();
        let same: bool = lua
            .load("local t = TalkAction('/x'); local r = t:accountType(2); return r == t")
            .eval()
            .unwrap();
        assert!(same);
    }

    // ── onSay ───────────────────────────────────────────────────────────────

    #[test]
    fn on_say_stores_handler_function() {
        let lua = fresh_lua();
        let is_func: bool = lua
            .load(
                "local t = TalkAction('/x'); \
                 t:onSay(function() end); \
                 return type(t._handler) == 'function'",
            )
            .eval()
            .unwrap();
        assert!(is_func);
    }

    #[test]
    fn on_say_sets_event_type_to_say() {
        let lua = fresh_lua();
        let s: String = lua
            .load("local t = TalkAction('/x'); t:onSay(function() end); return t._event_type")
            .eval()
            .unwrap();
        assert_eq!(s, "say");
    }

    #[test]
    fn on_say_returns_self() {
        let lua = fresh_lua();
        let same: bool = lua
            .load(
                "local t = TalkAction('/x'); \
                 local r = t:onSay(function() end); \
                 return r == t",
            )
            .eval()
            .unwrap();
        assert!(same);
    }

    // ── register() ──────────────────────────────────────────────────────────

    #[test]
    fn register_adds_to_registry_table() {
        let lua = fresh_lua();
        lua.load(
            "local t = TalkAction('/foo'); \
             t:onSay(function() end); \
             t:register()",
        )
        .exec()
        .unwrap();
        let reg: LuaTable = lua.named_registry_value("__registered_talkactions").unwrap();
        assert_eq!(reg.len().unwrap(), 1);
    }

    #[test]
    fn register_returns_true() {
        let lua = fresh_lua();
        let v: bool = lua
            .load(
                "local t = TalkAction('/x'); \
                 t:onSay(function() end); \
                 return t:register()",
            )
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn register_appends_multiple_in_order() {
        let lua = fresh_lua();
        lua.load(
            "TalkAction('/a'):onSay(function() end):register()
             TalkAction('/b'):onSay(function() end):register()
             TalkAction('/c'):onSay(function() end):register()",
        )
        .exec()
        .unwrap();
        let reg: LuaTable = lua.named_registry_value("__registered_talkactions").unwrap();
        assert_eq!(reg.len().unwrap(), 3);
        let first: LuaTable = reg.get(1).unwrap();
        let s: String = first.get("_words").unwrap();
        assert_eq!(s, "/a");
    }

    #[test]
    fn register_preserves_handler() {
        let lua = fresh_lua();
        lua.load(
            "TalkAction('/foo'):onSay(function() return 42 end):register()",
        )
        .exec()
        .unwrap();
        let reg: LuaTable = lua.named_registry_value("__registered_talkactions").unwrap();
        let entry: LuaTable = reg.get(1).unwrap();
        let handler: LuaFunction = entry.get("_handler").unwrap();
        let v: i64 = handler.call(()).unwrap();
        assert_eq!(v, 42);
    }

    // ── method chaining (full workflow) ─────────────────────────────────────

    #[test]
    fn full_chain_sets_all_fields() {
        let lua = fresh_lua();
        lua.load(
            "local t = TalkAction('/test') \
             t:separator(' ') \
             t:groupType(1) \
             t:setDescription('test cmd') \
             t:access(true) \
             t:accountType(2) \
             t:onSay(function() end) \
             t:register()",
        )
        .exec()
        .unwrap();
        let reg: LuaTable = lua.named_registry_value("__registered_talkactions").unwrap();
        let entry: LuaTable = reg.get(1).unwrap();
        let words: String = entry.get("_words").unwrap();
        let sep: String = entry.get("_separator").unwrap();
        let gt: i64 = entry.get("_group_type").unwrap();
        let desc: String = entry.get("_description").unwrap();
        let acc: bool = entry.get("_access").unwrap();
        let at: i64 = entry.get("_account_type").unwrap();
        let etype: String = entry.get("_event_type").unwrap();
        assert_eq!(words, "/test");
        assert_eq!(sep, " ");
        assert_eq!(gt, 1);
        assert_eq!(desc, "test cmd");
        assert!(acc);
        assert_eq!(at, 2);
        assert_eq!(etype, "say");
    }

    // ── __index allows static lookup ────────────────────────────────────────

    #[test]
    fn methods_accessible_via_dot_syntax() {
        let lua = fresh_lua();
        // Methods are in the metatable __index — should be reachable on instances.
        let is_func: bool = lua
            .load("local t = TalkAction('/x'); return type(t.onSay) == 'function'")
            .eval()
            .unwrap();
        assert!(is_func);
    }

    #[test]
    fn instance_methods_isolated_per_instance() {
        let lua = fresh_lua();
        lua.load(
            "t1 = TalkAction('/a'); t1:setDescription('desc1') \
             t2 = TalkAction('/b'); t2:setDescription('desc2')",
        )
        .exec()
        .unwrap();
        let d1: String = lua.load("return t1:getDescription()").eval().unwrap();
        let d2: String = lua.load("return t2:getDescription()").eval().unwrap();
        assert_eq!(d1, "desc1");
        assert_eq!(d2, "desc2");
    }

    // ── on_say with non-function arg should fail typed (not panic) ──────────

    #[test]
    fn on_say_with_non_function_errors_gracefully() {
        let lua = fresh_lua();
        let r: Result<(), _> = lua
            .load("local t = TalkAction('/x'); t:onSay('not a func')")
            .exec();
        assert!(r.is_err());
    }

    // ── separator: empty string accepted ────────────────────────────────────

    #[test]
    fn separator_empty_string_accepted() {
        let lua = fresh_lua();
        let s: String = lua
            .load("local t = TalkAction('/x'); t:separator(''); return t._separator")
            .eval()
            .unwrap();
        assert_eq!(s, "");
    }

    // ── group names ─────────────────────────────────────────────────────────

    #[test]
    fn group_type_accepts_the_names_of_the_groups() {
        let lua = fresh_lua();
        let v: (i64, i64) = lua
            .load("local a, b = TalkAction('/x'), TalkAction('/y'); a:groupType('god'); b:groupType('normal') \
                   return a._group_type, b._group_type")
            .eval()
            .unwrap();
        assert_eq!(v, (6, 1));
        assert!(lua.load("TalkAction('/x'):groupType('admin')").exec().is_err());
    }

    #[test]
    fn distinct_vms_have_independent_registries() {
        let lua_a = fresh_lua();
        let lua_b = fresh_lua();
        lua_a
            .load("TalkAction('/onlyA'):onSay(function() end):register()")
            .exec()
            .unwrap();
        let count_a: i64 = lua_a
            .load("local r = debug.getregistry(); return #(r and {} or {})")
            .eval()
            .unwrap_or(0);
        let _ = count_a;
        let reg_a: LuaTable = lua_a.named_registry_value("__registered_talkactions").unwrap();
        let reg_b: LuaTable = lua_b.named_registry_value("__registered_talkactions").unwrap();
        assert_eq!(reg_a.len().unwrap(), 1);
        assert_eq!(reg_b.len().unwrap(), 0);
    }

    // ── words() variadic with multiple values builds list ───────────────────

    #[test]
    fn words_variadic_three_args_builds_list() {
        // After accumulator change: pre-existing '/initial' from constructor
        // stays as the head, plus the 3 new args → list has 4 entries.
        let lua = fresh_lua();
        let len: i64 = lua
            .load(
                "local t = TalkAction('/initial'); \
                 t:words('/a', '/b', '/c'); \
                 return #t._words_list",
            )
            .eval()
            .unwrap();
        assert_eq!(len, 4);
    }

    // ── set_filter_values keeps insertion order ─────────────────────────────

    #[test]
    fn set_filter_values_preserves_insertion_order() {
        let lua = Lua::new();
        let t = lua.create_table().unwrap();
        let vs = vec![
            LuaValue::Integer(10),
            LuaValue::Integer(20),
            LuaValue::Integer(30),
            LuaValue::Integer(40),
        ];
        set_filter_values(&lua, t.clone(), "_k", "_ks", vs).unwrap();
        let list: LuaTable = t.get("_ks").unwrap();
        let v1: i64 = list.get(1).unwrap();
        let v4: i64 = list.get(4).unwrap();
        assert_eq!(v1, 10);
        assert_eq!(v4, 40);
    }

    // ── accumulator behavior: prior plural values survive across calls ──────

    #[test]
    fn set_filter_values_accumulates_with_prior_plural() {
        // Mirrors the C++ accumulator: subsequent words() calls append to the
        // existing list instead of replacing it. With a pre-populated plural,
        // calling again with a single value yields a 2-entry list (not nil).
        let lua = Lua::new();
        let t = lua.create_table().unwrap();
        let pre = lua.create_table().unwrap();
        pre.set(1, "/old").unwrap();
        t.set("_words_list", pre).unwrap();
        let v = LuaValue::String(lua.create_string("/cmd").unwrap());
        set_filter_values(&lua, t.clone(), "_words", "_words_list", vec![v]).unwrap();
        let list: LuaTable = t.get("_words_list").unwrap();
        assert_eq!(list.len().unwrap(), 2);
        let first: String = list.get(1).unwrap();
        let second: String = list.get(2).unwrap();
        assert_eq!(first, "/old");
        assert_eq!(second, "/cmd");
    }

    #[test]
    fn the_name_has_every_word() {
        let lua = fresh_lua();
        let name = |words: &str| -> String {
            lua.load(format!("return TalkAction({words}):getName()")).eval().unwrap()
        };
        assert_eq!(name("'/a'"), "/a");
        assert_eq!(name("'!aol', '!bless'"), "!aol, !bless");
    }
}
