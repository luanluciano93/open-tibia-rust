//! Market: offers, purchases and what they deliver.
//!
//! C++ side: `Game::player*MarketOffer`, `IOMarket` and `Player::requestLockerItems`.
//! Every operation first claims the offer in the database, together with what
//! goes to players who are offline, and only then touches the players online.

use crate::creatures::player::player::{ActionDelay, Player};
use crate::database::queries::{self, market_offer_duration, MarketOfferRow};
use crate::game::game::{GameWorld, WorldToPlayerMessage};
use crate::items::item::Item;
use crate::items::item_type::{get_item_type, ItemType};
use crate::network::output::OutputMessage;
use crate::server::protocol::protocolgame::send;
use crate::utils::definitions::CreatureId;
use std::collections::{BTreeMap, HashMap};
use tracing::{info, warn};

/// `MESSAGE_MARKET`: a window with an "ok" button.
const MESSAGE_MARKET: u8 = 42;
const MAX_PRICE: u64 = 999_999_999_999;
const MAX_OWN_OFFERS_PER_SIDE: u32 = 1000;
const MAX_ITEM_OFFERS_PER_SIDE: u32 = 700;
/// Tibia coins are a balance of the account, not an item.
const ITEM_STORE_COIN: u16 = 22118;

const OWN_HISTORY: u8 = 1;
const OWN_OFFERS: u8 = 2;

/// `MarketOfferState_t`.
const STATE_CANCELLED: u8 = 1;
const STATE_EXPIRED: u8 = 2;
const STATE_ACCEPTED: u8 = 3;
/// Accepted, seen from the side that did not create the offer.
const STATE_ACCEPTED_EX: u8 = 255;

const PROCESSING_ERROR: &str =
    "There was an error processing your offer, please contact the administrator.";

fn has_tier(item_id: u16) -> bool {
    get_item_type(item_id).is_some_and(|it| it.upgrade_classification > 0)
}

fn expires_at(offer: &MarketOfferRow) -> u32 {
    (offer.created + market_offer_duration()) as u32
}

fn valid_amount(it: &ItemType, amount: u16) -> bool {
    let max = if it.is_stackable() { 64_000 } else { 2_000 };
    (1..=max).contains(&amount)
}

/// 2% of the total, between 20 gold and 1kk.
fn offer_fee(total_price: u64) -> u64 {
    (total_price / 50).clamp(20, 1_000_000)
}

/// The items of an offer, split into stacks.
pub(crate) fn market_items(item_id: u16, amount: u16, tier: u8) -> Vec<Item> {
    let Some(it) = get_item_type(item_id) else {
        return Vec::new();
    };
    let (stack, single) = if it.is_stackable() {
        (it.max_stack_size().max(1), None)
    } else {
        // Charges are kept in the count of the constructor.
        (1, Some(it.charges.max(1)))
    };
    let mut left = amount;
    let mut items = Vec::new();
    while left > 0 {
        let count = left.min(stack);
        let mut item = Item::from_type(item_id, single.unwrap_or(count));
        item.tier = tier;
        items.push(item);
        left -= count;
    }
    items
}

/// Only an item as good as new, and not bound to anybody, goes to the market.
fn is_marketable(item: &Item, it: &ItemType) -> bool {
    it.ware_id != 0
        && item.container.as_ref().is_none_or(|c| c.items.is_empty())
        && (it.charges == 0 || item.charges == it.charges)
        && !item.has_imbuements()
        && item.get_owner_id() == 0
}

fn visit_marketable(items: &[Item], visitor: &mut impl FnMut(&Item)) {
    for item in items {
        match &item.container {
            Some(container) if !container.items.is_empty() => {
                visit_marketable(&container.items, visitor);
            }
            _ => {
                if get_item_type(item.type_id).is_some_and(|it| is_marketable(item, it)) {
                    visitor(item);
                }
            }
        }
    }
}

fn take_marketable(items: &mut Vec<Item>, item_id: u16, tier: u8, missing: &mut u32) {
    items.retain_mut(|item| {
        if *missing == 0 {
            return true;
        }
        if let Some(container) = item.container.as_mut().filter(|c| !c.items.is_empty()) {
            take_marketable(&mut container.items, item_id, tier, missing);
            return true;
        }
        if item.type_id != item_id
            || item.tier != tier
            || !get_item_type(item_id).is_some_and(|it| is_marketable(item, it))
        {
            return true;
        }
        let units = u32::from(item.count.max(1));
        if units <= *missing {
            *missing -= units;
            return false;
        }
        item.count = (units - *missing) as u16;
        *missing = 0;
        true
    });
}

impl Player {
    /// What the player can sell: depot, inbox and stash, by item and tier.
    pub fn locker_items(&self) -> BTreeMap<(u16, u8), u32> {
        let mut found: BTreeMap<(u16, u8), u32> = BTreeMap::new();
        let mut add = |item: &Item| {
            let count = found.entry((item.type_id, item.tier)).or_default();
            *count = count.saturating_add(u32::from(item.count.max(1)));
        };
        self.depot().for_each(|items| visit_marketable(items, &mut add));
        visit_marketable(&self.depot_inbox.items, &mut add);
        for (&item_id, &amount) in &self.stash_items {
            if get_item_type(item_id).is_some_and(|it| it.ware_id != 0) {
                let count = found.entry((item_id, 0)).or_default();
                *count = count.saturating_add(amount);
            }
        }
        found
    }

    fn locker_item_count(&self, item_id: u16, tier: u8) -> u32 {
        self.locker_items().get(&(item_id, tier)).copied().unwrap_or(0)
    }

    /// Take items for an offer, or nothing when there are not enough.
    fn take_locker_items(&mut self, item_id: u16, tier: u8, amount: u16) -> bool {
        let mut missing = u32::from(amount);
        if self.locker_item_count(item_id, tier) < missing {
            return false;
        }
        if tier == 0 {
            let from_stash = missing.min(self.get_stash_item_count(item_id));
            if from_stash > 0 && self.withdraw_item(item_id, from_stash) {
                missing -= from_stash;
            }
        }
        self.depot_mut().for_each(|items| take_marketable(items, item_id, tier, &mut missing));
        take_marketable(&mut self.depot_inbox.items, item_id, tier, &mut missing);
        missing == 0
    }

    fn inbox_has_room_for(&self, items: &[Item]) -> bool {
        self.depot_inbox.items.len() + items.len() <= usize::from(self.depot_inbox.max_size)
    }
}

impl GameWorld {
    fn market_message(&self, player_id: CreatureId, text: &str) {
        self.send_text_message(player_id, MESSAGE_MARKET, text);
    }

    fn send_market_packet(&self, player_id: CreatureId, write: impl FnOnce(&mut OutputMessage)) {
        let mut msg = OutputMessage::new();
        write(&mut msg);
        self.send_to_player(
            player_id,
            WorldToPlayerMessage::RawMessage { data: msg.as_bytes().to_vec() },
        );
    }

    fn market_player(&self, player_id: CreatureId) -> Option<&Player> {
        self.players.get(&player_id).filter(|player| player.in_market)
    }

    pub(crate) fn online_creature(&self, guid: u32) -> Option<CreatureId> {
        self.guid_to_cid.get(&guid).copied().filter(|id| self.players.contains_key(id))
    }

    /// Browse the offers of an item, the own offers or the own history.
    pub(crate) fn handle_market_browse(
        &mut self,
        player_id: CreatureId,
        browse_id: u8,
        item_id: u16,
        tier: u8,
    ) {
        let Some(guid) = self.market_player(player_id).map(|player| player.id) else { return };
        match browse_id {
            OWN_OFFERS => self.send_own_offers(player_id, guid),
            OWN_HISTORY => self.send_own_history(player_id, guid),
            _ if item_id != 0 => {
                self.send_market_enter(player_id);
                self.send_item_offers(player_id, item_id, tier);
            }
            _ => {}
        }
    }

    fn send_own_offers(&self, player_id: CreatureId, guid: u32) {
        let Some((pool, handle)) = Self::db_context() else { return };
        let offers = match handle.block_on(queries::load_market_offers_by_player(pool, guid)) {
            Ok(offers) => offers,
            Err(e) => return warn!("Market own offers query failed: {e}"),
        };
        let side = |sale: bool| -> Vec<_> {
            offers
                .iter()
                .filter(|offer| offer.sale == sale)
                .map(|offer| {
                    (
                        expires_at(offer),
                        queries::market_offer_counter(offer.id),
                        offer.item_type,
                        has_tier(offer.item_type),
                        offer.tier,
                        offer.amount,
                        offer.price,
                    )
                })
                .collect()
        };
        self.send_market_packet(player_id, |msg| {
            send::send_market_browse_own_offers(msg, &side(false), &side(true));
        });
    }

    fn send_own_history(&self, player_id: CreatureId, guid: u32) {
        let Some((pool, handle)) = Self::db_context() else { return };
        let history = match handle.block_on(queries::load_market_history(pool, guid)) {
            Ok(history) => history,
            Err(e) => return warn!("Market history query failed: {e}"),
        };
        let side = |sale: bool| -> Vec<_> {
            // Entries of the same second are told apart by a counter.
            let mut counters: HashMap<u32, u16> = HashMap::new();
            history
                .iter()
                .filter(|entry| entry.sale == sale)
                .map(|entry| {
                    let timestamp = entry.expires_at as u32;
                    let next = counters.entry(timestamp).or_default();
                    let counter = *next;
                    *next = next.wrapping_add(1);
                    (
                        timestamp,
                        counter,
                        entry.item_type,
                        has_tier(entry.item_type),
                        entry.tier,
                        entry.amount,
                        entry.price,
                        entry.state,
                    )
                })
                .collect()
        };
        self.send_market_packet(player_id, |msg| {
            send::send_market_browse_own_history(msg, &side(false), &side(true));
        });
    }

    fn send_item_offers(&self, player_id: CreatureId, item_id: u16, tier: u8) {
        let Some((pool, handle)) = Self::db_context() else { return };
        let offers = match handle.block_on(queries::load_market_offers(pool, item_id, tier)) {
            Ok(offers) => offers,
            Err(e) => return warn!("Market browse query failed: {e}"),
        };
        let side = |sale: bool| -> Vec<_> {
            offers
                .iter()
                .filter(|offer| offer.sale == sale)
                .map(|offer| {
                    let name = if offer.anonymous { "Anonymous" } else { offer.player_name.as_str() };
                    (
                        expires_at(offer),
                        queries::market_offer_counter(offer.id),
                        offer.amount,
                        offer.price,
                        name,
                    )
                })
                .collect()
        };
        let has_tier = has_tier(item_id);
        self.send_market_packet(player_id, |msg| {
            send::send_market_browse_item(msg, item_id, has_tier, tier, &side(false), &side(true));
            send::send_market_detail(msg, item_id, has_tier, tier);
        });
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn handle_market_create_offer(
        &mut self,
        player_id: CreatureId,
        offer_type: u8,
        item_id: u16,
        amount: u16,
        price: u64,
        tier: u8,
        anonymous: bool,
    ) {
        let Some(player) = self.market_player(player_id) else { return };
        let Some(it) = get_item_type(item_id) else { return };
        // The client never sends these, so there is nothing to explain.
        if price == 0
            || price > MAX_PRICE
            || offer_type > 1
            || it.ware_id == 0
            || item_id == ITEM_STORE_COIN
            || !valid_amount(it, amount)
        {
            return;
        }
        let guid = player.id;
        let is_sell = offer_type == 1;
        let tier = if has_tier(item_id) { tier } else { 0 };
        if crate::config::get_boolean("premiumToCreateMarketOffer") && !player.is_premium() {
            self.market_message(
                player_id,
                "Only premium accounts may create offers for that object.",
            );
            return;
        }
        // Below 1e12 * 64000, so it always fits.
        let total_price = price * u64::from(amount);
        let fee = offer_fee(total_price);
        let cost = if is_sell { fee } else { total_price + fee };
        if player.carried_money().saturating_add(player.balance) < cost {
            self.market_message(player_id, "You don't have enough gold to create this offer.");
            return;
        }
        if is_sell && player.locker_item_count(item_id, tier) < u32::from(amount) {
            self.market_message(
                player_id,
                "The item you tried to market is not correct. Check the item again.",
            );
            self.send_market_enter(player_id);
            return;
        }

        let Some((pool, handle)) = Self::db_context() else { return };
        let counts = handle.block_on(queries::count_market_offers(pool, guid, item_id, tier, is_sell));
        let counts = match counts {
            Ok(counts) => counts,
            Err(e) => return warn!("Market offer count failed: {e}"),
        };
        let max_offers = crate::config::get_unsigned("maxMarketOffersAtATimePerPlayer");
        if max_offers != 0 && u64::from(counts.own) >= u64::from(max_offers) {
            self.market_message(
                player_id,
                &format!("You cannot create more than {max_offers} offers."),
            );
            return;
        }
        if counts.own_side >= MAX_OWN_OFFERS_PER_SIDE {
            self.market_message(
                player_id,
                "You have reached the maximum number of offers per side. Cancel some offers before creating new ones.",
            );
            return;
        }
        if counts.item_side >= MAX_ITEM_OFFERS_PER_SIDE {
            self.market_message(
                player_id,
                "There are too many offers for this item. Try again later or choose a different item.",
            );
            return;
        }
        if !self.can_do_action(player_id, ActionDelay::Market) {
            return;
        }

        if let Err(e) = handle.block_on(queries::create_market_offer_full(
            pool, guid, is_sell, item_id, amount, price, tier, anonymous,
        )) {
            warn!("Failed to create market offer: {e}");
            self.market_message(player_id, PROCESSING_ERROR);
            return;
        }
        // Both were checked above and nothing ran in between.
        self.charge(player_id, cost);
        if let Some(player) = self.players.get_mut(&player_id) {
            if is_sell {
                player.take_locker_items(item_id, tier, amount);
            }
        }
        info!(
            "Market offer created: player={guid} sell={is_sell} item={item_id} tier={tier} amount={amount} price={price}"
        );
        self.start_action_delay(player_id, ActionDelay::Market);
        self.send_market_enter(player_id);
        self.send_item_offers(player_id, item_id, tier);
    }

    pub(crate) fn handle_market_cancel_offer(
        &mut self,
        player_id: CreatureId,
        timestamp: u32,
        counter: u16,
    ) {
        let Some(guid) = self.market_player(player_id).map(|player| player.id) else { return };
        if !self.can_do_action(player_id, ActionDelay::Market) {
            return;
        }
        let Some(offer) = self.find_market_offer(timestamp, counter) else { return };
        if offer.player_id != guid || !self.close_offer(&offer, STATE_CANCELLED) {
            return;
        }
        self.send_market_packet(player_id, |msg| {
            send::send_market_cancel_offer(
                msg,
                !offer.sale,
                timestamp,
                counter,
                offer.item_type,
                has_tier(offer.item_type),
                offer.tier,
                0,
                offer.price,
            );
        });
        self.start_action_delay(player_id, ActionDelay::Market);
        self.send_market_enter(player_id);
    }

    fn find_market_offer(&self, timestamp: u32, counter: u16) -> Option<MarketOfferRow> {
        let (pool, handle) = Self::db_context()?;
        handle
            .block_on(queries::get_market_offer_by_counter(pool, timestamp, counter))
            .unwrap_or_else(|e| {
                warn!("Market offer query failed: {e}");
                None
            })
    }

    /// End an offer and give its owner back what it held.
    fn close_offer(&mut self, offer: &MarketOfferRow, state: u8) -> bool {
        let Some((pool, handle)) = Self::db_context() else { return false };
        let (items, gold) = if offer.sale {
            (market_items(offer.item_type, offer.amount, offer.tier), 0)
        } else {
            (Vec::new(), offer.price.saturating_mul(u64::from(offer.amount)))
        };
        let owner = self.online_creature(offer.player_id);
        let offline: &[Item] = if owner.is_none() { &items } else { &[] };
        let rows = crate::server::protocol::game_loop::build_item_rows(offer.player_id, offline);
        let offline_gold = if owner.is_none() { gold } else { 0 };
        match handle.block_on(queries::close_market_offer(pool, offer, state, &rows, offline_gold)) {
            Ok(true) => {}
            Ok(false) => return false,
            Err(e) => {
                warn!("Failed to close market offer {}: {e}", offer.id);
                return false;
            }
        }
        if let Some(player) = owner.and_then(|id| self.players.get_mut(&id)) {
            player.balance = player.balance.saturating_add(gold);
            // An own item always comes back, even to a full inbox.
            player.depot_inbox.items.extend(items);
        }
        true
    }

    /// Buy from a sell offer, or sell to a buy offer.
    pub(crate) fn handle_market_accept_offer(
        &mut self,
        player_id: CreatureId,
        timestamp: u32,
        counter: u16,
        amount: u16,
    ) {
        if self.market_player(player_id).is_none()
            || !self.can_do_action(player_id, ActionDelay::Market)
        {
            return;
        }
        let Some(offer) = self.find_market_offer(timestamp, counter) else {
            self.market_message(player_id, "This offer is no longer available.");
            self.send_market_enter(player_id);
            return;
        };
        let Some(it) = get_item_type(offer.item_type) else { return };
        if !valid_amount(it, amount) || amount > offer.amount || offer.item_type == ITEM_STORE_COIN {
            return;
        }
        let Some((pool, handle)) = Self::db_context() else { return };
        let owner_account = match handle.block_on(queries::load_player_account(pool, offer.player_id)) {
            Ok(Some(account)) => account,
            Ok(None) => return,
            Err(e) => return warn!("Market owner query failed: {e}"),
        };
        let Some(player) = self.players.get(&player_id) else { return };
        if owner_account == player.account_id {
            self.market_message(player_id, "You cannot accept your own offer.");
            return;
        }

        let total_price = offer.price.saturating_mul(u64::from(amount));
        let items = market_items(offer.item_type, amount, offer.tier);
        let owner = self.online_creature(offer.player_id);
        // The one who gets the items: the player here, or the owner of a buy offer.
        if offer.sale {
            if player.carried_money().saturating_add(player.balance) < total_price {
                self.market_message(player_id, "You don't have enough gold.");
                return;
            }
            if !player.inbox_has_room_for(&items) {
                self.market_message(
                    player_id,
                    "Your inbox is full. Make room in your store inbox before accepting this offer.",
                );
                self.send_market_enter(player_id);
                return;
            }
        } else {
            if player.locker_item_count(offer.item_type, offer.tier) < u32::from(amount) {
                self.market_message(
                    player_id,
                    "The item you tried to market is not correct. Check the item again.",
                );
                self.send_market_enter(player_id);
                return;
            }
            let buyer = owner.and_then(|id| self.players.get(&id));
            if buyer.is_some_and(|buyer| !buyer.inbox_has_room_for(&items)) {
                self.market_message(
                    player_id,
                    "The buyer's inbox is full. This offer cannot be accepted.",
                );
                self.send_market_enter(player_id);
                return;
            }
        }

        let to_owner: &[Item] = if owner.is_none() && !offer.sale { &items } else { &[] };
        let rows = crate::server::protocol::game_loop::build_item_rows(offer.player_id, to_owner);
        let offline_gold = if owner.is_none() && offer.sale { total_price } else { 0 };
        let accepted = handle.block_on(queries::accept_market_offer(
            pool,
            &offer,
            amount,
            player.id,
            (STATE_ACCEPTED_EX, STATE_ACCEPTED),
            &rows,
            offline_gold,
        ));
        match accepted {
            Ok(true) => {}
            Ok(false) => {
                self.market_message(player_id, "This offer is no longer available.");
                self.send_market_enter(player_id);
                return;
            }
            Err(e) => {
                warn!("Failed to accept market offer {}: {e}", offer.id);
                self.market_message(player_id, PROCESSING_ERROR);
                return;
            }
        }

        if offer.sale {
            self.charge(player_id, total_price);
        }
        if let Some(player) = self.players.get_mut(&player_id) {
            if offer.sale {
                player.depot_inbox.items.extend(items.iter().cloned());
            } else {
                player.take_locker_items(offer.item_type, offer.tier, amount);
                player.balance = player.balance.saturating_add(total_price);
            }
        }
        if let Some(owner) = owner.and_then(|id| self.players.get_mut(&id)) {
            if offer.sale {
                owner.balance = owner.balance.saturating_add(total_price);
            } else {
                owner.depot_inbox.items.extend(items);
            }
        }

        let owner_name = if offer.anonymous { "Anonymous" } else { offer.player_name.as_str() };
        self.send_market_enter(player_id);
        self.send_market_packet(player_id, |msg| {
            send::send_market_accept_offer(
                msg,
                offer.item_type,
                offer.tier,
                has_tier(offer.item_type),
                !offer.sale,
                timestamp,
                counter,
                offer.amount - amount,
                offer.price,
                owner_name,
            );
        });
        info!(
            "Market accept: offer={} item={} amount={amount} total={total_price}",
            offer.id, offer.item_type
        );
        self.start_action_delay(player_id, ActionDelay::Market);
    }

    /// 0xF6 with everything the player could sell.
    pub fn send_market_enter(&self, player_id: CreatureId) {
        let Some(player) = self.players.get(&player_id) else { return };
        let Some((pool, handle)) = Self::db_context() else { return };
        let offers = handle
            .block_on(queries::get_player_offer_count(pool, player.id))
            .unwrap_or(0);
        let items: Vec<(u16, bool, u8, u16)> = player
            .locker_items()
            .into_iter()
            .map(|((item_id, tier), count)| {
                (item_id, has_tier(item_id), tier, count.min(u32::from(u16::MAX)) as u16)
            })
            .collect();
        self.send_market_packet(player_id, |msg| {
            send::send_market_enter(msg, offers.min(255) as u8, &items);
        });
    }

    /// Called from the tick loop.
    pub fn cleanup_expired_market_offers(&mut self) {
        let Some((pool, handle)) = Self::db_context() else { return };
        let now = crate::game::kv_store::now_seconds();
        let limit = now.saturating_sub(market_offer_duration());
        let expired = match handle.block_on(queries::load_expired_market_offers(pool, limit)) {
            Ok(offers) => offers,
            Err(e) => return warn!("Failed to query expired offers: {e}"),
        };
        let closed = expired
            .iter()
            .filter(|offer| self.close_offer(offer, STATE_EXPIRED))
            .count();
        if closed > 0 {
            info!("Market cleanup: {closed} expired offers closed");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fee_has_a_floor_and_a_ceiling() {
        assert_eq!(offer_fee(1), 20);
        assert_eq!(offer_fee(5_000), 100);
        assert_eq!(offer_fee(u64::MAX), 1_000_000);
    }
}
