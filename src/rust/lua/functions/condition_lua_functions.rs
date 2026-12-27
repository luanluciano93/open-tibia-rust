//! Lua Condition bindings — Condition() constructor and methods.
//!
//! Maps to C++ `src/lua/functions/creatures/combat/condition_functions.cpp`.
//! Unified registration: constructor (__call), static methods (setParameter, addDamage, setOutfit).

use crate::combat::condition::Condition;
use crate::enums::combat::{ConditionId, ConditionType};
use mlua::prelude::*;

/// Register Condition Lua constructor and methods.
/// Creates a callable table: Condition(conditionType, conditionId, ticks)
/// with static methods setParameter/addDamage/setOutfit used by compat.lua aliases.
pub fn register_condition(lua: &Lua) -> LuaResult<()> {
    let condition_meta = lua.create_table()?;

    // Condition(conditionType, conditionId, ticks) — constructor via __call
    condition_meta.set(
        "__call",
        lua.create_function(
            |lua,
             (_self, cond_type, cond_id, ticks): (
                LuaValue,
                LuaValue,
                Option<LuaValue>,
                Option<i32>,
            )| {
                let ct_raw = match cond_type {
                    LuaValue::Integer(i) => i as u8,
                    LuaValue::Number(n) => n as u8,
                    _ => 0,
                };
                let ct: ConditionType =
                    ConditionType::from_u8(ct_raw).unwrap_or(ConditionType::None);
                let ci_raw = cond_id
                    .and_then(|v| match v {
                        LuaValue::Integer(i) => Some(i as i8),
                        LuaValue::Number(n) => Some(n as i8),
                        _ => None,
                    })
                    .unwrap_or(0);
                let ci = match ci_raw {
                    1 => ConditionId::Combat,
                    _ => ConditionId::Default,
                };
                let condition = Condition::new(ct, ci, ticks.unwrap_or(-1));
                Ok(LuaValue::UserData(lua.create_userdata(condition)?))
            },
        )?,
    )?;

    let condition_table = lua.create_table()?;

    // Static method: Condition.setParameter(condition, key, value)
    // Used by compat alias: setConditionParam = Condition.setParameter
    // Delegates to the UserData method condition:setParameter(key, value)
    condition_table.set(
        "setParameter",
        lua.create_function(
            |_, (condition, key, value): (LuaAnyUserData, LuaValue, LuaValue)| {
                // Call the UserData method directly
                let mut cond = condition.borrow_mut::<Condition>()?;
                let k: u8 = match &key {
                    LuaValue::Integer(v) => *v as u8,
                    LuaValue::Number(v) => *v as u8,
                    _ => return Ok(true),
                };
                apply_condition_param(&mut cond, k, &value);
                Ok(true)
            },
        )?,
    )?;

    // Static method: Condition.addDamage(condition, rounds, time, value)
    // C++ ConditionDamage::addDamage generates N damage rounds
    condition_table.set(
        "addDamage",
        lua.create_function(
            |_,
             (condition, rounds, time, value): (
                LuaAnyUserData,
                Option<i32>,
                Option<i32>,
                Option<i32>,
            )| {
                use crate::combat::condition::DamageRound;
                let mut cond = condition.borrow_mut::<Condition>()?;
                let n = rounds.unwrap_or(1).max(1);
                let interval = time.unwrap_or(2000) as u32;
                let dmg = value.unwrap_or(0);
                for _ in 0..n {
                    cond.damage_rounds.push(DamageRound {
                        interval_ms: interval,
                        value: dmg,
                    });
                }
                Ok(true)
            },
        )?,
    )?;

    // Static method: Condition.setOutfit(condition, looktype_or_table)
    condition_table.set(
        "setOutfit",
        lua.create_function(|_, (condition, outfit): (LuaAnyUserData, LuaValue)| {
            let mut cond = condition.borrow_mut::<Condition>()?;
            match outfit {
                LuaValue::Integer(looktype) => {
                    cond.outfit_look_type = looktype as u16;
                }
                LuaValue::Number(looktype) => {
                    cond.outfit_look_type = looktype as u16;
                }
                LuaValue::Table(t) => {
                    if let Ok(lt) = t.get::<u16>("lookType") {
                        cond.outfit_look_type = lt;
                    }
                    if let Ok(ltx) = t.get::<u16>("lookTypeEx") {
                        cond.outfit_look_type_ex = ltx;
                    }
                }
                _ => {}
            }
            Ok(true)
        })?,
    )?;

    condition_table.set_metatable(Some(condition_meta));
    lua.globals().set("Condition", condition_table)?;

    Ok(())
}

/// Apply a CONDITION_PARAM_* parameter to a Condition.
/// Maps C++ ConditionParam_t enum values to Condition fields.
/// Values match C++ creatures_definitions.hpp.
fn apply_condition_param(cond: &mut Condition, key: u8, value: &LuaValue) {
    let int_val = || -> i32 {
        match value {
            LuaValue::Integer(v) => *v as i32,
            LuaValue::Number(v) => *v as i32,
            _ => 0,
        }
    };
    let float_val = || -> f64 {
        match value {
            LuaValue::Number(v) => *v,
            LuaValue::Integer(v) => *v as f64,
            _ => 0.0,
        }
    };

    let _ = float_val; // silence unused warning when no float arms remain
    match key {
        1 => cond.owner = Some(int_val() as u32),         // CONDITION_PARAM_OWNER
        2 => cond.ticks = int_val(),                       // CONDITION_PARAM_TICKS
        8 => cond.delayed = int_val() != 0,                // CONDITION_PARAM_DELAYED
        9 => cond.speed_delta = int_val(),                 // CONDITION_PARAM_SPEED
        // Keys 12-16 are SOULGAIN/SOULTICKS/MINVALUE/MAXVALUE/STARTVALUE per C++
        // creatures_definitions.hpp (NOT formula coefficients — those use
        // setFormula(). The previous mapping was a copy-paste bug that wrote
        // ConditionDamage formula values into the wrong fields.)
        // C++ ConditionDamage::setParam stores `std::abs(value)` for MIN/MAX/START
        // — we mirror that semantics so negative input from Lua does not produce
        // negative bounds.
        12 => cond.soul_gain = int_val().max(0) as u32,    // CONDITION_PARAM_SOULGAIN
        13 => cond.soul_ticks = int_val().max(0) as u32,   // CONDITION_PARAM_SOULTICKS
        14 => cond.min_damage = int_val().abs(),           // CONDITION_PARAM_MINVALUE
        15 => cond.max_damage = int_val().abs(),           // CONDITION_PARAM_MAXVALUE
        16 => cond.start_damage = int_val().abs(),         // CONDITION_PARAM_STARTVALUE
        17 => cond.periodic_ticks = int_val().abs(),       // CONDITION_PARAM_TICKINTERVAL
        35 => cond.periodic_damage = int_val(),            // CONDITION_PARAM_PERIODICDAMAGE
        44 => cond.is_buff = int_val() != 0,               // CONDITION_PARAM_BUFF_SPELL
        45 => cond.sub_id = int_val() as u32,              // CONDITION_PARAM_SUBID
        _ => {
            // Many params (health/mana gain, light, stats, skills, absorb, etc.)
            // are stored but not yet processed — log for future implementation
            tracing::trace!("Condition.setParameter: unhandled key={} value={:?}", key, value);
        }
    }
}

// ════════════════════════════════════════════════════════════════════════════════
// Tests — Fase 9u: unit tests Condition Lua bindings
// ════════════════════════════════════════════════════════════════════════════════

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lua::environment::create_lua_state;

    #[test]
    fn condition_constructor_basic_returns_userdata() {
        let lua = create_lua_state().unwrap();
        let is_ud: bool = lua
            .load("local c = Condition(1, 0, 1000); return type(c) == 'userdata'")
            .eval()
            .unwrap();
        assert!(is_ud);
    }

    #[test]
    fn condition_constructor_default_id_and_ticks() {
        // Apenas conditionType — cond_id default = Default, ticks default = -1
        let lua = create_lua_state().unwrap();
        let is_ud: bool = lua
            .load("local c = Condition(1); return type(c) == 'userdata'")
            .eval()
            .unwrap();
        assert!(is_ud);
    }

    #[test]
    fn condition_set_parameter_speed_persists() {
        // CONDITION_PARAM_SPEED = 9
        let lua = create_lua_state().unwrap();
        lua.load("c = Condition(1, 0, 1000); Condition.setParameter(c, 9, 250)")
            .exec()
            .unwrap();
        let cond_ud: LuaAnyUserData = lua.globals().get("c").unwrap();
        let cond = cond_ud.borrow::<Condition>().unwrap();
        assert_eq!(cond.speed_delta, 250);
    }

    #[test]
    fn condition_set_parameter_ticks_persists() {
        // CONDITION_PARAM_TICKS = 2
        let lua = create_lua_state().unwrap();
        lua.load("c = Condition(1); Condition.setParameter(c, 2, 5000)")
            .exec()
            .unwrap();
        let cond_ud: LuaAnyUserData = lua.globals().get("c").unwrap();
        let cond = cond_ud.borrow::<Condition>().unwrap();
        assert_eq!(cond.ticks, 5000);
    }

    #[test]
    fn condition_set_parameter_owner_persists() {
        // CONDITION_PARAM_OWNER = 1
        let lua = create_lua_state().unwrap();
        lua.load("c = Condition(1); Condition.setParameter(c, 1, 12345)")
            .exec()
            .unwrap();
        let cond_ud: LuaAnyUserData = lua.globals().get("c").unwrap();
        let cond = cond_ud.borrow::<Condition>().unwrap();
        assert_eq!(cond.owner, Some(12345));
    }

    #[test]
    fn condition_set_parameter_subid_persists() {
        // CONDITION_PARAM_SUBID = 45
        let lua = create_lua_state().unwrap();
        lua.load("c = Condition(1); Condition.setParameter(c, 45, 99)")
            .exec()
            .unwrap();
        let cond_ud: LuaAnyUserData = lua.globals().get("c").unwrap();
        let cond = cond_ud.borrow::<Condition>().unwrap();
        assert_eq!(cond.sub_id, 99);
    }

    #[test]
    fn condition_set_parameter_buff_spell_persists() {
        // CONDITION_PARAM_BUFF_SPELL = 44
        let lua = create_lua_state().unwrap();
        lua.load("c = Condition(1); Condition.setParameter(c, 44, 1)")
            .exec()
            .unwrap();
        let cond_ud: LuaAnyUserData = lua.globals().get("c").unwrap();
        let cond = cond_ud.borrow::<Condition>().unwrap();
        assert!(cond.is_buff);
    }

    #[test]
    fn condition_set_parameter_delayed_persists() {
        // CONDITION_PARAM_DELAYED = 8
        let lua = create_lua_state().unwrap();
        lua.load("c = Condition(1); Condition.setParameter(c, 8, 1)")
            .exec()
            .unwrap();
        let cond_ud: LuaAnyUserData = lua.globals().get("c").unwrap();
        let cond = cond_ud.borrow::<Condition>().unwrap();
        assert!(cond.delayed);
    }

    #[test]
    fn condition_set_parameter_periodic_damage_persists() {
        // CONDITION_PARAM_PERIODICDAMAGE = 35
        let lua = create_lua_state().unwrap();
        lua.load("c = Condition(1); Condition.setParameter(c, 35, -10)")
            .exec()
            .unwrap();
        let cond_ud: LuaAnyUserData = lua.globals().get("c").unwrap();
        let cond = cond_ud.borrow::<Condition>().unwrap();
        assert_eq!(cond.periodic_damage, -10);
    }

    #[test]
    fn condition_set_parameter_tick_interval_uses_abs() {
        // CONDITION_PARAM_TICKINTERVAL = 17 — armazena abs(value)
        let lua = create_lua_state().unwrap();
        lua.load("c = Condition(1); Condition.setParameter(c, 17, -2000)")
            .exec()
            .unwrap();
        let cond_ud: LuaAnyUserData = lua.globals().get("c").unwrap();
        let cond = cond_ud.borrow::<Condition>().unwrap();
        assert_eq!(cond.periodic_ticks, 2000);
    }

    #[test]
    fn condition_set_parameter_soulgain_persists() {
        // Key 12 = CONDITION_PARAM_SOULGAIN — now wired to Condition.soul_gain.
        let lua = create_lua_state().unwrap();
        lua.load("c = Condition(1); Condition.setParameter(c, 12, 5)")
            .exec()
            .unwrap();
        let cond_ud: LuaAnyUserData = lua.globals().get("c").unwrap();
        let cond = cond_ud.borrow::<Condition>().unwrap();
        assert_eq!(cond.soul_gain, 5);
        // formula_min_a must NOT be touched — that was the original bug.
        assert_eq!(cond.formula_min_a, 0.0);
    }

    #[test]
    fn condition_set_parameter_soulticks_persists() {
        // Key 13 = CONDITION_PARAM_SOULTICKS.
        let lua = create_lua_state().unwrap();
        lua.load("c = Condition(1); Condition.setParameter(c, 13, 120000)")
            .exec()
            .unwrap();
        let cond_ud: LuaAnyUserData = lua.globals().get("c").unwrap();
        let cond = cond_ud.borrow::<Condition>().unwrap();
        assert_eq!(cond.soul_ticks, 120_000);
    }

    #[test]
    fn condition_set_parameter_minvalue_persists() {
        // Key 14 = CONDITION_PARAM_MINVALUE — wired to Condition.min_damage.
        // C++ ConditionDamage::setParam stores std::abs(value); negatives are normalized.
        let lua = create_lua_state().unwrap();
        lua.load("c = Condition(1); Condition.setParameter(c, 14, -100)")
            .exec()
            .unwrap();
        let cond_ud: LuaAnyUserData = lua.globals().get("c").unwrap();
        let cond = cond_ud.borrow::<Condition>().unwrap();
        assert_eq!(cond.min_damage, 100);
        // formula_max_a must NOT be touched — that was the original bug.
        assert_eq!(cond.formula_max_a, 0.0);
    }

    #[test]
    fn condition_set_parameter_maxvalue_persists() {
        // Key 15 = CONDITION_PARAM_MAXVALUE.
        let lua = create_lua_state().unwrap();
        lua.load("c = Condition(1); Condition.setParameter(c, 15, 300)")
            .exec()
            .unwrap();
        let cond_ud: LuaAnyUserData = lua.globals().get("c").unwrap();
        let cond = cond_ud.borrow::<Condition>().unwrap();
        assert_eq!(cond.max_damage, 300);
    }

    #[test]
    fn condition_set_parameter_startvalue_persists() {
        // Key 16 = CONDITION_PARAM_STARTVALUE.
        let lua = create_lua_state().unwrap();
        lua.load("c = Condition(1); Condition.setParameter(c, 16, 50)")
            .exec()
            .unwrap();
        let cond_ud: LuaAnyUserData = lua.globals().get("c").unwrap();
        let cond = cond_ud.borrow::<Condition>().unwrap();
        assert_eq!(cond.start_damage, 50);
    }

    #[test]
    fn condition_set_parameter_unknown_key_is_noop() {
        // Key 999 — nao mapeado, deve apenas trace! sem alterar nada
        let lua = create_lua_state().unwrap();
        lua.load("c = Condition(1, 0, 100); Condition.setParameter(c, 999, 42)")
            .exec()
            .unwrap();
        let cond_ud: LuaAnyUserData = lua.globals().get("c").unwrap();
        let cond = cond_ud.borrow::<Condition>().unwrap();
        // Nada do que conhecemos foi alterado
        assert_eq!(cond.ticks, 100);
        assert_eq!(cond.speed_delta, 0);
    }

    #[test]
    fn condition_add_damage_creates_rounds() {
        let lua = create_lua_state().unwrap();
        lua.load("c = Condition(1); Condition.addDamage(c, 5, 1500, -10)")
            .exec()
            .unwrap();
        let cond_ud: LuaAnyUserData = lua.globals().get("c").unwrap();
        let cond = cond_ud.borrow::<Condition>().unwrap();
        assert_eq!(cond.damage_rounds.len(), 5);
        assert_eq!(cond.damage_rounds[0].interval_ms, 1500);
        assert_eq!(cond.damage_rounds[0].value, -10);
    }

    #[test]
    fn condition_add_damage_default_args() {
        // rounds=nil -> 1, time=nil -> 2000, value=nil -> 0
        let lua = create_lua_state().unwrap();
        lua.load("c = Condition(1); Condition.addDamage(c)")
            .exec()
            .unwrap();
        let cond_ud: LuaAnyUserData = lua.globals().get("c").unwrap();
        let cond = cond_ud.borrow::<Condition>().unwrap();
        assert_eq!(cond.damage_rounds.len(), 1);
        assert_eq!(cond.damage_rounds[0].interval_ms, 2000);
        assert_eq!(cond.damage_rounds[0].value, 0);
    }

    #[test]
    fn condition_add_damage_min_one_round() {
        // rounds=0 ou negativo deve ser clamped para 1
        let lua = create_lua_state().unwrap();
        lua.load("c = Condition(1); Condition.addDamage(c, 0, 1000, -5)")
            .exec()
            .unwrap();
        let cond_ud: LuaAnyUserData = lua.globals().get("c").unwrap();
        let cond = cond_ud.borrow::<Condition>().unwrap();
        assert_eq!(cond.damage_rounds.len(), 1);
    }

    #[test]
    fn condition_set_outfit_with_int_looktype() {
        let lua = create_lua_state().unwrap();
        lua.load("c = Condition(1); Condition.setOutfit(c, 130)")
            .exec()
            .unwrap();
        let cond_ud: LuaAnyUserData = lua.globals().get("c").unwrap();
        let cond = cond_ud.borrow::<Condition>().unwrap();
        assert_eq!(cond.outfit_look_type, 130);
    }

    #[test]
    fn condition_set_outfit_with_table() {
        let lua = create_lua_state().unwrap();
        lua.load("c = Condition(1); Condition.setOutfit(c, {lookType=200, lookTypeEx=42})")
            .exec()
            .unwrap();
        let cond_ud: LuaAnyUserData = lua.globals().get("c").unwrap();
        let cond = cond_ud.borrow::<Condition>().unwrap();
        assert_eq!(cond.outfit_look_type, 200);
        assert_eq!(cond.outfit_look_type_ex, 42);
    }

    #[test]
    fn condition_set_outfit_with_partial_table() {
        // Apenas lookType, sem lookTypeEx
        let lua = create_lua_state().unwrap();
        lua.load("c = Condition(1); Condition.setOutfit(c, {lookType=300})")
            .exec()
            .unwrap();
        let cond_ud: LuaAnyUserData = lua.globals().get("c").unwrap();
        let cond = cond_ud.borrow::<Condition>().unwrap();
        assert_eq!(cond.outfit_look_type, 300);
        assert_eq!(cond.outfit_look_type_ex, 0);
    }

    #[test]
    fn condition_set_outfit_unsupported_value_is_noop() {
        // String — sem efeito (nem int, nem table)
        let lua = create_lua_state().unwrap();
        lua.load("c = Condition(1); Condition.setOutfit(c, 'invalid')")
            .exec()
            .unwrap();
        let cond_ud: LuaAnyUserData = lua.globals().get("c").unwrap();
        let cond = cond_ud.borrow::<Condition>().unwrap();
        assert_eq!(cond.outfit_look_type, 0);
        assert_eq!(cond.outfit_look_type_ex, 0);
    }

    #[test]
    fn condition_global_table_exists_and_callable() {
        // Garante que o constructor + métodos foram registrados como globais.
        let lua = create_lua_state().unwrap();
        let typ: String = lua
            .load("return type(Condition)")
            .eval()
            .unwrap();
        assert_eq!(typ, "table");
        let has_set_param: bool = lua
            .load("return type(Condition.setParameter) == 'function'")
            .eval()
            .unwrap();
        assert!(has_set_param);
    }

    #[test]
    fn condition_set_parameter_speed_negative_value() {
        // Velocidade negativa (paralisia) — i32 com sinal
        let lua = create_lua_state().unwrap();
        lua.load("c = Condition(1); Condition.setParameter(c, 9, -100)")
            .exec()
            .unwrap();
        let cond_ud: LuaAnyUserData = lua.globals().get("c").unwrap();
        let cond = cond_ud.borrow::<Condition>().unwrap();
        assert_eq!(cond.speed_delta, -100);
    }

    #[test]
    fn condition_constructor_with_negative_ticks_means_infinite() {
        // ticks = -1 (default) significa permanente
        let lua = create_lua_state().unwrap();
        lua.load("c = Condition(1, 0, -1)")
            .exec()
            .unwrap();
        let cond_ud: LuaAnyUserData = lua.globals().get("c").unwrap();
        let cond = cond_ud.borrow::<Condition>().unwrap();
        assert_eq!(cond.ticks, -1);
    }

    #[test]
    fn condition_sub_id_roundtrips_to_runtime_via_to_runtime_condition() {
        // SUBID = 45 deve preencher Condition.sub_id e a runtime conversion
        // tem que carregar o valor para `condition_system::Condition.sub_id`.
        let lua = create_lua_state().unwrap();
        lua.load(
            "c = Condition(1, 1, 1000); \
             Condition.setParameter(c, 45, 777); \
             Condition.setParameter(c, 14, -25); \
             Condition.setParameter(c, 35, -50); \
             Condition.setParameter(c, 17, 1000)",
        )
        .exec()
        .unwrap();
        let cond_ud: LuaAnyUserData = lua.globals().get("c").unwrap();
        let cond = cond_ud.borrow::<Condition>().unwrap();
        // Lua-side persistence
        assert_eq!(cond.sub_id, 777);
        assert_eq!(cond.min_damage, 25);
        // Runtime conversion carries sub_id and min_value.
        let runtime = cond
            .to_runtime_condition()
            .expect("poison should convert to runtime");
        assert_eq!(runtime.sub_id, 777);
        assert_eq!(runtime.min_value, 25);
    }
}
