//! Prices of the item tiers, by item classification.
//!
//! Filled by `data/scripts/systems/item_tiers.lua` (C++ `ItemClassification`).

use std::collections::BTreeMap;
use std::sync::RwLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TierPrices {
    pub cores: u8,
    pub regular: u64,
    pub convergence_fusion: u64,
    pub convergence_transfer: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemClassification {
    pub id: u8,
    pub tiers: BTreeMap<u8, TierPrices>,
}

static CLASSIFICATIONS: RwLock<Vec<ItemClassification>> = RwLock::new(Vec::new());

pub fn set_tier(classification: u8, tier: u8, prices: TierPrices) {
    let mut all = CLASSIFICATIONS.write().unwrap_or_else(|poisoned| poisoned.into_inner());
    match all.iter_mut().find(|known| known.id == classification) {
        Some(known) => {
            known.tiers.insert(tier, prices);
        }
        None => all.push(ItemClassification { id: classification, tiers: [(tier, prices)].into() }),
    }
}

pub fn all() -> Vec<ItemClassification> {
    CLASSIFICATIONS.read().unwrap_or_else(|poisoned| poisoned.into_inner()).clone()
}

pub fn tier_prices(classification: u8, tier: u8) -> Option<TierPrices> {
    let all = CLASSIFICATIONS.read().unwrap_or_else(|poisoned| poisoned.into_inner());
    all.iter().find(|known| known.id == classification)?.tiers.get(&tier).copied()
}
