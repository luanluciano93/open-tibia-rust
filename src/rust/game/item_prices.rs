//! What the items are worth, for the client and for the party analyzer.
//!
//! C++ side: `Game::loadItemsPrice`, `Game::getItemMarketPrice` and the prices
//! `NpcType::loadShop` leaves in the item types.

use std::collections::{BTreeMap, HashMap};

use parking_lot::RwLock;
use tokio::sync::oneshot;

use crate::creatures::npc::npc::ShopBlock;
use crate::game::game::GameWorld;
use crate::game::stance_system::send_packet;
use crate::server::protocol::protocolgame::send;
use crate::utils::definitions::CreatureId;

const GOLD: u16 = 3031;
const PLATINUM: u16 = 3035;
const CRYSTAL: u16 = 3043;
const TICKS_PER_MINUTE: u64 = 60 * 20;

/// By item and tier.
pub type Prices = BTreeMap<(u16, u8), u64>;

/// The highest price any NPC asks and pays for each item.
static SHOPS: RwLock<Option<HashMap<u16, (u32, u32)>>> = RwLock::new(None);

/// The shop of an NPC was read.
pub fn note_shop(lines: &[ShopBlock]) {
    if lines.is_empty() {
        return;
    }
    let mut shops = SHOPS.write();
    let shops = shops.get_or_insert_default();
    for line in lines {
        let (asked, paid) = shops.entry(line.item_id).or_default();
        *asked = line.buy_price.max(*asked);
        *paid = line.sell_price.max(*paid);
    }
}

/// Prices of the market, read again every `marketRefreshPricesInterval` minutes.
#[derive(Default)]
pub struct MarketPrices {
    prices: Prices,
    loading: Option<oneshot::Receiver<Prices>>,
}

impl MarketPrices {
    /// What one item is worth: `asked` when it is bought from an NPC, and not sold.
    pub fn of(&self, item_id: u16, asked: bool) -> u64 {
        match item_id {
            GOLD => return 1,
            PLATINUM => return 100,
            CRYSTAL => return 10_000,
            _ => {}
        }
        let tiers = self.prices.range((item_id, 0)..=(item_id, u8::MAX));
        // C++ adds the tiers up.
        if let Some(price) = tiers.map(|(_, price)| *price).reduce(u64::saturating_add) {
            return price;
        }
        let shops = SHOPS.read();
        let shop = shops.as_ref().and_then(|shops| shops.get(&item_id)).copied().unwrap_or_default();
        u64::from(if asked { shop.0 } else { shop.1 })
    }
}

/// Read them again when it is time. Called every tick.
pub fn refresh(world: &mut GameWorld) {
    if let Some(loading) = &mut world.market_prices.loading {
        match loading.try_recv() {
            Err(oneshot::error::TryRecvError::Empty) => return,
            Err(oneshot::error::TryRecvError::Closed) => {}
            Ok(prices) => world.market_prices.prices = prices,
        }
        world.market_prices.loading = None;
    }
    let minutes = crate::config::get_unsigned("marketRefreshPricesInterval");
    if minutes == 0 || world.tick_count % (minutes * TICKS_PER_MINUTE) != 1 {
        return;
    }
    let Some((pool, handle)) = GameWorld::db_context() else { return };
    let (sender, receiver) = oneshot::channel();
    world.market_prices.loading = Some(receiver);
    let pool = pool.clone();
    handle.spawn(async move {
        match crate::database::queries::load_market_prices(&pool).await {
            Ok(prices) => drop(sender.send(prices)),
            Err(error) => tracing::error!("Prices of the market: {error:#}"),
        }
    });
}

/// A player entered the game.
pub fn log_in(world: &GameWorld, id: CreatureId) {
    let prices = &world.market_prices.prices;
    if !prices.is_empty() {
        send_packet(world, id, |msg| send::send_items_price(msg, prices));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_market_comes_before_the_shops() {
        const SWORD: u16 = 63_001;
        const ROPE: u16 = 63_002;
        let line = |item_id, buy_price, sell_price| ShopBlock { item_id, buy_price, sell_price, ..Default::default() };
        note_shop(&[line(SWORD, 50, 10), line(ROPE, 50, 0)]);
        note_shop(&[line(ROPE, 40, 8)]);
        let market = MarketPrices { prices: Prices::from([((SWORD, 0), 300)]), ..Default::default() };
        assert_eq!((market.of(SWORD, true), market.of(SWORD, false)), (300, 300));
        assert_eq!((market.of(ROPE, true), market.of(ROPE, false)), (50, 8));
        assert_eq!((market.of(CRYSTAL, true), market.of(63_003, true)), (10_000, 0));
    }
}
