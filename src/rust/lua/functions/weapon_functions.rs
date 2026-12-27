//! Lua bindings for Weapon class.
//!
//! Maps to C++ `src/lua/functions/items/weapon_functions.cpp`.
//! Weapon scripts define weapon properties and register them for use in combat.

use mlua::prelude::*;

pub fn register_weapon(lua: &Lua) -> LuaResult<()> {
    let mt = lua.create_table()?;

    // Property setters — all store values in the table and return self for chaining
    macro_rules! prop_setter {
        ($mt:expr, $lua:expr, $name:expr, $field:expr) => {
            $mt.set(
                $name,
                $lua.create_function(|_, (this, v): (LuaTable, LuaValue)| {
                    this.set($field, v)?;
                    Ok(this)
                })?,
            )?;
        };
    }

    prop_setter!(mt, lua, "id", "_id");
    prop_setter!(mt, lua, "level", "_level");
    prop_setter!(mt, lua, "magicLevel", "_magicLevel");
    prop_setter!(mt, lua, "mana", "_mana");
    prop_setter!(mt, lua, "soul", "_soul");
    prop_setter!(mt, lua, "premium", "_premium");
    prop_setter!(mt, lua, "unproperly", "_unproperly");
    prop_setter!(mt, lua, "wieldUnproperly", "_wieldUnproperly");
    prop_setter!(mt, lua, "element", "_element");
    prop_setter!(mt, lua, "breakChance", "_breakChance");
    prop_setter!(mt, lua, "action", "_action");
    prop_setter!(mt, lua, "range", "_range");
    prop_setter!(mt, lua, "attack", "_attack");
    prop_setter!(mt, lua, "defense", "_defense");
    prop_setter!(mt, lua, "charges", "_charges");
    prop_setter!(mt, lua, "hitChance", "_hitChance");
    prop_setter!(mt, lua, "maxHitChance", "_maxHitChance");
    prop_setter!(mt, lua, "shootType", "_shootType");
    prop_setter!(mt, lua, "ammoType", "_ammoType");

    // damage(min, max) — two separate values
    mt.set(
        "damage",
        lua.create_function(|_, (this, min, max): (LuaTable, LuaValue, LuaValue)| {
            this.set("_damageMin", min)?;
            this.set("_damageMax", max)?;
            Ok(this)
        })?,
    )?;

    // wandDamage(min, max)
    mt.set(
        "wandDamage",
        lua.create_function(|_, (this, min, max): (LuaTable, LuaValue, LuaValue)| {
            this.set("_wandDamageMin", min)?;
            this.set("_wandDamageMax", max)?;
            Ok(this)
        })?,
    )?;

    // vocation — can be called multiple times, accumulate
    mt.set(
        "vocation",
        lua.create_function(|lua, (this, name): (LuaTable, String)| {
            let vocs: LuaTable = this
                .get::<LuaTable>("_vocations")
                .unwrap_or_else(|_| lua.create_table().unwrap());
            let len = vocs.len().unwrap_or(0);
            vocs.set(len + 1, name)?;
            this.set("_vocations", vocs)?;
            Ok(this)
        })?,
    )?;

    // onUseWeapon callback
    mt.set(
        "onUseWeapon",
        lua.create_function(|_, (this, func): (LuaTable, LuaValue)| {
            this.set("_onUseWeapon", func)?;
            Ok(this)
        })?,
    )?;

    // register — save weapon to global __weapons registry
    mt.set(
        "register",
        lua.create_function(|lua, this: LuaTable| {
            let item_id = this.get::<u16>("_id").unwrap_or(0);
            if item_id == 0 {
                return Ok(true);
            }

            // Store in global __weapons[item_id] = weapon_table
            let weapons: LuaTable = match lua.globals().get::<LuaTable>("__weapons") {
                Ok(t) => t,
                Err(_) => {
                    let t = lua.create_table()?;
                    lua.globals().set("__weapons", t.clone())?;
                    t
                }
            };
            weapons.set(item_id, this)?;
            Ok(true)
        })?,
    )?;
    mt.set("__index", mt.clone())?;

    let registry: LuaTable = lua.named_registry_value("__class_metatables")?;
    registry.set("Weapon", mt.clone())?;

    let weapon_table = lua.create_table()?;
    let weapon_meta = lua.create_table()?;
    weapon_meta.set(
        "__call",
        lua.create_function(|lua, _args: mlua::Variadic<LuaValue>| {
            let inst = lua.create_table()?;
            let reg: LuaTable = lua.named_registry_value("__class_metatables")?;
            let mt: LuaTable = reg.get("Weapon")?;
            inst.set_metatable(Some(mt));
            Ok(inst)
        })?,
    )?;
    weapon_table.set_metatable(Some(weapon_meta));
    lua.globals().set("Weapon", weapon_table)?;

    Ok(())
}
