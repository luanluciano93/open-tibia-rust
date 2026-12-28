//! Lua class `Charm` (C++ `charm_functions.cpp`). Every method reads the value,
//! or writes it when it gets an argument.

use crate::creatures::player::bestiary::{charm_def, edit_charm, CharmCategory, CharmDef};
use crate::enums::combat::CombatType;
use crate::lua_nil_index_fallback;
use mlua::prelude::*;

const CHARM_MAJOR: u8 = 1;
const CHARM_MINOR: u8 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LuaCharm(pub u8);

fn access<A: FromLua + 'static>(
    methods: &mut impl LuaUserDataMethods<LuaCharm>,
    name: &'static str,
    get: fn(&Lua, &CharmDef) -> LuaResult<LuaValue>,
    set: fn(&mut CharmDef, A),
) {
    methods.add_method(name, move |lua, this, value: LuaValue| {
        if value.is_nil() {
            return charm_def(this.0).map_or(Ok(LuaValue::Nil), |charm| get(lua, charm));
        }
        let value = A::from_lua(value, lua)?;
        Ok(LuaValue::Boolean(edit_charm(this.0, |charm| set(charm, value))))
    });
}

/// Charms live as long as the server, so their texts do too.
fn keep(target: &mut &'static str, text: String) {
    if *target != text {
        *target = Box::leak(text.into_boxed_str());
    }
}

fn three<T: Copy + Default>(values: &[T]) -> [T; 3] {
    std::array::from_fn(|index| values.get(index).copied().unwrap_or_default())
}

impl LuaUserData for LuaCharm {
    fn add_methods<M: LuaUserDataMethods<Self>>(methods: &mut M) {
        access(
            methods,
            "name",
            |lua, charm| charm.name.into_lua(lua),
            |charm, name: String| keep(&mut charm.name, name),
        );
        access(
            methods,
            "description",
            |lua, charm| charm.description.into_lua(lua),
            |charm, text: String| keep(&mut charm.description, text),
        );
        access(
            methods,
            "category",
            |lua, charm| (if charm.major { CHARM_MAJOR } else { CHARM_MINOR }).into_lua(lua),
            |charm, category: u8| charm.major = category == CHARM_MAJOR,
        );
        access(
            methods,
            "type",
            |lua, charm| {
                let kind: u8 = match charm.category {
                    CharmCategory::Offensive => 1,
                    CharmCategory::Defensive => 2,
                    CharmCategory::Passive => 3,
                };
                kind.into_lua(lua)
            },
            |charm, kind: u8| {
                charm.category = match kind {
                    1 => CharmCategory::Offensive,
                    2 => CharmCategory::Defensive,
                    _ => CharmCategory::Passive,
                }
            },
        );
        access(
            methods,
            "points",
            |lua, charm| charm.points_per_tier.to_vec().into_lua(lua),
            |charm, points: Vec<u16>| charm.points_per_tier = three(&points),
        );
        access(
            methods,
            "damageType",
            |lua, charm| (charm.damage_type as u8).into_lua(lua),
            |charm, kind: u8| charm.damage_type = CombatType::from_u8(kind).unwrap_or(CombatType::None),
        );
        access(
            methods,
            "percentage",
            |lua, charm| charm.percent.into_lua(lua),
            |charm, percent: f64| charm.percent = percent,
        );
        access(
            methods,
            "chance",
            |lua, charm| {
                // The first one is the chance of a charm not bought yet.
                let [first, second, third] = charm.chance;
                vec![0.0, first, second, third].into_lua(lua)
            },
            |charm, chance: Vec<f64>| charm.chance = three(&chance),
        );
        access(
            methods,
            "messageCancel",
            |lua, charm| charm.cancel_message.into_lua(lua),
            |charm, text: String| keep(&mut charm.cancel_message, text),
        );
        access(
            methods,
            "messageServerLog",
            |lua, charm| charm.log_message.into_lua(lua),
            |charm, log: bool| charm.log_message = log,
        );
        access(
            methods,
            "effect",
            |lua, charm| charm.effect.into_lua(lua),
            |charm, effect: u16| charm.effect = effect,
        );
        // No charm of the datapack has sounds and nothing plays them.
        for name in ["castSound", "impactSound"] {
            methods.add_method(name, |_, _, sound: Option<u16>| {
                Ok(if sound.is_some() { LuaValue::Boolean(true) } else { LuaValue::Integer(0) })
            });
        }
        methods.add_meta_method(LuaMetaMethod::Eq, |_, this, other: LuaAnyUserData| {
            Ok(other.borrow::<LuaCharm>().is_ok_and(|other| *other == *this))
        });
        // `Charm.register` comes from the datapack.
        methods.add_meta_method(LuaMetaMethod::Index, |lua, _, key: String| {
            lua.globals().get::<LuaTable>("Charm")?.raw_get::<LuaValue>(key)
        });
    }
}

pub fn register_charm(lua: &Lua) -> LuaResult<()> {
    let charm_table = lua.create_table()?;
    let charm_meta = lua.create_table()?;
    charm_meta.set(
        "__call",
        lua.create_function(|_, (_self, id): (LuaValue, u8)| {
            Ok(charm_def(id).map(|charm| LuaCharm(charm.id)))
        })?,
    )?;
    charm_meta.set("__index", lua_nil_index_fallback!(lua)?)?;
    charm_table.set_metatable(Some(charm_meta));
    lua.globals().set("Charm", charm_table)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn script_registers_a_charm() {
        let lua = Lua::new();
        register_charm(&lua).expect("class");
        // The last charm, with the values it already has: other tests read it.
        let before = charm_def(24).cloned().expect("overflux");
        lua.load(
            r#"
            Charm.register = function(self, mask) self:points(mask.points) self:chance(mask.chance) end
            local charm = Charm(24)
            charm:register({ points = charm:points(), chance = { select(2, unpack(charm:chance())) } })
            assert(charm:category() == 1 and charm:messageServerLog() == true)
            assert(charm:chance()[1] == 0 and #charm:chance() == 4)
            assert(charm == Charm(24) and Charm(200) == nil)
            "#,
        )
        .exec()
        .expect("script");
        assert_eq!(charm_def(24), Some(&before));
    }
}
