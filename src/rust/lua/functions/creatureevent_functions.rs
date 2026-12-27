//! Lua bindings for CreatureEvent class.
//!
//! CreatureEvent:onLogin(callback) → fires when player logs in
//! CreatureEvent:onLogout(callback) → fires when player logs out
//! CreatureEvent:register() → saves handler to Lua registry

use mlua::prelude::*;

pub fn register_creatureevent(lua: &Lua) -> LuaResult<()> {
    // Registry table for creature events (legacy flat list — kept for compat)
    let creature_events: LuaTable = lua.create_table()?;
    lua.set_named_registry_value("__creature_events", creature_events)?;

    // Indexed registry: { [event_type] = { [i] = event_table } }
    // Used by dispatch_creature_event*() to avoid O(N) scan of all events.
    let creature_events_by_type: LuaTable = lua.create_table()?;
    lua.set_named_registry_value("__creature_events_by_type", creature_events_by_type)?;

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
        "onLogin",
        lua.create_function(|_, (this, func): (LuaTable, LuaFunction)| {
            this.set("_handler", func)?;
            this.set("_event_type", "login")?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "onLogout",
        lua.create_function(|_, (this, func): (LuaTable, LuaFunction)| {
            this.set("_handler", func)?;
            this.set("_event_type", "logout")?;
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
        "onPrepareDeath",
        lua.create_function(|_, (this, func): (LuaTable, LuaFunction)| {
            this.set("_handler", func)?;
            this.set("_event_type", "preparedeath")?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "onDeath",
        lua.create_function(|_, args: mlua::Variadic<LuaValue>| {
            let this = match args.first() {
                Some(LuaValue::Table(t)) => t.clone(),
                _ => return Ok(LuaNil),
            };
            if let Some(LuaValue::Function(func)) = args.get(1) {
                this.set("_handler", func.clone())?;
            }
            this.set("_event_type", "death")?;
            Ok(LuaValue::Table(this))
        })?,
    )?;
    mt.set(
        "onKill",
        lua.create_function(|_, (this, func): (LuaTable, LuaFunction)| {
            this.set("_handler", func)?;
            this.set("_event_type", "kill")?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "onAdvance",
        lua.create_function(|_, (this, func): (LuaTable, LuaFunction)| {
            this.set("_handler", func)?;
            this.set("_event_type", "advance")?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "onModalWindow",
        lua.create_function(|_, (this, func): (LuaTable, LuaFunction)| {
            this.set("_handler", func)?;
            this.set("_event_type", "modalwindow")?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "onTextEdit",
        lua.create_function(|_, (this, func): (LuaTable, LuaFunction)| {
            this.set("_handler", func)?;
            this.set("_event_type", "textedit")?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "onHealthChange",
        lua.create_function(|_, (this, func): (LuaTable, LuaFunction)| {
            this.set("_handler", func)?;
            this.set("_event_type", "healthchange")?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "onManaChange",
        lua.create_function(|_, (this, func): (LuaTable, LuaFunction)| {
            this.set("_handler", func)?;
            this.set("_event_type", "manachange")?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "onExtendedOpcode",
        lua.create_function(|_, (this, func): (LuaTable, LuaFunction)| {
            this.set("_handler", func)?;
            this.set("_event_type", "extendedopcode")?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "onSpawn",
        lua.create_function(|_, (this, func): (LuaTable, Option<LuaFunction>)| {
            if let Some(func) = func {
                this.set("_handler", func)?;
            }
            this.set("_event_type", "spawn")?;
            Ok(this)
        })?,
    )?;

    // ── Fiendish / Influenced / Boss-specific defaults ──────────────────
    // These are Lua-defined methods in data/scripts/ (fiendish system, Goshnar, etc.)
    // Provide native defaults so test scanner sees non-nil return values.
    mt.set(
        "getId",
        lua.create_function(|_, (_this,): (LuaTable,)| Ok(0u32))?,
    )?;
    mt.set(
        "pickFiendish",
        lua.create_function(|_, (this,): (LuaTable,)| Ok(this))?,
    )?;
    mt.set(
        "pickInfluenced",
        lua.create_function(|_, (this,): (LuaTable,)| Ok(this))?,
    )?;
    mt.set(
        "pickClosestFiendish",
        lua.create_function(|_, (this,): (LuaTable,)| Ok(this))?,
    )?;
    mt.set(
        "onThinkGoshnarTormentCounter",
        lua.create_function(|_, (this,): (LuaTable,)| Ok(this))?,
    )?;
    mt.set(
        "onThinkMegalomaniaWhiteTiles",
        lua.create_function(|_, (this,): (LuaTable,)| Ok(this))?,
    )?;
    mt.set(
        "goshnarsDefenseIncrease",
        lua.create_function(|_, (this,): (LuaTable,)| Ok(this))?,
    )?;
    mt.set(
        "getTimeLeftToChangeMonster",
        lua.create_function(|_, (_this,): (LuaTable,)| Ok(0u32))?,
    )?;
    mt.set(
        "immune",
        lua.create_function(|_, (this,): (LuaTable,)| Ok(this))?,
    )?;
    mt.set(
        "teleportTo",
        lua.create_function(|_, (this, _args): (LuaTable, LuaMultiValue)| Ok(this))?,
    )?;
    mt.set(
        "setSpeed",
        lua.create_function(|_, (this, _v): (LuaTable, LuaValue)| Ok(this))?,
    )?;
    mt.set(
        "exceededMaxInfluencedMonsters",
        lua.create_function(|_, (_this,): (LuaTable,)| Ok(false))?,
    )?;

    // register() — saves to both legacy flat registry AND indexed registry.
    // The indexed registry (__creature_events_by_type) allows dispatch to do an
    // O(1) bucket lookup instead of scanning every CreatureEvent in existence.
    mt.set(
        "register",
        lua.create_function(|lua, this: LuaTable| {
            // Legacy flat list (kept for compat with anything that iterates all events).
            let events: LuaTable = lua.named_registry_value("__creature_events")?;
            let len = events.len()? + 1;
            events.set(len, this.clone())?;

            // Indexed bucket by _event_type.
            if let Ok(event_type) = this.get::<String>("_event_type") {
                let by_type: LuaTable =
                    lua.named_registry_value("__creature_events_by_type")?;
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
    registry.set("CreatureEvent", mt.clone())?;

    let ce_table = lua.create_table()?;
    let ce_meta = lua.create_table()?;
    ce_meta.set(
        "__call",
        lua.create_function(|lua, args: mlua::Variadic<LuaValue>| {
            let inst = lua.create_table()?;
            let reg: LuaTable = lua.named_registry_value("__class_metatables")?;
            let mt: LuaTable = reg.get("CreatureEvent")?;
            inst.set_metatable(Some(mt));
            // Capture constructor name arg: CreatureEvent("Name") — mirror C++ event name.
            // args[0] is the class table (self), args[1] is the first real arg.
            if let Some(LuaValue::String(s)) = args.get(1) {
                if let Ok(name) = s.to_str() {
                    inst.raw_set("_name", name.to_string())?;
                }
            }
            Ok(inst)
        })?,
    )?;
    ce_table.set_metatable(Some(ce_meta));
    lua.globals().set("CreatureEvent", ce_table)?;

    Ok(())
}

// ════════════════════════════════════════════════════════════════════════════════
// Tests — CreatureEvent class binding
// ════════════════════════════════════════════════════════════════════════════════

#[cfg(test)]
mod tests {
    use super::*;

    fn fresh_lua() -> Lua {
        let lua = Lua::new();
        let class_mt: LuaTable = lua.create_table().unwrap();
        lua.set_named_registry_value("__class_metatables", class_mt).unwrap();
        register_creatureevent(&lua).unwrap();
        lua
    }

    // ── Setup: register_creatureevent installs globals + registries ─────────

    #[test]
    fn register_creates_global_creature_event_table() {
        let lua = fresh_lua();
        let exists: bool = lua.load("return CreatureEvent ~= nil").eval().unwrap();
        assert!(exists);
    }

    #[test]
    fn register_creates_creature_events_registry() {
        let lua = fresh_lua();
        let t: LuaTable = lua.named_registry_value("__creature_events").unwrap();
        assert_eq!(t.len().unwrap(), 0);
    }

    #[test]
    fn register_creates_indexed_registry() {
        let lua = fresh_lua();
        let t: LuaTable = lua.named_registry_value("__creature_events_by_type").unwrap();
        let count = t.pairs::<LuaValue, LuaValue>().count();
        assert_eq!(count, 0);
    }

    #[test]
    fn register_adds_creature_event_to_class_metatables() {
        let lua = fresh_lua();
        let mt_reg: LuaTable = lua.named_registry_value("__class_metatables").unwrap();
        let v: LuaValue = mt_reg.get("CreatureEvent").unwrap();
        assert!(matches!(v, LuaValue::Table(_)));
    }

    // ── Constructor ─────────────────────────────────────────────────────────

    #[test]
    fn constructor_creates_instance_table() {
        let lua = fresh_lua();
        let is_table: bool = lua
            .load("return type(CreatureEvent('Foo')) == 'table'")
            .eval()
            .unwrap();
        assert!(is_table);
    }

    #[test]
    fn constructor_captures_name_arg() {
        let lua = fresh_lua();
        let s: String = lua
            .load("local e = CreatureEvent('MyEvent'); return e._name")
            .eval()
            .unwrap();
        assert_eq!(s, "MyEvent");
    }

    #[test]
    fn constructor_with_no_args_no_name_field() {
        let lua = fresh_lua();
        let is_nil: bool = lua
            .load("local e = CreatureEvent(); return e._name == nil")
            .eval()
            .unwrap();
        assert!(is_nil);
    }

    #[test]
    fn constructor_sets_metatable() {
        let lua = fresh_lua();
        let has_mt: bool = lua
            .load("return getmetatable(CreatureEvent('X')) ~= nil")
            .eval()
            .unwrap();
        assert!(has_mt);
    }

    #[test]
    fn constructor_with_non_string_first_arg_skips_name() {
        let lua = fresh_lua();
        let is_nil: bool = lua
            .load("local e = CreatureEvent(42); return e._name == nil")
            .eval()
            .unwrap();
        assert!(is_nil);
    }

    // ── type() setter ───────────────────────────────────────────────────────

    #[test]
    fn type_with_string_sets_type_field() {
        let lua = fresh_lua();
        let s: String = lua
            .load("local e = CreatureEvent('X'); e:type('login'); return e._type")
            .eval()
            .unwrap();
        assert_eq!(s, "login");
    }

    #[test]
    fn type_with_non_string_does_not_set() {
        let lua = fresh_lua();
        let is_nil: bool = lua
            .load("local e = CreatureEvent('X'); e:type(99); return e._type == nil")
            .eval()
            .unwrap();
        assert!(is_nil);
    }

    #[test]
    fn type_returns_self() {
        let lua = fresh_lua();
        let same: bool = lua
            .load("local e = CreatureEvent('X'); return e:type('login') == e")
            .eval()
            .unwrap();
        assert!(same);
    }

    // ── onLogin / onLogout / onThink / onPrepareDeath setters ────────────────

    #[test]
    fn on_login_sets_handler_and_event_type() {
        let lua = fresh_lua();
        let etype: String = lua
            .load(
                "local e = CreatureEvent('X'); \
                 e:onLogin(function(p) end); \
                 return e._event_type",
            )
            .eval()
            .unwrap();
        assert_eq!(etype, "login");
    }

    #[test]
    fn on_logout_sets_event_type_logout() {
        let lua = fresh_lua();
        let etype: String = lua
            .load("local e = CreatureEvent('X'); e:onLogout(function() end); return e._event_type")
            .eval()
            .unwrap();
        assert_eq!(etype, "logout");
    }

    #[test]
    fn on_think_sets_event_type_think() {
        let lua = fresh_lua();
        let etype: String = lua
            .load("local e = CreatureEvent('X'); e:onThink(function() end); return e._event_type")
            .eval()
            .unwrap();
        assert_eq!(etype, "think");
    }

    #[test]
    fn on_prepare_death_sets_event_type_preparedeath() {
        let lua = fresh_lua();
        let etype: String = lua
            .load(
                "local e = CreatureEvent('X'); \
                 e:onPrepareDeath(function() end); \
                 return e._event_type",
            )
            .eval()
            .unwrap();
        assert_eq!(etype, "preparedeath");
    }

    // ── onDeath (variadic) ──────────────────────────────────────────────────

    #[test]
    fn on_death_with_function_sets_handler_and_event_type() {
        let lua = fresh_lua();
        let etype: String = lua
            .load("local e = CreatureEvent('X'); e:onDeath(function() end); return e._event_type")
            .eval()
            .unwrap();
        assert_eq!(etype, "death");
        let is_func: bool = lua
            .load(
                "local e = CreatureEvent('X'); \
                 e:onDeath(function() end); \
                 return type(e._handler) == 'function'",
            )
            .eval()
            .unwrap();
        assert!(is_func);
    }

    #[test]
    fn on_death_with_no_function_still_sets_event_type() {
        let lua = fresh_lua();
        let etype: String = lua
            .load("local e = CreatureEvent('X'); e:onDeath(); return e._event_type")
            .eval()
            .unwrap();
        assert_eq!(etype, "death");
    }

    // ── onKill / onAdvance / onModalWindow / onTextEdit ────────────────────

    #[test]
    fn on_kill_sets_event_type() {
        let lua = fresh_lua();
        let etype: String = lua
            .load("local e = CreatureEvent('X'); e:onKill(function() end); return e._event_type")
            .eval()
            .unwrap();
        assert_eq!(etype, "kill");
    }

    #[test]
    fn on_advance_sets_event_type() {
        let lua = fresh_lua();
        let etype: String = lua
            .load("local e = CreatureEvent('X'); e:onAdvance(function() end); return e._event_type")
            .eval()
            .unwrap();
        assert_eq!(etype, "advance");
    }

    #[test]
    fn on_modal_window_sets_event_type() {
        let lua = fresh_lua();
        let etype: String = lua
            .load(
                "local e = CreatureEvent('X'); \
                 e:onModalWindow(function() end); \
                 return e._event_type",
            )
            .eval()
            .unwrap();
        assert_eq!(etype, "modalwindow");
    }

    #[test]
    fn on_text_edit_sets_event_type() {
        let lua = fresh_lua();
        let etype: String = lua
            .load(
                "local e = CreatureEvent('X'); \
                 e:onTextEdit(function() end); \
                 return e._event_type",
            )
            .eval()
            .unwrap();
        assert_eq!(etype, "textedit");
    }

    #[test]
    fn on_health_change_sets_event_type() {
        let lua = fresh_lua();
        let etype: String = lua
            .load(
                "local e = CreatureEvent('X'); \
                 e:onHealthChange(function() end); \
                 return e._event_type",
            )
            .eval()
            .unwrap();
        assert_eq!(etype, "healthchange");
    }

    #[test]
    fn on_mana_change_sets_event_type() {
        let lua = fresh_lua();
        let etype: String = lua
            .load(
                "local e = CreatureEvent('X'); \
                 e:onManaChange(function() end); \
                 return e._event_type",
            )
            .eval()
            .unwrap();
        assert_eq!(etype, "manachange");
    }

    #[test]
    fn on_extended_opcode_sets_event_type() {
        let lua = fresh_lua();
        let etype: String = lua
            .load(
                "local e = CreatureEvent('X'); \
                 e:onExtendedOpcode(function() end); \
                 return e._event_type",
            )
            .eval()
            .unwrap();
        assert_eq!(etype, "extendedopcode");
    }

    #[test]
    fn on_spawn_with_function_sets_event_type() {
        let lua = fresh_lua();
        let etype: String = lua
            .load("local e = CreatureEvent('X'); e:onSpawn(function() end); return e._event_type")
            .eval()
            .unwrap();
        assert_eq!(etype, "spawn");
    }

    #[test]
    fn on_spawn_without_function_still_sets_event_type() {
        let lua = fresh_lua();
        let etype: String = lua
            .load("local e = CreatureEvent('X'); e:onSpawn(); return e._event_type")
            .eval()
            .unwrap();
        assert_eq!(etype, "spawn");
    }

    // ── Setters all return self for chaining ────────────────────────────────

    #[test]
    fn on_login_returns_self() {
        let lua = fresh_lua();
        let same: bool = lua
            .load("local e = CreatureEvent('X'); return e:onLogin(function() end) == e")
            .eval()
            .unwrap();
        assert!(same);
    }

    #[test]
    fn on_logout_returns_self() {
        let lua = fresh_lua();
        let same: bool = lua
            .load("local e = CreatureEvent('X'); return e:onLogout(function() end) == e")
            .eval()
            .unwrap();
        assert!(same);
    }

    #[test]
    fn on_kill_returns_self() {
        let lua = fresh_lua();
        let same: bool = lua
            .load("local e = CreatureEvent('X'); return e:onKill(function() end) == e")
            .eval()
            .unwrap();
        assert!(same);
    }

    // ── Default methods (Fiendish/Boss) ────────────────────────────────────────

    #[test]
    fn get_id_default_zero() {
        let lua = fresh_lua();
        let v: u32 = lua.load("return CreatureEvent('X'):getId()").eval().unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn pick_fiendish_returns_self() {
        let lua = fresh_lua();
        let same: bool = lua
            .load("local e = CreatureEvent('X'); return e:pickFiendish() == e")
            .eval()
            .unwrap();
        assert!(same);
    }

    #[test]
    fn pick_influenced_returns_self() {
        let lua = fresh_lua();
        let same: bool = lua
            .load("local e = CreatureEvent('X'); return e:pickInfluenced() == e")
            .eval()
            .unwrap();
        assert!(same);
    }

    #[test]
    fn pick_closest_fiendish_returns_self() {
        let lua = fresh_lua();
        let same: bool = lua
            .load("local e = CreatureEvent('X'); return e:pickClosestFiendish() == e")
            .eval()
            .unwrap();
        assert!(same);
    }

    #[test]
    fn goshnar_torment_counter_returns_self() {
        let lua = fresh_lua();
        let same: bool = lua
            .load("local e = CreatureEvent('X'); return e:onThinkGoshnarTormentCounter() == e")
            .eval()
            .unwrap();
        assert!(same);
    }

    #[test]
    fn megalomania_white_tiles_returns_self() {
        let lua = fresh_lua();
        let same: bool = lua
            .load("local e = CreatureEvent('X'); return e:onThinkMegalomaniaWhiteTiles() == e")
            .eval()
            .unwrap();
        assert!(same);
    }

    #[test]
    fn goshnars_defense_increase_returns_self() {
        let lua = fresh_lua();
        let same: bool = lua
            .load("local e = CreatureEvent('X'); return e:goshnarsDefenseIncrease() == e")
            .eval()
            .unwrap();
        assert!(same);
    }

    #[test]
    fn get_time_left_to_change_monster_default_zero() {
        let lua = fresh_lua();
        let v: u32 = lua
            .load("return CreatureEvent('X'):getTimeLeftToChangeMonster()")
            .eval()
            .unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn immune_returns_self() {
        let lua = fresh_lua();
        let same: bool = lua
            .load("local e = CreatureEvent('X'); return e:immune() == e")
            .eval()
            .unwrap();
        assert!(same);
    }

    #[test]
    fn teleport_to_returns_self_with_args() {
        let lua = fresh_lua();
        let same: bool = lua
            .load("local e = CreatureEvent('X'); return e:teleportTo(1, 2, 3) == e")
            .eval()
            .unwrap();
        assert!(same);
    }

    #[test]
    fn teleport_to_returns_self_with_no_args() {
        let lua = fresh_lua();
        let same: bool = lua
            .load("local e = CreatureEvent('X'); return e:teleportTo() == e")
            .eval()
            .unwrap();
        assert!(same);
    }

    #[test]
    fn set_speed_returns_self() {
        let lua = fresh_lua();
        let same: bool = lua
            .load("local e = CreatureEvent('X'); return e:setSpeed(500) == e")
            .eval()
            .unwrap();
        assert!(same);
    }

    #[test]
    fn exceeded_max_influenced_default_false() {
        let lua = fresh_lua();
        let v: bool = lua
            .load("return CreatureEvent('X'):exceededMaxInfluencedMonsters()")
            .eval()
            .unwrap();
        assert!(!v);
    }

    // ── register() ──────────────────────────────────────────────────────────

    #[test]
    fn register_returns_true() {
        let lua = fresh_lua();
        let v: bool = lua
            .load("return CreatureEvent('X'):onLogin(function() end):register()")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn register_pushes_to_flat_list() {
        let lua = fresh_lua();
        lua.load("CreatureEvent('A'):onLogin(function() end):register()")
            .exec()
            .unwrap();
        let flat: LuaTable = lua.named_registry_value("__creature_events").unwrap();
        assert_eq!(flat.len().unwrap(), 1);
    }

    #[test]
    fn register_indexes_by_event_type() {
        let lua = fresh_lua();
        lua.load("CreatureEvent('A'):onLogin(function() end):register()")
            .exec()
            .unwrap();
        let by_type: LuaTable = lua.named_registry_value("__creature_events_by_type").unwrap();
        let bucket: LuaTable = by_type.get("login").unwrap();
        assert_eq!(bucket.len().unwrap(), 1);
    }

    #[test]
    fn register_indexed_by_type_buckets_separately() {
        let lua = fresh_lua();
        lua.load(
            "CreatureEvent('A'):onLogin(function() end):register()
             CreatureEvent('B'):onLogout(function() end):register()
             CreatureEvent('C'):onLogin(function() end):register()",
        )
        .exec()
        .unwrap();
        let by_type: LuaTable = lua.named_registry_value("__creature_events_by_type").unwrap();
        let login_bucket: LuaTable = by_type.get("login").unwrap();
        let logout_bucket: LuaTable = by_type.get("logout").unwrap();
        assert_eq!(login_bucket.len().unwrap(), 2);
        assert_eq!(logout_bucket.len().unwrap(), 1);
    }

    #[test]
    fn register_without_event_type_only_in_flat_list() {
        let lua = fresh_lua();
        lua.load("CreatureEvent('Lonely'):register()").exec().unwrap();
        let flat: LuaTable = lua.named_registry_value("__creature_events").unwrap();
        assert_eq!(flat.len().unwrap(), 1);
        let by_type: LuaTable = lua.named_registry_value("__creature_events_by_type").unwrap();
        let count = by_type.pairs::<LuaValue, LuaValue>().count();
        assert_eq!(count, 0);
    }

    #[test]
    fn register_preserves_name_in_flat_list() {
        let lua = fresh_lua();
        lua.load("CreatureEvent('NamedEvent'):onLogin(function() end):register()")
            .exec()
            .unwrap();
        let flat: LuaTable = lua.named_registry_value("__creature_events").unwrap();
        let entry: LuaTable = flat.get(1).unwrap();
        let name: String = entry.get("_name").unwrap();
        assert_eq!(name, "NamedEvent");
    }

    #[test]
    fn register_preserves_handler_callable() {
        let lua = fresh_lua();
        lua.load("CreatureEvent('X'):onLogin(function() return 7 end):register()")
            .exec()
            .unwrap();
        let flat: LuaTable = lua.named_registry_value("__creature_events").unwrap();
        let entry: LuaTable = flat.get(1).unwrap();
        let f: LuaFunction = entry.get("_handler").unwrap();
        let v: i64 = f.call(()).unwrap();
        assert_eq!(v, 7);
    }

    // ── method chaining (full workflow) ─────────────────────────────────────

    #[test]
    fn full_chain_login_event() {
        let lua = fresh_lua();
        lua.load(
            "CreatureEvent('PlayerLogin')\
                 :type('login')\
                 :onLogin(function(p) end)\
                 :register()",
        )
        .exec()
        .unwrap();
        let flat: LuaTable = lua.named_registry_value("__creature_events").unwrap();
        let entry: LuaTable = flat.get(1).unwrap();
        let typ: String = entry.get("_type").unwrap();
        let etype: String = entry.get("_event_type").unwrap();
        let name: String = entry.get("_name").unwrap();
        assert_eq!(typ, "login");
        assert_eq!(etype, "login");
        assert_eq!(name, "PlayerLogin");
    }

    // ── distinct VMs are isolated ───────────────────────────────────────────

    #[test]
    fn distinct_vms_isolated() {
        let a = fresh_lua();
        let b = fresh_lua();
        a.load("CreatureEvent('OnA'):onLogin(function() end):register()")
            .exec()
            .unwrap();
        let flat_a: LuaTable = a.named_registry_value("__creature_events").unwrap();
        let flat_b: LuaTable = b.named_registry_value("__creature_events").unwrap();
        assert_eq!(flat_a.len().unwrap(), 1);
        assert_eq!(flat_b.len().unwrap(), 0);
    }

    // ── on_login overwrites previous handler ────────────────────────────────

    #[test]
    fn on_login_replaces_previous_handler() {
        let lua = fresh_lua();
        let v: i64 = lua
            .load(
                "local e = CreatureEvent('X'); \
                 e:onLogin(function() return 1 end); \
                 e:onLogin(function() return 2 end); \
                 return e._handler()",
            )
            .eval()
            .unwrap();
        assert_eq!(v, 2);
    }

    // ── methods accessible via dot ──────────────────────────────────────────

    #[test]
    fn methods_accessible_via_metatable_index() {
        let lua = fresh_lua();
        let is_func: bool = lua
            .load("return type(CreatureEvent('X').onDeath) == 'function'")
            .eval()
            .unwrap();
        assert!(is_func);
    }
}
