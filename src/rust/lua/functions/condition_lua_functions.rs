//! `Condition` class of Lua and the condition methods of every creature.
//!
//! Maps to C++ `src/lua/functions/creatures/combat/condition_functions.cpp`
//! and to the condition methods of `creature_functions.cpp`.

use crate::enums::combat::ConditionType as LegacyConditionType;
use crate::game::condition_system::{self, Condition, ConditionType, Effect, SpeedFormula, COMBAT_ID};
use crate::lua::functions::game_functions::parse_outfit;
use crate::lua::world_bridge::{with_world, with_world_mut};
use crate::utils::definitions::{CreatureId, Outfit, Position};
use mlua::prelude::*;

const PARAM_CASTER_POSITION: u8 = 60;

/// Names of C++ `PlayerIcon`, by value.
const ICON_NAMES: [&str; 30] = [
    "Poison",
    "Burn",
    "Energy",
    "Drunk",
    "ManaShield",
    "Paralyze",
    "Haste",
    "Swords",
    "Drowning",
    "Freezing",
    "Dazzled",
    "Cursed",
    "PartyBuff",
    "RedSwords",
    "Pigeon",
    "Bleeding",
    "LesserHex",
    "IntenseHex",
    "GreaterHex",
    "Rooted",
    "Feared",
    "GoshnarTaint1",
    "GoshnarTaint2",
    "GoshnarTaint3",
    "GoshnarTaint4",
    "GoshnarTaint5",
    "NewManaShield",
    "Agony",
    "Powerless",
    "MonksVirtueBonus",
];

/// A condition in Lua. One that came from `getCondition` still belongs to that
/// creature, so `setTicks` changes the running one too.
#[derive(Clone)]
pub struct LuaCondition {
    pub condition: Condition,
    holder: Option<CreatureId>,
}

impl LuaCondition {
    pub fn new(condition: Condition) -> Self {
        Self { condition, holder: None }
    }

    /// Bring the time and numbers of the running condition, or write ours to it.
    fn write_back(&self) {
        let Some(id) = self.holder else {
            return;
        };
        with_world_mut(|world| {
            let running = world.creatures.get_mut(&id).and_then(|creature| {
                creature.conditions.iter_mut().find(|active| active.same_key(&self.condition))
            });
            if let Some(running) = running {
                *running = self.condition.clone();
            }
        });
    }

    fn set_parameter(&mut self, key: u8, value: &LuaValue) -> LuaResult<()> {
        let number = match value {
            LuaValue::Boolean(value) => i32::from(*value),
            LuaValue::Integer(value) => *value as i32,
            LuaValue::Number(value) => *value as i32,
            LuaValue::Table(position) if key == PARAM_CASTER_POSITION => {
                if let Effect::Fear { from, .. } = &mut self.condition.effect {
                    *from = Position::new(position.get("x")?, position.get("y")?, position.get("z")?);
                }
                return Ok(());
            }
            _ => 0,
        };
        self.condition.set_param(key, number);
        self.write_back();
        Ok(())
    }

    fn set_outfit(&mut self, args: &[LuaValue]) -> bool {
        let Effect::Outfit(outfit) = &mut self.condition.effect else {
            return false;
        };
        *outfit = match args.first() {
            Some(LuaValue::Table(table)) => parse_outfit(table),
            _ => {
                let number = |index: usize| match args.get(index) {
                    Some(LuaValue::Integer(value)) => *value as u16,
                    Some(LuaValue::Number(value)) => *value as u16,
                    _ => 0,
                };
                Outfit {
                    look_type_ex: number(0),
                    look_type: number(1),
                    look_head: number(2) as u8,
                    look_body: number(3) as u8,
                    look_legs: number(4) as u8,
                    look_feet: number(5) as u8,
                    look_addons: number(6) as u8,
                    look_mount: number(7),
                    look_mount_head: number(8) as u8,
                    look_mount_body: number(9) as u8,
                    look_mount_legs: number(10) as u8,
                    look_mount_feet: number(11) as u8,
                }
            }
        };
        true
    }

    /// The condition as it runs now.
    fn current(&self) -> Condition {
        self.holder
            .and_then(|id| {
                with_world(|world| {
                    let creature = world.creatures.get(&id)?;
                    creature.conditions.iter().find(|c| c.same_key(&self.condition)).cloned()
                })
                .flatten()
            })
            .unwrap_or_else(|| self.condition.clone())
    }
}

impl LuaUserData for LuaCondition {
    fn add_methods<M: LuaUserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("getType", |_, this, ()| Ok(this.condition.condition_type.as_legacy() as u8));
        methods.add_method("getId", |_, this, ()| Ok(this.condition.condition_id));
        methods.add_method("getSubId", |_, this, ()| Ok(this.condition.sub_id));
        methods.add_method("getTicks", |_, this, ()| Ok(this.current().ticks_ms()));
        methods.add_method("getFoodTicks", |_, this, ()| Ok(this.current().ticks_ms().max(0)));
        methods.add_method("getEndTime", |_, this, ()| {
            let condition = this.current();
            Ok(match condition.ticks_ms() {
                -1 | 0 => 0,
                ticks => crate::creatures::player::combat_state::now_ms() + i64::from(ticks),
            })
        });
        methods.add_method("getIcons", |_, this, ()| {
            let icons = this.condition.icons();
            Ok((0..ICON_NAMES.len())
                .filter(|bit| icons & (1 << bit) != 0)
                .map(|bit| ICON_NAMES[bit])
                .collect::<Vec<_>>())
        });
        methods.add_method("isPermanent", |_, this, ()| Ok(this.condition.is_permanent()));
        methods.add_method("isBuff", |_, this, ()| Ok(this.condition.buff));
        methods.add_method("clone", |_, this, ()| Ok(Self::new(this.current())));
        methods.add_method("delete", |_, _, ()| Ok(()));

        methods.add_method_mut("setTicks", |_, this, ticks: i32| {
            this.condition = this.current();
            this.condition.set_ticks_ms(ticks);
            this.write_back();
            Ok(true)
        });
        methods.add_method_mut("setParameter", |_, this, (key, value): (LuaValue, LuaValue)| {
            this.condition = this.current();
            // Scripts pass constants that do not exist; those change nothing.
            this.set_parameter(super::value::number(&key) as u8, &value)?;
            Ok(true)
        });
        methods.add_method_mut(
            "setFormula",
            |_, this, (min_a, min_b, max_a, max_b): (f32, f32, f32, f32)| {
                let Effect::Speed(formula) = &mut this.condition.effect else {
                    return Ok(None);
                };
                *formula = SpeedFormula { min_a, min_b, max_a, max_b };
                Ok(Some(true))
            },
        );
        methods.add_method_mut(
            "addDamage",
            |_, this, (rounds, interval, value): (i32, i32, i32)| {
                if !matches!(this.condition.effect, Effect::Damage(_)) {
                    return Ok(None);
                }
                Ok(Some(this.condition.add_damage(rounds, interval, value)))
            },
        );
        methods.add_method_mut("setOutfit", |_, this, args: mlua::Variadic<LuaValue>| {
            Ok(this.set_outfit(&args).then_some(true))
        });
    }
}

/// `Condition(type, conditionId = CONDITIONID_COMBAT, subId = 0, isPersistent = false)`
fn create(
    _: &Lua,
    (_class, kind, id, sub_id, persistent): (
        LuaValue,
        Option<u8>,
        Option<i8>,
        Option<u32>,
        Option<bool>,
    ),
) -> LuaResult<Option<LuaCondition>> {
    let Some(kind) = kind.and_then(LegacyConditionType::from_u8).and_then(ConditionType::from_legacy)
    else {
        tracing::error!("Condition(): invalid condition type {kind:?}");
        return Ok(None);
    };
    let mut condition = Condition::new(kind, 0)
        .with_condition_id(id.unwrap_or(COMBAT_ID))
        .with_sub_id(sub_id.unwrap_or(0));
    condition.persistent = persistent.unwrap_or(false);
    Ok(Some(LuaCondition::new(condition)))
}

pub fn register_condition(lua: &Lua) -> LuaResult<()> {
    let class = lua.create_table()?;
    // `Condition.addDamage(condition, ...)`, which compat.lua gives old names to.
    for name in ["setParameter", "addDamage", "setOutfit", "setFormula"] {
        class.set(
            name,
            lua.create_function(move |_, (condition, args): (LuaAnyUserData, LuaMultiValue)| {
                condition.call_method::<LuaMultiValue>(name, args)
            })?,
        )?;
    }
    let meta = lua.create_table()?;
    meta.set("__call", lua.create_function(create)?)?;
    class.set_metatable(Some(meta));
    lua.globals().set("Condition", class)
}

pub(crate) fn runtime_type(kind: u8) -> Option<ConditionType> {
    LegacyConditionType::from_u8(kind).and_then(ConditionType::from_legacy)
}

fn find(id: CreatureId, kind: u8, condition_id: Option<i8>, sub_id: Option<u32>) -> Option<Condition> {
    let kind = runtime_type(kind)?;
    let key = Condition::new(kind, 0)
        .with_condition_id(condition_id.unwrap_or(COMBAT_ID))
        .with_sub_id(sub_id.unwrap_or(0));
    with_world(|world| {
        world.creatures.get(&id)?.conditions.iter().find(|active| active.same_key(&key)).cloned()
    })
    .flatten()
}

/// `getCondition`, `hasCondition`, `addCondition` and `removeCondition`, the
/// same for every class of creature. `id` tells which creature the object is.
pub fn add_creature_methods<T, M>(methods: &mut M, id: fn(&T) -> CreatureId)
where
    T: 'static,
    M: LuaUserDataMethods<T>,
{
    methods.add_method(
        "getCondition",
        move |_, this, (kind, condition_id, sub_id): (u8, Option<i8>, Option<u32>)| {
            let holder = id(this);
            Ok(find(holder, kind, condition_id, sub_id)
                .map(|condition| LuaCondition { condition, holder: Some(holder) }))
        },
    );
    methods.add_method("hasCondition", move |_, this, (kind, sub_id): (u8, Option<u32>)| {
        let sub_id = sub_id.unwrap_or(0);
        Ok(runtime_type(kind).is_some_and(|runtime| {
            with_world(|world| {
                let suppressed = world
                    .players
                    .get(&id(this))
                    .is_some_and(|player| player.total_abilities.is_condition_suppressed(kind));
                !suppressed
                    && world.creatures.get(&id(this)).is_some_and(|creature| {
                        creature
                            .conditions
                            .iter()
                            .any(|c| c.condition_type == runtime && c.sub_id == sub_id)
                    })
            })
            .unwrap_or(false)
        }))
    });
    methods.add_method("addCondition", move |_, this, condition: Option<LuaAnyUserData>| {
        let Some(condition) = condition else {
            return Ok(None);
        };
        let condition = condition.borrow::<LuaCondition>()?.condition.clone();
        Ok(with_world_mut(|world| condition_system::add(world, id(this), condition)))
    });
    methods.add_method(
        "removeCondition",
        move |_,
              this,
              (kind, condition_id, sub_id, _force): (u8, Option<i8>, Option<u32>, Option<bool>)| {
            let Some(found) = find(id(this), kind, condition_id, sub_id) else {
                return Ok(None);
            };
            with_world_mut(|world| {
                // Without a sub id every condition of that type and id leaves.
                condition_system::remove_where(world, id(this), |active| {
                    active.condition_type == found.condition_type
                        && active.condition_id == found.condition_id
                        && (found.sub_id == 0 || active.sub_id == found.sub_id)
                });
            });
            Ok(Some(true))
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lua::environment::create_lua_state;

    fn built(script: &str) -> Condition {
        let lua = create_lua_state().unwrap();
        let condition: LuaAnyUserData = lua.load(script).eval().unwrap();
        let condition = condition.borrow::<LuaCondition>().unwrap().condition.clone();
        condition
    }

    #[test]
    fn the_constructor_takes_type_id_sub_id_and_persistence() {
        let condition = built("return Condition(CONDITION_FIRE)");
        assert_eq!(condition.condition_type, ConditionType::Fire);
        assert_eq!((condition.condition_id, condition.sub_id), (COMBAT_ID, 0));
        assert_eq!(condition.ticks_remaining, 0);

        let condition = built("return Condition(CONDITION_ATTRIBUTES, CONDITIONID_DEFAULT, 42, true)");
        assert_eq!((condition.condition_id, condition.sub_id), (-1, 42));
        assert!(condition.persistent);
    }

    #[test]
    fn an_unknown_type_gives_nil() {
        let lua = create_lua_state().unwrap();
        let nothing: bool = lua.load("return Condition(0) == nil and Condition(200) == nil").eval().unwrap();
        assert!(nothing);
    }

    #[test]
    fn parameters_take_numbers_booleans_and_positions() {
        let condition = built(
            "local c = Condition(CONDITION_POISON)
             c:setParameter(CONDITION_PARAM_DELAYED, true)
             c:setParameter(CONDITION_PARAM_TICKS, 5000)
             c:setParameter(CONDITION_PARAM_BUFF_SPELL, 1)
             return c",
        );
        assert!(condition.buff);
        assert_eq!(condition.ticks_ms(), 5000);
        assert!(matches!(&condition.effect, Effect::Damage(damage) if damage.delayed));

        let condition = built(
            "local c = Condition(CONDITION_FEARED)
             c:setParameter(60, { x = 100, y = 200, z = 7 })
             return c",
        );
        let from = Position::new(100, 200, 7);
        assert!(matches!(condition.effect, Effect::Fear { from: at, .. } if at == from));
    }

    #[test]
    fn damage_can_be_added_by_the_old_function_names() {
        let condition = built(
            "local c = Condition(CONDITION_ENERGY)
             Condition.addDamage(c, 2, 3000, -25)
             c:addDamage(1, 3000, -45)
             return c",
        );
        assert_eq!(condition.ticks_ms(), 9000);
        let Effect::Damage(damage) = &condition.effect else {
            panic!("not a damage condition");
        };
        let values: Vec<i32> = damage.rounds.iter().map(|round| round.value).collect();
        assert_eq!(values, [-25, -25, -45]);
    }

    #[test]
    fn outfits_come_as_a_table_or_as_numbers() {
        for script in [
            "local c = Condition(CONDITION_OUTFIT) c:setOutfit({ lookType = 230, lookFeet = 7 }) return c",
            "local c = Condition(CONDITION_OUTFIT) c:setOutfit(0, 230, 0, 0, 0, 7) return c",
        ] {
            let condition = built(script);
            let Effect::Outfit(outfit) = condition.effect else {
                panic!("not an outfit condition");
            };
            assert_eq!((outfit.look_type, outfit.look_feet), (230, 7));
        }
    }

    #[test]
    fn icons_have_the_names_of_the_enum() {
        let lua = create_lua_state().unwrap();
        let names: Vec<String> = lua
            .load(
                "local c = Condition(CONDITION_HASTE)
                 c:setParameter(CONDITION_PARAM_BUFF_SPELL, true)
                 return c:getIcons()",
            )
            .eval()
            .unwrap();
        assert_eq!(names, ["Haste", "PartyBuff"]);
    }

    #[test]
    fn a_clone_is_apart_from_the_original() {
        let condition = built(
            "local c = Condition(CONDITION_HASTE)
             c:setTicks(1000)
             local other = c:clone()
             other:setTicks(9000)
             return c",
        );
        assert_eq!(condition.ticks_ms(), 1000);
    }
}
