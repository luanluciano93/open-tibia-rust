//! `MonsterSpell`: a monster spell written by a script.
//! Maps to C++ `monster_spell_functions.cpp`.

use mlua::prelude::*;

use crate::creatures::monster::spell::{combat_type, condition_type, SpellDefinition};

#[derive(Debug, Clone, Default)]
pub struct LuaMonsterSpell(pub SpellDefinition);

impl mlua::UserData for LuaMonsterSpell {
    fn add_methods<M: LuaUserDataMethods<Self>>(methods: &mut M) {
        /// Setters of one field. A missing argument reads as zero, as in C++.
        macro_rules! set {
            ($($name:literal => $field:ident as $kind:ty),* $(,)?) => {
                $(methods.add_method_mut($name, |_, this, value: Option<f64>| {
                    this.0.$field = value.unwrap_or_default() as $kind;
                    Ok(true)
                });)*
            };
        }
        set! {
            "setChance" => chance as i64,
            "setInterval" => interval as i64,
            "setRange" => range as i64,
            "setCombatLength" => length as i32,
            "setCombatSpread" => spread as i32,
            "setCombatRadius" => radius as i32,
            "setConditionSpeedChange" => speed_change as i32,
            "setConditionDuration" => duration as i32,
            "setConditionTickInterval" => tick_interval as i32,
            "setCombatShootEffect" => shoot as u16,
            "setCombatEffect" => effect as u16,
            "setOutfitItem" => outfit_item as u16,
            "castSound" => cast_sound as u16,
            "impactSound" => impact_sound as u16,
        }
        methods.add_method_mut("setType", |_, this, name: Option<String>| {
            this.0.name = name.unwrap_or_default();
            Ok(true)
        });
        methods.add_method_mut("setScriptName", |_, this, name: Option<String>| {
            this.0.script = name.unwrap_or_default();
            Ok(true)
        });
        methods.add_method_mut("setOutfitMonster", |_, this, name: Option<String>| {
            this.0.outfit_monster = name.unwrap_or_default();
            Ok(true)
        });
        methods.add_method_mut("setNeedTarget", |_, this, value: LuaValue| {
            this.0.need_target = !matches!(value, LuaValue::Nil | LuaValue::Boolean(false));
            Ok(true)
        });
        methods.add_method_mut("setCombatValue", |_, this, (min, max): (Option<f64>, Option<f64>)| {
            this.0.min = min.unwrap_or_default() as i32;
            this.0.max = max.unwrap_or_default() as i32;
            Ok(true)
        });
        methods.add_method_mut("setAttackValue", |_, this, (attack, skill): (Option<f64>, Option<f64>)| {
            this.0.attack = attack.unwrap_or_default() as i32;
            this.0.skill = skill.unwrap_or_default() as i32;
            Ok(true)
        });
        methods.add_method_mut("setCombatType", |_, this, value: Option<f64>| {
            this.0.kind = combat_type(value.unwrap_or_default() as i64);
            Ok(true)
        });
        methods.add_method_mut("setConditionType", |_, this, value: Option<f64>| {
            const REMOVED: i64 = 254;
            let value = value.unwrap_or_default() as i64;
            if value == REMOVED {
                tracing::error!("MonsterSpell:setConditionType: invalid condition type {value}");
                return Ok(false);
            }
            this.0.condition = condition_type(value);
            Ok(true)
        });
        methods.add_method_mut(
            "setConditionDamage",
            |_, this, (min, max, start): (Option<f64>, Option<f64>, Option<f64>)| {
                this.0.condition_min = min.unwrap_or_default() as i32;
                this.0.condition_max = max.unwrap_or_default() as i32;
                this.0.condition_start = start.unwrap_or_default() as i32;
                Ok(true)
            },
        );
    }
}

pub fn register_monsterspell(lua: &Lua) -> LuaResult<()> {
    let create = lua.create_function(|_, _: LuaMultiValue| Ok(LuaMonsterSpell::default()))?;
    lua.globals().set("MonsterSpell", create)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::enums::combat::CombatType;
    use crate::game::condition_system::ConditionType;

    #[test]
    fn a_script_describes_a_spell() {
        let lua = Lua::new();
        register_monsterspell(&lua).unwrap();
        let spell: LuaAnyUserData = lua
            .load(
                r#"
                local spell = MonsterSpell()
                assert(spell:setType("combat"))
                spell:setInterval(3000)
                spell:setChance(20)
                spell:setCombatType(3)
                spell:setCombatValue(-10, -90)
                spell:setCombatRadius(3)
                spell:setNeedTarget(true)
                spell:setCombatEffect(7)
                spell:setConditionType(2)
                spell:setConditionDamage(40, 40, 0)
                assert(spell:setConditionType(254) == false)
                return spell
                "#,
            )
            .eval()
            .unwrap();
        let spell = spell.borrow::<LuaMonsterSpell>().unwrap().0.build().unwrap();
        assert_eq!((spell.interval_ms, spell.chance), (3000, 20));
        assert_eq!((spell.kind, spell.min, spell.max), (CombatType::FireDamage, -90, -10));
        assert!(spell.need_target && spell.area.is_some());
        let crate::creatures::monster::spell::SpellCondition::Ready(condition) = &spell.conditions[0]
        else {
            panic!("not a condition");
        };
        assert_eq!(condition.condition_type, ConditionType::Fire);
    }
}
