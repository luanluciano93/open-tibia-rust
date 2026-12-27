//! Lua bindings for Container class.
//!
//! Maps to C++ `src/lua/functions/items/container_functions.cpp`.

use crate::items::container::Container;
use crate::items::item::Item;
use crate::items::item_type::get_item_type;
use crate::lua::event_dispatch::make_item_ref_pub;
use mlua::prelude::*;

pub fn register_container(lua: &Lua) -> LuaResult<()> {
    lua.register_userdata_type::<Container>(|reg| {
        reg.add_method("getId", |_, c, ()| Ok(c.item_id));
        reg.add_method("getSize", |_, c, ()| Ok(c.size()));
        reg.add_method("getMaxSize", |_, c, ()| Ok(c.max_size));
        reg.add_method("isEmpty", |_, c, ()| Ok(c.is_empty()));
        reg.add_method("isFull", |_, c, ()| Ok(c.is_full()));

        // ── getCapacity / getMaxCapacity ─────────────────────────────────
        // C++ Container::capacity() — returns max_size (slot count limit).
        reg.add_method("getCapacity", |_, c, ()| Ok(c.max_size as u32));
        reg.add_method("getMaxCapacity", |_, c, ()| Ok(c.max_size as u32));

        // ── getEmptySlots(deep=false) ────────────────────────────────────
        // C++ Container::getFreeSlots(deep). Sums (max_size - items.len())
        // recursively when `deep` is true (Tibia "Bag of Holding" semantic).
        reg.add_method("getEmptySlots", |_, c, deep: Option<bool>| {
            fn count_free(c: &Container, deep: bool) -> u32 {
                let here = (c.max_size as u32).saturating_sub(c.items.len() as u32);
                if !deep {
                    return here;
                }
                let mut total = here;
                for item in &c.items {
                    if let Some(child) = item.container.as_deref() {
                        total = total.saturating_add(count_free(child, true));
                    }
                }
                total
            }
            Ok(count_free(c, deep.unwrap_or(false)))
        });

        // ── getItem(slot) ────────────────────────────────────────────────
        // C++ Container::getItemByIndex — returns Item userdata. Old binding
        // returned u16 type_id; that breaks scripts like
        // `parcel:getItem(0):getCount()`. Now returns full Item userdata via
        // make_item_ref_pub (position is unknown for container items, so we
        // pass (0,0,0) — Lua scripts use it for getCount/getId/etc., not for
        // tile lookup).
        reg.add_method("getItem", |lua, c, index: usize| {
            match c.get_item_by_index(index) {
                Some(item) => Ok(make_item_ref_pub(lua, item.type_id, (0, 0, 0))),
                None => Ok(LuaNil),
            }
        });

        reg.add_method("getItems", |lua, c, ()| {
            let items = lua.create_table()?;
            for (i, item) in c.items.iter().enumerate() {
                items.set(i + 1, item.type_id)?;
            }
            Ok(items)
        });

        // ── hasItem(itemId, subType=-1) ─────────────────────────────────
        // C++ Container::isHoldingItemWithId. Recursive scan.
        reg.add_method(
            "hasItem",
            |_, c, (item_id, sub_type): (u16, Option<i32>)| {
                let st = sub_type.unwrap_or(-1);
                fn scan(c: &Container, id: u16, st: i32) -> bool {
                    for item in &c.items {
                        if item.type_id == id {
                            if st < 0 || item.get_sub_type() as i32 == st {
                                return true;
                            }
                        }
                        if let Some(child) = item.container.as_deref() {
                            if scan(child, id, st) {
                                return true;
                            }
                        }
                    }
                    false
                }
                Ok(scan(c, item_id, st))
            },
        );

        // ── getItemHoldingCount() ───────────────────────────────────────
        // C++ Container::getItemHoldingCount — total items recursively.
        reg.add_method("getItemHoldingCount", |_, c, ()| {
            Ok(c.get_item_holding_count())
        });

        // ── getItemCountById(itemId, subType=-1) ─────────────────────────
        // C++ Container::getItemTypeCount — recursive item count by type.
        reg.add_method(
            "getItemCountById",
            |_, c, (item_id, sub_type): (u16, Option<i32>)| {
                Ok(c.get_item_count_by_id_recursive(item_id, sub_type.unwrap_or(-1)))
            },
        );

        // ── getContentDescription(color=false) ───────────────────────────
        // C++ Container::getContentDescription. Builds "an X, a Y" listing
        // of the immediate children. Color flag is honored by adding tag
        // markers around item names (matches C++ when color is true).
        reg.add_method(
            "getContentDescription",
            |_, c, color: Option<bool>| {
                let color = color.unwrap_or(false);
                if c.items.is_empty() {
                    return Ok("nothing".to_string());
                }
                let mut parts = Vec::with_capacity(c.items.len());
                for item in &c.items {
                    let name = item
                        .get_attribute_string(crate::enums::item::ItemAttribute::Name)
                        .map(ToOwned::to_owned)
                        .or_else(|| {
                            get_item_type(item.type_id).map(|it| it.name.clone())
                        })
                        .unwrap_or_default();
                    let count = item.count.max(1) as u32;
                    let entry = if count > 1 {
                        format!("{} {}", count, name)
                    } else if !name.is_empty() {
                        let starts_vowel = name
                            .chars()
                            .next()
                            .map(|c| "aeiouAEIOU".contains(c))
                            .unwrap_or(false);
                        format!("{} {}", if starts_vowel { "an" } else { "a" }, name)
                    } else {
                        String::new()
                    };
                    if color {
                        parts.push(format!("{{{}}}", entry));
                    } else {
                        parts.push(entry);
                    }
                }
                Ok(parts.join(", "))
            },
        );

        // ── getCorpseOwner() ─────────────────────────────────────────────
        // C++ Container inherits from Item; corpses set the CorpseOwner
        // attribute on the underlying Item. Exposed here so scripts can
        // call it on Container instances directly (rare path; most go
        // through Item:getCorpseOwner which is implemented in
        // item_functions.rs).
        //
        // Note: Container struct itself does not store the owner. The
        // caller is expected to use Item:getCorpseOwner on the corpse Item
        // ref. This binding is provided for API compatibility only and
        // returns 0 — scripts that need the real owner should use the
        // Item path.
        reg.add_method("getCorpseOwner", |_, _c, ()| Ok(0u32));

        // ── addItem(itemId, count=1) ─────────────────────────────────────
        // C++ Container::addItem — inserts a new item into the container.
        // Returns the inserted Item userdata on success, nil on failure.
        // Item is constructed via Item::from_type so stack/charges/fluid
        // semantics are honored.
        reg.add_method_mut(
            "addItem",
            |lua, c, (item_id, count): (u16, Option<u16>)| {
                let count = count.unwrap_or(1).max(1);
                let new_item = Item::from_type(item_id, count);
                match c.add_item(new_item) {
                    Ok(_) => Ok(make_item_ref_pub(lua, item_id, (0, 0, 0))),
                    Err(_) => Ok(LuaNil),
                }
            },
        );

        // ── addItemEx(item) ──────────────────────────────────────────────
        // C++ Container::addItemEx — inserts an existing Item by reference.
        // The Lua caller passes a Lua Item table (from Game.createItem) or
        // an Item userdata. We currently only support the Item userdata
        // form (mlua-native); the table form requires resolving _item_uid
        // to the world map which is not always available here.
        reg.add_method_mut(
            "addItemEx",
            |_, c, item: LuaUserDataRef<Item>| {
                let cloned: Item = (*item).clone();
                Ok(c.add_item(cloned).is_ok())
            },
        );

        // ── registerReward() ─────────────────────────────────────────────
        // C++ Container::setAttribute(ITEM_ATTRIBUTE_DATE, OS_TIME) and
        // marking as reward container. Container struct itself does not
        // carry that attribute; callers (reward_chest.lua) work on the
        // corpse Item ref. This binding is a no-op-ok for API parity —
        // returns true so scripts proceed without warning.
        reg.add_method_mut("registerReward", |_, _c, ()| Ok(true));
    })?;

    // Metatables para rawgetmetatable
    let registry: LuaTable = lua.named_registry_value("__class_metatables")?;
    let class_mt = lua.create_table()?;
    class_mt.set("__index", class_mt.clone())?;
    registry.set("Container", class_mt)?;

    // Container() constructor + static methods
    let container_meta = lua.create_table()?;
    container_meta.set(
        "__call",
        lua.create_function(|lua, (_self, id): (LuaValue, LuaValue)| {
            // Container(cid) — lookup open container by cid
            let cid = match id {
                LuaValue::Integer(i) => Some(i as u8),
                LuaValue::Number(n) => Some(n as u8),
                _ => None,
            };
            if let Some(cid) = cid {
                // Return a container-like table with basic methods
                let t = lua.create_table()?;
                t.set("_cid", cid)?;
                t.set("_type", "Container")?;
                let c = cid;
                t.set("getId", lua.create_function(move |_, _: ()| Ok(c))?)?;
                return Ok(LuaValue::Table(t));
            }
            Ok(LuaNil)
        })?,
    )?;
    container_meta.set(
        "__index",
        lua.create_function(|lua, (_self, key): (LuaValue, String)| match key.as_str() {
            _ => Ok(lua
                .create_function(|_, _args: mlua::Variadic<LuaValue>| Ok(LuaNil))?
                .into_lua(lua)?),
        })?,
    )?;
    let container_table = lua.create_table()?;
    container_table.set("getById", lua.create_function(|_, _id: u32| Ok(LuaNil))?)?;
    container_table.set(
        "getByName",
        lua.create_function(|_, _name: String| Ok(LuaNil))?,
    )?;
    container_table.set_metatable(Some(container_meta));
    lua.globals().set("Container", container_table)?;

    Ok(())
}

// ════════════════════════════════════════════════════════════════════════════════
// Tests — Fase 9h: unit tests Container bindings (mlua VM isolada)
// ════════════════════════════════════════════════════════════════════════════════

#[cfg(test)]
mod tests {
    use super::*;
    use crate::items::container::Container;
    use crate::items::item::Item;
    use mlua::Lua;

    /// Cria uma VM Lua isolada com `__class_metatables` registry +
    /// `register_container` aplicado. Usada por todos os testes.
    fn setup_lua() -> Lua {
        let lua = Lua::new();
        let class_mt: LuaTable = lua.create_table().unwrap();
        lua.set_named_registry_value("__class_metatables", class_mt)
            .unwrap();
        register_container(&lua).expect("register_container");
        lua
    }

    // ── Container global registration ───────────────────────────────────────

    #[test]
    fn container_global_is_table() {
        let lua = setup_lua();
        let v: bool = lua
            .load("return type(Container) == 'table'")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn container_global_has_call_metatable() {
        // Container() deve ser callable via __call
        let lua = setup_lua();
        let v: bool = lua
            .load("return getmetatable(Container) ~= nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn container_get_by_id_static_returns_nil() {
        let lua = setup_lua();
        let v: bool = lua
            .load("return Container.getById(1234) == nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn container_get_by_name_static_returns_nil() {
        let lua = setup_lua();
        let v: bool = lua
            .load("return Container.getByName('bag') == nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn container_get_by_id_with_zero_returns_nil() {
        let lua = setup_lua();
        let v: bool = lua
            .load("return Container.getById(0) == nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn container_get_by_name_with_empty_string_returns_nil() {
        let lua = setup_lua();
        let v: bool = lua
            .load("return Container.getByName('') == nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    // ── Container() __call constructor (cid-based fake table) ───────────────

    #[test]
    fn container_call_with_integer_returns_table() {
        let lua = setup_lua();
        let v: bool = lua
            .load("local c = Container(5); return type(c) == 'table'")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn container_call_with_integer_sets_cid_field() {
        let lua = setup_lua();
        let v: i32 = lua
            .load("local c = Container(7); return c._cid")
            .eval()
            .unwrap();
        assert_eq!(v, 7);
    }

    #[test]
    fn container_call_with_integer_sets_type_field() {
        let lua = setup_lua();
        let v: String = lua
            .load("local c = Container(3); return c._type")
            .eval()
            .unwrap();
        assert_eq!(v, "Container");
    }

    #[test]
    fn container_call_with_integer_provides_get_id() {
        let lua = setup_lua();
        let v: i32 = lua
            .load("local c = Container(9); return c.getId()")
            .eval()
            .unwrap();
        assert_eq!(v, 9);
    }

    #[test]
    fn container_call_with_number_coerces_to_u8() {
        let lua = setup_lua();
        let v: i32 = lua
            .load("local c = Container(12.0); return c._cid")
            .eval()
            .unwrap();
        assert_eq!(v, 12);
    }

    #[test]
    fn container_call_with_string_returns_nil() {
        let lua = setup_lua();
        let v: bool = lua
            .load("return Container('not_a_cid') == nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn container_call_with_nil_returns_nil() {
        let lua = setup_lua();
        let v: bool = lua
            .load("return Container(nil) == nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn container_call_with_boolean_returns_nil() {
        let lua = setup_lua();
        let v: bool = lua
            .load("return Container(true) == nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn container_call_with_table_returns_nil() {
        let lua = setup_lua();
        let v: bool = lua
            .load("return Container({}) == nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn container_call_with_zero_cid_still_returns_table() {
        // 0 is a valid u8 — the fn returns Some(0) and creates a table.
        let lua = setup_lua();
        let v: bool = lua
            .load("local c = Container(0); return c ~= nil and c._cid == 0")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn container_call_with_overflow_value_truncates_to_u8() {
        // 256 truncated to u8 == 0
        let lua = setup_lua();
        let v: i32 = lua
            .load("local c = Container(256); return c._cid")
            .eval()
            .unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn container_call_with_max_u8() {
        let lua = setup_lua();
        let v: i32 = lua
            .load("local c = Container(255); return c._cid")
            .eval()
            .unwrap();
        assert_eq!(v, 255);
    }

    // ── Container fallback via __index — qualquer chave retorna função → nil ─

    #[test]
    fn container_index_unknown_static_returns_function() {
        let lua = setup_lua();
        let v: bool = lua
            .load("return type(Container.foo) == 'function'")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn container_index_unknown_static_function_returns_nil() {
        let lua = setup_lua();
        let v: bool = lua
            .load("return Container.bar() == nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn container_index_unknown_static_function_accepts_any_args() {
        let lua = setup_lua();
        let v: bool = lua
            .load("return Container.baz(1, 'a', true, nil, {}) == nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    // ── Class metatable in __class_metatables registry ──────────────────────

    #[test]
    fn container_class_metatable_registered() {
        let lua = setup_lua();
        let registry: LuaTable = lua.named_registry_value("__class_metatables").unwrap();
        let v: bool = registry.contains_key("Container").unwrap();
        assert!(v);
    }

    #[test]
    fn container_class_metatable_is_table() {
        let lua = setup_lua();
        let registry: LuaTable = lua.named_registry_value("__class_metatables").unwrap();
        let mt: LuaValue = registry.get("Container").unwrap();
        assert!(matches!(mt, LuaValue::Table(_)));
    }

    #[test]
    fn container_class_metatable_has_self_index() {
        // __index aponta para si mesmo (classe acessa seus próprios métodos)
        let lua = setup_lua();
        let registry: LuaTable = lua.named_registry_value("__class_metatables").unwrap();
        let mt: LuaTable = registry.get("Container").unwrap();
        let idx: LuaValue = mt.get("__index").unwrap();
        assert!(matches!(idx, LuaValue::Table(_)));
    }

    // ── Container userdata: helpers para construir userdata e testar métodos

    fn push_container_userdata(lua: &Lua, c: Container) -> mlua::AnyUserData {
        // Container é registrado via `register_userdata_type::<Container>`,
        // portanto `create_any_userdata` é o método correto.
        lua.create_any_userdata(c).unwrap()
    }

    #[test]
    fn container_userdata_get_id_returns_item_id() {
        let lua = setup_lua();
        let c = Container::new(123, 8);
        let ud = push_container_userdata(&lua, c);
        lua.globals().set("c", ud).unwrap();
        let v: u32 = lua.load("return c:getId()").eval().unwrap();
        assert_eq!(v, 123);
    }

    #[test]
    fn container_userdata_get_max_size_returns_max_size() {
        let lua = setup_lua();
        let c = Container::new(0, 20);
        let ud = push_container_userdata(&lua, c);
        lua.globals().set("c", ud).unwrap();
        let v: u32 = lua.load("return c:getMaxSize()").eval().unwrap();
        assert_eq!(v, 20);
    }

    #[test]
    fn container_userdata_size_when_empty() {
        let lua = setup_lua();
        let c = Container::new(0, 8);
        let ud = push_container_userdata(&lua, c);
        lua.globals().set("c", ud).unwrap();
        let v: u32 = lua.load("return c:getSize()").eval().unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn container_userdata_is_empty_when_empty() {
        let lua = setup_lua();
        let c = Container::new(0, 8);
        let ud = push_container_userdata(&lua, c);
        lua.globals().set("c", ud).unwrap();
        let v: bool = lua.load("return c:isEmpty()").eval().unwrap();
        assert!(v);
    }

    #[test]
    fn container_userdata_is_full_false_when_empty() {
        let lua = setup_lua();
        let c = Container::new(0, 8);
        let ud = push_container_userdata(&lua, c);
        lua.globals().set("c", ud).unwrap();
        let v: bool = lua.load("return c:isFull()").eval().unwrap();
        assert!(!v);
    }

    #[test]
    fn container_userdata_get_item_out_of_range_returns_nil() {
        let lua = setup_lua();
        let c = Container::new(0, 4);
        let ud = push_container_userdata(&lua, c);
        lua.globals().set("c", ud).unwrap();
        let v: bool = lua.load("return c:getItem(99) == nil").eval().unwrap();
        assert!(v);
    }

    #[test]
    fn container_userdata_get_items_returns_empty_table() {
        let lua = setup_lua();
        let c = Container::new(0, 8);
        let ud = push_container_userdata(&lua, c);
        lua.globals().set("c", ud).unwrap();
        let v: i32 = lua.load("return #c:getItems()").eval().unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn container_userdata_with_one_item_size_one() {
        let lua = setup_lua();
        let mut c = Container::new(0, 8);
        let item = Item::from_type(2160, 1);
        let _ = c.add_item(item);
        let ud = push_container_userdata(&lua, c);
        lua.globals().set("c", ud).unwrap();
        let v: u32 = lua.load("return c:getSize()").eval().unwrap();
        assert_eq!(v, 1);
    }

    #[test]
    fn container_userdata_with_one_item_not_empty() {
        let lua = setup_lua();
        let mut c = Container::new(0, 8);
        let item = Item::from_type(2160, 1);
        let _ = c.add_item(item);
        let ud = push_container_userdata(&lua, c);
        lua.globals().set("c", ud).unwrap();
        let v: bool = lua.load("return c:isEmpty()").eval().unwrap();
        assert!(!v);
    }

    #[test]
    fn container_userdata_get_items_returns_type_ids_in_order() {
        let lua = setup_lua();
        let mut c = Container::new(0, 8);
        let _ = c.add_item(Item::from_type(2160, 1));
        let _ = c.add_item(Item::from_type(2152, 1));
        let _ = c.add_item(Item::from_type(2148, 1));
        let ud = push_container_userdata(&lua, c);
        lua.globals().set("c", ud).unwrap();
        let (a, b, c2): (u32, u32, u32) = lua
            .load(
                r#"
                local t = c:getItems()
                return t[1], t[2], t[3]
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(a, 2160);
        assert_eq!(b, 2152);
        assert_eq!(c2, 2148);
    }

    #[test]
    fn container_userdata_full_when_at_max_size() {
        let lua = setup_lua();
        let mut c = Container::new(0, 2);
        let _ = c.add_item(Item::from_type(2160, 1));
        let _ = c.add_item(Item::from_type(2152, 1));
        let ud = push_container_userdata(&lua, c);
        lua.globals().set("c", ud).unwrap();
        let v: bool = lua.load("return c:isFull()").eval().unwrap();
        assert!(v);
    }

    #[test]
    fn container_userdata_size_grows_with_added_items() {
        let lua = setup_lua();
        let mut c = Container::new(0, 8);
        let _ = c.add_item(Item::from_type(2160, 1));
        let _ = c.add_item(Item::from_type(2152, 1));
        let ud = push_container_userdata(&lua, c);
        lua.globals().set("c", ud).unwrap();
        let v: u32 = lua.load("return c:getSize()").eval().unwrap();
        assert_eq!(v, 2);
    }

    #[test]
    fn container_userdata_max_size_with_capacity_helper() {
        let lua = setup_lua();
        let c = Container::with_capacity(10);
        let ud = push_container_userdata(&lua, c);
        lua.globals().set("c", ud).unwrap();
        let v: u32 = lua.load("return c:getMaxSize()").eval().unwrap();
        assert_eq!(v, 10);
    }

    #[test]
    fn container_userdata_max_size_clamped_to_min_one() {
        // Container::new(0, 0) clampa max_size para 1
        let lua = setup_lua();
        let c = Container::new(0, 0);
        let ud = push_container_userdata(&lua, c);
        lua.globals().set("c", ud).unwrap();
        let v: u32 = lua.load("return c:getMaxSize()").eval().unwrap();
        assert_eq!(v, 1);
    }

    #[test]
    fn container_userdata_with_capacity_zero_clamped_to_one() {
        let lua = setup_lua();
        let c = Container::with_capacity(0);
        let ud = push_container_userdata(&lua, c);
        lua.globals().set("c", ud).unwrap();
        let v: u32 = lua.load("return c:getMaxSize()").eval().unwrap();
        assert_eq!(v, 1);
    }

    #[test]
    fn container_userdata_get_id_zero_for_default_item_id() {
        let lua = setup_lua();
        let c = Container::with_capacity(8);
        let ud = push_container_userdata(&lua, c);
        lua.globals().set("c", ud).unwrap();
        let v: u32 = lua.load("return c:getId()").eval().unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn container_userdata_get_item_high_index_returns_nil() {
        let lua = setup_lua();
        let mut c = Container::new(0, 8);
        let _ = c.add_item(Item::from_type(2160, 1));
        let ud = push_container_userdata(&lua, c);
        lua.globals().set("c", ud).unwrap();
        let v: bool = lua.load("return c:getItem(1000) == nil").eval().unwrap();
        assert!(v);
    }

    #[test]
    fn container_userdata_get_items_iterable_in_lua() {
        let lua = setup_lua();
        let mut c = Container::new(0, 8);
        let _ = c.add_item(Item::from_type(2160, 1));
        let _ = c.add_item(Item::from_type(2152, 1));
        let ud = push_container_userdata(&lua, c);
        lua.globals().set("c", ud).unwrap();
        let count: i32 = lua
            .load(
                r#"
                local n = 0
                for _, _ in ipairs(c:getItems()) do
                    n = n + 1
                end
                return n
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(count, 2);
    }

    // ── Multiple container userdata coexistem com identidade própria ────────

    #[test]
    fn container_userdata_two_instances_independent() {
        let lua = setup_lua();
        let c1 = Container::new(100, 5);
        let c2 = Container::new(200, 10);
        lua.globals()
            .set("a", push_container_userdata(&lua, c1))
            .unwrap();
        lua.globals()
            .set("b", push_container_userdata(&lua, c2))
            .unwrap();
        let (id_a, max_a, id_b, max_b): (u32, u32, u32, u32) = lua
            .load("return a:getId(), a:getMaxSize(), b:getId(), b:getMaxSize()")
            .eval()
            .unwrap();
        assert_eq!(id_a, 100);
        assert_eq!(max_a, 5);
        assert_eq!(id_b, 200);
        assert_eq!(max_b, 10);
    }

    // ── Container() vs Container.getById vs Container.getByName diferem ─────

    #[test]
    fn container_call_returns_table_but_static_returns_nil() {
        let lua = setup_lua();
        let (call, static_id, static_name): (bool, bool, bool) = lua
            .load(
                r#"
                local c1 = Container(1)
                local c2 = Container.getById(1)
                local c3 = Container.getByName('bag')
                return type(c1) == 'table', c2 == nil, c3 == nil
            "#,
            )
            .eval()
            .unwrap();
        assert!(call);
        assert!(static_id);
        assert!(static_name);
    }

    // ── Container fake table from __call permite reuso seguro do _cid ───────

    #[test]
    fn container_call_table_get_id_consistent_across_calls() {
        let lua = setup_lua();
        let (a, b, c): (i32, i32, i32) = lua
            .load(
                r#"
                local x = Container(42)
                return x.getId(), x.getId(), x.getId()
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(a, 42);
        assert_eq!(b, 42);
        assert_eq!(c, 42);
    }

    // ── Smoke: register_container é idempotente em VMs distintas ────────────

    #[test]
    fn register_container_can_be_called_in_multiple_isolated_vms() {
        for cid in [1u8, 7, 99, 254] {
            let lua = setup_lua();
            lua.globals().set("expected", cid).unwrap();
            let v: bool = lua
                .load("return Container(expected)._cid == expected")
                .eval()
                .unwrap();
            assert!(v, "VM with cid {} failed", cid);
        }
    }

    // ── Container userdata sob globals: registrar não polui após drop ────────

    #[test]
    fn container_userdata_works_after_global_set() {
        let lua = setup_lua();
        let c = Container::new(2854, 16);
        let ud = push_container_userdata(&lua, c);
        lua.globals().set("bag", ud).unwrap();
        let (id, max, empty): (u32, u32, bool) = lua
            .load("return bag:getId(), bag:getMaxSize(), bag:isEmpty()")
            .eval()
            .unwrap();
        assert_eq!(id, 2854);
        assert_eq!(max, 16);
        assert!(empty);
    }

    // ── Container.getById/getByName não acessam globals ─────────────────────

    #[test]
    fn container_get_by_id_static_does_not_panic_on_negative() {
        // Lua int → u32 via mlua; negativo dispara erro de coerção.
        // Garantimos que número grande positivo não panica.
        let lua = setup_lua();
        let v: bool = lua
            .load("return Container.getById(4294967295) == nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn container_get_by_name_with_long_string_returns_nil() {
        let lua = setup_lua();
        let v: bool = lua
            .load("return Container.getByName(string.rep('x', 256)) == nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    // ── New bindings (sessao audit): capacity / hasItem / counts / addItem ─

    #[test]
    fn container_userdata_get_capacity_returns_max_size() {
        let lua = setup_lua();
        let c = Container::new(0, 24);
        let ud = push_container_userdata(&lua, c);
        lua.globals().set("c", ud).unwrap();
        let v: u32 = lua.load("return c:getCapacity()").eval().unwrap();
        assert_eq!(v, 24);
    }

    #[test]
    fn container_userdata_get_max_capacity_returns_max_size() {
        let lua = setup_lua();
        let c = Container::new(0, 24);
        let ud = push_container_userdata(&lua, c);
        lua.globals().set("c", ud).unwrap();
        let v: u32 = lua.load("return c:getMaxCapacity()").eval().unwrap();
        assert_eq!(v, 24);
    }

    #[test]
    fn container_userdata_get_empty_slots_full_capacity() {
        let lua = setup_lua();
        let c = Container::new(0, 8);
        let ud = push_container_userdata(&lua, c);
        lua.globals().set("c", ud).unwrap();
        let v: u32 = lua.load("return c:getEmptySlots()").eval().unwrap();
        assert_eq!(v, 8);
    }

    #[test]
    fn container_userdata_get_empty_slots_after_add() {
        let lua = setup_lua();
        let mut c = Container::new(0, 8);
        let _ = c.add_item(Item::from_type(2160, 1));
        let ud = push_container_userdata(&lua, c);
        lua.globals().set("c", ud).unwrap();
        let v: u32 = lua.load("return c:getEmptySlots()").eval().unwrap();
        assert_eq!(v, 7);
    }

    #[test]
    fn container_userdata_has_item_finds_existing() {
        let lua = setup_lua();
        let mut c = Container::new(0, 8);
        let _ = c.add_item(Item::from_type(2160, 1));
        let ud = push_container_userdata(&lua, c);
        lua.globals().set("c", ud).unwrap();
        let v: bool = lua.load("return c:hasItem(2160)").eval().unwrap();
        assert!(v);
    }

    #[test]
    fn container_userdata_has_item_missing_returns_false() {
        let lua = setup_lua();
        let c = Container::new(0, 8);
        let ud = push_container_userdata(&lua, c);
        lua.globals().set("c", ud).unwrap();
        let v: bool = lua.load("return c:hasItem(2160)").eval().unwrap();
        assert!(!v);
    }

    #[test]
    fn container_userdata_get_item_holding_count_zero_when_empty() {
        let lua = setup_lua();
        let c = Container::new(0, 8);
        let ud = push_container_userdata(&lua, c);
        lua.globals().set("c", ud).unwrap();
        let v: u32 = lua.load("return c:getItemHoldingCount()").eval().unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn container_userdata_get_item_holding_count_counts_items() {
        let lua = setup_lua();
        let mut c = Container::new(0, 8);
        let _ = c.add_item(Item::from_type(2160, 1));
        let _ = c.add_item(Item::from_type(2152, 1));
        let ud = push_container_userdata(&lua, c);
        lua.globals().set("c", ud).unwrap();
        let v: u32 = lua.load("return c:getItemHoldingCount()").eval().unwrap();
        assert_eq!(v, 2);
    }

    #[test]
    fn container_userdata_get_item_count_by_id_zero_when_missing() {
        let lua = setup_lua();
        let c = Container::new(0, 8);
        let ud = push_container_userdata(&lua, c);
        lua.globals().set("c", ud).unwrap();
        let v: u32 = lua
            .load("return c:getItemCountById(2160)")
            .eval()
            .unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn container_userdata_get_corpse_owner_default_zero() {
        let lua = setup_lua();
        let c = Container::new(0, 8);
        let ud = push_container_userdata(&lua, c);
        lua.globals().set("c", ud).unwrap();
        let v: u32 = lua.load("return c:getCorpseOwner()").eval().unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn container_userdata_register_reward_returns_true() {
        let lua = setup_lua();
        let c = Container::new(0, 8);
        let ud = push_container_userdata(&lua, c);
        lua.globals().set("c", ud).unwrap();
        let v: bool = lua.load("return c:registerReward()").eval().unwrap();
        assert!(v);
    }

    #[test]
    fn container_userdata_get_content_description_empty() {
        let lua = setup_lua();
        let c = Container::new(0, 8);
        let ud = push_container_userdata(&lua, c);
        lua.globals().set("c", ud).unwrap();
        let v: String = lua
            .load("return c:getContentDescription()")
            .eval()
            .unwrap();
        assert_eq!(v, "nothing");
    }

    #[test]
    fn container_userdata_add_item_full_fails_returns_nil() {
        // 1-slot bag, add fills, second addItem returns nil.
        let lua = setup_lua();
        let mut c = Container::new(0, 1);
        let _ = c.add_item(Item::from_type(2160, 1));
        let ud = push_container_userdata(&lua, c);
        lua.globals().set("c", ud).unwrap();
        let v: bool = lua.load("return c:addItem(2152, 1) == nil").eval().unwrap();
        assert!(v);
    }
}
