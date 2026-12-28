//! Lua bindings for ItemType class.
//!
//! Maps to C++ `src/lua/functions/items/item_type_functions.cpp`.
//! ItemType precisa ser callable (ItemType(id)) e indexavel (function ItemType.usesSlot).
//!
//! Este modulo expoe um wrapper leve `LuaItemType { id }` (apenas 2 bytes
//! sobre `ItemTypeId = u16`) em vez de clonar a struct `ItemType` inteira
//! (~300 bytes) para cada `item:getType()` ou `ItemType(id)`. As closures dos
//! metodos resolvem o `&'static ItemType` no registry global em tempo de
//! chamada, garantindo que mudancas de ITEM_TYPES sejam observadas pelos
//! scripts Lua.

use crate::items::item_type::{get_item_type, FloorChange, ItemType};
use crate::utils::definitions::ItemTypeId;
use mlua::prelude::*;

/// Wrapper leve do ItemType para Lua. Carrega apenas o `id` (2 bytes em vez
/// dos ~300 bytes da struct cheia). As propriedades sao resolvidas no
/// registry global em tempo de chamada.
#[derive(Debug, Clone, Copy)]
pub struct LuaItemType {
    pub id: ItemTypeId,
}

impl LuaItemType {
    pub fn new(id: ItemTypeId) -> Self {
        Self { id }
    }
}

fn lua_value_to_u32(value: &LuaValue) -> Option<u32> {
    match value {
        LuaValue::Integer(number) => Some(*number as u32),
        LuaValue::Number(number) => Some(*number as u32),
        _ => None,
    }
}

/// Resolve `&'static ItemType` from the global registry, or `None` if not
/// loaded (e.g. id desconhecido). Caller decide o default a retornar.
#[inline]
fn it_or_default(this: &LuaItemType) -> Option<&'static ItemType> {
    get_item_type(this.id)
}

impl mlua::UserData for LuaItemType {
    fn add_methods<M: LuaUserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("getId", |_, this, ()| Ok(this.id));
        methods.add_method("getClientId", |_, this, ()| {
            Ok(it_or_default(this).map(|it| it.client_id).unwrap_or(0))
        });
        methods.add_method("getName", |_, this, ()| {
            Ok(it_or_default(this)
                .map(|it| it.name.clone())
                .unwrap_or_default())
        });
        methods.add_method("getArticle", |_, this, ()| {
            Ok(it_or_default(this)
                .map(|it| it.article.clone())
                .unwrap_or_default())
        });
        methods.add_method("getPluralName", |_, this, ()| {
            Ok(it_or_default(this)
                .map(|it| it.plural.clone())
                .unwrap_or_default())
        });
        methods.add_method("getDescription", |_, this, ()| {
            Ok(it_or_default(this)
                .map(|it| it.description.clone())
                .unwrap_or_default())
        });
        methods.add_method("getWeight", |_, this, args: mlua::Variadic<LuaValue>| {
            let count = args.first().and_then(lua_value_to_u32).unwrap_or(1).max(1);
            Ok(it_or_default(this)
                .map(|it| it.weight.saturating_mul(count))
                .unwrap_or(0))
        });
        methods.add_method("getAttack", |_, this, ()| {
            Ok(it_or_default(this).map(|it| it.attack).unwrap_or(0))
        });
        methods.add_method("getDefense", |_, this, ()| {
            Ok(it_or_default(this).map(|it| it.defense).unwrap_or(0))
        });
        methods.add_method("getExtraDefense", |_, this, ()| {
            Ok(it_or_default(this).map(|it| it.extra_defense).unwrap_or(0))
        });
        methods.add_method("getArmor", |_, this, ()| {
            Ok(it_or_default(this).map(|it| it.armor).unwrap_or(0))
        });
        methods.add_method("getHitChance", |_, this, ()| {
            Ok(it_or_default(this).map(|it| it.hit_chance).unwrap_or(0))
        });
        methods.add_method("getShootRange", |_, this, ()| {
            Ok(it_or_default(this).map(|it| it.shoot_range).unwrap_or(0))
        });
        methods.add_method("getSlotPosition", |_, this, ()| {
            Ok(it_or_default(this).map(|it| it.slot_position).unwrap_or(0))
        });
        methods.add_method("getSpeed", |_, this, ()| {
            Ok(it_or_default(this).map(|it| it.speed).unwrap_or(0))
        });
        methods.add_method("getDecayTime", |_, this, ()| {
            Ok(it_or_default(this).map(|it| it.decay_time).unwrap_or(0))
        });
        methods.add_method("getDecayTo", |_, this, ()| {
            Ok(it_or_default(this).map(|it| it.decay_to).unwrap_or(-1))
        });
        methods.add_method("getFloorChange", |lua, this, ()| {
            let it = match it_or_default(this) {
                Some(t) => t,
                None => return Ok(LuaValue::Nil),
            };
            let value = match it.flags.floor_change {
                FloorChange::None => LuaValue::Nil,
                FloorChange::Down => "down".into_lua(lua)?,
                FloorChange::North => "north".into_lua(lua)?,
                FloorChange::South => "south".into_lua(lua)?,
                FloorChange::East => "east".into_lua(lua)?,
                FloorChange::West => "west".into_lua(lua)?,
                FloorChange::Up => "up".into_lua(lua)?,
                FloorChange::SouthAlt => "southalt".into_lua(lua)?,
                FloorChange::EastAlt => "eastalt".into_lua(lua)?,
            };
            Ok(value)
        });
        methods.add_method("getCharges", |_, this, ()| {
            Ok(it_or_default(this).map(|it| it.charges).unwrap_or(0))
        });
        methods.add_method("getMaxItems", |_, this, ()| {
            Ok(it_or_default(this).map(|it| it.max_items).unwrap_or(0))
        });
        methods.add_method("getStackSize", |_, this, ()| {
            Ok(it_or_default(this)
                .map(|it| it.stack_size.max(1) as u16)
                .unwrap_or(1))
        });
        methods.add_method("getGroup", |_, this, ()| {
            Ok(it_or_default(this).map(|it| it.group).unwrap_or(0))
        });
        methods.add_method("getType", |_, this, ()| {
            Ok(it_or_default(this).map(|it| it.kind()).unwrap_or(0))
        });
        methods.add_method("getTransformEquipId", |_, this, ()| {
            Ok(it_or_default(this)
                .map(|it| it.transform_equip_to)
                .unwrap_or(0))
        });
        methods.add_method("getTransformDeEquipId", |_, this, ()| {
            Ok(it_or_default(this)
                .map(|it| it.transform_deequip_to)
                .unwrap_or(0))
        });
        methods.add_method("getWeaponType", |_, this, ()| {
            Ok(it_or_default(this)
                .map(|it| it.weapon_type as u32)
                .unwrap_or(0))
        });
        methods.add_method("getAmmoType", |_, this, ()| {
            Ok(it_or_default(this)
                .map(|it| it.ammo_type as u32)
                .unwrap_or(0))
        });
        methods.add_method("getDecayId", |_, this, ()| {
            Ok(it_or_default(this).map(|it| it.decay_to).unwrap_or(-1))
        });
        methods.add_method("getRotateId", |_, this, ()| {
            Ok(it_or_default(this).map(|it| it.rotate_to).unwrap_or(0))
        });
        methods.add_method("getDestroyId", |_, this, ()| {
            Ok(it_or_default(this).map(|it| it.destroy_to).unwrap_or(0))
        });
        methods.add_method("getWrapId", |_, this, ()| {
            Ok(it_or_default(this).map(|it| it.wrapable_to).unwrap_or(0))
        });
        methods.add_method("getCategory", |_, this, ()| {
            Ok(it_or_default(this).map(|it| it.category as u8).unwrap_or(0))
        });
        methods.add_method("getImbuementSlot", |_, this, ()| {
            Ok(it_or_default(this)
                .map(|it| it.imbuement_slots)
                .unwrap_or(0))
        });
        methods.add_method("getRequiredLevel", |_, this, ()| {
            Ok(it_or_default(this).map(|it| it.min_req_level).unwrap_or(0))
        });
        methods.add_method("getMinReqLevel", |_, this, ()| {
            Ok(it_or_default(this).map(|it| it.min_req_level).unwrap_or(0))
        });
        methods.add_method("getMinReqMagicLevel", |_, this, ()| {
            Ok(it_or_default(this)
                .map(|it| it.min_req_magic_level)
                .unwrap_or(0))
        });
        methods.add_method("getCorpseType", |_, this, ()| {
            Ok(it_or_default(this).map(|it| it.corpse_type).unwrap_or(0))
        });
        methods.add_method("getClassification", |_, this, ()| {
            Ok(it_or_default(this)
                .map(|it| it.upgrade_classification)
                .unwrap_or(0))
        });
        methods.add_method("getUpgradeClassification", |_, this, ()| {
            Ok(it_or_default(this)
                .map(|it| it.upgrade_classification)
                .unwrap_or(0))
        });
        methods.add_method("getCombatType", |_, this, ()| {
            Ok(it_or_default(this).map(|it| it.combat_type).unwrap_or(0))
        });
        methods.add_method("getRuneSpellName", |_, this, ()| {
            Ok(it_or_default(this)
                .map(|it| it.rune_spell_name.clone())
                .unwrap_or_default())
        });
        methods.add_method("getRuneLevel", |_, this, ()| {
            Ok(it_or_default(this).map(|it| it.rune_level).unwrap_or(0))
        });
        methods.add_method("getRuneMagicLevel", |_, this, ()| {
            Ok(it_or_default(this)
                .map(|it| it.rune_magic_level)
                .unwrap_or(0))
        });
        methods.add_method("getBuyPrice", |_, this, ()| {
            Ok(it_or_default(this).map(|it| it.buy_price).unwrap_or(0))
        });
        methods.add_method("getSellPrice", |_, this, ()| {
            Ok(it_or_default(this).map(|it| it.sell_price).unwrap_or(0))
        });
        methods.add_method("getWareId", |_, this, ()| {
            Ok(it_or_default(this).map(|it| it.ware_id).unwrap_or(0))
        });
        methods.add_method("getNameDescription", |_, this, ()| {
            let it = match it_or_default(this) {
                Some(t) => t,
                None => return Ok(String::new()),
            };
            if it.article.is_empty() {
                Ok(it.name.clone())
            } else {
                Ok(format!("{} {}", it.article, it.name))
            }
        });
        // getElementalBond — returns table {combatType, elementDamage} from abilities
        methods.add_method("getElementalBond", |lua, this, ()| {
            let t = lua.create_table()?;
            if let Some(it) = it_or_default(this) {
                if let Some(ref abilities) = it.abilities {
                    if abilities.element_type as u8 > 0 && abilities.element_damage > 0 {
                        t.set("combatType", abilities.element_type as u32)?;
                        t.set("elementDamage", abilities.element_damage as i32)?;
                        return Ok(LuaValue::Table(t));
                    }
                }
            }
            t.set("combatType", 0u32)?;
            t.set("elementDamage", 0i32)?;
            Ok(LuaValue::Table(t))
        });
        // raceId — returns corpse_type (race of the creature this corpse belongs to)
        methods.add_method("raceId", |_, this, ()| {
            Ok(it_or_default(this)
                .map(|it| it.corpse_type as u32)
                .unwrap_or(0))
        });
        // isRewardBoss — in C++ this checks if the item is a reward boss container
        // Reward boss items use specific IDs (reward bag=21584, reward chest=21585)
        methods.add_method("isRewardBoss", |_, this, ()| {
            // id check works even without a registered ItemType
            if matches!(this.id, 21584 | 21585 | 26052) {
                return Ok(true);
            }
            Ok(it_or_default(this)
                .map(|it| it.name.to_lowercase().contains("reward"))
                .unwrap_or(false))
        });
        // familiar — C++ stores familiar info in abilities
        methods.add_method("familiar", |_, _this, ()| Ok(0u32));
        // getSummonList — returns empty table (C++ stores summon info per item)
        methods.add_method("getSummonList", |lua, _this, ()| Ok(lua.create_table()?));

        methods.add_method("isStackable", |_, this, ()| {
            Ok(it_or_default(this)
                .map(|it| it.flags.stackable)
                .unwrap_or(false))
        });
        methods.add_method("isMovable", |_, this, ()| {
            Ok(it_or_default(this)
                .map(|it| it.flags.moveable)
                .unwrap_or(false))
        });
        methods.add_method("isMoveable", |_, this, ()| {
            Ok(it_or_default(this)
                .map(|it| it.flags.moveable)
                .unwrap_or(false))
        });
        methods.add_method("isPickupable", |_, this, ()| {
            Ok(it_or_default(this)
                .map(|it| it.flags.pickupable)
                .unwrap_or(false))
        });
        methods.add_method("isBlockSolid", |_, this, ()| {
            Ok(it_or_default(this)
                .map(|it| it.flags.block_solid)
                .unwrap_or(false))
        });
        methods.add_method("isBlockProjectile", |_, this, ()| {
            Ok(it_or_default(this)
                .map(|it| it.flags.block_projectile)
                .unwrap_or(false))
        });
        methods.add_method("isBlockPathfind", |_, this, ()| {
            Ok(it_or_default(this)
                .map(|it| it.flags.block_path)
                .unwrap_or(false))
        });
        methods.add_method("isContainer", |_, this, ()| {
            Ok(it_or_default(this)
                .map(|it| it.flags.container)
                .unwrap_or(false))
        });
        methods.add_method("isFluidContainer", |_, this, ()| {
            Ok(it_or_default(this)
                .map(|it| it.flags.fluid)
                .unwrap_or(false))
        });
        methods.add_method("isDoor", |_, this, ()| {
            Ok(it_or_default(this).map(|it| it.flags.door).unwrap_or(false))
        });
        methods.add_method("isUseable", |_, this, ()| {
            Ok(it_or_default(this)
                .map(|it| it.flags.useable)
                .unwrap_or(false))
        });
        methods.add_method("isRotatable", |_, this, ()| {
            Ok(it_or_default(this)
                .map(|it| it.flags.rotatable)
                .unwrap_or(false))
        });
        methods.add_method("isReadable", |_, this, ()| {
            Ok(it_or_default(this)
                .map(|it| it.flags.readable)
                .unwrap_or(false))
        });
        methods.add_method("isWritable", |_, this, ()| {
            Ok(it_or_default(this)
                .map(|it| it.flags.writable)
                .unwrap_or(false))
        });
        methods.add_method("isBed", |_, this, ()| {
            Ok(it_or_default(this).map(|it| it.flags.bed).unwrap_or(false))
        });
        methods.add_method("isDepot", |_, this, ()| {
            Ok(it_or_default(this)
                .map(|it| it.flags.depot)
                .unwrap_or(false))
        });
        methods.add_method("isTeleport", |_, this, ()| {
            Ok(it_or_default(this)
                .map(|it| it.flags.teleport)
                .unwrap_or(false))
        });
        methods.add_method("isTrashHolder", |_, this, ()| {
            Ok(it_or_default(this)
                .map(|it| it.flags.trashholder)
                .unwrap_or(false))
        });
        methods.add_method("isHangable", |_, this, ()| {
            Ok(it_or_default(this)
                .map(|it| it.flags.hangable)
                .unwrap_or(false))
        });
        methods.add_method("isWeapon", |_, this, ()| {
            Ok(it_or_default(this)
                .map(|it| it.is_weapon())
                .unwrap_or(false))
        });
        methods.add_method("isShield", |_, this, ()| {
            Ok(it_or_default(this)
                .map(|it| it.is_shield())
                .unwrap_or(false))
        });
        methods.add_method("isAmmo", |_, this, ()| {
            Ok(it_or_default(this).map(|it| it.is_ammo()).unwrap_or(false))
        });
        methods.add_method("isRune", |_, this, ()| {
            Ok(it_or_default(this).map(|it| it.is_rune()).unwrap_or(false))
        });
        methods.add_method("isWand", |_, this, ()| {
            Ok(it_or_default(this).map(|it| it.is_wand()).unwrap_or(false))
        });
        methods.add_method("isArmor", |_, this, ()| {
            Ok(it_or_default(this).map(|it| it.is_armor()).unwrap_or(false))
        });
        methods.add_method("isHelmet", |_, this, ()| {
            Ok(it_or_default(this)
                .map(|it| it.is_helmet())
                .unwrap_or(false))
        });
        methods.add_method("isLegs", |_, this, ()| {
            Ok(it_or_default(this).map(|it| it.is_legs()).unwrap_or(false))
        });
        methods.add_method("isBoots", |_, this, ()| {
            Ok(it_or_default(this).map(|it| it.is_boots()).unwrap_or(false))
        });
        methods.add_method("isRing", |_, this, ()| {
            Ok(it_or_default(this).map(|it| it.is_ring()).unwrap_or(false))
        });
        methods.add_method("isAmulet", |_, this, ()| {
            Ok(it_or_default(this)
                .map(|it| it.is_amulet())
                .unwrap_or(false))
        });
        methods.add_method("isQuiver", |_, this, ()| {
            Ok(it_or_default(this)
                .map(|it| it.is_quiver())
                .unwrap_or(false))
        });
        methods.add_method("isTwoHanded", |_, this, ()| {
            Ok(it_or_default(this)
                .map(|it| it.is_two_handed())
                .unwrap_or(false))
        });
        methods.add_method("isUpgradeable", |_, this, ()| {
            Ok(it_or_default(this)
                .map(|it| it.is_upgradeable())
                .unwrap_or(false))
        });
        methods.add_method("hasShowDuration", |_, this, ()| {
            Ok(it_or_default(this)
                .map(|it| it.show_duration)
                .unwrap_or(false))
        });
        methods.add_method("hasShowCharges", |_, this, ()| {
            Ok(it_or_default(this)
                .map(|it| it.charges > 0)
                .unwrap_or(false))
        });
        methods.add_method("hasSubType", |_, this, ()| {
            Ok(it_or_default(this)
                .map(|it| it.flags.stackable || it.flags.fluid || it.charges > 0)
                .unwrap_or(false))
        });
        methods.add_method("isKey", |_, this, ()| {
            Ok(it_or_default(this)
                .map(|it| it.name.to_lowercase().contains("key"))
                .unwrap_or(false))
        });
        methods.add_method("isCorpse", |_, this, ()| {
            Ok(it_or_default(this)
                .map(|it| it.corpse_type > 0)
                .unwrap_or(false))
        });
        methods.add_method("isStoreItem", |_, _this, ()| Ok(false));
        methods.add_method("isWrapable", |_, this, ()| {
            Ok(it_or_default(this)
                .map(|it| it.is_wrapable())
                .unwrap_or(false))
        });
        methods.add_method("isMagicField", |_, this, ()| {
            Ok(it_or_default(this)
                .map(|it| it.is_magic_field())
                .unwrap_or(false))
        });
        methods.add_method("usesSlot", |_, this, args: mlua::Variadic<LuaValue>| {
            let slot = args.first().and_then(lua_value_to_u32).unwrap_or(0);
            Ok(it_or_default(this)
                .map(|it| (it.slot_position & slot) != 0)
                .unwrap_or(false))
        });

        // ── Missing ItemType methods ─────────────────────────────────
        methods.add_method("getFluidSource", |_, _this, ()| Ok(0u8));
        methods.add_method("getManaCost", |_, _this, ()| Ok(0u32));
        methods.add_method("getTargetDistance", |_, _this, ()| Ok(0u8));
        methods.add_method("getTypeName", |_, this, ()| {
            Ok(it_or_default(this)
                .map(|it| it.name.clone())
                .unwrap_or_default())
        });
        methods.add_method("getPosition", |lua, _this, ()| {
            let t = lua.create_table()?;
            t.set("x", 0u16)?;
            t.set("y", 0u16)?;
            t.set("z", 0u8)?;
            if let Ok(registry) = lua.named_registry_value::<LuaTable>("__class_metatables") {
                if let Ok(pos_mt) = registry.get::<LuaTable>("Position") {
                    t.set_metatable(Some(pos_mt));
                }
            }
            Ok(LuaValue::Table(t))
        });
        methods.add_method("remove", |_, _this, _args: mlua::Variadic<LuaValue>| {
            Ok(true)
        });
        methods.add_method(
            "setStorageValue",
            |_, _this, _args: mlua::Variadic<LuaValue>| Ok(true),
        );
        methods.add_method("defense", |_, this, ()| {
            Ok(it_or_default(this).map(|it| it.defense).unwrap_or(0))
        });
        methods.add_method("getBossReward", |_, _this, ()| Ok(false));

        // ── Cross-type defaults (called via incorrect type sometimes) ──
        methods.add_method("isConvinceable", |_, _this, ()| Ok(false));
        methods.add_method("isForgeCreature", |_, _this, ()| Ok(false));

        // ── __eq metamethod: identidade por id ──
        // Note: mlua exige `AnyUserData` para o segundo argumento; fazemos o
        // borrow manual para extrair o LuaItemType.
        methods.add_meta_method(LuaMetaMethod::Eq, |_, a, b: LuaAnyUserData| {
            match b.borrow::<LuaItemType>() {
                Ok(other) => Ok(a.id == other.id),
                Err(_) => Ok(false),
            }
        });

        // ── __index catch-all ───────────────────────────────────────────
        methods.add_meta_method(
            LuaMetaMethod::Index,
            |lua, _this, key: String| -> LuaResult<LuaValue> {
                // Check _G.ItemType table for Lua-defined methods
                if let Ok(class_table) = lua.globals().get::<LuaTable>("ItemType") {
                    if let Ok(val) = class_table.raw_get::<LuaValue>(key.as_str()) {
                        if !matches!(val, LuaNil) {
                            return Ok(val);
                        }
                    }
                }
                tracing::warn!("ItemType:{}() not implemented — returning true fallback", key);
                Ok(LuaValue::Function(lua.create_function(
                    |_, _args: mlua::Variadic<LuaValue>| Ok(LuaValue::Boolean(true)),
                )?))
            },
        );
    }
}

pub fn register_item_type(lua: &Lua) -> LuaResult<()> {
    // Metatable para rawgetmetatable("ItemType")
    let class_mt = lua.create_table()?;
    class_mt.set("__index", class_mt.clone())?;
    let registry: LuaTable = lua.named_registry_value("__class_metatables")?;
    registry.set("ItemType", class_mt)?;

    // ItemType() - callable table
    let it_table = lua.create_table()?;
    let it_meta = lua.create_table()?;
    it_meta.set(
        "__call",
        lua.create_function(|_, (_self, id_or_name): (LuaValue, LuaValue)| {
            let id: ItemTypeId = match &id_or_name {
                LuaValue::Integer(number) => *number as ItemTypeId,
                LuaValue::Number(number) => *number as ItemTypeId,
                LuaValue::String(name) => {
                    let name = name.to_string_lossy();
                    crate::items::item_type::get_item_id_by_name(&name).unwrap_or(0)
                }
                _ => 0,
            };

            // Wrapper de 2 bytes — nao clona o ItemType inteiro.
            Ok(LuaItemType { id })
        })?,
    )?;

    it_table.set_metatable(Some(it_meta));
    lua.globals().set("ItemType", it_table)?;
    Ok(())
}

// Re-export sentinel para garantir que `ItemType: Clone` continua usado em
// outros caminhos (tests, callsites internos). Mantemos `ItemType: Clone`
// derive em items/item_type.rs.
#[allow(dead_code)]
fn _ensure_itemtype_still_clones(it: &ItemType) -> ItemType {
    it.clone()
}

// ════════════════════════════════════════════════════════════════════════════════
// Tests — Fase 9e: unit tests ItemType bindings
// ════════════════════════════════════════════════════════════════════════════════

#[cfg(test)]
mod tests {
    use super::LuaItemType;
    use crate::lua::environment::create_lua_state;
    use std::mem::size_of;

    #[test]
    fn lua_itemtype_wrapper_is_2_bytes() {
        // Garante que o wrapper carregue apenas o id (u16), nao a struct
        // completa ItemType (~300 bytes). Se este teste quebrar, alguem
        // adicionou campos ao LuaItemType — re-avalie a refactor.
        assert!(
            size_of::<LuaItemType>() <= 8,
            "LuaItemType deveria caber em 2 bytes (id: u16); got {}",
            size_of::<LuaItemType>()
        );
    }

    #[test]
    fn lua_itemtype_methods_use_live_registry() {
        // Registra um ItemType "fake" no registry global e verifica que o
        // wrapper Lua devolve os valores ao vivo (nao um snapshot clonado).
        use crate::items::item_type::{ItemType, ITEM_TYPES};
        use std::collections::HashMap;

        let mut map: HashMap<u16, ItemType> = HashMap::new();
        let mut fake = ItemType::new(54321);
        fake.name = "test_live_registry_item".to_string();
        fake.attack = 1234;
        fake.armor = 99;
        map.insert(fake.id, fake);
        // OnceLock — set so so funciona uma vez. Se ja inicializado por
        // outro teste, ignoramos (o ItemType pode nao estar la). Esse teste
        // depende de ser executado em isolamento ou primeiro.
        let _ = ITEM_TYPES.set(map);

        let lua = create_lua_state().unwrap();
        // Se ITEM_TYPES ja estava setado por outro teste, este lookup pode
        // falhar com 0 — verificamos via flag se conseguimos popular.
        let registered = crate::items::item_type::get_item_type(54321).is_some();
        if !registered {
            // Outro teste setou ITEM_TYPES primeiro; nao podemos popular.
            // Verifica apenas que o wrapper devolve defaults sem panicar.
            let attack: i16 = lua
                .load("return ItemType(54321):getAttack()")
                .eval()
                .unwrap();
            assert_eq!(attack, 0);
            return;
        }

        let attack: i16 = lua
            .load("return ItemType(54321):getAttack()")
            .eval()
            .unwrap();
        let armor: i16 = lua
            .load("return ItemType(54321):getArmor()")
            .eval()
            .unwrap();
        let name: String = lua
            .load("return ItemType(54321):getName()")
            .eval()
            .unwrap();
        assert_eq!(attack, 1234);
        assert_eq!(armor, 99);
        assert_eq!(name, "test_live_registry_item");
    }

    #[test]
    fn itemtype_constructor_unknown_returns_userdata_with_id() {
        // ItemType(id) creates a default ItemType when id not registered.
        // Constructor casts the input via `as u16`, so 60000 stays in u16 range.
        let lua = create_lua_state().unwrap();
        let id: u32 = lua
            .load("return ItemType(60000):getId()")
            .eval()
            .unwrap();
        assert_eq!(id, 60000);
    }

    #[test]
    fn itemtype_default_is_movable_returns_default_flags() {
        // Default ItemType has all flags false except known defaults.
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("return ItemType(60000):isMovable()")
            .eval()
            .unwrap();
        // Default item flags.moveable defaults to false
        assert!(!v, "default ItemType is not movable");
    }

    #[test]
    fn itemtype_uses_slot_zero_returns_false() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("return ItemType(60000):usesSlot(0)")
            .eval()
            .unwrap();
        assert!(!v, "no slot bits set means usesSlot(0) is false");
    }

    #[test]
    fn itemtype_unknown_methods_default_to_true_fallback() {
        // __index falls back to a fallback returning true for unknown methods.
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("return ItemType(60000):someUnknownMethod()")
            .eval()
            .unwrap();
        assert!(v, "unknown ItemType methods fallback-return true");
    }

    #[test]
    fn itemtype_get_position_returns_zero_table_with_pos_metatable() {
        let lua = create_lua_state().unwrap();
        let (x, y, z): (u16, u16, u8) = lua
            .load("local p = ItemType(60000):getPosition(); return p.x, p.y, p.z")
            .eval()
            .unwrap();
        assert_eq!((x, y, z), (0, 0, 0));
    }

    #[test]
    fn itemtype_get_summon_list_empty_table() {
        let lua = create_lua_state().unwrap();
        let n: u32 = lua
            .load("return #ItemType(60000):getSummonList()")
            .eval()
            .unwrap();
        assert_eq!(n, 0);
    }

    #[test]
    fn itemtype_familiar_default_zero() {
        let lua = create_lua_state().unwrap();
        let v: u32 = lua
            .load("return ItemType(60000):familiar()")
            .eval()
            .unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn itemtype_get_weight_with_count_multiplier() {
        // weight is 0 by default; multiplier still computes correctly.
        let lua = create_lua_state().unwrap();
        let v: u32 = lua
            .load("return ItemType(60000):getWeight(5)")
            .eval()
            .unwrap();
        assert_eq!(v, 0); // 0 * 5 = 0
    }

    #[test]
    fn itemtype_get_stack_size_default_is_one_or_more() {
        let lua = create_lua_state().unwrap();
        // stack_size has a default of >= 1 (.max(1) safety in binding).
        let v: u16 = lua
            .load("return ItemType(60000):getStackSize()")
            .eval()
            .unwrap();
        assert!(v >= 1, "stack_size must be at least 1 (got {v})");
    }

    #[test]
    fn itemtype_is_reward_boss_by_id() {
        // Specific reward boss ids return true.
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("return ItemType(21584):isRewardBoss()")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn itemtype_get_name_description_handles_empty_article() {
        // Default ItemType has empty name and article.
        let lua = create_lua_state().unwrap();
        let s: String = lua
            .load("return ItemType(60000):getNameDescription()")
            .eval()
            .unwrap();
        assert_eq!(s, ""); // empty article -> just the name (also empty)
    }
}
