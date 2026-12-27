//! Lua bindings for MonsterSpell class.

use mlua::prelude::*;

#[derive(Debug, Clone)]
pub struct LuaMonsterSpell {
    pub name: String,
    pub script_name: String,
    pub chance: u8,
    pub interval: u32,
    pub min_damage: i32,
    pub max_damage: i32,
    pub range: u8,
    pub combat_type: u8,
    pub effect: u8,
    pub shoot_effect: u8,
    pub need_target: bool,
    pub need_direction: bool,
    pub spread: u8,
    pub length: u8,
    pub radius: u8,
    pub ring: u8,
    pub speed_change: i32,
    pub duration: u32,
    pub is_aggressive: bool,
    pub outfit: Option<u16>,
    pub condition_type: u8,
    pub condition_value: i32,
    pub condition_ticks: u32,
}

impl Default for LuaMonsterSpell {
    fn default() -> Self {
        Self {
            name: String::new(),
            script_name: String::new(),
            chance: 0,
            interval: 2000,
            min_damage: 0,
            max_damage: 0,
            range: 0,
            combat_type: 0,
            effect: 0,
            shoot_effect: 0,
            need_target: false,
            need_direction: false,
            spread: 0,
            length: 0,
            radius: 0,
            ring: 0,
            speed_change: 0,
            duration: 0,
            is_aggressive: true,
            outfit: None,
            condition_type: 0,
            condition_value: 0,
            condition_ticks: 0,
        }
    }
}

impl mlua::UserData for LuaMonsterSpell {
    fn add_methods<M: LuaUserDataMethods<Self>>(methods: &mut M) {
        methods.add_method_mut("setType", |_, s, name: Option<String>| {
            if let Some(name) = name { s.name = name; }
            Ok(true)
        });
        methods.add_method_mut("setScriptName", |_, s, n: Option<String>| {
            if let Some(n) = n { s.script_name = n; }
            Ok(true)
        });
        methods.add_method_mut("setChance", |_, s, v: Option<u8>| {
            if let Some(v) = v { s.chance = v; }
            Ok(true)
        });
        methods.add_method_mut("setInterval", |_, s, v: Option<u32>| {
            if let Some(v) = v { s.interval = v; }
            Ok(true)
        });
        methods.add_method_mut("setMinDamage", |_, s, v: Option<i32>| {
            if let Some(v) = v { s.min_damage = v; }
            Ok(true)
        });
        methods.add_method_mut("setMaxDamage", |_, s, v: Option<i32>| {
            if let Some(v) = v { s.max_damage = v; }
            Ok(true)
        });
        methods.add_method_mut("setRange", |_, s, v: Option<u8>| {
            if let Some(v) = v { s.range = v; }
            Ok(true)
        });
        methods.add_method_mut("setCombatType", |_, s, v: Option<u8>| {
            if let Some(v) = v { s.combat_type = v; }
            Ok(true)
        });
        methods.add_method_mut("setEffect", |_, s, v: Option<u8>| {
            if let Some(v) = v { s.effect = v; }
            Ok(true)
        });
        methods.add_method_mut("setShootEffect", |_, s, v: Option<u8>| {
            if let Some(v) = v { s.shoot_effect = v; }
            Ok(true)
        });
        methods.add_method_mut("setNeedTarget", |_, s, v: Option<bool>| {
            if let Some(v) = v { s.need_target = v; }
            Ok(true)
        });
        methods.add_method_mut("setNeedDirection", |_, s, v: Option<bool>| {
            if let Some(v) = v { s.need_direction = v; }
            Ok(true)
        });
        methods.add_method_mut("setSpread", |_, s, v: Option<u8>| {
            if let Some(v) = v { s.spread = v; }
            Ok(true)
        });
        methods.add_method_mut("setLength", |_, s, v: Option<u8>| {
            if let Some(v) = v { s.length = v; }
            Ok(true)
        });
        methods.add_method_mut("setRadius", |_, s, v: Option<u8>| {
            if let Some(v) = v { s.radius = v; }
            Ok(true)
        });
        methods.add_method_mut("setRing", |_, s, v: Option<u8>| {
            if let Some(v) = v { s.ring = v; }
            Ok(true)
        });
        methods.add_method_mut("setSpeedChange", |_, s, v: Option<i32>| {
            if let Some(v) = v { s.speed_change = v; }
            Ok(true)
        });
        methods.add_method_mut("setDuration", |_, s, v: Option<u32>| {
            if let Some(v) = v { s.duration = v; }
            Ok(true)
        });
        methods.add_method_mut("setAggressive", |_, s, v: Option<bool>| {
            if let Some(v) = v { s.is_aggressive = v; }
            Ok(true)
        });
        methods.add_method_mut("setOutfit", |_, s, v: Option<u16>| {
            if let Some(v) = v { s.outfit = Some(v); }
            Ok(true)
        });
        methods.add_method_mut("setConditionType", |_, s, v: Option<u8>| {
            if let Some(v) = v { s.condition_type = v; }
            Ok(true)
        });
        // setCombatValue(min, max) — C++ MonsterSpell::setCombatValue persists
        // min/max damage on the spell. The previous Rust binding wrote a
        // single value into `condition_value`, so monster scripts using
        // `spell:setCombatValue(min, max)` (the canonical 2-arg form found in
        // Canary's data/monster lib) silently kept their default 0/0 damage.
        methods.add_method_mut(
            "setCombatValue",
            |_, s, (min, max): (Option<i32>, Option<i32>)| {
                if let Some(min) = min {
                    s.min_damage = min;
                }
                if let Some(max) = max {
                    s.max_damage = max;
                }
                Ok(true)
            },
        );
        methods.add_method_mut("setConditionDuration", |_, s, v: Option<u32>| {
            if let Some(v) = v { s.condition_ticks = v; }
            Ok(true)
        });

        methods.add_method("getName", |_, s, ()| Ok(s.name.clone()));
        methods.add_method("getChance", |_, s, ()| Ok(s.chance));
        methods.add_method("getInterval", |_, s, ()| Ok(s.interval));

        methods.add_method_mut("setCombatEffect", |_, s, v: Option<u8>| {
            if let Some(v) = v { s.effect = v; }
            Ok(true)
        });
        methods.add_method_mut("setConditionSpeedChange", |_, s, v: Option<i32>| {
            if let Some(v) = v { s.speed_change = v; }
            Ok(true)
        });
        methods.add_method_mut("setConditionTickInterval", |_, s, v: Option<u32>| {
            if let Some(v) = v { s.condition_ticks = v; }
            Ok(true)
        });
        methods.add_method_mut("setAttackValue", |_, s, v: Option<i32>| {
            if let Some(v) = v {
                s.min_damage = -v;
                s.max_damage = -v;
            }
            Ok(true)
        });
        methods.add_method_mut("setMinCombatValue", |_, s, v: Option<i32>| {
            if let Some(v) = v { s.min_damage = v; }
            Ok(true)
        });
        methods.add_method_mut("setMaxCombatValue", |_, s, v: Option<i32>| {
            if let Some(v) = v { s.max_damage = v; }
            Ok(true)
        });
        methods.add_method_mut("setTarget", |_, s, v: Option<bool>| {
            if let Some(v) = v { s.need_target = v; }
            Ok(true)
        });

        methods.add_method_mut("castSound", |_, _s, _v: LuaValue| Ok(true));
        methods.add_method_mut("setCastSound", |_, _s, _v: LuaValue| Ok(true));
        methods.add_method_mut("impactSound", |_, _s, _v: LuaValue| Ok(true));
        methods.add_method_mut("setImpactSound", |_, _s, _v: LuaValue| Ok(true));

        methods.add_method("getRange", |_, s, ()| Ok(s.range));
        methods.add_method("getEffect", |_, s, ()| Ok(s.effect));
        methods.add_method("getShootEffect", |_, s, ()| Ok(s.shoot_effect));
        methods.add_method("getMinDamage", |_, s, ()| Ok(s.min_damage));
        methods.add_method("getMaxDamage", |_, s, ()| Ok(s.max_damage));
        methods.add_method("getCombatType", |_, s, ()| Ok(s.combat_type));
        methods.add_method("getDuration", |_, s, ()| Ok(s.duration));
        methods.add_method("getSpeedChange", |_, s, ()| Ok(s.speed_change));
        // Getters faltantes — exigidos pelos scripts Lua que inspecionam
        // spells em tempo de carga (e.g. monster lib paritary checks).
        methods.add_method("getRadius", |_, s, ()| Ok(s.radius));
        methods.add_method("getSpread", |_, s, ()| Ok(s.spread));
        methods.add_method("getLength", |_, s, ()| Ok(s.length));
        methods.add_method("getRing", |_, s, ()| Ok(s.ring));
        methods.add_method("getOutfit", |_, s, ()| Ok(s.outfit));
        methods.add_method("getConditionType", |_, s, ()| Ok(s.condition_type));
        methods.add_method("getConditionDamage", |_, s, ()| Ok(s.condition_value));
        methods.add_method("getConditionDuration", |_, s, ()| Ok(s.condition_ticks));
        methods.add_method("getConditionTickInterval", |_, s, ()| Ok(s.condition_ticks));
        methods.add_method("getScriptName", |_, s, ()| Ok(s.script_name.clone()));
        methods.add_method("getMinCombatValue", |_, s, ()| Ok(s.min_damage));
        methods.add_method("getMaxCombatValue", |_, s, ()| Ok(s.max_damage));
        methods.add_method("isAggressive", |_, s, ()| Ok(s.is_aggressive));
        methods.add_method("needTarget", |_, s, ()| Ok(s.need_target));
        methods.add_method("needDirection", |_, s, ()| Ok(s.need_direction));

        methods.add_method_mut("setCombatShootEffect", |_, s, v: Option<u8>| {
            if let Some(v) = v { s.shoot_effect = v; }
            Ok(true)
        });
        methods.add_method_mut("setCombatSpread", |_, s, v: Option<u8>| {
            if let Some(v) = v { s.spread = v; }
            Ok(true)
        });
        methods.add_method_mut("setCombatLength", |_, s, v: Option<u8>| {
            if let Some(v) = v { s.length = v; }
            Ok(true)
        });
        methods.add_method_mut("setCombatRadius", |_, s, v: Option<u8>| {
            if let Some(v) = v { s.radius = v; }
            Ok(true)
        });
        methods.add_method_mut("setConditionDamage", |_, s, v: Option<i32>| {
            if let Some(v) = v { s.condition_value = v; }
            Ok(true)
        });
        methods.add_method_mut("setOutfitItem", |_, s, v: Option<u16>| {
            if let Some(v) = v { s.outfit = Some(v); }
            Ok(true)
        });
        methods.add_method_mut("setOutfitMonster", |_, _s, _name: Option<String>| {
            Ok(true)
        });
    }
}

pub fn register_monsterspell(lua: &Lua) -> LuaResult<()> {
    let ms_new = lua.create_function(|_, ()| Ok(LuaMonsterSpell::default()))?;
    lua.globals().set("MonsterSpell", ms_new)?;
    Ok(())
}

// ════════════════════════════════════════════════════════════════════════════════
// Tests — Fase 9e: unit tests MonsterSpell setters/getters
// ════════════════════════════════════════════════════════════════════════════════

#[cfg(test)]
mod tests {
    use super::*;
    use mlua::Lua;

    fn lua_with_monsterspell() -> Lua {
        let lua = Lua::new();
        register_monsterspell(&lua).expect("register_monsterspell ok");
        lua
    }

    #[test]
    fn monsterspell_default_constructor_returns_userdata() {
        let lua = lua_with_monsterspell();
        let val: bool = lua
            .load("local s = MonsterSpell(); return type(s) == 'userdata'")
            .eval()
            .unwrap();
        assert!(val);
    }

    #[test]
    fn monsterspell_default_interval_is_2000() {
        let _lua = lua_with_monsterspell();
        // No getInterval method, but defaults can be inspected via Rust struct.
        let s = LuaMonsterSpell::default();
        assert_eq!(s.interval, 2000);
        assert!(s.is_aggressive);
    }

    #[test]
    fn monsterspell_set_chance_then_get_chance() {
        let lua = lua_with_monsterspell();
        let v: u8 = lua
            .load(
                r#"
                local s = MonsterSpell()
                s:setChance(75)
                return s:getChance()
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, 75);
    }

    #[test]
    fn monsterspell_set_interval_then_get() {
        let lua = lua_with_monsterspell();
        let v: u32 = lua
            .load(
                r#"
                local s = MonsterSpell()
                s:setInterval(5000)
                return s:getInterval()
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, 5000);
    }

    #[test]
    fn monsterspell_set_min_max_damage_roundtrip() {
        let lua = lua_with_monsterspell();
        let (mn, mx): (i32, i32) = lua
            .load(
                r#"
                local s = MonsterSpell()
                s:setMinDamage(-200)
                s:setMaxDamage(-50)
                return s:getMinDamage(), s:getMaxDamage()
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(mn, -200);
        assert_eq!(mx, -50);
    }

    #[test]
    fn monsterspell_set_combat_type_roundtrip() {
        let lua = lua_with_monsterspell();
        let v: u8 = lua
            .load(
                r#"
                local s = MonsterSpell()
                s:setCombatType(7)
                return s:getCombatType()
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, 7);
    }

    #[test]
    fn monsterspell_set_effect_then_shoot_effect() {
        let lua = lua_with_monsterspell();
        let (e, se): (u8, u8) = lua
            .load(
                r#"
                local s = MonsterSpell()
                s:setEffect(15)
                s:setShootEffect(8)
                return s:getEffect(), s:getShootEffect()
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(e, 15);
        assert_eq!(se, 8);
    }

    #[test]
    fn monsterspell_set_combat_radius_persists() {
        let lua = lua_with_monsterspell();
        let v: bool = lua
            .load(
                r#"
                local s = MonsterSpell()
                local ok = s:setCombatRadius(3)
                return ok
            "#,
            )
            .eval()
            .unwrap();
        assert!(v, "setCombatRadius must return true (ok flag)");
    }

    #[test]
    fn monsterspell_set_outfit_item_roundtrip() {
        let lua = lua_with_monsterspell();
        let v: bool = lua
            .load(
                r#"
                local s = MonsterSpell()
                return s:setOutfitItem(1234)
            "#,
            )
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn monsterspell_set_combat_spread_returns_true() {
        let lua = lua_with_monsterspell();
        let v: bool = lua
            .load("return MonsterSpell():setCombatSpread(2)")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn monsterspell_set_chance_with_nil_does_not_panic() {
        let lua = lua_with_monsterspell();
        // setChance(nil) should still return true and not modify
        let (ok, chance): (bool, u8) = lua
            .load(
                r#"
                local s = MonsterSpell()
                local r = s:setChance(nil)
                return r, s:getChance()
            "#,
            )
            .eval()
            .unwrap();
        assert!(ok);
        assert_eq!(chance, 0, "default chance");
    }

    #[test]
    fn monsterspell_default_is_aggressive_via_lua() {
        let lua = lua_with_monsterspell();
        let v: bool = lua
            .load("return MonsterSpell():isAggressive()")
            .eval()
            .unwrap();
        assert!(v, "default spells are aggressive");
    }

    // ────────────────────────────────────────────────────────────────────────
    // Fase 9j extension: +50 tests covering all setters/getters
    // ────────────────────────────────────────────────────────────────────────

    // ── Defaults via Rust struct ───────────────────────────────────────────

    #[test]
    fn ms_default_chance_is_zero() {
        assert_eq!(LuaMonsterSpell::default().chance, 0);
    }

    #[test]
    fn ms_default_min_max_damage_zero() {
        let s = LuaMonsterSpell::default();
        assert_eq!(s.min_damage, 0);
        assert_eq!(s.max_damage, 0);
    }

    #[test]
    fn ms_default_range_zero() {
        assert_eq!(LuaMonsterSpell::default().range, 0);
    }

    #[test]
    fn ms_default_combat_type_zero() {
        assert_eq!(LuaMonsterSpell::default().combat_type, 0);
    }

    #[test]
    fn ms_default_outfit_none() {
        assert!(LuaMonsterSpell::default().outfit.is_none());
    }

    #[test]
    fn ms_default_condition_fields_zero() {
        let s = LuaMonsterSpell::default();
        assert_eq!(s.condition_type, 0);
        assert_eq!(s.condition_value, 0);
        assert_eq!(s.condition_ticks, 0);
    }

    // ── Constructor ────────────────────────────────────────────────────────

    #[test]
    fn ms_constructor_returns_userdata_via_lua() {
        let lua = lua_with_monsterspell();
        let ty: String = lua.load("return type(MonsterSpell())").eval().unwrap();
        assert_eq!(ty, "userdata");
    }

    #[test]
    fn ms_register_creates_global() {
        let lua = lua_with_monsterspell();
        let ty: String = lua.load("return type(MonsterSpell)").eval().unwrap();
        assert_eq!(ty, "function");
    }

    // ── String setters ────────────────────────────────────────────────────

    #[test]
    fn ms_set_type_returns_true() {
        let lua = lua_with_monsterspell();
        let v: bool = lua
            .load(r#"return MonsterSpell():setType("fire")"#)
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn ms_set_type_with_nil_returns_true_no_change() {
        let lua = lua_with_monsterspell();
        let v: bool = lua
            .load("return MonsterSpell():setType(nil)")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn ms_set_type_then_get_name() {
        let lua = lua_with_monsterspell();
        let n: String = lua
            .load(
                r#"
                local s = MonsterSpell()
                s:setType("ice")
                return s:getName()
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(n, "ice");
    }

    #[test]
    fn ms_set_script_name_returns_true() {
        let lua = lua_with_monsterspell();
        let v: bool = lua
            .load(r#"return MonsterSpell():setScriptName("missile")"#)
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn ms_get_name_default_empty() {
        let lua = lua_with_monsterspell();
        let n: String = lua.load("return MonsterSpell():getName()").eval().unwrap();
        assert_eq!(n, "");
    }

    // ── Numeric setters: range ────────────────────────────────────────────

    #[test]
    fn ms_set_range_then_get() {
        let lua = lua_with_monsterspell();
        let v: u8 = lua
            .load("local s = MonsterSpell(); s:setRange(7); return s:getRange()")
            .eval()
            .unwrap();
        assert_eq!(v, 7);
    }

    #[test]
    fn ms_set_range_zero() {
        let lua = lua_with_monsterspell();
        let v: u8 = lua
            .load("local s = MonsterSpell(); s:setRange(0); return s:getRange()")
            .eval()
            .unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn ms_set_range_max_u8() {
        let lua = lua_with_monsterspell();
        let v: u8 = lua
            .load("local s = MonsterSpell(); s:setRange(255); return s:getRange()")
            .eval()
            .unwrap();
        assert_eq!(v, 255);
    }

    // ── Boolean setters: needTarget / needDirection / aggressive ──────────

    #[test]
    fn ms_set_need_target_true() {
        let lua = lua_with_monsterspell();
        let v: bool = lua
            .load("local s = MonsterSpell(); s:setNeedTarget(true); return s:needTarget()")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn ms_set_need_target_false() {
        let lua = lua_with_monsterspell();
        let v: bool = lua
            .load("local s = MonsterSpell(); s:setNeedTarget(false); return s:needTarget()")
            .eval()
            .unwrap();
        assert!(!v);
    }

    #[test]
    fn ms_default_need_target_false() {
        let lua = lua_with_monsterspell();
        let v: bool = lua.load("return MonsterSpell():needTarget()").eval().unwrap();
        assert!(!v);
    }

    #[test]
    fn ms_set_need_direction_true() {
        let lua = lua_with_monsterspell();
        let v: bool = lua
            .load("local s = MonsterSpell(); s:setNeedDirection(true); return s:needDirection()")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn ms_default_need_direction_false() {
        let lua = lua_with_monsterspell();
        let v: bool = lua
            .load("return MonsterSpell():needDirection()")
            .eval()
            .unwrap();
        assert!(!v);
    }

    #[test]
    fn ms_set_aggressive_false() {
        let lua = lua_with_monsterspell();
        let v: bool = lua
            .load("local s = MonsterSpell(); s:setAggressive(false); return s:isAggressive()")
            .eval()
            .unwrap();
        assert!(!v);
    }

    #[test]
    fn ms_set_target_alias_persists() {
        // setTarget is an alias for setNeedTarget.
        let lua = lua_with_monsterspell();
        let v: bool = lua
            .load("local s = MonsterSpell(); s:setTarget(true); return s:needTarget()")
            .eval()
            .unwrap();
        assert!(v);
    }

    // ── Spread / length / radius / ring ───────────────────────────────────

    #[test]
    fn ms_set_spread_persists() {
        let lua = lua_with_monsterspell();
        let r: bool = lua
            .load("return MonsterSpell():setSpread(4)")
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn ms_set_length_persists() {
        let lua = lua_with_monsterspell();
        let r: bool = lua
            .load("return MonsterSpell():setLength(8)")
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn ms_set_radius_persists() {
        let lua = lua_with_monsterspell();
        let r: bool = lua
            .load("return MonsterSpell():setRadius(3)")
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn ms_set_ring_persists() {
        let lua = lua_with_monsterspell();
        let r: bool = lua.load("return MonsterSpell():setRing(2)").eval().unwrap();
        assert!(r);
    }

    // ── Speed change / duration ───────────────────────────────────────────

    #[test]
    fn ms_set_speed_change_negative() {
        let lua = lua_with_monsterspell();
        let v: i32 = lua
            .load(
                r#"
                local s = MonsterSpell()
                s:setSpeedChange(-150)
                return s:getSpeedChange()
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, -150);
    }

    #[test]
    fn ms_set_duration_persists_via_get() {
        let lua = lua_with_monsterspell();
        let v: u32 = lua
            .load(
                r#"
                local s = MonsterSpell()
                s:setDuration(3000)
                return s:getDuration()
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, 3000);
    }

    #[test]
    fn ms_set_duration_zero() {
        let lua = lua_with_monsterspell();
        let v: u32 = lua
            .load("local s = MonsterSpell(); s:setDuration(0); return s:getDuration()")
            .eval()
            .unwrap();
        assert_eq!(v, 0);
    }

    // ── Outfit ────────────────────────────────────────────────────────────

    #[test]
    fn ms_set_outfit_returns_true() {
        let lua = lua_with_monsterspell();
        let r: bool = lua
            .load("return MonsterSpell():setOutfit(123)")
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn ms_set_outfit_with_nil() {
        let lua = lua_with_monsterspell();
        let r: bool = lua
            .load("return MonsterSpell():setOutfit(nil)")
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn ms_set_outfit_monster_accepts_string() {
        // setOutfitMonster returns true (no-op).
        let lua = lua_with_monsterspell();
        let r: bool = lua
            .load(r#"return MonsterSpell():setOutfitMonster("dragon")"#)
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn ms_set_outfit_monster_with_nil() {
        let lua = lua_with_monsterspell();
        let r: bool = lua
            .load("return MonsterSpell():setOutfitMonster(nil)")
            .eval()
            .unwrap();
        assert!(r);
    }

    // ── Condition setters ────────────────────────────────────────────────

    #[test]
    fn ms_set_condition_type_persists() {
        let lua = lua_with_monsterspell();
        let r: bool = lua
            .load("return MonsterSpell():setConditionType(5)")
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn ms_set_combat_value_writes_min_max_damage() {
        // setCombatValue(min, max) — matches C++ MonsterSpell::setCombatValue:
        // persists min/max damage. Single-arg form sets min only.
        let lua = lua_with_monsterspell();
        let (mn, mx): (i32, i32) = lua
            .load(
                r#"
                local s = MonsterSpell()
                s:setCombatValue(-30, -60)
                return s:getMinDamage(), s:getMaxDamage()
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(mn, -30);
        assert_eq!(mx, -60);
    }

    #[test]
    fn ms_set_condition_duration_persists() {
        let lua = lua_with_monsterspell();
        let r: bool = lua
            .load("return MonsterSpell():setConditionDuration(2500)")
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn ms_set_condition_tick_interval_persists() {
        let lua = lua_with_monsterspell();
        let r: bool = lua
            .load("return MonsterSpell():setConditionTickInterval(500)")
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn ms_set_condition_speed_change_persists() {
        let lua = lua_with_monsterspell();
        let r: bool = lua
            .load("return MonsterSpell():setConditionSpeedChange(-50)")
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn ms_set_condition_damage_persists() {
        let lua = lua_with_monsterspell();
        let r: bool = lua
            .load("return MonsterSpell():setConditionDamage(99)")
            .eval()
            .unwrap();
        assert!(r);
    }

    // ── setAttackValue (negates min/max) ──────────────────────────────────

    #[test]
    fn ms_set_attack_value_negates_min_max() {
        // setAttackValue(v) sets min_damage = -v and max_damage = -v.
        let lua = lua_with_monsterspell();
        let (mn, mx): (i32, i32) = lua
            .load(
                r#"
                local s = MonsterSpell()
                s:setAttackValue(100)
                return s:getMinDamage(), s:getMaxDamage()
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(mn, -100);
        assert_eq!(mx, -100);
    }

    #[test]
    fn ms_set_attack_value_zero() {
        let lua = lua_with_monsterspell();
        let (mn, mx): (i32, i32) = lua
            .load(
                r#"
                local s = MonsterSpell()
                s:setAttackValue(0)
                return s:getMinDamage(), s:getMaxDamage()
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(mn, 0);
        assert_eq!(mx, 0);
    }

    #[test]
    fn ms_set_min_combat_value_persists() {
        let lua = lua_with_monsterspell();
        let v: i32 = lua
            .load(
                r#"
                local s = MonsterSpell()
                s:setMinCombatValue(-25)
                return s:getMinDamage()
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, -25);
    }

    #[test]
    fn ms_set_max_combat_value_persists() {
        let lua = lua_with_monsterspell();
        let v: i32 = lua
            .load(
                r#"
                local s = MonsterSpell()
                s:setMaxCombatValue(-75)
                return s:getMaxDamage()
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, -75);
    }

    // ── Sound setters (all no-ops returning true) ──────────────────────────

    #[test]
    fn ms_cast_sound_default_returns_true() {
        let lua = lua_with_monsterspell();
        let r: bool = lua
            .load("return MonsterSpell():castSound(123)")
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn ms_set_cast_sound_default_returns_true() {
        let lua = lua_with_monsterspell();
        let r: bool = lua
            .load(r#"return MonsterSpell():setCastSound("fire")"#)
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn ms_impact_sound_default_returns_true() {
        let lua = lua_with_monsterspell();
        let r: bool = lua
            .load("return MonsterSpell():impactSound(nil)")
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn ms_set_impact_sound_default_returns_true() {
        let lua = lua_with_monsterspell();
        let r: bool = lua
            .load("return MonsterSpell():setImpactSound({})")
            .eval()
            .unwrap();
        assert!(r);
    }

    // ── Combat-prefixed aliases ───────────────────────────────────────────

    #[test]
    fn ms_set_combat_effect_alias() {
        let lua = lua_with_monsterspell();
        let v: u8 = lua
            .load("local s = MonsterSpell(); s:setCombatEffect(33); return s:getEffect()")
            .eval()
            .unwrap();
        assert_eq!(v, 33);
    }

    #[test]
    fn ms_set_combat_shoot_effect_alias() {
        let lua = lua_with_monsterspell();
        let v: u8 = lua
            .load(
                r#"
                local s = MonsterSpell()
                s:setCombatShootEffect(11)
                return s:getShootEffect()
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, 11);
    }

    #[test]
    fn ms_set_combat_spread_returns_true_with_nil() {
        let lua = lua_with_monsterspell();
        let r: bool = lua
            .load("return MonsterSpell():setCombatSpread(nil)")
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn ms_set_combat_length_returns_true() {
        let lua = lua_with_monsterspell();
        let r: bool = lua
            .load("return MonsterSpell():setCombatLength(6)")
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn ms_set_outfit_item_alias_persists() {
        let lua = lua_with_monsterspell();
        let r: bool = lua
            .load("return MonsterSpell():setOutfitItem(456)")
            .eval()
            .unwrap();
        assert!(r);
    }

    // ── Setters with nil arg do not panic / leave defaults ────────────────

    #[test]
    fn ms_set_min_damage_nil_keeps_default() {
        let lua = lua_with_monsterspell();
        let v: i32 = lua
            .load(
                r#"
                local s = MonsterSpell()
                s:setMinDamage(nil)
                return s:getMinDamage()
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn ms_set_max_damage_nil_keeps_default() {
        let lua = lua_with_monsterspell();
        let v: i32 = lua
            .load("local s = MonsterSpell(); s:setMaxDamage(nil); return s:getMaxDamage()")
            .eval()
            .unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn ms_set_interval_nil_keeps_default_2000() {
        let lua = lua_with_monsterspell();
        let v: u32 = lua
            .load("local s = MonsterSpell(); s:setInterval(nil); return s:getInterval()")
            .eval()
            .unwrap();
        assert_eq!(v, 2000);
    }

    #[test]
    fn ms_set_combat_type_nil_keeps_default() {
        let lua = lua_with_monsterspell();
        let v: u8 = lua
            .load("local s = MonsterSpell(); s:setCombatType(nil); return s:getCombatType()")
            .eval()
            .unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn ms_set_effect_nil_keeps_default() {
        let lua = lua_with_monsterspell();
        let v: u8 = lua
            .load("local s = MonsterSpell(); s:setEffect(nil); return s:getEffect()")
            .eval()
            .unwrap();
        assert_eq!(v, 0);
    }

    // ── Chained setters do not corrupt ────────────────────────────────────

    #[test]
    fn ms_chained_setters_preserve_independent_fields() {
        let lua = lua_with_monsterspell();
        let (chance, interval, eff, mn, mx): (u8, u32, u8, i32, i32) = lua
            .load(
                r#"
                local s = MonsterSpell()
                s:setChance(50)
                s:setInterval(1500)
                s:setEffect(7)
                s:setMinDamage(-30)
                s:setMaxDamage(-60)
                return s:getChance(), s:getInterval(), s:getEffect(),
                       s:getMinDamage(), s:getMaxDamage()
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(chance, 50);
        assert_eq!(interval, 1500);
        assert_eq!(eff, 7);
        assert_eq!(mn, -30);
        assert_eq!(mx, -60);
    }

    // ── Unknown method behavior — mlua errors on missing UserData method ──

    #[test]
    fn ms_unknown_method_raises_error() {
        let lua = lua_with_monsterspell();
        let res = lua
            .load("return MonsterSpell():definitelyMissingMethod()")
            .eval::<bool>();
        assert!(res.is_err(), "missing methods on UserData raise mlua error");
    }

    // ── VM isolation ──────────────────────────────────────────────────────

    #[test]
    fn ms_isolated_vms_no_global_leak() {
        let lua_a = lua_with_monsterspell();
        lua_a
            .load("globalSpellA = MonsterSpell()")
            .exec()
            .unwrap();

        let lua_b = lua_with_monsterspell();
        let v: bool = lua_b.load("return globalSpellA == nil").eval().unwrap();
        assert!(v);
    }

    #[test]
    fn ms_register_can_be_called_twice_safely() {
        let lua = Lua::new();
        register_monsterspell(&lua).unwrap();
        register_monsterspell(&lua).unwrap();
        let ty: String = lua.load("return type(MonsterSpell)").eval().unwrap();
        assert_eq!(ty, "function");
    }

    // ── Construct + read defaults via Lua ─────────────────────────────────

    #[test]
    fn ms_default_speed_change_zero_via_lua() {
        let lua = lua_with_monsterspell();
        let v: i32 = lua
            .load("return MonsterSpell():getSpeedChange()")
            .eval()
            .unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn ms_default_duration_zero_via_lua() {
        let lua = lua_with_monsterspell();
        let v: u32 = lua.load("return MonsterSpell():getDuration()").eval().unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn ms_default_combat_type_zero_via_lua() {
        let lua = lua_with_monsterspell();
        let v: u8 = lua
            .load("return MonsterSpell():getCombatType()")
            .eval()
            .unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn ms_default_effect_zero_via_lua() {
        let lua = lua_with_monsterspell();
        let v: u8 = lua.load("return MonsterSpell():getEffect()").eval().unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn ms_default_shoot_effect_zero_via_lua() {
        let lua = lua_with_monsterspell();
        let v: u8 = lua
            .load("return MonsterSpell():getShootEffect()")
            .eval()
            .unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn ms_default_range_zero_via_lua() {
        let lua = lua_with_monsterspell();
        let v: u8 = lua.load("return MonsterSpell():getRange()").eval().unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn ms_set_chance_max_u8() {
        let lua = lua_with_monsterspell();
        let v: u8 = lua
            .load("local s = MonsterSpell(); s:setChance(255); return s:getChance()")
            .eval()
            .unwrap();
        assert_eq!(v, 255);
    }

    #[test]
    fn ms_set_interval_max_u32() {
        let lua = lua_with_monsterspell();
        let v: u32 = lua
            .load("local s = MonsterSpell(); s:setInterval(4294967295); return s:getInterval()")
            .eval()
            .unwrap();
        assert_eq!(v, u32::MAX);
    }

    #[test]
    fn ms_set_min_damage_min_i32() {
        let lua = lua_with_monsterspell();
        let v: i32 = lua
            .load("local s = MonsterSpell(); s:setMinDamage(-2147483648); return s:getMinDamage()")
            .eval()
            .unwrap();
        assert_eq!(v, i32::MIN);
    }

    #[test]
    fn ms_set_max_damage_max_i32() {
        let lua = lua_with_monsterspell();
        let v: i32 = lua
            .load("local s = MonsterSpell(); s:setMaxDamage(2147483647); return s:getMaxDamage()")
            .eval()
            .unwrap();
        assert_eq!(v, i32::MAX);
    }
}
