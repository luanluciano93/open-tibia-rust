//! Lua bindings for the `Weapon` class.
//!
//! Maps to C++ `src/lua/functions/items/weapon_functions.cpp`.
//! A weapon is a table with the fields the setters fill. `register()` turns it
//! into a [`ScriptedWeapon`], which the combat prefers over the weapon of
//! `items.xml`, and keeps the table for its `onUseWeapon`.

use mlua::prelude::*;

use super::value::{number, text, truthy, Kind};
use crate::enums::combat::CombatType;
use crate::items::item_script::{
    ammo_type, element, register_weapon as store_weapon, ItemScript, ScriptedWeapon, WeaponAction,
};

/// Registered weapons by the id of their item.
pub const WEAPONS: &str = "__weapons";

const NUMBER: Kind = Kind::Number(0);
const FLAG: Kind = Kind::Flag(false);

/// Setters that only store their argument.
const FIELDS: [(&str, &str, Kind); 22] = [
    ("id", "_id", NUMBER),
    ("level", "_level", NUMBER),
    ("magicLevel", "_magic_level", NUMBER),
    ("mana", "_mana", NUMBER),
    ("manaPercent", "_mana_percent", NUMBER),
    ("health", "_health", NUMBER),
    ("healthPercent", "_health_percent", NUMBER),
    ("soul", "_soul", NUMBER),
    ("breakChance", "_break_chance", NUMBER),
    ("premium", "_premium", FLAG),
    ("wieldUnproperly", "_unproperly", FLAG),
    ("attack", "_attack", NUMBER),
    ("defense", "_defense", NUMBER),
    ("range", "_range", NUMBER),
    ("charges", "_charges", NUMBER),
    ("duration", "_duration", NUMBER),
    ("decayTo", "_decay_to", NUMBER),
    ("transformEquipTo", "_transform_equip", NUMBER),
    ("transformDeEquipTo", "_transform_de_equip", NUMBER),
    ("hitChance", "_hit_chance", NUMBER),
    ("maxHitChance", "_max_hit_chance", NUMBER),
    ("shootType", "_shoot_type", NUMBER),
];

pub fn register_weapon(lua: &Lua) -> LuaResult<()> {
    let methods = lua.create_table()?;
    for (name, field, kind) in FIELDS {
        methods.set(
            name,
            lua.create_function(move |lua, (weapon, value): (LuaTable, LuaValue)| {
                weapon.raw_set(field, kind.convert(lua, &value)?)?;
                Ok(true)
            })?,
        )?;
    }
    methods.set(
        "slotType",
        lua.create_function(|_, (weapon, slot): (LuaTable, LuaValue)| {
            weapon.raw_set("_slot_type", text(&slot).to_lowercase())?;
            Ok(true)
        })?,
    )?;
    methods.set("damage", lua.create_function(damage)?)?;
    methods.set("element", lua.create_function(set_element)?)?;
    methods.set("extraElement", lua.create_function(extra_element)?)?;
    methods.set("action", lua.create_function(action)?)?;
    methods.set("ammoType", lua.create_function(set_ammo_type)?)?;
    methods.set("vocation", lua.create_function(vocation)?)?;
    methods.set(
        "onUseWeapon",
        lua.create_function(|_, (weapon, callback): (LuaTable, LuaFunction)| {
            weapon.raw_set("onUseWeapon", callback)?;
            Ok(true)
        })?,
    )?;
    methods.set("register", lua.create_function(register)?)?;

    let metatable = lua.create_table()?;
    metatable.set("__index", methods.clone())?;
    lua.named_registry_value::<LuaTable>("__class_metatables")?.set("Weapon", metatable.clone())?;

    let class_meta = lua.create_table()?;
    class_meta.set(
        "__call",
        lua.create_function(move |lua, (_, kind): (LuaValue, LuaValue)| {
            let kind = number(&kind);
            const SHIELD: i64 = 4;
            if !(1..=9).contains(&kind) || kind == SHIELD {
                return Ok(None);
            }
            let weapon = lua.create_table()?;
            weapon.raw_set("_weapon_type", kind)?;
            weapon.set_metatable(Some(metatable.clone()));
            Ok(Some(weapon))
        })?,
    )?;
    methods.set_metatable(Some(class_meta));
    lua.globals().set("Weapon", methods)
}

/// `weapon:damage(min[, max])`, of a wand.
fn damage(_: &Lua, (weapon, min, max): (LuaTable, LuaValue, Option<LuaValue>)) -> LuaResult<bool> {
    weapon.raw_set("_min_damage", number(&min))?;
    weapon.raw_set("_max_damage", number(max.as_ref().unwrap_or(&min)))?;
    Ok(true)
}

/// Element given by name or by `COMBAT_*`.
fn element_of(value: &LuaValue) -> Option<CombatType> {
    match number(value) {
        0 => element(&text(value)),
        id => u8::try_from(id).ok().and_then(CombatType::from_u8),
    }
}

fn set_element(_: &Lua, (weapon, value): (LuaTable, LuaValue)) -> LuaResult<bool> {
    if let Some(element) = element_of(&value) {
        weapon.raw_set("_element", element as u8)?;
    }
    Ok(true)
}

/// `weapon:extraElement(attack, element)`.
fn extra_element(
    _: &Lua,
    (weapon, attack, value): (LuaTable, LuaValue, LuaValue),
) -> LuaResult<bool> {
    if let Some(element) = element_of(&value) {
        weapon.raw_set("_extra_attack", number(&attack))?;
        weapon.raw_set("_extra_element", element as u8)?;
    }
    Ok(true)
}

fn action(_: &Lua, (weapon, name): (LuaTable, LuaValue)) -> LuaResult<bool> {
    let name = text(&name);
    if WeaponAction::by_name(&name) == WeaponAction::None {
        tracing::error!("Weapon:action: no valid action {name}");
    }
    weapon.raw_set("_action", name)?;
    Ok(true)
}

fn set_ammo_type(_: &Lua, (weapon, name): (LuaTable, LuaValue)) -> LuaResult<Option<bool>> {
    let name = text(&name);
    let kind = matches!(name.as_str(), "arrow" | "bolt").then(|| ammo_type(&name)).flatten();
    let Some(kind) = kind else {
        tracing::warn!("Weapon:ammoType: type {name} does not exist");
        return Ok(None);
    };
    weapon.raw_set("_ammo_type", kind)?;
    Ok(Some(true))
}

/// `weapon:vocation(name[, showInDescription = false[, last = false]])`.
fn vocation(
    lua: &Lua,
    (weapon, name, shown, last): (LuaTable, LuaValue, LuaValue, LuaValue),
) -> LuaResult<bool> {
    let name = text(&name);
    if truthy(&shown) {
        let before: String = weapon.raw_get::<Option<String>>("_vocation_text")?.unwrap_or_default();
        let link = match (before.is_empty(), truthy(&last)) {
            (true, _) => "",
            (_, true) => " and ",
            (_, false) => ", ",
        };
        weapon.raw_set("_vocation_text", format!("{before}{link}{}s", name.to_lowercase()))?;
    }
    let names = match weapon.raw_get::<Option<LuaTable>>("_vocations")? {
        Some(names) => names,
        None => {
            let names = lua.create_table()?;
            weapon.raw_set("_vocations", names.clone())?;
            names
        }
    };
    names.raw_push(name)?;
    Ok(true)
}

fn register(lua: &Lua, weapon: LuaTable) -> LuaResult<bool> {
    let id = weapon.raw_get::<Option<u16>>("_id")?.unwrap_or(0);
    if id == 0 {
        tracing::error!("Weapon:register: missing weapon id");
        return Ok(false);
    }
    store_weapon(id, read_weapon(&weapon)?);
    let globals = lua.globals();
    let weapons = match globals.get::<Option<LuaTable>>(WEAPONS)? {
        Some(weapons) => weapons,
        None => {
            let weapons = lua.create_table()?;
            globals.set(WEAPONS, weapons.clone())?;
            weapons
        }
    };
    weapons.raw_set(id, weapon)?;
    Ok(true)
}

fn read_weapon(weapon: &LuaTable) -> LuaResult<ScriptedWeapon> {
    let given = |field: &str| weapon.raw_get::<Option<i64>>(field);
    let amount = |field: &str| {
        given(field).map(|value| value.map_or(0, |value| u32::try_from(value).unwrap_or(0)))
    };
    let small = |field: &str| given(field).map(|value| value.map(|value| value.clamp(0, 255) as u8));
    let flag = |field: &str| weapon.raw_get::<Option<bool>>(field).map(Option::unwrap_or_default);
    let text = |field: &str| weapon.raw_get::<Option<String>>(field).map(Option::unwrap_or_default);
    let vocations = match weapon.raw_get::<Option<LuaTable>>("_vocations")? {
        Some(names) => names.sequence_values::<String>().collect::<LuaResult<_>>()?,
        None => Vec::new(),
    };
    let weapon_type = small("_weapon_type")?.unwrap_or_default();
    Ok(ScriptedWeapon {
        weapon_type,
        attack: given("_attack")?.map(|value| value as i32),
        shoot_range: small("_range")?,
        shoot_type: small("_shoot_type")?,
        hit_chance: given("_hit_chance")?.map(|value| value.clamp(-100, 100) as i8),
        max_hit_chance: small("_max_hit_chance")?,
        script: ItemScript {
            is_weapon: true,
            weapon_type: Some(weapon_type),
            level: amount("_level")?,
            magic_level: amount("_magic_level")?,
            vocations,
            vocation_text: text("_vocation_text")?,
            unproperly: flag("_unproperly")?,
            premium: flag("_premium")?,
            mana: amount("_mana")?,
            mana_percent: amount("_mana_percent")?,
            health: amount("_health")?,
            health_percent: amount("_health_percent")?,
            soul: amount("_soul")?,
            break_chance: amount("_break_chance")?.min(100) as u8,
            action: WeaponAction::by_name(&text("_action")?),
            from_damage: amount("_min_damage")? as i32,
            to_damage: amount("_max_damage")? as i32,
            wand_element: small("_element")?.and_then(CombatType::from_u8),
            ..ItemScript::default()
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::items::item_script::scripted_weapon;

    fn run(script: &str) {
        let lua = Lua::new();
        let classes = lua.create_table().expect("class registry");
        lua.set_named_registry_value("__class_metatables", classes).expect("class registry");
        register_weapon(&lua).expect("register_weapon");
        lua.load(script).exec().expect("script");
    }

    #[test]
    fn weapon_script_replaces_the_item_type() {
        run(r#"
            assert(Weapon(4) == nil and Weapon() == nil)
            local bow = Weapon(7)
            function bow.onUseWeapon(player, variant) return true end
            assert(bow:id(60500) == true)
            bow:level(150)
            bow:attack(37)
            bow:shootType(57)
            bow:maxHitChance(90)
            bow:action("removecount")
            bow:vocation("Paladin", true)
            bow:vocation("Royal Paladin", true, true)
            assert(bow:register() == true)
            assert(__weapons[60500].onUseWeapon())
        "#);
        let weapon = scripted_weapon(60_500).expect("registrada");
        assert_eq!((weapon.weapon_type, weapon.attack), (7, Some(37)));
        assert_eq!((weapon.shoot_type, weapon.shoot_range), (Some(57), None));
        assert_eq!(weapon.script.action, WeaponAction::RemoveCount);
        assert_eq!(weapon.script.vocation_text, "paladins and royal paladins");
        assert!(!weapon.script.accepts_vocation("Knight"));
    }

    #[test]
    fn wand_takes_its_element_by_name_or_number() {
        run(r#"
            local wand = Weapon(6)
            wand:id(60501)
            wand:damage(13, 25)
            wand:mana(2)
            wand:element("energy")
            assert(wand:register())
        "#);
        let wand = scripted_weapon(60_501).expect("registrada");
        assert_eq!((wand.script.from_damage, wand.script.to_damage), (13, 25));
        assert_eq!(wand.script.wand_element, Some(CombatType::EnergyDamage));
        assert_eq!(element_of(&LuaValue::Integer(CombatType::IceDamage as _)), Some(CombatType::IceDamage));
    }
}
