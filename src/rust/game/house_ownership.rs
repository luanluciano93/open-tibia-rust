//! Who owns each house: handing it over, the rent and the row in the database.
//!
//! C++ side: `House::setOwner`, `House::transferToDepot`, `Houses::payHouses`
//! and `IOMapSerialize::loadHouseInfo`.

use crate::creatures::player::carry_add::decoration_kit;
use crate::database::queries;
use crate::enums::item::ItemAttribute;
use crate::enums::network::Resource;
use crate::game::game::{GameWorld, WorldToPlayerMessage};
use crate::game::house_system::{House, HouseOwner, HouseState, RentPeriod};
use crate::items::item::Item;
use crate::items::item_type::get_item_type;
use crate::network::output::OutputMessage;
use crate::server::protocol::protocolgame::send;
use crate::utils::definitions::{CreatureId, Position};
use crate::world::map::Map;
use crate::world::tile::Tile;

const ITEM_LETTER_STAMPED: u16 = 3506;
const EFFECT_POFF: u16 = 3;
const EFFECT_TELEPORT: u16 = 11;
/// Unpaid rents before the house is lost.
const MAX_RENT_WARNINGS: i32 = 7;
const SECONDS_PER_DAY: i64 = 24 * 60 * 60;

/// What becomes of a house whose auction, transfer or notice ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settlement {
    pub new_owner: u32,
    /// Character and gold given back to it.
    pub credit: Option<(u32, u64)>,
}

/// Outcome that is due for this house, if any. Ownership scheduled for the
/// next start only counts when `starting`.
pub fn due_settlement(house: &House, now: u32, starting: bool) -> Option<Settlement> {
    if starting && house.new_owner >= 0 {
        return Some(Settlement { new_owner: house.new_owner as u32, credit: None });
    }
    if now <= house.bid_end_date {
        return None;
    }
    match house.state {
        HouseState::Available if house.bidder > 0 => {
            // Who wins pays the price it reached, not all that was offered.
            let excess = house.internal_bid.saturating_sub(house.highest_bid);
            Some(Settlement { new_owner: house.bidder, credit: (excess > 0).then_some((house.bidder, excess)) })
        }
        HouseState::Transfer if house.bidder > 0 => Some(if house.transfer_accepted {
            Settlement { new_owner: house.bidder, credit: Some((house.owner_guid, house.internal_bid)) }
        } else {
            Settlement { new_owner: house.owner_guid, credit: None }
        }),
        HouseState::MoveOut => Some(Settlement { new_owner: 0, credit: None }),
        _ => None,
    }
}

/// Rent of an offline owner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Rent {
    Nothing,
    Charge(u64),
    LoseHouse,
}

fn rent_due(house: &House, now: i64, last_login: i64, keeps_house: bool, days_to_lose: i64) -> Rent {
    if days_to_lose > 0 && !keeps_house && (now - last_login) / SECONDS_PER_DAY >= days_to_lose {
        return Rent::LoseHouse;
    }
    if house.rent == 0 || i64::from(house.paid_until) > now {
        return Rent::Nothing;
    }
    Rent::Charge(u64::from(house.rent))
}

fn rent_warning(house: &House, period: RentPeriod) -> String {
    let period = match period {
        RentPeriod::Never => "",
        RentPeriod::Daily => "daily",
        RentPeriod::Weekly => "weekly",
        RentPeriod::Monthly => "monthly",
        RentPeriod::Yearly => "annual",
    };
    format!(
        "Warning! \nThe {period} rent of {} gold for your house \"{}\" is payable. \
         Have it within {} days or you will lose this house.",
        house.rent,
        house.name,
        MAX_RENT_WARNINGS - house.warnings,
    )
}

/// What leaves a tile when the house changes hands.
struct Eviction {
    position: Position,
    /// What stays there.
    kept: Vec<Item>,
    items: Vec<Item>,
}

/// What a new owner would find gone from a tile, and what stays.
fn tile_eviction(map: &Map, position: Position, tile: &Tile) -> Eviction {
    let mut eviction = Eviction { position, kept: Vec::new(), items: Vec::new() };
    for entry in &tile.items {
        let mut item = map.full_item(&position, entry);
        let Some(it) = get_item_type(item.type_id) else {
            eviction.kept.push(item);
            continue;
        };
        let movable = it.flags.pickupable && !it.is_wrapable();
        if !movable {
            if let Some(container) = item.container.as_mut() {
                eviction.items.append(&mut container.items);
            }
        }
        if it.is_wrapable() {
            eviction.items.push(decoration_kit(it));
        } else if movable {
            eviction.items.push(item);
        } else {
            eviction.kept.push(item);
        }
    }
    eviction
}

impl GameWorld {
    /// Name and account of a character, in the game or not.
    pub(crate) fn find_house_owner(&self, guid: u32) -> Option<HouseOwner> {
        if let Some(id) = self.guid_to_cid.get(&guid) {
            if let Some((player, creature)) = self.players.get(id).zip(self.creatures.get(id)) {
                return Some(HouseOwner { guid, name: creature.name.clone(), account: player.account_id });
            }
        }
        let (pool, handle) = Self::db_context()?;
        let found = handle.block_on(queries::load_house_candidate(pool, guid));
        let found = found.inspect_err(|error| tracing::error!("Owner {guid} of a house: {error}")).ok()??;
        Some(HouseOwner { guid, name: found.name, account: found.account_id })
    }

    /// Money in the bank of a character, wherever it is.
    pub(crate) fn credit_bank(&mut self, guid: u32, amount: u64) {
        let online = self.guid_to_cid.get(&guid).copied();
        if let Some((id, player)) = online.and_then(|id| Some((id, self.players.get_mut(&id)?))) {
            player.balance = player.balance.saturating_add(amount);
            self.send_bank_balance(id);
        } else if let Some((pool, handle)) = Self::db_context() {
            if let Err(error) = handle.block_on(queries::increase_bank_balance(pool, guid, amount)) {
                tracing::error!("{amount} gold to the bank of player {guid}: {error}");
            }
        }
    }

    pub(crate) fn send_bank_balance(&self, player_id: CreatureId) {
        let Some(player) = self.players.get(&player_id) else { return };
        let mut msg = OutputMessage::new();
        send::send_resource_balance(&mut msg, Resource::Bank as u8, player.balance);
        self.send_raw(player_id, &msg);
    }

    /// C++ `House::setOwner`: the items go to the inbox of the previous owner.
    pub(crate) fn set_house_owner(&mut self, house_id: u32, guid: u32) -> bool {
        let Some(house) = self.house_system.get_house(house_id) else { return false };
        let previous = house.owner_guid;
        if previous == guid {
            return true;
        }
        let owner = if guid == 0 { None } else { self.find_house_owner(guid) };
        if guid != 0 && owner.is_none() {
            tracing::warn!("Cannot assign house {house_id} to missing player {guid}");
            return false;
        }
        crate::game::beds::wake_house(self, house_id);
        if previous != 0 && !self.evict_house(house_id, previous) {
            tracing::warn!("Failed to transfer the items of house {house_id} to player {previous}");
            return false;
        }
        self.house_system.change_owner(house_id, owner, crate::game::house_system::unix_now());
        if let Some((pool, handle)) = Self::db_context() {
            if let Err(error) = handle.block_on(queries::delete_house_lists(pool, house_id)) {
                tracing::error!("Access lists of house {house_id}: {error}");
            }
        }
        self.save_house(house_id);
        true
    }

    /// C++ `House::setNewOwnerGuid`: at once or at the next start, as
    /// `togglehouseTransferOnRestart` says.
    pub(crate) fn schedule_house_owner(&mut self, house_id: u32, guid: u32) -> bool {
        if !crate::config::get_boolean("togglehouseTransferOnRestart") {
            return self.set_house_owner(house_id, guid);
        }
        let Some(house) = self.house_system.get_house_mut(house_id) else { return false };
        if house.new_owner >= 0 {
            let owner = house.owner_guid;
            if let Some(id) = self.guid_to_cid.get(&owner) {
                self.send_text_message(
                    *id,
                    crate::game::npc_shop::MESSAGE_EVENT_ADVANCE,
                    "You cannot leave this house. Ownership is already scheduled to be transferred \
                     upon the next server restart.",
                );
            }
            return false;
        }
        house.new_owner = guid as i32;
        self.save_house(house_id);
        true
    }

    /// Written at once: a bid holds money that already left the bank.
    pub(crate) fn save_house(&self, house_id: u32) {
        let Some(house) = self.house_system.get_house(house_id) else { return };
        if let Some((pool, handle)) = Self::db_context() {
            if let Err(error) = handle.block_on(queries::save_houses(pool, &[house])) {
                tracing::error!("Failed to save house {house_id}: {error}");
            }
        }
    }

    fn evict_house(&mut self, house_id: u32, previous: u32) -> bool {
        if self.house_system.get_house(house_id).is_none_or(|house| house.town_id == 0) {
            return false;
        }
        let evictions = self.house_evictions(house_id);
        let items: Vec<Item> = evictions.iter().flat_map(|eviction| eviction.items.iter().cloned()).collect();
        if !items.is_empty() && !self.send_to_inbox(previous, items) {
            return false;
        }
        for eviction in &evictions {
            self.clear_house_tile(eviction);
        }
        let inside = self.players_in_house(house_id);
        for player_id in inside {
            self.kick_from_house(house_id, None, player_id);
        }
        true
    }

    /// `false` when they could not be delivered. A character that no longer
    /// exists receives nothing and does not hold the house either.
    pub(crate) fn send_to_inbox(&mut self, guid: u32, items: Vec<Item>) -> bool {
        let online = self.guid_to_cid.get(&guid).copied();
        if let Some(player) = online.and_then(|id| self.players.get_mut(&id)) {
            player.depot_inbox.items.extend(items);
            return true;
        }
        let Some((pool, handle)) = Self::db_context() else { return false };
        let rows = crate::server::protocol::game_loop::build_item_rows(guid, &items);
        handle.block_on(async {
            match queries::load_house_candidate(pool, guid).await {
                Ok(None) => {
                    tracing::warn!("Player {guid} no longer exists, deleting {} house items", items.len());
                    true
                }
                Ok(Some(_)) => queries::append_inbox_items(pool, guid, &rows)
                    .await
                    .inspect_err(|error| tracing::error!("Inbox of player {guid}: {error}"))
                    .is_ok(),
                Err(error) => {
                    tracing::error!("Inbox of player {guid}: {error}");
                    false
                }
            }
        })
    }

    fn house_evictions(&self, house_id: u32) -> Vec<Eviction> {
        let positions = self.house_positions(house_id);
        let map = self.map.read();
        let mut evictions = Vec::new();
        for position in positions {
            let Some(tile) = map.get_tile(&position) else { continue };
            let eviction = tile_eviction(&map, position, tile);
            if !eviction.items.is_empty() {
                evictions.push(eviction);
            }
        }
        evictions
    }

    /// C++ `House::transferToDepot(player, tile)`: the inbox of the owner takes
    /// what is on the tile, or the one of the player each item belongs to. What
    /// has nowhere to go stays, and the answer is false.
    pub(crate) fn sweep_house_tile(&mut self, house_id: u32, owner: u32, position: Position) -> bool {
        if self.house_system.get_house(house_id).is_none_or(|house| house.town_id == 0) {
            return false;
        }
        let eviction = {
            let map = self.map.read();
            map.get_tile(&position).map(|tile| tile_eviction(&map, position, tile))
        };
        let Some(mut eviction) = eviction else { return false };
        let mut by_owner: std::collections::BTreeMap<u32, Vec<Item>> = Default::default();
        for item in eviction.items.drain(..) {
            let target = if item.has_owner() { item.get_owner_id() } else { owner };
            by_owner.entry(target).or_default().push(item);
        }
        let mut all_sent = true;
        for (target, items) in by_owner {
            if !self.send_to_inbox(target, items.clone()) {
                all_sent = false;
                eviction.kept.extend(items);
            }
        }
        self.clear_house_tile(&eviction);
        all_sent
    }

    fn clear_house_tile(&mut self, eviction: &Eviction) {
        let position = eviction.position;
        let snapshot = {
            let mut map = self.map.write();
            map.set_ground(&position, &eviction.kept);
            let Some(tile) = map.get_tile(&position) else { return };
            tile.clone()
        };
        self.decay_system.resync_position(position, &eviction.kept);
        crate::game::ground_containers::refresh_windows(self, position);
        self.broadcast_in_range(&position, 9, 7, WorldToPlayerMessage::TileUpdate { position, tile: Some(snapshot) });
    }

    pub(crate) fn house_positions(&self, house_id: u32) -> Vec<Position> {
        let map = self.map.read();
        let positions = map.house_tile_positions().iter().map(|&(x, y, z)| Position::new(x, y, z));
        positions.filter(|at| map.get_tile(at).is_some_and(|tile| tile.house_id == Some(house_id))).collect()
    }

    /// Something that a new owner would send to the inbox of the old one.
    pub(crate) fn house_has_items(&self, house_id: u32) -> bool {
        let positions = self.house_positions(house_id);
        let map = self.map.read();
        positions.iter().filter_map(|at| map.get_tile(at)).any(|tile| {
            let mut types = tile.items.iter().filter_map(|item| get_item_type(item.type_id));
            types.any(|it| it.is_wrapable() || it.flags.pickupable)
        })
    }

    fn house_at(&self, position: &Position) -> Option<u32> {
        self.map.read().get_tile(position)?.house_id
    }

    fn players_in_house(&self, house_id: u32) -> Vec<CreatureId> {
        let inside = |id: &CreatureId| {
            self.creatures.get(id).is_some_and(|c| self.house_at(&c.position) == Some(house_id))
        };
        self.players.keys().copied().filter(inside).collect()
    }

    /// C++ `House::kickPlayer`. Without a player it is the house itself.
    pub(crate) fn kick_from_house(&mut self, house_id: u32, by: Option<CreatureId>, target: CreatureId) -> bool {
        let Some(house) = self.house_system.get_house(house_id) else { return false };
        let Some((player, creature)) = self.players.get(&target).zip(self.creatures.get(&target)) else {
            return false;
        };
        let from = creature.position;
        if self.house_at(&from) != Some(house_id) || player.can_edit_houses() {
            return false;
        }
        if let Some(kicker) = by {
            let level = |id: CreatureId| {
                self.players.get(&id).map(|player| house.level_of(player))
            };
            if level(kicker) < level(target) {
                return false;
            }
        }
        let entry = house.entry_pos;
        self.teleport_player(target, entry);
        for (position, effect_id) in [(from, EFFECT_POFF), (entry, EFFECT_TELEPORT)] {
            self.broadcast_in_range(&position, 9, 7, WorldToPlayerMessage::MagicEffect { position, effect_id });
        }
        true
    }

    /// Finish the auctions, transfers and notices that ended. Returns how many.
    pub fn settle_houses(&mut self, now: u32, starting: bool) -> usize {
        let due: Vec<(u32, Settlement)> = self
            .house_system
            .iter_houses()
            .filter_map(|house| Some((house.id, due_settlement(house, now, starting)?)))
            .collect();
        for &(house_id, settlement) in &due {
            if let Some((guid, amount)) = settlement.credit {
                self.credit_bank(guid, amount);
            }
            let handed_over = self.set_house_owner(house_id, settlement.new_owner);
            if let Some(house) = self.house_system.get_house_mut(house_id) {
                house.clear_auction();
                house.new_owner = -1;
                house.state = if house.owner_guid == 0 { HouseState::Available } else { HouseState::Rented };
            }
            self.save_house(house_id);
            tracing::info!("House {house_id} settled: owner {} (changed: {handed_over})", settlement.new_owner);
        }
        due.len()
    }

    /// C++ `Houses::payHouses`, before anyone enters the game.
    pub fn pay_houses(&mut self) {
        let period = RentPeriod::configured();
        let Some((pool, handle)) = Self::db_context().filter(|_| period != RentPeriod::Never) else { return };
        let now = i64::from(crate::game::house_system::unix_now());
        let vip_keeps = crate::config::get_boolean("vipKeepHouse") && crate::config::get_boolean("vipSystemEnabled");
        let days_to_lose = crate::config::get_integer("houseLoseAfterInactivity");
        for (house_id, guid) in self.house_system.owned_houses() {
            let owner = match handle.block_on(queries::load_house_candidate(pool, guid)) {
                Ok(owner) => owner,
                Err(error) => {
                    tracing::error!("Rent of house {house_id}: {error}");
                    continue;
                }
            };
            let Some(house) = self.house_system.get_house(house_id) else { continue };
            if self.house_system.get_town(house.town_id).is_none() {
                continue;
            }
            let Some(owner) = owner else {
                self.set_house_owner(house_id, 0);
                continue;
            };
            let keeps_house = vip_keeps && owner.premium_ends > now;
            let amount = match rent_due(house, now, owner.last_login, keeps_house, days_to_lose) {
                Rent::Nothing => continue,
                Rent::LoseHouse => {
                    tracing::info!("House {house_id} lost: player {guid} has been away for too long");
                    self.set_house_owner(house_id, 0);
                    continue;
                }
                Rent::Charge(amount) => amount,
            };
            let paid = handle.block_on(queries::debit_bank_balance(pool, guid, amount)).unwrap_or_else(|error| {
                tracing::error!("Rent of house {house_id}: {error}");
                false
            });
            if paid {
                if let Some(house) = self.house_system.get_house_mut(house_id) {
                    house.paid_until = (now as u32).saturating_add(period.seconds());
                }
            } else if house.warnings < MAX_RENT_WARNINGS {
                let mut letter = Item::from_type_with_id(0, ITEM_LETTER_STAMPED, 1);
                letter.set_attribute_string(ItemAttribute::Text, rent_warning(house, period));
                self.send_to_inbox(guid, vec![letter]);
                if let Some(house) = self.house_system.get_house_mut(house_id) {
                    house.warnings += 1;
                }
            } else {
                self.set_house_owner(house_id, 0);
                continue;
            }
            self.save_house(house_id);
        }
    }

    /// What the houses need when the server starts, after the map and its
    /// items are loaded.
    pub fn start_houses(&mut self) {
        crate::game::beds::find_sleepers(self);
        if let Some((pool, handle)) = Self::db_context() {
            let mut houses: Vec<&House> = self.house_system.iter_houses().collect();
            houses.sort_unstable_by_key(|house| house.id);
            if let Err(error) = handle.block_on(queries::save_houses(pool, &houses)) {
                tracing::error!("Failed to save the houses: {error}");
            }
        }
        let owned = self.house_system.owned_houses().len();
        let settled = self.settle_houses(crate::game::house_system::unix_now(), true);
        self.pay_houses();
        // The items that changed hands must not come back with the map.
        if settled > 0 || self.house_system.owned_houses().len() != owned {
            crate::game::tick::persist_house_tile_store(self, "house transfer");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::player::Player;
    use crate::creatures::Creature;
    use crate::enums::creature::CreatureType;
    use crate::items::item_type::{use_item_types, ItemType};
    use crate::world::tile::Tile;

    fn house() -> House {
        House { id: 1, name: "Shop 1".into(), town_id: 1, rent: 500, new_owner: -1, ..House::default() }
    }

    #[test]
    fn the_winner_pays_the_price_reached() {
        let auction = House { bidder: 7, internal_bid: 900, highest_bid: 401, bid_end_date: 100, ..house() };
        assert_eq!(due_settlement(&auction, 100, true), None);
        let won = Settlement { new_owner: 7, credit: Some((7, 499)) };
        assert_eq!(due_settlement(&auction, 101, false), Some(won));
        assert_eq!(due_settlement(&house(), 101, false), None, "no bids");
    }

    #[test]
    fn a_transfer_needs_the_new_owner_to_accept() {
        let mut transfer = House {
            owner_guid: 3,
            bidder: 7,
            internal_bid: 900,
            state: HouseState::Transfer,
            transfer_accepted: true,
            ..house()
        };
        let sold = Settlement { new_owner: 7, credit: Some((3, 900)) };
        assert_eq!(due_settlement(&transfer, 1, false), Some(sold));
        transfer.transfer_accepted = false;
        assert_eq!(due_settlement(&transfer, 1, false), Some(Settlement { new_owner: 3, credit: None }));
    }

    #[test]
    fn a_scheduled_owner_waits_for_the_start() {
        let left = House { owner_guid: 3, state: HouseState::Rented, new_owner: 0, ..house() };
        assert_eq!(due_settlement(&left, 1, false), None);
        assert_eq!(due_settlement(&left, 1, true), Some(Settlement { new_owner: 0, credit: None }));
        let notice = House { state: HouseState::MoveOut, new_owner: -1, ..left };
        assert_eq!(due_settlement(&notice, 1, false), Some(Settlement { new_owner: 0, credit: None }));
    }

    #[test]
    fn rent_is_due_after_the_paid_period() {
        let now = 100 * SECONDS_PER_DAY;
        let mut house = house();
        house.paid_until = now as u32;
        assert_eq!(rent_due(&house, now, now, false, 0), Rent::Charge(500));
        house.paid_until += 1;
        assert_eq!(rent_due(&house, now, now, false, 0), Rent::Nothing);
        let away = now - 30 * SECONDS_PER_DAY;
        assert_eq!(rent_due(&house, now, away, false, 30), Rent::LoseHouse);
        assert_eq!(rent_due(&house, now, away, true, 30), Rent::Nothing, "premium keeps it");
        assert_eq!(rent_due(&house, now, away + 1, false, 30), Rent::Nothing);
    }

    const OWNER: CreatureId = 1;
    const GUEST: CreatureId = 2;

    fn world() -> GameWorld {
        let item_type = |id, pickupable, container| {
            let mut it = ItemType { id, name: format!("item {id}"), max_items: 20, ..ItemType::default() };
            (it.flags.pickupable, it.flags.container) = (pickupable, container);
            it
        };
        use_item_types([item_type(50, true, false), item_type(51, false, true), item_type(52, false, false)]);
        let mut world = GameWorld::new(tokio::sync::mpsc::unbounded_channel().1);
        let inside = Position::new(100, 100, 7);
        for (id, name) in [(OWNER, "Owner"), (GUEST, "Guest")] {
            let mut creature = Creature::new(id, name.into(), CreatureType::Player);
            creature.position = inside;
            world.add_creature(creature);
            let mut player = Player::new(id, id);
            player.id = id;
            world.players.insert(id, player);
            world.guid_to_cid.insert(id, id);
        }
        let mut tile = Tile::new(inside);
        tile.house_id = Some(1);
        let mut chest = Item::new(0, 51);
        chest.ensure_container().unwrap().items = vec![Item::new(0, 50)];
        {
            let mut map = world.map.write();
            map.set_tile(tile);
            map.set_ground(&inside, &[Item::new(0, 50), Item::new(0, 52), chest]);
        }
        let entry_pos = Position::new(105, 100, 7);
        world.house_system.insert_house(House { owner_guid: OWNER, entry_pos, ..house() });
        world
    }

    #[test]
    fn a_new_owner_gets_an_empty_house() {
        let mut world = world();
        assert!(world.set_house_owner(1, GUEST));
        let house = world.house_system.get_house(1).unwrap();
        assert_eq!((house.owner_guid, house.owner_name.as_str(), house.owner_account), (GUEST, "Guest", GUEST));
        assert_eq!(house.state, HouseState::Rented);
        let received: Vec<u16> = world.players[&OWNER].depot_inbox.items.iter().map(|item| item.type_id).collect();
        assert_eq!(received, [50, 50]);
        let inside = Position::new(100, 100, 7);
        {
            let map = world.map.read();
            let entries = &map.get_tile(&inside).unwrap().items;
            let left: Vec<Item> = entries.iter().map(|entry| map.full_item(&inside, entry)).collect();
            assert_eq!([left[0].type_id, left[1].type_id], [52, 51]);
            assert!(left[1].container.as_ref().unwrap().items.is_empty());
        }
        assert_eq!(world.creatures[&GUEST].position, Position::new(105, 100, 7));
    }

    #[test]
    fn a_missing_player_does_not_get_a_house() {
        let mut world = world();
        assert!(!world.set_house_owner(1, 99));
        assert_eq!(world.house_system.get_house(1).unwrap().owner_guid, OWNER);
        assert_eq!(world.map.read().get_tile(&Position::new(100, 100, 7)).unwrap().items.len(), 3);
    }

    #[test]
    fn a_guest_does_not_kick_the_owner() {
        let mut world = world();
        assert!(!world.kick_from_house(1, Some(GUEST), OWNER));
        assert!(world.kick_from_house(1, Some(OWNER), GUEST));
        assert!(!world.kick_from_house(1, Some(OWNER), GUEST), "already outside");
    }

    #[test]
    fn a_finished_auction_hands_the_house_over() {
        let mut world = world();
        let house = world.house_system.get_house_mut(1).unwrap();
        (house.owner_guid, house.bidder, house.bidder_name) = (0, GUEST, "Guest".into());
        (house.internal_bid, house.highest_bid, house.bid_end_date) = (900, 400, 50);
        assert_eq!(world.settle_houses(50, false), 0);
        assert_eq!(world.settle_houses(51, false), 1);
        let house = world.house_system.get_house(1).unwrap();
        assert_eq!((house.owner_guid, house.bidder, house.internal_bid), (GUEST, 0, 0));
        assert_eq!(world.players[&GUEST].balance, 500);
    }
}
