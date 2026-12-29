//! Trades between two players.
//!
//! C++ `Game::playerRequestTrade`, `internalStartTrade`, `playerAcceptTrade`,
//! `internalCloseTrade`, `Player::checkTradeState` and `HouseTransferItem`.

use mlua::prelude::*;

use crate::config::get_boolean;
use crate::creatures::player::carry_add::Refusal;
use crate::game::game::{GameWorld, PlayerToWorldMessage, WorldToPlayerMessage};
use crate::game::{ground_containers, item_move};
use crate::game::npc_shop::MESSAGE_EVENT_ADVANCE;
use crate::game::store_items::{holds_store_item, is_store_item};
use crate::game::use_target::{floor_message, walk_and_then};
use crate::io::appearances::is_item_on_top;
use crate::items::description;
use crate::items::item::{Item, ItemAttribute};
use crate::items::item_type::get_item_type;
use crate::lua::creature_events::creature_value;
use crate::lua::events_xml;
use crate::lua::event_dispatch::event_callback_allows;
use crate::lua::functions::item_ref;
use crate::server::protocol::protocolgame::send::ContainerMark;
use crate::utils::definitions::{CreatureId, Position};

const MESSAGE_FAILURE: u8 = 21;
const MESSAGE_TRADE: u8 = 32;
const MESSAGE_TRANSACTION: u8 = 51;
const NOT_POSSIBLE: &str = "Sorry, not possible.";
const NOT_REACHABLE: &str = "Creature is not reachable.";
const UNTRADEABLE: &str = "This item is untradeable.";
const ALREADY_TRADED: &str = "This item is already being traded.";
const NOT_COMPLETED: &str = "Trade could not be completed.";
const SCHEDULED: &str = "Ownership is already scheduled to be transferred upon the next server restart.";
/// Position of the items of the player.
const HELD: u16 = 0xFFFF;
const MAX_ITEMS: usize = 100;
const HOUSE_DOCUMENT: u16 = 2834;

/// `RETURNVALUE_*` of `House:startTrade`.
const NO_ERROR: u32 = 0;
const PARTNER_FAR_AWAY: u32 = 72;
const NOT_YOUR_HOUSE: u32 = 73;
const PARTNER_OWNS_A_HOUSE: u32 = 74;
const PARTNER_HIGHEST_BIDDER: u32 = 75;
const CANNOT_TRADE_HOUSE: u32 = 76;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Source {
    /// The runtime id of an item the player carries.
    Held(u32),
    Ground(Position),
    House(u32),
}

/// What one side puts in.
#[derive(Debug, Clone)]
pub struct Offer {
    /// As it was when it was offered: the trade ends when it changes.
    pub item: Item,
    source: Source,
}

impl Offer {
    /// Id of the item among what its owner carries, 0 when it is not there.
    fn held_id(&self) -> u32 {
        match self.source {
            Source::Held(id) => id,
            _ => 0,
        }
    }
}

#[derive(Debug, Clone)]
pub struct TradeState {
    pub partner_id: CreatureId,
    /// `None` until this side makes its offer.
    pub offer: Option<Offer>,
    pub accepted: bool,
}

impl TradeState {
    fn new(partner_id: CreatureId, offer: Option<Offer>) -> Self {
        Self { partner_id, offer, accepted: false }
    }
}

fn contents(item: &Item) -> &[Item] {
    item.container.as_ref().map_or(&[], |container| &container.items)
}

/// Nobody took anything out of it, or put something in.
fn unchanged(before: &Item, now: &Item) -> bool {
    let (inside_before, inside_now) = (contents(before), contents(now));
    before.type_id == now.type_id
        && before.count == now.count
        && inside_before.len() == inside_now.len()
        && inside_before.iter().zip(inside_now).all(|(before, now)| unchanged(before, now))
}

fn holds(item: &Item, id: u32) -> bool {
    item.id == id || contents(item).iter().any(|inner| holds(inner, id))
}

/// The item and all that is in it, one container after the other.
pub(crate) fn flattened(item: &Item) -> Vec<&Item> {
    let mut all = vec![item];
    let mut containers = vec![item];
    let mut next = 0;
    while next < containers.len() {
        for inner in contents(containers[next]) {
            all.push(inner);
            if inner.container.is_some() {
                containers.push(inner);
            }
        }
        next += 1;
    }
    all
}

/// C++ `Game::getTradeErrorDescription`.
fn refusal_text(refusal: Option<Refusal>, item: &Item) -> String {
    let what = if item.is_stackable() && item.count > 1 { "these objects" } else { "this object" };
    match refusal {
        Some(Refusal::TooHeavy) => {
            let weight = description::weight_text(item);
            format!("You do not have enough capacity to carry {what}.\n {weight}")
        }
        Some(Refusal::NoRoom) => format!("You do not have enough room to carry {what}."),
        _ => NOT_COMPLETED.into(),
    }
}

impl GameWorld {
    fn reaches(&self, a: CreatureId, b: CreatureId) -> bool {
        let (Some(a), Some(b)) = (self.creatures.get(&a), self.creatures.get(&b)) else { return false };
        a.position.z == b.position.z && self.map.read().is_sight_clear(a.position, b.position)
    }

    fn trade_failure(&self, player_id: CreatureId, text: &str) {
        self.send_text_message(player_id, MESSAGE_FAILURE, text);
    }

    pub(crate) fn request_trade(
        &mut self,
        player_id: CreatureId,
        partner_id: CreatureId,
        position: Position,
        item_id: u16,
        stack_pos: u8,
    ) {
        let Some(at) = self.creatures.get(&player_id).map(|creature| creature.position) else { return };
        let partner = self.players.get(&partner_id).zip(self.creatures.get(&partner_id));
        let Some((partner, creature)) = partner.filter(|_| partner_id != player_id) else {
            return self.trade_failure(player_id, NOT_POSSIBLE);
        };
        let to = creature.position;
        if at.z != to.z || at.x.abs_diff(to.x) > 2 || at.y.abs_diff(to.y) > 2 {
            let text = format!("{} tells you to move closer.", partner.name);
            return self.send_text_message(player_id, MESSAGE_TRADE, &text);
        }
        if !self.reaches(player_id, partner_id) {
            return self.trade_failure(player_id, NOT_REACHABLE);
        }
        let Some(offer) = self.offer_at(player_id, position, item_id) else {
            return self.trade_failure(player_id, NOT_POSSIBLE);
        };
        if !offer.item.is_pickupable() || offer.item.unique_id != 0 {
            return self.trade_failure(player_id, NOT_POSSIBLE);
        }
        if is_store_item(&offer.item) || offer.item.has_owner() {
            return self.trade_failure(player_id, UNTRADEABLE);
        }
        if let Source::Ground(place) = offer.source {
            if place.z != at.z {
                return self.trade_failure(player_id, floor_message(at, place));
            }
            if at.x.abs_diff(place.x) > 1 || at.y.abs_diff(place.y) > 1 {
                let again = PlayerToWorldMessage::RequestTrade {
                    player_id,
                    target_id: partner_id,
                    pos: position,
                    sprite_id: item_id,
                    stack_pos,
                };
                return walk_and_then(self, player_id, place, again);
            }
        }
        let refusal = if self.is_traded(&offer) {
            Some(ALREADY_TRADED)
        } else if flattened(&offer.item).len() > MAX_ITEMS {
            Some("You can not trade more than 100 items.")
        } else if holds_store_item(&offer.item) {
            Some("This item cannot be trade.")
        } else {
            None
        };
        if let Some(refusal) = refusal {
            return self.send_text_message(player_id, MESSAGE_TRADE, refusal);
        }
        let allowed = self.trade_event("Player:onTradeRequest", "playerOnTradeRequest", |lua| {
            let item = item_ref::push_at(lua, player_id, item_id, position)?;
            Ok(vec![creature_value(lua, Some(player_id)), creature_value(lua, Some(partner_id)), item])
        });
        if allowed {
            self.start_trade(player_id, partner_id, offer);
        }
    }

    /// The event of `events.xml` and then the callbacks.
    fn trade_event(
        &self,
        event: &str,
        callback: &str,
        args: impl FnOnce(&Lua) -> LuaResult<Vec<LuaValue>>,
    ) -> bool {
        let Some(lua) = self.lua.as_ref() else { return true };
        let args = match args(lua) {
            Ok(args) => args,
            Err(e) => {
                tracing::error!("{event}: {e:?}");
                return false;
            }
        };
        if let Some(function) = events_xml::event(lua, event) {
            match function.call::<LuaValue>(LuaMultiValue::from_vec(args.clone())) {
                Ok(LuaValue::Nil | LuaValue::Boolean(false)) => return false,
                Ok(_) => {}
                Err(e) => {
                    tracing::error!("{event}: {e:?}");
                    return false;
                }
            }
        }
        event_callback_allows(lua, callback, &args)
    }

    fn offer_at(&mut self, player_id: CreatureId, position: Position, item_id: u16) -> Option<Offer> {
        if position.x != HELD {
            let item = self.top_ground_item(position, item_id)?.1;
            return Some(Offer { item, source: Source::Ground(position) });
        }
        let new_id = self.next_item_id();
        let player = self.players.get_mut(&player_id)?;
        let path = player.held_path(position)?;
        // The id finds it again when something else in the backpack moves.
        player.change_held_item(&path, item_id, |item| {
            if item.id == 0 {
                item.id = new_id;
            }
            true
        });
        let item = player.held_item(&path, item_id)?.clone();
        Some(Offer { source: Source::Held(item.id), item })
    }

    /// The first item of a tile that is not always on top, with its index (C++
    /// `Tile::getTopDownItem`).
    fn top_ground_item(&self, position: Position, item_id: u16) -> Option<(usize, Item)> {
        let map = self.map.read();
        let tile = map.get_tile(&position)?;
        let ground = tile.ground;
        let mut items = tile.items.iter().enumerate();
        let (index, entry) = items.find(|(_, item)| {
            Some(u32::from(item.type_id)) != ground && !is_item_on_top(item.type_id)
        })?;
        (entry.type_id == item_id).then(|| (index, map.full_item(&position, entry)))
    }

    fn is_traded(&self, offer: &Offer) -> bool {
        self.active_trades.values().filter_map(|trade| trade.offer.as_ref()).any(|other| {
            match (other.source, offer.source) {
                (Source::Held(theirs), Source::Held(mine)) => {
                    holds(&other.item, mine) || holds(&offer.item, theirs)
                }
                (theirs, mine) => theirs == mine,
            }
        })
    }

    /// C++ `Game::internalStartTrade`. The other side sees the offer after
    /// making its own.
    fn start_trade(&mut self, player_id: CreatureId, partner_id: CreatureId, offer: Offer) -> bool {
        let mine = self.active_trades.get(&player_id);
        if mine.is_some_and(|trade| trade.offer.is_some() || trade.partner_id != partner_id) {
            self.trade_failure(player_id, "You are already trading. Finish this trade first.");
            return false;
        }
        let theirs = self.active_trades.get(&partner_id);
        if theirs.is_some_and(|trade| trade.partner_id != player_id) {
            self.trade_failure(player_id, "This player is already trading.");
            return false;
        }
        let counter_offer = theirs.and_then(|trade| trade.offer.clone());
        let name = |id| self.players.get(&id).map(|player| player.name.clone()).unwrap_or_default();
        let (own_name, partner_name) = (name(player_id), name(partner_id));
        self.send_offer(player_id, own_name.clone(), &offer.item, true);
        match counter_offer {
            Some(counter_offer) => {
                self.send_offer(player_id, partner_name, &counter_offer.item, false);
                self.send_offer(partner_id, own_name, &offer.item, false);
            }
            None => {
                let text = format!("{own_name} wants to trade with you.");
                self.send_text_message(partner_id, MESSAGE_TRANSACTION, &text);
                self.active_trades.insert(partner_id, TradeState::new(player_id, None));
            }
        }
        self.active_trades.insert(player_id, TradeState::new(partner_id, Some(offer)));
        true
    }

    fn send_offer(&self, player_id: CreatureId, name: String, item: &Item, ack: bool) {
        let holder = self.players.get(&player_id).filter(|_| ack);
        let mark = |item| holder.map_or(ContainerMark::None, |player| player.container_mark(item));
        let items = flattened(item).into_iter().map(|item| (item.clone(), mark(item))).collect();
        self.send_to_player(player_id, WorldToPlayerMessage::TradeItemRequest { name, items, ack });
    }

    pub(crate) fn accept_trade(&mut self, player_id: CreatureId) {
        let Some(partner_id) = self.active_trades.get(&player_id).map(|trade| trade.partner_id) else {
            return;
        };
        if !self.reaches(player_id, partner_id) {
            return self.trade_failure(player_id, NOT_REACHABLE);
        }
        let partner_accepted = self.active_trades.get(&partner_id).is_some_and(|trade| trade.accepted);
        if let Some(trade) = self.active_trades.get_mut(&player_id) {
            trade.accepted = true;
        }
        if !partner_accepted {
            return;
        }
        let offer = |id| self.active_trades.get(&id).and_then(|trade| trade.offer.clone());
        let (Some(mine), Some(theirs)) = (offer(player_id), offer(partner_id)) else {
            for id in [player_id, partner_id] {
                self.send_text_message(id, MESSAGE_TRANSACTION, NOT_COMPLETED);
                self.end_trade(id);
            }
            return;
        };
        let allowed = self.trade_event("Player:onTradeAccept", "playerOnTradeAccept", |lua| {
            let item = |offer: &Offer| item_ref::push_loose(lua, offer.item.clone());
            Ok(vec![
                creature_value(lua, Some(player_id)),
                creature_value(lua, Some(partner_id)),
                item(&mine)?,
                item(&theirs)?,
            ])
        });
        // The scripts may have closed it, or changed the items.
        if !self.active_trades.contains_key(&player_id) {
            return;
        }
        if !allowed || !self.is_there(player_id, &mine) || !self.is_there(partner_id, &theirs) {
            return self.close_trade(player_id);
        }
        // Tried on copies, with the own offer still in place as in C++.
        let refused = (self.try_receive(partner_id, &mine, &theirs), self.try_receive(player_id, &theirs, &mine));
        if let (Ok(()), Ok(())) = refused {
            // One after the other: what the partner gives still takes its place when the first arrives.
            let given = self.take_offer(player_id, &mine);
            self.deliver(partner_id, player_id, &mine, given, &theirs);
            let received = self.take_offer(partner_id, &theirs);
            self.deliver(player_id, partner_id, &theirs, received, &mine);
        } else {
            let text = refusal_text(refused.0.err(), &mine.item);
            self.send_text_message(partner_id, MESSAGE_TRANSACTION, &text);
            let text = refusal_text(refused.1.err(), &theirs.item);
            self.send_text_message(player_id, MESSAGE_TRANSACTION, &text);
        }
        self.end_trade(player_id);
        self.end_trade(partner_id);
    }

    fn end_trade(&mut self, player_id: CreatureId) {
        self.active_trades.remove(&player_id);
        self.send_to_player(player_id, WorldToPlayerMessage::CloseTrade);
    }

    /// C++ `Game::internalCloseTrade`.
    pub(crate) fn close_trade(&mut self, player_id: CreatureId) {
        let Some(partner_id) = self.active_trades.get(&player_id).map(|trade| trade.partner_id) else {
            return;
        };
        for id in [player_id, partner_id] {
            self.trade_failure(id, "Trade cancelled.");
            self.end_trade(id);
        }
    }

    /// C++ `Player::checkTradeState`: an offer that was moved or changed ends
    /// the trade. Called every tick.
    pub(crate) fn check_trades(&mut self) {
        let broken: Vec<CreatureId> = self
            .active_trades
            .iter()
            .filter(|(id, trade)| {
                let lost = trade.offer.as_ref().is_some_and(|offer| !self.is_there(**id, offer));
                lost || self.walked_away(**id, trade)
            })
            .map(|(id, _)| *id)
            .collect();
        for id in broken {
            self.close_trade(id);
        }
    }

    /// More than two steps from the partner, or one from an item on the ground.
    fn walked_away(&self, id: CreatureId, trade: &TradeState) -> bool {
        let position = |id: CreatureId| self.creatures.get(&id).map(|creature| creature.position);
        let Some(here) = position(id) else { return true };
        let far = |there: Position, steps: u16| {
            here.z != there.z || here.x.abs_diff(there.x) > steps || here.y.abs_diff(there.y) > steps
        };
        let item = trade.offer.as_ref().is_some_and(|offer| match offer.source {
            Source::Ground(there) => far(there, 1),
            _ => false,
        });
        item || position(trade.partner_id).is_none_or(|partner| far(partner, 2))
    }

    fn is_there(&self, player_id: CreatureId, offer: &Offer) -> bool {
        match offer.source {
            Source::Held(id) => self
                .players
                .get(&player_id)
                .and_then(|player| player.item_at(&player.held_path_of(id)?))
                .is_some_and(|item| unchanged(&offer.item, item)),
            Source::Ground(position) => self
                .top_ground_item(position, offer.item.type_id)
                .is_some_and(|(_, item)| unchanged(&offer.item, &item)),
            Source::House(house_id) => {
                let owner = self.players.get(&player_id).map(|player| player.id);
                self.house_system.get_house(house_id).map(|house| house.owner_guid) == owner
            }
        }
    }

    fn try_receive(&self, player_id: CreatureId, offer: &Offer, own: &Offer) -> Result<(), Refusal> {
        let Some(player) = self.players.get(&player_id) else { return Err(Refusal::NoRoom) };
        player.clone().add_traded_item(offer.item.clone(), own.held_id()).map_err(|refused| refused.reason)
    }

    fn take_offer(&mut self, player_id: CreatureId, offer: &Offer) -> Option<Item> {
        match offer.source {
            Source::Held(id) => {
                let taken = self.change_carried(player_id, |player| {
                    let path = player.held_path_of(id)?;
                    let item = player.item_at(&path)?.clone();
                    player.change_held_item(&path, item.type_id, |_| false).then_some(item)
                });
                taken.flatten().map(|mut item| {
                    item.id = 0;
                    item
                })
            }
            Source::Ground(position) => {
                let (index, item) = self.top_ground_item(position, offer.item.type_id)?;
                let left: Vec<Item> = {
                    let map = self.map.read();
                    let entries = map.get_tile(&position)?.items.iter().enumerate();
                    let left = entries.filter(|(other, _)| *other != index);
                    left.map(|(_, entry)| map.full_item(&position, entry)).collect()
                };
                self.map.write().set_ground(&position, &left);
                self.decay_system.resync_position(position, &left);
                ground_containers::refresh_windows(self, position);
                self.show_tile(position);
                Some(Item { ground_slot: 0, ..item })
            }
            Source::House(_) => Some(offer.item.clone()),
        }
    }

    /// `own` is what the receiver gives: nothing goes into it.
    /// `C++ Item::onTradeEvent(ON_TRADE_TRANSFER)` for the houses.
    fn deliver(&mut self, to: CreatureId, from: CreatureId, offer: &Offer, item: Option<Item>, own: &Offer) {
        if let Source::House(house_id) = offer.source {
            return self.sell_house(house_id, from, to);
        }
        let Some(item) = item else {
            tracing::error!("Trade from {from} to {to}: the {} was gone", offer.item.type_id);
            return;
        };
        let empty_slots = |world: &Self| -> Vec<usize> {
            let slots = world.players.get(&to).map(|player| player.inventory.iter().enumerate());
            slots.into_iter().flatten().filter(|(_, item)| item.is_none()).map(|(slot, _)| slot).collect()
        };
        let (kind, before) = (get_item_type(item.type_id), empty_slots(self));
        let refused = self.change_carried(to, |player| player.add_traded_item(item, own.held_id()));
        if let Some(Err(refused)) = refused {
            return self.put_on_floor_of(to, vec![refused.item]);
        }
        let after = empty_slots(self);
        let slot = before.into_iter().find(|slot| !after.contains(slot)).unwrap_or(crate::game::item_system::SLOT_BACKPACK.into());
        if let Some(kind) = kind {
            item_move::play_move(self, None, to, kind, Position::new(u16::MAX, slot as u16, 0));
        }
    }

    fn sell_house(&mut self, house_id: u32, seller: CreatureId, buyer: CreatureId) {
        let Some(guid) = self.players.get(&buyer).map(|player| player.id) else { return };
        if !self.schedule_house_owner(house_id, guid) {
            let text = "The house transfer failed. Ownership was not changed.";
            return self.send_text_message(buyer, MESSAGE_EVENT_ADVANCE, text);
        }
        let later = if get_boolean("togglehouseTransferOnRestart") {
            " The ownership will be transferred upon server restart."
        } else {
            ""
        };
        let bought = format!("You have successfully bought the house.{later}");
        self.send_text_message(buyer, MESSAGE_EVENT_ADVANCE, &bought);
        let sold = format!("You have successfully sold your house.{later}");
        self.send_text_message(seller, MESSAGE_EVENT_ADVANCE, &sold);
    }

    /// `house:startTrade(player, tradePartner)`.
    pub(crate) fn start_house_trade(&mut self, house_id: u32, player_id: CreatureId, partner_id: CreatureId) -> u32 {
        let (Some(from), Some(to)) = (self.creatures.get(&player_id), self.creatures.get(&partner_id)) else {
            return PARTNER_FAR_AWAY;
        };
        let (from, to) = (from.position, to.position);
        if from.z != to.z || from.x.abs_diff(to.x) > 2 || from.y.abs_diff(to.y) > 2 {
            return PARTNER_FAR_AWAY;
        }
        let guid = |id| self.players.get(&id).map_or(0, |player| player.id);
        let (owner, partner) = (guid(player_id), guid(partner_id));
        let Some(house) = self.house_system.get_house(house_id).filter(|house| house.owner_guid == owner) else {
            return NOT_YOUR_HOUSE;
        };
        if self.house_system.get_house_by_owner_guid(partner).is_some() {
            return PARTNER_OWNS_A_HOUSE;
        }
        if self.house_system.iter_houses().any(|house| partner != 0 && house.bidder == partner) {
            return PARTNER_HIGHEST_BIDDER;
        }
        if get_boolean("togglehouseTransferOnRestart") && house.new_owner >= 0 {
            for (id, verb) in [(partner_id, "buy"), (player_id, "sell")] {
                let text = format!("You cannot {verb} this house. {SCHEDULED}");
                self.send_text_message(id, MESSAGE_EVENT_ADVANCE, &text);
            }
            return CANNOT_TRADE_HOUSE;
        }
        let mut document = Item::from_type(HOUSE_DOCUMENT, 1);
        let text = format!("It is a house transfer document for '{}'.", house.name);
        document.set_attribute_string(ItemAttribute::Description, text);
        let offer = Offer { item: document, source: Source::House(house_id) };
        if self.is_traded(&offer) {
            return CANNOT_TRADE_HOUSE;
        }
        self.start_trade(player_id, partner_id, offer);
        NO_ERROR
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::creature::Creature;
    use crate::creatures::player::player::Player;
    use crate::enums::creature::CreatureType;
    use crate::items::container::Container;
    use crate::items::item_type::{use_item_types, ItemType};
    use crate::world::tile::Tile;

    const ANA: CreatureId = 0x1000_0001;
    const BIA: CreatureId = 0x1000_0002;
    const BAG: u16 = 2853;
    const SWORD: u16 = 3264;
    const SHIELD: u16 = 3412;
    const BACKPACK_SLOT: Position = Position { x: HELD, y: 3, z: 0 };

    fn bag(items: Vec<Item>) -> Item {
        let mut bag = Item::from_type(BAG, 1);
        let mut inside = Container::new(BAG.into(), 8);
        inside.items = items;
        bag.container = Some(Box::new(inside));
        bag
    }

    fn world() -> GameWorld {
        use_item_types([BAG, SWORD, SHIELD].map(|id| {
            let mut kind = ItemType { id, stack_size: 1, ..ItemType::default() };
            kind.flags.pickupable = true;
            kind.flags.container = id == BAG;
            kind.max_items = if id == BAG { 8 } else { 0 };
            kind
        }));
        let mut world = GameWorld::default();
        for (id, x, item) in [(ANA, 100, SWORD), (BIA, 101, SHIELD)] {
            let position = Position::new(x, 100, 7);
            let mut creature = Creature::new(id, "Ana".into(), CreatureType::Player);
            creature.position = position;
            let mut player = Player::new(id, 1);
            player.capacity = 100_000;
            player.max_capacity = 100_000;
            player.inventory[3] = Some(bag(vec![Item::from_type(item, 1)]));
            world.creatures.insert(id, creature);
            world.players.insert(id, player);
            world.map.write().set_tile(Tile::new(position));
        }
        world
    }

    fn open_backpack(world: &mut GameWorld, id: CreatureId) -> Position {
        let player = world.players.get_mut(&id).expect("player");
        let mut window = player.inventory[3].as_ref().and_then(|item| item.container.clone()).expect("bag");
        window.inventory_slot = Some(3);
        player.open_containers.insert(0, *window);
        Position::new(HELD, 0x40, 0)
    }

    fn inside(world: &GameWorld, id: CreatureId) -> Vec<u16> {
        world.players[&id].inventory[3].iter().flat_map(contents).map(|item| item.type_id).collect()
    }

    #[test]
    fn both_sides_offer_and_the_items_change_hands() {
        let mut world = world();
        let sword = open_backpack(&mut world, ANA);
        let shield = open_backpack(&mut world, BIA);
        world.request_trade(ANA, BIA, sword, SWORD, 0);
        world.accept_trade(ANA);
        world.request_trade(BIA, ANA, shield, SHIELD, 0);
        assert!(world.active_trades[&BIA].offer.is_some());
        world.accept_trade(BIA);
        assert_eq!((inside(&world, ANA), inside(&world, BIA)), (vec![SHIELD], vec![SWORD]));
        assert!(world.active_trades.is_empty());
    }

    #[test]
    fn the_payment_does_not_go_into_the_offered_backpack() {
        const HAND: usize = 6;
        // Without another place for the sword nothing changes hands.
        for (other_place, bia_has) in [(None, vec![SHIELD]), (Some(bag(vec![])), vec![SWORD])] {
            let mut world = world();
            let traded = other_place.is_some();
            world.players.get_mut(&BIA).expect("partner").inventory[HAND] = other_place;
            let sword = open_backpack(&mut world, ANA);
            world.request_trade(ANA, BIA, sword, SWORD, 0);
            world.request_trade(BIA, ANA, BACKPACK_SLOT, BAG, 0);
            world.accept_trade(BIA);
            world.accept_trade(ANA);
            assert!(world.active_trades.is_empty());
            let bags = world.players[&BIA].inventory.iter().flatten();
            assert_eq!(bags.flat_map(contents).map(|item| item.type_id).collect::<Vec<_>>(), bia_has);
            assert_eq!(inside(&world, ANA), [if traded { BAG } else { SWORD }]);
            let received = world.players[&ANA].inventory[3].iter().flat_map(contents).flat_map(contents);
            assert_eq!(received.map(|item| item.type_id).collect::<Vec<_>>(), vec![SHIELD; usize::from(traded)]);
        }
    }

    #[test]
    fn the_payment_does_not_join_the_offered_stack() {
        const COIN: u16 = 3031;
        let mut world = world();
        let mut coin = ItemType { id: COIN, stack_size: 100, ..ItemType::default() };
        coin.flags.pickupable = true;
        coin.flags.stackable = true;
        let mut bag_type = ItemType { id: BAG, stack_size: 1, max_items: 8, ..ItemType::default() };
        bag_type.flags.pickupable = true;
        bag_type.flags.container = true;
        use_item_types([coin, bag_type]);
        for (id, count) in [(ANA, 10), (BIA, 20)] {
            let player = world.players.get_mut(&id).expect("player");
            player.inventory[3] = Some(bag(vec![Item::from_type(COIN, count)]));
            let coins = open_backpack(&mut world, id);
            world.request_trade(id, if id == ANA { BIA } else { ANA }, coins, COIN, 0);
        }
        world.accept_trade(BIA);
        world.accept_trade(ANA);
        let counts = |id| world.players[&id].inventory[3].iter().flat_map(contents).map(|item| item.count).collect::<Vec<_>>();
        assert_eq!((counts(ANA), counts(BIA)), (vec![20], vec![10]));
    }

    #[test]
    fn the_item_on_top_of_the_floor_is_offered() {
        let mut world = world();
        let here = world.creatures[&ANA].position;
        world.put_on_floor(here, vec![Item::from_type(SWORD, 1)]);
        world.put_on_floor(here, vec![Item::from_type(SHIELD, 1)]);
        assert!(world.top_ground_item(here, SWORD).is_none());
        assert!(world.top_ground_item(here, SHIELD).is_some());
    }

    #[test]
    fn the_trade_ends_when_the_offer_changes() {
        let mut world = world();
        world.request_trade(ANA, BIA, BACKPACK_SLOT, BAG, 0);
        world.check_trades();
        assert_eq!(world.active_trades.len(), 2);
        let backpack = world.players.get_mut(&ANA).and_then(|player| player.inventory[3].as_mut());
        backpack.and_then(|item| item.container.as_mut()).expect("bag").items.clear();
        world.check_trades();
        assert!(world.active_trades.is_empty());
    }

    #[test]
    fn the_trade_ends_when_a_player_walks_away() {
        let mut world = world();
        world.request_trade(ANA, BIA, BACKPACK_SLOT, BAG, 0);
        let there = world.creatures[&ANA].position;
        world.creatures.get_mut(&BIA).expect("partner").position = Position { x: there.x + 2, ..there };
        world.check_trades();
        assert_eq!(world.active_trades.len(), 2);
        world.creatures.get_mut(&BIA).expect("partner").position.x += 1;
        world.check_trades();
        assert!(world.active_trades.is_empty());
    }

    #[test]
    fn an_item_is_offered_once_and_not_from_far() {
        let mut world = world();
        world.request_trade(ANA, BIA, BACKPACK_SLOT, BAG, 0);
        world.close_trade(BIA);
        assert!(world.active_trades.is_empty());
        world.creatures.get_mut(&BIA).expect("partner").position.x += 5;
        world.request_trade(ANA, BIA, BACKPACK_SLOT, BAG, 0);
        assert!(world.active_trades.is_empty());
    }

    #[test]
    fn a_house_is_sold_by_its_owner() {
        let mut world = world();
        let house = crate::game::house_system::House { id: 5, owner_guid: ANA, new_owner: -1, ..Default::default() };
        world.house_system.insert_house(house);
        assert_eq!(world.start_house_trade(5, BIA, ANA), NOT_YOUR_HOUSE);
        assert_eq!(world.start_house_trade(5, ANA, BIA), NO_ERROR);
        assert_eq!(world.active_trades[&ANA].offer.as_ref().map(|offer| offer.item.type_id), Some(HOUSE_DOCUMENT));
        world.check_trades();
        assert_eq!(world.active_trades.len(), 2);
        assert_eq!(world.start_house_trade(5, ANA, BIA), CANNOT_TRADE_HOUSE);
    }

    #[test]
    fn the_window_lists_one_container_after_the_other() {
        let item = |id| Item::from_type(id, 1);
        let offer = bag(vec![bag(vec![item(SWORD)]), item(SHIELD)]);
        let ids: Vec<u16> = flattened(&offer).iter().map(|item| item.type_id).collect();
        assert_eq!(ids, [BAG, BAG, SHIELD, SWORD]);
    }
}
