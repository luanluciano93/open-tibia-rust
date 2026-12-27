//! Lua bindings for GlobalEvent class.
//!
//! GlobalEvent:onThink(callback) → registra callback que roda a cada tick
//! GlobalEvent:onStartup(callback) → registra callback que roda no startup
//! GlobalEvent:register() → salva no registry Lua para o tick loop executar

use mlua::prelude::*;

pub fn register_globalevent(lua: &Lua) -> LuaResult<()> {
    // Criar registry table para global events (legacy flat list — kept for compat)
    let global_events: LuaTable = lua.create_table()?;
    lua.set_named_registry_value("__global_events", global_events)?;

    // Indexed registry: { [event_type] = { [i] = event_table } }
    // Used by dispatch_global_event() to avoid scanning all events.
    let global_events_by_type: LuaTable = lua.create_table()?;
    lua.set_named_registry_value("__global_events_by_type", global_events_by_type)?;

    let mt = lua.create_table()?;

    mt.set(
        "type",
        lua.create_function(|_, (this, t): (LuaTable, LuaValue)| {
            if let LuaValue::String(s) = t {
                this.set("_type", s.to_str()?.to_string())?;
            }
            Ok(this)
        })?,
    )?;
    mt.set(
        "interval",
        lua.create_function(|_, (this, v): (LuaTable, u32)| {
            this.set("_interval", v)?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "onStartup",
        lua.create_function(|_, (this, func): (LuaTable, LuaFunction)| {
            this.set("_handler", func)?;
            this.set("_event_type", "startup")?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "onShutdown",
        lua.create_function(|_, (this, func): (LuaTable, LuaFunction)| {
            this.set("_handler", func)?;
            this.set("_event_type", "shutdown")?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "onRecord",
        lua.create_function(|_, (this, func): (LuaTable, LuaFunction)| {
            this.set("_handler", func)?;
            this.set("_event_type", "record")?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "onTime",
        lua.create_function(|_, (this, func): (LuaTable, LuaFunction)| {
            this.set("_handler", func)?;
            this.set("_event_type", "time")?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "onThink",
        lua.create_function(|_, (this, func): (LuaTable, LuaFunction)| {
            this.set("_handler", func)?;
            this.set("_event_type", "think")?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "onPeriodChange",
        lua.create_function(|_, (this, func): (LuaTable, LuaFunction)| {
            this.set("_handler", func)?;
            this.set("_event_type", "periodchange")?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "onSave",
        lua.create_function(|_, (this, func): (LuaTable, LuaFunction)| {
            this.set("_handler", func)?;
            this.set("_event_type", "save")?;
            Ok(this)
        })?,
    )?;
    // time("HH:MM") — persist the schedule string so dispatcher can compare
    // against the current Tibia clock. Mirrors C++
    // `GlobalEvent::configureEvent("time")` which parses interval into hours/
    // minutes and fires when the world clock crosses that mark.
    //
    // Accept both string ("14:00") and integer (raw minutes-since-midnight,
    // legacy form). Values that are neither are stored as-is for forward
    // compat — the dispatcher just won't match.
    mt.set(
        "time",
        lua.create_function(|_, (this, v): (LuaTable, LuaValue)| {
            match &v {
                LuaValue::String(s) => {
                    if let Ok(s) = s.to_str() {
                        this.set("_time_str", s.to_string())?;
                    }
                }
                LuaValue::Integer(n) => {
                    this.set("_time_minutes", *n)?;
                }
                LuaValue::Number(n) => {
                    this.set("_time_minutes", *n as i64)?;
                }
                _ => {
                    this.set("_time_value", v.clone())?;
                }
            }
            Ok(this)
        })?,
    )?;

    // ── Encounter / Event system defaults ───────────────────────────────
    // These are used by boss encounter / world event scripts.
    mt.set(
        "addBroadcast",
        lua.create_function(|_, (this, _args): (LuaTable, LuaMultiValue)| Ok(this))?,
    )?;
    mt.set(
        "tryStart",
        lua.create_function(|_, (this,): (LuaTable,)| Ok(this))?,
    )?;
    mt.set(
        "reset",
        lua.create_function(|_, (this,): (LuaTable,)| Ok(this))?,
    )?;
    mt.set(
        "canStart",
        lua.create_function(|_, (_this,): (LuaTable,)| Ok(true))?,
    )?;
    mt.set(
        "isAllowedDay",
        lua.create_function(|_, (_this,): (LuaTable,)| Ok(true))?,
    )?;
    mt.set(
        "getActivePlayerCount",
        lua.create_function(|_, (_this,): (LuaTable,)| Ok(0u32))?,
    )?;

    // register() — salva o handler na registry table (flat + indexed).
    mt.set(
        "register",
        lua.create_function(|lua, this: LuaTable| {
            // Legacy flat list.
            let events: LuaTable = lua.named_registry_value("__global_events")?;
            let len = events.len()? + 1;
            events.set(len, this.clone())?;

            // Indexed bucket by _event_type.
            if let Ok(event_type) = this.get::<String>("_event_type") {
                let by_type: LuaTable =
                    lua.named_registry_value("__global_events_by_type")?;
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
    registry.set("GlobalEvent", mt.clone())?;

    let ge_table = lua.create_table()?;
    let ge_meta = lua.create_table()?;
    ge_meta.set(
        "__call",
        lua.create_function(|lua, _args: mlua::Variadic<LuaValue>| {
            let inst = lua.create_table()?;
            let reg: LuaTable = lua.named_registry_value("__class_metatables")?;
            let mt: LuaTable = reg.get("GlobalEvent")?;
            inst.set_metatable(Some(mt));
            Ok(inst)
        })?,
    )?;
    ge_table.set_metatable(Some(ge_meta));
    lua.globals().set("GlobalEvent", ge_table)?;

    Ok(())
}

// ════════════════════════════════════════════════════════════════════════════════
// Tests — GlobalEvent class binding
// ════════════════════════════════════════════════════════════════════════════════

#[cfg(test)]
mod tests {
    use super::*;

    fn fresh_lua() -> Lua {
        let lua = Lua::new();
        let class_mt: LuaTable = lua.create_table().unwrap();
        lua.set_named_registry_value("__class_metatables", class_mt).unwrap();
        register_globalevent(&lua).unwrap();
        lua
    }

    // ── Setup ───────────────────────────────────────────────────────────────

    #[test]
    fn register_creates_global_table() {
        let lua = fresh_lua();
        let exists: bool = lua.load("return GlobalEvent ~= nil").eval().unwrap();
        assert!(exists);
    }

    #[test]
    fn register_creates_flat_registry() {
        let lua = fresh_lua();
        let t: LuaTable = lua.named_registry_value("__global_events").unwrap();
        assert_eq!(t.len().unwrap(), 0);
    }

    #[test]
    fn register_creates_indexed_registry() {
        let lua = fresh_lua();
        let t: LuaTable = lua.named_registry_value("__global_events_by_type").unwrap();
        assert_eq!(t.pairs::<LuaValue, LuaValue>().count(), 0);
    }

    #[test]
    fn register_adds_to_class_metatables() {
        let lua = fresh_lua();
        let mt_reg: LuaTable = lua.named_registry_value("__class_metatables").unwrap();
        let v: LuaValue = mt_reg.get("GlobalEvent").unwrap();
        assert!(matches!(v, LuaValue::Table(_)));
    }

    // ── Constructor ─────────────────────────────────────────────────────────

    #[test]
    fn constructor_returns_table() {
        let lua = fresh_lua();
        let is_table: bool = lua
            .load("return type(GlobalEvent('X')) == 'table'")
            .eval()
            .unwrap();
        assert!(is_table);
    }

    #[test]
    fn constructor_with_no_args_returns_table() {
        let lua = fresh_lua();
        let is_table: bool = lua
            .load("return type(GlobalEvent()) == 'table'")
            .eval()
            .unwrap();
        assert!(is_table);
    }

    #[test]
    fn constructor_does_not_capture_name() {
        // GlobalEvent constructor (unlike CreatureEvent) does NOT capture name into _name.
        let lua = fresh_lua();
        let is_nil: bool = lua
            .load("return GlobalEvent('AnyName')._name == nil")
            .eval()
            .unwrap();
        assert!(is_nil);
    }

    #[test]
    fn constructor_attaches_metatable() {
        let lua = fresh_lua();
        let has_mt: bool = lua
            .load("return getmetatable(GlobalEvent('X')) ~= nil")
            .eval()
            .unwrap();
        assert!(has_mt);
    }

    // ── type() setter ───────────────────────────────────────────────────────

    #[test]
    fn type_with_string_sets_field() {
        let lua = fresh_lua();
        let s: String = lua
            .load("local e = GlobalEvent(); e:type('startup'); return e._type")
            .eval()
            .unwrap();
        assert_eq!(s, "startup");
    }

    #[test]
    fn type_with_non_string_does_not_set() {
        let lua = fresh_lua();
        let is_nil: bool = lua
            .load("local e = GlobalEvent(); e:type(123); return e._type == nil")
            .eval()
            .unwrap();
        assert!(is_nil);
    }

    #[test]
    fn type_returns_self() {
        let lua = fresh_lua();
        let same: bool = lua
            .load("local e = GlobalEvent(); return e:type('startup') == e")
            .eval()
            .unwrap();
        assert!(same);
    }

    // ── interval() setter ───────────────────────────────────────────────────

    #[test]
    fn interval_sets_value() {
        let lua = fresh_lua();
        let v: u32 = lua
            .load("local e = GlobalEvent(); e:interval(5000); return e._interval")
            .eval()
            .unwrap();
        assert_eq!(v, 5000);
    }

    #[test]
    fn interval_returns_self() {
        let lua = fresh_lua();
        let same: bool = lua
            .load("local e = GlobalEvent(); return e:interval(1000) == e")
            .eval()
            .unwrap();
        assert!(same);
    }

    #[test]
    fn interval_zero_accepted() {
        let lua = fresh_lua();
        let v: u32 = lua
            .load("local e = GlobalEvent(); e:interval(0); return e._interval")
            .eval()
            .unwrap();
        assert_eq!(v, 0);
    }

    // ── on* event-type setters ──────────────────────────────────────────────

    #[test]
    fn on_startup_sets_event_type() {
        let lua = fresh_lua();
        let s: String = lua
            .load("local e = GlobalEvent(); e:onStartup(function() end); return e._event_type")
            .eval()
            .unwrap();
        assert_eq!(s, "startup");
    }

    #[test]
    fn on_shutdown_sets_event_type() {
        let lua = fresh_lua();
        let s: String = lua
            .load("local e = GlobalEvent(); e:onShutdown(function() end); return e._event_type")
            .eval()
            .unwrap();
        assert_eq!(s, "shutdown");
    }

    #[test]
    fn on_record_sets_event_type() {
        let lua = fresh_lua();
        let s: String = lua
            .load("local e = GlobalEvent(); e:onRecord(function() end); return e._event_type")
            .eval()
            .unwrap();
        assert_eq!(s, "record");
    }

    #[test]
    fn on_time_sets_event_type() {
        let lua = fresh_lua();
        let s: String = lua
            .load("local e = GlobalEvent(); e:onTime(function() end); return e._event_type")
            .eval()
            .unwrap();
        assert_eq!(s, "time");
    }

    #[test]
    fn on_think_sets_event_type() {
        let lua = fresh_lua();
        let s: String = lua
            .load("local e = GlobalEvent(); e:onThink(function() end); return e._event_type")
            .eval()
            .unwrap();
        assert_eq!(s, "think");
    }

    #[test]
    fn on_period_change_sets_event_type() {
        let lua = fresh_lua();
        let s: String = lua
            .load("local e = GlobalEvent(); e:onPeriodChange(function() end); return e._event_type")
            .eval()
            .unwrap();
        assert_eq!(s, "periodchange");
    }

    #[test]
    fn on_save_sets_event_type() {
        let lua = fresh_lua();
        let s: String = lua
            .load("local e = GlobalEvent(); e:onSave(function() end); return e._event_type")
            .eval()
            .unwrap();
        assert_eq!(s, "save");
    }

    #[test]
    fn on_startup_stores_handler() {
        let lua = fresh_lua();
        let is_func: bool = lua
            .load(
                "local e = GlobalEvent(); \
                 e:onStartup(function() end); \
                 return type(e._handler) == 'function'",
            )
            .eval()
            .unwrap();
        assert!(is_func);
    }

    #[test]
    fn on_startup_returns_self() {
        let lua = fresh_lua();
        let same: bool = lua
            .load("local e = GlobalEvent(); return e:onStartup(function() end) == e")
            .eval()
            .unwrap();
        assert!(same);
    }

    #[test]
    fn on_save_returns_self() {
        let lua = fresh_lua();
        let same: bool = lua
            .load("local e = GlobalEvent(); return e:onSave(function() end) == e")
            .eval()
            .unwrap();
        assert!(same);
    }

    // ── time() setter (returns self regardless of arg) ──────────────────────

    #[test]
    fn time_returns_self() {
        let lua = fresh_lua();
        let same: bool = lua
            .load("local e = GlobalEvent(); return e:time('14:00') == e")
            .eval()
            .unwrap();
        assert!(same);
    }

    #[test]
    fn time_with_number_returns_self() {
        let lua = fresh_lua();
        let same: bool = lua
            .load("local e = GlobalEvent(); return e:time(900) == e")
            .eval()
            .unwrap();
        assert!(same);
    }

    // ── encounter / event defaults ─────────────────────────────────────────────

    #[test]
    fn add_broadcast_returns_self() {
        let lua = fresh_lua();
        let same: bool = lua
            .load("local e = GlobalEvent(); return e:addBroadcast('hello', 1, 2) == e")
            .eval()
            .unwrap();
        assert!(same);
    }

    #[test]
    fn try_start_returns_self() {
        let lua = fresh_lua();
        let same: bool = lua
            .load("local e = GlobalEvent(); return e:tryStart() == e")
            .eval()
            .unwrap();
        assert!(same);
    }

    #[test]
    fn reset_returns_self() {
        let lua = fresh_lua();
        let same: bool = lua
            .load("local e = GlobalEvent(); return e:reset() == e")
            .eval()
            .unwrap();
        assert!(same);
    }

    #[test]
    fn can_start_returns_true_default() {
        let lua = fresh_lua();
        let v: bool = lua.load("return GlobalEvent():canStart()").eval().unwrap();
        assert!(v);
    }

    #[test]
    fn is_allowed_day_returns_true_default() {
        let lua = fresh_lua();
        let v: bool = lua
            .load("return GlobalEvent():isAllowedDay()")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn get_active_player_count_returns_zero() {
        let lua = fresh_lua();
        let v: u32 = lua
            .load("return GlobalEvent():getActivePlayerCount()")
            .eval()
            .unwrap();
        assert_eq!(v, 0);
    }

    // ── register() ──────────────────────────────────────────────────────────

    #[test]
    fn register_returns_true() {
        let lua = fresh_lua();
        let v: bool = lua
            .load("return GlobalEvent():onStartup(function() end):register()")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn register_pushes_to_flat_list() {
        let lua = fresh_lua();
        lua.load("GlobalEvent():onStartup(function() end):register()")
            .exec()
            .unwrap();
        let t: LuaTable = lua.named_registry_value("__global_events").unwrap();
        assert_eq!(t.len().unwrap(), 1);
    }

    #[test]
    fn register_indexed_by_event_type() {
        let lua = fresh_lua();
        lua.load("GlobalEvent():onStartup(function() end):register()")
            .exec()
            .unwrap();
        let by_type: LuaTable = lua.named_registry_value("__global_events_by_type").unwrap();
        let bucket: LuaTable = by_type.get("startup").unwrap();
        assert_eq!(bucket.len().unwrap(), 1);
    }

    #[test]
    fn register_buckets_by_distinct_event_types() {
        let lua = fresh_lua();
        lua.load(
            "GlobalEvent():onStartup(function() end):register()
             GlobalEvent():onShutdown(function() end):register()
             GlobalEvent():onStartup(function() end):register()",
        )
        .exec()
        .unwrap();
        let by_type: LuaTable = lua.named_registry_value("__global_events_by_type").unwrap();
        let startup: LuaTable = by_type.get("startup").unwrap();
        let shutdown: LuaTable = by_type.get("shutdown").unwrap();
        assert_eq!(startup.len().unwrap(), 2);
        assert_eq!(shutdown.len().unwrap(), 1);
    }

    #[test]
    fn register_without_event_type_only_in_flat_list() {
        let lua = fresh_lua();
        lua.load("GlobalEvent():register()").exec().unwrap();
        let flat: LuaTable = lua.named_registry_value("__global_events").unwrap();
        assert_eq!(flat.len().unwrap(), 1);
        let by_type: LuaTable = lua.named_registry_value("__global_events_by_type").unwrap();
        assert_eq!(by_type.pairs::<LuaValue, LuaValue>().count(), 0);
    }

    #[test]
    fn register_preserves_handler_callable() {
        let lua = fresh_lua();
        lua.load("GlobalEvent():onStartup(function() return 42 end):register()")
            .exec()
            .unwrap();
        let flat: LuaTable = lua.named_registry_value("__global_events").unwrap();
        let entry: LuaTable = flat.get(1).unwrap();
        let f: LuaFunction = entry.get("_handler").unwrap();
        let v: i64 = f.call(()).unwrap();
        assert_eq!(v, 42);
    }

    #[test]
    fn register_preserves_interval() {
        let lua = fresh_lua();
        lua.load("GlobalEvent():interval(2500):onThink(function() end):register()")
            .exec()
            .unwrap();
        let flat: LuaTable = lua.named_registry_value("__global_events").unwrap();
        let entry: LuaTable = flat.get(1).unwrap();
        let v: u32 = entry.get("_interval").unwrap();
        assert_eq!(v, 2500);
    }

    // ── chaining ────────────────────────────────────────────────────────────

    #[test]
    fn full_chain_think_with_interval() {
        let lua = fresh_lua();
        lua.load(
            "GlobalEvent()\
                 :type('think')\
                 :interval(1000)\
                 :onThink(function() end)\
                 :register()",
        )
        .exec()
        .unwrap();
        let flat: LuaTable = lua.named_registry_value("__global_events").unwrap();
        let entry: LuaTable = flat.get(1).unwrap();
        let typ: String = entry.get("_type").unwrap();
        let etype: String = entry.get("_event_type").unwrap();
        let inter: u32 = entry.get("_interval").unwrap();
        assert_eq!(typ, "think");
        assert_eq!(etype, "think");
        assert_eq!(inter, 1000);
    }

    // ── overwrite handler ───────────────────────────────────────────────────

    #[test]
    fn second_on_startup_replaces_handler() {
        let lua = fresh_lua();
        let v: i64 = lua
            .load(
                "local e = GlobalEvent(); \
                 e:onStartup(function() return 1 end); \
                 e:onStartup(function() return 99 end); \
                 return e._handler()",
            )
            .eval()
            .unwrap();
        assert_eq!(v, 99);
    }

    #[test]
    fn last_on_x_setter_overrides_event_type() {
        let lua = fresh_lua();
        let etype: String = lua
            .load(
                "local e = GlobalEvent(); \
                 e:onStartup(function() end); \
                 e:onShutdown(function() end); \
                 return e._event_type",
            )
            .eval()
            .unwrap();
        assert_eq!(etype, "shutdown");
    }

    // ── isolation ───────────────────────────────────────────────────────────

    #[test]
    fn distinct_vms_isolated() {
        let a = fresh_lua();
        let b = fresh_lua();
        a.load("GlobalEvent():onStartup(function() end):register()")
            .exec()
            .unwrap();
        let flat_a: LuaTable = a.named_registry_value("__global_events").unwrap();
        let flat_b: LuaTable = b.named_registry_value("__global_events").unwrap();
        assert_eq!(flat_a.len().unwrap(), 1);
        assert_eq!(flat_b.len().unwrap(), 0);
    }

    // ── methods accessible via dot ──────────────────────────────────────────

    #[test]
    fn methods_accessible_via_metatable_index() {
        let lua = fresh_lua();
        let is_func: bool = lua
            .load("return type(GlobalEvent().onThink) == 'function'")
            .eval()
            .unwrap();
        assert!(is_func);
    }

    #[test]
    fn instance_table_initially_empty() {
        let lua = fresh_lua();
        let count: i64 = lua
            .load("local e = GlobalEvent(); local n = 0; for k, v in pairs(e) do n = n + 1 end; return n")
            .eval()
            .unwrap();
        assert_eq!(count, 0);
    }

    // ── on_x with non-function arg errors gracefully ────────────────────────

    #[test]
    fn on_startup_with_non_function_errors() {
        let lua = fresh_lua();
        let r: Result<(), _> = lua.load("GlobalEvent():onStartup('not a func')").exec();
        assert!(r.is_err());
    }
}
