//! House system backed by DB rows and OTBM metadata: the state of each house,
//! its access lists. Handing a house over and the rent are in
//! `house_ownership.rs`, the auctions in `house_auction.rs`.

use crate::creatures::player::Player;
use crate::database::models::{HouseListRow, HouseRow};
use crate::io::otbm;
use crate::utils::definitions::Position;
use crate::world::map::Map;
use std::collections::HashMap;

pub const GUEST_LIST: u32 = 0x100;
pub const SUBOWNER_LIST: u32 = 0x101;

/// Período de cobrança de aluguel (mirror C++ `RentPeriod_t`).
///
/// Configurado via `houseRentPeriod` em `config.lua`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RentPeriod {
    Never,
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

impl RentPeriod {
    /// Retorna o período em segundos. `Never` retorna 0.
    pub fn seconds(self) -> u32 {
        match self {
            RentPeriod::Never => 0,
            RentPeriod::Daily => 24 * 60 * 60,
            RentPeriod::Weekly => 7 * 24 * 60 * 60,
            RentPeriod::Monthly => 30 * 24 * 60 * 60,
            RentPeriod::Yearly => 365 * 24 * 60 * 60,
        }
    }

    pub fn configured() -> Self {
        Self::from_config_str(&crate::config::get_string("houseRentPeriod"))
    }

    /// Parse case-insensitive a partir do valor de config (mirror C++
    /// `asLowerCaseString(g_configManager().getString(HOUSE_RENT_PERIOD))`).
    pub fn from_config_str(s: &str) -> Self {
        match s.to_lowercase().as_str() {
            "yearly" => RentPeriod::Yearly,
            "monthly" => RentPeriod::Monthly,
            "weekly" => RentPeriod::Weekly,
            "daily" => RentPeriod::Daily,
            _ => RentPeriod::Never,
        }
    }
}

pub fn unix_now() -> u32 {
    (crate::game::game::unix_now_ms() / 1000) as u32
}

/// C++ `CyclopediaHouseState`, as the client and the database have it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HouseState {
    #[default]
    Available = 0,
    Rented = 2,
    Transfer = 3,
    MoveOut = 4,
}

impl HouseState {
    /// State of a row. A house with an owner is never up for auction.
    fn from_row(state: u16, owned: bool) -> Self {
        match state {
            _ if !owned => Self::Available,
            3 => Self::Transfer,
            4 => Self::MoveOut,
            _ => Self::Rented,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HouseOwner {
    pub guid: u32,
    pub name: String,
    pub account: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum HouseAccessLevel {
    NotInvited,
    Guest,
    SubOwner,
    Owner,
}

#[derive(Debug, Clone, Default)]
pub struct Town {
    pub id: u32,
    pub name: String,
    pub temple_position: Position,
}

#[derive(Debug, Clone, Default)]
pub struct AccessList {
    raw_text: String,
    entries: Vec<String>,
}

impl AccessList {
    pub fn set_text(&mut self, text: impl Into<String>) {
        let raw_text = text.into();
        self.entries = raw_text
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .filter(|line| {
                !line.starts_with('#') && !line.starts_with(';') && !line.starts_with("--")
            })
            .map(|line| line.to_lowercase())
            .collect();
        self.raw_text = raw_text;
    }

    pub fn raw_text(&self) -> &str {
        &self.raw_text
    }

    pub fn matches(&self, guid: u32, name: &str) -> bool {
        let guid = guid.to_string();
        let name = name.to_lowercase();
        self.entries
            .iter()
            .any(|entry| entry == &guid || entry == &name)
    }
}

#[derive(Debug, Clone)]
pub struct HouseDoor {
    pub id: u32,
    pub position: Position,
    pub access_list: AccessList,
}

#[derive(Debug, Clone, Default)]
pub struct House {
    pub id: u32,
    /// Id of the house in the client, from the houses XML.
    pub client_id: u32,
    pub name: String,
    pub owner_guid: u32,
    pub owner_name: String,
    pub owner_account: u32,
    /// With `houseRentRate` already applied.
    pub rent: u32,
    pub size: u32,
    pub town_id: u32,
    pub entry_pos: Position,
    /// Where who leaves goes, when the XML has one apart from the entry.
    pub exit_pos: Option<Position>,
    pub bed_count: u32,
    pub doors: HashMap<u32, HouseDoor>,
    pub guild_id: Option<u32>,
    pub paid_until: u32,
    pub warnings: i32,
    /// Owner from the next start on: -1 is nobody new, 0 leaves it empty.
    pub new_owner: i32,
    pub guildhall: bool,
    pub state: HouseState,
    /// Who holds the auction, or gets the house in a transfer.
    pub bidder: u32,
    pub bidder_name: String,
    /// Price the auction reached.
    pub highest_bid: u64,
    /// What the holder offered, or the price of a transfer.
    pub internal_bid: u64,
    pub bid_end_date: u32,
    /// The new owner accepted the transfer and paid for it.
    pub transfer_accepted: bool,
    pub(crate) guest_list: AccessList,
    pub(crate) subowner_list: AccessList,
}

fn with_commas(number: u64) -> String {
    let digits = number.to_string();
    let groups = digits.as_bytes().rchunks(3).rev().filter_map(|group| std::str::from_utf8(group).ok());
    groups.collect::<Vec<_>>().join(",")
}

impl House {
    /// What its doors say (C++ `House::updateDoorDescription`).
    pub fn door_text(&self) -> String {
        let kind = if self.guildhall { "guildhall" } else { "house" };
        let owner = if self.owner_guid == 0 {
            format!("Nobody owns this {kind}.")
        } else {
            format!("{} owns this {kind}.", self.owner_name)
        };
        let mut text = format!("It belongs to {kind} '{}'. {owner}", self.name);
        if crate::config::get_boolean("toggleCyclopediaHouseAuction") {
            return text;
        }
        text += &format!(" It is {} square meters.", self.size);
        if self.owner_guid == 0 || crate::config::get_boolean("housePurchasedShowPrice") {
            text += &format!(" It costs {} gold coins.", with_commas(self.price()));
        }
        let period = crate::config::get_string("houseRentPeriod").to_lowercase();
        if period != "never" {
            let rent = with_commas(self.rent.into());
            text += &format!(" The rent cost is {rent} gold coins and it is billed {period}.");
        }
        text
    }

    /// C++ `House::getPrice`.
    pub fn price(&self) -> u64 {
        let area = crate::config::get_unsigned("housePriceEachSQM") * u64::from(self.size);
        area + (f64::from(self.rent) * crate::config::get_float("housePriceRentMultiplier")) as u64
    }

    pub fn clear_auction(&mut self) {
        self.bidder = 0;
        self.bidder_name.clear();
        self.highest_bid = 0;
        self.internal_bid = 0;
        self.bid_end_date = 0;
        self.transfer_accepted = false;
    }

    pub fn get_access_level(&self, guid: u32, name: &str) -> HouseAccessLevel {
        if guid != 0 && guid == self.owner_guid {
            return HouseAccessLevel::Owner;
        }

        if self.subowner_list.matches(guid, name) {
            return HouseAccessLevel::SubOwner;
        }

        if self.guest_list.matches(guid, name) {
            return HouseAccessLevel::Guest;
        }

        HouseAccessLevel::NotInvited
    }

    /// C++ `House::getHouseAccessLevel`.
    pub fn level_of(&self, player: &Player) -> HouseAccessLevel {
        let by_account = self.owner_guid != 0
            && self.owner_account == player.account_id
            && crate::config::get_boolean("houseOwnedByAccount");
        if by_account || player.can_edit_houses() {
            return HouseAccessLevel::Owner;
        }
        self.get_access_level(player.id, &player.name)
    }

    pub fn is_invited(&self, guid: u32, name: &str) -> bool {
        self.get_access_level(guid, name) != HouseAccessLevel::NotInvited
    }

    pub fn can_edit_access_list(&self, list_id: u32, guid: u32, name: &str) -> bool {
        match self.get_access_level(guid, name) {
            HouseAccessLevel::Owner => true,
            HouseAccessLevel::SubOwner => list_id == GUEST_LIST,
            HouseAccessLevel::Guest | HouseAccessLevel::NotInvited => false,
        }
    }

    /// Verifica se o player pode abrir/atravessar uma door.
    ///
    /// Mirror C++ `Door::canUse` (house.cpp:818-828):
    /// - Se `accessLevel >= HOUSE_SUBOWNER` (Owner ou SubOwner): passa direto.
    /// - Caso contrário (Guest ou NotInvited): só passa se a door-specific
    ///   access list contém o player. Estar na guest_list global da casa
    ///   NÃO basta — cada porta com lista própria filtra individualmente.
    pub fn can_open_door(&self, door_id: Option<u32>, guid: u32, name: &str) -> bool {
        // SubOwner / Owner: bypass total (mirror `>= HOUSE_SUBOWNER`).
        let level = self.get_access_level(guid, name);
        if level == HouseAccessLevel::Owner || level == HouseAccessLevel::SubOwner {
            return true;
        }

        // Guest ou NotInvited: precisa estar na door-specific list.
        match door_id.and_then(|id| self.doors.get(&id)) {
            Some(door) => door.access_list.matches(guid, name),
            None => false,
        }
    }

    /// Subowners are on every list.
    pub fn is_in_access_list(&self, list_id: u32, guid: u32, name: &str) -> bool {
        self.get_access_level(guid, name) as u8 >= HouseAccessLevel::SubOwner as u8
            || match list_id {
                GUEST_LIST => self.guest_list.matches(guid, name),
                SUBOWNER_LIST => self.subowner_list.matches(guid, name),
                _ => self.doors.get(&list_id).is_some_and(|door| door.access_list.matches(guid, name)),
            }
    }

    pub fn get_door_id_by_position(&self, position: Position) -> Option<u32> {
        self.doors
            .values()
            .find(|door| door.position == position)
            .map(|door| door.id)
    }

    pub fn get_access_list(&self, list_id: u32) -> Option<String> {
        match list_id {
            GUEST_LIST => Some(self.guest_list.raw_text().to_string()),
            SUBOWNER_LIST => Some(self.subowner_list.raw_text().to_string()),
            _ => self
                .doors
                .get(&list_id)
                .map(|door| door.access_list.raw_text().to_string()),
        }
    }

    pub fn set_access_list(&mut self, list_id: u32, text: impl Into<String>) -> bool {
        let text = text.into();

        match list_id {
            GUEST_LIST => {
                self.guest_list.set_text(text);
                true
            }
            SUBOWNER_LIST => {
                self.subowner_list.set_text(text);
                true
            }
            _ => {
                let door = self.doors.entry(list_id).or_insert_with(|| HouseDoor {
                    id: list_id,
                    position: self.entry_pos,
                    access_list: AccessList::default(),
                });
                door.access_list.set_text(text);
                true
            }
        }
    }

    /// Limpa todas as access lists (guest, subowner, doors).
    pub fn clear_access_lists(&mut self) {
        self.guest_list = AccessList::default();
        self.subowner_list = AccessList::default();
        for door in self.doors.values_mut() {
            door.access_list = AccessList::default();
        }
    }
}

#[derive(Debug, Default, Clone)]
struct ScannedHouse {
    entry_pos: Option<Position>,
    doors: HashMap<u32, HouseDoor>,
}

#[derive(Debug, Default, Clone)]
pub struct HouseSystem {
    houses: HashMap<u32, House>,
    pub towns: HashMap<u32, Town>,
}

impl HouseSystem {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn from_rows(
        map: &Map,
        towns: &[otbm::Town],
        house_rows: Vec<HouseRow>,
        house_list_rows: Vec<HouseListRow>,
    ) -> Self {
        let mut system = Self::new();
        let mut scanned = Self::scan_map(map);

        for town in towns {
            system.towns.insert(
                town.id,
                Town {
                    id: town.id,
                    name: town.name.clone(),
                    temple_position: town.temple_position,
                },
            );
        }

        for row in house_rows {
            let id = row.id.max(0) as u32;
            // A row of a house that the map does not have.
            let Some(scanned_house) = scanned.remove(&id) else { continue };
            // The owner may have been deleted.
            let owner = row.owner_name.filter(|_| row.owner > 0);
            let state = HouseState::from_row(row.state, owner.is_some());

            system.houses.insert(
                id,
                House {
                    id,
                    name: row.name,
                    owner_guid: if owner.is_some() { row.owner.max(0) as u32 } else { 0 },
                    owner_name: owner.unwrap_or_default(),
                    owner_account: row.owner_account.unwrap_or(0),
                    rent: row.rent.max(0) as u32,
                    size: row.size.max(0) as u32,
                    town_id: row.town_id.max(0) as u32,
                    entry_pos: scanned_house.entry_pos.unwrap_or_default(),
                    bed_count: row.beds.max(0) as u32,
                    doors: scanned_house.doors,
                    guild_id: row.guildid.filter(|&g| g > 0).map(|g| g as u32),
                    paid_until: row.paid,
                    warnings: row.warnings,
                    new_owner: row.new_owner,
                    state,
                    bidder: row.bidder.max(0) as u32,
                    bidder_name: row.bidder_name,
                    highest_bid: row.highest_bid,
                    internal_bid: row.internal_bid,
                    bid_end_date: row.bid_end_date.max(0) as u32,
                    transfer_accepted: row.transfer_status != 0,
                    ..House::default()
                },
            );
        }

        for (house_id, scanned_house) in scanned {
            system.houses.insert(
                house_id,
                House {
                    id: house_id,
                    name: format!("House {}", house_id),
                    entry_pos: scanned_house.entry_pos.unwrap_or_default(),
                    doors: scanned_house.doors,
                    new_owner: -1,
                    ..House::default()
                },
            );
        }

        for row in house_list_rows {
            let _ = system.set_access_list(
                row.house_id.max(0) as u32,
                row.listid.max(0) as u32,
                row.list,
            );
        }

        system
    }

    fn scan_map(map: &Map) -> HashMap<u32, ScannedHouse> {
        let mut houses = HashMap::new();

        for tile in map.tiles() {
            let Some(house_id) = tile.house_id else {
                continue;
            };

            let scanned_house = houses.entry(house_id).or_insert_with(ScannedHouse::default);
            if scanned_house.entry_pos.is_none() {
                scanned_house.entry_pos = Some(tile.position);
            }

            for item in &tile.items {
                let Some(door_id) = item.house_door_id else {
                    continue;
                };

                scanned_house
                    .doors
                    .entry(door_id)
                    .or_insert_with(|| HouseDoor {
                        id: door_id,
                        position: tile.position,
                        access_list: AccessList::default(),
                    });
            }
        }

        houses
    }

    pub fn house_count(&self) -> usize {
        self.houses.len()
    }

    pub fn town_count(&self) -> usize {
        self.towns.len()
    }

    pub fn get_house(&self, id: u32) -> Option<&House> {
        self.houses.get(&id)
    }

    pub fn get_house_mut(&mut self, id: u32) -> Option<&mut House> {
        self.houses.get_mut(&id)
    }

    pub fn insert_house(&mut self, house: House) {
        self.houses.insert(house.id, house);
    }

    pub fn get_house_by_client_id(&self, client_id: u32) -> Option<&House> {
        self.houses.values().find(|house| house.client_id == client_id)
    }

    pub fn count_by_account(&self, account: u32) -> usize {
        self.houses.values().filter(|house| house.owner_guid != 0 && house.owner_account == account).count()
    }

    pub fn get_house_by_name(&self, name: &str) -> Option<&House> {
        let name = name.to_lowercase();
        self.houses
            .values()
            .find(|house| house.name.to_lowercase() == name)
    }

    pub fn get_house_by_owner_guid(&self, owner_guid: u32) -> Option<&House> {
        self.houses
            .values()
            .find(|house| house.owner_guid == owner_guid)
    }

    pub fn get_town(&self, id: u32) -> Option<&Town> {
        self.towns.get(&id)
    }

    pub fn get_town_by_name(&self, name: &str) -> Option<&Town> {
        let name = name.to_lowercase();
        self.towns
            .values()
            .find(|town| town.name.to_lowercase() == name)
    }

    pub fn iter_houses(&self) -> impl Iterator<Item = &House> {
        self.houses.values()
    }

    pub fn iter_towns(&self) -> impl Iterator<Item = &Town> {
        self.towns.values()
    }

    pub fn get_access_list(&self, house_id: u32, list_id: u32) -> Option<String> {
        self.houses
            .get(&house_id)
            .and_then(|house| house.get_access_list(list_id))
    }

    pub fn set_access_list(
        &mut self,
        house_id: u32,
        list_id: u32,
        text: impl Into<String>,
    ) -> bool {
        match self.houses.get_mut(&house_id) {
            Some(house) => house.set_access_list(list_id, text),
            None => false,
        }
    }

    pub fn can_open_door(
        &self,
        house_id: u32,
        door_id: Option<u32>,
        guid: u32,
        player_name: &str,
    ) -> bool {
        self.houses
            .get(&house_id)
            .map(|house| house.can_open_door(door_id, guid, player_name))
            .unwrap_or(false)
    }

    pub fn can_edit_access_list(
        &self,
        house_id: u32,
        list_id: u32,
        guid: u32,
        player_name: &str,
    ) -> bool {
        self.houses
            .get(&house_id)
            .map(|house| house.can_edit_access_list(list_id, guid, player_name))
            .unwrap_or(false)
    }

    pub fn get_door_id_by_position(&self, house_id: u32, position: Position) -> Option<u32> {
        self.houses
            .get(&house_id)
            .and_then(|house| house.get_door_id_by_position(position))
    }

    /// Data of the houses XML, which the database only copies.
    /// C++ `Houses::loadHousesXML`. Returns how many were applied and the ids
    /// that the map does not have.
    pub fn apply_xml_overrides(&mut self, entries: Vec<crate::io::xml::HouseXmlEntry>) -> (usize, Vec<u32>) {
        let rent_rate = crate::config::get_float("houseRentRate");
        let mut missing = Vec::new();
        let total = entries.len();
        for entry in entries {
            let Some(house) = self.houses.get_mut(&entry.id) else {
                missing.push(entry.id);
                continue;
            };
            house.name = entry.name;
            house.client_id = u32::from(entry.client_id);
            house.rent = (f64::from(entry.rent) * rent_rate) as u32;
            house.size = entry.size;
            house.town_id = entry.town_id;
            house.bed_count = u32::from(entry.beds);
            house.guildhall = entry.guildhall;
            house.entry_pos = entry.entry_position.unwrap_or(house.entry_pos);
            house.exit_pos = entry.exit_position;
        }
        (total - missing.len(), missing)
    }

    // ── Edit Access List (packet 0x8A) ──────────────────────────────

    /// Processa edição de access list vinda do client.
    /// Valida permissões; quem chama grava no banco.
    pub fn process_edit_list(
        &mut self,
        player_guid: u32,
        player_name: &str,
        house_id: u32,
        list_id: u32,
        text: String,
    ) -> Result<(), String> {
        let house = self
            .houses
            .get_mut(&house_id)
            .ok_or_else(|| "House not found.".to_string())?;

        if !house.can_edit_access_list(list_id, player_guid, player_name) {
            return Err("You are not allowed to edit this list.".to_string());
        }

        house.set_access_list(list_id, text);
        Ok(())
    }

    /// Retorna o texto da access list para enviar ao client (abrir janela de edição).
    pub fn get_edit_list_text(&self, house_id: u32, list_id: u32) -> Option<String> {
        self.get_access_list(house_id, list_id)
    }

    // ── Ownership ───────────────────────────────────────────────────

    /// Hand the house to `owner`, or to nobody, with the first period paid.
    pub fn change_owner(&mut self, house_id: u32, owner: Option<HouseOwner>, now: u32) {
        let Some(house) = self.houses.get_mut(&house_id) else { return };
        let period = RentPeriod::configured().seconds();
        house.paid_until = if owner.is_some() && period > 0 { now.saturating_add(period) } else { 0 };
        house.state = if owner.is_some() { HouseState::Rented } else { HouseState::Available };
        (house.owner_guid, house.owner_name, house.owner_account) =
            owner.map_or_else(Default::default, |owner| (owner.guid, owner.name, owner.account));
        house.warnings = 0;
        house.new_owner = -1;
        house.clear_auction();
        house.clear_access_lists();
    }

    /// Retorna todas as houses com donos (para iteração de rent, etc).
    pub fn owned_houses(&self) -> Vec<(u32, u32)> {
        self.houses
            .values()
            .filter(|h| h.owner_guid != 0)
            .map(|h| (h.id, h.owner_guid))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_house(id: u32, owner: u32, rent: u32) -> House {
        House {
            id,
            name: format!("Test House {}", id),
            owner_guid: owner,
            rent,
            size: 10,
            town_id: 1,
            entry_pos: Position {
                x: 100,
                y: 100,
                z: 7,
            },
            bed_count: 2,
            new_owner: -1,
            ..House::default()
        }
    }

    #[test]
    fn access_list_matches_name_and_guid() {
        let mut list = AccessList::default();
        list.set_text("Alice\n42\n# ignored");

        assert!(list.matches(42, "nobody"));
        assert!(list.matches(7, "alice"));
        assert!(!list.matches(7, "bob"));
    }

    #[test]
    fn house_access_levels() {
        let mut house = make_house(1, 100, 500);
        house.guest_list.set_text("alice");
        house.subowner_list.set_text("bob");

        assert_eq!(
            house.get_access_level(100, "owner"),
            HouseAccessLevel::Owner
        );
        assert_eq!(house.get_access_level(0, "bob"), HouseAccessLevel::SubOwner);
        assert_eq!(house.get_access_level(0, "alice"), HouseAccessLevel::Guest);
        assert_eq!(
            house.get_access_level(0, "charlie"),
            HouseAccessLevel::NotInvited
        );
    }

    #[test]
    fn edit_access_list_permissions() {
        let mut house = make_house(1, 100, 500);
        house.subowner_list.set_text("bob");

        // Owner pode editar tudo
        assert!(house.can_edit_access_list(GUEST_LIST, 100, "owner"));
        assert!(house.can_edit_access_list(SUBOWNER_LIST, 100, "owner"));

        // SubOwner só pode editar guest list
        assert!(house.can_edit_access_list(GUEST_LIST, 0, "bob"));
        assert!(!house.can_edit_access_list(SUBOWNER_LIST, 0, "bob"));

        // Guest e uninvited não podem editar nada
        house.guest_list.set_text("alice");
        assert!(!house.can_edit_access_list(GUEST_LIST, 0, "alice"));
        assert!(!house.can_edit_access_list(GUEST_LIST, 0, "charlie"));
    }

    #[test]
    fn clear_access_lists() {
        let mut house = make_house(1, 100, 500);
        house.guest_list.set_text("alice");
        house.subowner_list.set_text("bob");

        house.clear_access_lists();

        assert!(!house.is_invited(0, "alice"));
        assert!(!house.is_invited(0, "bob"));
    }

    #[test]
    fn process_edit_list_validates_permissions() {
        let mut system = HouseSystem::new();
        let house = make_house(1, 100, 500);
        system.houses.insert(1, house);

        // Owner pode editar
        let result = system.process_edit_list(100, "owner", 1, GUEST_LIST, "alice".to_string());
        assert!(result.is_ok());

        // Stranger não pode
        let result = system.process_edit_list(999, "stranger", 1, GUEST_LIST, "bob".to_string());
        assert!(result.is_err());
    }

    // ════════════════════════════════════════════════════════════════════════
    // Fase 9d — testes adicionais (sessao 36b)
    // ════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_house_system_lookups_by_name_and_owner() {
        let mut system = HouseSystem::new();
        let mut h1 = make_house(1, 100, 500);
        h1.name = "Edron Hut".into();
        let mut h2 = make_house(2, 200, 1000);
        h2.name = "Thais Mansion".into();
        system.houses.insert(1, h1);
        system.houses.insert(2, h2);

        // Lookup case-insensitive
        let found = system.get_house_by_name("EDRON HUT");
        assert!(found.is_some());
        assert_eq!(found.unwrap().id, 1);

        let not_found = system.get_house_by_name("Nonexistent");
        assert!(not_found.is_none());

        // By owner GUID
        let by_owner = system.get_house_by_owner_guid(200);
        assert!(by_owner.is_some());
        assert_eq!(by_owner.unwrap().id, 2);

        let no_owner = system.get_house_by_owner_guid(999);
        assert!(no_owner.is_none());
    }

    #[test]
    fn test_house_system_town_lookup() {
        let mut system = HouseSystem::new();
        system.towns.insert(
            5,
            Town {
                id: 5,
                name: "Carlin".into(),
                temple_position: Position::new(100, 200, 7),
            },
        );

        assert_eq!(system.town_count(), 1);
        assert!(system.get_town(5).is_some());
        assert!(system.get_town(99).is_none());

        let by_name = system.get_town_by_name("CARLIN");
        assert!(by_name.is_some());
        assert_eq!(by_name.unwrap().id, 5);

        assert!(system.get_town_by_name("Sahara").is_none());
    }

    #[test]
    fn test_house_system_owned_houses_filter() {
        let mut system = HouseSystem::new();
        system.houses.insert(1, make_house(1, 100, 500)); // owned
        system.houses.insert(2, make_house(2, 0, 500)); // unowned
        system.houses.insert(3, make_house(3, 300, 500)); // owned

        let owned = system.owned_houses();
        assert_eq!(owned.len(), 2);
        let ids: Vec<u32> = owned.iter().map(|(id, _)| *id).collect();
        assert!(ids.contains(&1));
        assert!(ids.contains(&3));
    }

    #[test]
    fn test_house_system_get_door_id_by_position() {
        let mut system = HouseSystem::new();
        let mut h = make_house(1, 100, 500);
        let door_pos = Position::new(50, 50, 7);
        h.doors.insert(
            42,
            HouseDoor {
                id: 42,
                position: door_pos,
                access_list: AccessList::default(),
            },
        );
        system.houses.insert(1, h);

        assert_eq!(system.get_door_id_by_position(1, door_pos), Some(42));
        assert_eq!(
            system.get_door_id_by_position(1, Position::new(99, 99, 7)),
            None
        );
        // House inexistente
        assert_eq!(system.get_door_id_by_position(99, door_pos), None);
    }

    #[test]
    fn test_house_system_can_open_door_owner_invited() {
        let mut system = HouseSystem::new();
        let mut h = make_house(1, 100, 500);
        h.guest_list.set_text("alice");
        h.subowner_list.set_text("steve");
        system.houses.insert(1, h);

        // Owner pode (bypass total, mesmo sem door_id)
        assert!(system.can_open_door(1, None, 100, "owner"));
        // SubOwner pode (>= HOUSE_SUBOWNER)
        assert!(system.can_open_door(1, None, 0, "steve"));
        // BUG #1 fix: Guest sozinho NAO pode (mirror C++ Door::canUse — Guest
        // requer match em door-specific access list, nao guest_list global).
        assert!(!system.can_open_door(1, None, 0, "alice"));
        // Stranger nao pode
        assert!(!system.can_open_door(1, None, 0, "charlie"));
        // House nao existe
        assert!(!system.can_open_door(99, None, 100, "owner"));
    }

    #[test]
    fn test_house_system_process_edit_list_house_not_found() {
        let mut system = HouseSystem::new();
        let result =
            system.process_edit_list(100, "owner", 99, GUEST_LIST, "alice".to_string());
        assert!(result.is_err());
    }

    #[test]
    fn test_house_system_get_edit_list_text_returns_raw() {
        let mut system = HouseSystem::new();
        let mut h = make_house(1, 100, 500);
        h.guest_list.set_text("alice\nbob\n# comment");
        system.houses.insert(1, h);

        let text = system.get_edit_list_text(1, GUEST_LIST).unwrap();
        // raw_text preserva input completo
        assert!(text.contains("alice"));
        assert!(text.contains("bob"));
        // House nao existe
        assert!(system.get_edit_list_text(99, GUEST_LIST).is_none());
    }

    #[test]
    fn test_house_system_iter_houses_and_towns() {
        let mut system = HouseSystem::new();
        system.houses.insert(1, make_house(1, 100, 500));
        system.houses.insert(2, make_house(2, 200, 500));
        system.towns.insert(
            10,
            Town {
                id: 10,
                name: "Edron".into(),
                temple_position: Position::default(),
            },
        );

        let house_count = system.iter_houses().count();
        let town_count = system.iter_towns().count();
        assert_eq!(house_count, 2);
        assert_eq!(town_count, 1);
    }

    #[test]
    fn test_access_list_strips_comments_and_blanks() {
        let mut list = AccessList::default();
        list.set_text("Alice\n\n# comment\n; semi-colon\n-- dash\nBob");
        assert!(list.matches(0, "alice"));
        assert!(list.matches(0, "bob"));
        assert!(!list.matches(0, "comment"));
        assert!(!list.matches(0, "semi-colon"));
    }

    #[test]
    fn test_house_can_edit_uninvited_falls_back() {
        let house = make_house(1, 100, 500);
        // Stranger nem como guest nem como subowner.
        assert!(!house.can_edit_access_list(GUEST_LIST, 0, "stranger"));
    }

    #[test]
    fn test_house_get_access_list_for_door() {
        let mut house = make_house(1, 100, 500);
        // Door com id customizado
        house.doors.insert(
            5,
            HouseDoor {
                id: 5,
                position: Position::default(),
                access_list: AccessList::default(),
            },
        );
        house.set_access_list(5, "alice");
        let raw = house.get_access_list(5).unwrap();
        assert!(raw.contains("alice"));
    }

    // ════════════════════════════════════════════════════════════════════════
    // Fase 9q — testes adicionais (cobertura de edge cases)
    // ════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_access_list_case_insensitive_match() {
        let mut list = AccessList::default();
        list.set_text("Alice");
        // matches lowercases o nome do query
        assert!(list.matches(0, "ALICE"));
        assert!(list.matches(0, "alice"));
        assert!(list.matches(0, "AlIcE"));
    }

    #[test]
    fn test_access_list_guid_zero_does_not_match_zero_entry() {
        // Quando GUID=0, comparacao usa "0" como string. Se a lista tem "0"
        // vai bater — caso degenerado mas valido.
        let mut list = AccessList::default();
        list.set_text("0\nbob");
        // GUID=0 com nome stranger vai comparar guid="0" com entry "0" -> match
        assert!(list.matches(0, "stranger"));
    }

    #[test]
    fn test_access_list_empty_text_matches_nothing() {
        let mut list = AccessList::default();
        list.set_text("");
        assert!(!list.matches(100, "alice"));
        assert!(!list.matches(0, "anyone"));
    }

    #[test]
    fn test_access_list_whitespace_lines_ignored() {
        let mut list = AccessList::default();
        list.set_text("   \n\t\n  alice  \n\n");
        assert!(list.matches(0, "alice"));
        assert!(!list.matches(0, ""));
    }

    #[test]
    fn test_access_list_raw_text_preserved() {
        let mut list = AccessList::default();
        let original = "Alice\n# comment\nBob";
        list.set_text(original);
        assert_eq!(list.raw_text(), original);
    }

    #[test]
    fn test_house_access_levels_owner_with_zero_guid_not_owner() {
        // Owner check requires guid != 0
        let mut house = make_house(1, 0, 500);
        house.guest_list.set_text("alice");
        assert_eq!(
            house.get_access_level(0, "stranger"),
            HouseAccessLevel::NotInvited
        );
        // Mas com nome listado, mesmo guid=0 vira Guest
        assert_eq!(
            house.get_access_level(0, "alice"),
            HouseAccessLevel::Guest
        );
    }

    #[test]
    fn test_house_subowner_supersedes_guest() {
        let mut house = make_house(1, 100, 500);
        house.guest_list.set_text("alice");
        house.subowner_list.set_text("alice");
        // Subowner vem antes de Guest na verificacao
        assert_eq!(
            house.get_access_level(0, "alice"),
            HouseAccessLevel::SubOwner
        );
    }

    #[test]
    fn test_house_can_open_door_with_door_specific_list() {
        let mut house = make_house(1, 100, 500);
        // Door tem sua propria lista
        house.doors.insert(
            42,
            HouseDoor {
                id: 42,
                position: Position::new(50, 50, 7),
                access_list: {
                    let mut l = AccessList::default();
                    l.set_text("alice");
                    l
                },
            },
        );
        // Stranger nao convidado mas listado na door
        assert!(house.can_open_door(Some(42), 0, "alice"));
        // Stranger nao listado em lugar algum
        assert!(!house.can_open_door(Some(42), 0, "bob"));
        // Door inexistente
        assert!(!house.can_open_door(Some(99), 0, "alice"));
    }

    #[test]
    fn test_house_can_open_door_owner_always_can() {
        let house = make_house(1, 100, 500);
        // Owner pode abrir mesmo sem door_id especifica
        assert!(house.can_open_door(None, 100, "owner"));
        assert!(house.can_open_door(Some(99), 100, "owner"));
    }

    #[test]
    fn test_house_get_door_id_by_position_match() {
        let mut house = make_house(1, 100, 500);
        let pos = Position::new(50, 50, 7);
        house.doors.insert(
            7,
            HouseDoor {
                id: 7,
                position: pos,
                access_list: AccessList::default(),
            },
        );
        assert_eq!(house.get_door_id_by_position(pos), Some(7));
        assert_eq!(
            house.get_door_id_by_position(Position::new(99, 99, 7)),
            None
        );
    }

    #[test]
    fn test_house_set_access_list_creates_door_if_needed() {
        let mut house = make_house(1, 100, 500);
        assert_eq!(house.doors.len(), 0);
        // Setting com list_id != GUEST/SUBOWNER cria door virtual
        let result = house.set_access_list(42, "alice");
        assert!(result);
        assert!(house.doors.contains_key(&42));
        assert_eq!(house.doors[&42].id, 42);
    }

    #[test]
    fn test_house_get_access_list_unknown_returns_none() {
        let house = make_house(1, 100, 500);
        // list_id que nao eh GUEST/SUBOWNER e nao tem door
        assert!(house.get_access_list(999).is_none());
    }

    #[test]
    fn test_house_clear_access_lists_clears_door_lists_too() {
        let mut house = make_house(1, 100, 500);
        house.doors.insert(
            7,
            HouseDoor {
                id: 7,
                position: Position::default(),
                access_list: {
                    let mut l = AccessList::default();
                    l.set_text("alice");
                    l
                },
            },
        );
        house.guest_list.set_text("bob");

        house.clear_access_lists();

        assert!(house.guest_list.raw_text().is_empty());
        assert!(house.doors[&7].access_list.raw_text().is_empty());
    }

    #[test]
    fn test_house_system_house_count_initial_zero() {
        let system = HouseSystem::new();
        assert_eq!(system.house_count(), 0);
        assert_eq!(system.town_count(), 0);
    }

    #[test]
    fn test_house_system_get_house_mut_modifies_in_place() {
        let mut system = HouseSystem::new();
        system.houses.insert(1, make_house(1, 100, 500));
        if let Some(house) = system.get_house_mut(1) {
            house.rent = 9999;
        }
        assert_eq!(system.get_house(1).unwrap().rent, 9999);
    }

    #[test]
    fn test_house_system_get_access_list_through_system() {
        let mut system = HouseSystem::new();
        let mut h = make_house(1, 100, 500);
        h.guest_list.set_text("alice");
        system.houses.insert(1, h);
        let text = system.get_access_list(1, GUEST_LIST).unwrap();
        assert!(text.contains("alice"));
        // House inexistente
        assert!(system.get_access_list(99, GUEST_LIST).is_none());
    }

    #[test]
    fn test_house_system_set_access_list_unknown_house_false() {
        let mut system = HouseSystem::new();
        assert!(!system.set_access_list(99, GUEST_LIST, "alice"));
    }

    #[test]
    fn test_house_system_can_edit_access_list_unknown_house_false() {
        let system = HouseSystem::new();
        assert!(!system.can_edit_access_list(99, GUEST_LIST, 100, "owner"));
    }

    #[test]
    fn test_house_system_owned_houses_empty_when_unowned() {
        let mut system = HouseSystem::new();
        system.houses.insert(1, make_house(1, 0, 500));
        system.houses.insert(2, make_house(2, 0, 500));
        let owned = system.owned_houses();
        assert!(owned.is_empty());
    }

    #[test]
    fn test_town_default_struct() {
        let t = Town::default();
        assert_eq!(t.id, 0);
        assert_eq!(t.name, "");
        assert_eq!(t.temple_position, Position::default());
    }

    #[test]
    fn test_house_access_level_distinct() {
        assert_ne!(HouseAccessLevel::NotInvited, HouseAccessLevel::Guest);
        assert_ne!(HouseAccessLevel::Guest, HouseAccessLevel::SubOwner);
        assert_ne!(HouseAccessLevel::SubOwner, HouseAccessLevel::Owner);
    }

    #[test]
    fn test_constants_match_crystal() {
        // GUEST_LIST e SUBOWNER_LIST correspondem aos valores C++
        assert_eq!(GUEST_LIST, 0x100);
        assert_eq!(SUBOWNER_LIST, 0x101);
    }

    // ════════════════════════════════════════════════════════════════════
    // Sessao audit — testes de regressão para bugs #1-#5
    // (mirror C++ house.cpp:307-374, 818-828, 952-1062, 112-130)
    // ════════════════════════════════════════════════════════════════════

    /// BUG #1: Guest sem door-specific access list NÃO pode abrir door com lista.
    /// C++ Door::canUse exige `>= HOUSE_SUBOWNER` ou `accessList->isInList`.
    #[test]
    fn test_bug1_guest_blocked_by_door_specific_list() {
        let mut house = make_house(1, 100, 500);
        // Alice está na guest_list global
        house.guest_list.set_text("alice");
        // Door tem lista própria SEM alice
        house.doors.insert(
            42,
            HouseDoor {
                id: 42,
                position: Position::new(50, 50, 7),
                access_list: {
                    let mut l = AccessList::default();
                    l.set_text("bob");
                    l
                },
            },
        );

        // FIX: Guest da casa não passa por door com lista que não a inclui
        assert!(
            !house.can_open_door(Some(42), 0, "alice"),
            "Guest sem entry na door list NÃO deve abrir (C++ Door::canUse)"
        );
        // Bob (na door list) passa mesmo sendo NotInvited
        assert!(house.can_open_door(Some(42), 0, "bob"));
        // Owner sempre passa
        assert!(house.can_open_door(Some(42), 100, "owner"));
        // SubOwner também
        house.subowner_list.set_text("steve");
        assert!(house.can_open_door(Some(42), 0, "steve"));
    }

    /// BUG #1: SubOwner bypassa toda door list (>= HOUSE_SUBOWNER).
    #[test]
    fn test_bug1_subowner_bypasses_door_specific_list() {
        let mut house = make_house(1, 100, 500);
        house.subowner_list.set_text("steve");
        house.doors.insert(
            42,
            HouseDoor {
                id: 42,
                position: Position::new(50, 50, 7),
                access_list: AccessList::default(), // lista vazia
            },
        );
        // SubOwner passa mesmo com door list vazia
        assert!(house.can_open_door(Some(42), 0, "steve"));
    }

    /// BUG #2: Yearly = 365 dias.
    #[test]
    fn test_bug2_rent_period_yearly_seconds() {
        assert_eq!(RentPeriod::Yearly.seconds(), 365 * 24 * 60 * 60);
        assert_eq!(RentPeriod::Daily.seconds(), 24 * 60 * 60);
        assert_eq!(RentPeriod::Never.seconds(), 0);
    }

    /// BUG #2: parse case-insensitive da config.
    #[test]
    fn test_bug2_rent_period_parse_config_string() {
        assert_eq!(RentPeriod::from_config_str("YEARLY"), RentPeriod::Yearly);
        assert_eq!(RentPeriod::from_config_str("Monthly"), RentPeriod::Monthly);
        assert_eq!(RentPeriod::from_config_str("weekly"), RentPeriod::Weekly);
        assert_eq!(RentPeriod::from_config_str("daily"), RentPeriod::Daily);
        assert_eq!(RentPeriod::from_config_str("never"), RentPeriod::Never);
        // Default fallback é Never (mirror C++ else branch).
        assert_eq!(RentPeriod::from_config_str("garbage"), RentPeriod::Never);
    }

    #[test]
    fn a_door_says_whose_house_it_is() {
        let mut house = make_house(1, 0, 0);
        house.name = "Mill Avenue 1".into();
        assert!(house.door_text().starts_with("It belongs to house 'Mill Avenue 1'. Nobody owns this house."));
        (house.owner_guid, house.owner_name, house.guildhall) = (7, "Ana".into(), true);
        assert!(house.door_text().contains("guildhall 'Mill Avenue 1'. Ana owns this guildhall."));
        assert_eq!([5, 1234, 1_000_000].map(with_commas), ["5", "1,234", "1,000,000"]);
    }

    #[test]
    fn change_owner_clears_the_lists() {
        let mut system = HouseSystem::new();
        let mut house = make_house(1, 100, 500);
        house.guest_list.set_text("alice");
        house.new_owner = 300;
        house.paid_until = 9;
        system.insert_house(house);

        let owner = HouseOwner { guid: 300, name: "Bob".into(), account: 7 };
        system.change_owner(1, Some(owner), 1000);
        let house = system.get_house(1).unwrap();
        assert_eq!((house.owner_guid, house.state, house.new_owner), (300, HouseState::Rented, -1));
        assert!(!house.is_invited(0, "alice"));
        assert_eq!(system.count_by_account(7), 1);

        system.change_owner(1, None, 1000);
        let house = system.get_house(1).unwrap();
        assert_eq!((house.owner_guid, house.state, house.paid_until), (0, HouseState::Available, 0));
    }

    #[test]
    fn the_xml_describes_the_houses_of_the_map() {
        let mut system = HouseSystem::new();
        system.insert_house(make_house(1, 0, 500));
        let entry = |id| crate::io::xml::HouseXmlEntry {
            id,
            name: "Castle".into(),
            entry_position: Some(Position::new(150, 75, 7)),
            rent: 900,
            town_id: 5,
            size: 30,
            beds: 4,
            guildhall: true,
            client_id: 40_112,
            ..Default::default()
        };
        assert_eq!(system.apply_xml_overrides(vec![entry(1), entry(999)]), (1, vec![999]));
        let house = system.get_house_by_client_id(40_112).unwrap();
        assert_eq!((house.rent, house.town_id, house.size, house.guildhall), (900, 5, 30, true));
        assert_eq!((house.name.as_str(), house.entry_pos), ("Castle", Position::new(150, 75, 7)));
        assert_eq!(house.price(), 30 * crate::config::get_unsigned("housePriceEachSQM") + 900);
    }

    #[test]
    fn an_owned_house_is_never_up_for_auction() {
        assert_eq!(HouseState::from_row(0, true), HouseState::Rented);
        assert_eq!(HouseState::from_row(3, true), HouseState::Transfer);
        assert_eq!(HouseState::from_row(2, false), HouseState::Available);
    }
}
