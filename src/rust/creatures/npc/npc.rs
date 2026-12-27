//! NPC struct and NPC type.
//!
//! Maps to C++ `src/creatures/npcs/npc.hpp`.

use crate::utils::definitions::{CreatureId, Direction, Position};
use rand::seq::SliceRandom;
use rand::Rng;
use std::collections::HashMap;

pub const DEFAULT_NPC_CURRENCY_ID: u16 = 2148;

/// NPC shop item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShopItem {
    pub item_id: u16,
    pub name: String,
    pub buy_price: u32,
    pub sell_price: u32,
    pub subtype: u16,
}

impl ShopItem {
    pub fn is_for_sale(&self) -> bool {
        self.buy_price > 0
    }

    pub fn is_bought_back(&self) -> bool {
        self.sell_price > 0
    }
}

/// Shop configuration owned by an NPC merchant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NpcShop {
    pub items: Vec<ShopItem>,
    pub currency_id: u16,
    pub discount_percent: u8,
}

impl Default for NpcShop {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            currency_id: DEFAULT_NPC_CURRENCY_ID,
            discount_percent: 0,
        }
    }
}

/// Trade session opened between a player and an NPC.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NpcTradeState {
    pub player_id: u32,
    pub npc_id: u32,
    pub shop: NpcShop,
    pub opened_at_tick: u64,
}

/// NPC instance.
#[derive(Debug, Clone)]
pub struct Npc {
    pub creature_id: CreatureId,
    pub type_name: String,
    pub spawn_position: Position,
    pub current_position: Position,
    pub spawn_radius: u8,
    pub focus_creature: Option<CreatureId>,
    pub shop_items: Vec<ShopItem>,
    pub allow_multi_focus: bool,
    pub last_walk_tick: u64,
    shop: Option<NpcShop>,
    /// Per-player shop overrides — when a player has an entry here, the NPC
    /// shows them this shop instead of the default. Mirrors C++
    /// `Npc::shopPlayers` (see `npc.cpp:128-137 getShopItemVector`).
    pub player_shops: HashMap<u32, NpcShop>,
    active_trades: HashMap<u32, NpcTradeState>,

    // ── Master position (C++ Npc::masterPos) ──
    pub master_pos: Position,

    // ── Speech bubble (C++ npcType->info.speechBubble) ──
    pub speech_bubble: u8,

    // ── Player interaction tracking (C++ playerInteractions + playerInteractionsOrder) ──
    /// Maps player_id → topic_id for active conversations.
    pub player_interactions: HashMap<u32, u16>,
    /// Ordered list of interacting players (first = first to interact).
    pub player_interactions_order: Vec<u32>,
}

impl Npc {
    pub fn new(creature_id: CreatureId, type_name: String) -> Self {
        Self {
            creature_id,
            type_name,
            spawn_position: Position::default(),
            current_position: Position::default(),
            spawn_radius: 0,
            focus_creature: None,
            shop_items: Vec::new(),
            allow_multi_focus: false,
            last_walk_tick: 0,
            shop: None,
            player_shops: HashMap::new(),
            active_trades: HashMap::new(),
            master_pos: Position::default(),
            speech_bubble: 0,
            player_interactions: HashMap::new(),
            player_interactions_order: Vec::new(),
        }
    }

    pub fn with_spawn(mut self, spawn_position: Position, spawn_radius: u8) -> Self {
        self.spawn_position = spawn_position;
        self.current_position = spawn_position;
        self.spawn_radius = spawn_radius;
        self
    }

    pub fn get_shop(&self) -> Option<&NpcShop> {
        self.shop.as_ref()
    }

    pub fn set_shop(&mut self, shop: NpcShop) {
        self.shop_items = shop.items.clone();
        self.shop = Some(shop);
    }

    pub fn clear_shop(&mut self) {
        self.shop_items.clear();
        self.shop = None;
    }

    /// Look up the shop offered to a specific player. If a per-player override
    /// exists in `player_shops`, return that; otherwise fall back to the
    /// default shop.
    ///
    /// Mirrors C++ `Npc::getShopItemVector(playerGUID)` (npc.cpp:128-137).
    pub fn get_shop_for_player(&self, player_id: u32) -> Option<&NpcShop> {
        self.player_shops
            .get(&player_id)
            .or(self.shop.as_ref())
    }

    /// Set a per-player shop override (e.g. after a custom NPC dialog branch
    /// reveals VIP wares). Subsequent `get_shop_for_player` calls for this
    /// player will return this shop instead of the default.
    pub fn set_player_shop(&mut self, player_id: u32, shop: NpcShop) {
        self.player_shops.insert(player_id, shop);
    }

    /// Remove a per-player shop override (player will see the default again).
    /// Mirrors C++ `Npc::removeShopPlayer`.
    pub fn remove_player_shop(&mut self, player_id: u32) -> Option<NpcShop> {
        self.player_shops.remove(&player_id)
    }

    pub fn get_active_trades(&self) -> &HashMap<u32, NpcTradeState> {
        &self.active_trades
    }

    pub fn active_trades_mut(&mut self) -> &mut HashMap<u32, NpcTradeState> {
        &mut self.active_trades
    }

    pub fn open_trade(
        &mut self,
        player_id: CreatureId,
        current_tick: u64,
    ) -> Option<NpcTradeState> {
        let shop = self.shop.clone()?;
        let trade = NpcTradeState {
            player_id,
            npc_id: self.creature_id,
            shop,
            opened_at_tick: current_tick,
        };
        self.active_trades.insert(player_id, trade.clone());
        Some(trade)
    }

    pub fn close_trade(&mut self, player_id: CreatureId) -> Option<NpcTradeState> {
        self.active_trades.remove(&player_id)
    }

    pub fn has_trade_with(&self, player_id: CreatureId) -> bool {
        self.active_trades.contains_key(&player_id)
    }

    pub fn restore_shop_from_legacy_items(&mut self) {
        if self.shop.is_none() && !self.shop_items.is_empty() {
            self.shop = Some(NpcShop {
                items: self.shop_items.clone(),
                ..NpcShop::default()
            });
        }
    }

    pub fn calculate_random_walk(
        current_pos: Position,
        spawn_pos: Position,
        spawn_radius: u8,
    ) -> Option<Direction> {
        Self::calculate_random_walk_with(current_pos, spawn_pos, spawn_radius, |_| true)
    }

    pub fn calculate_random_walk_with<F>(
        current_pos: Position,
        spawn_pos: Position,
        spawn_radius: u8,
        is_walkable: F,
    ) -> Option<Direction>
    where
        F: FnMut(Position) -> bool,
    {
        Self::calculate_random_walk_with_rng(
            current_pos,
            spawn_pos,
            spawn_radius,
            is_walkable,
            &mut rand::thread_rng(),
        )
    }

    /// Variant that accepts an explicit RNG for reproducibility in tests.
    ///
    /// The previous implementation seeded a `DefaultHasher` with the current
    /// time and the position — fast, but tied to wall clock and produced
    /// correlated walks for NPCs ticking in the same nanosecond. Using
    /// `rand::Rng` integrates with the game's RNG context and is easier to
    /// seed from tests via `SmallRng::seed_from_u64(...)`.
    pub fn calculate_random_walk_with_rng<F, R>(
        current_pos: Position,
        spawn_pos: Position,
        spawn_radius: u8,
        mut is_walkable: F,
        rng: &mut R,
    ) -> Option<Direction>
    where
        F: FnMut(Position) -> bool,
        R: Rng + ?Sized,
    {
        if spawn_radius == 0 || current_pos.z != spawn_pos.z {
            return None;
        }

        let mut directions = [
            Direction::North,
            Direction::East,
            Direction::South,
            Direction::West,
            Direction::NorthEast,
            Direction::SouthEast,
            Direction::SouthWest,
            Direction::NorthWest,
        ];

        // Random shuffle so all 8 candidates have equal selection probability.
        directions.shuffle(rng);

        for direction in directions {
            let next = current_pos + direction;

            // Stay within spawn radius (Chebyshev distance — matches C++
            // `Npc::canSee(pos, range, range)` semantics).
            let dx = (next.x as i32 - spawn_pos.x as i32).abs();
            let dy = (next.y as i32 - spawn_pos.y as i32).abs();
            if dx.max(dy) > spawn_radius as i32 {
                continue;
            }

            if is_walkable(next) {
                return Some(direction);
            }
        }

        None
    }

    // ── Player interaction (C++ Npc::setPlayerInteraction/isInteractingWithPlayer) ──

    pub fn set_player_interaction(&mut self, player_id: u32, topic_id: u16) {
        let is_new = !self.player_interactions.contains_key(&player_id);
        if is_new {
            self.player_interactions_order.push(player_id);
        }
        self.player_interactions.insert(player_id, topic_id);
    }

    pub fn is_interacting_with_player(&self, player_id: u32) -> bool {
        self.player_interactions.contains_key(&player_id)
    }

    pub fn remove_player_interaction(&mut self, player_id: u32) {
        self.player_interactions.remove(&player_id);
        self.player_interactions_order.retain(|&id| id != player_id);
    }

    /// Check if the NPC can interact with a player at a given position.
    ///
    /// Distance metric: **Chebyshev (L∞)** — `max(|dx|, |dy|) <= range`. This
    /// matches C++ `Npc::canInteract(pos, range)` which calls
    /// `canSee(pos, range, range)` and ultimately `Position::getDistanceX/Y`,
    /// then takes the max. Same-floor only.
    ///
    /// Default range in C++ is 4 (see `Npc::canInteract` default arg).
    pub fn can_interact(&self, player_pos: &Position, range: u32) -> bool {
        if self.current_position.z != player_pos.z {
            return false;
        }
        let dx = (self.current_position.x as i32 - player_pos.x as i32).unsigned_abs();
        let dy = (self.current_position.y as i32 - player_pos.y as i32).unsigned_abs();
        dx.max(dy) <= range
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_set_shop_keeps_legacy_items_in_sync() {
        let mut npc = Npc::new(100, "Merchant".to_string());
        npc.set_shop(NpcShop {
            items: vec![ShopItem {
                item_id: 3031,
                name: "gold coin".to_string(),
                buy_price: 1,
                sell_price: 1,
                subtype: 0,
            }],
            currency_id: DEFAULT_NPC_CURRENCY_ID,
            discount_percent: 5,
        });

        assert_eq!(npc.shop_items.len(), 1);
        assert!(npc.get_shop().is_some());
    }

    #[test]
    fn test_restore_shop_from_legacy_items() {
        let mut npc = Npc::new(100, "Merchant".to_string());
        npc.shop_items.push(ShopItem {
            item_id: 7618,
            name: "health potion".to_string(),
            buy_price: 45,
            sell_price: 20,
            subtype: 0,
        });

        npc.restore_shop_from_legacy_items();

        assert_eq!(npc.get_shop().map(|shop| shop.items.len()), Some(1));
    }

    #[test]
    fn test_open_and_close_trade() {
        let mut npc = Npc::new(100, "Merchant".to_string());
        npc.set_shop(NpcShop {
            items: vec![ShopItem {
                item_id: 2120,
                name: "rope".to_string(),
                buy_price: 50,
                sell_price: 15,
                subtype: 0,
            }],
            ..NpcShop::default()
        });

        let trade = npc.open_trade(42, 120).expect("trade should open");
        assert_eq!(trade.player_id, 42);
        assert!(npc.has_trade_with(42));
        assert!(npc.close_trade(42).is_some());
        assert!(!npc.has_trade_with(42));
    }

    #[test]
    fn test_random_walk_stays_inside_spawn_radius() {
        let spawn = Position::new(100, 100, 7);
        let current = Position::new(101, 100, 7);

        let direction = Npc::calculate_random_walk(current, spawn, 1)
            .expect("npc should find a valid direction");
        let next = current + direction;

        let dx = (next.x as i32 - spawn.x as i32).abs();
        let dy = (next.y as i32 - spawn.y as i32).abs();
        assert!(dx.max(dy) <= 1);
    }

    #[test]
    fn test_random_walk_skips_blocked_tiles() {
        let spawn = Position::new(100, 100, 7);
        let current = Position::new(100, 100, 7);
        let blocked = current + Direction::North;

        let direction = Npc::calculate_random_walk_with(current, spawn, 1, |pos| pos != blocked)
            .expect("another direction should be available");

        assert_ne!(current + direction, blocked);
    }

    // ─── Fase 9n — additional coverage ───

    fn make_item(id: u16, name: &str, buy: u32, sell: u32) -> ShopItem {
        ShopItem {
            item_id: id,
            name: name.to_string(),
            buy_price: buy,
            sell_price: sell,
            subtype: 0,
        }
    }

    #[test]
    fn test_shop_item_is_for_sale() {
        let s = make_item(1, "x", 10, 0);
        assert!(s.is_for_sale());
        assert!(!s.is_bought_back());
    }

    #[test]
    fn test_shop_item_is_bought_back_only() {
        let s = make_item(1, "x", 0, 5);
        assert!(!s.is_for_sale());
        assert!(s.is_bought_back());
    }

    #[test]
    fn test_shop_item_neither_when_zero_prices() {
        let s = make_item(1, "x", 0, 0);
        assert!(!s.is_for_sale());
        assert!(!s.is_bought_back());
    }

    #[test]
    fn test_shop_item_both_when_buy_and_sell() {
        let s = make_item(1, "x", 10, 5);
        assert!(s.is_for_sale());
        assert!(s.is_bought_back());
    }

    #[test]
    fn test_npc_shop_default_currency_id() {
        let s = NpcShop::default();
        assert_eq!(s.currency_id, DEFAULT_NPC_CURRENCY_ID);
        assert_eq!(s.discount_percent, 0);
        assert!(s.items.is_empty());
    }

    #[test]
    fn test_npc_default_state_is_clean() {
        let n = Npc::new(7, "T".into());
        assert_eq!(n.creature_id, 7);
        assert_eq!(n.type_name, "T");
        assert!(n.shop_items.is_empty());
        assert!(n.get_shop().is_none());
        assert!(n.active_trades.is_empty());
        assert_eq!(n.spawn_radius, 0);
        assert!(!n.allow_multi_focus);
        assert_eq!(n.last_walk_tick, 0);
        assert_eq!(n.speech_bubble, 0);
        assert!(n.player_interactions.is_empty());
        assert!(n.player_interactions_order.is_empty());
        assert!(n.player_shops.is_empty());
    }

    #[test]
    fn test_npc_with_spawn_sets_position_and_radius() {
        let pos = Position::new(50, 60, 7);
        let n = Npc::new(1, "X".into()).with_spawn(pos, 5);
        assert_eq!(n.spawn_position, pos);
        assert_eq!(n.current_position, pos);
        assert_eq!(n.spawn_radius, 5);
    }

    #[test]
    fn test_set_shop_replaces_existing_items() {
        let mut n = Npc::new(1, "M".into());
        n.set_shop(NpcShop {
            items: vec![make_item(100, "potion", 5, 1)],
            ..NpcShop::default()
        });
        assert_eq!(n.shop_items.len(), 1);
        n.set_shop(NpcShop {
            items: vec![
                make_item(200, "rope", 50, 15),
                make_item(201, "shovel", 80, 20),
            ],
            ..NpcShop::default()
        });
        assert_eq!(n.shop_items.len(), 2);
        assert_eq!(n.shop_items[0].item_id, 200);
    }

    #[test]
    fn test_clear_shop_removes_both_legacy_and_modern() {
        let mut n = Npc::new(1, "M".into());
        n.set_shop(NpcShop {
            items: vec![make_item(1, "a", 1, 1)],
            ..NpcShop::default()
        });
        n.clear_shop();
        assert!(n.shop_items.is_empty());
        assert!(n.get_shop().is_none());
    }

    #[test]
    fn test_open_trade_returns_none_without_shop() {
        let mut n = Npc::new(1, "M".into());
        let trade = n.open_trade(99, 0);
        assert!(trade.is_none());
        assert!(!n.has_trade_with(99));
    }

    #[test]
    fn test_open_trade_records_state_for_player() {
        let mut n = Npc::new(50, "M".into());
        n.set_shop(NpcShop {
            items: vec![make_item(7, "x", 1, 1)],
            ..NpcShop::default()
        });
        let trade = n.open_trade(42, 200).expect("trade opens");
        assert_eq!(trade.player_id, 42);
        assert_eq!(trade.npc_id, 50);
        assert_eq!(trade.opened_at_tick, 200);
        assert_eq!(trade.shop.items.len(), 1);
        assert_eq!(n.get_active_trades().len(), 1);
    }

    #[test]
    fn test_close_trade_returns_some_for_existing_session() {
        let mut n = Npc::new(50, "M".into());
        n.set_shop(NpcShop {
            items: vec![make_item(1, "x", 1, 1)],
            ..NpcShop::default()
        });
        n.open_trade(7, 0);
        let closed = n.close_trade(7);
        assert!(closed.is_some());
        assert!(!n.has_trade_with(7));
    }

    #[test]
    fn test_close_trade_returns_none_for_unknown_player() {
        let mut n = Npc::new(50, "M".into());
        assert!(n.close_trade(404).is_none());
    }

    #[test]
    fn test_open_trade_overwrites_previous_session() {
        let mut n = Npc::new(50, "M".into());
        n.set_shop(NpcShop {
            items: vec![make_item(1, "x", 1, 1)],
            ..NpcShop::default()
        });
        n.open_trade(42, 100);
        n.open_trade(42, 200);
        assert_eq!(n.get_active_trades().len(), 1);
        let trade = n.get_active_trades().get(&42).unwrap();
        assert_eq!(trade.opened_at_tick, 200);
    }

    #[test]
    fn test_active_trades_mut_allows_mutation() {
        let mut n = Npc::new(1, "M".into());
        n.set_shop(NpcShop {
            items: vec![],
            ..NpcShop::default()
        });
        n.open_trade(1, 0);
        n.open_trade(2, 0);
        n.active_trades_mut().clear();
        assert!(n.get_active_trades().is_empty());
    }

    #[test]
    fn test_restore_shop_no_op_when_already_set() {
        let mut n = Npc::new(1, "M".into());
        n.set_shop(NpcShop {
            items: vec![make_item(1, "a", 1, 0)],
            currency_id: 42,
            discount_percent: 10,
        });
        n.restore_shop_from_legacy_items();
        // Should keep currency_id=42, not reset to default.
        assert_eq!(n.get_shop().unwrap().currency_id, 42);
    }

    #[test]
    fn test_restore_shop_uses_default_currency() {
        let mut n = Npc::new(1, "M".into());
        n.shop_items.push(make_item(1, "a", 1, 0));
        n.restore_shop_from_legacy_items();
        let shop = n.get_shop().unwrap();
        assert_eq!(shop.currency_id, DEFAULT_NPC_CURRENCY_ID);
    }

    #[test]
    fn test_restore_shop_skips_when_no_legacy_items() {
        let mut n = Npc::new(1, "M".into());
        n.restore_shop_from_legacy_items();
        assert!(n.get_shop().is_none());
    }

    #[test]
    fn test_calculate_random_walk_zero_radius_returns_none() {
        let pos = Position::new(10, 10, 7);
        assert!(Npc::calculate_random_walk(pos, pos, 0).is_none());
    }

    #[test]
    fn test_calculate_random_walk_different_floor_returns_none() {
        let cur = Position::new(10, 10, 7);
        let spawn = Position::new(10, 10, 8);
        assert!(Npc::calculate_random_walk(cur, spawn, 5).is_none());
    }

    #[test]
    fn test_calculate_random_walk_all_blocked_returns_none() {
        let pos = Position::new(10, 10, 7);
        let result = Npc::calculate_random_walk_with(pos, pos, 1, |_| false);
        assert!(result.is_none());
    }

    #[test]
    fn test_calculate_random_walk_at_radius_edge_only_inward() {
        // At east edge (radius=1), West is the only inward direction guaranteed to stay in radius.
        let spawn = Position::new(10, 10, 7);
        let cur = Position::new(11, 10, 7); // 1 east of spawn, radius 1
        let dir = Npc::calculate_random_walk(cur, spawn, 1).expect("must find direction");
        let next = cur + dir;
        let dx = (next.x as i32 - spawn.x as i32).abs();
        let dy = (next.y as i32 - spawn.y as i32).abs();
        assert!(dx.max(dy) <= 1, "direction took us out of radius");
    }

    #[test]
    fn test_set_player_interaction_records_topic() {
        let mut n = Npc::new(1, "X".into());
        n.set_player_interaction(42, 7);
        assert!(n.is_interacting_with_player(42));
        assert_eq!(n.player_interactions.get(&42), Some(&7));
        assert_eq!(n.player_interactions_order, vec![42]);
    }

    #[test]
    fn test_set_player_interaction_updates_topic_in_place() {
        let mut n = Npc::new(1, "X".into());
        n.set_player_interaction(42, 7);
        n.set_player_interaction(42, 99);
        // Same player, new topic — topic updates, order list does NOT duplicate.
        assert_eq!(n.player_interactions.get(&42), Some(&99));
        assert_eq!(n.player_interactions_order, vec![42]);
    }

    #[test]
    fn test_set_player_interaction_preserves_arrival_order() {
        let mut n = Npc::new(1, "X".into());
        n.set_player_interaction(10, 1);
        n.set_player_interaction(20, 1);
        n.set_player_interaction(30, 1);
        assert_eq!(n.player_interactions_order, vec![10, 20, 30]);
    }

    #[test]
    fn test_remove_player_interaction_clears_both_maps() {
        let mut n = Npc::new(1, "X".into());
        n.set_player_interaction(10, 1);
        n.set_player_interaction(20, 1);
        n.remove_player_interaction(10);
        assert!(!n.is_interacting_with_player(10));
        assert_eq!(n.player_interactions_order, vec![20]);
    }

    #[test]
    fn test_remove_player_interaction_no_op_if_unknown() {
        let mut n = Npc::new(1, "X".into());
        n.set_player_interaction(10, 1);
        n.remove_player_interaction(99);
        assert!(n.is_interacting_with_player(10));
        assert_eq!(n.player_interactions_order, vec![10]);
    }

    #[test]
    fn test_can_interact_within_range_same_floor() {
        let mut n = Npc::new(1, "X".into());
        n.current_position = Position::new(100, 100, 7);
        assert!(n.can_interact(&Position::new(102, 102, 7), 4));
        assert!(n.can_interact(&Position::new(104, 100, 7), 4));
    }

    #[test]
    fn test_can_interact_out_of_range_returns_false() {
        let mut n = Npc::new(1, "X".into());
        n.current_position = Position::new(100, 100, 7);
        assert!(!n.can_interact(&Position::new(105, 100, 7), 4));
    }

    #[test]
    fn test_can_interact_different_floor_returns_false() {
        let mut n = Npc::new(1, "X".into());
        n.current_position = Position::new(100, 100, 7);
        assert!(!n.can_interact(&Position::new(100, 100, 8), 99));
    }

    #[test]
    fn test_can_interact_zero_range_only_same_tile() {
        let mut n = Npc::new(1, "X".into());
        n.current_position = Position::new(100, 100, 7);
        assert!(n.can_interact(&Position::new(100, 100, 7), 0));
        assert!(!n.can_interact(&Position::new(101, 100, 7), 0));
    }

    // ─── Audit fixes (monster+npc audit) ───

    #[test]
    fn test_can_interact_chebyshev_boundary_at_range() {
        // Audit: confirm Chebyshev metric — exact boundary (max(dx,dy)=range)
        // is INSIDE; one tile further is OUT. Diagonal at the corner counts
        // because Chebyshev takes the max of the axes (not Euclidean).
        let mut n = Npc::new(1, "X".into());
        n.current_position = Position::new(100, 100, 7);
        // Cardinal exactly at range = 4.
        assert!(n.can_interact(&Position::new(104, 100, 7), 4));
        assert!(n.can_interact(&Position::new(100, 104, 7), 4));
        // Diagonal at the corner of the 4-radius box: max(4,4) = 4 → still in.
        assert!(n.can_interact(&Position::new(104, 104, 7), 4));
        // Just over.
        assert!(!n.can_interact(&Position::new(105, 100, 7), 4));
        assert!(!n.can_interact(&Position::new(104, 105, 7), 4));
    }

    #[test]
    fn test_get_shop_for_player_falls_back_to_default() {
        let mut n = Npc::new(1, "Merchant".into());
        n.set_shop(NpcShop {
            items: vec![make_item(1, "default", 5, 1)],
            ..NpcShop::default()
        });
        // No per-player override → returns default shop.
        let shop = n.get_shop_for_player(42).expect("default shop must exist");
        assert_eq!(shop.items.len(), 1);
        assert_eq!(shop.items[0].name, "default");
    }

    #[test]
    fn test_get_shop_for_player_uses_override_when_set() {
        let mut n = Npc::new(1, "Merchant".into());
        n.set_shop(NpcShop {
            items: vec![make_item(1, "default", 5, 1)],
            ..NpcShop::default()
        });
        n.set_player_shop(
            42,
            NpcShop {
                items: vec![make_item(2, "vip", 1000, 500)],
                ..NpcShop::default()
            },
        );
        // Player 42 sees VIP shop.
        let shop = n.get_shop_for_player(42).expect("override must exist");
        assert_eq!(shop.items[0].name, "vip");
        // Player 99 (no override) still sees default.
        let shop = n.get_shop_for_player(99).expect("default must remain");
        assert_eq!(shop.items[0].name, "default");
    }

    #[test]
    fn test_get_shop_for_player_no_default_returns_none() {
        let n = Npc::new(1, "Quester".into());
        // No shop at all.
        assert!(n.get_shop_for_player(42).is_none());
    }

    #[test]
    fn test_remove_player_shop_clears_override() {
        let mut n = Npc::new(1, "Merchant".into());
        n.set_player_shop(
            42,
            NpcShop {
                items: vec![make_item(2, "vip", 1000, 500)],
                ..NpcShop::default()
            },
        );
        let removed = n.remove_player_shop(42);
        assert!(removed.is_some());
        // After removal, no override left.
        assert!(n.get_shop_for_player(42).is_none());
    }

    #[test]
    fn test_random_walk_with_explicit_rng_is_reproducible() {
        use rand::rngs::SmallRng;
        use rand::SeedableRng;
        let spawn = Position::new(100, 100, 7);
        let cur = Position::new(100, 100, 7);
        let mut rng_a = SmallRng::seed_from_u64(0xDEAD_BEEF);
        let mut rng_b = SmallRng::seed_from_u64(0xDEAD_BEEF);
        let dir_a = Npc::calculate_random_walk_with_rng(cur, spawn, 5, |_| true, &mut rng_a);
        let dir_b = Npc::calculate_random_walk_with_rng(cur, spawn, 5, |_| true, &mut rng_b);
        assert!(dir_a.is_some());
        // Same seed → same direction (regression guard for RNG plumbing).
        assert_eq!(dir_a, dir_b);
    }

    #[test]
    fn test_default_npc_currency_id_constant() {
        assert_eq!(DEFAULT_NPC_CURRENCY_ID, 2148);
    }

    #[test]
    fn test_npc_clone_independent_shop() {
        let mut n = Npc::new(1, "X".into());
        n.set_shop(NpcShop {
            items: vec![make_item(1, "a", 1, 0)],
            ..NpcShop::default()
        });
        let mut n2 = n.clone();
        n2.clear_shop();
        assert!(n.get_shop().is_some());
        assert!(n2.get_shop().is_none());
    }

    #[test]
    fn test_shop_item_clone_eq() {
        let a = make_item(7, "rope", 50, 15);
        let b = a.clone();
        assert_eq!(a, b);
    }

    #[test]
    fn test_npc_shop_eq() {
        let s1 = NpcShop {
            items: vec![make_item(1, "a", 1, 1)],
            currency_id: 42,
            discount_percent: 5,
        };
        let s2 = s1.clone();
        assert_eq!(s1, s2);
    }

    #[test]
    fn test_npc_trade_state_eq_clone() {
        let a = NpcTradeState {
            player_id: 1,
            npc_id: 2,
            shop: NpcShop::default(),
            opened_at_tick: 100,
        };
        let b = a.clone();
        assert_eq!(a, b);
    }
}
