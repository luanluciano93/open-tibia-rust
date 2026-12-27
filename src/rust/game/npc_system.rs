//! NPC system - dialogue, merchant flow, and action generation.
//!
//! This module exposes the new action-based API requested for NPC/shop handling
//! and keeps compatibility wrappers used by the current `game.rs`.

use crate::creatures::npc::dialogue::DialogueManager;
use crate::creatures::npc::npc::{Npc, ShopItem};
use crate::creatures::player::player::Player;
use crate::enums::creature::CreatureType;
use crate::game::game::{GameWorld, WorldToPlayerMessage};
use crate::items::item_type;
use crate::utils::definitions::{CreatureId, Direction, Position};
use std::collections::HashMap;
use tracing::debug;

// C++ Npc::canInteract defaults to range = 4 (creatures/npcs/npc.cpp:151).
// Player must be within Chebyshev distance 4 (and same z) to greet/maintain
// dialogue with an NPC.
const MAX_GREET_DISTANCE: i32 = 4;
const MAX_BUY_SELL_COUNT: u16 = 100;
const DEFAULT_ITEM_WEIGHT: u32 = 100;
const GOLD_COIN_CLIENT_ID: u16 = 3031;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NpcAction {
    OpenShopWindow {
        player_id: u32,
        npc_id: u32,
        items: Vec<ShopItem>,
    },
    CloseShopWindow {
        player_id: u32,
    },
    BuyResult {
        player_id: u32,
        item_id: u16,
        count: u16,
        total_cost: u32,
        success: bool,
        error: Option<String>,
    },
    SellResult {
        player_id: u32,
        item_id: u16,
        count: u16,
        total_earned: u32,
        success: bool,
        error: Option<String>,
    },
    NpcSay {
        npc_id: u32,
        text: String,
        target_player_id: Option<u32>,
    },
    StartDialogue {
        player_id: u32,
        npc_id: u32,
        greeting: String,
    },
    EndDialogue {
        player_id: u32,
        npc_id: u32,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlayerTradeContext {
    pub name: String,
    pub gold: u32,
    pub free_capacity: u32,
    pub inventory: HashMap<u16, u32>,
    pub storage: HashMap<i32, i32>,
    pub inventory_slot_limit: u8,
}

impl PlayerTradeContext {
    pub fn new() -> Self {
        Self {
            inventory_slot_limit: 10,
            ..Self::default()
        }
    }

    pub fn item_count(&self, item_id: u16) -> u32 {
        self.inventory.get(&item_id).copied().unwrap_or(0)
    }

    pub fn set_item_count(&mut self, item_id: u16, count: u32) {
        if count == 0 {
            self.inventory.remove(&item_id);
        } else {
            self.inventory.insert(item_id, count);
        }
    }

    pub fn remove_item(&mut self, item_id: u16, count: u32) -> bool {
        let current = self.item_count(item_id);
        if current < count {
            return false;
        }
        self.set_item_count(item_id, current - count);
        true
    }

    pub fn add_item(&mut self, item_id: u16, count: u32) {
        let next = self.item_count(item_id).saturating_add(count);
        self.set_item_count(item_id, next);
    }

    pub fn occupied_slots(&self) -> u32 {
        self.inventory
            .iter()
            .map(|(&item_id, &count)| {
                if count == 0 {
                    return 0;
                }
                if is_stackable_item(item_id) {
                    1
                } else {
                    count
                }
            })
            .sum()
    }

    pub fn can_receive_item(&self, item_id: u16, count: u32, with_backpack: bool) -> bool {
        if count == 0 {
            return false;
        }

        let occupied = self.occupied_slots();
        let limit = self.inventory_slot_limit.max(1) as u32;

        if with_backpack {
            return occupied < limit;
        }

        if is_stackable_item(item_id) {
            if self.inventory.contains_key(&item_id) {
                true
            } else {
                occupied.saturating_add(1) <= limit
            }
        } else {
            occupied.saturating_add(count) <= limit
        }
    }

    pub fn can_afford(&self, amount: u32) -> bool {
        self.gold >= amount
    }

    pub fn spend_gold(&mut self, amount: u32) -> bool {
        if !self.can_afford(amount) {
            return false;
        }
        self.gold -= amount;
        true
    }

    pub fn add_gold(&mut self, amount: u32) {
        self.gold = self.gold.saturating_add(amount);
    }

    pub fn get_storage(&self, key: i32) -> i32 {
        self.storage.get(&key).copied().unwrap_or(-1)
    }

    pub fn set_storage(&mut self, key: i32, value: i32) {
        if value == -1 {
            self.storage.remove(&key);
        } else {
            self.storage.insert(key, value);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShopItemData {
    pub item_id: u16,
    pub sub_type: u8,
    pub name: String,
    pub weight: u32,
    pub buy_price: u32,
    pub sell_price: u32,
}

#[derive(Debug, Default)]
pub struct NpcSystem {
    pub dialogue_manager: DialogueManager,
    pub npcs: HashMap<CreatureId, Npc>,
    player_contexts: HashMap<CreatureId, PlayerTradeContext>,
    player_trades: HashMap<CreatureId, CreatureId>,
    current_tick: u64,
    pending_walks: Vec<(CreatureId, Direction)>,
}

impl NpcSystem {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_current_tick(&mut self, current_tick: u64) {
        self.current_tick = current_tick;
        self.dialogue_manager.set_current_tick(current_tick);
    }

    /// Remove all per-player state (trade context, active trade).
    /// Called on player disconnect to prevent unbounded memory growth.
    pub fn clear_player(&mut self, player_id: CreatureId) {
        self.player_contexts.remove(&player_id);
        self.player_trades.remove(&player_id);
    }

    pub fn register_npc(&mut self, mut npc: Npc) {
        npc.restore_shop_from_legacy_items();
        self.npcs.insert(npc.creature_id, npc);
    }

    pub fn npc(&self, npc_id: CreatureId) -> Option<&Npc> {
        self.npcs.get(&npc_id)
    }

    pub fn npc_mut(&mut self, npc_id: CreatureId) -> Option<&mut Npc> {
        self.npcs.get_mut(&npc_id)
    }

    pub fn set_player_context(&mut self, player_id: CreatureId, context: PlayerTradeContext) {
        self.player_contexts.insert(player_id, context);
    }

    pub fn player_context(&self, player_id: CreatureId) -> Option<&PlayerTradeContext> {
        self.player_contexts.get(&player_id)
    }

    pub fn player_context_mut(&mut self, player_id: CreatureId) -> Option<&mut PlayerTradeContext> {
        self.player_contexts.get_mut(&player_id)
    }

    pub fn set_player_storage(&mut self, player_id: CreatureId, key: i32, value: i32) {
        self.player_contexts
            .entry(player_id)
            .or_insert_with(PlayerTradeContext::new)
            .set_storage(key, value);
    }

    pub fn get_player_storage(&self, player_id: CreatureId, key: i32) -> i32 {
        self.player_contexts
            .get(&player_id)
            .map(|ctx| ctx.get_storage(key))
            .unwrap_or(-1)
    }

    pub fn take_pending_walks(&mut self) -> Vec<(CreatureId, Direction)> {
        std::mem::take(&mut self.pending_walks)
    }

    pub fn process_greet(
        &mut self,
        player_id: u32,
        npc_id: u32,
        player_pos: Position,
        npc_pos: Position,
    ) -> Vec<NpcAction> {
        if player_pos.z != npc_pos.z || player_pos.distance_to(&npc_pos) > MAX_GREET_DISTANCE {
            return vec![NpcAction::NpcSay {
                npc_id,
                text: "Come closer if you want to talk.".to_string(),
                target_player_id: Some(player_id),
            }];
        }

        if self
            .dialogue_manager
            .get_state(player_id)
            .map(|state| state.npc_id)
            .is_some_and(|existing| existing != npc_id)
        {
            let _ = self.process_close_trade(player_id);
        }

        let Some(npc) = self.npcs.get(&npc_id) else {
            return vec![NpcAction::NpcSay {
                npc_id,
                text: "I am not ready to talk yet.".to_string(),
                target_player_id: Some(player_id),
            }];
        };

        if !npc.allow_multi_focus {
            if let Some(focused_player) = self.dialogue_manager.get_npc_focus(npc_id) {
                if focused_player != player_id {
                    return vec![NpcAction::NpcSay {
                        npc_id,
                        text: "Sorry, one moment please.".to_string(),
                        target_player_id: Some(player_id),
                    }];
                }
            }
        }

        if !self.dialogue_manager.is_in_dialogue(player_id)
            && self
                .dialogue_manager
                .start_dialogue(player_id, npc_id)
                .is_err()
        {
            return vec![NpcAction::NpcSay {
                npc_id,
                text: "I am busy right now.".to_string(),
                target_player_id: Some(player_id),
            }];
        }

        self.dialogue_manager.update_interaction(player_id);

        let greeting = self.build_greeting(player_id, npc_id);
        let mut actions = vec![
            NpcAction::StartDialogue {
                player_id,
                npc_id,
                greeting: greeting.clone(),
            },
            NpcAction::NpcSay {
                npc_id,
                text: greeting,
                target_player_id: Some(player_id),
            },
        ];

        if let Some(npc) = self.npcs.get_mut(&npc_id) {
            npc.focus_creature = Some(player_id);
            npc.current_position = npc_pos;
        }

        if let Some(open_shop) = self.open_trade_for_player(player_id, npc_id) {
            actions.push(open_shop);
        }

        actions
    }

    pub fn process_player_message(&mut self, player_id: u32, text: &str) -> Vec<NpcAction> {
        let Some(state) = self.dialogue_manager.get_state(player_id).cloned() else {
            return Vec::new();
        };

        self.dialogue_manager.update_interaction(player_id);
        let lower = text.trim().to_lowercase();

        if lower.contains("trade") || lower.contains("offers") || lower.contains("shop") {
            if let Some(open_shop) = self.open_trade_for_player(player_id, state.npc_id) {
                return vec![open_shop];
            }

            return vec![NpcAction::NpcSay {
                npc_id: state.npc_id,
                text: "I am not selling anything right now.".to_string(),
                target_player_id: Some(player_id),
            }];
        }

        if lower.contains("bye") || lower.contains("farewell") {
            return self.process_close_trade(player_id);
        }

        if lower.contains("mission") || lower.contains("quest") {
            let storage_key = quest_storage_key(state.npc_id);
            let storage_value = self.get_player_storage(player_id, storage_key);
            if storage_value < 1 {
                self.set_player_storage(player_id, storage_key, 1);
                self.dialogue_manager.set_topic(player_id, "quest_started");
                return vec![NpcAction::NpcSay {
                    npc_id: state.npc_id,
                    text: "I have marked your task. Come back when it is done.".to_string(),
                    target_player_id: Some(player_id),
                }];
            }

            return vec![NpcAction::NpcSay {
                npc_id: state.npc_id,
                text: "You are already working on it.".to_string(),
                target_player_id: Some(player_id),
            }];
        }

        vec![NpcAction::NpcSay {
            npc_id: state.npc_id,
            text: "Say 'trade', 'quest', or 'bye'.".to_string(),
            target_player_id: Some(player_id),
        }]
    }

    pub fn process_buy(
        &mut self,
        player_id: u32,
        item_id: u16,
        count: u16,
        ignore_cap: bool,
        with_backpack: bool,
    ) -> Vec<NpcAction> {
        let Some((_npc_id, trade)) = self.resolve_active_trade(player_id) else {
            return vec![NpcAction::BuyResult {
                player_id,
                item_id,
                count,
                total_cost: 0,
                success: false,
                error: Some("Trade is not open for this item.".to_string()),
            }];
        };

        let Some(shop_item) = trade
            .shop
            .items
            .iter()
            .find(|item| item.item_id == item_id)
            .cloned()
        else {
            return vec![NpcAction::BuyResult {
                player_id,
                item_id,
                count,
                total_cost: 0,
                success: false,
                error: Some("This item is not for sale.".to_string()),
            }];
        };

        if count == 0 || count > MAX_BUY_SELL_COUNT {
            return vec![NpcAction::BuyResult {
                player_id,
                item_id,
                count,
                total_cost: 0,
                success: false,
                error: Some("Count must be between 1 and 100.".to_string()),
            }];
        }

        if shop_item.buy_price == 0 {
            return vec![NpcAction::BuyResult {
                player_id,
                item_id,
                count,
                total_cost: 0,
                success: false,
                error: Some("This item is not for sale.".to_string()),
            }];
        }

        let unit_price = apply_discount(shop_item.buy_price, trade.shop.discount_percent);
        let backpack_cost = if with_backpack { 20 } else { 0 };
        let total_cost = unit_price
            .saturating_mul(count as u32)
            .saturating_add(backpack_cost);
        let required_weight = item_weight(shop_item.item_id).saturating_mul(count as u32);

        let Some(player) = self.player_contexts.get_mut(&player_id) else {
            return vec![NpcAction::BuyResult {
                player_id,
                item_id,
                count,
                total_cost,
                success: false,
                error: Some("Player context unavailable.".to_string()),
            }];
        };

        if !player.can_afford(total_cost) {
            return vec![NpcAction::BuyResult {
                player_id,
                item_id,
                count,
                total_cost,
                success: false,
                error: Some("You do not have enough gold.".to_string()),
            }];
        }

        if !ignore_cap && player.free_capacity < required_weight {
            return vec![NpcAction::BuyResult {
                player_id,
                item_id,
                count,
                total_cost,
                success: false,
                error: Some("You do not have enough capacity.".to_string()),
            }];
        }

        if !player.can_receive_item(shop_item.item_id, count as u32, with_backpack) {
            return vec![NpcAction::BuyResult {
                player_id,
                item_id,
                count,
                total_cost,
                success: false,
                error: Some("You do not have enough room.".to_string()),
            }];
        }

        let _ = player.spend_gold(total_cost);
        player.add_item(shop_item.item_id, count as u32);
        if !ignore_cap {
            player.free_capacity = player.free_capacity.saturating_sub(required_weight);
        }
        self.dialogue_manager.update_interaction(player_id);

        vec![NpcAction::BuyResult {
            player_id,
            item_id,
            count,
            total_cost,
            success: true,
            error: None,
        }]
    }

    pub fn process_sell(&mut self, player_id: u32, item_id: u16, count: u16) -> Vec<NpcAction> {
        let Some((_npc_id, trade)) = self.resolve_active_trade(player_id) else {
            return vec![NpcAction::SellResult {
                player_id,
                item_id,
                count,
                total_earned: 0,
                success: false,
                error: Some("Trade is not open for this item.".to_string()),
            }];
        };

        let Some(shop_item) = trade
            .shop
            .items
            .iter()
            .find(|item| item.item_id == item_id)
            .cloned()
        else {
            return vec![NpcAction::SellResult {
                player_id,
                item_id,
                count,
                total_earned: 0,
                success: false,
                error: Some("This NPC does not buy that item.".to_string()),
            }];
        };

        if count == 0 || count > MAX_BUY_SELL_COUNT {
            return vec![NpcAction::SellResult {
                player_id,
                item_id,
                count,
                total_earned: 0,
                success: false,
                error: Some("Count must be between 1 and 100.".to_string()),
            }];
        }

        if shop_item.sell_price == 0 {
            return vec![NpcAction::SellResult {
                player_id,
                item_id,
                count,
                total_earned: 0,
                success: false,
                error: Some("This NPC does not buy that item.".to_string()),
            }];
        }

        let total_earned = shop_item.sell_price.saturating_mul(count as u32);
        let currency_id = normalized_currency_id(trade.shop.currency_id);
        let Some(player) = self.player_contexts.get_mut(&player_id) else {
            return vec![NpcAction::SellResult {
                player_id,
                item_id,
                count,
                total_earned,
                success: false,
                error: Some("Player context unavailable.".to_string()),
            }];
        };

        if player.item_count(item_id) < count as u32 {
            return vec![NpcAction::SellResult {
                player_id,
                item_id,
                count,
                total_earned,
                success: false,
                error: Some("You do not have enough of this item.".to_string()),
            }];
        }

        if !player.can_receive_item(currency_id, total_earned, false) {
            return vec![NpcAction::SellResult {
                player_id,
                item_id,
                count,
                total_earned,
                success: false,
                error: Some("You have no room for the payment.".to_string()),
            }];
        }

        let sold_weight = item_weight(item_id).saturating_mul(count as u32);
        let _ = player.remove_item(item_id, count as u32);
        player.add_gold(total_earned);
        player.add_item(currency_id, total_earned);
        player.free_capacity = player.free_capacity.saturating_add(sold_weight);
        self.dialogue_manager.update_interaction(player_id);

        vec![NpcAction::SellResult {
            player_id,
            item_id,
            count,
            total_earned,
            success: true,
            error: None,
        }]
    }

    pub fn process_close_trade(&mut self, player_id: u32) -> Vec<NpcAction> {
        let mut actions = self.close_shop_window_only(player_id);
        let Some(dialogue) = self.dialogue_manager.end_dialogue(player_id) else {
            return actions;
        };

        if let Some(npc) = self.npcs.get_mut(&dialogue.npc_id) {
            if npc.focus_creature == Some(player_id) {
                npc.focus_creature = None;
            }
        }

        actions.push(NpcAction::NpcSay {
            npc_id: dialogue.npc_id,
            text: "bye".to_string(),
            target_player_id: Some(player_id),
        });
        actions.push(NpcAction::EndDialogue {
            player_id,
            npc_id: dialogue.npc_id,
        });
        actions
    }

    pub fn process_close_shop(&mut self, player_id: u32) -> Vec<NpcAction> {
        self.close_shop_window_only(player_id)
    }

    pub fn process_npc_tick(&mut self, current_tick: u64) -> Vec<NpcAction> {
        self.set_current_tick(current_tick);
        let mut actions = Vec::new();

        for (player_id, _npc_id) in self.dialogue_manager.check_timeouts(current_tick) {
            actions.extend(self.process_close_trade(player_id));
        }

        let npc_ids = self.npcs.keys().copied().collect::<Vec<_>>();
        for npc_id in npc_ids {
            let should_walk = self
                .npcs
                .get(&npc_id)
                .map(|npc| {
                    npc.focus_creature.is_none()
                        && npc.get_active_trades().is_empty()
                        && npc.spawn_radius > 0
                        && current_tick.saturating_sub(npc.last_walk_tick)
                            >= random_walk_interval_ticks(npc_id)
                })
                .unwrap_or(false);

            if !should_walk {
                continue;
            }

            let Some(npc) = self.npcs.get_mut(&npc_id) else {
                continue;
            };

            if let Some(direction) = Npc::calculate_random_walk(
                npc.current_position,
                npc.spawn_position,
                npc.spawn_radius,
            ) {
                npc.current_position = npc.current_position + direction;
                npc.last_walk_tick = current_tick;
                self.pending_walks.push((npc_id, direction));
            }
        }

        actions
    }

    fn resolve_active_trade(
        &self,
        player_id: CreatureId,
    ) -> Option<(CreatureId, crate::creatures::npc::npc::NpcTradeState)> {
        let npc_id = self.player_trades.get(&player_id).copied()?;
        let trade = self
            .npcs
            .get(&npc_id)?
            .get_active_trades()
            .get(&player_id)?
            .clone();
        Some((npc_id, trade))
    }

    fn open_trade_for_player(
        &mut self,
        player_id: CreatureId,
        npc_id: CreatureId,
    ) -> Option<NpcAction> {
        let trade = self
            .npcs
            .get_mut(&npc_id)?
            .open_trade(player_id, self.current_tick)?;
        self.player_trades.insert(player_id, npc_id);
        Some(NpcAction::OpenShopWindow {
            player_id,
            npc_id,
            items: trade.shop.items,
        })
    }

    fn close_shop_window_only(&mut self, player_id: CreatureId) -> Vec<NpcAction> {
        let Some(npc_id) = self.player_trades.remove(&player_id) else {
            return Vec::new();
        };

        if let Some(npc) = self.npcs.get_mut(&npc_id) {
            let _ = npc.close_trade(player_id);
        }

        vec![NpcAction::CloseShopWindow { player_id }]
    }

    fn build_greeting(&self, player_id: CreatureId, npc_id: CreatureId) -> String {
        let player_name = self
            .player_contexts
            .get(&player_id)
            .map(|player| player.name.as_str())
            .filter(|name| !name.is_empty())
            .unwrap_or("traveler");

        if self.npcs.get(&npc_id).and_then(Npc::get_shop).is_some() {
            format!("Hello, {}. Have a look at my offers.", player_name)
        } else {
            format!("Hello, {}.", player_name)
        }
    }

    fn ensure_runtime_npc(
        &mut self,
        world: &mut GameWorld,
        npc_id: CreatureId,
        npc_name: &str,
        npc_pos: Position,
    ) {
        if let Some(existing) = world.npcs.get(&npc_id).cloned() {
            self.register_npc(existing);
        } else if !self.npcs.contains_key(&npc_id) {
            let npc = Npc::new(npc_id, npc_name.to_string()).with_spawn(npc_pos, 0);
            world.npcs.insert(npc_id, npc.clone());
            self.register_npc(npc);
        }

        if let Some(npc) = self.npcs.get_mut(&npc_id) {
            npc.current_position = npc_pos;
            world.npcs.insert(npc_id, npc.clone());
        }
    }

    fn sync_player_from_world(&mut self, world: &GameWorld, player_id: CreatureId) {
        let Some(player) = world.players.get(&player_id) else {
            return;
        };

        self.player_contexts
            .insert(player_id, player_context_from_player(player));
    }
}

pub fn handle_greet(
    world: &mut GameWorld,
    npc_sys: &mut NpcSystem,
    player_id: CreatureId,
    npc_id: u32,
) {
    let (npc_pos, npc_name) = match world.creatures.get(&npc_id) {
        Some(creature) if creature.creature_type == CreatureType::Npc => {
            (creature.position, creature.name.clone())
        }
        _ => {
            debug!("Greet: NPC {} not found", npc_id);
            return;
        }
    };

    let player_pos = match world.creatures.get(&player_id) {
        Some(creature) => creature.position,
        None => return,
    };

    npc_sys.set_current_tick(world.tick_count);
    npc_sys.sync_player_from_world(world, player_id);
    npc_sys.ensure_runtime_npc(world, npc_id, &npc_name, npc_pos);

    let actions = npc_sys.process_greet(player_id, npc_id, player_pos, npc_pos);
    apply_actions(world, npc_sys, actions);
}

pub fn handle_npc_say(
    world: &mut GameWorld,
    npc_sys: &mut NpcSystem,
    player_id: CreatureId,
    text: &str,
) -> bool {
    let Some(dialogue) = npc_sys.dialogue_manager.get_state(player_id).cloned() else {
        return false;
    };

    npc_sys.set_current_tick(world.tick_count);
    npc_sys.sync_player_from_world(world, player_id);

    if let Some(lua) = world.lua.as_ref() {
        if try_npc_lua_callback(lua, dialogue.npc_id, player_id, text) {
            npc_sys.dialogue_manager.update_interaction(player_id);
            return true;
        }
    }

    let actions = npc_sys.process_player_message(player_id, text);
    if actions.is_empty() {
        return false;
    }

    apply_actions(world, npc_sys, actions);
    true
}

/// Close NPC dialogue for a player (0x9E CloseNpcChannel).
///
/// Returns `true` if the player had an active NPC dialogue that was ended.
pub fn handle_close_npc(npc_sys: &mut NpcSystem, player_id: CreatureId) -> bool {
    let had_dialogue = npc_sys.dialogue_manager.is_in_dialogue(player_id);
    let _ = npc_sys.process_close_trade(player_id);
    had_dialogue
}

/// Close the shop window for a player.
///
/// Returns `true` if the player had an active shop that was closed,
/// `false` if there was no active shop (C++ `Player::closeShopWindow`
/// returns false when `!shopOwner` and does NOT send `sendCloseShop`).
///
/// **The caller in game.rs should ONLY send `WorldToPlayerMessage::CloseShop`
/// when this function returns `true`**, matching C++ behavior where
/// `closeShopWindow` guards the `sendCloseShop` call.
pub fn handle_close_shop(npc_sys: &mut NpcSystem, player_id: CreatureId) -> bool {
    let had_trade = npc_sys.player_trades.contains_key(&player_id);
    let _ = npc_sys.process_close_shop(player_id);
    had_trade
}

pub fn get_shop_items_for_player(
    npc_sys: &NpcSystem,
    player_id: CreatureId,
) -> Option<Vec<ShopItemData>> {
    let npc_id = npc_sys.player_trades.get(&player_id).copied()?;
    let trade = npc_sys
        .npcs
        .get(&npc_id)?
        .get_active_trades()
        .get(&player_id)?;

    Some(trade.shop.items.iter().map(shop_item_to_data).collect())
}

pub fn process_npc_timeouts(npc_sys: &mut NpcSystem, current_tick: u64) {
    let _ = npc_sys.process_npc_tick(current_tick);
}

pub fn build_sale_list(
    world: &GameWorld,
    player_id: CreatureId,
    items: &[ShopItemData],
) -> Vec<(u16, u32)> {
    let player = match world.players.get(&player_id) {
        Some(player) => player,
        None => return Vec::new(),
    };

    items
        .iter()
        .filter_map(|item| {
            let count = player_item_count(player, item.item_id);
            if count > 0 {
                Some((item.item_id, count))
            } else {
                None
            }
        })
        .collect()
}

fn apply_actions(world: &mut GameWorld, npc_sys: &NpcSystem, actions: Vec<NpcAction>) {
    for action in actions {
        match action {
            NpcAction::OpenShopWindow {
                player_id,
                npc_id,
                items,
            } => {
                let npc_name = world
                    .creatures
                    .get(&npc_id)
                    .map(|creature| creature.name.clone())
                    .or_else(|| npc_sys.npcs.get(&npc_id).map(|npc| npc.type_name.clone()))
                    .unwrap_or_else(|| "NPC".to_string());

                let shop_items = items.iter().map(shop_item_to_data).collect::<Vec<_>>();
                let sale_list = build_sale_list(world, player_id, &shop_items);

                world.send_to_player(
                    player_id,
                    WorldToPlayerMessage::OpenShop {
                        npc_name,
                        items: shop_items,
                    },
                );
                world.send_to_player(
                    player_id,
                    WorldToPlayerMessage::ShopSaleList { items: sale_list },
                );
            }
            NpcAction::CloseShopWindow { player_id } => {
                world.send_to_player(player_id, WorldToPlayerMessage::CloseShop);
            }
            NpcAction::BuyResult {
                player_id,
                success,
                error,
                ..
            } => {
                // C++ Npc::onPlayerBuyItem delegates to Lua callback which
                // sends the buy confirmation via player:sendTextMessage.
                // The Rust fallback NPC system only sends on error; success
                // is silent here because game.rs::handle_buy_item already
                // sends its own confirmation + stats + sale-list refresh.
                if !success {
                    let text = error.unwrap_or_else(|| "Buy failed.".to_string());
                    world.send_to_player(
                        player_id,
                        WorldToPlayerMessage::TextMessage {
                            text,
                            message_type: 21, // MESSAGE_FAILURE (C++ value)
                        },
                    );
                }
            }
            NpcAction::SellResult {
                player_id,
                success,
                error,
                ..
            } => {
                // Same rationale as BuyResult — game.rs::handle_sell_item
                // sends its own confirmation. Only send error text here.
                if !success {
                    let text = error.unwrap_or_else(|| "Sell failed.".to_string());
                    world.send_to_player(
                        player_id,
                        WorldToPlayerMessage::TextMessage {
                            text,
                            message_type: 21, // MESSAGE_FAILURE (C++ value)
                        },
                    );
                }
            }
            NpcAction::NpcSay {
                npc_id,
                text,
                target_player_id,
            } => {
                let (name, position) = world
                    .creatures
                    .get(&npc_id)
                    .map(|creature| (creature.name.clone(), creature.position))
                    .unwrap_or_else(|| ("NPC".to_string(), Position::default()));

                // C++ enum is misleadingly named: TALKTYPE_PRIVATE_NP=10 is sent
                // by the SERVER for NPC->player speech (Lua npc:say defaults to
                // TALKTYPE_PRIVATE_NP, see npc_functions.cpp luaNpcSay parameter
                // default). OTClient maps wire value 10 -> MessageNpcFrom (NPC
                // bubble). TALKTYPE_PRIVATE_PN=12 is sent by the CLIENT when a
                // player talks to an NPC (see Game::playerSpeakToNpc).
                match target_player_id {
                    Some(player_id) => world.send_to_player(
                        player_id,
                        WorldToPlayerMessage::CreatureSay {
                            creature_id: npc_id,
                            name,
                            level: 0,
                            speak_type: 0x0A, // TALKTYPE_PRIVATE_NP (10) — NPC→player
                            position,
                            text,
                        },
                    ),
                    None => world.broadcast_in_range(
                        &position,
                        9,
                        7,
                        WorldToPlayerMessage::CreatureSay {
                            creature_id: npc_id,
                            name,
                            level: 0,
                            speak_type: 0x0A, // TALKTYPE_PRIVATE_NP (10) — NPC→player
                            position,
                            text,
                        },
                    ),
                }
            }
            NpcAction::StartDialogue { .. } | NpcAction::EndDialogue { .. } => {}
        }
    }
}

fn quest_storage_key(npc_id: CreatureId) -> i32 {
    500_000i32.saturating_add(npc_id as i32)
}

fn random_walk_interval_ticks(npc_id: CreatureId) -> u64 {
    100 + (npc_id as u64 % 101)
}

fn shop_item_to_data(item: &ShopItem) -> ShopItemData {
    ShopItemData {
        item_id: item.item_id,
        sub_type: item.subtype.min(u8::MAX as u16) as u8,
        name: item.name.clone(),
        weight: item_weight(item.item_id),
        buy_price: item.buy_price,
        sell_price: item.sell_price,
    }
}

fn item_weight(item_id: u16) -> u32 {
    item_type::get_item_type(item_id)
        .map(|item_type| item_type.weight)
        .filter(|weight| *weight > 0)
        .unwrap_or(DEFAULT_ITEM_WEIGHT)
}

fn is_stackable_item(item_id: u16) -> bool {
    item_type::get_item_type(item_id)
        .map(|item_type| item_type.flags.stackable)
        .unwrap_or(false)
}

fn apply_discount(price: u32, discount_percent: u8) -> u32 {
    if discount_percent == 0 {
        return price;
    }

    let kept = 100u32.saturating_sub(discount_percent.min(100) as u32);
    price.saturating_mul(kept) / 100
}

fn normalized_currency_id(currency_id: u16) -> u16 {
    if currency_id == 2148 {
        GOLD_COIN_CLIENT_ID
    } else {
        currency_id
    }
}

fn player_context_from_player(player: &Player) -> PlayerTradeContext {
    PlayerTradeContext {
        name: player.name.clone(),
        gold: player_item_count(player, GOLD_COIN_CLIENT_ID),
        free_capacity: player.capacity,
        inventory: inventory_counts(player),
        storage: player.storage.clone(),
        inventory_slot_limit: 10,
    }
}

fn inventory_counts(player: &Player) -> HashMap<u16, u32> {
    let mut counts = HashMap::new();
    for item in player
        .inventory
        .iter()
        .skip(1)
        .take(10)
        .filter_map(|slot| slot.as_ref())
    {
        *counts.entry(item.type_id).or_insert(0) += item.count.max(1) as u32;
    }
    counts
}

fn player_item_count(player: &Player, item_id: u16) -> u32 {
    player
        .inventory
        .iter()
        .skip(1)
        .take(10)
        .filter_map(|slot| slot.as_ref())
        .filter(|item| item.type_id == item_id)
        .map(|item| item.count.max(1) as u32)
        .sum()
}

fn try_npc_lua_callback(
    lua: &mlua::Lua,
    npc_id: CreatureId,
    player_id: CreatureId,
    text: &str,
) -> bool {
    let globals = lua.globals();

    if let Ok(func) = globals.get::<mlua::Function>("__onNpcSay") {
        match func.call::<bool>((npc_id, player_id, text.to_string())) {
            Ok(handled) => return handled,
            Err(error) => tracing::trace!("NPC Lua callback error: {}", error),
        }
    }

    if let Ok(npc_callbacks) = lua.named_registry_value::<mlua::Table>("__npc_callbacks") {
        if let Ok(handler) = npc_callbacks.get::<mlua::Function>(npc_id) {
            let npc_ud = lua.create_userdata(crate::lua::refs::LuaNpcRef(npc_id));
            let player_ud = lua.create_userdata(crate::lua::refs::LuaPlayerRef(player_id));
            if let (Ok(npc_ref), Ok(player_ref)) = (npc_ud, player_ud) {
                match handler.call::<bool>((npc_ref, player_ref, 0x01u8, text.to_string())) {
                    Ok(handled) => return handled,
                    Err(error) => tracing::trace!("NPC Lua callback error: {}", error),
                }
            }
        }
    }

    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::npc::dialogue::DIALOGUE_TIMEOUT_TICKS;
    use crate::creatures::npc::NpcShop;

    fn merchant_npc() -> Npc {
        let mut npc =
            Npc::new(100, "Merchant".to_string()).with_spawn(Position::new(100, 100, 7), 2);
        npc.set_shop(NpcShop {
            items: vec![
                ShopItem {
                    item_id: 2120,
                    name: "Rope".to_string(),
                    buy_price: 50,
                    sell_price: 15,
                    subtype: 0,
                },
                ShopItem {
                    item_id: 7618,
                    name: "Health Potion".to_string(),
                    buy_price: 50,
                    sell_price: 0,
                    subtype: 0,
                },
            ],
            currency_id: 2148,
            discount_percent: 0,
        });
        npc
    }

    fn player_context() -> PlayerTradeContext {
        let mut context = PlayerTradeContext::new();
        context.name = "Tester".to_string();
        context.gold = 500;
        context.free_capacity = 10_000;
        context.inventory_slot_limit = 10;
        context
    }

    fn setup_system() -> NpcSystem {
        let mut system = NpcSystem::new();
        system.register_npc(merchant_npc());
        system.set_player_context(1, player_context());
        system.set_current_tick(100);
        system
    }

    #[test]
    fn test_greet_with_valid_distance_opens_dialogue_and_shop() {
        let mut system = setup_system();

        let actions = system.process_greet(
            1,
            100,
            Position::new(101, 100, 7),
            Position::new(100, 100, 7),
        );

        assert!(actions
            .iter()
            .any(|action| matches!(action, NpcAction::StartDialogue { .. })));
        assert!(actions.iter().any(|action| matches!(
            action,
            NpcAction::OpenShopWindow {
                player_id: 1,
                npc_id: 100,
                ..
            }
        )));
    }

    #[test]
    fn test_greet_with_invalid_distance_does_not_start_dialogue() {
        let mut system = setup_system();

        // Distance 5 is beyond the C++ canInteract range (4), should be rejected.
        let actions = system.process_greet(
            1,
            100,
            Position::new(105, 100, 7),
            Position::new(100, 100, 7),
        );

        assert!(!actions
            .iter()
            .any(|action| matches!(action, NpcAction::StartDialogue { .. })));
    }

    #[test]
    fn test_buy_with_sufficient_gold_succeeds() {
        let mut system = setup_system();
        let _ = system.process_greet(
            1,
            100,
            Position::new(101, 100, 7),
            Position::new(100, 100, 7),
        );

        let actions = system.process_buy(1, 2120, 2, false, false);

        assert!(matches!(
            actions.as_slice(),
            [NpcAction::BuyResult {
                success: true,
                total_cost: 100,
                ..
            }]
        ));
        assert_eq!(system.player_context(1).map(|ctx| ctx.gold), Some(400));
    }

    #[test]
    fn test_buy_with_insufficient_gold_fails() {
        let mut system = setup_system();
        let _ = system.process_greet(
            1,
            100,
            Position::new(101, 100, 7),
            Position::new(100, 100, 7),
        );
        system.player_context_mut(1).unwrap().gold = 10;

        let actions = system.process_buy(1, 2120, 1, false, false);

        assert!(matches!(
            actions.as_slice(),
            [NpcAction::BuyResult {
                success: false,
                error: Some(_),
                ..
            }]
        ));
    }

    #[test]
    fn test_buy_with_capacity_exceeded_fails() {
        let mut system = setup_system();
        let _ = system.process_greet(
            1,
            100,
            Position::new(101, 100, 7),
            Position::new(100, 100, 7),
        );
        system.player_context_mut(1).unwrap().free_capacity = 1;

        let actions = system.process_buy(1, 2120, 1, false, false);

        assert!(matches!(
            actions.as_slice(),
            [NpcAction::BuyResult {
                success: false,
                error: Some(message),
                ..
            }] if message.contains("capacity")
        ));
    }

    #[test]
    fn test_sell_item_not_in_shop_fails() {
        let mut system = setup_system();
        let _ = system.process_greet(
            1,
            100,
            Position::new(101, 100, 7),
            Position::new(100, 100, 7),
        );
        system
            .player_context_mut(1)
            .unwrap()
            .set_item_count(2554, 1);

        let actions = system.process_sell(1, 2554, 1);

        assert!(matches!(
            actions.as_slice(),
            [NpcAction::SellResult {
                success: false,
                error: Some(_),
                ..
            }]
        ));
    }

    #[test]
    fn test_sell_with_zero_sell_price_fails() {
        let mut system = setup_system();
        let _ = system.process_greet(
            1,
            100,
            Position::new(101, 100, 7),
            Position::new(100, 100, 7),
        );
        system
            .player_context_mut(1)
            .unwrap()
            .set_item_count(7618, 1);

        let actions = system.process_sell(1, 7618, 1);

        assert!(matches!(
            actions.as_slice(),
            [NpcAction::SellResult {
                success: false,
                error: Some(message),
                ..
            }] if message.contains("does not buy")
        ));
    }

    #[test]
    fn test_timeout_closes_dialogue() {
        let mut system = setup_system();
        let _ = system.process_greet(
            1,
            100,
            Position::new(101, 100, 7),
            Position::new(100, 100, 7),
        );

        let actions = system.process_npc_tick(100 + DIALOGUE_TIMEOUT_TICKS + 1);

        assert!(actions.iter().any(|action| matches!(
            action,
            NpcAction::EndDialogue {
                player_id: 1,
                npc_id: 100
            }
        )));
    }

    #[test]
    fn test_npc_focus_is_exclusive() {
        let mut system = setup_system();
        system.set_player_context(2, player_context());

        let first = system.process_greet(
            1,
            100,
            Position::new(101, 100, 7),
            Position::new(100, 100, 7),
        );
        let second = system.process_greet(
            2,
            100,
            Position::new(101, 100, 7),
            Position::new(100, 100, 7),
        );

        assert!(first
            .iter()
            .any(|action| matches!(action, NpcAction::StartDialogue { player_id: 1, .. })));
        assert!(!second
            .iter()
            .any(|action| matches!(action, NpcAction::StartDialogue { player_id: 2, .. })));
    }

    // ════════════════════════════════════════════════════════════════════════
    // Fase 9q — testes adicionais (helpers + dialog/shop edge cases)
    // ════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_player_trade_context_new_defaults() {
        let ctx = PlayerTradeContext::new();
        assert_eq!(ctx.gold, 0);
        assert_eq!(ctx.free_capacity, 0);
        assert_eq!(ctx.inventory_slot_limit, 10);
        assert!(ctx.inventory.is_empty());
        assert!(ctx.storage.is_empty());
    }

    #[test]
    fn test_player_trade_context_item_count_default_zero() {
        let ctx = PlayerTradeContext::new();
        assert_eq!(ctx.item_count(2120), 0);
    }

    #[test]
    fn test_player_trade_context_set_item_count_zero_removes() {
        let mut ctx = PlayerTradeContext::new();
        ctx.set_item_count(2120, 5);
        assert_eq!(ctx.item_count(2120), 5);
        ctx.set_item_count(2120, 0);
        assert_eq!(ctx.item_count(2120), 0);
        assert!(!ctx.inventory.contains_key(&2120));
    }

    #[test]
    fn test_player_trade_context_remove_item_insufficient_returns_false() {
        let mut ctx = PlayerTradeContext::new();
        ctx.set_item_count(2120, 3);
        assert!(!ctx.remove_item(2120, 5));
        // Inventory inalterado
        assert_eq!(ctx.item_count(2120), 3);
    }

    #[test]
    fn test_player_trade_context_remove_item_exact_removes_entry() {
        let mut ctx = PlayerTradeContext::new();
        ctx.set_item_count(2120, 3);
        assert!(ctx.remove_item(2120, 3));
        assert_eq!(ctx.item_count(2120), 0);
        assert!(!ctx.inventory.contains_key(&2120));
    }

    #[test]
    fn test_player_trade_context_add_item_saturating() {
        let mut ctx = PlayerTradeContext::new();
        ctx.set_item_count(2120, u32::MAX - 5);
        ctx.add_item(2120, 100);
        // Saturou em u32::MAX
        assert_eq!(ctx.item_count(2120), u32::MAX);
    }

    #[test]
    fn test_player_trade_context_can_afford_and_spend_gold() {
        let mut ctx = PlayerTradeContext::new();
        ctx.gold = 100;
        assert!(ctx.can_afford(50));
        assert!(ctx.can_afford(100));
        assert!(!ctx.can_afford(101));
        assert!(ctx.spend_gold(80));
        assert_eq!(ctx.gold, 20);
        assert!(!ctx.spend_gold(50));
        assert_eq!(ctx.gold, 20);
    }

    #[test]
    fn test_player_trade_context_add_gold_saturating() {
        let mut ctx = PlayerTradeContext::new();
        ctx.gold = u32::MAX - 5;
        ctx.add_gold(100);
        assert_eq!(ctx.gold, u32::MAX);
    }

    #[test]
    fn test_player_trade_context_storage_get_set() {
        let mut ctx = PlayerTradeContext::new();
        // Default = -1 (nao existe)
        assert_eq!(ctx.get_storage(100), -1);
        ctx.set_storage(100, 42);
        assert_eq!(ctx.get_storage(100), 42);
        // Setting -1 removes
        ctx.set_storage(100, -1);
        assert_eq!(ctx.get_storage(100), -1);
        assert!(!ctx.storage.contains_key(&100));
    }

    #[test]
    fn test_player_trade_context_occupied_slots_zero_when_empty() {
        let ctx = PlayerTradeContext::new();
        assert_eq!(ctx.occupied_slots(), 0);
    }

    #[test]
    fn test_player_trade_context_can_receive_zero_count_false() {
        let ctx = PlayerTradeContext::new();
        assert!(!ctx.can_receive_item(2120, 0, false));
    }

    #[test]
    fn test_apply_discount_zero_returns_unchanged() {
        assert_eq!(apply_discount(100, 0), 100);
        assert_eq!(apply_discount(99_999, 0), 99_999);
    }

    #[test]
    fn test_apply_discount_50_percent() {
        assert_eq!(apply_discount(100, 50), 50);
        assert_eq!(apply_discount(200, 50), 100);
    }

    #[test]
    fn test_apply_discount_clamps_above_100() {
        // Discount > 100 deve clampear em 100 (preco final 0)
        assert_eq!(apply_discount(500, 200), 0);
        assert_eq!(apply_discount(500, 100), 0);
    }

    #[test]
    fn test_apply_discount_saturating_mul() {
        // saturating_mul protege contra overflow
        let result = apply_discount(u32::MAX, 1);
        // 99% retido nao deve panic
        assert!(result <= u32::MAX);
    }

    #[test]
    fn test_normalized_currency_id_translates_2148() {
        // Currency 2148 (legacy gold sprite) eh normalizada para 3031
        assert_eq!(normalized_currency_id(2148), 3031);
    }

    #[test]
    fn test_normalized_currency_id_passthrough_others() {
        assert_eq!(normalized_currency_id(3031), 3031);
        assert_eq!(normalized_currency_id(3035), 3035);
        assert_eq!(normalized_currency_id(0), 0);
    }

    #[test]
    fn test_quest_storage_key_offset() {
        // Storage key = 500_000 + npc_id
        assert_eq!(quest_storage_key(0), 500_000);
        assert_eq!(quest_storage_key(100), 500_100);
        assert_eq!(quest_storage_key(1000), 501_000);
    }

    #[test]
    fn test_random_walk_interval_within_bounds() {
        // Intervalo: 100 + (npc_id % 101) → entre 100 e 200
        for npc_id in 0u32..1000 {
            let interval = random_walk_interval_ticks(npc_id);
            assert!((100..=200).contains(&interval));
        }
    }

    #[test]
    fn test_random_walk_interval_deterministic_per_npc() {
        // Sempre o mesmo valor para o mesmo npc_id
        let a = random_walk_interval_ticks(42);
        let b = random_walk_interval_ticks(42);
        assert_eq!(a, b);
    }

    #[test]
    fn test_npc_system_clear_player_removes_state() {
        let mut system = setup_system();
        let _ = system.process_greet(
            1,
            100,
            Position::new(101, 100, 7),
            Position::new(100, 100, 7),
        );
        assert!(system.player_context(1).is_some());

        system.clear_player(1);
        assert!(system.player_context(1).is_none());
    }

    #[test]
    fn test_npc_system_set_get_storage() {
        let mut system = NpcSystem::new();
        system.set_player_storage(1, 100, 42);
        assert_eq!(system.get_player_storage(1, 100), 42);
        assert_eq!(system.get_player_storage(1, 999), -1);
        // Player nao registrado
        assert_eq!(system.get_player_storage(99, 100), -1);
    }

    #[test]
    fn test_npc_system_npc_lookup() {
        let mut system = NpcSystem::new();
        system.register_npc(merchant_npc());
        assert!(system.npc(100).is_some());
        assert!(system.npc(99).is_none());
        assert!(system.npc_mut(100).is_some());
    }

    #[test]
    fn test_npc_system_set_player_context_overwrites() {
        let mut system = NpcSystem::new();
        let mut a = PlayerTradeContext::new();
        a.gold = 100;
        let mut b = PlayerTradeContext::new();
        b.gold = 999;
        system.set_player_context(1, a);
        system.set_player_context(1, b);
        assert_eq!(system.player_context(1).unwrap().gold, 999);
    }

    #[test]
    fn test_npc_action_clone_and_eq() {
        let action = NpcAction::OpenShopWindow {
            player_id: 1,
            npc_id: 100,
            items: vec![],
        };
        let cloned = action.clone();
        assert_eq!(action, cloned);
    }

    #[test]
    fn test_shop_item_data_struct() {
        let data = ShopItemData {
            item_id: 2120,
            sub_type: 0,
            name: "Rope".into(),
            weight: 800,
            buy_price: 50,
            sell_price: 15,
        };
        assert_eq!(data.item_id, 2120);
        assert_eq!(data.weight, 800);
    }

    #[test]
    fn test_shop_item_to_data_clamps_subtype_to_u8_max() {
        let item = ShopItem {
            item_id: 100,
            name: "Test".into(),
            buy_price: 50,
            sell_price: 10,
            subtype: 999, // > u8::MAX
        };
        let data = shop_item_to_data(&item);
        assert_eq!(data.sub_type, u8::MAX);
    }

    #[test]
    fn test_shop_item_to_data_preserves_subtype_below_max() {
        let item = ShopItem {
            item_id: 100,
            name: "Test".into(),
            buy_price: 50,
            sell_price: 10,
            subtype: 42,
        };
        let data = shop_item_to_data(&item);
        assert_eq!(data.sub_type, 42);
    }

    #[test]
    fn test_buy_count_zero_fails() {
        let mut system = setup_system();
        let _ = system.process_greet(
            1,
            100,
            Position::new(101, 100, 7),
            Position::new(100, 100, 7),
        );
        let actions = system.process_buy(1, 2120, 0, false, false);
        assert!(matches!(
            actions.as_slice(),
            [NpcAction::BuyResult { success: false, .. }]
        ));
    }

    #[test]
    fn test_buy_count_above_max_fails() {
        let mut system = setup_system();
        let _ = system.process_greet(
            1,
            100,
            Position::new(101, 100, 7),
            Position::new(100, 100, 7),
        );
        let actions = system.process_buy(1, 2120, 200, false, false);
        assert!(matches!(
            actions.as_slice(),
            [NpcAction::BuyResult { success: false, .. }]
        ));
    }

    #[test]
    fn test_buy_no_active_trade_fails() {
        // Sem trade ativo (sem greet antes), buy retorna erro
        let mut system = setup_system();
        let actions = system.process_buy(1, 2120, 1, false, false);
        assert!(matches!(
            actions.as_slice(),
            [NpcAction::BuyResult {
                success: false,
                error: Some(_),
                ..
            }]
        ));
    }

    #[test]
    fn test_sell_no_active_trade_fails() {
        let mut system = setup_system();
        let actions = system.process_sell(1, 2120, 1);
        assert!(matches!(
            actions.as_slice(),
            [NpcAction::SellResult {
                success: false,
                error: Some(_),
                ..
            }]
        ));
    }

    #[test]
    fn test_sell_count_zero_fails_with_active_trade() {
        let mut system = setup_system();
        let _ = system.process_greet(
            1,
            100,
            Position::new(101, 100, 7),
            Position::new(100, 100, 7),
        );
        // Item esta na shop list mas count = 0
        let actions = system.process_sell(1, 2120, 0);
        assert!(matches!(
            actions.as_slice(),
            [NpcAction::SellResult { success: false, .. }]
        ));
    }

    #[test]
    fn test_buy_with_backpack_flag_adds_cost() {
        let mut system = setup_system();
        let _ = system.process_greet(
            1,
            100,
            Position::new(101, 100, 7),
            Position::new(100, 100, 7),
        );
        // Buy com with_backpack=true adiciona +20 gold
        let actions = system.process_buy(1, 2120, 1, false, true);
        if let [NpcAction::BuyResult { total_cost, .. }] = actions.as_slice() {
            // Rope=50 + 20 = 70
            assert_eq!(*total_cost, 70);
        } else {
            panic!("expected single BuyResult");
        }
    }

    #[test]
    fn test_buy_ignore_cap_does_not_check_capacity() {
        let mut system = setup_system();
        let _ = system.process_greet(
            1,
            100,
            Position::new(101, 100, 7),
            Position::new(100, 100, 7),
        );
        system.player_context_mut(1).unwrap().free_capacity = 0;
        // ignore_cap=true bypassa check de capacidade
        let actions = system.process_buy(1, 2120, 1, true, false);
        assert!(matches!(
            actions.as_slice(),
            [NpcAction::BuyResult { success: true, .. }]
        ));
    }

    #[test]
    fn test_close_shop_after_greet() {
        let mut system = setup_system();
        let _ = system.process_greet(
            1,
            100,
            Position::new(101, 100, 7),
            Position::new(100, 100, 7),
        );
        // O greet abriu a shop window
        assert!(handle_close_shop(&mut system, 1));
        // Re-fechar nao gera novo trade
        assert!(!handle_close_shop(&mut system, 1));
    }

    #[test]
    fn test_close_shop_no_trade_returns_false() {
        let mut system = NpcSystem::new();
        assert!(!handle_close_shop(&mut system, 1));
    }

    #[test]
    fn test_get_shop_items_for_player_returns_data() {
        let mut system = setup_system();
        let _ = system.process_greet(
            1,
            100,
            Position::new(101, 100, 7),
            Position::new(100, 100, 7),
        );
        let items = get_shop_items_for_player(&system, 1).unwrap();
        assert!(!items.is_empty());
        // O primeiro item (Rope) tem buy_price=50
        let rope = items.iter().find(|i| i.item_id == 2120).unwrap();
        assert_eq!(rope.buy_price, 50);
    }

    #[test]
    fn test_get_shop_items_no_active_trade_returns_none() {
        let system = NpcSystem::new();
        assert!(get_shop_items_for_player(&system, 1).is_none());
    }

    #[test]
    fn test_process_player_message_quest_creates_storage() {
        let mut system = setup_system();
        let _ = system.process_greet(
            1,
            100,
            Position::new(101, 100, 7),
            Position::new(100, 100, 7),
        );
        // Primeira vez: marca storage e responde
        let actions = system.process_player_message(1, "quest");
        assert!(actions.iter().any(|a| matches!(
            a,
            NpcAction::NpcSay { text, .. } if text.contains("marked")
        )));
        let storage_key = quest_storage_key(100);
        assert_eq!(system.get_player_storage(1, storage_key), 1);
    }

    #[test]
    fn test_process_player_message_quest_already_in_progress() {
        let mut system = setup_system();
        let _ = system.process_greet(
            1,
            100,
            Position::new(101, 100, 7),
            Position::new(100, 100, 7),
        );
        // Set storage manualmente
        let storage_key = quest_storage_key(100);
        system.set_player_storage(1, storage_key, 1);

        let actions = system.process_player_message(1, "quest");
        assert!(actions.iter().any(|a| matches!(
            a,
            NpcAction::NpcSay { text, .. } if text.contains("already")
        )));
    }

    #[test]
    fn test_process_player_message_bye_closes_dialogue() {
        let mut system = setup_system();
        let _ = system.process_greet(
            1,
            100,
            Position::new(101, 100, 7),
            Position::new(100, 100, 7),
        );
        let actions = system.process_player_message(1, "bye");
        assert!(actions.iter().any(|a| matches!(a, NpcAction::EndDialogue { .. })));
    }

    #[test]
    fn test_process_player_message_no_active_dialogue_empty() {
        let mut system = NpcSystem::new();
        let actions = system.process_player_message(1, "trade");
        assert!(actions.is_empty());
    }

    #[test]
    fn test_process_player_message_trade_keyword_opens_shop() {
        let mut system = setup_system();
        let _ = system.process_greet(
            1,
            100,
            Position::new(101, 100, 7),
            Position::new(100, 100, 7),
        );
        // Fechar trade primeiro para nao haver trade ativo
        let _ = system.process_close_shop(1);
        // Pedir trade abre novamente
        let actions = system.process_player_message(1, "trade");
        assert!(actions
            .iter()
            .any(|a| matches!(a, NpcAction::OpenShopWindow { .. })));
    }

    #[test]
    fn test_npc_say_action_includes_target() {
        let say = NpcAction::NpcSay {
            npc_id: 100,
            text: "Hello".into(),
            target_player_id: Some(1),
        };
        if let NpcAction::NpcSay { target_player_id, .. } = say {
            assert_eq!(target_player_id, Some(1));
        }
    }

    #[test]
    fn test_buy_result_success_struct() {
        let r = NpcAction::BuyResult {
            player_id: 1,
            item_id: 2120,
            count: 5,
            total_cost: 250,
            success: true,
            error: None,
        };
        if let NpcAction::BuyResult { total_cost, success, error, .. } = r {
            assert_eq!(total_cost, 250);
            assert!(success);
            assert!(error.is_none());
        }
    }

    #[test]
    fn test_take_pending_walks_clears_after_take() {
        let mut system = NpcSystem::new();
        let walks = system.take_pending_walks();
        assert!(walks.is_empty());
        // Posterior take ainda eh empty
        let walks2 = system.take_pending_walks();
        assert!(walks2.is_empty());
    }

    #[test]
    fn test_set_current_tick_propagates() {
        let mut system = NpcSystem::new();
        system.set_current_tick(12345);
        assert_eq!(system.current_tick, 12345);
    }

    #[test]
    fn test_greet_distance_4_is_within_range() {
        // Sessao 57: C++ Npc::canInteract default range = 4, so Chebyshev
        // distance 4 must be allowed. Earlier MAX_GREET_DISTANCE = 3 rejected
        // valid greetings.
        let mut system = setup_system();
        let actions = system.process_greet(
            1,
            100,
            Position::new(104, 100, 7),
            Position::new(100, 100, 7),
        );
        assert!(actions
            .iter()
            .any(|action| matches!(action, NpcAction::StartDialogue { .. })));
    }

    #[test]
    fn test_close_trade_no_dialogue_returns_close_shop() {
        // Player sem dialogue mas com trade aberto registra apenas close shop
        let mut system = setup_system();
        let _ = system.process_greet(
            1,
            100,
            Position::new(101, 100, 7),
            Position::new(100, 100, 7),
        );
        let actions = system.process_close_trade(1);
        assert!(actions
            .iter()
            .any(|a| matches!(a, NpcAction::CloseShopWindow { .. })));
        // Tambem deve ter EndDialogue
        assert!(actions
            .iter()
            .any(|a| matches!(a, NpcAction::EndDialogue { .. })));
    }
}
