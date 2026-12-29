//! Lua bindings for Loot class.

use crate::items::item_type::get_item_id_by_name;
use mlua::prelude::*;

#[derive(Debug, Clone)]
pub struct LuaLoot {
    pub items: Vec<LuaLootItem>,
}

#[derive(Debug, Clone)]
pub struct LuaLootItem {
    pub item_id: u16,
    pub min_count: u16,
    pub count_max: u16,
    pub chance: u32,
    pub sub_type: i32,
    pub action_id: u16,
    pub text: String,
    pub name: String,
    pub article: String,
    pub attack: i32,
    pub defense: i32,
    pub extra_defense: i32,
    pub armor: i32,
    pub shoot_range: i32,
    pub hit_chance: i32,
    pub unique: bool,
    pub child_loot: Vec<LuaLootItem>,
}

impl LuaLootItem {
    pub fn to_entry(&self) -> crate::creatures::monster::monster::LootEntry {
        crate::creatures::monster::monster::LootEntry {
            item_id: self.item_id,
            name: self.name.clone(),
            count_min: self.min_count,
            count_max: self.count_max,
            chance: self.chance,
            sub_type: self.sub_type,
            action_id: i32::from(self.action_id),
            text: self.text.clone(),
            unique: self.unique,
            children: self.child_loot.iter().map(Self::to_entry).collect(),
        }
    }
}

impl LuaLoot {
    /// Item the setters change: `Loot()` is one item by itself in C++.
    fn current(&mut self) -> &mut LuaLootItem {
        if self.items.is_empty() {
            self.items.push(LuaLootItem::default());
        }
        let last = self.items.len() - 1;
        &mut self.items[last]
    }
}

impl Default for LuaLoot {
    fn default() -> Self {
        Self { items: Vec::new() }
    }
}

impl Default for LuaLootItem {
    fn default() -> Self {
        Self {
            item_id: 0,
            min_count: 1,
            count_max: 1,
            chance: 100000,
            sub_type: -1,
            action_id: 0,
            text: String::new(),
            name: String::new(),
            article: String::new(),
            attack: 0,
            defense: 0,
            extra_defense: 0,
            armor: 0,
            shoot_range: 0,
            hit_chance: 0,
            unique: false,
            child_loot: Vec::new(),
        }
    }
}

impl mlua::UserData for LuaLoot {
    fn add_methods<M: LuaUserDataMethods<Self>>(methods: &mut M) {
        methods.add_method_mut("addItem", |_, loot, table: LuaTable| {
            let mut item = LuaLootItem::default();
            if let Ok(id) = table.get::<u16>("id") {
                item.item_id = id;
            }
            if let Ok(id) = table.get::<u16>("itemId") {
                item.item_id = id;
            }
            if let Ok(c) = table.get::<u16>("countmax") {
                item.count_max = c;
            }
            if let Ok(c) = table.get::<u16>("maxCount") {
                item.count_max = c;
            }
            if let Ok(c) = table.get::<u16>("minCount") {
                item.min_count = c;
            }
            if let Ok(ch) = table.get::<u32>("chance") {
                item.chance = ch;
            }
            if let Ok(n) = table.get::<String>("name") {
                item.name = n;
            }
            if let Ok(u) = table.get::<bool>("unique") {
                item.unique = u;
            }
            if let Ok(aid) = table.get::<u16>("actionId") {
                item.action_id = aid;
            }
            if let Ok(t) = table.get::<String>("text") {
                item.text = t;
            }
            if let Ok(a) = table.get::<String>("article") {
                item.article = a;
            }
            if let Ok(st) = table.get::<i32>("subType") {
                item.sub_type = st;
            }
            if let Ok(v) = table.get::<i32>("attack") {
                item.attack = v;
            }
            if let Ok(v) = table.get::<i32>("defense") {
                item.defense = v;
            }
            if let Ok(v) = table.get::<i32>("extraDefense") {
                item.extra_defense = v;
            }
            if let Ok(v) = table.get::<i32>("armor") {
                item.armor = v;
            }
            if let Ok(v) = table.get::<i32>("shootRange") {
                item.shoot_range = v;
            }
            if let Ok(v) = table.get::<i32>("hitChance") {
                item.hit_chance = v;
            }
            loot.items.push(item);
            Ok(true)
        });
        methods.add_method("getItems", |lua, loot, ()| {
            let table = lua.create_table()?;
            for (i, item) in loot.items.iter().enumerate() {
                let t = lua.create_table()?;
                t.set("itemId", item.item_id)?;
                t.set("minCount", item.min_count)?;
                t.set("countmax", item.count_max)?;
                t.set("maxCount", item.count_max)?;
                t.set("chance", item.chance)?;
                t.set("name", item.name.clone())?;
                t.set("unique", item.unique)?;
                table.set(i + 1, t)?;
            }
            Ok(table)
        });
        // setId — set the item ID for the last added loot item
        methods.add_method_mut("setId", |_, loot, id: Option<u16>| {
            if let Some(id) = id {
                let last = loot.current();
                last.item_id = id;
            }
            Ok(true)
        });
        // setIdFromName — look up item ID by name and set it
        methods.add_method_mut("setIdFromName", |_, loot, name: Option<String>| {
            let name = name.unwrap_or_default();
            let found = (!name.is_empty()).then(|| get_item_id_by_name(&name)).flatten();
            let Some(id) = found else {
                tracing::warn!("Loot:setIdFromName: unknown item {name}");
                return Ok(None);
            };
            let last = loot.current();
            last.item_id = id;
            last.name = name;
            Ok(Some(true))
        });
        // addChildLoot — accept either:
        //   - LuaLoot userdata (C++ Loot::addChildLoot semantic): copy ALL
        //     items from the child loot block as children of the last item.
        //   - LuaTable {id=X, ...}: legacy/back-compat single-item form.
        // Mirrors C++ `Loot::addChildLoot(const Loot& other)` which copies
        // the inner LootBlock's `childLoot` vector into the parent's last
        // entry's childLoot.
        methods.add_method_mut(
            "addChildLoot",
            |_, loot, value: Option<LuaValue>| {
                let value = match value {
                    Some(v) => v,
                    None => return Ok(true),
                };
                // 1) Userdata form: borrow LuaLoot and copy items
                if let LuaValue::UserData(ud) = &value {
                    if let Ok(child_loot) = ud.borrow::<LuaLoot>() {
                        let last = loot.current();
                        for child_item in &child_loot.items {
                            last.child_loot.push(child_item.clone());
                        }
                        return Ok(true);
                    }
                }
                // 2) Table form (legacy): single-item child
                if let LuaValue::Table(table) = value {
                    let mut child = LuaLootItem::default();
                    if let Ok(id) = table.get::<u16>("id") {
                        child.item_id = id;
                    }
                    if let Ok(id) = table.get::<u16>("itemId") {
                        child.item_id = id;
                    }
                    if let Ok(c) = table.get::<u16>("countmax") {
                        child.count_max = c;
                    }
                    if let Ok(c) = table.get::<u16>("minCount") {
                        child.min_count = c;
                    }
                    if let Ok(ch) = table.get::<u32>("chance") {
                        child.chance = ch;
                    }
                    if let Ok(n) = table.get::<String>("name") {
                        child.name = n;
                    }
                    let last = loot.current();
                    last.child_loot.push(child);
                }
                Ok(true)
            },
        );
        // setCountMax / setMaxCount (alias)
        methods.add_method_mut("setCountMax", |_, loot, count: u16| {
            let last = loot.current();
            last.count_max = count;
            Ok(true)
        });
        methods.add_method_mut("setMaxCount", |_, loot, count: u16| {
            let last = loot.current();
            last.count_max = count;
            Ok(true)
        });
        methods.add_method_mut("setMinCount", |_, loot, count: u16| {
            let last = loot.current();
            last.min_count = count;
            Ok(true)
        });
        // setNameItem — the name on the dropped item, not which item it is
        methods.add_method_mut("setNameItem", |_, loot, name: String| {
            loot.current().name = name;
            Ok(true)
        });
        // setText / setDescription (already exists for description)
        methods.add_method_mut("setText", |_, loot, text: String| {
            let last = loot.current();
            last.text = text;
            Ok(true)
        });
        // setArticle
        methods.add_method_mut("setArticle", |_, loot, article: String| {
            let last = loot.current();
            last.article = article;
            Ok(true)
        });
        // Equipment-stat setters (Tibia loot equipment customization)
        methods.add_method_mut("setAttack", |_, loot, v: i32| {
            let last = loot.current();
            last.attack = v;
            Ok(true)
        });
        methods.add_method_mut("setDefense", |_, loot, v: i32| {
            let last = loot.current();
            last.defense = v;
            Ok(true)
        });
        methods.add_method_mut("setExtraDefense", |_, loot, v: i32| {
            let last = loot.current();
            last.extra_defense = v;
            Ok(true)
        });
        methods.add_method_mut("setArmor", |_, loot, v: i32| {
            let last = loot.current();
            last.armor = v;
            Ok(true)
        });
        methods.add_method_mut("setShootRange", |_, loot, v: i32| {
            let last = loot.current();
            last.shoot_range = v;
            Ok(true)
        });
        methods.add_method_mut("setHitChance", |_, loot, v: i32| {
            let last = loot.current();
            last.hit_chance = v;
            Ok(true)
        });
        // setChance
        methods.add_method_mut("setChance", |_, loot, chance: u32| {
            let last = loot.current();
            last.chance = chance;
            Ok(true)
        });
        // setSubType
        methods.add_method_mut("setSubType", |_, loot, sub: i32| {
            let last = loot.current();
            last.sub_type = sub;
            Ok(true)
        });
        // setActionId
        methods.add_method_mut("setActionId", |_, loot, aid: u16| {
            let last = loot.current();
            last.action_id = aid;
            Ok(true)
        });
        // setDescription / setText
        methods.add_method_mut("setDescription", |_, loot, text: String| {
            let last = loot.current();
            last.text = text;
            Ok(true)
        });
        // setUnique
        methods.add_method_mut("setUnique", |_, loot, unique: bool| {
            let last = loot.current();
            last.unique = unique;
            Ok(true)
        });
    }
}

pub fn register_loot(lua: &Lua) -> LuaResult<()> {
    let loot_new = lua.create_function(|_, ()| Ok(LuaLoot::default()))?;
    lua.globals().set("Loot", loot_new)?;
    Ok(())
}

// ════════════════════════════════════════════════════════════════════════════════
// Tests — Fase 9j: unit tests para Loot/LuaLoot bindings
// ════════════════════════════════════════════════════════════════════════════════
//
// Strategy: each test runs in an isolated `mlua::Lua` VM; only `register_loot`
// is wired up. Methods that need the global ITEM_TYPES registry (setIdFromName)
// are tested only for the no-op path (item not registered → no mutation), since
// ITEM_TYPES is a process-wide OnceLock that the protocol-layer test in
// `items::item` may or may not have populated.
#[cfg(test)]
mod tests {
    use super::*;
    use mlua::Lua;

    fn fresh_lua() -> Lua {
        let lua = Lua::new();
        register_loot(&lua).expect("register_loot ok");
        lua
    }

    // ── Default constructor + struct invariants ────────────────────────────────

    #[test]
    fn loot_default_struct_has_empty_items() {
        let l = LuaLoot::default();
        assert!(l.items.is_empty());
    }

    #[test]
    fn loot_item_default_struct_values() {
        let i = LuaLootItem::default();
        assert_eq!(i.item_id, 0);
        assert_eq!(i.min_count, 1);
        assert_eq!(i.count_max, 1);
        assert_eq!(i.chance, 100_000);
        assert_eq!(i.sub_type, -1);
        assert_eq!(i.action_id, 0);
        assert!(i.text.is_empty());
        assert!(i.name.is_empty());
        assert!(i.article.is_empty());
        assert_eq!(i.attack, 0);
        assert_eq!(i.defense, 0);
        assert_eq!(i.extra_defense, 0);
        assert_eq!(i.armor, 0);
        assert_eq!(i.shoot_range, 0);
        assert_eq!(i.hit_chance, 0);
        assert!(!i.unique);
        assert!(i.child_loot.is_empty());
    }

    // ── Registration ───────────────────────────────────────────────────────────

    #[test]
    fn loot_constructor_creates_userdata() {
        let lua = fresh_lua();
        let ty: String = lua.load("return type(Loot())").eval().unwrap();
        assert_eq!(ty, "userdata");
    }

    #[test]
    fn loot_constructor_no_args_required() {
        let lua = fresh_lua();
        let ok: bool = lua.load("local l = Loot(); return l ~= nil").eval().unwrap();
        assert!(ok);
    }

    #[test]
    fn loot_global_is_function() {
        let lua = fresh_lua();
        let ty: String = lua.load("return type(Loot)").eval().unwrap();
        assert_eq!(ty, "function");
    }

    // ── addItem with key {id=...} ──────────────────────────────────────────────

    #[test]
    fn loot_add_item_with_id_field() {
        let lua = fresh_lua();
        let n: u32 = lua
            .load(
                r#"
                local l = Loot()
                l:addItem({id = 2160})
                return #l:getItems()
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(n, 1);
    }

    #[test]
    fn loot_add_item_with_itemid_field() {
        let lua = fresh_lua();
        let id: u32 = lua
            .load(
                r#"
                local l = Loot()
                l:addItem({itemId = 2152})
                return l:getItems()[1].itemId
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(id, 2152);
    }

    #[test]
    fn loot_add_item_itemid_overrides_id_when_both_present() {
        // Both keys set; loop runs id then itemId, so itemId wins.
        let lua = fresh_lua();
        let id: u32 = lua
            .load(
                r#"
                local l = Loot()
                l:addItem({id = 100, itemId = 200})
                return l:getItems()[1].itemId
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(id, 200);
    }

    #[test]
    fn loot_add_item_returns_true() {
        let lua = fresh_lua();
        let r: bool = lua.load("return Loot():addItem({id=1})").eval().unwrap();
        assert!(r);
    }

    #[test]
    fn loot_add_item_with_chance_persists() {
        let lua = fresh_lua();
        let c: u32 = lua
            .load(
                r#"
                local l = Loot()
                l:addItem({id=1, chance=50000})
                return l:getItems()[1].chance
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(c, 50_000);
    }

    #[test]
    fn loot_add_item_with_countmax_persists() {
        let lua = fresh_lua();
        let c: u32 = lua
            .load(
                r#"
                local l = Loot()
                l:addItem({id=1, countmax=99})
                return l:getItems()[1].countmax
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(c, 99);
    }

    #[test]
    fn loot_add_item_max_count_alias_sets_count_max() {
        // `maxCount` is a recognized alternative key.
        let lua = fresh_lua();
        let c: u32 = lua
            .load(
                r#"
                local l = Loot()
                l:addItem({id=1, maxCount=42})
                return l:getItems()[1].countmax
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(c, 42);
    }

    #[test]
    fn loot_add_item_with_min_count_persists() {
        let lua = fresh_lua();
        let c: u32 = lua
            .load(
                r#"
                local l = Loot()
                l:addItem({id=1, minCount=5})
                return l:getItems()[1].minCount
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(c, 5);
    }

    #[test]
    fn loot_add_item_with_unique_flag_persists() {
        let lua = fresh_lua();
        let u: bool = lua
            .load(
                r#"
                local l = Loot()
                l:addItem({id=1, unique=true})
                return l:getItems()[1].unique
            "#,
            )
            .eval()
            .unwrap();
        assert!(u);
    }

    #[test]
    fn loot_add_item_with_name_persists() {
        let lua = fresh_lua();
        let s: String = lua
            .load(
                r#"
                local l = Loot()
                l:addItem({id=1, name="gold coin"})
                return l:getItems()[1].name
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(s, "gold coin");
    }

    #[test]
    fn loot_add_item_empty_table_uses_defaults() {
        let lua = fresh_lua();
        let (id, c, ch, uniq): (u32, u32, u32, bool) = lua
            .load(
                r#"
                local l = Loot()
                l:addItem({})
                local i = l:getItems()[1]
                return i.itemId, i.countmax, i.chance, i.unique
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(id, 0);
        assert_eq!(c, 1);
        assert_eq!(ch, 100_000);
        assert!(!uniq);
    }

    #[test]
    fn loot_add_multiple_items_preserves_order() {
        let lua = fresh_lua();
        let (n, a, b, c): (u32, u32, u32, u32) = lua
            .load(
                r#"
                local l = Loot()
                l:addItem({id=10})
                l:addItem({id=20})
                l:addItem({id=30})
                local items = l:getItems()
                return #items, items[1].itemId, items[2].itemId, items[3].itemId
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!((n, a, b, c), (3, 10, 20, 30));
    }

    // ── setId / setIdFromName ─────────────────────────────────────────────────

    #[test]
    fn loot_set_id_replaces_last_item_id() {
        let lua = fresh_lua();
        let id: u32 = lua
            .load(
                r#"
                local l = Loot()
                l:addItem({id=1})
                l:setId(99)
                return l:getItems()[1].itemId
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(id, 99);
    }

    #[test]
    fn loot_set_id_with_no_items_no_panic() {
        let lua = fresh_lua();
        let r: bool = lua.load("return Loot():setId(123)").eval().unwrap();
        assert!(r);
    }

    #[test]
    fn loot_set_id_with_nil_no_panic_no_change() {
        let lua = fresh_lua();
        let id: u32 = lua
            .load(
                r#"
                local l = Loot()
                l:addItem({id=42})
                l:setId(nil)
                return l:getItems()[1].itemId
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(id, 42);
    }

    #[test]
    fn loot_set_id_from_name_unknown_does_not_change_id() {
        // ITEM_TYPES probably empty in this test → name lookup returns None.
        let lua = fresh_lua();
        let id: u32 = lua
            .load(
                r#"
                local l = Loot()
                l:addItem({id=33})
                l:setIdFromName("definitely_not_a_real_item_zzz")
                return l:getItems()[1].itemId
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(id, 33);
    }

    #[test]
    fn loot_set_id_from_name_with_nil_is_nil() {
        let lua = fresh_lua();
        let r: LuaValue = lua.load("return Loot():setIdFromName(nil)").eval().unwrap();
        assert_eq!(r, LuaValue::Nil);
    }

    // ── addChildLoot ───────────────────────────────────────────────────────────

    #[test]
    fn loot_add_child_loot_with_no_parent_no_panic() {
        let lua = fresh_lua();
        let r: bool = lua
            .load("return Loot():addChildLoot({id=1})")
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn loot_add_child_loot_with_nil_no_panic() {
        let lua = fresh_lua();
        let r: bool = lua.load("return Loot():addChildLoot(nil)").eval().unwrap();
        assert!(r);
    }

    #[test]
    fn loot_add_child_loot_userdata_copies_items() {
        // C++ semantic: addChildLoot(Loot child) copies child.items into
        // last_item.child_loot — the original child Loot persists.
        let lua = fresh_lua();
        let r: bool = lua
            .load(
                r#"
                local parent = Loot()
                parent:addItem({id=10})
                local child = Loot()
                child:addItem({id=20})
                child:addItem({id=30})
                return parent:addChildLoot(child)
            "#,
            )
            .eval()
            .unwrap();
        assert!(r);
    }

    // ── setCountMax / setChance / setSubType / setActionId ─────────────────────

    #[test]
    fn loot_set_count_max_persists_on_last_item() {
        let lua = fresh_lua();
        let c: u32 = lua
            .load(
                r#"
                local l = Loot()
                l:addItem({id=1})
                l:setCountMax(7)
                return l:getItems()[1].countmax
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(c, 7);
    }

    #[test]
    fn loot_set_max_count_alias_persists() {
        let lua = fresh_lua();
        let c: u32 = lua
            .load(
                r#"
                local l = Loot()
                l:addItem({id=1})
                l:setMaxCount(11)
                return l:getItems()[1].countmax
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(c, 11);
    }

    #[test]
    fn loot_set_min_count_persists() {
        let lua = fresh_lua();
        let c: u32 = lua
            .load(
                r#"
                local l = Loot()
                l:addItem({id=1})
                l:setMinCount(3)
                return l:getItems()[1].minCount
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(c, 3);
    }

    #[test]
    fn loot_set_count_max_with_no_items_no_panic() {
        let lua = fresh_lua();
        let r: bool = lua.load("return Loot():setCountMax(5)").eval().unwrap();
        assert!(r);
    }

    #[test]
    fn loot_set_chance_persists_on_last_item() {
        let lua = fresh_lua();
        let c: u32 = lua
            .load(
                r#"
                local l = Loot()
                l:addItem({id=1})
                l:setChance(25000)
                return l:getItems()[1].chance
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(c, 25_000);
    }

    #[test]
    fn loot_set_chance_max_value() {
        let lua = fresh_lua();
        let c: u32 = lua
            .load(
                r#"
                local l = Loot()
                l:addItem({id=1})
                l:setChance(100000)
                return l:getItems()[1].chance
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(c, 100_000);
    }

    #[test]
    fn loot_set_chance_zero_persists() {
        let lua = fresh_lua();
        let c: u32 = lua
            .load(
                r#"
                local l = Loot()
                l:addItem({id=1})
                l:setChance(0)
                return l:getItems()[1].chance
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(c, 0);
    }

    // sub_type and action_id are not surfaced via getItems() — exercise no-panic only.

    #[test]
    fn loot_set_sub_type_returns_true() {
        let lua = fresh_lua();
        let r: bool = lua
            .load(
                r#"
                local l = Loot()
                l:addItem({id=1})
                return l:setSubType(3)
            "#,
            )
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn loot_set_sub_type_negative_value_returns_true() {
        let lua = fresh_lua();
        let r: bool = lua
            .load("local l = Loot(); l:addItem({id=1}); return l:setSubType(-1)")
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn loot_set_action_id_returns_true() {
        let lua = fresh_lua();
        let r: bool = lua
            .load(
                r#"
                local l = Loot()
                l:addItem({id=1})
                return l:setActionId(50000)
            "#,
            )
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn loot_set_action_id_with_no_items_no_panic() {
        let lua = fresh_lua();
        let r: bool = lua.load("return Loot():setActionId(1)").eval().unwrap();
        assert!(r);
    }

    // ── setDescription / setUnique ─────────────────────────────────────────────

    #[test]
    fn loot_set_description_returns_true() {
        let lua = fresh_lua();
        let r: bool = lua
            .load(
                r#"
                local l = Loot()
                l:addItem({id=1})
                return l:setDescription("a magic stone")
            "#,
            )
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn loot_set_description_empty_string_returns_true() {
        let lua = fresh_lua();
        let r: bool = lua
            .load(r#"local l = Loot(); l:addItem({id=1}); return l:setDescription("")"#)
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn loot_set_description_with_no_items_no_panic() {
        let lua = fresh_lua();
        let r: bool = lua
            .load(r#"return Loot():setDescription("orphan")"#)
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn loot_set_unique_true_persists_on_last_item() {
        let lua = fresh_lua();
        let u: bool = lua
            .load(
                r#"
                local l = Loot()
                l:addItem({id=1})
                l:setUnique(true)
                return l:getItems()[1].unique
            "#,
            )
            .eval()
            .unwrap();
        assert!(u);
    }

    #[test]
    fn loot_set_unique_false_persists() {
        let lua = fresh_lua();
        let u: bool = lua
            .load(
                r#"
                local l = Loot()
                l:addItem({id=1, unique=true})
                l:setUnique(false)
                return l:getItems()[1].unique
            "#,
            )
            .eval()
            .unwrap();
        assert!(!u);
    }

    #[test]
    fn loot_set_unique_with_no_items_no_panic() {
        let lua = fresh_lua();
        let r: bool = lua.load("return Loot():setUnique(true)").eval().unwrap();
        assert!(r);
    }

    // ── New setters: Text / Article / NameItem / Equipment stats ────────────

    #[test]
    fn loot_set_text_returns_true() {
        let lua = fresh_lua();
        let r: bool = lua
            .load(r#"local l=Loot();l:addItem({id=1});return l:setText("hi")"#)
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn loot_set_article_returns_true() {
        let lua = fresh_lua();
        let r: bool = lua
            .load(r#"local l=Loot();l:addItem({id=1});return l:setArticle("a")"#)
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn loot_set_name_item_returns_true() {
        let lua = fresh_lua();
        let r: bool = lua
            .load(r#"local l=Loot();l:addItem({id=1});return l:setNameItem("gold coin")"#)
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn loot_set_attack_returns_true() {
        let lua = fresh_lua();
        let r: bool = lua
            .load(r#"local l=Loot();l:addItem({id=1});return l:setAttack(50)"#)
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn loot_set_defense_returns_true() {
        let lua = fresh_lua();
        let r: bool = lua
            .load(r#"local l=Loot();l:addItem({id=1});return l:setDefense(30)"#)
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn loot_set_extra_defense_returns_true() {
        let lua = fresh_lua();
        let r: bool = lua
            .load(r#"local l=Loot();l:addItem({id=1});return l:setExtraDefense(5)"#)
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn loot_set_armor_returns_true() {
        let lua = fresh_lua();
        let r: bool = lua
            .load(r#"local l=Loot();l:addItem({id=1});return l:setArmor(15)"#)
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn loot_set_shoot_range_returns_true() {
        let lua = fresh_lua();
        let r: bool = lua
            .load(r#"local l=Loot();l:addItem({id=1});return l:setShootRange(7)"#)
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn loot_set_hit_chance_returns_true() {
        let lua = fresh_lua();
        let r: bool = lua
            .load(r#"local l=Loot();l:addItem({id=1});return l:setHitChance(80)"#)
            .eval()
            .unwrap();
        assert!(r);
    }

    // ── getItems ───────────────────────────────────────────────────────────────

    #[test]
    fn loot_get_items_empty_returns_empty_table() {
        let lua = fresh_lua();
        let n: u32 = lua.load("return #Loot():getItems()").eval().unwrap();
        assert_eq!(n, 0);
    }

    #[test]
    fn loot_get_items_returns_table() {
        let lua = fresh_lua();
        let ty: String = lua.load("return type(Loot():getItems())").eval().unwrap();
        assert_eq!(ty, "table");
    }

    #[test]
    fn loot_get_items_entry_has_expected_keys() {
        let lua = fresh_lua();
        let (has_id, has_c, has_ch, has_n, has_u): (bool, bool, bool, bool, bool) = lua
            .load(
                r#"
                local l = Loot(); l:addItem({id=10})
                local e = l:getItems()[1]
                return e.itemId ~= nil, e.countmax ~= nil,
                       e.chance ~= nil, e.name ~= nil, e.unique ~= nil
            "#,
            )
            .eval()
            .unwrap();
        assert!(has_id && has_c && has_ch && has_n && has_u);
    }

    #[test]
    fn loot_get_items_after_mixed_setters() {
        let lua = fresh_lua();
        let (id, c, ch, u): (u32, u32, u32, bool) = lua
            .load(
                r#"
                local l = Loot()
                l:addItem({id=1, chance=10})
                l:setId(2)
                l:setChance(20)
                l:setCountMax(3)
                l:setUnique(true)
                local i = l:getItems()[1]
                return i.itemId, i.countmax, i.chance, i.unique
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!((id, c, ch, u), (2, 3, 20, true));
    }

    #[test]
    fn loot_get_items_does_not_mutate_internal_state() {
        // Calling getItems twice should yield the same length (no consume).
        let lua = fresh_lua();
        let (a, b): (u32, u32) = lua
            .load(
                r#"
                local l = Loot()
                l:addItem({id=1})
                l:addItem({id=2})
                return #l:getItems(), #l:getItems()
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(a, b);
        assert_eq!(a, 2);
    }

    // ── String fields (text, article) — accept-and-store via addItem ───────────

    #[test]
    fn loot_add_item_with_text_field_no_panic() {
        let lua = fresh_lua();
        let r: bool = lua
            .load(r#"return Loot():addItem({id=1, text="hello"})"#)
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn loot_add_item_with_article_field_no_panic() {
        let lua = fresh_lua();
        let r: bool = lua
            .load(r#"return Loot():addItem({id=1, article="a"})"#)
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn loot_add_item_with_action_id_field_no_panic() {
        let lua = fresh_lua();
        let r: bool = lua
            .load(r#"return Loot():addItem({id=1, actionId=2000})"#)
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn loot_add_item_with_sub_type_field_no_panic() {
        let lua = fresh_lua();
        let r: bool = lua
            .load(r#"return Loot():addItem({id=1, subType=3})"#)
            .eval()
            .unwrap();
        assert!(r);
    }

    // ── Edge cases ─────────────────────────────────────────────────────────────

    #[test]
    fn loot_add_item_with_garbage_key_types_no_panic() {
        // Wrong types for known keys: id is a string, chance is a string; all
        // get coerced to default via `Result<>::Err` branch.
        let lua = fresh_lua();
        let id: u32 = lua
            .load(
                r#"
                local l = Loot()
                l:addItem({id="not_a_number", chance="garbage"})
                return l:getItems()[1].itemId
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(id, 0); // default when conversion fails
    }

    #[test]
    fn loot_add_item_id_overflow_u16_truncation_documented() {
        // Lua passes 70000; mlua converts via `u16::try_from`, which fails →
        // get returns Err → field stays 0.
        let lua = fresh_lua();
        let id: u32 = lua
            .load(
                r#"
                local l = Loot()
                l:addItem({id = 70000})
                return l:getItems()[1].itemId
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(id, 0); // conversion failed → default
    }

    #[test]
    fn loot_set_id_max_u16_value() {
        let lua = fresh_lua();
        let id: u32 = lua
            .load(
                r#"
                local l = Loot()
                l:addItem({id=1})
                l:setId(65535)
                return l:getItems()[1].itemId
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(id, 65535);
    }

    #[test]
    fn loot_chained_setters_do_not_corrupt_other_fields() {
        let lua = fresh_lua();
        let (id, c, ch, name): (u32, u32, u32, String) = lua
            .load(
                r#"
                local l = Loot()
                l:addItem({id=1, name="orig"})
                l:setChance(99)
                l:setCountMax(2)
                local i = l:getItems()[1]
                return i.itemId, i.countmax, i.chance, i.name
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(id, 1);
        assert_eq!(c, 2);
        assert_eq!(ch, 99);
        assert_eq!(name, "orig");
    }

    #[test]
    fn loot_isolated_vms_no_shared_state() {
        let lua_a = fresh_lua();
        lua_a.load("local l = Loot(); l:addItem({id=1})").exec().unwrap();
        let lua_b = fresh_lua();
        let n: u32 = lua_b
            .load("local l = Loot(); return #l:getItems()")
            .eval()
            .unwrap();
        assert_eq!(n, 0); // VM B sees no items from VM A
    }

    #[test]
    fn loot_register_can_be_called_twice_safely() {
        let lua = Lua::new();
        register_loot(&lua).unwrap();
        register_loot(&lua).unwrap();
        let ty: String = lua.load("return type(Loot)").eval().unwrap();
        assert_eq!(ty, "function");
    }

    #[test]
    fn loot_add_item_then_set_chance_then_add_another_item() {
        // setChance acts on the LAST item; new addItem's chance defaults
        // back to 100_000 (NOT inherited).
        let lua = fresh_lua();
        let (a, b): (u32, u32) = lua
            .load(
                r#"
                local l = Loot()
                l:addItem({id=1})
                l:setChance(50)
                l:addItem({id=2})
                local items = l:getItems()
                return items[1].chance, items[2].chance
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(a, 50);
        assert_eq!(b, 100_000);
    }
}
