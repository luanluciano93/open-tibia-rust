//! Weekly Tasks static configuration loader.
//!
//! Maps to C++ `IOWeeklyTasks::initializeDeliveryItems` +
//! `IOWeeklyTasks::initializeShopOffers`. C++ reads from the global Lua
//! tables `WEEKLY_DELIVERY_ITEMS` and `HUNT_TASK_SHOP_OFFERS` (defined by
//! the datapack scripts in `data/scripts/lib/`).
//!
//! In Rust we keep the same source of truth (the datapack Lua tables), but
//! since Lua scripts may not be loaded in unit tests / startup edge cases,
//! we ship a small fallback set of delivery items so `compute_reward_payload`
//! and unit tests can run without the full Lua VM.
//!
//! The shop offers are entirely Lua-defined (the C++ loader has zero
//! hardcoded fallback). We mirror that behavior — the registry stays empty
//! until populated by the runtime binding (see Lua functions module).

use std::sync::RwLock;

/// A single delivery item definition (mirrors C++ `DeliveryItemDef`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeliveryItemDef {
    pub item_id: u16,
    pub count: u16,
}

/// Hunting Task Shop offer types (C++ `HuntingTaskShopOfferType_t`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum HuntingTaskShopOfferType {
    Item = 0,
    Mount = 1,
    Outfit = 2,
    ItemDouble = 3,
    BonusPromotion = 4,
    WeeklyExpansion = 5,
}

impl HuntingTaskShopOfferType {
    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Mount,
            2 => Self::Outfit,
            3 => Self::ItemDouble,
            4 => Self::BonusPromotion,
            5 => Self::WeeklyExpansion,
            _ => Self::Item,
        }
    }
}

/// A single Hunting Task Shop offer (C++ `HuntingTaskShopOffer`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HuntingTaskShopOffer {
    pub offer_type: HuntingTaskShopOfferType,
    pub name: String,
    pub description: String,
    pub looktype_or_item_id: u32,
    /// Only meaningful for `Outfit` offers.
    pub addon: u8,
    /// Only meaningful for `ItemDouble` offers.
    pub item_id2: u32,
    /// Price in hunting task points.
    pub price: u32,
}

/// Global delivery item registry (set once at startup, R/O thereafter).
static DELIVERY_ITEMS: RwLock<Vec<DeliveryItemDef>> = RwLock::new(Vec::new());

/// Global shop offer registry (set once at startup, R/O thereafter).
static SHOP_OFFERS: RwLock<Vec<HuntingTaskShopOffer>> = RwLock::new(Vec::new());

/// Global weekly reset timestamp (Unix seconds). 0 until set.
static GLOBAL_RESET_TIMESTAMP: RwLock<u64> = RwLock::new(0);

/// Populate the delivery item registry from a slice (replaces previous
/// contents). Mirrors C++ `IOWeeklyTasks::initializeDeliveryItems`.
pub fn set_delivery_items(items: Vec<DeliveryItemDef>) {
    if let Ok(mut w) = DELIVERY_ITEMS.write() {
        *w = items.into_iter().filter(|d| d.item_id > 0 && d.count > 0).collect();
    }
}

/// Read-only snapshot of the delivery item registry. If empty, returns the
/// hardcoded fallback (a 12-item set drawn from the canonical Tibia delivery
/// list — see `data/scripts/lib/task_board_delivery_items.lua`).
pub fn delivery_items() -> Vec<DeliveryItemDef> {
    if let Ok(r) = DELIVERY_ITEMS.read() {
        if !r.is_empty() {
            return r.clone();
        }
    }
    fallback_delivery_items()
}

/// Hardcoded fallback drawn from `task_board_delivery_items.lua` (subset).
/// Used when the Lua datapack hasn't been initialized (test/CI builds).
pub fn fallback_delivery_items() -> Vec<DeliveryItemDef> {
    vec![
        DeliveryItemDef { item_id: 811, count: 20 }, // Terra Mantle
        DeliveryItemDef { item_id: 813, count: 20 }, // Terra Boots
        DeliveryItemDef { item_id: 818, count: 20 }, // Magma Boots
        DeliveryItemDef { item_id: 819, count: 20 }, // Glacier Shoes
        DeliveryItemDef { item_id: 820, count: 20 }, // Lightning Boots
        DeliveryItemDef { item_id: 821, count: 20 }, // Magma Legs
        DeliveryItemDef { item_id: 824, count: 20 }, // Glacier Robe
        DeliveryItemDef { item_id: 825, count: 20 }, // Lightning Robe
        DeliveryItemDef { item_id: 826, count: 20 }, // Magma Coat
        DeliveryItemDef { item_id: 3234, count: 50 }, // Cookbook
        DeliveryItemDef { item_id: 3269, count: 20 }, // Halberd
        DeliveryItemDef { item_id: 3275, count: 20 }, // Double Axe
    ]
}

/// Populate the shop offer registry. Mirrors C++ `initializeShopOffers`.
pub fn set_shop_offers(offers: Vec<HuntingTaskShopOffer>) {
    if let Ok(mut w) = SHOP_OFFERS.write() {
        *w = offers;
    }
}

/// Read-only snapshot of the shop offer registry.
pub fn shop_offers() -> Vec<HuntingTaskShopOffer> {
    SHOP_OFFERS.read().map(|r| r.clone()).unwrap_or_default()
}

/// Set the global weekly reset timestamp.
pub fn set_reset_timestamp(ts: u64) {
    if let Ok(mut w) = GLOBAL_RESET_TIMESTAMP.write() {
        *w = ts;
    }
}

/// Get the global weekly reset timestamp (0 if not initialized).
pub fn reset_timestamp() -> u64 {
    GLOBAL_RESET_TIMESTAMP.read().map(|r| *r).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fallback_has_at_least_normal_count() {
        // Need at least WEEKLY_DELIVERY_TASKS_NORMAL (=6) items to fill a non-expansion week.
        assert!(fallback_delivery_items().len() >= 6);
        for d in fallback_delivery_items() {
            assert!(d.item_id > 0);
            assert!(d.count > 0);
        }
    }

    #[test]
    fn delivery_items_overrides_fallback_when_set() {
        set_delivery_items(vec![DeliveryItemDef { item_id: 999, count: 1 }]);
        let items = delivery_items();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].item_id, 999);
        // Reset for other tests.
        set_delivery_items(Vec::new());
        let items2 = delivery_items();
        assert!(items2.len() >= 6); // back to fallback
    }

    #[test]
    fn shop_offers_round_trip() {
        let offers = vec![HuntingTaskShopOffer {
            offer_type: HuntingTaskShopOfferType::Item,
            name: "Test".into(),
            description: "Desc".into(),
            looktype_or_item_id: 3043,
            addon: 0,
            item_id2: 0,
            price: 500,
        }];
        set_shop_offers(offers.clone());
        assert_eq!(shop_offers(), offers);
        set_shop_offers(Vec::new());
    }

    #[test]
    fn reset_timestamp_round_trip() {
        set_reset_timestamp(1_704_067_200);
        assert_eq!(reset_timestamp(), 1_704_067_200);
        set_reset_timestamp(0);
    }

    #[test]
    fn offer_type_from_u8_clamps_unknown() {
        assert_eq!(HuntingTaskShopOfferType::from_u8(0), HuntingTaskShopOfferType::Item);
        assert_eq!(HuntingTaskShopOfferType::from_u8(5), HuntingTaskShopOfferType::WeeklyExpansion);
        assert_eq!(HuntingTaskShopOfferType::from_u8(99), HuntingTaskShopOfferType::Item);
    }
}
