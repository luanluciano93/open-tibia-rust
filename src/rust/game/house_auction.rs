//! House auctions and transfers of the Cyclopedia.
//!
//! C++ side: `Game::playerCyclopediaHouse*`, `Player::can*House` and
//! `ProtocolGame::sendCyclopediaHouseList`.

use crate::creatures::player::Player;
use crate::database::queries;
use crate::game::game::GameWorld;
use crate::game::house_system::{unix_now, House, HouseState};
use crate::network::message::NetworkMessage;
use crate::network::output::OutputMessage;
use crate::server::protocol::protocolgame::send;
use crate::utils::definitions::CreatureId;
use std::collections::BTreeMap;

const GUILD_LEADER: u32 = 3;
/// `bid_end_date` is a signed column.
const LAST_DATE: u32 = i32::MAX as u32;

mod action {
    pub const BID: u8 = 1;
    pub const MOVE_OUT: u8 = 2;
    pub const TRANSFER: u8 = 3;
    pub const CANCEL_MOVE_OUT: u8 = 4;
    pub const CANCEL_TRANSFER: u8 = 5;
    pub const ACCEPT_TRANSFER: u8 = 6;
    pub const REJECT_TRANSFER: u8 = 7;
}

mod bid_result {
    pub const SUCCESS: u8 = 0;
    pub const LOWER_BID: u8 = 1;
    pub const ROOKGAARD: u8 = 3;
    pub const PREMIUM: u8 = 5;
    pub const GUILDHALL: u8 = 6;
    pub const ONE_HOUSE_AT_A_TIME: u8 = 11;
    pub const NOT_ENOUGH_MONEY: u8 = 17;
    pub const NOT_ENOUGH_GUILD_MONEY: u8 = 21;
    pub const INTERNAL: u8 = 24;
}

mod transfer_result {
    pub const SUCCESS: u8 = 0;
    pub const NOT_OWNER: u8 = 2;
    pub const NO_CHARACTER: u8 = 4;
    pub const PREMIUM: u8 = 7;
    pub const ROOKGAARD: u8 = 16;
    pub const ALREADY_OWNER: u8 = 19;
    pub const INTERNAL: u8 = 32;
}

mod accept_result {
    pub const SUCCESS: u8 = 0;
    pub const NOT_NEW_OWNER: u8 = 2;
    pub const ALREADY_ACCEPTED: u8 = 7;
    pub const ROOKGAARD: u8 = 8;
    pub const PREMIUM: u8 = 9;
    pub const FROZEN: u8 = 15;
    pub const INTERNAL: u8 = 19;
}

/// 0xAD. Houses go by their client id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HouseRequest {
    /// Houses of a town, or the ones of the player when the name is empty.
    List { town: String },
    Bid { house: u32, amount: u64 },
    MoveOut { house: u32, date: u32 },
    Transfer { house: u32, date: u32, new_owner: String, price: u64 },
    CancelMoveOut { house: u32 },
    CancelTransfer { house: u32 },
    AcceptTransfer { house: u32 },
    RejectTransfer { house: u32 },
}

impl HouseRequest {
    pub fn parse(action: u8, data: &[u8]) -> Option<Self> {
        let mut msg = NetworkMessage::from_bytes(data.to_vec());
        if action == 0 {
            return Some(Self::List { town: msg.read_string().ok()? });
        }
        let house = msg.read_u32().ok()?;
        Some(match action {
            action::BID => Self::Bid { house, amount: msg.read_u64().ok()? },
            action::MOVE_OUT => Self::MoveOut { house, date: msg.read_u32().ok()? },
            action::TRANSFER => Self::Transfer {
                house,
                date: msg.read_u32().ok()?,
                new_owner: msg.read_string().ok()?,
                price: msg.read_u64().ok()?,
            },
            action::CANCEL_MOVE_OUT => Self::CancelMoveOut { house },
            action::CANCEL_TRANSFER => Self::CancelTransfer { house },
            action::ACCEPT_TRANSFER => Self::AcceptTransfer { house },
            action::REJECT_TRANSFER => Self::RejectTransfer { house },
            _ => return None,
        })
    }
}

/// A bid that is accepted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Bid {
    /// The player holds the house now, for the price in `highest`.
    Winning { highest: u64 },
    /// Under what the holder offered: it only raises the price.
    RaisesPrice,
}

/// What a bid needs in the bank, the rent of the first month included.
fn cost(house: &House, amount: u64) -> u64 {
    u64::from(house.rent).saturating_add(amount)
}

fn resolve_bid(house: &House, amount: u64, balance: u64) -> Option<Bid> {
    if amount == 0 || balance < cost(house, amount) {
        return None;
    }
    if house.bidder_name.is_empty() {
        Some(Bid::Winning { highest: 0 })
    } else if amount > house.internal_bid {
        Some(Bid::Winning { highest: house.internal_bid + 1 })
    } else {
        (amount > house.highest_bid).then_some(Bid::RaisesPrice)
    }
}

/// Server save of the day the auction closes (C++ `calculateBidEndDate`).
fn bid_end_date(now: u32, days: u64, save_time: &str) -> u32 {
    let mut parts = save_time.split(':').map(|part| part.trim().parse::<u64>().unwrap_or(0));
    let seconds = [3600, 60, 1].iter().map(|unit| unit * parts.next().unwrap_or(0)).sum::<u64>();
    let midnight = u64::from(now) / 86400 * 86400;
    (midnight + days * 86400 + seconds).min(u64::from(LAST_DATE)) as u32
}

struct Viewer<'a> {
    guid: u32,
    name: &'a str,
}

/// 0xC7, with what each house tells this player.
fn write_house_list(
    msg: &mut OutputMessage,
    houses: &BTreeMap<u32, &House>,
    viewer: &Viewer,
    bid_error: impl Fn(&House) -> u8,
    accept_error: impl Fn(&House) -> u8,
) {
    msg.write_u8(0xC7);
    msg.write_u16(houses.len() as u16);
    for (&client_id, house) in houses {
        msg.write_u32(client_id);
        msg.write_u8(0x01); // 0 = under renovation
        msg.write_u8(house.state as u8);
        if house.state == HouseState::Available {
            let is_bidder = house.bidder_name == viewer.name;
            msg.write_string(&house.bidder_name);
            msg.write_u8(u8::from(is_bidder));
            msg.write_u8(bid_error(house));
            if !house.bidder_name.is_empty() {
                msg.write_u32(house.bid_end_date);
                msg.write_u64(house.highest_bid);
                if is_bidder {
                    msg.write_u64(house.internal_bid);
                }
            }
            continue;
        }
        let is_owner = house.owner_guid == viewer.guid;
        msg.write_string(&house.owner_name);
        msg.write_u32(house.paid_until);
        msg.write_u8(u8::from(is_owner));
        if is_owner {
            msg.write_u8(0);
            msg.write_u8(0);
        }
        match house.state {
            HouseState::Transfer => {
                msg.write_u32(house.bid_end_date);
                msg.write_string(&house.bidder_name);
                msg.write_u8(0);
                msg.write_u64(house.internal_bid);
                let is_new_owner = house.bidder_name == viewer.name;
                msg.write_u8(u8::from(is_new_owner));
                if is_new_owner {
                    msg.write_u8(accept_error(house));
                    msg.write_u8(0);
                }
                if is_owner {
                    msg.write_u8(0);
                }
            }
            HouseState::MoveOut => {
                msg.write_u32(house.bid_end_date);
                if is_owner {
                    msg.write_u8(0);
                }
            }
            HouseState::Available | HouseState::Rented => {}
        }
    }
}

impl GameWorld {
    pub(crate) fn handle_house_request(&mut self, player_id: CreatureId, request: HouseRequest) {
        let Some(name) = self.creatures.get(&player_id).map(|creature| creature.name.clone()) else { return };
        if !self.players.contains_key(&player_id) {
            return;
        }
        if let HouseRequest::List { town } = &request {
            self.send_house_list(player_id, town);
            return;
        }
        if !crate::config::get_boolean("toggleCyclopediaHouseAuction") {
            return;
        }
        let (client_id, action, result) = match request {
            HouseRequest::List { .. } => return,
            HouseRequest::Bid { house, amount } => {
                self.bid_on_house(player_id, &name, house, amount);
                return;
            }
            HouseRequest::MoveOut { house, date } => {
                (house, action::MOVE_OUT, self.move_out_of_house(player_id, house, date))
            }
            HouseRequest::CancelMoveOut { house } => {
                (house, action::CANCEL_MOVE_OUT, self.stay_in_house(player_id, house))
            }
            HouseRequest::Transfer { house, date, new_owner, price } => {
                let Some(result) = self.offer_house(player_id, house, date, &new_owner, price) else { return };
                (house, action::TRANSFER, result)
            }
            HouseRequest::CancelTransfer { house } => {
                (house, action::CANCEL_TRANSFER, self.cancel_house_transfer(player_id, house))
            }
            HouseRequest::AcceptTransfer { house } => {
                (house, action::ACCEPT_TRANSFER, self.accept_house_transfer(player_id, house))
            }
            HouseRequest::RejectTransfer { house } => {
                let result = self.reject_house_transfer(player_id, house);
                // The client reads the refusal as one of the transfer itself.
                let failed = result != transfer_result::SUCCESS;
                (house, if failed { action::TRANSFER } else { action::REJECT_TRANSFER }, result)
            }
        };
        self.send_house_message(player_id, client_id, action, result, false);
        if result == 0 {
            self.send_house_list(player_id, "");
        }
    }

    fn send_house_message(&self, player_id: CreatureId, house: u32, action: u8, result: u8, bid_success: bool) {
        let mut msg = OutputMessage::new();
        send::send_house_auction_message(&mut msg, house, action, result, bid_success);
        self.send_raw(player_id, &msg);
    }

    fn send_house_limit(&self, player_id: CreatureId, text: &str) {
        let mut msg = OutputMessage::new();
        send::send_fyi_box(&mut msg, text);
        self.send_raw(player_id, &msg);
    }

    fn send_house_list(&self, player_id: CreatureId, town: &str) {
        let Some((player, creature)) = self.players.get(&player_id).zip(self.creatures.get(&player_id)) else {
            return;
        };
        let viewer = Viewer { guid: player.id, name: &creature.name };
        let mut houses = BTreeMap::new();
        for house in self.house_system.iter_houses() {
            let listed = if town.is_empty() {
                house.owner_guid == viewer.guid || house.bidder_name == viewer.name
            } else {
                self.house_system.get_town(house.town_id).is_some_and(|known| known.name == town)
            };
            if listed {
                houses.insert(house.client_id, house);
            }
        }
        let mut msg = OutputMessage::new();
        write_house_list(
            &mut msg,
            &houses,
            &viewer,
            |house| self.bid_error(player, house),
            |house| accept_error(player, house),
        );
        self.send_raw(player_id, &msg);
    }

    /// 0xC6, when the player enters the game.
    pub(crate) fn send_houses_info(&self, player_id: CreatureId) {
        let Some(player) = self.players.get(&player_id) else { return };
        let mut houses: Vec<&House> = self.house_system.iter_houses().collect();
        houses.sort_unstable_by_key(|house| house.id);
        let own = houses.iter().find(|house| house.owner_guid == player.id);
        let count = self.house_system.count_by_account(player.account_id).min(255) as u8;
        let ids: Vec<u32> = houses.iter().map(|house| house.client_id).collect();
        let mut msg = OutputMessage::new();
        send::send_houses_info(&mut msg, own.map_or(0, |house| house.client_id), count, &ids);
        self.send_raw(player_id, &msg);
    }

    /// C++ `Player::canBidHouse`.
    fn bid_error(&self, player: &Player, house: &House) -> u8 {
        let needed = cost(house, house.highest_bid);
        if player.vocation as u16 == 0 {
            return bid_result::ROOKGAARD;
        }
        if !player.is_premium() {
            return bid_result::PREMIUM;
        }
        if player.balance < needed {
            return bid_result::NOT_ENOUGH_MONEY;
        }
        if house.guildhall {
            if let Some(guild) = player.guild_id.and_then(|id| self.guild_system.get(id)) {
                if guild.member_rank_level(player.id).is_some_and(|level| level != GUILD_LEADER) {
                    return bid_result::GUILDHALL;
                }
                if guild.bank_balance < needed {
                    return bid_result::NOT_ENOUGH_GUILD_MONEY;
                }
            }
        }
        bid_result::SUCCESS
    }

    fn bid_on_house(&mut self, player_id: CreatureId, name: &str, client_id: u32, amount: u64) {
        let Some(house) = self.house_system.get_house_by_client_id(client_id) else { return };
        let Some(player) = self.players.get(&player_id) else { return };
        let refuse = |result| self.send_house_message(player_id, client_id, action::BID, result, false);
        // Only houses without an owner are auctioned.
        if house.state != HouseState::Available {
            return refuse(bid_result::INTERNAL);
        }
        let limit = crate::config::get_unsigned("maxHousesLimit");
        if self.house_system.count_by_account(player.account_id) as u64 >= limit {
            return self.send_house_limit(
                player_id,
                &format!(
                    "You have reached the maximum number of houses you can own or bid on. The limit is {limit}."
                ),
            );
        }
        if self.house_system.iter_houses().any(|house| house.bidder_name == name) {
            return refuse(bid_result::ONE_HOUSE_AT_A_TIME);
        }
        let error = self.bid_error(player, house);
        if error != bid_result::SUCCESS {
            return refuse(error);
        }
        let Some(bid) = resolve_bid(house, amount, player.balance) else {
            return refuse(bid_result::NOT_ENOUGH_MONEY);
        };

        let (house_id, guid, charge) = (house.id, player.id, cost(house, amount));
        let town = self.house_system.get_town(house.town_id).map(|town| town.name.clone());
        let outbid = (house.bidder > 0).then(|| (house.bidder, cost(house, house.internal_bid)));
        let result = match bid {
            Bid::RaisesPrice => {
                if let Some(house) = self.house_system.get_house_mut(house_id) {
                    house.highest_bid = amount;
                }
                bid_result::LOWER_BID
            }
            Bid::Winning { highest } => {
                if let Some(player) = self.players.get_mut(&player_id) {
                    player.balance = player.balance.saturating_sub(charge);
                }
                self.send_bank_balance(player_id);
                if let Some((bidder, refund)) = outbid {
                    self.credit_bank(bidder, refund);
                }
                if let Some(house) = self.house_system.get_house_mut(house_id) {
                    if house.bidder_name.is_empty() {
                        let days = crate::config::get_unsigned("daysToCloseBid").min(255);
                        let save_time = crate::config::get_string("globalServerSaveTime");
                        house.bid_end_date = bid_end_date(unix_now(), days, &save_time);
                    }
                    house.highest_bid = highest;
                    house.internal_bid = amount;
                    house.bidder = guid;
                    house.bidder_name = name.to_string();
                }
                bid_result::SUCCESS
            }
        };
        self.save_house(house_id);
        let Some(town) = town else { return };
        self.send_house_message(player_id, client_id, action::BID, result, true);
        self.send_house_list(player_id, &town);
    }

    /// The house, when it is in `state` and belongs to the player.
    fn own_house(&self, player_id: CreatureId, client_id: u32, state: HouseState) -> Result<u32, u8> {
        let house = self.house_system.get_house_by_client_id(client_id);
        let house = house.filter(|house| house.state == state).ok_or(transfer_result::INTERNAL)?;
        let guid = self.players.get(&player_id).map(|player| player.id);
        if guid == Some(house.owner_guid) { Ok(house.id) } else { Err(transfer_result::NOT_OWNER) }
    }

    fn change_house(&mut self, house_id: u32, change: impl FnOnce(&mut House)) {
        if let Some(house) = self.house_system.get_house_mut(house_id) {
            change(house);
        }
        self.save_house(house_id);
    }

    fn move_out_of_house(&mut self, player_id: CreatureId, client_id: u32, date: u32) -> u8 {
        match self.own_house(player_id, client_id, HouseState::Rented) {
            Err(error) => error,
            Ok(house_id) => {
                self.change_house(house_id, |house| {
                    house.bid_end_date = date.min(LAST_DATE);
                    house.state = HouseState::MoveOut;
                });
                transfer_result::SUCCESS
            }
        }
    }

    fn stay_in_house(&mut self, player_id: CreatureId, client_id: u32) -> u8 {
        match self.own_house(player_id, client_id, HouseState::MoveOut) {
            Err(error) => error,
            Ok(house_id) => {
                self.change_house(house_id, |house| {
                    house.bid_end_date = 0;
                    house.state = HouseState::Rented;
                });
                transfer_result::SUCCESS
            }
        }
    }

    /// `None` when the player was already told why not.
    fn offer_house(
        &mut self,
        player_id: CreatureId,
        client_id: u32,
        date: u32,
        new_owner: &str,
        price: u64,
    ) -> Option<u8> {
        let Some(buyer) = self.find_house_buyer(new_owner) else {
            return Some(transfer_result::NO_CHARACTER);
        };
        let house = self.house_system.get_house_by_client_id(client_id);
        let Some(house) = house.filter(|house| house.state == HouseState::Rented) else {
            return Some(transfer_result::INTERNAL);
        };
        let limit = crate::config::get_unsigned("maxHousesLimit");
        if self.house_system.count_by_account(buyer.account_id) as u64 >= limit {
            self.send_house_limit(
                player_id,
                &format!(
                    "The new owner, {new_owner}, has reached the maximum number of houses they can own or bid on. \
                     The limit is {limit}."
                ),
            );
            return None;
        }
        let guid = self.players.get(&player_id)?.id;
        let error = if guid != house.owner_guid {
            transfer_result::NOT_OWNER
        } else if guid == buyer.id {
            transfer_result::ALREADY_OWNER
        } else if buyer.vocation == 0 {
            transfer_result::ROOKGAARD
        } else if !crate::config::get_boolean("freePremium") && buyer.premium_ends <= i64::from(unix_now()) {
            transfer_result::PREMIUM
        } else {
            transfer_result::SUCCESS
        };
        if error == transfer_result::SUCCESS {
            let house_id = house.id;
            self.change_house(house_id, |house| {
                house.bidder_name = buyer.name;
                house.bidder = buyer.id;
                house.internal_bid = price;
                house.bid_end_date = date.min(LAST_DATE);
                house.state = HouseState::Transfer;
            });
        }
        Some(error)
    }

    fn find_house_buyer(&self, name: &str) -> Option<queries::HouseCandidate> {
        let online = self.logged_characters.get(&name.to_lowercase());
        if let Some((player, creature)) = online.and_then(|id| self.players.get(id).zip(self.creatures.get(id))) {
            return Some(queries::HouseCandidate {
                id: player.id,
                name: creature.name.clone(),
                account_id: player.account_id,
                vocation: u32::from(player.vocation as u16),
                premium_ends: player.premium_ends,
                last_login: 0,
            });
        }
        let (pool, handle) = Self::db_context()?;
        let id = handle.block_on(queries::find_bank_account(pool, name));
        let id = id.inspect_err(|error| tracing::error!("New owner {name}: {error}")).ok()??;
        let found = handle.block_on(queries::load_house_candidate(pool, id));
        found.inspect_err(|error| tracing::error!("New owner {name}: {error}")).ok()?
    }

    /// Back to a rented house, and to its owner; who accepted gets paid back.
    fn undo_house_transfer(&mut self, house_id: u32) {
        let Some(house) = self.house_system.get_house(house_id) else { return };
        if house.transfer_accepted {
            let (bidder, paid) = (house.bidder, cost(house, house.internal_bid));
            self.credit_bank(bidder, paid);
        }
        self.change_house(house_id, |house| {
            house.clear_auction();
            house.state = HouseState::Rented;
        });
    }

    fn cancel_house_transfer(&mut self, player_id: CreatureId, client_id: u32) -> u8 {
        match self.own_house(player_id, client_id, HouseState::Transfer) {
            Err(error) => error,
            Ok(house_id) => {
                self.undo_house_transfer(house_id);
                transfer_result::SUCCESS
            }
        }
    }

    fn reject_house_transfer(&mut self, player_id: CreatureId, client_id: u32) -> u8 {
        let guid = self.players.get(&player_id).map(|player| player.id);
        let house = self.house_system.get_house_by_client_id(client_id);
        let house = house.filter(|house| Some(house.bidder) == guid && house.state == HouseState::Transfer);
        let Some(house_id) = house.map(|house| house.id) else { return transfer_result::NOT_OWNER };
        self.undo_house_transfer(house_id);
        transfer_result::SUCCESS
    }

    fn accept_house_transfer(&mut self, player_id: CreatureId, client_id: u32) -> u8 {
        let house = self.house_system.get_house_by_client_id(client_id);
        let house = house.filter(|house| house.state == HouseState::Transfer);
        let Some((house, player)) = house.zip(self.players.get_mut(&player_id)) else {
            return accept_result::INTERNAL;
        };
        let error = accept_error(player, house);
        if error != accept_result::SUCCESS {
            return error;
        }
        // A free transfer is refused here, as in the C++.
        if house.internal_bid == 0 {
            return accept_result::FROZEN;
        }
        player.balance = player.balance.saturating_sub(cost(house, house.internal_bid));
        let house_id = house.id;
        self.send_bank_balance(player_id);
        self.change_house(house_id, |house| house.transfer_accepted = true);
        accept_result::SUCCESS
    }
}

/// C++ `Player::canAcceptTransferHouse`.
fn accept_error(player: &Player, house: &House) -> u8 {
    if player.id != house.bidder {
        accept_result::NOT_NEW_OWNER
    } else if !player.is_premium() {
        accept_result::PREMIUM
    } else if player.vocation as u16 == 0 {
        accept_result::ROOKGAARD
    } else if player.balance < cost(house, house.internal_bid) {
        accept_result::FROZEN
    } else if house.transfer_accepted {
        accept_result::ALREADY_ACCEPTED
    } else {
        accept_result::SUCCESS
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::Creature;
    use crate::enums::creature::CreatureType;
    use crate::game::game::WorldToPlayerMessage;
    use tokio::sync::mpsc::UnboundedReceiver;

    const ANN: CreatureId = 1;
    const BOB: CreatureId = 2;
    const CLIENT_ID: u32 = 40_001;

    fn house() -> House {
        House { id: 1, client_id: CLIENT_ID, town_id: 1, rent: 100, new_owner: -1, ..House::default() }
    }

    fn world() -> (GameWorld, UnboundedReceiver<WorldToPlayerMessage>) {
        let mut world = GameWorld::new(tokio::sync::mpsc::unbounded_channel().1);
        let (sender, receiver) = tokio::sync::mpsc::unbounded_channel();
        for (id, name) in [(ANN, "Ann"), (BOB, "Bob")] {
            world.add_creature(Creature::new(id, name.into(), CreatureType::Player));
            let mut player = Player::new(id, id);
            (player.id, player.balance, player.premium_ends) = (id, 10_000, i64::MAX);
            player.vocation = crate::enums::creature::VocationType::Sorcerer;
            world.players.insert(id, player);
            world.guid_to_cid.insert(id, id);
            world.logged_characters.insert(name.to_lowercase(), id);
        }
        world.player_senders.insert(ANN, sender);
        world.house_system.insert_house(house());
        let town = crate::game::house_system::Town { id: 1, name: "Thais".into(), ..Default::default() };
        world.house_system.towns.insert(1, town);
        (world, receiver)
    }

    /// Result byte of each 0xC3 sent.
    fn results(receiver: &mut UnboundedReceiver<WorldToPlayerMessage>) -> Vec<u8> {
        let mut found = Vec::new();
        while let Ok(message) = receiver.try_recv() {
            if let WorldToPlayerMessage::RawMessage { data } = message {
                if data[0] == 0xC3 {
                    found.extend(data.last());
                }
            }
        }
        found
    }

    fn the_house(world: &GameWorld) -> &House {
        world.house_system.get_house(1).unwrap()
    }

    fn balances(world: &GameWorld) -> [u64; 2] {
        [ANN, BOB].map(|id| world.players[&id].balance)
    }

    fn bid(amount: u64) -> HouseRequest {
        HouseRequest::Bid { house: CLIENT_ID, amount }
    }

    #[test]
    fn bids_against_the_holder() {
        let empty = house();
        assert_eq!(resolve_bid(&empty, 500, 600), Some(Bid::Winning { highest: 0 }));
        assert_eq!(resolve_bid(&empty, 500, 599), None, "the rent is needed too");
        assert_eq!(resolve_bid(&empty, 0, 600), None);
        assert_eq!(resolve_bid(&empty, u64::MAX, u64::MAX - 1), None);
        let held = House { bidder: 9, bidder_name: "Zed".into(), internal_bid: 500, highest_bid: 200, ..house() };
        assert_eq!(resolve_bid(&held, 501, 9_999), Some(Bid::Winning { highest: 501 }));
        assert_eq!(resolve_bid(&held, 500, 9_999), Some(Bid::RaisesPrice));
        assert_eq!(resolve_bid(&held, 200, 9_999), None, "does not beat the price");
        assert_eq!(resolve_bid(&held, 300, 399), None, "must be able to pay it");
    }

    #[test]
    fn auctions_close_at_a_server_save() {
        let now = 10 * 86400 + 5000;
        assert_eq!(bid_end_date(now, 7, "06:00:00"), 17 * 86400 + 6 * 3600);
        assert_eq!(bid_end_date(now, 1, "09:30"), 11 * 86400 + 9 * 3600 + 30 * 60);
    }

    #[test]
    fn who_is_outbid_gets_the_money_back() {
        let (mut world, mut receiver) = world();
        world.handle_house_request(ANN, bid(500));
        assert_eq!(balances(&world), [9_400, 10_000]);
        world.handle_house_request(BOB, bid(300));
        assert_eq!((the_house(&world).highest_bid, the_house(&world).bidder), (300, ANN));
        world.handle_house_request(BOB, bid(800));
        assert_eq!(balances(&world), [10_000, 9_100]);
        let house = the_house(&world);
        assert_eq!((house.highest_bid, house.internal_bid, house.bidder_name.as_str()), (501, 800, "Bob"));
        world.handle_house_request(BOB, bid(900));
        assert_eq!(the_house(&world).internal_bid, 800, "one house at a time");
        assert_eq!(results(&mut receiver), [bid_result::SUCCESS]);
    }

    #[test]
    fn rented_houses_are_not_auctioned() {
        let (mut world, mut receiver) = world();
        world.house_system.get_house_mut(1).unwrap().state = HouseState::Rented;
        world.handle_house_request(ANN, bid(500));
        assert_eq!(results(&mut receiver), [bid_result::INTERNAL]);
        assert_eq!(balances(&world), [10_000, 10_000]);
    }

    fn offer(price: u64) -> HouseRequest {
        HouseRequest::Transfer { house: CLIENT_ID, date: 5000, new_owner: "bob".into(), price }
    }

    fn rented_by_ann(world: &mut GameWorld) {
        let house = world.house_system.get_house_mut(1).unwrap();
        (house.owner_guid, house.owner_account, house.state) = (ANN, ANN, HouseState::Rented);
    }

    #[test]
    fn a_transfer_is_paid_when_accepted_and_undone_when_cancelled() {
        let (mut world, mut receiver) = world();
        world.handle_house_request(ANN, offer(700));
        rented_by_ann(&mut world);
        world.handle_house_request(BOB, offer(700));
        assert_eq!(the_house(&world).state, HouseState::Rented, "only the owner");
        world.handle_house_request(ANN, offer(700));
        assert_eq!((the_house(&world).state, the_house(&world).bidder), (HouseState::Transfer, BOB));
        world.handle_house_request(BOB, HouseRequest::AcceptTransfer { house: CLIENT_ID });
        world.handle_house_request(BOB, HouseRequest::AcceptTransfer { house: CLIENT_ID });
        assert_eq!(balances(&world), [10_000, 9_200], "charged once");
        world.handle_house_request(ANN, HouseRequest::CancelTransfer { house: CLIENT_ID });
        assert_eq!(balances(&world), [10_000, 10_000]);
        assert_eq!((the_house(&world).state, the_house(&world).bidder), (HouseState::Rented, 0));
        assert_eq!(results(&mut receiver), [transfer_result::INTERNAL, 0, 0]);
    }

    #[test]
    fn moving_out_can_be_cancelled() {
        let (mut world, mut receiver) = world();
        rented_by_ann(&mut world);
        world.handle_house_request(ANN, HouseRequest::MoveOut { house: CLIENT_ID, date: u32::MAX });
        assert_eq!((the_house(&world).state, the_house(&world).bid_end_date), (HouseState::MoveOut, LAST_DATE));
        world.handle_house_request(ANN, HouseRequest::CancelMoveOut { house: CLIENT_ID });
        assert_eq!((the_house(&world).state, the_house(&world).bid_end_date), (HouseState::Rented, 0));
        world.handle_house_request(ANN, HouseRequest::CancelMoveOut { house: CLIENT_ID });
        assert_eq!(results(&mut receiver), [0, 0, transfer_result::INTERNAL]);
    }

    #[test]
    fn requests_of_the_client() {
        let data = [&7u32.to_le_bytes()[..], &300u64.to_le_bytes()[..]].concat();
        assert_eq!(HouseRequest::parse(1, &data), Some(HouseRequest::Bid { house: 7, amount: 300 }));
        assert_eq!(HouseRequest::parse(1, &data[..6]), None);
        assert_eq!(HouseRequest::parse(9, &data), None);
        assert_eq!(HouseRequest::parse(0, &[1, 0, b'A']), Some(HouseRequest::List { town: "A".into() }));
    }

    #[test]
    fn list_layout() {
        let auction = House {
            bidder_name: "Ann".into(),
            bid_end_date: 9,
            highest_bid: 1,
            internal_bid: 2,
            ..house()
        };
        let notice =
            House { state: HouseState::MoveOut, owner_guid: 5, owner_name: "Zed".into(), paid_until: 3, ..house() };
        let houses = BTreeMap::from([(1, &auction), (2, &notice)]);
        let mut msg = OutputMessage::new();
        write_house_list(&mut msg, &houses, &Viewer { guid: ANN, name: "Ann" }, |_| 17, |_| 0);
        let expected = [
            &[0xC7, 2, 0, 1, 0, 0, 0, 1, 0, 3, 0, b'A', b'n', b'n', 1, 17, 9, 0, 0, 0][..],
            &[1, 0, 0, 0, 0, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0],
            &[2, 0, 0, 0, 1, 4, 3, 0, b'Z', b'e', b'd', 3, 0, 0, 0, 0, 0, 0, 0, 0],
        ]
        .concat();
        assert_eq!(msg.as_bytes(), expected);
    }
}
