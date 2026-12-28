//! Lua bindings for ItemType class.
//!
//! Maps to C++ `src/lua/functions/items/item_type_functions.cpp`. The userdata
//! only keeps the id; an id nobody knows is the empty item 0, as in C++.

use std::sync::LazyLock;

use mlua::prelude::*;

use super::item_methods::{id_or_name, number};
use crate::items::abilities::{Abilities, CONDITION_COUNT};
use crate::items::item_type::{get_item_type, ItemType};
use crate::utils::definitions::ItemTypeId;

#[derive(Debug, Clone, Copy)]
pub struct LuaItemType {
    pub id: ItemTypeId,
}

static NOTHING: LazyLock<ItemType> = LazyLock::new(ItemType::default);

impl LuaItemType {
    pub fn new(id: ItemTypeId) -> Self {
        Self { id }
    }

    fn get(self) -> &'static ItemType {
        get_item_type(self.id).unwrap_or(&NOTHING)
    }
}

/// C++ `ItemType::getPluralName`.
fn plural_name(it: &ItemType) -> String {
    if !it.plural.is_empty() {
        it.plural.clone()
    } else if it.flags.show_count {
        format!("{}s", it.name)
    } else {
        it.name.clone()
    }
}

fn abilities_table(lua: &Lua, abilities: &Abilities) -> LuaResult<LuaTable> {
    let table = lua.create_table()?;
    table.set("healthGain", abilities.health_gain)?;
    table.set("healthTicks", abilities.health_ticks)?;
    table.set("manaGain", abilities.mana_gain)?;
    table.set("manaTicks", abilities.mana_ticks)?;
    table.set("speed", abilities.speed)?;
    table.set("elementDamage", abilities.element_damage)?;
    table.set("elementType", abilities.element_type as u8)?;
    table.set("magicShieldCapacityPercent", abilities.magic_shield_capacity_percent)?;
    table.set("magicShieldCapacityFlat", abilities.magic_shield_capacity_flat)?;
    table.set("cleavePercent", abilities.cleave_percent)?;
    table.set("manaShield", abilities.mana_shield)?;
    table.set("invisible", abilities.invisible)?;
    table.set("regeneration", abilities.regeneration)?;
    // Each condition is at its own number plus one, 0 when it is off.
    let conditions = |mask: u64| -> Vec<usize> {
        (0..CONDITION_COUNT).map(|condition| if mask >> condition & 1 == 1 { condition } else { 0 }).collect()
    };
    table.set("conditionImmunities", conditions(abilities.condition_immunities))?;
    table.set("conditionSuppressions", conditions(abilities.condition_suppressions))?;
    table.set("stats", abilities.stats)?;
    table.set("statsPercent", abilities.stats_percent)?;
    table.set("skills", abilities.skills)?;
    table.set("specializedMagicLevel", abilities.specialized_magic_level)?;
    table.set("fieldAbsorbPercent", abilities.field_absorb_percent)?;
    table.set("absorbPercent", abilities.absorb_percent)?;
    table.set("reflectFlat", abilities.reflect_flat)?;
    table.set("reflectPercent", abilities.reflect_percent)?;
    Ok(table)
}

impl mlua::UserData for LuaItemType {
    fn add_methods<M: LuaUserDataMethods<Self>>(methods: &mut M) {
        /// Methods that only read the item type.
        macro_rules! getters {
            ($($name:literal => $read:expr;)*) => {
                $(methods.add_method($name, |_, this, ()| {
                    let read: fn(&ItemType) -> _ = $read;
                    Ok(read(this.get()))
                });)*
            };
        }
        getters! {
            "isCorpse" => |it| it.flags.corpse;
            "isDoor" => |it| it.is_door();
            "isContainer" => |it| it.is_container();
            "isFluidContainer" => |it| it.is_fluid_container();
            "isMovable" => |it| it.flags.moveable;
            "isRune" => |it| it.is_rune();
            "isStackable" => |it| it.is_stackable();
            "isStowable" => |it| it.is_stackable() && it.ware_id > 0;
            "isReadable" => |it| it.flags.readable;
            "isWritable" => |it| it.flags.writable;
            "isBlocking" => |it| it.flags.block_projectile || it.flags.block_solid;
            "isGroundTile" => |it| it.group == crate::io::appearances::ITEM_GROUP_GROUND;
            "isMagicField" => |it| it.is_magic_field();
            "isMultiUse" => |it| it.flags.multi_use;
            "isPickupable" => |it| it.flags.pickupable;
            "isKey" => |it| it.is_key();
            "isQuiver" => |it| it.is_quiver();
            "isPodium" => |it| it.appearance_flags().is_podium;
            "isWrapKit" => |it| u8::from(it.appearance_flags().is_wrap_kit);
            "isSpellBook" => |it| u8::from(it.flags.spellbook);
            "hasSubType" => |it| it.is_fluid() || it.is_stackable() || it.charges != 0;

            "getId" => |it| it.id;
            "getType" => |it| it.kind();
            "getGroup" => |it| it.group;
            "getName" => |it| it.name.clone();
            "getPluralName" => plural_name;
            "getArticle" => |it| it.article.clone();
            "getDescription" => |it| it.description.clone();
            "getSlotPosition" => |it| it.slot_position;
            "getRotateId" => |it| it.flags.rotatable.then_some(it.rotate_to);
            "getWareId" => |it| it.ware_id;
            "getCharges" => |it| it.charges;
            "getFluidSource" => |it| it.fluid_source;
            "getCapacity" => |it| if it.max_items == 0 { 8 } else { it.max_items };
            "getStackSize" => |it| it.stack_size;
            "getHitChance" => |it| it.hit_chance;
            "getShootRange" => |it| it.shoot_range.max(1);
            "getAttack" => |it| it.attack;
            "getDefense" => |it| it.defense;
            "getExtraDefense" => |it| it.extra_defense;
            "getImbuementSlot" => |it| it.imbuement_slots;
            "getArmor" => |it| it.armor;
            "getWeaponType" => |it| it.weapon_type;
            "getAmmoType" => |it| it.ammo_type;
            "getCorpseType" => |it| it.corpse_type;
            "getClassification" => |it| it.upgrade_classification;
            "getElementType" => |it| it.abilities.as_ref().map(|abilities| abilities.element_type as u8);
            "getElementDamage" => |it| it.abilities.as_ref().map(|abilities| abilities.element_damage);
            "getSpeed" => |it| it.abilities.as_ref().map(|abilities| abilities.speed);
            "getBaseSpeed" => |it| it.speed;
            "getTransformEquipId" => |it| it.transform_equip_to;
            "getTransformDeEquipId" => |it| it.transform_deequip_to;
            "getDestroyId" => |it| it.destroy_to;
            "getDecayId" => |it| it.decay_to;
            "getDecayTime" => |it| it.decay_time;
            "getShowDuration" => |it| it.show_duration;
            "getRequiredLevel" => |it| it.min_req_level;
            "getWrapableTo" => |it| it.wrapable_to;
            "getVocationString" => |it| {
                it.script.as_ref().map(|script| script.vocation_text.clone()).unwrap_or_default()
            };
            "getMantra" => |it| it.mantra;
        }

        // itemType:getWeight([count = 1])
        methods.add_method("getWeight", |_, this, count: Option<LuaValue>| {
            let count = count.as_ref().and_then(number).map_or(1, |count| i64::from(count as u16));
            Ok(i64::from(this.get().weight) * count.max(1))
        });
        methods.add_method("getElementalBond", |lua, this, ()| {
            let bond = &this.get().elemental_bond;
            lua.create_string(if bond.is_empty() { "physical" } else { bond })
        });
        methods.add_method("getAbilities", |lua, this, ()| match &this.get().abilities {
            Some(abilities) => abilities_table(lua, abilities),
            None => abilities_table(lua, &Abilities::default()),
        });

        methods.add_meta_method(LuaMetaMethod::Eq, |_, this, other: LuaAnyUserData| {
            Ok(other.borrow::<LuaItemType>().is_ok_and(|other| this.id == other.id))
        });
        // What the datapack adds to the class.
        methods.add_meta_method(LuaMetaMethod::Index, |lua, _, key: LuaValue| {
            match lua.globals().get::<LuaValue>("ItemType")? {
                LuaValue::Table(class) => class.raw_get::<LuaValue>(key),
                _ => Ok(LuaNil),
            }
        });
    }
}

pub fn register_item_type(lua: &Lua) -> LuaResult<()> {
    // For rawgetmetatable("ItemType")
    let class_mt = lua.create_table()?;
    class_mt.set("__index", class_mt.clone())?;
    let registry: LuaTable = lua.named_registry_value("__class_metatables")?;
    registry.set("ItemType", class_mt)?;

    // ItemType(id or name)
    let call = lua.create_function(|_, (_, item): (LuaValue, LuaValue)| {
        let id = id_or_name(&item).filter(|id| get_item_type(*id).is_some());
        Ok(LuaItemType::new(id.unwrap_or(0)))
    })?;
    let meta = lua.create_table()?;
    meta.set("__call", call)?;
    let class = lua.create_table()?;
    class.set_metatable(Some(meta));
    lua.globals().set("ItemType", class)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::enums::combat::CombatType;
    use crate::items::item_type::use_item_types;
    use crate::lua::environment::create_lua_state;

    #[test]
    fn an_item_type_tells_what_the_files_say() {
        let mut sword = ItemType { name: "sword".into(), attack: 14, weight: 3500, ..ItemType::new(3264) };
        sword.elemental_bond = "earth".into();
        let mut abilities = Abilities { element_damage: 5, element_type: CombatType::EarthDamage, ..Abilities::default() };
        abilities.condition_suppressions = 1 << 12;
        abilities.skills[2] = 3;
        sword.abilities = Some(Box::new(abilities));
        let mut fish = ItemType { name: "fish".into(), plural: "fish".into(), ..ItemType::new(3578) };
        (fish.flags.stackable, fish.flags.show_count, fish.ware_id) = (true, true, 3578);
        let mut coin = ItemType { name: "gold coin".into(), ..ItemType::new(3031) };
        coin.flags.show_count = true;
        use_item_types([sword, fish, coin]);

        let lua = create_lua_state().unwrap();
        let script = r#"
            local sword = ItemType("SWORD")
            assert(sword:getId() == 3264 and sword == ItemType(3264))
            assert(sword:getAttack() == 14 and sword:getWeight(3) == 10500 and sword:getWeight(0) == 3500)
            assert(sword:getElementalBond() == "earth" and sword:getElementType() == COMBAT_EARTHDAMAGE)
            assert(sword:getRotateId() == nil and sword:getCapacity() == 8)
            local abilities = sword:getAbilities()
            assert(abilities.elementDamage == 5 and abilities.skills[SKILL_SWORD + 1] == 3)
            assert(abilities.conditionSuppressions[13] == 12 and abilities.conditionImmunities[13] == 0)
            local coin = ItemType(3031)
            assert(coin:getPluralName() == "gold coins" and ItemType(3578):getPluralName() == "fish")
            assert(ItemType(3578):isStowable() and not coin:isStowable())
            assert(coin:getElementalBond() == "physical" and coin:getSpeed() == nil)
            assert(coin:getAbilities().elementType == COMBAT_NONE)
            assert(coin.familiar == nil, "only what C++ has")
            function ItemType:usesSlot(slot) return slot == self:getId() end
            assert(coin:usesSlot(3031))
            for _, unknown in ipairs({ 60000, "no such item" }) do
                assert(ItemType(unknown):getId() == 0 and ItemType(unknown):getName() == "")
            end
        "#;
        lua.load(script).exec().unwrap_or_else(|error| panic!("{error}"));
    }
}
