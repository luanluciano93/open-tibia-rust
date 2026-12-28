//! Market orders placed on the website (C++ `IOMarket::checkWebOrders`).
//!
//! The site writes to `market_web_orders`. The pending rows are read outside the
//! world thread; each one is settled by the world in a single transaction.

use crate::database::queries::{self, WebOrder, WebOrderOutcome};
use crate::game::game::{unix_now_ms, GameWorld};
use crate::game::market::market_items;
use crate::game::npc_shop::MESSAGE_EVENT_ADVANCE;
use crate::items::item::Item;
use crate::items::item_type::get_item_type;
use tokio::sync::oneshot;
use tracing::{info, warn};

#[derive(Default)]
pub struct WebOrders {
    /// Unix milliseconds of the next look at the table; `None` ends the checks.
    next_check: Option<u64>,
    loading: Option<oneshot::Receiver<Vec<WebOrder>>>,
}

impl WebOrders {
    /// The first check is right after the start.
    pub fn new() -> Self {
        Self { next_check: Some(0), loading: None }
    }
}

impl GameWorld {
    /// Called on every tick.
    pub(crate) fn check_web_orders(&mut self) {
        if let Some(loading) = &mut self.web_orders.loading {
            match loading.try_recv() {
                Err(oneshot::error::TryRecvError::Empty) => return,
                Err(oneshot::error::TryRecvError::Closed) => self.web_orders.loading = None,
                Ok(orders) => {
                    self.web_orders.loading = None;
                    for order in &orders {
                        self.settle_web_order(order);
                    }
                }
            }
        }
        let now = unix_now_ms() as u64;
        if self.web_orders.next_check.is_none_or(|next| now < next)
            || !crate::config::get_boolean("toggleWebMarketOrders")
        {
            return;
        }
        let interval = crate::config::get_integer("webMarketOrdersInterval");
        self.web_orders.next_check = u64::try_from(interval).ok().filter(|&ms| ms > 0).map(|ms| now + ms);
        let Some((pool, handle)) = Self::db_context() else { return };
        let (sender, receiver) = oneshot::channel();
        self.web_orders.loading = Some(receiver);
        handle.spawn(async move {
            match queries::load_web_orders(pool).await {
                // The world is gone when nobody receives.
                Ok(orders) => drop(sender.send(orders)),
                Err(e) => warn!("Web market orders query failed: {e}"),
            }
        });
    }

    fn settle_web_order(&mut self, order: &WebOrder) {
        let Some((pool, handle)) = Self::db_context() else { return };
        let buyer = self.online_creature(order.buyer_id);
        let items = match get_item_type(order.item_type) {
            Some(it) if it.id != 0 => market_items(order.item_type, order.amount, order.tier),
            _ => Vec::new(),
        };
        let to_store: &[Item] = if buyer.is_none() { &items } else { &[] };
        let rows = crate::server::protocol::game_loop::build_item_rows(order.buyer_id, to_store);
        let buyer_balance = buyer.and_then(|id| self.players.get(&id)).map(|player| player.balance);
        let seller = self.online_creature(order.seller_id);

        let settled = handle.block_on(queries::settle_web_order(
            pool,
            order,
            !items.is_empty(),
            buyer_balance,
            seller.is_some(),
            &rows,
        ));
        match settled {
            Ok(WebOrderOutcome::Completed) => {}
            Ok(WebOrderOutcome::Taken) => return,
            Ok(WebOrderOutcome::Failed(reason)) => {
                info!("Web market order {} refused: {reason}", order.id);
                return;
            }
            Err(e) => {
                warn!("Web market order {} failed: {e}", order.id);
                if let Err(e) = handle.block_on(queries::fail_web_order(pool, order.id, "Internal error")) {
                    warn!("Web market order {} was left pending: {e}", order.id);
                }
                return;
            }
        }

        if let Some(id) = buyer {
            if let Some(player) = self.players.get_mut(&id) {
                if order.in_gold() {
                    player.balance = player.balance.saturating_sub(order.price);
                }
                player.depot_inbox.items.extend(items);
            }
            self.send_bank_balance(id);
            self.send_text_message(
                id,
                MESSAGE_EVENT_ADVANCE,
                "Your purchase on the Web Market was completed! The item has been delivered to your Inbox.",
            );
        }
        if let Some(id) = seller.filter(|_| order.in_gold()) {
            if let Some(player) = self.players.get_mut(&id) {
                player.balance = player.balance.saturating_add(order.price);
            }
            self.send_bank_balance(id);
            self.send_text_message(
                id,
                MESSAGE_EVENT_ADVANCE,
                "You sold an item on the Web Market! Gold has been credited to your bank account.",
            );
        }
        info!("Web market order {}: item={} amount={}", order.id, order.item_type, order.amount);
    }
}
