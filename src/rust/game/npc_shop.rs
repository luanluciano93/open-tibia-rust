//! NPC shops: the window, buying and selling.
//!
//! C++ side: `Npc::onPlayerBuyItem`, `Npc::onPlayerSellItem`,
//! `Npc::onPlayerSellAllLoot`, `Game::playerBuyItem` / `playerSellItem` and
//! `NpcFunctions::luaNpcSellItem`.

use crate::creatures::npc::npc::ITEM_GOLD_COIN;
use crate::creatures::npc::ShopBlock;
use crate::creatures::player::carried::{visit, GOLD_POUCH};
use crate::creatures::player::carry_add::{decoration_kit, holding, is_sellable, take_sellable_inside, Refusal};
use crate::creatures::player::Player;
use crate::enums::network::Resource;
use crate::creatures::player::player::ActionDelay;
use crate::game::game::GameWorld;
use crate::items::item::Item;
use crate::items::item_type::{get_item_type, ItemType};
use crate::items::description;
use crate::lua::event_dispatch::{event_callback_allows, make_player_ref_pub};
use crate::lua::functions::itemtype_functions::LuaItemType;
use crate::network::output::OutputMessage;
use crate::server::protocol::protocolgame::send;
use crate::utils::definitions::CreatureId;
use mlua::prelude::{IntoLua, LuaValue};
use std::sync::Arc;

pub const ITEM_DECORATION_KIT: u16 = 23398;
const ITEM_SHOPPING_BAG: u16 = 21411;
const ITEM_PLATINUM_COIN: u16 = 3035;
const ITEM_CRYSTAL_COIN: u16 = 3043;

const SHOPPING_BAG_PRICE: u64 = 20;
const SHOPPING_BAG_SLOTS: u64 = 20;
const MAX_FLOOR_ITEMS: i64 = 30;
/// Items on the floor that keep containers from being bought.
const CROWDED_FLOOR: usize = 20;
const SLOT_BACKPACK: usize = 3;

const MESSAGE_ADMINISTRATOR: u8 = 18;
pub(crate) const MESSAGE_EVENT_ADVANCE: u8 = 19;
const MESSAGE_FAILURE: u8 = 21;
const MESSAGE_LOOK: u8 = 22;
const MESSAGE_TRADE: u8 = 32;

const CONTAINER_IS_FULL: &str = "You cannot put more items in this container.";

/// What the client asks around an NPC.
#[derive(Debug, Clone)]
pub enum NpcRequest {
    Greet { npc_id: CreatureId },
    CloseChannel,
    Look { item_id: u16, sub_type: u8 },
    Buy(Purchase),
    Sell { item_id: u16, sub_type: u8, amount: u16, ignore_equipped: bool },
    CloseShop,
}

#[derive(Debug, Clone, Copy)]
pub struct Purchase {
    pub item_id: u16,
    pub sub_type: u8,
    pub amount: u16,
    pub ignore_cap: bool,
    pub in_backpacks: bool,
}

/// A sale of the whole loot pouch goes in batches, one every `NPC_SELL_TICKS`.
#[derive(Debug, Clone, Copy)]
pub struct LootSale {
    pub player_id: CreatureId,
    pub npc_id: CreatureId,
    pub ignore_equipped: bool,
    pub total: u64,
    pub next_tick: u64,
}

/// `NPC_SELL_TICKS` (100 ms) in game ticks.
const LOOT_SALE_TICKS: u64 = 2;

fn is_wrappable(it: &ItemType) -> bool {
    it.wrapable_to > 0
}

/// Places that `amount` units need, one item in each.
fn units_of(it: &ItemType, amount: u64) -> u64 {
    if is_wrappable(it) || !it.is_stackable() {
        amount
    } else {
        amount.div_ceil(u64::from(it.max_stack_size()))
    }
}

/// C++ `Npc::calculateBagCost`: an upper bound of what the bags will cost.
pub fn bag_cost(it: &ItemType, amount: u64, ignore_cap: bool, in_backpacks: bool) -> u64 {
    let units = units_of(it, amount);
    if ignore_cap {
        return if !is_wrappable(it) && it.is_container() { units * SHOPPING_BAG_PRICE } else { 0 };
    }
    if !in_backpacks {
        return 0;
    }
    units.div_ceil(SHOPPING_BAG_SLOTS).max(1) * SHOPPING_BAG_PRICE
}

/// With "ignore capacity" everything lands on the floor.
fn floor_has_room(it: &ItemType, amount: u64, in_backpacks: bool, on_floor: usize, free_slots: u32) -> bool {
    let units = if it.is_stackable() { amount.div_ceil(u64::from(it.max_stack_size())) } else { amount };
    let needed = if in_backpacks { units.div_ceil(SHOPPING_BAG_SLOTS) } else { units };
    on_floor as i64 + needed as i64 - i64::from(free_slots) <= MAX_FLOOR_ITEMS
}

fn within_limits(it: &ItemType, amount: u16) -> bool {
    amount > 0 && amount <= if it.is_stackable() { 10_000 } else { 100 }
}

/// Price the NPC asks. The last line wins, as in `Npc::onPlayerBuyItem`.
fn asked_price(shop: &[ShopBlock], item_id: u16) -> u32 {
    let mut lines = shop.iter().rev();
    lines.find(|line| line.item_id == item_id && line.buy_price != 0).map_or(0, |line| line.buy_price)
}

fn offered_price(shop: &[ShopBlock], item_id: u16) -> u32 {
    let mut lines = shop.iter().rev();
    lines.find(|line| line.item_id == item_id && line.sell_price != 0).map_or(0, |line| line.sell_price)
}

fn is_for_sale(shop: &[ShopBlock], it: &ItemType, sub_type: u8) -> bool {
    shop.iter().any(|line| {
        line.item_id == it.id
            && line.buy_price != 0
            && (!it.is_fluid_container() || line.sub_type == i32::from(sub_type))
    })
}

/// C++ `Game::createItemBatch`.
fn create_items(it: &ItemType, amount: u32, sub_type: u16) -> Vec<Item> {
    let mut left = amount;
    let mut items = Vec::new();
    while left > 0 {
        let mut item;
        let units;
        if is_wrappable(it) {
            units = 1;
            item = decoration_kit(it);
        } else if it.is_stackable() {
            units = left.min(u32::from(it.max_stack_size()));
            item = Item::from_type_with_id(0, it.id, units as u16);
        } else {
            units = 1;
            item = Item::from_type_with_id(0, it.id, 1);
            item.charges = it.charges;
            if it.is_fluid() || (it.charges > 0 && sub_type != 0) {
                item.set_sub_type(sub_type);
            }
            item.ensure_container();
        }
        items.push(item);
        left -= units;
    }
    items
}

fn coins(count: u64) -> &'static str {
    if count > 1 { "gold coins" } else { "gold coin" }
}

/// What the player reads after a purchase.
fn receipt(item: &str, units: u32, cost: u64, bags: u32, currency: Option<&str>) -> String {
    let bag_cost = u64::from(bags) * SHOPPING_BAG_PRICE;
    let s = |count: u64| if count > 1 { "s" } else { "" };
    match currency {
        None if bags > 0 => {
            let total = cost + bag_cost;
            let plural = s(u64::from(bags));
            format!("Bought {units}x {item} and {bags} shopping bag{plural} for {total} {}.", coins(total))
        }
        None => format!("Bought {units}x {item} for {cost} {}.", coins(cost)),
        Some(currency) if bags > 0 => format!(
            "Bought {units}x {item} for {cost} {currency}{} and {bags}x shopping bag{} for {bag_cost} {}.",
            s(cost),
            s(u64::from(bags)),
            coins(bag_cost)
        ),
        Some(currency) => format!("Bought {units}x {item} for {cost} {currency}{}.", s(cost)),
    }
}

/// Stacks and weight of a payment in coins.
fn payment_size(total: u64) -> (u64, u64) {
    let (crystal, platinum, gold) = (total / 10_000, total % 10_000 / 100, total % 100);
    let weight = |id| get_item_type(id).map_or(0, |it| u64::from(it.weight));
    (
        crystal.div_ceil(100) + platinum.div_ceil(100) + gold.div_ceil(100),
        crystal * weight(ITEM_CRYSTAL_COIN)
            + platinum * weight(ITEM_PLATINUM_COIN)
            + gold * weight(ITEM_GOLD_COIN),
    )
}

/// The first loot pouch the player carries.
fn loot_pouch_mut(player: &mut Player) -> Option<&mut Vec<Item>> {
    fn find(items: &mut [Item]) -> Option<&mut Vec<Item>> {
        for item in items {
            let is_pouch = item.type_id == GOLD_POUCH;
            let Some(container) = item.container.as_deref_mut() else { continue };
            if is_pouch {
                return Some(&mut container.items);
            }
            if let Some(found) = find(&mut container.items) {
                return Some(found);
            }
        }
        None
    }
    player.inventory.iter_mut().skip(1).flatten().find_map(|item| find(std::slice::from_mut(item)))
}

impl Player {
    fn loot_pouch_items(&mut self) -> Option<Vec<Item>> {
        loot_pouch_mut(self).map(|items| items.clone())
    }

    /// Whether the shop line shows for this player.
    fn sees_shop_line(&self, line: &ShopBlock) -> bool {
        line.storage_key == 0 || self.get_storage(line.storage_key) >= line.storage_value
    }
}

impl GameWorld {
    pub(crate) fn handle_npc_request(&mut self, player_id: CreatureId, request: NpcRequest) {
        match request {
            NpcRequest::Greet { npc_id } => self.greet_npc(player_id, npc_id),
            NpcRequest::CloseChannel => self.close_npc_channel(player_id),
            NpcRequest::Look { item_id, sub_type } => self.look_in_shop(player_id, item_id, sub_type),
            NpcRequest::Buy(purchase) => self.request_purchase(player_id, purchase),
            NpcRequest::Sell { item_id, sub_type, amount, ignore_equipped } => {
                self.request_sale(player_id, item_id, sub_type, amount, ignore_equipped)
            }
            NpcRequest::CloseShop => self.close_shop_window(player_id),
        }
    }

    /// NPC and lines of the shop the player has open.
    fn open_shop(&self, player_id: CreatureId) -> Option<(CreatureId, &[ShopBlock])> {
        let player = self.players.get(&player_id)?;
        let npc_id = player.shop_owner?;
        Some((npc_id, self.npcs.get(&npc_id)?.shop_for(player.id)))
    }

    /// C++ `Player::openShopWindow`; `own_lines` when a script made a list for
    /// this player.
    pub(crate) fn open_shop_window(
        &mut self,
        npc_id: CreatureId,
        player_id: CreatureId,
        own_lines: Vec<ShopBlock>,
    ) -> bool {
        self.close_shop_window(player_id);
        let Some(guid) = self.players.get(&player_id).map(|player| player.id) else { return false };
        let Some(npc) = self.npcs.get_mut(&npc_id) else { return false };
        npc.shop_players.insert(guid, Arc::new(own_lines));
        if let Some(player) = self.players.get_mut(&player_id) {
            player.shop_owner = Some(npc_id);
        }
        self.send_shop(npc_id, player_id);
        self.send_sale_list(player_id);
        true
    }

    /// C++ `Player::closeShopWindow`: silent without an open shop.
    pub(crate) fn close_shop_window(&mut self, player_id: CreatureId) {
        let Some(player) = self.players.get_mut(&player_id) else { return };
        let Some(npc_id) = player.shop_owner.take() else { return };
        let guid = player.id;
        if let Some(npc) = self.npcs.get_mut(&npc_id) {
            npc.shop_players.remove(&guid);
        }
        let mut msg = OutputMessage::new();
        send::send_close_shop(&mut msg);
        self.send_raw(player_id, &msg);
    }

    fn send_shop(&self, npc_id: CreatureId, player_id: CreatureId) {
        let (Some(npc), Some(player)) = (self.npcs.get(&npc_id), self.players.get(&player_id)) else {
            return;
        };
        let hide_missing = crate::game::kv_store::scoped(&format!("player.{}", player.id))
            .get("npc-shop-hidden-sell-item")
            == Some(crate::game::kv_store::KvValue::Bool(true));
        let carried = player.sale_counts();
        let price = |price: u32| if price == u32::MAX { 0 } else { price };
        let lines: Vec<_> = npc
            .shop_for(player.id)
            .iter()
            .map(|line| {
                let missing = hide_missing
                    && line.sell_price > 0
                    && line.buy_price == 0
                    && !carried.contains_key(&line.item_id);
                let it = get_item_type(line.item_id).filter(|_| !missing && player.sees_shop_line(line));
                let Some(it) = it else { return (0, 0, "", 0, 0, 0) };
                let sub_type = if it.is_fluid() { line.sub_type as u8 } else { 0 };
                (line.item_id, sub_type, line.name.as_str(), it.weight, price(line.buy_price), price(line.sell_price))
            })
            .collect();
        let mut msg = OutputMessage::new();
        send::send_shop(&mut msg, &npc.kind.name, npc.currency(), "", &lines);
        self.send_raw(player_id, &msg);
    }

    /// C++ `ProtocolGame::sendSaleItemList`, when a shop is open.
    pub(crate) fn send_sale_list(&self, player_id: CreatureId) {
        let Some((npc_id, shop)) = self.open_shop(player_id) else { return };
        let (Some(player), Some(npc)) = (self.players.get(&player_id), self.npcs.get(&npc_id)) else {
            return;
        };
        let carried = player.sale_counts();
        let owned = |id: u16| u64::from(carried.get(&id).copied().unwrap_or(0));
        let mut msg = OutputMessage::new();
        send::send_resource_balance(&mut msg, Resource::Bank as u8, player.balance);
        if npc.currency() == ITEM_GOLD_COIN {
            let money = owned(ITEM_CRYSTAL_COIN) * 10_000 + owned(ITEM_PLATINUM_COIN) * 100 + owned(ITEM_GOLD_COIN);
            send::send_resource_balance(&mut msg, Resource::InventoryMoney as u8, money);
        } else {
            send::send_resource_balance(&mut msg, Resource::NpcTradeCurrency as u8, owned(npc.currency()));
        }
        let items: Vec<(u16, u16)> = shop
            .iter()
            .filter(|line| line.sell_price != 0)
            .filter_map(|line| {
                let count = carried.get(&line.item_id)?;
                Some((line.item_id, (*count).min(u32::from(u16::MAX)) as u16))
            })
            .take(usize::from(u16::MAX))
            .collect();
        send::send_sale_item_list(&mut msg, &items);
        self.send_raw(player_id, &msg);
    }

    /// C++ `Game::playerLookInShop`.
    fn look_in_shop(&mut self, player_id: CreatureId, item_id: u16, sub_type: u8) {
        let Some(it) = get_item_type(item_id) else { return };
        let Some((npc_id, shop)) = self.open_shop(player_id) else { return };
        if !is_for_sale(shop, it, sub_type) {
            return;
        }
        let allowed = self.lua.as_ref().is_none_or(|lua| {
            let args = [
                make_player_ref_pub(lua, player_id),
                LuaItemType { id: item_id }.into_lua(lua).unwrap_or(LuaValue::Nil),
                LuaValue::Integer(i64::from(sub_type)),
            ];
            event_callback_allows(lua, "playerOnLookInShop", &args)
        });
        if !allowed {
            return;
        }
        let text = format!("You see {}", description::look_at_type(it, 1, Some(sub_type.into())));
        self.send_text_message(player_id, MESSAGE_LOOK, &text);
        self.call_npc(npc_id, "onCheckItem", |lua| {
            Ok(vec![
                make_player_ref_pub(lua, player_id),
                LuaValue::Integer(i64::from(item_id)),
                LuaValue::Integer(i64::from(sub_type)),
            ])
        });
    }

    /// C++ `Game::playerBuyItem`.
    fn request_purchase(&mut self, player_id: CreatureId, purchase: Purchase) {
        let Some(it) = get_item_type(purchase.item_id) else { return };
        let Some((npc_id, shop)) = self.open_shop(player_id) else { return };
        if !within_limits(it, purchase.amount) || !is_for_sale(shop, it, purchase.sub_type) {
            return;
        }
        if !self.can_do_action(player_id, ActionDelay::Ui) {
            return;
        }
        if purchase.in_backpacks || it.is_container() {
            let backpack = self.players.get(&player_id).and_then(|player| player.inventory[SLOT_BACKPACK].as_ref());
            let inside = backpack
                .and_then(|backpack| backpack.container.as_deref())
                .map_or(0, |container| holding(container).0);
            if inside as u64 >= crate::config::get_unsigned("maxContainer")
                || self.floor_item_count(player_id) >= CROWDED_FLOOR
            {
                self.send_text_message(player_id, MESSAGE_FAILURE, CONTAINER_IS_FULL);
                return;
            }
        }
        self.start_action_delay(player_id, ActionDelay::Ui);
        self.npc_offers_purchase(npc_id, player_id, it, purchase);
    }

    /// C++ `Npc::onPlayerBuyItem`: everything is checked, and the script does
    /// the rest with `npc:sellItem`.
    fn npc_offers_purchase(&self, npc_id: CreatureId, player_id: CreatureId, it: &ItemType, purchase: Purchase) {
        let Purchase { item_id, sub_type, amount, ignore_cap, in_backpacks } = purchase;
        let (Some(npc), Some(player)) = (self.npcs.get(&npc_id), self.players.get(&player_id)) else {
            return;
        };
        let free_slots = player.free_backpack_slots();
        let is_backpack = it.is_container() && it.matches_inventory_slot(SLOT_BACKPACK as u8);
        let has_place = free_slots > 0 || (player.inventory[SLOT_BACKPACK].is_none() && is_backpack);
        let on_floor = self.floor_item_count(player_id);
        let fits = if ignore_cap {
            floor_has_room(it, u64::from(amount), in_backpacks, on_floor, free_slots)
        } else {
            has_place
        };
        if !fits {
            self.send_text_message(player_id, MESSAGE_FAILURE, Refusal::NoRoom.message());
            return;
        }
        let cost = u64::from(asked_price(npc.shop_for(player.id), item_id)) * u64::from(amount);
        let bags = bag_cost(it, u64::from(amount), ignore_cap, in_backpacks);
        if !can_pay(player, npc.currency(), cost, bags) {
            tracing::debug!("Player {player_id} cannot pay for {amount}x {item_id} at {}", npc.type_name);
            return;
        }
        self.call_npc(npc_id, "onBuyItem", |lua| {
            Ok(vec![
                make_player_ref_pub(lua, player_id),
                LuaValue::Integer(i64::from(item_id)),
                LuaValue::Integer(i64::from(sub_type)),
                LuaValue::Integer(i64::from(amount)),
                LuaValue::Boolean(ignore_cap),
                LuaValue::Boolean(in_backpacks),
                LuaValue::Integer(cost as i64),
            ])
        });
    }

    /// `npc:sellItem(...)` of the scripts: delivers and charges.
    pub(crate) fn npc_sell_item(
        &mut self,
        npc_id: CreatureId,
        player_id: CreatureId,
        item_id: u16,
        amount: u32,
        sub_type: u16,
        ignore_cap: bool,
        in_backpacks: bool,
    ) -> bool {
        let Some(it) = get_item_type(item_id).filter(|_| amount > 0) else { return false };
        let on_floor = self.floor_item_count(player_id);
        let (Some(npc), Some(player)) = (self.npcs.get(&npc_id), self.players.get(&player_id)) else {
            return false;
        };
        let units = u64::from(amount);
        let price = npc
            .shop_for(player.id)
            .iter()
            .find(|line| line.item_id == item_id && line.buy_price != 0)
            .map_or(0, |line| u64::from(line.buy_price));
        let currency = npc.currency();
        let room = !ignore_cap || floor_has_room(it, units, in_backpacks, on_floor, player.free_backpack_slots());
        let bags = bag_cost(it, units, ignore_cap, in_backpacks);
        if !room || !can_pay(player, currency, units * price, bags) {
            self.send_text_message(player_id, MESSAGE_FAILURE, Refusal::NoRoom.message());
            return false;
        }

        let items = create_items(it, amount, sub_type);
        let bag_id = if in_backpacks { ITEM_SHOPPING_BAG } else { 0 };
        let delivered = self.change_carried(player_id, |player| {
            let mut batch = if ignore_cap {
                crate::creatures::player::carry_add::Batch {
                    added: amount,
                    bags: items.iter().filter(|item| item.container.is_some()).count() as u32,
                    dropped: items,
                    refused: None,
                }
            } else {
                player.add_carried_batch(items, bag_id)
            };
            let cost = u64::from(batch.added) * price;
            let bag_cost = u64::from(batch.bags) * SHOPPING_BAG_PRICE;
            // Cannot fail: the whole order was payable before.
            let paid = if currency == ITEM_GOLD_COIN {
                player.pay_with_bank(cost + bag_cost)
            } else {
                player.pay_with_bank(bag_cost) && player.remove_carried_items(currency, cost as u32)
            };
            player.floor_drops.append(&mut batch.dropped);
            (batch, cost, paid)
        });
        let Some((batch, cost, paid)) = delivered else { return false };
        if !paid {
            tracing::error!("Player {player_id} did not pay for {amount}x {item_id}");
            return true;
        }
        let currency_name = (currency != ITEM_GOLD_COIN)
            .then(|| get_item_type(currency).map_or("", |it| it.name.as_str()));
        let text = receipt(&it.name, batch.added, cost, batch.bags, currency_name);
        self.send_text_message(player_id, MESSAGE_TRADE, &text);
        true
    }

    /// C++ `Game::playerSellItem`.
    fn request_sale(&mut self, player_id: CreatureId, item_id: u16, sub_type: u8, amount: u16, ignore_equipped: bool) {
        let Some(it) = get_item_type(item_id).filter(|it| within_limits(it, amount)) else { return };
        let Some((npc_id, _)) = self.open_shop(player_id) else { return };
        if !self.can_do_action(player_id, ActionDelay::Ui) {
            return;
        }
        if item_id == GOLD_POUCH {
            self.loot_sales.retain(|sale| sale.player_id != player_id);
            self.loot_sales.push(LootSale {
                player_id,
                npc_id,
                ignore_equipped,
                total: 0,
                next_tick: self.tick_count + 1,
            });
        } else {
            self.npc_buys(npc_id, player_id, it, sub_type, u32::from(amount), ignore_equipped, false);
        }
        self.start_action_delay(player_id, ActionDelay::Ui);
    }

    /// C++ `Npc::onPlayerSellItem`; returns the gold paid.
    #[allow(clippy::too_many_arguments)]
    fn npc_buys(
        &mut self,
        npc_id: CreatureId,
        player_id: CreatureId,
        it: &ItemType,
        sub_type: u8,
        amount: u32,
        ignore_equipped: bool,
        from_pouch: bool,
    ) -> u64 {
        let (Some(npc), Some(player)) = (self.npcs.get(&npc_id), self.players.get_mut(&player_id)) else {
            return 0;
        };
        let price = u64::from(offered_price(npc.shop_for(player.id), it.id));
        if price == 0 {
            return 0;
        }
        let currency = npc.currency();
        let available = if from_pouch {
            let mut count = 0;
            for item in player.loot_pouch_items().iter().flatten() {
                if item.type_id == it.id && is_sellable(item) {
                    count += u32::from(item.count.max(1));
                }
            }
            count
        } else {
            player.sellable_count(it.id, ignore_equipped)
        };
        let units = amount.min(available);
        if units == 0 {
            return 0;
        }
        let keeps_filled = units < amount && player.has_filled_container(it.id);
        let auto_bank = crate::config::get_boolean("autoBank");
        let total = price * u64::from(units);
        if currency == ITEM_GOLD_COIN && !auto_bank {
            let (stacks, weight) = payment_size(total);
            let refusal = if u64::from(player.free_backpack_slots()) < stacks {
                Some(Refusal::NoRoom)
            } else if (player.get_free_capacity().max(0) as u64) < weight {
                Some(Refusal::TooHeavy)
            } else {
                None
            };
            if let Some(refusal) = refusal {
                self.send_text_message(player_id, MESSAGE_FAILURE, refusal.message());
                return 0;
            }
        }

        if keeps_filled {
            self.send_text_message(
                player_id,
                MESSAGE_EVENT_ADVANCE,
                "You must empty the container before selling it.",
            );
        }
        let item_id = it.id;
        self.change_carried(player_id, |player| {
            if from_pouch {
                player.take_from_pouch(item_id, units);
            } else {
                player.take_sellable(item_id, units, ignore_equipped);
            }
            if currency != ITEM_GOLD_COIN {
                for item in create_items_of(currency, total) {
                    if let Err(refused) = player.add_carried_item(item) {
                        player.floor_drops.push(refused.item);
                    }
                }
            } else if auto_bank {
                player.balance = player.balance.saturating_add(total);
            } else {
                let left = player.add_carried_money(total);
                player.floor_drops.extend(left);
            }
        });
        self.call_npc(npc_id, "onSellItem", |lua| {
            Ok(vec![
                make_player_ref_pub(lua, player_id),
                LuaValue::Integer(i64::from(item_id)),
                LuaValue::Integer(i64::from(sub_type)),
                LuaValue::Integer(i64::from(units)),
                LuaValue::Boolean(ignore_equipped),
                LuaValue::String(lua.create_string(&it.name)?),
                LuaValue::Integer(total as i64),
            ])
        });
        if currency == ITEM_GOLD_COIN { total } else { 0 }
    }

    pub(crate) fn process_loot_sales(&mut self) {
        if self.loot_sales.is_empty() {
            return;
        }
        let now = self.tick_count;
        let (due, later) = std::mem::take(&mut self.loot_sales).into_iter().partition(|sale| sale.next_tick <= now);
        self.loot_sales = later;
        for sale in Vec::<LootSale>::from(due) {
            if let Some(next) = self.sell_loot_batch(sale) {
                self.loot_sales.push(next);
            }
        }
    }

    /// One batch of `Npc::onPlayerSellAllLoot`; the next one, if there is more.
    fn sell_loot_batch(&mut self, sale: LootSale) -> Option<LootSale> {
        let LootSale { player_id, npc_id, ignore_equipped, total: before, .. } = sale;
        let player = self.players.get_mut(&player_id)?;
        if player.shop_owner != Some(npc_id) {
            return None;
        }
        let items = player.loot_pouch_items()?;
        let guid = player.id;
        let shop = self.npcs.get(&npc_id)?.shop_for(guid);

        let mut has_sellable = false;
        let mut batch: Vec<(u16, u32)> = Vec::new();
        let (mut processed, mut limit, mut has_more) = (0, 10, false);
        visit(items.iter(), &mut |item| {
            has_sellable |= is_sellable(item) && offered_price(shop, item.type_id) != 0;
            if has_more {
                return;
            }
            let units = u32::from(item.count.max(1));
            match batch.iter_mut().find(|(id, _)| *id == item.type_id) {
                Some((_, count)) => *count += units,
                None => batch.push((item.type_id, units)),
            }
            if item.is_stackable() {
                limit = 100;
                processed += 1;
            } else {
                limit = 10;
                processed += units;
            }
            has_more = processed >= limit;
        });

        let mut total = before;
        for (item_id, amount) in batch {
            if let Some(it) = get_item_type(item_id) {
                total += self.npc_buys(npc_id, player_id, it, 0, amount, ignore_equipped, true);
            }
        }
        let left = self.players.get_mut(&player_id)?.loot_pouch_items().map_or(0, |items| items.len());
        let progress = total > before || left != items.len();
        if has_more && progress {
            return Some(LootSale { total, next_tick: self.tick_count + LOOT_SALE_TICKS, ..sale });
        }

        let sold = format!("You sold all of the items from your loot pouch for {total} gold.");
        let messages: Vec<(u8, &str)> = match (progress, total) {
            (false, 0) if items.is_empty() => vec![(MESSAGE_FAILURE, "You have no items in your loot pouch.")],
            (false, 0) if !has_sellable => {
                vec![(MESSAGE_FAILURE, "You have no sellable items in your loot pouch.")]
            }
            (false, 0) => {
                vec![(MESSAGE_FAILURE, "You don't have enough space. Free up space in your bag.")]
            }
            (false, _) => vec![
                (
                    MESSAGE_ADMINISTRATOR,
                    "Sale stopped. Some items in your loot bag could not be sold. Make sure you have enough space in your bag.",
                ),
                (MESSAGE_LOOK, &sold),
            ],
            (true, 0) => vec![(MESSAGE_FAILURE, "You have no items in your loot pouch.")],
            (true, _) => vec![(MESSAGE_LOOK, &sold)],
        };
        for (kind, text) in messages {
            self.send_text_message(player_id, kind, text);
        }
        None
    }
}

fn create_items_of(item_id: u16, amount: u64) -> Vec<Item> {
    let amount = amount.min(u64::from(u32::MAX)) as u32;
    get_item_type(item_id).map_or_else(Vec::new, |it| create_items(it, amount, 0))
}

/// The items in the currency of the NPC, the bags always in gold.
fn can_pay(player: &Player, currency: u16, cost: u64, bags: u64) -> bool {
    let gold = player.carried_money().saturating_add(player.balance);
    if currency == ITEM_GOLD_COIN {
        return gold >= cost.saturating_add(bags);
    }
    gold >= bags && u64::from(player.carried_item_count(currency)) >= cost
}

impl Player {
    fn has_filled_container(&self, item_id: u16) -> bool {
        let mut found = false;
        visit(self.inventory.iter().skip(1).flatten(), &mut |item| {
            let filled = item.container.as_ref().is_some_and(|container| !container.items.is_empty());
            found |= item.type_id == item_id && filled;
        });
        found
    }

    fn take_from_pouch(&mut self, item_id: u16, units: u32) {
        self.change_held(|player| {
            let mut missing = units;
            if let Some(items) = loot_pouch_mut(player) {
                take_sellable_inside(items, item_id, &mut missing);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::npc::{Npc, NpcType};
    use crate::creatures::Creature;
    use crate::game::game::WorldToPlayerMessage;
    use crate::items::item_type::use_item_types;
    use crate::enums::creature::CreatureType;
    use crate::utils::definitions::Position;
    use tokio::sync::mpsc::UnboundedReceiver;

    const PLAYER: CreatureId = 1;
    const NPC: CreatureId = 0x8000_0001;
    const BACKPACK: u16 = 2854;
    const ROPE: u16 = 3003;
    const ARROW: u16 = 3447;
    const VIAL: u16 = 2874;
    const CHAIR: u16 = 2775;
    const TOKEN: u16 = 22721;
    const AXE: u16 = 27451;

    fn item_type(id: u16, name: &str, weight: u32, setup: impl FnOnce(&mut ItemType)) -> ItemType {
        let mut it = ItemType { id, name: name.into(), weight, ..ItemType::default() };
        it.flags.pickupable = true;
        setup(&mut it);
        it
    }

    fn load_items() {
        let stackable = |it: &mut ItemType| it.flags.stackable = true;
        let container = |it: &mut ItemType| {
            it.flags.container = true;
            it.max_items = 20;
            it.slot_position = ItemType::SLOTP_BACKPACK;
        };
        use_item_types([
            item_type(ITEM_GOLD_COIN, "gold coin", 10, stackable),
            item_type(ITEM_PLATINUM_COIN, "platinum coin", 10, stackable),
            item_type(ITEM_CRYSTAL_COIN, "crystal coin", 10, stackable),
            item_type(TOKEN, "gold token", 10, stackable),
            item_type(ARROW, "arrow", 70, stackable),
            item_type(ROPE, "rope", 1800, |_| {}),
            item_type(AXE, "axe of destruction", 5000, |_| {}),
            item_type(VIAL, "vial", 180, |it| it.flags.fluid = true),
            item_type(CHAIR, "wooden chair", 900, |it| it.wrapable_to = 1),
            item_type(ITEM_DECORATION_KIT, "decoration kit", 900, |_| {}),
            item_type(BACKPACK, "backpack", 1800, container),
            item_type(ITEM_SHOPPING_BAG, "shopping bag", 800, container),
            item_type(GOLD_POUCH, "loot pouch", 0, container),
        ]);
    }

    fn line(item_id: u16, buy_price: u32, sell_price: u32) -> ShopBlock {
        ShopBlock { item_id, name: "thing".into(), buy_price, sell_price, ..ShopBlock::default() }
    }

    /// A player with money in the backpack in front of an NPC with `shop`.
    fn market(currency: u16, shop: Vec<ShopBlock>, money: &[(u16, u16)]) -> (GameWorld, UnboundedReceiver<WorldToPlayerMessage>) {
        load_items();
        let mut world = GameWorld::new(tokio::sync::mpsc::unbounded_channel().1);
        let position = Position::new(100, 100, 7);
        world.map.write().get_or_create_tile(position);
        for (id, kind) in [(PLAYER, CreatureType::Player), (NPC, CreatureType::Npc)] {
            let mut creature = Creature::new(id, format!("creature {id}"), kind);
            creature.position = position;
            world.add_creature(creature);
        }
        let mut player = Player::new(7, 1);
        player.capacity = 1_000_000;
        let mut backpack = Item::from_type_with_id(0, BACKPACK, 1);
        let inside = &mut backpack.ensure_container().unwrap().items;
        inside.extend(money.iter().map(|&(id, count)| Item::from_type_with_id(0, id, count)));
        player.inventory[SLOT_BACKPACK] = Some(backpack);
        world.players.insert(PLAYER, player);
        let (sender, receiver) = tokio::sync::mpsc::unbounded_channel();
        world.player_senders.insert(PLAYER, sender);
        let kind = NpcType { name: "Trader".into(), currency, shop, ..NpcType::default() };
        world.insert_npc(Npc::new(NPC, kind).with_spawn(position));
        assert!(world.open_shop_window(NPC, PLAYER, Vec::new()));
        (world, receiver)
    }

    fn player(world: &GameWorld) -> &Player {
        &world.players[&PLAYER]
    }

    fn texts(receiver: &mut UnboundedReceiver<WorldToPlayerMessage>) -> Vec<String> {
        std::iter::from_fn(|| receiver.try_recv().ok())
            .filter_map(|message| match message {
                WorldToPlayerMessage::TextMessage { text, .. } => Some(text),
                _ => None,
            })
            .collect()
    }

    fn on_floor(world: &GameWorld) -> Vec<u16> {
        let map = world.map.read();
        let tile = map.get_tile(&Position::new(100, 100, 7)).unwrap();
        tile.items.iter().map(|item| item.type_id).collect()
    }

    #[test]
    fn delivers_in_shopping_bags_and_charges_them() {
        let (mut world, mut receiver) = market(ITEM_GOLD_COIN, vec![line(ROPE, 50, 0)], &[(ITEM_CRYSTAL_COIN, 1)]);
        assert!(world.npc_sell_item(NPC, PLAYER, ROPE, 25, 1, false, true));
        assert_eq!(player(&world).carried_item_count(ROPE), 25);
        assert_eq!(player(&world).carried_item_count(ITEM_SHOPPING_BAG), 2);
        assert_eq!(player(&world).carried_money(), 10_000 - 25 * 50 - 2 * 20);
        assert_eq!(texts(&mut receiver), ["Bought 25x rope and 2 shopping bags for 1290 gold coins."]);
    }

    #[test]
    fn the_bank_pays_what_the_backpack_does_not() {
        let (mut world, _receiver) = market(ITEM_GOLD_COIN, vec![line(ARROW, 3, 0)], &[(ITEM_GOLD_COIN, 100)]);
        world.players.get_mut(&PLAYER).unwrap().balance = 500;
        assert!(world.npc_sell_item(NPC, PLAYER, ARROW, 150, 1, false, false));
        let buyer = player(&world);
        assert_eq!((buyer.carried_item_count(ARROW), buyer.carried_money(), buyer.balance), (150, 0, 150));
        assert!(!world.npc_sell_item(NPC, PLAYER, ARROW, 100, 1, false, false), "no money left");
        assert_eq!(player(&world).carried_item_count(ARROW), 150);
    }

    #[test]
    fn only_what_fits_is_charged() {
        let (mut world, mut receiver) = market(ITEM_GOLD_COIN, vec![line(ROPE, 10, 0)], &[(ITEM_PLATINUM_COIN, 5)]);
        // Weight for two ropes only.
        let weight = player(&world).inventory_weight() as i32;
        world.players.get_mut(&PLAYER).unwrap().capacity = weight as u32 + 2 * 1800;
        assert!(world.npc_sell_item(NPC, PLAYER, ROPE, 5, 1, false, false));
        assert_eq!(player(&world).carried_item_count(ROPE), 2);
        assert_eq!(player(&world).carried_money(), 400);
        assert_eq!(on_floor(&world), [ITEM_GOLD_COIN], "the change was too heavy");
        assert!(texts(&mut receiver).contains(&"Bought 2x rope for 20 gold coins.".to_string()));
    }

    #[test]
    fn ignoring_capacity_drops_on_the_floor() {
        let (mut world, _receiver) = market(ITEM_GOLD_COIN, vec![line(ROPE, 10, 0)], &[(ITEM_PLATINUM_COIN, 1)]);
        world.players.get_mut(&PLAYER).unwrap().capacity = 0;
        assert!(world.npc_sell_item(NPC, PLAYER, ROPE, 3, 1, true, false));
        assert_eq!(on_floor(&world), [ITEM_GOLD_COIN, ROPE, ROPE, ROPE]);
        assert_eq!(player(&world).carried_money(), 0);
    }

    #[test]
    fn furniture_comes_as_a_decoration_kit() {
        let (mut world, _receiver) = market(ITEM_GOLD_COIN, vec![line(CHAIR, 15, 0)], &[(ITEM_PLATINUM_COIN, 1)]);
        assert!(world.npc_sell_item(NPC, PLAYER, CHAIR, 1, 1, false, false));
        let mut wrapped = None;
        visit(player(&world).inventory.iter().flatten(), &mut |item| {
            if item.type_id == ITEM_DECORATION_KIT {
                wrapped = item.custom_attributes.get("unWrapId").cloned();
            }
        });
        assert_eq!(wrapped, Some(crate::items::item::AttributeValue::Int(CHAIR.into())));
    }

    #[test]
    fn another_currency_pays_the_items_and_gold_the_bags() {
        let money = [(TOKEN, 60), (ITEM_GOLD_COIN, 30)];
        let (mut world, mut receiver) = market(TOKEN, vec![line(ROPE, 25, 0)], &money);
        assert!(world.npc_sell_item(NPC, PLAYER, ROPE, 2, 1, false, true));
        assert_eq!(player(&world).carried_item_count(TOKEN), 10);
        assert_eq!(player(&world).carried_money(), 10);
        assert_eq!(
            texts(&mut receiver),
            ["Bought 2x rope for 50 gold tokens and 1x shopping bag for 20 gold coins."]
        );
    }

    #[test]
    fn buys_loot_from_nested_containers() {
        let (mut world, _receiver) = market(ITEM_GOLD_COIN, vec![line(ROPE, 0, 15)], &[]);
        let mut bag = Item::from_type_with_id(0, ITEM_SHOPPING_BAG, 1);
        let mut upgraded = Item::from_type_with_id(0, ROPE, 1);
        upgraded.tier = 1;
        bag.ensure_container().unwrap().items.extend([
            Item::from_type_with_id(0, ROPE, 1),
            Item::from_type_with_id(0, ROPE, 1),
            upgraded,
        ]);
        let seller = world.players.get_mut(&PLAYER).unwrap();
        seller.inventory[SLOT_BACKPACK].as_mut().unwrap().container.as_mut().unwrap().items.push(bag);
        let it = get_item_type(ROPE).unwrap();
        assert_eq!(world.npc_buys(NPC, PLAYER, it, 1, 10, true, false), 30);
        let seller = player(&world);
        assert_eq!(seller.carried_item_count(ROPE), 1, "the one with a tier stays");
        assert_eq!(seller.carried_money() + seller.balance, 30);
    }

    #[test]
    fn the_loot_pouch_goes_in_batches() {
        let (mut world, mut receiver) = market(ITEM_GOLD_COIN, vec![line(ROPE, 0, 15)], &[]);
        let mut pouch = Item::from_type_with_id(0, GOLD_POUCH, 1);
        pouch.ensure_container().unwrap().items =
            (0..12).map(|_| Item::from_type_with_id(0, ROPE, 1)).collect();
        world.players.get_mut(&PLAYER).unwrap().inventory[11] = Some(pouch);
        world.request_sale(PLAYER, GOLD_POUCH, 1, 1, false);
        world.tick_count += 1;
        world.process_loot_sales();
        assert_eq!(player(&world).carried_item_count(ROPE), 2);
        world.tick_count += LOOT_SALE_TICKS;
        world.process_loot_sales();
        assert_eq!(player(&world).carried_item_count(ROPE), 0);
        assert!(world.loot_sales.is_empty());
        assert_eq!(texts(&mut receiver), ["You sold all of the items from your loot pouch for 180 gold."]);
    }

    #[test]
    fn storages_and_fluids_choose_the_line() {
        load_items();
        let water = ShopBlock { sub_type: 1, ..line(VIAL, 10, 0) };
        let vial = get_item_type(VIAL).unwrap();
        assert!(is_for_sale(std::slice::from_ref(&water), vial, 1));
        assert!(!is_for_sale(&[water], vial, 2));
        let mut player = Player::new(1, 1);
        let secret = ShopBlock { storage_key: 100, storage_value: 2, ..line(ROPE, 1, 0) };
        assert!(!player.sees_shop_line(&secret));
        player.storage.insert(100, 2);
        assert!(player.sees_shop_line(&secret));
    }

    #[test]
    fn bag_costs_and_floor_limits() {
        load_items();
        let (rope, arrow) = (get_item_type(ROPE).unwrap(), get_item_type(ARROW).unwrap());
        let bag = get_item_type(ITEM_SHOPPING_BAG).unwrap();
        assert_eq!(bag_cost(rope, 21, false, true), 40);
        assert_eq!(bag_cost(arrow, 2_000, false, true), 20);
        assert_eq!(bag_cost(rope, 21, true, true), 0);
        assert_eq!(bag_cost(bag, 3, true, false), 60);
        assert!(floor_has_room(rope, 30, false, 0, 0));
        assert!(!floor_has_room(rope, 31, false, 0, 0));
        assert!(within_limits(arrow, 10_000) && !within_limits(rope, 101) && !within_limits(rope, 0));
    }

    /// The real scripts: talk to a trader of the datapack and buy from it.
    #[test]
    fn a_datapack_npc_sells() {
        let (mut world, mut receiver) = market(ITEM_GOLD_COIN, Vec::new(), &[(TOKEN, 100)]);
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let lua = crate::lua::environment::create_lua_state().unwrap();
        let core = root.join("data").to_string_lossy().replace('\\', "/");
        lua.globals().set("CORE_DIRECTORY", core).unwrap();
        lua.globals().set("SERVER_NAME", "test").unwrap();
        lua.globals().set("DATA_DIRECTORY", root.join("data-otservbr-global").to_string_lossy().into_owned()).unwrap();
        for file in [
            "data-otservbr-global/lib/core/storages.lua",
            "data/libs/functions/load.lua",
            "data/scripts/lib/register_npc_type.lua",
            "data/npclib/load.lua", "data-otservbr-global/npc/yana.lua"] {
            let source = std::fs::read_to_string(root.join(file)).unwrap();
            lua.load(source).set_name(file).exec().unwrap_or_else(|error| panic!("{file}: {error}"));
        }
        crate::lua::runtime_bindings::register_runtime_bindings(&lua).unwrap();
        world.npcs.clear();
        world.creatures.get_mut(&NPC).unwrap().name = "Yana".into();
        world.lua = Some(crate::game::game::SendLua::new(lua));
        world.register_npc(NPC);
        assert_eq!(world.npcs[&NPC].currency(), TOKEN);

        crate::lua::world_bridge::set_world(&mut world);
        world.npcs_hear(PLAYER, 1, "hi");
        assert!(world.npcs[&NPC].is_interacting_with(PLAYER));
        world.npcs_hear(PLAYER, 12, "trade");
        assert_eq!(player(&world).shop_owner, Some(NPC));
        let (_, shop) = world.open_shop(PLAYER).unwrap();
        assert!(shop.iter().any(|line| line.item_id == AXE && line.buy_price == 50));
        world.request_purchase(
            PLAYER,
            Purchase { item_id: AXE, sub_type: 0, amount: 1, ignore_cap: false, in_backpacks: false },
        );
        assert_eq!(player(&world).carried_item_count(AXE), 1);
        assert_eq!(player(&world).carried_item_count(TOKEN), 50);
        world.npcs_hear(PLAYER, 12, "bye");
        assert_eq!(player(&world).shop_owner, None);
        crate::lua::world_bridge::clear_world();
        assert_eq!(texts(&mut receiver), ["Bought 1x axe of destruction for 50 gold tokens."]);
    }
}
