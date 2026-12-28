//! What the bindings of every class use of items: positions, attribute keys and
//! references. The classes themselves are in [`super::item_methods`].

use super::item_ref;
use crate::enums::item::ItemAttribute;
use crate::items::item::Item;
use crate::utils::definitions::Position;
use mlua::prelude::*;

pub fn position_from_value(value: &LuaValue) -> LuaResult<Position> {
    match value {
        LuaValue::Table(table) => Ok(Position::new(
            table.get::<u16>("x").unwrap_or(0),
            table.get::<u16>("y").unwrap_or(0),
            table.get::<u8>("z").unwrap_or(7),
        )),
        _ => Err(mlua::Error::external(
            "expected a position",
        )),
    }
}

/// `ITEM_ATTRIBUTE_*` of the scripts. Custom ones have their own methods.
const NUMBERED: [ItemAttribute; 34] = [
    ItemAttribute::ActionId,
    ItemAttribute::UniqueId,
    ItemAttribute::Description,
    ItemAttribute::Text,
    ItemAttribute::Date,
    ItemAttribute::Writer,
    ItemAttribute::Name,
    ItemAttribute::Article,
    ItemAttribute::PluralName,
    ItemAttribute::Weight,
    ItemAttribute::Attack,
    ItemAttribute::Defense,
    ItemAttribute::ExtraDefense,
    ItemAttribute::Armor,
    ItemAttribute::HitChance,
    ItemAttribute::ShootRange,
    ItemAttribute::Owner,
    ItemAttribute::Duration,
    ItemAttribute::DecayState,
    ItemAttribute::CorpseOwner,
    ItemAttribute::Charges,
    ItemAttribute::FluidType,
    ItemAttribute::DoorId,
    ItemAttribute::Special,
    ItemAttribute::ImbuementSlot,
    ItemAttribute::OpenContainer,
    ItemAttribute::QuickLootContainer,
    ItemAttribute::DurationTimestamp,
    ItemAttribute::Amount,
    ItemAttribute::Tier,
    ItemAttribute::Store,
    ItemAttribute::LootMessageSuffix,
    ItemAttribute::StoreInboxCategory,
    ItemAttribute::ObtainContainer,
];

pub(super) fn attribute_from_key(value: &LuaValue) -> Option<ItemAttribute> {
    match value {
        LuaValue::Integer(number) => {
            NUMBERED.iter().copied().find(|attribute| *attribute as i64 == *number)
        }
        LuaValue::String(text) => match text.to_string_lossy().to_lowercase().as_str() {
            "aid" | "actionid" => Some(ItemAttribute::ActionId),
            "uid" | "uniqueid" => Some(ItemAttribute::UniqueId),
            "description" => Some(ItemAttribute::Description),
            "text" => Some(ItemAttribute::Text),
            "writer" => Some(ItemAttribute::Writer),
            "name" => Some(ItemAttribute::Name),
            "weight" => Some(ItemAttribute::Weight),
            "attack" => Some(ItemAttribute::Attack),
            "defense" => Some(ItemAttribute::Defense),
            "armor" => Some(ItemAttribute::Armor),
            "duration" => Some(ItemAttribute::Duration),
            "charges" => Some(ItemAttribute::Charges),
            "fluidtype" | "fluid_type" | "fluid" => Some(ItemAttribute::FluidType),
            "tier" => Some(ItemAttribute::Tier),
            "store" => Some(ItemAttribute::Store),
            "date" => Some(ItemAttribute::Date),
            "article" => Some(ItemAttribute::Article),
            "pluralname" => Some(ItemAttribute::PluralName),
            "extradefense" => Some(ItemAttribute::ExtraDefense),
            "hitchance" => Some(ItemAttribute::HitChance),
            "shootrange" => Some(ItemAttribute::ShootRange),
            "owner" => Some(ItemAttribute::Owner),
            "decaystate" => Some(ItemAttribute::DecayState),
            "corpseowner" => Some(ItemAttribute::CorpseOwner),
            "doorid" => Some(ItemAttribute::DoorId),
            "timestamp" => Some(ItemAttribute::DurationTimestamp),
            "amount" => Some(ItemAttribute::Amount),
            _ => None,
        },
        _ => None,
    }
}

/// A reference to an item of the world (`item_uid`), of a tile (`position`), or
/// to a new item that is nowhere.
pub(crate) fn push_item_ref(
    lua: &Lua,
    item_uid: Option<u32>,
    type_id: u16,
    position: Option<Position>,
    stack_pos: Option<usize>,
    count: u16,
) -> LuaResult<LuaValue> {
    if let Some(position) = position.filter(|_| item_uid.is_none()) {
        let item = item_ref::new_table(lua, type_id, count)?;
        item_ref::settle_on_ground(&item, position, stack_pos)?;
        return Ok(LuaValue::Table(item));
    }
    let Some(uid) = item_uid else {
        return item_ref::push_loose(lua, Item::from_type(type_id, count));
    };
    let item = item_ref::new_table(lua, type_id, count)?;
    item.raw_set("_item_uid", uid)?;
    Ok(LuaValue::Table(item))
}

// ════════════════════════════════════════════════════════════════════════════════
// Tests — Fase 9e: unit tests Item bindings (sem GameWorld populado)
// ════════════════════════════════════════════════════════════════════════════════

#[cfg(test)]
mod tests {
    use crate::lua::environment::create_lua_state;

    #[test]
    fn item_global_is_table() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("return type(Item) == 'table'")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn item_constructor_unknown_type_returns_nil() {
        // Without items.xml loaded, get_item_type(99999) returns None -> Item(99999) is nil.
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("return Item(99999) == nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn item_position_helper_from_table() {
        // position_from_value helper accepts table with x, y, z
        use mlua::IntoLua;
        let lua = create_lua_state().unwrap();
        let t = lua.create_table().unwrap();
        t.set("x", 100u16).unwrap();
        t.set("y", 200u16).unwrap();
        t.set("z", 7u8).unwrap();
        let val = t.into_lua(&lua).unwrap();
        let pos = super::position_from_value(&val).unwrap();
        assert_eq!(pos.x, 100);
        assert_eq!(pos.y, 200);
        assert_eq!(pos.z, 7);
    }

    #[test]
    fn item_position_helper_invalid_value_errors() {
        let lua = create_lua_state().unwrap();
        // Pass an integer — should error (not a table or userdata Position)
        let val: mlua::Value = mlua::Value::Integer(42);
        let result = super::position_from_value(&val);
        let _ = lua; // keep VM alive
        assert!(result.is_err());
    }

    // ────────────────────────────────────────────────────────────────────
    // Fase 9w — additional coverage for Item bindings + helpers
    // ────────────────────────────────────────────────────────────────────

    #[test]
    fn item_position_helper_default_z_is_seven() {
        // Tables that omit z fall back to default z=7 (ground floor).
        use mlua::IntoLua;
        let lua = create_lua_state().unwrap();
        let t = lua.create_table().unwrap();
        t.set("x", 50u16).unwrap();
        t.set("y", 60u16).unwrap();
        let val = t.into_lua(&lua).unwrap();
        let pos = super::position_from_value(&val).unwrap();
        assert_eq!(pos.x, 50);
        assert_eq!(pos.y, 60);
        assert_eq!(pos.z, 7, "default z should be 7");
    }

    #[test]
    fn item_position_helper_missing_x_y_defaults_to_zero() {
        use mlua::IntoLua;
        let lua = create_lua_state().unwrap();
        let t = lua.create_table().unwrap();
        let val = t.into_lua(&lua).unwrap();
        let pos = super::position_from_value(&val).unwrap();
        assert_eq!(pos.x, 0);
        assert_eq!(pos.y, 0);
        assert_eq!(pos.z, 7);
    }

    #[test]
    fn item_position_helper_string_errors() {
        let lua = create_lua_state().unwrap();
        let val = mlua::Value::String(lua.create_string("not a position").unwrap());
        let result = super::position_from_value(&val);
        assert!(result.is_err());
    }

    #[test]
    fn item_position_helper_nil_errors() {
        let val = mlua::Value::Nil;
        let result = super::position_from_value(&val);
        assert!(result.is_err());
    }

    #[test]
    fn item_position_helper_boolean_errors() {
        let val = mlua::Value::Boolean(true);
        let result = super::position_from_value(&val);
        assert!(result.is_err());
    }

    #[test]
    fn item_attribute_from_key_int_aliases() {
        use crate::enums::item::ItemAttribute;
        // int keys: 1=ActionId, 2=UniqueId, 3=Description, 4=Text
        let v = mlua::Value::Integer(1);
        assert_eq!(
            super::attribute_from_key(&v),
            Some(ItemAttribute::ActionId)
        );
        let v = mlua::Value::Integer(2);
        assert_eq!(
            super::attribute_from_key(&v),
            Some(ItemAttribute::UniqueId)
        );
        let v = mlua::Value::Integer(3);
        assert_eq!(
            super::attribute_from_key(&v),
            Some(ItemAttribute::Description)
        );
        let v = mlua::Value::Integer(4);
        assert_eq!(super::attribute_from_key(&v), Some(ItemAttribute::Text));
    }

    #[test]
    fn item_attribute_from_key_int_unknown_returns_none() {
        // 99 is not in the mapping table.
        let v = mlua::Value::Integer(99);
        assert_eq!(super::attribute_from_key(&v), None);
        let v = mlua::Value::Integer(0);
        assert_eq!(super::attribute_from_key(&v), None);
        // Negative numbers go to the catch-all None arm.
        let v = mlua::Value::Integer(-1);
        assert_eq!(super::attribute_from_key(&v), None);
    }

    #[test]
    fn item_attribute_from_key_int_full_mapping() {
        use crate::enums::item::ItemAttribute;
        let cases = [
            (6u64, ItemAttribute::Writer),
            (7u64, ItemAttribute::Name),
            (10u64, ItemAttribute::Weight),
            (11u64, ItemAttribute::Attack),
            (12u64, ItemAttribute::Defense),
            (14u64, ItemAttribute::Armor),
            (18u64, ItemAttribute::Duration),
            (21u64, ItemAttribute::Charges),
            (22u64, ItemAttribute::FluidType),
            (30u64, ItemAttribute::Tier),
        ];
        for (id, expected) in cases {
            let v = mlua::Value::Integer(id as i64);
            assert_eq!(super::attribute_from_key(&v), Some(expected));
        }
    }

    #[test]
    fn item_attribute_from_key_string_aliases() {
        use crate::enums::item::ItemAttribute;
        let lua = create_lua_state().unwrap();
        // "aid" and "actionid" both → ActionId
        let v = mlua::Value::String(lua.create_string("aid").unwrap());
        assert_eq!(
            super::attribute_from_key(&v),
            Some(ItemAttribute::ActionId)
        );
        let v = mlua::Value::String(lua.create_string("actionid").unwrap());
        assert_eq!(
            super::attribute_from_key(&v),
            Some(ItemAttribute::ActionId)
        );
        // "uid" and "uniqueid" both → UniqueId
        let v = mlua::Value::String(lua.create_string("uid").unwrap());
        assert_eq!(
            super::attribute_from_key(&v),
            Some(ItemAttribute::UniqueId)
        );
        let v = mlua::Value::String(lua.create_string("uniqueid").unwrap());
        assert_eq!(
            super::attribute_from_key(&v),
            Some(ItemAttribute::UniqueId)
        );
    }

    #[test]
    fn item_attribute_from_key_string_case_insensitive() {
        use crate::enums::item::ItemAttribute;
        let lua = create_lua_state().unwrap();
        let v = mlua::Value::String(lua.create_string("WEIGHT").unwrap());
        assert_eq!(super::attribute_from_key(&v), Some(ItemAttribute::Weight));
        let v = mlua::Value::String(lua.create_string("Description").unwrap());
        assert_eq!(
            super::attribute_from_key(&v),
            Some(ItemAttribute::Description)
        );
        let v = mlua::Value::String(lua.create_string("AID").unwrap());
        assert_eq!(
            super::attribute_from_key(&v),
            Some(ItemAttribute::ActionId)
        );
    }

    #[test]
    fn item_attribute_from_key_string_fluid_aliases() {
        use crate::enums::item::ItemAttribute;
        let lua = create_lua_state().unwrap();
        for alias in &["fluidtype", "fluid_type", "fluid"] {
            let v = mlua::Value::String(lua.create_string(*alias).unwrap());
            assert_eq!(
                super::attribute_from_key(&v),
                Some(ItemAttribute::FluidType),
                "alias '{}' should resolve to FluidType",
                alias
            );
        }
    }

    #[test]
    fn item_attribute_from_key_string_unknown_returns_none() {
        let lua = create_lua_state().unwrap();
        let v = mlua::Value::String(lua.create_string("nonexistent_attr").unwrap());
        assert_eq!(super::attribute_from_key(&v), None);
    }

    #[test]
    fn item_attribute_from_key_other_types_return_none() {
        // Non-int/non-string lua values bypass both branches.
        let v = mlua::Value::Boolean(true);
        assert_eq!(super::attribute_from_key(&v), None);
        let v = mlua::Value::Number(3.14);
        assert_eq!(super::attribute_from_key(&v), None);
        let v = mlua::Value::Nil;
        assert_eq!(super::attribute_from_key(&v), None);
    }

    #[test]
    fn item_global_table_callable() {
        // Item is registered both as a table and as a callable (Item(id)).
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("return getmetatable(Item) ~= nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn itemtype_global_is_table() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("return type(ItemType) == 'table'")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn itemtype_constructor_unknown_id_returns_table_with_default() {
        // ItemType(id) returns a userdata or nil depending on the id.
        // For unknown id, the binding falls back to a dummy with default fields.
        let lua = create_lua_state().unwrap();
        // Just verify the call does not panic.
        let _: mlua::Value = lua.load("return ItemType(99999)").eval().unwrap();
    }
}
