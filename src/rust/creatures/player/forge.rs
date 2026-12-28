//! Rules of the exaltation forge: what may be fused or transferred, what it
//! costs and what comes out.
//!
//! C++ side: `Player::forgeFuseItems`, `Player::forgeTransferItemTier`,
//! `Player::registerForgeHistoryDescription`, `Player::getForgeItemFromId` and
//! the item lists of `ProtocolGame::sendOpenForge`.

use crate::creatures::player::carried::visit;
use crate::creatures::player::Player;
use crate::enums::item::ForgeAction;
use crate::items::classification::{tier_prices, TierPrices};
use crate::items::item::Item;
use crate::items::item_type::{get_item_type, ItemType};
use std::collections::BTreeMap;

/// Only this classification has convergence and goes past its own number.
const TOP_CLASSIFICATION: u8 = 4;

#[derive(Debug, Clone, Default)]
pub struct PlayerForge {
    pub dust: u64,
    pub dust_limit: u64,
    /// Oldest first. Read from the database the first time it is needed.
    pub history: Option<Vec<ForgeRecord>>,
    pub window_sent_ms: u64,
}

/// A line of the history window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForgeRecord {
    pub action: ForgeAction,
    pub description: String,
    pub created_at: u64,
    pub success: bool,
    pub bonus: u8,
}

/// `id -> tier -> count`, in the order the packets send them.
pub type TierCounts = BTreeMap<u16, BTreeMap<u8, u16>>;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct ForgeLists {
    pub fusion: Vec<(u16, u8, u16)>,
    /// One group for each body slot.
    pub convergence_fusion: Vec<Vec<(u16, u8, u16)>>,
    /// Donor, its tiers and the items that may receive one of them.
    pub transfer: Vec<(u16, Vec<(u8, u16)>, Vec<(u16, u16)>)>,
    pub convergence_transfer: Vec<(Vec<(u16, u8, u16)>, Vec<(u16, u16)>)>,
}

fn max_config_tier() -> u8 {
    crate::config::get_unsigned("forgeMaxItemTier").min(u64::from(u8::MAX)) as u8
}

fn max_tier(classification: u8, config_tier: u8) -> u8 {
    if classification == TOP_CLASSIFICATION { config_tier } else { classification }
}

/// Body slot for comparing two items: the weapons are one group, no matter
/// how many hands they take.
fn body_slot(it: &ItemType) -> u32 {
    if it.is_two_handed() { ItemType::SLOTP_HAND } else { it.slot_position }
}

fn is_forgeable(item: &Item) -> bool {
    !item.has_imbuements()
}

/// Whether two items of `tier` may be fused.
pub fn fusion_allowed(first: &ItemType, second: &ItemType, tier: u8, convergence: bool) -> bool {
    let classification = first.upgrade_classification;
    if classification == 0 || tier >= max_tier(classification, max_config_tier()) {
        return false;
    }
    if convergence {
        classification == TOP_CLASSIFICATION
            && second.upgrade_classification == TOP_CLASSIFICATION
            && body_slot(first) == body_slot(second)
    } else {
        first.id == second.id
    }
}

/// Tier that the receiver gets, when the transfer is allowed.
pub fn transfer_result(donor: &ItemType, receiver: &ItemType, tier: u8, convergence: bool) -> Option<u8> {
    let least = if convergence { 1 } else { 2 };
    if tier < least {
        return None;
    }
    let result = if convergence { tier } else { tier - 1 };
    let classification = donor.upgrade_classification;
    let allowed = classification != 0
        && receiver.upgrade_classification == classification
        && result <= max_tier(classification, max_config_tier())
        && if convergence {
            classification == TOP_CLASSIFICATION
        } else {
            body_slot(donor) == body_slot(receiver)
        };
    allowed.then_some(result)
}

/// C++ `forgeBonus`, for a number from 0 to 10000.
pub fn bonus_for(number: u32) -> u8 {
    match number {
        ..7400 => 0,
        // Dust, cores and gold not consumed.
        ..9000 => 1,
        ..9500 => 2,
        ..9525 => 3,
        // Second item kept with a tier less, the same or one more.
        ..9550 => 4,
        ..9950 => 5,
        ..9975 => 6,
        // Two tiers at once.
        _ => 7,
    }
}

/// What the dice decided about a fusion.
#[derive(Debug, Clone, Copy)]
pub struct FusionRoll {
    pub success: bool,
    /// Only matters without success.
    pub tier_lost: bool,
    pub bonus: u8,
}

/// Outcome of a fusion: what comes back in the chest and what it costs.
#[derive(Debug, PartialEq, Eq)]
pub struct Fusion {
    /// Tier of the first item and, if it was not consumed, of the second.
    pub first_tier: u8,
    pub second_tier: Option<u8>,
    pub dust: u64,
    pub cores: u8,
    pub gold: u64,
    pub success: bool,
    pub bonus: u8,
}

pub fn resolve_fusion(
    tier: u8,
    classification: u8,
    convergence: bool,
    roll: FusionRoll,
    dust: u64,
    cores: u8,
    prices: TierPrices,
) -> Fusion {
    if convergence {
        return Fusion {
            first_tier: tier + 1,
            second_tier: None,
            dust,
            cores: 0,
            gold: prices.convergence_fusion,
            success: true,
            bonus: 0,
        };
    }
    if !roll.success {
        return Fusion {
            first_tier: tier,
            second_tier: if roll.tier_lost { tier.checked_sub(1) } else { Some(tier) },
            dust,
            cores,
            gold: prices.regular,
            success: false,
            bonus: if roll.tier_lost { 0 } else { 8 },
        };
    }
    let bonus = roll.bonus;
    let two_tiers = bonus == 7 && tier + 2 <= classification;
    Fusion {
        first_tier: if two_tiers { tier + 2 } else { tier + 1 },
        second_tier: match bonus {
            4 => Some(tier.saturating_sub(1)),
            5 => Some(tier),
            6 => Some(tier + 1),
            _ => None,
        },
        dust: if bonus == 1 { 0 } else { dust },
        cores: if bonus == 2 { 0 } else { cores },
        gold: if bonus == 3 { 0 } else { prices.regular },
        success: true,
        bonus,
    }
}

/// C++ `formatPrice` with a space: 25000 is "25 k", 8000000 is "8 kk".
fn format_price(price: u64) -> String {
    let digits: String = price.to_string().chars().rev().collect();
    let short: String = digits.replace("000", "k").chars().rev().collect();
    short.replacen('k', " k", 1)
}

fn partners(kind: &str, it: &ItemType, tier: u8) -> String {
    let item = format!("{} {}, tier {tier}", it.article, it.name);
    format!("{kind} partners:<ul> <li>First item: {item}</li><li>Second item: {item}</li></ul><br>")
}

fn outcome(success: bool, convergence: bool) -> String {
    let result = if success { "Successful" } else { "Unsuccessful" };
    format!("{result}{} <br><br>", if convergence { " (convergence)" } else { "" })
}

pub fn describe_fusion(it: &ItemType, tier: u8, convergence: bool, fusion: &Fusion) -> String {
    let first = if fusion.success { "tier + 1" } else { "unchanged" };
    // A bonus that keeps the second item is not told here either.
    let second = match fusion {
        _ if fusion.bonus == 8 => "unchanged",
        _ if fusion.success || tier == 0 => "consumed",
        _ => "tier - 1",
    };
    format!(
        "{}{}Result:<ul> <li>First item: {first}</li><li>Second item: {second}</li></ul><br>\
         Invested:<ul><li>{} cores</li><li>{} dust</li><li>{} gold</li></ul>",
        outcome(fusion.success, convergence),
        partners("Fusion", it, tier),
        fusion.cores,
        fusion.dust,
        format_price(fusion.gold),
    )
}

/// The client text of Crystal, which only tells the donor and has the cores
/// and the dust fixed.
pub fn describe_transfer(donor: &ItemType, tier: u8, convergence: bool, gold: u64) -> String {
    let item = format!("{} {}, tier {tier}", donor.article, donor.name);
    let second = format!("{} {}, {tier}", donor.article, donor.name);
    format!(
        "{}{}Result:<ul> <li>First item: {item}</li><li>Second item: {second}</li></ul><br>\
         Invested:<ul><li>1 cores</li><li>100 dust</li><li>{} gold</li></ul>",
        outcome(true, convergence),
        partners("Transfer", donor, tier),
        format_price(gold),
    )
}

fn count_item(map: &mut TierCounts, item: &Item) {
    let count = map.entry(item.type_id).or_default().entry(item.tier).or_default();
    *count = count.saturating_add(item.count.max(1));
}

fn flatten(map: &TierCounts, keep: impl Fn(u8, u16) -> bool) -> Vec<(u16, u8, u16)> {
    map.iter()
        .flat_map(|(&id, tiers)| tiers.iter().map(move |(&tier, &count)| (id, tier, count)))
        .filter(|&(_, tier, count)| keep(tier, count))
        .collect()
}

impl Player {
    /// Items inside the containers; what the player wears never goes in the
    /// forge.
    fn visit_unequipped(&self, visitor: &mut impl FnMut(&Item)) {
        for item in self.inventory.iter().skip(1).flatten() {
            if let Some(container) = &item.container {
                visit(container.items.iter(), visitor);
            }
        }
    }

    pub fn forge_item_count(&self, item_id: u16, tier: u8) -> u32 {
        let mut count = 0;
        self.visit_unequipped(&mut |item| {
            count += u32::from(item.type_id == item_id && item.tier == tier && is_forgeable(item));
        });
        count
    }

    /// Both items of a fusion, or none when one is missing.
    pub fn has_fusion_items(&self, first: u16, second: u16, tier: u8) -> bool {
        let needed = if first == second { 2 } else { 1 };
        self.forge_item_count(first, tier) >= needed && self.forge_item_count(second, tier) >= 1
    }

    pub fn take_forge_item(&mut self, item_id: u16, tier: u8) -> bool {
        fn take(items: &mut Vec<Item>, matches: &impl Fn(&Item) -> bool) -> bool {
            if let Some(index) = items.iter().position(matches) {
                items.remove(index);
                return true;
            }
            let mut containers = items.iter_mut().filter_map(|item| item.container.as_deref_mut());
            containers.any(|container| take(&mut container.items, matches))
        }
        let matches = |item: &Item| item.type_id == item_id && item.tier == tier && is_forgeable(item);
        self.change_held(|player| {
            let mut worn = player.inventory.iter_mut().skip(1).flatten();
            worn.any(|item| {
                let container = item.container.as_deref_mut();
                container.is_some_and(|container| take(&mut container.items, &matches))
            })
        })
    }

    /// Units carried and in the stash.
    pub fn owned_count(&self, item_id: u16) -> u32 {
        self.carried_item_count(item_id).saturating_add(self.get_stash_item_count(item_id))
    }

    /// C++ `Player::removeItemCountById`: carried first, the stash after.
    pub fn remove_owned(&mut self, item_id: u16, amount: u32) -> bool {
        if self.owned_count(item_id) < amount {
            return false;
        }
        let carried = self.carried_item_count(item_id).min(amount);
        self.remove_carried_items(item_id, carried)
            && (carried == amount || self.withdraw_item(item_id, amount - carried))
    }

    /// Lists of the forge window (C++ `ProtocolGame::sendOpenForge`).
    pub fn forge_lists(&self) -> ForgeLists {
        let config_tier = max_config_tier();
        let mut fusion = TierCounts::new();
        let mut donors = TierCounts::new();
        let mut receivers = TierCounts::new();
        let mut by_slot: BTreeMap<u32, TierCounts> = BTreeMap::new();
        let mut top = TierCounts::new();
        self.visit_unequipped(&mut |item| {
            let Some(it) = get_item_type(item.type_id).filter(|_| is_forgeable(item)) else { return };
            let classification = it.upgrade_classification;
            if classification == 0 {
                return;
            }
            let max = max_tier(classification, config_tier);
            if item.tier < max {
                count_item(&mut fusion, item);
            }
            if classification < TOP_CLASSIFICATION && item.tier > max {
                return;
            }
            match item.tier {
                0 => count_item(&mut receivers, item),
                1 => {}
                _ => count_item(&mut donors, item),
            }
            if classification == TOP_CLASSIFICATION {
                count_item(by_slot.entry(body_slot(it)).or_default(), item);
                count_item(&mut top, item);
            }
        });

        let transfer = donors.iter().filter_map(|(&donor_id, tiers)| {
            let donor = get_item_type(donor_id)?;
            let accepts = |id: u16| {
                get_item_type(id).is_some_and(|it| {
                    it.upgrade_classification == donor.upgrade_classification && body_slot(it) == body_slot(donor)
                })
            };
            let receivers = flatten(&receivers, |_, _| true);
            let receivers = receivers.into_iter().filter(|&(id, _, _)| accepts(id));
            Some((
                donor_id,
                tiers.iter().map(|(&tier, &count)| (tier, count)).collect(),
                receivers.map(|(id, _, count)| (id, count)).collect(),
            ))
        });
        let convergence_transfer = (!top.is_empty()).then(|| {
            let receivers = flatten(&top, |tier, _| tier == 0);
            (
                flatten(&top, |tier, _| tier >= 1),
                receivers.into_iter().map(|(id, _, count)| (id, count)).collect(),
            )
        });
        ForgeLists {
            transfer: transfer.collect(),
            fusion: flatten(&fusion, |_, count| count >= 2),
            convergence_fusion: by_slot
                .values()
                .map(|items| flatten(items, |tier, _| tier < config_tier))
                .filter(|group| !group.is_empty())
                .collect(),
            convergence_transfer: convergence_transfer.into_iter().collect(),
        }
    }
}

/// Price of reaching `tier` with an item of this type.
pub fn prices_for(it: &ItemType, tier: u8) -> Option<TierPrices> {
    tier_prices(it.upgrade_classification, tier)
}

/// Entries of a page of the history, newest first, with the page (from 0) and
/// the number of pages. The page the client asks for may not exist.
pub fn history_page(history: &[ForgeRecord], page: u8) -> (u16, u16, Vec<&ForgeRecord>) {
    const PER_PAGE: usize = 9;
    let last = history.len().div_ceil(PER_PAGE).clamp(1, usize::from(u16::MAX));
    let page = usize::from(page).min(last - 1);
    let records = history.iter().rev().skip(page * PER_PAGE).take(PER_PAGE).collect();
    (page as u16, last as u16, records)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::items::item_type::use_item_types;

    const BACKPACK: u16 = 2854;
    const SWORD: u16 = 100;
    const AXE: u16 = 101;
    const HELMET: u16 = 102;
    const OLD_HELMET: u16 = 103;

    fn load_items() {
        let forgeable = |id, classification, slot_position| ItemType {
            id,
            upgrade_classification: classification,
            slot_position,
            article: "a".into(),
            name: format!("item {id}"),
            ..ItemType::default()
        };
        let mut backpack = forgeable(BACKPACK, 0, ItemType::SLOTP_BACKPACK);
        backpack.flags.container = true;
        backpack.max_items = 20;
        use_item_types([
            backpack,
            forgeable(SWORD, 4, ItemType::SLOTP_HAND),
            forgeable(AXE, 4, ItemType::SLOTP_TWO_HAND | ItemType::SLOTP_HAND),
            forgeable(HELMET, 4, ItemType::SLOTP_HEAD | ItemType::SLOTP_HAND),
            forgeable(OLD_HELMET, 2, ItemType::SLOTP_HEAD | ItemType::SLOTP_HAND),
        ]);
    }

    fn item(id: u16) -> &'static ItemType {
        get_item_type(id).unwrap()
    }

    fn player_with(items: &[(u16, u8)]) -> Player {
        load_items();
        let mut player = Player::new(1, 1);
        let mut backpack = Item::from_type_with_id(0, BACKPACK, 1);
        for &(id, tier) in items {
            let mut item = Item::from_type_with_id(0, id, 1);
            item.tier = tier;
            backpack.ensure_container().unwrap().items.push(item);
        }
        player.inventory[3] = Some(backpack);
        player
    }

    #[test]
    fn fusion_follows_the_lists_of_the_window() {
        load_items();
        assert!(fusion_allowed(item(SWORD), item(SWORD), 9, false));
        assert!(!fusion_allowed(item(SWORD), item(SWORD), 10, false), "the highest tier");
        assert!(!fusion_allowed(item(OLD_HELMET), item(OLD_HELMET), 2, false), "limit of its class");
        assert!(!fusion_allowed(item(BACKPACK), item(BACKPACK), 0, false));
        assert!(!fusion_allowed(item(SWORD), item(AXE), 1, false), "different items");
        assert!(fusion_allowed(item(SWORD), item(AXE), 1, true), "both are weapons");
        assert!(!fusion_allowed(item(SWORD), item(HELMET), 1, true));
        assert!(!fusion_allowed(item(HELMET), item(OLD_HELMET), 1, true));
    }

    #[test]
    fn transfer_needs_a_tier_to_give() {
        load_items();
        assert_eq!(transfer_result(item(SWORD), item(AXE), 1, false), None);
        assert_eq!(transfer_result(item(SWORD), item(AXE), 5, false), Some(4));
        assert_eq!(transfer_result(item(SWORD), item(HELMET), 5, false), None);
        assert_eq!(transfer_result(item(SWORD), item(HELMET), 5, true), Some(5));
        assert_eq!(transfer_result(item(HELMET), item(OLD_HELMET), 5, true), None);
        assert_eq!(transfer_result(item(OLD_HELMET), item(OLD_HELMET), 4, false), None);
    }

    const PRICES: TierPrices =
        TierPrices { cores: 1, regular: 8_000_000, convergence_fusion: 55_000_000, convergence_transfer: 0 };

    fn fuse(tier: u8, success: bool, tier_lost: bool, bonus: u8) -> Fusion {
        resolve_fusion(tier, 4, false, FusionRoll { success, tier_lost, bonus }, 100, 2, PRICES)
    }

    #[test]
    fn a_success_consumes_the_second_item() {
        let fusion = fuse(1, true, true, 0);
        assert_eq!((fusion.first_tier, fusion.second_tier), (2, None));
        assert_eq!((fusion.dust, fusion.cores, fusion.gold), (100, 2, 8_000_000));
    }

    #[test]
    fn bonuses_spare_costs_or_the_second_item() {
        assert_eq!(fuse(1, true, true, 1).dust, 0);
        assert_eq!(fuse(1, true, true, 2).cores, 0);
        assert_eq!(fuse(1, true, true, 3).gold, 0);
        assert_eq!(fuse(0, true, true, 4).second_tier, Some(0));
        assert_eq!(fuse(2, true, true, 4).second_tier, Some(1));
        assert_eq!(fuse(2, true, true, 5).second_tier, Some(2));
        assert_eq!(fuse(2, true, true, 6).second_tier, Some(3));
        assert_eq!(fuse(2, true, true, 7).first_tier, 4);
        assert_eq!(fuse(3, true, true, 7).first_tier, 4, "never past the classification");
        assert_eq!([0, 7400, 9000, 9500, 9525, 9550, 9950, 9975, 10_000].map(bonus_for), [0, 1, 2, 3, 4, 5, 6, 7, 7]);
    }

    #[test]
    fn a_failure_may_cost_a_tier() {
        assert_eq!(fuse(2, false, true, 6).second_tier, Some(1));
        assert_eq!(fuse(0, false, true, 0).second_tier, None);
        let kept = fuse(2, false, false, 0);
        assert_eq!((kept.first_tier, kept.second_tier, kept.bonus), (2, Some(2), 8));
        assert_eq!((kept.dust, kept.cores, kept.gold), (100, 2, 8_000_000));
    }

    #[test]
    fn convergence_always_works() {
        let roll = FusionRoll { success: false, tier_lost: true, bonus: 5 };
        let fusion = resolve_fusion(3, 4, true, roll, 130, 0, PRICES);
        assert_eq!((fusion.first_tier, fusion.second_tier, fusion.gold), (4, None, 55_000_000));
        assert!(fusion.success);
    }

    #[test]
    fn takes_only_loose_items_of_the_tier() {
        let mut player = player_with(&[(SWORD, 1), (SWORD, 0)]);
        player.inventory[6] = Some(Item::from_type_with_id(0, SWORD, 1));
        assert_eq!(player.forge_item_count(SWORD, 0), 1, "the one in the hand does not count");
        assert!(!player.has_fusion_items(SWORD, SWORD, 0));
        assert!(player.take_forge_item(SWORD, 1));
        assert!(!player.take_forge_item(SWORD, 1));
        assert!(player.inventory[6].is_some());
    }

    #[test]
    fn lists_of_the_window() {
        let player = player_with(&[(SWORD, 0), (SWORD, 0), (AXE, 3), (HELMET, 10), (OLD_HELMET, 0)]);
        let lists = player.forge_lists();
        assert_eq!(lists.fusion, [(SWORD, 0, 2)]);
        assert_eq!(lists.convergence_fusion, [vec![(SWORD, 0, 2), (AXE, 3, 1)]]);
        assert_eq!(
            lists.transfer,
            [(AXE, vec![(3, 1)], vec![(SWORD, 2)]), (HELMET, vec![(10, 1)], vec![])]
        );
        let convergence = (vec![(AXE, 3, 1), (HELMET, 10, 1)], vec![(SWORD, 2)]);
        assert_eq!(lists.convergence_transfer, [convergence]);
        assert_eq!(player_with(&[]).forge_lists(), ForgeLists::default());
    }

    #[test]
    fn history_pages_stay_in_range() {
        let record = |at| ForgeRecord {
            action: ForgeAction::Fusion,
            description: String::new(),
            created_at: at,
            success: true,
            bonus: 0,
        };
        let history: Vec<_> = (0..20).map(record).collect();
        let (page, last, records) = history_page(&history, 0);
        assert_eq!((page, last, records.len(), records[0].created_at), (0, 3, 9, 19));
        let (page, _, records) = history_page(&history, 255);
        assert_eq!((page, records.len(), records[1].created_at), (2, 2, 0));
        assert_eq!(history_page(&[], 7), (0, 1, vec![]));
    }

    #[test]
    fn descriptions_are_the_ones_of_the_client() {
        load_items();
        assert_eq!([0, 25_000, 8_000_000, 1_500].map(format_price), ["0", "25 k", "8 kk", "1500"]);
        let text = describe_fusion(item(SWORD), 1, false, &fuse(1, false, true, 0));
        assert_eq!(
            text,
            "Unsuccessful <br><br>Fusion partners:<ul> <li>First item: a item 100, tier 1</li>\
             <li>Second item: a item 100, tier 1</li></ul><br>Result:<ul> <li>First item: unchanged</li>\
             <li>Second item: tier - 1</li></ul><br>Invested:<ul><li>2 cores</li><li>100 dust</li>\
             <li>8 kk gold</li></ul>"
        );
    }
}
