//! Lua bindings for Imbuement class.
//!
//! Maps to C++ `src/lua/functions/items/imbuement_functions.cpp`.

use mlua::prelude::*;

use super::item_methods::unsigned;
use crate::game::imbuement_system::{Imbuement, ImbuementEffect, ImbuementRegistry, IMBUEMENTS};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LuaImbuement(u32);

/// `None` when there is no such imbuement.
fn read<T>(id: u32, get: impl FnOnce(&ImbuementRegistry, &Imbuement) -> T) -> Option<T> {
    let registry = IMBUEMENTS.get()?;
    registry.get(id).map(|imbuement| get(registry, imbuement))
}

/// `(combat type, damage)` of what converts damage to an element.
fn element(imbuement: &Imbuement) -> (u32, i32) {
    match imbuement.effect {
        ImbuementEffect::ElementalDamage { combat_type, amount } => (combat_type as u32, amount.min(100)),
        _ => (0, 0),
    }
}

impl mlua::UserData for LuaImbuement {
    fn add_methods<M: LuaUserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_method(LuaMetaMethod::Eq, |_, this, other: LuaAnyUserData| {
            Ok(other.borrow::<Self>().is_ok_and(|other| *this == *other))
        });
        methods.add_method("getName", |_, this, ()| Ok(read(this.0, |_, it| it.name.clone())));
        methods.add_method("getId", |_, this, ()| Ok(this.0));
        // Indexed by the item id.
        methods.add_method("getItems", |lua, this, ()| {
            let items = lua.create_table()?;
            for (id, count) in read(this.0, |_, it| it.required_items.clone()).unwrap_or_default() {
                items.set(id, lua.create_table_from([("itemid", id), ("count", count)])?)?;
            }
            Ok(items)
        });
        methods.add_method("getBase", |lua, this, ()| {
            let base = read(this.0, |registry, it| {
                registry.bases.iter().find(|base| base.id == it.tier as u16).cloned()
            });
            let Some(base) = base.flatten() else { return Ok(None) };
            let table = lua.create_table()?;
            table.set("id", base.id)?;
            table.set("name", base.name)?;
            table.set("price", base.price)?;
            table.set("removeCost", base.remove_cost)?;
            table.set("duration", base.duration)?;
            Ok(Some(table))
        });
        methods.add_method("getCategory", |lua, this, ()| {
            let category = read(this.0, |registry, it| {
                Some((it.category_id, registry.category_names.get(&it.category_id)?.clone()))
            });
            let Some((id, name)) = category.flatten() else { return Ok(None) };
            let table = lua.create_table()?;
            table.set("id", id)?;
            table.set("name", name)?;
            Ok(Some(table))
        });
        methods.add_method("isPremium", |_, this, ()| Ok(read(this.0, |_, it| it.premium)));
        methods.add_method("getElementDamage", |_, this, ()| Ok(read(this.0, |_, it| element(it).1)));
        methods.add_method("getCombatType", |_, this, ()| Ok(read(this.0, |_, it| element(it).0)));
    }
}

pub fn register_imbuement(lua: &Lua) -> LuaResult<()> {
    let meta = lua.create_table()?;
    // Imbuement(id)
    meta.set(
        "__call",
        lua.create_function(|_, (_, id): (LuaValue, LuaValue)| {
            let id = unsigned(&id, 0xFFFF) as u32;
            Ok(read(id, |_, _| LuaImbuement(id)))
        })?,
    )?;
    let class = lua.create_table()?;
    class.set_metatable(Some(meta));
    lua.globals().set("Imbuement", class)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_imbuement_tells_what_its_file_says() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/XML/imbuements.xml");
        crate::io::load_imbuements_xml(&path).unwrap();
        let lua = Lua::new();
        register_imbuement(&lua).unwrap();
        lua.load(
            r#"
            local reap = Imbuement(5)
            assert(reap:getName() == "Reap" and reap:getId() == 5 and reap == Imbuement(5))
            assert(reap:getItems()[9647].count == 20 and reap:getItems()[11484].itemid == 11484)
            local base = reap:getBase()
            assert(base.id == 2 and base.name == "Intricate" and base.price == 60000)
            assert(base.removeCost == 15000 and base.duration == 72000)
            assert(reap:getCategory().id == 0 and reap:getCategory().name == "Elemental Damage")
            assert(reap:isPremium() and not Imbuement(1):isPremium())
            assert(reap:getElementDamage() == 25 and Imbuement(1):getElementDamage() == 0)
            assert(Imbuement(0) == nil and Imbuement(9999) == nil)
            "#,
        )
        .exec()
        .unwrap_or_else(|error| panic!("{error}"));
    }
}
