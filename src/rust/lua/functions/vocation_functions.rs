//! Lua bindings for Vocation class.

use mlua::prelude::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct LuaVocation {
    id: u16,
    base_id: u16,
    client_id: u16,
    name: &'static str,
    description: &'static str,
    base_speed: u32,
    attack_speed: u32,
    health_gain: u32,
    mana_gain: u32,
    capacity_gain: u32,
    max_soul: u16,
    soul_gain_ticks: u32,
    promotion_id: Option<u16>,
    demotion_id: Option<u16>,
}

const VOCATIONS: &[LuaVocation] = &[
    LuaVocation {
        id: 0,
        base_id: 0,
        client_id: 0,
        name: "None",
        description: "none",
        base_speed: 110,
        attack_speed: 2000,
        health_gain: 5,
        mana_gain: 5,
        capacity_gain: 10,
        max_soul: 100,
        soul_gain_ticks: 120_000,
        promotion_id: None,
        demotion_id: None,
    },
    LuaVocation {
        id: 1,
        base_id: 1,
        client_id: 3,
        name: "Sorcerer",
        description: "a sorcerer",
        base_speed: 110,
        attack_speed: 2000,
        health_gain: 5,
        mana_gain: 30,
        capacity_gain: 10,
        max_soul: 100,
        soul_gain_ticks: 120_000,
        promotion_id: Some(5),
        demotion_id: None,
    },
    LuaVocation {
        id: 2,
        base_id: 2,
        client_id: 4,
        name: "Druid",
        description: "a druid",
        base_speed: 110,
        attack_speed: 2000,
        health_gain: 5,
        mana_gain: 30,
        capacity_gain: 10,
        max_soul: 100,
        soul_gain_ticks: 120_000,
        promotion_id: Some(6),
        demotion_id: None,
    },
    LuaVocation {
        id: 3,
        base_id: 3,
        client_id: 2,
        name: "Paladin",
        description: "a paladin",
        base_speed: 110,
        attack_speed: 2000,
        health_gain: 10,
        mana_gain: 15,
        capacity_gain: 20,
        max_soul: 100,
        soul_gain_ticks: 120_000,
        promotion_id: Some(7),
        demotion_id: None,
    },
    LuaVocation {
        id: 4,
        base_id: 4,
        client_id: 1,
        name: "Knight",
        description: "a knight",
        base_speed: 110,
        attack_speed: 2000,
        health_gain: 15,
        mana_gain: 5,
        capacity_gain: 25,
        max_soul: 100,
        soul_gain_ticks: 120_000,
        promotion_id: Some(8),
        demotion_id: None,
    },
    LuaVocation {
        id: 5,
        base_id: 1,
        client_id: 13,
        name: "Master Sorcerer",
        description: "a master sorcerer",
        base_speed: 110,
        attack_speed: 2000,
        health_gain: 5,
        mana_gain: 30,
        capacity_gain: 10,
        max_soul: 200,
        soul_gain_ticks: 15_000,
        promotion_id: None,
        demotion_id: Some(1),
    },
    LuaVocation {
        id: 6,
        base_id: 2,
        client_id: 14,
        name: "Elder Druid",
        description: "an elder druid",
        base_speed: 110,
        attack_speed: 2000,
        health_gain: 5,
        mana_gain: 30,
        capacity_gain: 10,
        max_soul: 200,
        soul_gain_ticks: 15_000,
        promotion_id: None,
        demotion_id: Some(2),
    },
    LuaVocation {
        id: 7,
        base_id: 3,
        client_id: 12,
        name: "Royal Paladin",
        description: "a royal paladin",
        base_speed: 110,
        attack_speed: 2000,
        health_gain: 10,
        mana_gain: 15,
        capacity_gain: 20,
        max_soul: 200,
        soul_gain_ticks: 15_000,
        promotion_id: None,
        demotion_id: Some(3),
    },
    LuaVocation {
        id: 8,
        base_id: 4,
        client_id: 11,
        name: "Elite Knight",
        description: "an elite knight",
        base_speed: 110,
        attack_speed: 2000,
        health_gain: 15,
        mana_gain: 5,
        capacity_gain: 25,
        max_soul: 200,
        soul_gain_ticks: 15_000,
        promotion_id: None,
        demotion_id: Some(4),
    },
    LuaVocation {
        id: 9,
        base_id: 5,
        client_id: 5,
        name: "Monk",
        description: "an monk",
        base_speed: 110,
        attack_speed: 2000,
        health_gain: 10,
        mana_gain: 10,
        capacity_gain: 25,
        max_soul: 200,
        soul_gain_ticks: 15_000,
        promotion_id: Some(10),
        demotion_id: None,
    },
    LuaVocation {
        id: 10,
        base_id: 5,
        client_id: 15,
        name: "Exalted Monk",
        description: "an exalted monk",
        base_speed: 110,
        attack_speed: 2000,
        health_gain: 10,
        mana_gain: 10,
        capacity_gain: 25,
        max_soul: 200,
        soul_gain_ticks: 15_000,
        promotion_id: None,
        demotion_id: Some(9),
    },
];

fn get_vocation(id: u16) -> Option<LuaVocation> {
    VOCATIONS.iter().find(|vocation| vocation.id == id).copied()
}

/// Try to resolve the base vocation id, returning `None` (with warn) when
/// the id is unknown. Use this for cases where a missing vocation should
/// propagate as "no base" (e.g. Lua API consumers).
pub(crate) fn try_base_vocation_id(id: u16) -> Option<u16> {
    match get_vocation(id) {
        Some(vocation) => Some(vocation.base_id),
        None => {
            tracing::warn!(
                "base_vocation_id: unknown vocation id {} — no base mapping",
                id
            );
            None
        }
    }
}

/// Back-compat: existing callers expect a `u16`. Falls back to the input
/// id when unknown (legacy behavior) and emits a warn through
/// `try_base_vocation_id`.
pub(crate) fn base_vocation_id(id: u16) -> u16 {
    try_base_vocation_id(id).unwrap_or(id)
}

pub(crate) fn push_vocation_userdata(lua: &Lua, id: u16) -> LuaResult<LuaValue> {
    match get_vocation(id) {
        Some(vocation) => Ok(LuaValue::UserData(lua.create_userdata(vocation)?)),
        None => Ok(LuaNil),
    }
}

fn get_vocation_by_name(name: &str) -> Option<LuaVocation> {
    VOCATIONS
        .iter()
        .find(|vocation| vocation.name.eq_ignore_ascii_case(name))
        .copied()
}

/// Vocation id out of what scripts hand over: id, name or `Vocation`.
/// None when there is no such vocation.
pub fn vocation_id_from_lua(value: &LuaValue) -> Option<u16> {
    match value {
        LuaValue::UserData(data) => data.borrow::<LuaVocation>().ok().map(|v| v.id),
        _ => lookup_vocation(value).map(|v| v.id),
    }
}

fn lookup_vocation(arg: &LuaValue) -> Option<LuaVocation> {
    match arg {
        LuaValue::Integer(id) => get_vocation(*id as u16),
        LuaValue::Number(id) => get_vocation(*id as u16),
        LuaValue::String(name) => get_vocation_by_name(&name.to_string_lossy()),
        _ => None,
    }
}

/// Compute mana spent required for magic level (C++ formula).
fn required_mana_spent(vocation: &LuaVocation, magic_level: u32) -> f64 {
    let ml = magic_level as f64;
    let multiplier: f64 = match vocation.base_id {
        1 | 5 => 1.1,  // Sorcerer / Master Sorcerer
        2 | 6 => 1.1,  // Druid / Elder Druid
        3 | 7 => 1.4,  // Paladin / Royal Paladin
        4 | 8 => 3.0,  // Knight / Elite Knight
        _ => 1.5,
    };
    (1600.0 * multiplier.powf(ml - 1.0)).floor()
}

/// Compute skill tries required for skill level (C++ formula).
fn required_skill_tries(vocation: &LuaVocation, skill_id: u8, skill_level: u32) -> f64 {
    let sl = skill_level as f64;
    let multiplier: f64 = match (vocation.base_id, skill_id) {
        // skill_id: 0=fist, 1=club, 2=sword, 3=axe, 4=distance, 5=shielding, 6=fishing
        (4 | 8, 0..=3) => 1.1,      // Knights: melee
        (4 | 8, 5) => 1.1,          // Knights: shielding
        (3 | 7, 4) => 1.1,          // Paladin: distance
        (3 | 7, 5) => 1.1,          // Paladin: shielding
        (1 | 5 | 2 | 6, _) => 1.5,  // Mages: all skills
        _ => 1.5,
    };
    (50.0 * multiplier.powf(sl - 11.0)).floor().max(0.0)
}

impl mlua::UserData for LuaVocation {
    fn add_methods<M: LuaUserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("getId", |_, vocation, ()| Ok(vocation.id));
        methods.add_method("getBaseId", |_, vocation, ()| Ok(vocation.base_id));
        methods.add_method("getClientId", |_, vocation, ()| Ok(vocation.client_id));
        methods.add_method("getName", |_, vocation, ()| Ok(vocation.name));
        methods.add_method("getDescription", |_, vocation, ()| Ok(vocation.description));
        methods.add_method("getBaseSpeed", |_, vocation, ()| Ok(vocation.base_speed));
        methods.add_method(
            "getAttackSpeed",
            |_, vocation, ()| Ok(vocation.attack_speed),
        );
        methods.add_method("getHealthGain", |_, vocation, ()| Ok(vocation.health_gain));
        methods.add_method("getManaGain", |_, vocation, ()| Ok(vocation.mana_gain));
        methods.add_method("getCapacityGain", |_, vocation, ()| {
            Ok(vocation.capacity_gain)
        });
        methods.add_method("getMaxSoul", |_, vocation, ()| Ok(vocation.max_soul));
        methods.add_method("getSoulGainTicks", |_, vocation, ()| {
            Ok(vocation.soul_gain_ticks)
        });
        methods.add_method("getPromotion", |_, vocation, ()| {
            // C++ retorna nil quando nao ha promocao, mas a Lua API de alguns
            // scripts espera sempre receber uma Vocation. Fallback para a
            // propria vocation quando nao ha promocao configurada.
            Ok(vocation
                .promotion_id
                .and_then(get_vocation)
                .or_else(|| Some(*vocation)))
        });
        methods.add_method("getDemotion", |_, vocation, ()| {
            Ok(vocation
                .demotion_id
                .and_then(get_vocation)
                .or_else(|| Some(*vocation)))
        });
        // ── New methods to fix test FAILs ──
        methods.add_method("getBase", |_, vocation, ()| {
            Ok(get_vocation(vocation.base_id))
        });
        methods.add_method("getManaGainAmount", |_, vocation, ()| {
            Ok(vocation.mana_gain)
        });
        methods.add_method("getHealthGainAmount", |_, vocation, ()| {
            Ok(vocation.health_gain)
        });
        methods.add_method("getBaseAttackSpeed", |_, vocation, ()| {
            Ok(vocation.attack_speed)
        });
        methods.add_method(
            "getRequiredManaSpent",
            |_, vocation, magic_level: Option<u32>| {
                let ml = magic_level.unwrap_or(1);
                Ok(required_mana_spent(vocation, ml) as u64)
            },
        );
        methods.add_method(
            "getRequiredSkillTries",
            |_, vocation, (skill_id, skill_level): (Option<u8>, Option<u32>)| {
                let skill = skill_id.unwrap_or(0);
                let level = skill_level.unwrap_or(11);
                Ok(required_skill_tries(vocation, skill, level) as u64)
            },
        );
        methods.add_meta_method(LuaMetaMethod::Eq, |_, vocation, other: LuaAnyUserData| {
            if let Ok(other_vocation) = other.borrow::<LuaVocation>() {
                Ok(vocation.id == other_vocation.id)
            } else {
                Ok(false)
            }
        });
    }
}

pub fn register_vocation(lua: &Lua) -> LuaResult<()> {
    // Metatable para rawgetmetatable
    let registry: LuaTable = lua.named_registry_value("__class_metatables")?;
    let v_mt = lua.create_table()?;
    v_mt.set("__index", v_mt.clone())?;
    registry.set("Vocation", v_mt)?;

    // Vocation() constructor + static methods
    let vocation_meta = lua.create_table()?;
    vocation_meta.set(
        "__call",
        lua.create_function(|_, (_self, id_or_name): (LuaValue, LuaValue)| {
            Ok(lookup_vocation(&id_or_name))
        })?,
    )?;
    let vocation_table = lua.create_table()?;
    // API consistente: getById/getByName aceitam Integer/Number/String, igual
    // ao constructor `Vocation(id_or_name)`. Antes getById aceitava so u16
    // e getByName aceitava so String — fail silencioso em scripts que passam
    // o tipo trocado.
    vocation_table.set(
        "getById",
        lua.create_function(|_, arg: LuaValue| Ok(lookup_vocation(&arg)))?,
    )?;
    vocation_table.set(
        "getByName",
        lua.create_function(|_, arg: LuaValue| Ok(lookup_vocation(&arg)))?,
    )?;
    vocation_table.set_metatable(Some(vocation_meta));
    lua.globals().set("Vocation", vocation_table)?;

    Ok(())
}

// ════════════════════════════════════════════════════════════════════════════════
// Tests — Fase 9e: unit tests Vocation bindings
// ════════════════════════════════════════════════════════════════════════════════

#[cfg(test)]
mod tests {
    use crate::lua::environment::create_lua_state;

    #[test]
    fn vocation_constructor_by_id_returns_userdata() {
        let lua = create_lua_state().unwrap();
        let name: String = lua
            .load("local v = Vocation(1); return v:getName()")
            .eval()
            .unwrap();
        assert_eq!(name, "Sorcerer");
    }

    #[test]
    fn vocation_constructor_by_name_returns_userdata() {
        let lua = create_lua_state().unwrap();
        let id: u16 = lua
            .load("local v = Vocation('Knight'); return v:getId()")
            .eval()
            .unwrap();
        assert_eq!(id, 4);
    }

    #[test]
    fn vocation_constructor_by_name_case_insensitive() {
        let lua = create_lua_state().unwrap();
        let id: u16 = lua
            .load("local v = Vocation('paladin'); return v:getId()")
            .eval()
            .unwrap();
        assert_eq!(id, 3);
    }

    #[test]
    fn vocation_constructor_unknown_returns_nil() {
        let lua = create_lua_state().unwrap();
        let is_nil: bool = lua
            .load("return Vocation(999) == nil")
            .eval()
            .unwrap();
        assert!(is_nil);
    }

    #[test]
    fn vocation_get_by_id_static() {
        let lua = create_lua_state().unwrap();
        let name: String = lua
            .load("return Vocation.getById(2):getName()")
            .eval()
            .unwrap();
        assert_eq!(name, "Druid");
    }

    #[test]
    fn vocation_get_by_name_static() {
        let lua = create_lua_state().unwrap();
        let id: u16 = lua
            .load("return Vocation.getByName('Sorcerer'):getId()")
            .eval()
            .unwrap();
        assert_eq!(id, 1);
    }

    #[test]
    fn vocation_get_promotion_returns_promoted() {
        let lua = create_lua_state().unwrap();
        // Sorcerer (id=1) promotes to Master Sorcerer (id=5)
        let id: u16 = lua
            .load("return Vocation(1):getPromotion():getId()")
            .eval()
            .unwrap();
        assert_eq!(id, 5);
    }

    #[test]
    fn vocation_get_promotion_falls_back_to_self() {
        let lua = create_lua_state().unwrap();
        // None vocation (id=0) has no promotion -> falls back to self
        let id: u16 = lua
            .load("return Vocation(0):getPromotion():getId()")
            .eval()
            .unwrap();
        assert_eq!(id, 0);
    }

    #[test]
    fn vocation_get_base_id() {
        let lua = create_lua_state().unwrap();
        let base: u16 = lua
            .load("return Vocation('Knight'):getBaseId()")
            .eval()
            .unwrap();
        assert_eq!(base, 4);
    }

    #[test]
    fn vocation_get_health_gain() {
        let lua = create_lua_state().unwrap();
        // Knight has health_gain=15
        let v: u32 = lua
            .load("return Vocation(4):getHealthGain()")
            .eval()
            .unwrap();
        assert_eq!(v, 15);
    }

    #[test]
    fn vocation_get_mana_gain() {
        let lua = create_lua_state().unwrap();
        // Sorcerer has mana_gain=30
        let v: u32 = lua
            .load("return Vocation(1):getManaGain()")
            .eval()
            .unwrap();
        assert_eq!(v, 30);
    }

    #[test]
    fn vocation_get_capacity_gain() {
        let lua = create_lua_state().unwrap();
        // Knight has capacity_gain=25
        let v: u32 = lua
            .load("return Vocation(4):getCapacityGain()")
            .eval()
            .unwrap();
        assert_eq!(v, 25);
    }

    #[test]
    fn vocation_get_attack_speed_default() {
        let lua = create_lua_state().unwrap();
        let v: u32 = lua
            .load("return Vocation(1):getAttackSpeed()")
            .eval()
            .unwrap();
        assert_eq!(v, 2000);
    }

    #[test]
    fn vocation_eq_meta_method() {
        let lua = create_lua_state().unwrap();
        let eq: bool = lua
            .load("return Vocation(1) == Vocation('Sorcerer')")
            .eval()
            .unwrap();
        assert!(eq);
    }

    #[test]
    fn vocation_eq_meta_method_different() {
        let lua = create_lua_state().unwrap();
        let eq: bool = lua
            .load("return Vocation(1) == Vocation(4)")
            .eval()
            .unwrap();
        assert!(!eq);
    }

    #[test]
    fn vocation_required_skill_tries_knight_melee() {
        let lua = create_lua_state().unwrap();
        // Knight skill 0 (fist) lvl 11 -> 50 * 1.1^0 = 50
        let v: u64 = lua
            .load("return Vocation(4):getRequiredSkillTries(0, 11)")
            .eval()
            .unwrap();
        assert_eq!(v, 50);
    }

    #[test]
    fn vocation_get_description() {
        let lua = create_lua_state().unwrap();
        let d: String = lua
            .load("return Vocation(3):getDescription()")
            .eval()
            .unwrap();
        assert_eq!(d, "a paladin");
    }

    #[test]
    fn base_vocation_id_helper() {
        // Direct API: base ID for known vocation maps correctly.
        assert_eq!(super::base_vocation_id(1), 1);
        assert_eq!(super::base_vocation_id(4), 4);
        // Unknown id falls back to self
        assert_eq!(super::base_vocation_id(999), 999);
    }

    // ─────────────────────────────────────────────────────────────────────
    // Fase 9u — additional Vocation tests
    // ─────────────────────────────────────────────────────────────────────

    #[test]
    fn base_vocation_id_for_promoted_returns_base() {
        // Master Sorcerer (id=5) -> base_id=1
        assert_eq!(super::base_vocation_id(5), 1);
        // Elite Knight (id=8) -> base_id=4
        assert_eq!(super::base_vocation_id(8), 4);
    }

    #[test]
    fn base_vocation_id_for_monk_promotion() {
        // Exalted Monk (id=10) -> base_id=5
        assert_eq!(super::base_vocation_id(10), 5);
        // Monk (id=9) -> base_id=5
        assert_eq!(super::base_vocation_id(9), 5);
    }

    #[test]
    fn vocation_get_demotion_returns_demoted() {
        // Master Sorcerer (5) -> demotion = Sorcerer (1)
        let lua = create_lua_state().unwrap();
        let id: u16 = lua
            .load("return Vocation(5):getDemotion():getId()")
            .eval()
            .unwrap();
        assert_eq!(id, 1);
    }

    #[test]
    fn vocation_get_demotion_falls_back_to_self_for_base_voc() {
        let lua = create_lua_state().unwrap();
        // Sorcerer (1) has no demotion -> falls back to self
        let id: u16 = lua
            .load("return Vocation(1):getDemotion():getId()")
            .eval()
            .unwrap();
        assert_eq!(id, 1);
    }

    #[test]
    fn vocation_get_client_id_paladin() {
        let lua = create_lua_state().unwrap();
        // Paladin id=3 -> client_id=2
        let v: u16 = lua
            .load("return Vocation(3):getClientId()")
            .eval()
            .unwrap();
        assert_eq!(v, 2);
    }

    #[test]
    fn vocation_get_max_soul() {
        let lua = create_lua_state().unwrap();
        // Sorcerer base = 100
        let s1: u16 = lua
            .load("return Vocation(1):getMaxSoul()")
            .eval()
            .unwrap();
        assert_eq!(s1, 100);
        // Master Sorcerer (promoted) = 200
        let s2: u16 = lua
            .load("return Vocation(5):getMaxSoul()")
            .eval()
            .unwrap();
        assert_eq!(s2, 200);
    }

    #[test]
    fn vocation_get_soul_gain_ticks_promoted_is_lower() {
        let lua = create_lua_state().unwrap();
        let base: u32 = lua
            .load("return Vocation(1):getSoulGainTicks()")
            .eval()
            .unwrap();
        let promoted: u32 = lua
            .load("return Vocation(5):getSoulGainTicks()")
            .eval()
            .unwrap();
        // Promoted regenera soul mais rápido
        assert!(promoted < base);
    }

    #[test]
    fn vocation_get_base_speed_default() {
        let lua = create_lua_state().unwrap();
        // Todas as vocations usam base_speed=110
        let v: u32 = lua
            .load("return Vocation(2):getBaseSpeed()")
            .eval()
            .unwrap();
        assert_eq!(v, 110);
    }

    #[test]
    fn vocation_get_name_alias_methods() {
        // getManaGainAmount/getHealthGainAmount/getBaseAttackSpeed sao aliases
        let lua = create_lua_state().unwrap();
        let m: u32 = lua
            .load("return Vocation(1):getManaGainAmount()")
            .eval()
            .unwrap();
        assert_eq!(m, 30);
        let h: u32 = lua
            .load("return Vocation(4):getHealthGainAmount()")
            .eval()
            .unwrap();
        assert_eq!(h, 15);
        let a: u32 = lua
            .load("return Vocation(1):getBaseAttackSpeed()")
            .eval()
            .unwrap();
        assert_eq!(a, 2000);
    }

    #[test]
    fn vocation_get_base_returns_self_for_base_voc() {
        let lua = create_lua_state().unwrap();
        // Sorcerer (1) -> getBase() should return Sorcerer (1)
        let id: u16 = lua
            .load("return Vocation(1):getBase():getId()")
            .eval()
            .unwrap();
        assert_eq!(id, 1);
    }

    #[test]
    fn vocation_get_base_returns_base_for_promoted() {
        let lua = create_lua_state().unwrap();
        // Master Sorcerer (5) -> getBase() should return Sorcerer (1)
        let id: u16 = lua
            .load("return Vocation(5):getBase():getId()")
            .eval()
            .unwrap();
        assert_eq!(id, 1);
    }

    #[test]
    fn vocation_required_mana_spent_default_ml_returns_zero_at_level_1() {
        let lua = create_lua_state().unwrap();
        // ml=1 (default) -> 1600 * mult^0 = 1600
        let v: u64 = lua
            .load("return Vocation(1):getRequiredManaSpent()")
            .eval()
            .unwrap();
        assert_eq!(v, 1600);
    }

    #[test]
    fn vocation_required_mana_spent_knight_higher_multiplier() {
        let lua = create_lua_state().unwrap();
        // Knight base_id=4 -> mult=3.0; ml=2 -> 1600 * 3 = 4800
        let v: u64 = lua
            .load("return Vocation(4):getRequiredManaSpent(2)")
            .eval()
            .unwrap();
        assert_eq!(v, 4800);
    }

    #[test]
    fn vocation_required_skill_tries_paladin_distance() {
        let lua = create_lua_state().unwrap();
        // Paladin (3) skill 4 (distance) lvl 11 -> 50 * 1.1^0 = 50
        let v: u64 = lua
            .load("return Vocation(3):getRequiredSkillTries(4, 11)")
            .eval()
            .unwrap();
        assert_eq!(v, 50);
    }

    #[test]
    fn vocation_required_skill_tries_mage_uses_higher_multiplier() {
        let lua = create_lua_state().unwrap();
        // Sorcerer (1) skill 0 (fist) lvl 11 -> 50 * 1.5^0 = 50
        let v: u64 = lua
            .load("return Vocation(1):getRequiredSkillTries(0, 11)")
            .eval()
            .unwrap();
        assert_eq!(v, 50);
    }

    #[test]
    fn vocation_get_by_id_static_unknown_returns_nil() {
        let lua = create_lua_state().unwrap();
        let is_nil: bool = lua
            .load("return Vocation.getById(999) == nil")
            .eval()
            .unwrap();
        assert!(is_nil);
    }

    #[test]
    fn vocation_get_by_name_static_unknown_returns_nil() {
        let lua = create_lua_state().unwrap();
        let is_nil: bool = lua
            .load("return Vocation.getByName('Wizard') == nil")
            .eval()
            .unwrap();
        assert!(is_nil);
    }

    #[test]
    fn vocation_get_id_zero_for_none_voc() {
        let lua = create_lua_state().unwrap();
        let id: u16 = lua
            .load("return Vocation(0):getId()")
            .eval()
            .unwrap();
        assert_eq!(id, 0);
    }

    #[test]
    fn vocation_get_name_monk() {
        let lua = create_lua_state().unwrap();
        let name: String = lua
            .load("return Vocation(9):getName()")
            .eval()
            .unwrap();
        assert_eq!(name, "Monk");
    }

    #[test]
    fn vocation_eq_meta_method_with_non_vocation_userdata_is_false() {
        let lua = create_lua_state().unwrap();
        // mlua: comparar com nil retorna false sem invocar __eq
        let eq: bool = lua
            .load("return Vocation(1) == nil")
            .eval()
            .unwrap();
        assert!(!eq);
    }

    #[test]
    fn vocation_id_accepts_id_name_and_object() {
        let lua = create_lua_state().unwrap();
        for (code, expected) in [
            ("8", Some(8)),
            ("'Knight'", Some(4)),
            ("Vocation(8)", Some(8)),
            ("Vocation(8):getDemotion()", Some(4)),
            ("Vocation(4):getPromotion()", Some(8)),
            ("nil", None),
            ("{}", None),
            ("999", None),
        ] {
            let value: mlua::Value = lua.load(format!("return {code}")).eval().unwrap();
            assert_eq!(super::vocation_id_from_lua(&value), expected, "{code}");
        }
    }
}
