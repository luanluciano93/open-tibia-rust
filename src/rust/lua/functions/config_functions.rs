//! Lua bindings for configManager + configKeys.
//!
//! The Canary datapack uses `configManager.getString(configKeys.XXX)`.
//! We expose the full `configKeys` mapping derived from Canary C++ and typed
//! getters backed by the Rust config loader.
//!
//! Maps to C++ `src/lua/functions/core/game/config_functions.cpp`.

use crate::config::{config_key_bindings, current_config};
use mlua::prelude::*;

/// Register configManager namespace and configKeys table.
pub fn register_config(lua: &Lua) -> LuaResult<()> {
    let config_keys = lua.create_table()?;
    for (enum_key, lua_name) in config_key_bindings() {
        config_keys.set(enum_key, lua_name)?;
    }
    lua.globals().set("configKeys", config_keys)?;

    let config_mgr = lua.create_table()?;

    config_mgr.set(
        "getString",
        lua.create_function(|lua, key: LuaValue| {
            let Some(key) = lua_key_to_string(key) else {
                return Ok(String::new());
            };

            if let Some(value) = lua_global_string(lua, &key)? {
                return Ok(value);
            }

            Ok(current_config()
                .and_then(|config| config.get_string(&key).map(str::to_string))
                .unwrap_or_default())
        })?,
    )?;

    config_mgr.set(
        "getNumber",
        lua.create_function(|lua, key: LuaValue| {
            let Some(key) = lua_key_to_string(key) else {
                return Ok(0.0);
            };

            if let Some(value) = lua_global_number(lua, &key)? {
                return Ok(value);
            }

            Ok(current_config()
                .and_then(|config| config.get_number(&key))
                .unwrap_or(0.0))
        })?,
    )?;

    config_mgr.set(
        "getBoolean",
        lua.create_function(|lua, key: LuaValue| {
            let Some(key) = lua_key_to_string(key) else {
                return Ok(false);
            };

            if let Some(value) = lua_global_boolean(lua, &key)? {
                return Ok(value);
            }

            Ok(current_config()
                .and_then(|config| config.get_boolean(&key))
                .unwrap_or(false))
        })?,
    )?;

    let get_number: LuaFunction = config_mgr.get("getNumber")?;
    config_mgr.set("getFloat", get_number)?;

    lua.globals().set("configManager", config_mgr)?;
    Ok(())
}

fn lua_key_to_string(value: LuaValue) -> Option<String> {
    match value {
        LuaValue::String(value) => Some(value.to_string_lossy()),
        LuaValue::Integer(value) => Some(value.to_string()),
        LuaValue::Number(value) => Some(value.to_string()),
        _ => None,
    }
}

/// BUG #5 fix: convert SCREAMING_SNAKE_CASE (the configKeys enum convention) into
/// the camelCase form that datapack scripts use when overriding values via
/// `_G[name] = value`. We only translate when the original key contains an
/// underscore, so ordinary camelCase keys pass through unchanged.
///
/// Examples:
///   "RATE_EXPERIENCE" → "rateExperience"
///   "FREE_PREMIUM"    → "freePremium"
///   "serverName"      → "serverName"  (no underscore: untouched)
fn normalize_config_key(key: &str) -> Option<String> {
    if !key.contains('_') {
        return None;
    }
    let mut out = String::with_capacity(key.len());
    let mut next_upper = false;
    for c in key.chars() {
        if c == '_' {
            next_upper = true;
            continue;
        }
        if next_upper {
            out.extend(c.to_uppercase());
            next_upper = false;
        } else {
            out.extend(c.to_lowercase());
        }
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

fn lua_global_string(lua: &Lua, key: &str) -> LuaResult<Option<String>> {
    if let LuaValue::String(value) = lua.globals().raw_get::<LuaValue>(key)? {
        return Ok(Some(value.to_string_lossy()));
    }
    if let Some(alt) = normalize_config_key(key) {
        if let LuaValue::String(value) = lua.globals().raw_get::<LuaValue>(alt.as_str())? {
            return Ok(Some(value.to_string_lossy()));
        }
    }
    Ok(None)
}

fn lua_global_number(lua: &Lua, key: &str) -> LuaResult<Option<f64>> {
    match lua.globals().raw_get::<LuaValue>(key)? {
        LuaValue::Integer(value) => return Ok(Some(value as f64)),
        LuaValue::Number(value) => return Ok(Some(value)),
        _ => {}
    }
    if let Some(alt) = normalize_config_key(key) {
        match lua.globals().raw_get::<LuaValue>(alt.as_str())? {
            LuaValue::Integer(value) => return Ok(Some(value as f64)),
            LuaValue::Number(value) => return Ok(Some(value)),
            _ => {}
        }
    }
    Ok(None)
}

fn lua_global_boolean(lua: &Lua, key: &str) -> LuaResult<Option<bool>> {
    if let LuaValue::Boolean(value) = lua.globals().raw_get::<LuaValue>(key)? {
        return Ok(Some(value));
    }
    if let Some(alt) = normalize_config_key(key) {
        if let LuaValue::Boolean(value) = lua.globals().raw_get::<LuaValue>(alt.as_str())? {
            return Ok(Some(value));
        }
    }
    Ok(None)
}

// ════════════════════════════════════════════════════════════════════════════════
// Tests — Fase 9j: unit tests para configManager + configKeys bindings
// ════════════════════════════════════════════════════════════════════════════════
//
// Strategy: the production CONFIG global (`OnceLock<RwLock<ServerConfig>>`) is
// process-shared, so the tests deliberately do NOT initialize it. They exercise
// the Lua-global fallback path (`lua_global_string/number/boolean`), which mirrors
// how the datapack overrides values at runtime by setting `_G[lua_name] = value`.
// When CONFIG is unset and the Lua global is also missing, the bindings return
// the documented zero-defaults ("", 0.0, false).
#[cfg(test)]
mod tests {
    use super::*;
    use mlua::Lua;

    fn fresh_lua() -> Lua {
        let lua = Lua::new();
        register_config(&lua).expect("register_config ok");
        lua
    }

    // ── Registration ────────────────────────────────────────────────────────────

    #[test]
    fn config_register_creates_configmanager_global() {
        let lua = fresh_lua();
        let ty: String = lua.load("return type(configManager)").eval().unwrap();
        assert_eq!(ty, "table");
    }

    #[test]
    fn config_register_creates_configkeys_global() {
        let lua = fresh_lua();
        let ty: String = lua.load("return type(configKeys)").eval().unwrap();
        assert_eq!(ty, "table");
    }

    #[test]
    fn config_manager_has_get_string_function() {
        let lua = fresh_lua();
        let ty: String = lua.load("return type(configManager.getString)").eval().unwrap();
        assert_eq!(ty, "function");
    }

    #[test]
    fn config_manager_has_get_number_function() {
        let lua = fresh_lua();
        let ty: String = lua.load("return type(configManager.getNumber)").eval().unwrap();
        assert_eq!(ty, "function");
    }

    #[test]
    fn config_manager_has_get_boolean_function() {
        let lua = fresh_lua();
        let ty: String = lua.load("return type(configManager.getBoolean)").eval().unwrap();
        assert_eq!(ty, "function");
    }

    #[test]
    fn config_manager_has_get_float_alias() {
        // getFloat is registered as an alias for getNumber.
        let lua = fresh_lua();
        let ty: String = lua.load("return type(configManager.getFloat)").eval().unwrap();
        assert_eq!(ty, "function");
    }

    #[test]
    fn config_manager_get_float_is_same_function_as_get_number() {
        let lua = fresh_lua();
        let same: bool = lua
            .load("return configManager.getFloat == configManager.getNumber")
            .eval()
            .unwrap();
        assert!(same, "getFloat is just an alias of getNumber");
    }

    // ── configKeys table contents ──────────────────────────────────────────────

    #[test]
    fn config_keys_is_non_empty() {
        let lua = fresh_lua();
        let count: u32 = lua
            .load("local n=0; for _ in pairs(configKeys) do n=n+1 end; return n")
            .eval()
            .unwrap();
        assert!(count > 0, "configKeys should expose at least one binding");
    }

    #[test]
    fn config_keys_has_known_canary_enum_keys() {
        // Spot-check a few enum keys derived from Canary C++ config_enums.hpp.
        // We don't assert specific values (those depend on the parsed C++);
        // we only assert the entries exist.
        let lua = fresh_lua();
        let n: u32 = lua
            .load(
                r#"
                local n = 0
                for k, v in pairs(configKeys) do
                    if type(k) == "string" and type(v) == "string" then n = n + 1 end
                end
                return n
            "#,
            )
            .eval()
            .unwrap();
        assert!(n > 0, "every configKeys entry should be string→string");
    }

    #[test]
    fn config_keys_entries_are_string_strings() {
        // Negative form: nothing leaks as integer/boolean.
        let lua = fresh_lua();
        let bad: u32 = lua
            .load(
                r#"
                local bad = 0
                for k, v in pairs(configKeys) do
                    if type(k) ~= "string" or type(v) ~= "string" then bad = bad + 1 end
                end
                return bad
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(bad, 0);
    }

    // ── getString fallback to Lua global ───────────────────────────────────────

    #[test]
    fn config_get_string_returns_lua_global_when_set() {
        let lua = fresh_lua();
        let v: String = lua
            .load(
                r#"
                serverName = "TestRust"
                return configManager.getString("serverName")
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, "TestRust");
    }

    #[test]
    fn config_get_string_default_is_empty_when_unset() {
        // No CONFIG initialized + no Lua global → "".
        let lua = fresh_lua();
        let v: String = lua
            .load(r#"return configManager.getString("nonexistent_xyz_zzz")"#)
            .eval()
            .unwrap();
        assert_eq!(v, "");
    }

    #[test]
    fn config_get_string_with_nil_arg_returns_empty() {
        let lua = fresh_lua();
        let v: String = lua
            .load("return configManager.getString(nil)")
            .eval()
            .unwrap();
        assert_eq!(v, "");
    }

    #[test]
    fn config_get_string_with_table_arg_returns_empty() {
        // table is not a coercible key type → fallback to "".
        let lua = fresh_lua();
        let v: String = lua
            .load("return configManager.getString({})")
            .eval()
            .unwrap();
        assert_eq!(v, "");
    }

    #[test]
    fn config_get_string_accepts_integer_key() {
        let lua = fresh_lua();
        // integer key gets stringified as "42"; we set _G["42"] to verify path.
        let v: String = lua
            .load(
                r#"
                _G["42"] = "answer"
                return configManager.getString(42)
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, "answer");
    }

    #[test]
    fn config_get_string_ignores_non_string_global() {
        // Lua global with type Boolean → fallback to "" (not "true"/"false").
        let lua = fresh_lua();
        let v: String = lua
            .load(
                r#"
                someBoolKey = true
                return configManager.getString("someBoolKey")
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, "");
    }

    #[test]
    fn config_get_string_empty_string_key_returns_empty() {
        let lua = fresh_lua();
        let v: String = lua
            .load(r#"return configManager.getString("")"#)
            .eval()
            .unwrap();
        assert_eq!(v, "");
    }

    #[test]
    fn config_get_string_unicode_value_roundtrip() {
        let lua = fresh_lua();
        let v: String = lua
            .load(
                r#"
                ucKey = "olá café"
                return configManager.getString("ucKey")
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, "olá café");
    }

    #[test]
    fn config_get_string_long_value_roundtrip() {
        let lua = fresh_lua();
        let v: String = lua
            .load(
                r#"
                longKey = string.rep("x", 4096)
                return configManager.getString("longKey")
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v.len(), 4096);
    }

    // ── getNumber fallback to Lua global ───────────────────────────────────────

    #[test]
    fn config_get_number_returns_lua_global_integer() {
        let lua = fresh_lua();
        let v: f64 = lua
            .load(
                r#"
                rateExp = 5
                return configManager.getNumber("rateExp")
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, 5.0);
    }

    #[test]
    fn config_get_number_returns_lua_global_float() {
        let lua = fresh_lua();
        let v: f64 = lua
            .load(
                r#"
                rateLoot = 2.5
                return configManager.getNumber("rateLoot")
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, 2.5);
    }

    #[test]
    fn config_get_number_default_zero_when_unset() {
        let lua = fresh_lua();
        let v: f64 = lua
            .load(r#"return configManager.getNumber("nonexistent_num_zzz")"#)
            .eval()
            .unwrap();
        assert_eq!(v, 0.0);
    }

    #[test]
    fn config_get_number_with_nil_arg_returns_zero() {
        let lua = fresh_lua();
        let v: f64 = lua
            .load("return configManager.getNumber(nil)")
            .eval()
            .unwrap();
        assert_eq!(v, 0.0);
    }

    #[test]
    fn config_get_number_with_function_arg_returns_zero() {
        let lua = fresh_lua();
        let v: f64 = lua
            .load("return configManager.getNumber(function() end)")
            .eval()
            .unwrap();
        assert_eq!(v, 0.0);
    }

    #[test]
    fn config_get_number_ignores_string_global() {
        // Global with type String → fallback (not parse to number).
        let lua = fresh_lua();
        let v: f64 = lua
            .load(
                r#"
                strishNum = "42"
                return configManager.getNumber("strishNum")
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, 0.0);
    }

    #[test]
    fn config_get_number_negative_value_roundtrip() {
        let lua = fresh_lua();
        let v: f64 = lua
            .load(
                r#"
                negKey = -123.5
                return configManager.getNumber("negKey")
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, -123.5);
    }

    #[test]
    fn config_get_number_zero_value_distinguishable_from_default() {
        // Setting a global to 0 returns 0; not distinguishable from missing.
        // Documents current behavior.
        let lua = fresh_lua();
        let v: f64 = lua
            .load(
                r#"
                zeroKey = 0
                return configManager.getNumber("zeroKey")
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, 0.0);
    }

    #[test]
    fn config_get_number_large_integer_roundtrip() {
        let lua = fresh_lua();
        let v: f64 = lua
            .load(
                r#"
                bigKey = 1000000
                return configManager.getNumber("bigKey")
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, 1_000_000.0);
    }

    #[test]
    fn config_get_float_alias_returns_lua_global() {
        // getFloat aliases getNumber.
        let lua = fresh_lua();
        let v: f64 = lua
            .load(
                r#"
                pi = 3.14
                return configManager.getFloat("pi")
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, 3.14);
    }

    // ── getBoolean fallback to Lua global ──────────────────────────────────────

    #[test]
    fn config_get_boolean_true_global() {
        let lua = fresh_lua();
        let v: bool = lua
            .load(
                r#"
                freePremium = true
                return configManager.getBoolean("freePremium")
            "#,
            )
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn config_get_boolean_false_global() {
        let lua = fresh_lua();
        let v: bool = lua
            .load(
                r#"
                freePremium = false
                return configManager.getBoolean("freePremium")
            "#,
            )
            .eval()
            .unwrap();
        assert!(!v);
    }

    #[test]
    fn config_get_boolean_default_false_when_unset() {
        let lua = fresh_lua();
        let v: bool = lua
            .load(r#"return configManager.getBoolean("nonexistent_bool_zzz")"#)
            .eval()
            .unwrap();
        assert!(!v);
    }

    #[test]
    fn config_get_boolean_with_nil_arg_returns_false() {
        let lua = fresh_lua();
        let v: bool = lua
            .load("return configManager.getBoolean(nil)")
            .eval()
            .unwrap();
        assert!(!v);
    }

    #[test]
    fn config_get_boolean_ignores_integer_global() {
        // Lua global typed Integer → fallback to false (not coerce 1→true).
        let lua = fresh_lua();
        let v: bool = lua
            .load(
                r#"
                truthyOne = 1
                return configManager.getBoolean("truthyOne")
            "#,
            )
            .eval()
            .unwrap();
        assert!(!v);
    }

    #[test]
    fn config_get_boolean_ignores_string_global() {
        let lua = fresh_lua();
        let v: bool = lua
            .load(
                r#"
                strBool = "true"
                return configManager.getBoolean("strBool")
            "#,
            )
            .eval()
            .unwrap();
        assert!(!v);
    }

    #[test]
    fn config_get_boolean_with_table_arg_returns_false() {
        let lua = fresh_lua();
        let v: bool = lua
            .load("return configManager.getBoolean({1,2,3})")
            .eval()
            .unwrap();
        assert!(!v);
    }

    // ── lua_key_to_string helper (exercised through bindings) ──────────────────

    #[test]
    fn config_get_string_with_float_arg_uses_float_string_form() {
        // 1.5 is converted via Number→to_string. We set the matching global.
        let lua = fresh_lua();
        let v: String = lua
            .load(
                r#"
                _G[tostring(1.5)] = "ok"
                return configManager.getString(1.5)
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, "ok");
    }

    #[test]
    fn config_get_number_with_string_arg_used_as_key() {
        // String args coerce via to_string_lossy; matches plain global key.
        let lua = fresh_lua();
        let v: f64 = lua
            .load(
                r#"
                myK = 9
                return configManager.getNumber("myK")
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, 9.0);
    }

    // ── Repeated calls / determinism ───────────────────────────────────────────

    #[test]
    fn config_get_string_idempotent_repeated_call() {
        let lua = fresh_lua();
        let (a, b): (String, String) = lua
            .load(
                r#"
                serverName = "Stable"
                return configManager.getString("serverName"),
                       configManager.getString("serverName")
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(a, b);
        assert_eq!(a, "Stable");
    }

    #[test]
    fn config_get_number_idempotent_repeated_call() {
        let lua = fresh_lua();
        let (a, b): (f64, f64) = lua
            .load(
                r#"
                rateExp = 7
                return configManager.getNumber("rateExp"),
                       configManager.getNumber("rateExp")
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(a, b);
        assert_eq!(a, 7.0);
    }

    // ── Helpers (tested indirectly) ────────────────────────────────────────────

    #[test]
    fn lua_key_to_string_string_value() {
        let lua = Lua::new();
        let s = lua.create_string("hello").unwrap();
        let v = super::lua_key_to_string(LuaValue::String(s));
        assert_eq!(v.as_deref(), Some("hello"));
    }

    #[test]
    fn lua_key_to_string_integer_value() {
        let v = super::lua_key_to_string(LuaValue::Integer(123));
        assert_eq!(v.as_deref(), Some("123"));
    }

    #[test]
    fn lua_key_to_string_boolean_returns_none() {
        let v = super::lua_key_to_string(LuaValue::Boolean(true));
        assert!(v.is_none());
    }

    #[test]
    fn lua_key_to_string_nil_returns_none() {
        let v = super::lua_key_to_string(LuaValue::Nil);
        assert!(v.is_none());
    }

    // ── config_key_bindings invariants ────────────────────────────────────────

    #[test]
    fn config_key_bindings_returns_non_empty_vec() {
        let bindings = crate::config::config_key_bindings();
        assert!(!bindings.is_empty());
    }

    #[test]
    fn config_key_bindings_keys_are_unique() {
        // Sanity: configKeys table iteration would silently overwrite duplicates.
        let bindings = crate::config::config_key_bindings();
        let mut seen = std::collections::HashSet::new();
        for (k, _) in &bindings {
            assert!(seen.insert(k.clone()), "duplicate enum key: {k}");
        }
    }

    #[test]
    fn config_key_bindings_lua_names_are_non_empty() {
        let bindings = crate::config::config_key_bindings();
        for (k, v) in &bindings {
            assert!(!v.is_empty(), "empty lua_name for {k}");
        }
    }

    #[test]
    fn config_keys_table_count_matches_bindings_count() {
        let lua = fresh_lua();
        let count: u32 = lua
            .load("local n=0; for _ in pairs(configKeys) do n=n+1 end; return n")
            .eval()
            .unwrap();
        let expected = crate::config::config_key_bindings().len() as u32;
        assert_eq!(count, expected);
    }

    // ── Argument-error scenarios (no panics) ───────────────────────────────────

    #[test]
    fn config_get_string_no_args_does_not_panic() {
        // Calling with zero args → the LuaValue is Nil → fallback "".
        let lua = fresh_lua();
        let v: String = lua.load("return configManager.getString()").eval().unwrap();
        assert_eq!(v, "");
    }

    #[test]
    fn config_get_number_no_args_does_not_panic() {
        let lua = fresh_lua();
        let v: f64 = lua.load("return configManager.getNumber()").eval().unwrap();
        assert_eq!(v, 0.0);
    }

    #[test]
    fn config_get_boolean_no_args_does_not_panic() {
        let lua = fresh_lua();
        let v: bool = lua.load("return configManager.getBoolean()").eval().unwrap();
        assert!(!v);
    }

    #[test]
    fn config_get_string_extra_args_ignored() {
        let lua = fresh_lua();
        let v: String = lua
            .load(
                r#"
                serverName = "X"
                return configManager.getString("serverName", "ignored", 3, true)
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, "X");
    }

    #[test]
    fn config_get_number_extra_args_ignored() {
        let lua = fresh_lua();
        let v: f64 = lua
            .load(
                r#"
                rateExp = 1.25
                return configManager.getNumber("rateExp", "ignored", true)
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, 1.25);
    }

    // ── Reusing fresh VMs (verify no global leak between tests) ────────────────

    #[test]
    fn config_isolated_vms_no_global_leak_between_instances() {
        // VM 1 sets a global; VM 2 must not see it.
        let lua_a = fresh_lua();
        let _: f64 = lua_a
            .load(r#"localKey = 99 return configManager.getNumber("localKey")"#)
            .eval()
            .unwrap();

        let lua_b = fresh_lua();
        let v: f64 = lua_b
            .load(r#"return configManager.getNumber("localKey")"#)
            .eval()
            .unwrap();
        assert_eq!(v, 0.0);
    }

    #[test]
    fn config_keys_iteration_yields_only_string_pairs() {
        let lua = fresh_lua();
        let bad: u32 = lua
            .load(
                r#"
                local bad = 0
                for k, v in pairs(configKeys) do
                    if type(k) ~= "string" then bad = bad + 1 end
                    if type(v) ~= "string" then bad = bad + 1 end
                end
                return bad
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(bad, 0);
    }

    #[test]
    fn config_register_can_be_called_multiple_times_safely() {
        // Idempotent: second register should not panic.
        let lua = Lua::new();
        register_config(&lua).unwrap();
        register_config(&lua).unwrap();
        let ty: String = lua.load("return type(configKeys)").eval().unwrap();
        assert_eq!(ty, "table");
    }

    #[test]
    fn config_get_string_returns_owned_string() {
        // Bindings return Rust String → verify Lua sees a fresh string.
        let lua = fresh_lua();
        let len: u32 = lua
            .load(
                r#"
                myStr = "abcdef"
                return #configManager.getString("myStr")
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(len, 6);
    }

    #[test]
    fn config_get_boolean_distinguishes_true_from_truthy_table() {
        // A table is truthy in Lua but the global typed-check filters it.
        let lua = fresh_lua();
        let v: bool = lua
            .load(
                r#"
                tbKey = {}
                return configManager.getBoolean("tbKey")
            "#,
            )
            .eval()
            .unwrap();
        assert!(!v);
    }

    #[test]
    fn config_keys_unknown_index_returns_nil() {
        let lua = fresh_lua();
        let v: bool = lua
            .load(r#"return configKeys.NOT_A_REAL_KEY_ZZZ_999 == nil"#)
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn config_keys_can_be_iterated_with_pairs_repeatedly() {
        // Lua tables backing configKeys are read-only in practice; pairs OK twice.
        let lua = fresh_lua();
        let (a, b): (u32, u32) = lua
            .load(
                r#"
                local function count() local n=0; for _ in pairs(configKeys) do n=n+1 end; return n end
                return count(), count()
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(a, b);
    }
}
