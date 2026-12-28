//! Lua class `Vocation`, over `data/XML/vocations.xml`.

use crate::io::xml::{get_vocation as vocation_data, VocationData, VOCATIONS};
use mlua::prelude::*;

#[derive(Clone, Copy)]
struct LuaVocation(&'static VocationData);

fn get_vocation(id: u16) -> Option<LuaVocation> {
    vocation_data(id).map(LuaVocation)
}

/// The vocation this one becomes with a promotion.
fn promoted(vocation: &VocationData) -> Option<LuaVocation> {
    let all = VOCATIONS.get()?.values();
    all.filter(|other| other.id != vocation.id && other.from_vocation == vocation.id)
        .min_by_key(|other| other.id)
        .filter(|_| vocation.id != 0)
        .map(LuaVocation)
}

/// Try to resolve the base vocation id, returning `None` (with warn) when
/// the id is unknown. Use this for cases where a missing vocation should
/// propagate as "no base" (e.g. Lua API consumers).
pub(crate) fn try_base_vocation_id(id: u16) -> Option<u16> {
    match get_vocation(id) {
        Some(vocation) => Some(u16::from(vocation.0.base_id)),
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
    let mut all = VOCATIONS.get()?.values();
    all.find(|vocation| vocation.name.eq_ignore_ascii_case(name)).map(LuaVocation)
}

/// Vocation id out of what scripts hand over: id, name or `Vocation`.
/// None when there is no such vocation.
pub fn vocation_id_from_lua(value: &LuaValue) -> Option<u16> {
    match value {
        LuaValue::UserData(data) => data.borrow::<LuaVocation>().ok().map(|v| v.0.id),
        _ => lookup_vocation(value).map(|v| v.0.id),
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

impl mlua::UserData for LuaVocation {
    fn add_methods<M: LuaUserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("getId", |_, this, ()| Ok(this.0.id));
        methods.add_method("getBaseId", |_, this, ()| Ok(this.0.base_id));
        methods.add_method("getClientId", |_, this, ()| Ok(this.0.client_id));
        methods.add_method("getName", |_, this, ()| Ok(this.0.name.clone()));
        methods.add_method("getDescription", |_, this, ()| Ok(this.0.description.clone()));
        methods.add_method("getRequiredSkillTries", |_, this, (skill, level): (u8, u16)| {
            Ok(this.0.get_req_skill_tries(skill, level))
        });
        methods.add_method("getRequiredManaSpent", |_, this, magic_level: u32| {
            Ok(this.0.get_req_mana(magic_level))
        });
        methods.add_method("getCapacityGain", |_, this, ()| Ok(this.0.capacity_gain));
        // Per level.
        methods.add_method("getHealthGain", |_, this, ()| Ok(this.0.health_gain));
        methods.add_method("getManaGain", |_, this, ()| Ok(this.0.mana_gain));
        // Per interval while fed.
        methods.add_method("getHealthGainTicks", |_, this, ()| Ok(this.0.regeneration().health_interval));
        methods.add_method("getHealthGainAmount", |_, this, ()| Ok(this.0.regeneration().health_gain));
        methods.add_method("getManaGainTicks", |_, this, ()| Ok(this.0.regeneration().mana_interval));
        methods.add_method("getManaGainAmount", |_, this, ()| Ok(this.0.regeneration().mana_gain));
        methods.add_method("getMaxSoul", |_, this, ()| Ok(this.0.soul_max));
        methods.add_method("getSoulGainTicks", |_, this, ()| Ok(this.0.soul_interval()));
        methods.add_method("getBaseAttackSpeed", |_, this, ()| Ok(this.0.attack_speed));
        methods.add_method("getAttackSpeed", |_, this, ()| Ok(this.0.attack_interval()));
        methods.add_method("getBaseSpeed", |_, this, ()| Ok(this.0.base_speed));
        // nil without one: scripts loop until there is no demotion.
        methods.add_method("getDemotion", |_, this, ()| {
            let from = this.0.from_vocation;
            Ok(get_vocation(from).filter(|_| from != 0 && from != this.0.id))
        });
        methods.add_method("getPromotion", |_, this, ()| Ok(promoted(this.0)));
        methods.add_method("getAbsorbPercent", |_, this, combat: usize| {
            Ok(this.0.absorb(combat))
        });
        methods.add_method("increaseAbsorbPercent", |_, this, (combat, value): (usize, i16)| {
            this.0.increase_absorb(combat, value);
            Ok(value)
        });
        methods.add_meta_method(LuaMetaMethod::Eq, |_, vocation, other: LuaAnyUserData| {
            if let Ok(other_vocation) = other.borrow::<LuaVocation>() {
                Ok(vocation.0.id == other_vocation.0.id)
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

#[cfg(test)]
mod tests {
    use crate::lua::environment::create_lua_state;

    fn run(script: &str) {
        crate::io::xml::load_vocations_for_tests();
        create_lua_state().unwrap().load(script).exec().unwrap();
    }

    #[test]
    fn vocations_come_from_the_xml() {
        run(r#"
            local knight = Vocation("knight")
            assert(knight:getId() == 4 and knight == Vocation(4) and knight ~= Vocation(3))
            assert(knight:getHealthGain() == 15 and knight:getHealthGainAmount() ~= 15)
            assert(knight:getRequiredManaSpent(2) == 4800)
            assert(knight:getRequiredSkillTries(SKILL_SWORD, 11) == 50)
            assert(Vocation(1):getMaxSoul() == 100 and Vocation(5):getMaxSoul() == 200)
            assert(Vocation(5):getSoulGainTicks() < Vocation(1):getSoulGainTicks())
            assert(Vocation(12345) == nil and Vocation("nobody") == nil)
        "#);
    }

    #[test]
    fn promotions_end() {
        run(r#"
            for base, promoted in pairs({ [1] = 5, [2] = 6, [3] = 7, [4] = 8, [9] = 10 }) do
                assert(Vocation(base):getPromotion():getId() == promoted)
                assert(Vocation(promoted):getDemotion():getId() == base)
                assert(Vocation(promoted):getBaseId() == Vocation(base):getBaseId())
                assert(Vocation(promoted):getPromotion() == nil)
                assert(Vocation(base):getDemotion() == nil)
            end
            assert(Vocation(0):getPromotion() == nil)
        "#);
    }

    #[test]
    fn scripts_change_what_a_vocation_absorbs() {
        run(r#"
            local ice = COMBAT_ICEDAMAGE
            local before, other = Vocation(3):getAbsorbPercent(ice), Vocation(1):getAbsorbPercent(ice)
            Vocation(3):increaseAbsorbPercent(ice, 7)
            Vocation(3):increaseAbsorbPercent(ice, -2)
            assert(Vocation(3):getAbsorbPercent(ice) == before + 5)
            assert(Vocation(1):getAbsorbPercent(ice) == other)
            Vocation(3):increaseAbsorbPercent(ice, -5)
        "#);
    }

    #[test]
    fn an_unknown_vocation_is_its_own_base() {
        crate::io::xml::load_vocations_for_tests();
        assert_eq!(super::base_vocation_id(8), 4);
        assert_eq!(super::base_vocation_id(999), 999);
    }
}
