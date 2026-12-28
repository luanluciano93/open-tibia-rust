//! House system backed by DB rows and OTBM metadata.
//!
//! Handles ownership, access lists, rent, beds, and pending actions
//! to be processed by the game loop.

use crate::database::models::{HouseListRow, HouseRow};
use crate::io::otbm;
use crate::utils::definitions::Position;
use crate::world::map::Map;
use std::collections::HashMap;

pub const GUEST_LIST: u32 = 0x100;
pub const SUBOWNER_LIST: u32 = 0x101;

/// Período de cobrança de aluguel (mirror C++ `RentPeriod_t`).
///
/// Configurado via `houseRentPeriod` em `config.lua` (default Monthly em
/// otservbr-global). Quando `Never`, `process_rent_check` retorna vazio
/// (mirror C++ `Houses::payHouses` com early-return em RENTPERIOD_NEVER).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RentPeriod {
    Never,
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

impl Default for RentPeriod {
    fn default() -> Self {
        RentPeriod::Monthly
    }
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

/// Ações pendentes geradas pelo house system para o game_loop processar.
#[derive(Debug, Clone)]
pub enum HouseAction {
    /// Enviar janela de edição de access list para o player.
    SendEditWindow {
        player_id: u32,
        window_id: u32,
        text: String,
    },
    /// Chutar player de dentro da house (teleportar para temple).
    KickPlayer {
        player_id: u32,
        house_id: u32,
        reason: String,
    },
    /// Mover itens da house para o depot do ex-owner.
    ///
    /// `fallback_owner_guid` é o destino padrão (ex-owner). O handler é
    /// responsável por iterar os items da house e, quando `item.owner_id != 0`
    /// e diferente do fallback, transferir esse item para o inbox do owner
    /// real (mirror C++ `House::transferToDepot`, house.cpp:307-374, que
    /// resolve `item->getOwnerId()` per-item).
    TransferToDepot {
        fallback_owner_guid: u32,
        house_id: u32,
    },
    /// Persistir access list no DB.
    SaveAccessList {
        house_id: u32,
        list_id: u32,
        text: String,
    },
    /// Persistir owner no DB.
    SaveOwner { house_id: u32, owner_guid: u32 },
    /// Limpar owner e lists no DB (casa perdida).
    ClearOwner { house_id: u32 },
    /// Aluguel pago com sucesso.
    RentPaid {
        house_id: u32,
        owner_guid: u32,
        amount: u32,
    },
    /// Warning de aluguel atrasado.
    RentWarning {
        house_id: u32,
        owner_guid: u32,
        warnings: i32,
    },
    /// Casa perdida por falta de pagamento.
    HouseLost { house_id: u32, old_owner: u32 },
    /// Atualizar paid_until no DB.
    SavePaid { house_id: u32, paid_until: u32 },
    /// Atualizar warnings no DB.
    SaveWarnings { house_id: u32, warnings: i32 },
}

/// Resultado de uma mudança de ownership.
#[derive(Debug, Clone)]
pub struct OwnershipChangeResult {
    pub old_owner: u32,
    pub new_owner: u32,
    pub actions: Vec<HouseAction>,
}

/// Bed dentro de uma house para offline training.
#[derive(Debug, Clone)]
pub struct HouseBed {
    pub position: Position,
    pub sleeper_guid: u32, // 0 = vazia
    pub sleep_start: u64,  // tick em que começou a dormir
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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

#[derive(Debug, Clone)]
pub struct House {
    pub id: u32,
    pub name: String,
    pub owner_guid: u32,
    pub rent: u32,
    pub size: u32,
    pub town_id: u32,
    pub entry_pos: Position,
    /// Optional exit override loaded from `houses.xml`
    /// (`<house exit_x exit_y exit_z>`). When `Some`, used by Lua
    /// `house:getExitPosition()` to teleport the leaving/evicted player.
    /// When `None`, callers fall back to the owning town's temple position.
    /// Mirrors C++ `House::getExitPosition` which returns the configured
    /// override or the town temple as fallback. Sessao 71 wiring resolves
    /// the TODO previously documented in `world/house.rs:30`.
    pub exit_pos: Option<Position>,
    pub bed_count: u32,
    pub doors: HashMap<u32, HouseDoor>,
    pub guild_id: Option<u32>,
    pub paid_until: u32,
    pub warnings: i32,
    pub new_owner: i32,
    pub transfer_status: i8,
    pub beds: Vec<HouseBed>,
    guest_list: AccessList,
    subowner_list: AccessList,
}

impl House {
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

    /// Retorna a bed na posição, se existir.
    pub fn get_bed_by_position(&self, pos: Position) -> Option<&HouseBed> {
        self.beds.iter().find(|b| b.position == pos)
    }

    /// Retorna a bed na posição (mut).
    pub fn get_bed_by_position_mut(&mut self, pos: Position) -> Option<&mut HouseBed> {
        self.beds.iter_mut().find(|b| b.position == pos)
    }

    /// Player deita na bed. Retorna erro se ocupada ou sem acesso.
    pub fn sleep_in_bed(
        &mut self,
        pos: Position,
        player_guid: u32,
        player_name: &str,
        current_tick: u64,
    ) -> Result<(), &'static str> {
        if !self.is_invited(player_guid, player_name) {
            return Err("You are not invited to this house.");
        }

        let bed = self
            .beds
            .iter_mut()
            .find(|b| b.position == pos)
            .ok_or("There is no bed here.")?;

        if bed.sleeper_guid != 0 {
            return Err("This bed is already occupied.");
        }

        bed.sleeper_guid = player_guid;
        bed.sleep_start = current_tick;
        Ok(())
    }

    /// Player levanta da bed.
    pub fn wake_from_bed(&mut self, player_guid: u32) -> Option<(Position, u64)> {
        for bed in &mut self.beds {
            if bed.sleeper_guid == player_guid {
                let pos = bed.position;
                let start = bed.sleep_start;
                bed.sleeper_guid = 0;
                bed.sleep_start = 0;
                return Some((pos, start));
            }
        }
        None
    }

    /// Lista todos os GUIDs dormindo nesta house.
    pub fn get_sleepers(&self) -> Vec<u32> {
        self.beds
            .iter()
            .filter(|b| b.sleeper_guid != 0)
            .map(|b| b.sleeper_guid)
            .collect()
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
    /// Período de cobrança (config `houseRentPeriod`). Default: Monthly.
    pub rent_period: RentPeriod,
    /// Dias de inatividade para perda automática da casa
    /// (config `houseLoseAfterInactivity`). 0 = desabilitado.
    pub lose_after_inactivity_days: u32,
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
            let scanned_house = scanned.remove(&id).unwrap_or_default();
            let entry_pos = scanned_house.entry_pos.unwrap_or_default();

            system.houses.insert(
                id,
                House {
                    id,
                    name: row.name,
                    owner_guid: row.owner.max(0) as u32,
                    rent: row.rent.max(0) as u32,
                    size: row.size.max(0) as u32,
                    town_id: row.town_id.max(0) as u32,
                    entry_pos,
                    exit_pos: None,
                    bed_count: row.beds.max(0) as u32,
                    doors: scanned_house.doors,
                    guild_id: row.guildid.filter(|&g| g > 0).map(|g| g as u32),
                    paid_until: row.paid,
                    warnings: row.warnings,
                    new_owner: row.new_owner,
                    transfer_status: row.transfer_status,
                    beds: Vec::new(),
                    guest_list: AccessList::default(),
                    subowner_list: AccessList::default(),
                },
            );
        }

        for (house_id, scanned_house) in scanned {
            let entry_pos = scanned_house.entry_pos.unwrap_or_default();
            system.houses.insert(
                house_id,
                House {
                    id: house_id,
                    name: format!("House {}", house_id),
                    owner_guid: 0,
                    rent: 0,
                    size: 0,
                    town_id: 0,
                    entry_pos,
                    exit_pos: None,
                    bed_count: 0,
                    doors: scanned_house.doors,
                    guild_id: None,
                    paid_until: 0,
                    warnings: 0,
                    new_owner: -1,
                    transfer_status: 0,
                    beds: Vec::new(),
                    guest_list: AccessList::default(),
                    subowner_list: AccessList::default(),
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

    pub fn set_owner_guid(&mut self, house_id: u32, owner_guid: u32) -> bool {
        match self.houses.get_mut(&house_id) {
            Some(house) => {
                house.owner_guid = owner_guid;
                true
            }
            None => false,
        }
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

    /// Overlay XML house definitions on top of the DB-loaded houses.
    ///
    /// Sessao 71 wiring: after `from_rows` populates the system from MySQL +
    /// OTBM scans, this method applies the optional `<house exit_x exit_y
    /// exit_z>` override from `data-otservbr-global/world/otservbr-house.xml`
    /// (or any compatible `houses.xml`). For each entry:
    /// - if the house id exists, copy `entry.exit_position` (only `Some` when
    ///   all three attrs were present and not zero-sentinel) into
    ///   `house.exit_pos`.
    /// - if the house id does NOT exist in the DB-loaded set, log a warn —
    ///   the XML defines a house that the DB does not know about (orphan).
    ///   This is non-fatal: scripts can still query the house via
    ///   `Game.getHouseById` once a row is inserted, but for now we skip.
    /// - entries with `exit_position == None` (XML has no exit attrs) are
    ///   silently skipped — the runtime falls back to the town temple.
    ///
    /// Returns `(applied, missing_ids)` for caller logging. `missing_ids`
    /// contains house ids present in the XML but absent from the runtime
    /// `HouseSystem`.
    ///
    /// Mirrors C++ `Houses::loadHousesXML` (`src/map/house/house.cpp:893`)
    /// which sets `house->setExitPos(...)` after looking up by id.
    pub fn apply_xml_overrides(
        &mut self,
        entries: Vec<crate::io::xml::HouseXmlEntry>,
    ) -> (usize, Vec<u32>) {
        let mut applied = 0usize;
        let mut missing = Vec::new();

        for entry in entries {
            match self.houses.get_mut(&entry.id) {
                Some(house) => {
                    if let Some(pos) = entry.exit_position {
                        house.exit_pos = Some(pos);
                        applied += 1;
                    }
                    // entry.exit_position == None → caller falls back to
                    // town temple in `house:getExitPosition()`. No-op here.
                }
                None => {
                    missing.push(entry.id);
                }
            }
        }

        (applied, missing)
    }

    // ── Edit Access List (packet 0x8A) ──────────────────────────────

    /// Processa edição de access list vinda do client.
    /// Valida permissões e retorna ações pendentes.
    pub fn process_edit_list(
        &mut self,
        player_guid: u32,
        player_name: &str,
        house_id: u32,
        list_id: u32,
        text: String,
    ) -> Result<Vec<HouseAction>, String> {
        let house = self
            .houses
            .get(&house_id)
            .ok_or_else(|| "House not found.".to_string())?;

        if !house.can_edit_access_list(list_id, player_guid, player_name) {
            return Err("You are not allowed to edit this list.".to_string());
        }

        // Aplica a mudança em memória
        let house = self.houses.get_mut(&house_id).unwrap();
        house.set_access_list(list_id, &text);

        Ok(vec![HouseAction::SaveAccessList {
            house_id,
            list_id,
            text,
        }])
    }

    /// Retorna o texto da access list para enviar ao client (abrir janela de edição).
    pub fn get_edit_list_text(&self, house_id: u32, list_id: u32) -> Option<String> {
        self.get_access_list(house_id, list_id)
    }

    // ── Ownership Transfer ──────────────────────────────────────────

    /// Muda o owner de uma house. Limpa access lists e gera ações pendentes.
    ///
    /// Wrapper que usa `SystemTime::now()` para `current_time`. Para testes
    /// determinísticos, prefira `change_owner_at`.
    pub fn change_owner(
        &mut self,
        house_id: u32,
        new_owner_guid: u32,
    ) -> Result<OwnershipChangeResult, String> {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as u32)
            .unwrap_or(0);
        self.change_owner_at(house_id, new_owner_guid, now)
    }

    /// Versão de `change_owner` com `current_time` injetado (para testes).
    pub fn change_owner_at(
        &mut self,
        house_id: u32,
        new_owner_guid: u32,
        current_time: u32,
    ) -> Result<OwnershipChangeResult, String> {
        let rent_period_seconds = self.rent_period.seconds();
        let house = self
            .houses
            .get(&house_id)
            .ok_or_else(|| "House not found.".to_string())?;

        let old_owner = house.owner_guid;
        let mut actions = Vec::new();
        // Nothing moves to the depot and the lists stay when nobody new comes in.
        if old_owner == new_owner_guid {
            return Ok(OwnershipChangeResult {
                old_owner,
                new_owner: new_owner_guid,
                actions,
            });
        }

        // Se tinha owner, transferir itens para depot e chutar sleepers
        if old_owner != 0 {
            actions.push(HouseAction::TransferToDepot {
                fallback_owner_guid: old_owner,
                house_id,
            });

            // Acordar todos que estão dormindo
            let sleepers: Vec<u32> = house.get_sleepers();
            for sleeper in &sleepers {
                actions.push(HouseAction::KickPlayer {
                    player_id: *sleeper,
                    house_id,
                    reason: "The house has been transferred.".to_string(),
                });
            }
        }

        // Aplicar mudança em memória
        let house = self.houses.get_mut(&house_id).unwrap();
        house.owner_guid = new_owner_guid;
        // BUG #4 fix: ao adquirir house (new_owner != 0), adiantar paid_until
        // pelo período corrente — concede o primeiro ciclo livre, mirror C++
        // House::setOwner (house.cpp:112-130). Quando casa fica sem dono
        // (new_owner == 0) ou rent period é Never, paid_until volta a 0.
        house.paid_until = if new_owner_guid != 0 && rent_period_seconds > 0 {
            current_time.saturating_add(rent_period_seconds)
        } else {
            0
        };
        house.warnings = 0;
        house.new_owner = -1;
        house.transfer_status = 0;
        house.clear_access_lists();

        // Acordar sleepers
        for bed in &mut house.beds {
            bed.sleeper_guid = 0;
            bed.sleep_start = 0;
        }

        if new_owner_guid == 0 {
            actions.push(HouseAction::ClearOwner { house_id });
        } else {
            actions.push(HouseAction::SaveOwner {
                house_id,
                owner_guid: new_owner_guid,
            });
        }

        Ok(OwnershipChangeResult {
            old_owner,
            new_owner: new_owner_guid,
            actions,
        })
    }

    // ── Rent System ─────────────────────────────────────────────────

    /// Processa cobrança de aluguel. Chamado periodicamente (a cada ~24h in-game).
    /// `current_time` é o timestamp Unix atual.
    /// Retorna ações de cobrança/warning/perda.
    ///
    /// Quando `rent_period == Never`, retorna vazio imediatamente
    /// (mirror C++ `Houses::payHouses` early-return em RENTPERIOD_NEVER).
    pub fn process_rent_check(&mut self, current_time: u32) -> Vec<HouseAction> {
        self.process_rent_check_with_inactivity(current_time, &HashMap::new())
    }

    /// Versão estendida com lookup de last_login dos owners para a
    /// verificação de eviction por inatividade (BUG #3).
    ///
    /// `owner_last_logins`: map de `owner_guid -> last_login_unix_secs`.
    /// Se o owner não está no map, a verificação de inatividade é ignorada
    /// (compat para callers que não tracking last_login).
    ///
    /// Mirror C++ `Houses::payHouses` (house.cpp:952-1062): se
    /// `daysSinceLastLogin >= daysToReset`, casa é resetada antes da cobrança.
    pub fn process_rent_check_with_inactivity(
        &mut self,
        current_time: u32,
        owner_last_logins: &HashMap<u32, u32>,
    ) -> Vec<HouseAction> {
        let mut actions = Vec::new();

        // BUG #2: rent period Never desativa todo o sistema de cobrança.
        if self.rent_period == RentPeriod::Never {
            return actions;
        }

        let lose_after_days = self.lose_after_inactivity_days;
        let house_ids: Vec<u32> = self.houses.keys().copied().collect();

        for house_id in house_ids {
            let house = match self.houses.get(&house_id) {
                Some(h) => h,
                None => continue,
            };

            // Pular casas sem dono
            if house.owner_guid == 0 {
                continue;
            }

            let owner_guid = house.owner_guid;

            // BUG #3: Inactivity eviction ANTES dos warnings de rent.
            // Mirror C++ house.cpp:977-991: daysSinceLastLogin >= daysToReset
            // evicta a casa imediatamente.
            if lose_after_days > 0 {
                if let Some(&last_login) = owner_last_logins.get(&owner_guid) {
                    let secs_since = current_time.saturating_sub(last_login);
                    let days_since = secs_since / (24 * 60 * 60);
                    if days_since >= lose_after_days {
                        if let Ok(result) = self.change_owner_at(house_id, 0, current_time) {
                            actions.extend(result.actions);
                            actions.push(HouseAction::HouseLost {
                                house_id,
                                old_owner: owner_guid,
                            });
                        }
                        continue;
                    }
                }
            }

            // Re-fetch (change_owner_at acima pode ter mutado).
            let house = match self.houses.get(&house_id) {
                Some(h) => h,
                None => continue,
            };

            // Pular casas sem aluguel
            if house.rent == 0 {
                continue;
            }

            // Se ainda está pago, pular
            if house.paid_until >= current_time {
                continue;
            }

            let rent = house.rent;
            let warnings = house.warnings;

            // 7 warnings = perder a casa
            if warnings >= 7 {
                // Perder a casa
                if let Ok(result) = self.change_owner_at(house_id, 0, current_time) {
                    actions.extend(result.actions);
                    actions.push(HouseAction::HouseLost {
                        house_id,
                        old_owner: owner_guid,
                    });
                }
                continue;
            }

            // Tentar cobrar — a cobrança real de gold é feita pelo game_loop
            // porque precisa acessar o bank balance do player.
            // Aqui apenas geramos a ação de cobrança.
            actions.push(HouseAction::RentPaid {
                house_id,
                owner_guid,
                amount: rent,
            });
        }

        actions
    }

    /// Chamado pelo game_loop após verificar que o player tem gold.
    /// Marca aluguel como pago pelo período corrente (`rent_period`).
    ///
    /// BUG #2 fix: respeita `rent_period` em vez de hardcoded 30d.
    /// Mirror C++ house.cpp:1002-1020 (switch RentPeriod_t).
    pub fn confirm_rent_paid(&mut self, house_id: u32, current_time: u32) -> Vec<HouseAction> {
        let mut actions = Vec::new();
        let period_secs = self.rent_period.seconds();
        if period_secs == 0 {
            // Never: cobrança não deveria ter sido emitida; no-op defensivo.
            return actions;
        }

        if let Some(house) = self.houses.get_mut(&house_id) {
            house.paid_until = current_time.saturating_add(period_secs);
            house.warnings = 0;
            actions.push(HouseAction::SavePaid {
                house_id,
                paid_until: house.paid_until,
            });
            actions.push(HouseAction::SaveWarnings {
                house_id,
                warnings: 0,
            });
        }

        actions
    }

    /// Chamado pelo game_loop quando o player NÃO tem gold para pagar.
    pub fn rent_payment_failed(&mut self, house_id: u32) -> Vec<HouseAction> {
        let mut actions = Vec::new();

        if let Some(house) = self.houses.get_mut(&house_id) {
            house.warnings += 1;
            let owner_guid = house.owner_guid;
            let warnings = house.warnings;
            actions.push(HouseAction::RentWarning {
                house_id,
                owner_guid,
                warnings,
            });
            actions.push(HouseAction::SaveWarnings { house_id, warnings });
        }

        actions
    }

    // ── Bed Management ──────────────────────────────────────────────

    /// Registra uma posição como bed numa house (chamado durante scan do mapa).
    pub fn register_bed(&mut self, house_id: u32, position: Position) {
        if let Some(house) = self.houses.get_mut(&house_id) {
            // Evitar duplicatas
            if !house.beds.iter().any(|b| b.position == position) {
                house.beds.push(HouseBed {
                    position,
                    sleeper_guid: 0,
                    sleep_start: 0,
                });
            }
        }
    }

    /// Player deita na bed.
    pub fn sleep_in_bed(
        &mut self,
        house_id: u32,
        position: Position,
        player_guid: u32,
        player_name: &str,
        current_tick: u64,
    ) -> Result<(), &'static str> {
        let house = self.houses.get_mut(&house_id).ok_or("House not found.")?;
        house.sleep_in_bed(position, player_guid, player_name, current_tick)
    }

    /// Player acorda da bed. Retorna (position, sleep_start_tick).
    pub fn wake_from_bed(&mut self, player_guid: u32) -> Option<(u32, Position, u64)> {
        for house in self.houses.values_mut() {
            if let Some((pos, start)) = house.wake_from_bed(player_guid) {
                return Some((house.id, pos, start));
            }
        }
        None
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
            exit_pos: None,
            bed_count: 2,
            doors: HashMap::new(),
            guild_id: None,
            paid_until: 0,
            warnings: 0,
            new_owner: -1,
            transfer_status: 0,
            beds: vec![
                HouseBed {
                    position: Position {
                        x: 101,
                        y: 100,
                        z: 7,
                    },
                    sleeper_guid: 0,
                    sleep_start: 0,
                },
                HouseBed {
                    position: Position {
                        x: 102,
                        y: 100,
                        z: 7,
                    },
                    sleeper_guid: 0,
                    sleep_start: 0,
                },
            ],
            guest_list: AccessList::default(),
            subowner_list: AccessList::default(),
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
    fn bed_sleep_wake() {
        let mut house = make_house(1, 100, 500);
        house.guest_list.set_text("alice");

        let bed_pos = Position {
            x: 101,
            y: 100,
            z: 7,
        };

        // Owner pode dormir
        assert!(house.sleep_in_bed(bed_pos, 100, "owner", 1000).is_ok());

        // Bed ocupada
        assert_eq!(
            house.sleep_in_bed(bed_pos, 0, "alice", 1000),
            Err("This bed is already occupied.")
        );

        // Não convidado não pode dormir
        let bed_pos2 = Position {
            x: 102,
            y: 100,
            z: 7,
        };
        assert_eq!(
            house.sleep_in_bed(bed_pos2, 0, "charlie", 1000),
            Err("You are not invited to this house.")
        );

        // Guest pode dormir em bed vazia
        assert!(house.sleep_in_bed(bed_pos2, 0, "alice", 2000).is_ok());

        // Wake retorna posição e start tick
        let result = house.wake_from_bed(100);
        assert!(result.is_some());
        let (pos, start) = result.unwrap();
        assert_eq!(pos, bed_pos);
        assert_eq!(start, 1000);

        // Bed agora está livre
        assert_eq!(house.get_bed_by_position(bed_pos).unwrap().sleeper_guid, 0);
    }

    #[test]
    fn change_owner_clears_lists_and_beds() {
        let mut system = HouseSystem::new();
        let mut house = make_house(1, 100, 500);
        house.guest_list.set_text("alice");
        house.beds[0].sleeper_guid = 200;
        house.beds[0].sleep_start = 500;
        system.houses.insert(1, house);

        let result = system.change_owner(1, 300).unwrap();
        assert_eq!(result.old_owner, 100);
        assert_eq!(result.new_owner, 300);

        let house = system.get_house(1).unwrap();
        assert_eq!(house.owner_guid, 300);
        assert!(!house.is_invited(0, "alice")); // lists cleared
        assert_eq!(house.beds[0].sleeper_guid, 0); // beds cleared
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

    #[test]
    fn rent_warnings_and_loss() {
        let mut system = HouseSystem::new();
        let mut house = make_house(1, 100, 500);
        house.paid_until = 0; // não pago
        system.houses.insert(1, house);

        // Gerar warnings até 7
        for i in 0..7 {
            let actions = system.rent_payment_failed(1);
            assert!(!actions.is_empty());
            assert_eq!(system.get_house(1).unwrap().warnings, i + 1);
        }

        // Com 7 warnings, rent check deve perder a casa
        let actions = system.process_rent_check(1000);
        let has_lost = actions
            .iter()
            .any(|a| matches!(a, HouseAction::HouseLost { .. }));
        assert!(has_lost);
        assert_eq!(system.get_house(1).unwrap().owner_guid, 0);
    }

    #[test]
    fn confirm_rent_paid_updates_paid_until() {
        let mut system = HouseSystem::new();
        let house = make_house(1, 100, 500);
        system.houses.insert(1, house);

        let now = 1_700_000_000u32;
        let actions = system.confirm_rent_paid(1, now);
        assert!(!actions.is_empty());

        let house = system.get_house(1).unwrap();
        assert_eq!(house.paid_until, now + 30 * 24 * 60 * 60);
        assert_eq!(house.warnings, 0);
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
    fn test_house_system_set_owner_guid() {
        let mut system = HouseSystem::new();
        system.houses.insert(1, make_house(1, 100, 500));

        assert!(system.set_owner_guid(1, 999));
        assert_eq!(system.get_house(1).unwrap().owner_guid, 999);

        // House nao existe
        assert!(!system.set_owner_guid(99, 1));
    }

    #[test]
    fn test_house_system_register_bed_no_duplicates() {
        let mut system = HouseSystem::new();
        let mut h = make_house(1, 100, 500);
        h.beds.clear();
        system.houses.insert(1, h);

        let pos = Position::new(50, 50, 7);
        system.register_bed(1, pos);
        system.register_bed(1, pos); // duplicado
        system.register_bed(99, pos); // house inexistente — no-op

        assert_eq!(system.get_house(1).unwrap().beds.len(), 1);
    }

    #[test]
    fn test_house_system_change_owner_to_zero_clears() {
        let mut system = HouseSystem::new();
        let mut h = make_house(1, 100, 500);
        h.guest_list.set_text("alice");
        system.houses.insert(1, h);

        let result = system.change_owner(1, 0).unwrap();
        assert_eq!(result.old_owner, 100);
        assert_eq!(result.new_owner, 0);

        // Deve ter ClearOwner action.
        let has_clear = result.actions.iter().any(|a| matches!(a, HouseAction::ClearOwner { .. }));
        assert!(has_clear);

        // Deve ter TransferToDepot.
        let has_xfer = result.actions.iter().any(|a| matches!(a, HouseAction::TransferToDepot { .. }));
        assert!(has_xfer);

        let house = system.get_house(1).unwrap();
        assert_eq!(house.owner_guid, 0);
        assert!(!house.is_invited(0, "alice"));
    }

    #[test]
    fn test_house_system_change_owner_unowned_no_transfer() {
        let mut system = HouseSystem::new();
        system.houses.insert(1, make_house(1, 0, 500));

        let result = system.change_owner(1, 100).unwrap();
        assert_eq!(result.old_owner, 0);

        // Sem owner antes => sem TransferToDepot.
        let has_xfer = result.actions.iter().any(|a| matches!(a, HouseAction::TransferToDepot { .. }));
        assert!(!has_xfer);
    }

    #[test]
    fn test_house_system_change_owner_house_not_found() {
        let mut system = HouseSystem::new();
        let result = system.change_owner(99, 100);
        assert!(result.is_err());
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
    fn test_house_bed_position_lookup() {
        let mut house = make_house(1, 100, 500);
        let new_pos = Position::new(200, 200, 7);
        house.beds.push(HouseBed {
            position: new_pos,
            sleeper_guid: 0,
            sleep_start: 0,
        });
        assert!(house.get_bed_by_position(new_pos).is_some());
        assert!(house
            .get_bed_by_position(Position::new(999, 999, 7))
            .is_none());
    }

    #[test]
    fn test_house_get_bed_by_position_mut_updates() {
        let mut house = make_house(1, 100, 500);
        let bed_pos = Position::new(101, 100, 7);
        let bed = house.get_bed_by_position_mut(bed_pos).unwrap();
        bed.sleeper_guid = 42;
        bed.sleep_start = 1000;
        // Verificar via leitura
        let bed = house.get_bed_by_position(bed_pos).unwrap();
        assert_eq!(bed.sleeper_guid, 42);
        assert_eq!(bed.sleep_start, 1000);
    }

    #[test]
    fn test_house_sleep_no_bed_at_position_returns_err() {
        let mut house = make_house(1, 100, 500);
        let no_bed_pos = Position::new(500, 500, 7);
        let result = house.sleep_in_bed(no_bed_pos, 100, "owner", 1000);
        assert_eq!(result, Err("There is no bed here."));
    }

    #[test]
    fn test_house_get_sleepers_returns_only_occupied() {
        let mut house = make_house(1, 100, 500);
        house.beds[0].sleeper_guid = 42;
        // Bed[1] continua vazia
        let sleepers = house.get_sleepers();
        assert_eq!(sleepers.len(), 1);
        assert_eq!(sleepers[0], 42);
    }

    #[test]
    fn test_house_wake_from_bed_unknown_player_returns_none() {
        let mut house = make_house(1, 100, 500);
        // Nenhum bed ocupado
        assert!(house.wake_from_bed(999).is_none());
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
    fn test_house_system_sleep_in_bed_unknown_house_err() {
        let mut system = HouseSystem::new();
        let result = system.sleep_in_bed(99, Position::new(0, 0, 0), 100, "owner", 0);
        assert_eq!(result, Err("House not found."));
    }

    #[test]
    fn test_house_system_wake_from_bed_searches_all_houses() {
        let mut system = HouseSystem::new();
        let mut h1 = make_house(1, 100, 500);
        let mut h2 = make_house(2, 200, 500);
        let bed_pos = Position::new(300, 300, 7);
        h2.beds.push(HouseBed {
            position: bed_pos,
            sleeper_guid: 555,
            sleep_start: 5000,
        });
        // h1 sem ninguem dormindo, h2 com player 555
        h1.beds[0].sleeper_guid = 0;
        system.houses.insert(1, h1);
        system.houses.insert(2, h2);

        let result = system.wake_from_bed(555);
        assert!(result.is_some());
        let (house_id, pos, start) = result.unwrap();
        assert_eq!(house_id, 2);
        assert_eq!(pos, bed_pos);
        assert_eq!(start, 5000);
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
    fn test_house_system_confirm_rent_paid_unknown_house_no_actions() {
        let mut system = HouseSystem::new();
        let actions = system.confirm_rent_paid(99, 1_700_000_000);
        assert!(actions.is_empty());
    }

    #[test]
    fn test_house_system_rent_payment_failed_unknown_house_no_actions() {
        let mut system = HouseSystem::new();
        let actions = system.rent_payment_failed(99);
        assert!(actions.is_empty());
    }

    #[test]
    fn test_house_system_process_rent_check_skips_unowned_houses() {
        let mut system = HouseSystem::new();
        // Casa sem dono
        system.houses.insert(1, make_house(1, 0, 500));
        let actions = system.process_rent_check(1_700_000_000);
        assert!(actions.is_empty());
    }

    #[test]
    fn test_house_system_process_rent_check_skips_zero_rent() {
        let mut system = HouseSystem::new();
        // Casa sem rent (rent=0)
        system.houses.insert(1, make_house(1, 100, 0));
        let actions = system.process_rent_check(1_700_000_000);
        assert!(actions.is_empty());
    }

    #[test]
    fn test_house_system_process_rent_check_skips_paid_houses() {
        let mut system = HouseSystem::new();
        let mut h = make_house(1, 100, 500);
        // Pago ate 1_800_000_000 — futuro
        h.paid_until = 1_800_000_000;
        system.houses.insert(1, h);
        let actions = system.process_rent_check(1_700_000_000);
        assert!(actions.is_empty());
    }

    #[test]
    fn test_house_system_process_rent_check_emits_rent_paid_action() {
        let mut system = HouseSystem::new();
        let mut h = make_house(1, 100, 500);
        h.paid_until = 0; // unpaid
        system.houses.insert(1, h);
        let actions = system.process_rent_check(1_700_000_000);
        // Deve emitir RentPaid action (cobranca solicitada)
        assert!(actions
            .iter()
            .any(|a| matches!(a, HouseAction::RentPaid { .. })));
    }

    #[test]
    fn test_house_action_clone() {
        let action = HouseAction::SaveOwner {
            house_id: 1,
            owner_guid: 100,
        };
        let cloned = action.clone();
        if let HouseAction::SaveOwner {
            house_id,
            owner_guid,
        } = cloned
        {
            assert_eq!(house_id, 1);
            assert_eq!(owner_guid, 100);
        } else {
            panic!("expected SaveOwner");
        }
    }

    #[test]
    fn test_ownership_change_result_struct() {
        let result = OwnershipChangeResult {
            old_owner: 1,
            new_owner: 2,
            actions: vec![HouseAction::ClearOwner { house_id: 1 }],
        };
        assert_eq!(result.old_owner, 1);
        assert_eq!(result.new_owner, 2);
        assert_eq!(result.actions.len(), 1);
    }

    #[test]
    fn test_house_system_register_bed_unknown_house_noop() {
        let mut system = HouseSystem::new();
        // House 99 nao existe — nao deve panic
        system.register_bed(99, Position::new(50, 50, 7));
        assert!(system.get_house(99).is_none());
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
    fn test_constants_match_canary() {
        // GUEST_LIST e SUBOWNER_LIST correspondem aos valores C++
        assert_eq!(GUEST_LIST, 0x100);
        assert_eq!(SUBOWNER_LIST, 0x101);
    }

    #[test]
    fn test_house_sleep_persists_sleeper_guid() {
        let mut house = make_house(1, 100, 500);
        let bed_pos = Position::new(101, 100, 7);
        assert!(house.sleep_in_bed(bed_pos, 100, "owner", 9999).is_ok());
        assert_eq!(
            house.get_bed_by_position(bed_pos).unwrap().sleeper_guid,
            100
        );
        assert_eq!(
            house.get_bed_by_position(bed_pos).unwrap().sleep_start,
            9999
        );
    }

    #[test]
    fn test_house_wake_correct_bed_when_multiple_sleepers() {
        let mut house = make_house(1, 100, 500);
        // Bed 0 tem player 100, bed 1 tem player 200
        house.beds[0].sleeper_guid = 100;
        house.beds[0].sleep_start = 1000;
        house.beds[1].sleeper_guid = 200;
        house.beds[1].sleep_start = 2000;

        let (pos, start) = house.wake_from_bed(200).unwrap();
        assert_eq!(pos, house.beds[1].position);
        assert_eq!(start, 2000);
        // Bed do player 100 nao foi tocada
        assert_eq!(house.beds[0].sleeper_guid, 100);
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

    /// BUG #2: rent_period é respeitado em confirm_rent_paid e
    /// process_rent_check (não hardcoded 30 dias).
    #[test]
    fn test_bug2_confirm_rent_paid_respects_weekly_period() {
        let mut system = HouseSystem::new();
        system.rent_period = RentPeriod::Weekly;
        system.houses.insert(1, make_house(1, 100, 500));

        let now = 1_700_000_000u32;
        system.confirm_rent_paid(1, now);
        let house = system.get_house(1).unwrap();
        assert_eq!(
            house.paid_until,
            now + 7 * 24 * 60 * 60,
            "Weekly = 7 dias, não 30"
        );
    }

    /// BUG #2: rent_period Never desativa todo o sistema de cobrança.
    #[test]
    fn test_bug2_rent_period_never_skips_all() {
        let mut system = HouseSystem::new();
        system.rent_period = RentPeriod::Never;
        let mut h = make_house(1, 100, 500);
        h.paid_until = 0;
        system.houses.insert(1, h);

        let actions = system.process_rent_check(1_700_000_000);
        assert!(
            actions.is_empty(),
            "Never deve retornar vazio (C++ Houses::payHouses early-return)"
        );

        // confirm_rent_paid também é no-op em Never
        let actions = system.confirm_rent_paid(1, 1_700_000_000);
        assert!(actions.is_empty());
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

    /// BUG #3: Inactivity eviction quando last_login passa do threshold.
    #[test]
    fn test_bug3_inactivity_evicts_house() {
        let mut system = HouseSystem::new();
        system.rent_period = RentPeriod::Monthly;
        system.lose_after_inactivity_days = 14;

        let mut h = make_house(1, 100, 500);
        h.paid_until = 2_000_000_000; // muito futuro — rent não dispararia
        system.houses.insert(1, h);

        let now = 1_700_000_000u32;
        // Owner não loga há 30 dias
        let mut last_logins = HashMap::new();
        last_logins.insert(100u32, now - 30 * 24 * 60 * 60);

        let actions = system.process_rent_check_with_inactivity(now, &last_logins);

        let lost = actions
            .iter()
            .any(|a| matches!(a, HouseAction::HouseLost { old_owner: 100, .. }));
        assert!(lost, "Casa deve ser perdida por inatividade (30d > 14d)");

        // Casa agora sem dono
        assert_eq!(system.get_house(1).unwrap().owner_guid, 0);
    }

    /// BUG #3: Owner ativo não perde casa.
    #[test]
    fn test_bug3_active_owner_keeps_house() {
        let mut system = HouseSystem::new();
        system.rent_period = RentPeriod::Monthly;
        system.lose_after_inactivity_days = 14;

        let mut h = make_house(1, 100, 500);
        h.paid_until = 2_000_000_000;
        system.houses.insert(1, h);

        let now = 1_700_000_000u32;
        let mut last_logins = HashMap::new();
        last_logins.insert(100u32, now - 24 * 60 * 60); // ontem

        let actions = system.process_rent_check_with_inactivity(now, &last_logins);
        let lost = actions
            .iter()
            .any(|a| matches!(a, HouseAction::HouseLost { .. }));
        assert!(!lost);
        assert_eq!(system.get_house(1).unwrap().owner_guid, 100);
    }

    /// BUG #3: lose_after_inactivity_days = 0 desativa eviction.
    #[test]
    fn test_bug3_inactivity_disabled_when_zero() {
        let mut system = HouseSystem::new();
        system.rent_period = RentPeriod::Monthly;
        system.lose_after_inactivity_days = 0;

        let mut h = make_house(1, 100, 500);
        h.paid_until = 2_000_000_000;
        system.houses.insert(1, h);

        let now = 1_700_000_000u32;
        let mut last_logins = HashMap::new();
        last_logins.insert(100u32, now - 365 * 24 * 60 * 60);

        let actions = system.process_rent_check_with_inactivity(now, &last_logins);
        let lost = actions
            .iter()
            .any(|a| matches!(a, HouseAction::HouseLost { .. }));
        assert!(!lost, "Threshold 0 desabilita eviction");
    }

    /// BUG #4: ao adquirir house, paid_until = current_time + período
    /// (concede primeiro ciclo livre, mirror C++ House::setOwner).
    #[test]
    fn test_bug4_change_owner_grants_first_cycle_free() {
        let mut system = HouseSystem::new();
        system.rent_period = RentPeriod::Monthly;
        let h = make_house(1, 0, 500); // unowned
        system.houses.insert(1, h);

        let now = 1_700_000_000u32;
        let result = system.change_owner_at(1, 200, now).unwrap();
        assert_eq!(result.new_owner, 200);

        let house = system.get_house(1).unwrap();
        assert_eq!(
            house.paid_until,
            now + 30 * 24 * 60 * 60,
            "Novo dono recebe 30 dias grátis (Monthly)"
        );
    }

    /// BUG #4: ao perder house (new_owner = 0), paid_until volta a 0.
    #[test]
    fn test_bug4_change_owner_to_zero_resets_paid_until() {
        let mut system = HouseSystem::new();
        system.rent_period = RentPeriod::Monthly;
        let mut h = make_house(1, 100, 500);
        h.paid_until = 9_999_999;
        system.houses.insert(1, h);

        let now = 1_700_000_000u32;
        let _ = system.change_owner_at(1, 0, now).unwrap();

        let house = system.get_house(1).unwrap();
        assert_eq!(house.paid_until, 0, "House sem dono = paid_until 0");
    }

    /// BUG #4: rent_period Never => paid_until 0 mesmo com novo dono.
    #[test]
    fn test_bug4_change_owner_with_never_period_zero_paid_until() {
        let mut system = HouseSystem::new();
        system.rent_period = RentPeriod::Never;
        system.houses.insert(1, make_house(1, 0, 500));

        let now = 1_700_000_000u32;
        let _ = system.change_owner_at(1, 200, now).unwrap();
        assert_eq!(system.get_house(1).unwrap().paid_until, 0);
    }

    /// BUG #5: TransferToDepot agora usa fallback_owner_guid (não owner_guid),
    /// sinalizando que o handler resolve item.owner_id per-item.
    /// Mirror C++ House::transferToDepot (house.cpp:307-374).
    #[test]
    fn test_bug5_transfer_to_depot_uses_fallback_owner_field() {
        let mut system = HouseSystem::new();
        let mut h = make_house(1, 100, 500);
        h.guest_list.set_text("alice");
        system.houses.insert(1, h);

        let now = 1_700_000_000u32;
        let result = system.change_owner_at(1, 0, now).unwrap();

        let xfer = result.actions.iter().find_map(|a| match a {
            HouseAction::TransferToDepot {
                fallback_owner_guid,
                house_id,
            } => Some((*fallback_owner_guid, *house_id)),
            _ => None,
        });
        assert!(xfer.is_some(), "Deve emitir TransferToDepot");
        let (fallback, hid) = xfer.unwrap();
        assert_eq!(fallback, 100, "fallback_owner = ex-owner");
        assert_eq!(hid, 1);
    }

    // ════════════════════════════════════════════════════════════════════
    // Sessao 71 — `HouseSystem::apply_xml_overrides`
    // Wires `houses.xml` `<house exit_x exit_y exit_z>` into `house.exit_pos`.
    // ════════════════════════════════════════════════════════════════════

    use crate::io::xml::HouseXmlEntry;

    fn xml_entry(id: u32, exit: Option<Position>) -> HouseXmlEntry {
        HouseXmlEntry {
            id,
            name: format!("XmlHouse{}", id),
            entry_position: None,
            exit_position: exit,
            rent: 0,
            town_id: 0,
            size: 0,
            beds: 0,
            guildhall: false,
            client_id: 0,
        }
    }

    #[test]
    fn test_session71_apply_xml_overrides_sets_exit_pos_when_present() {
        let mut system = HouseSystem::new();
        system.houses.insert(1, make_house(1, 0, 500));
        // Sanity: exit_pos starts None.
        assert_eq!(system.get_house(1).unwrap().exit_pos, None);

        let entries = vec![xml_entry(1, Some(Position::new(150, 75, 7)))];
        let (applied, missing) = system.apply_xml_overrides(entries);

        assert_eq!(applied, 1);
        assert!(missing.is_empty());
        assert_eq!(
            system.get_house(1).unwrap().exit_pos,
            Some(Position::new(150, 75, 7))
        );
    }

    #[test]
    fn test_session71_apply_xml_overrides_skips_entries_without_exit_attrs() {
        let mut system = HouseSystem::new();
        system.houses.insert(1, make_house(1, 0, 500));

        let entries = vec![xml_entry(1, None)];
        let (applied, missing) = system.apply_xml_overrides(entries);

        assert_eq!(applied, 0, "no exit attrs → no override applied");
        assert!(missing.is_empty(), "house id IS in DB, just no exit attrs");
        assert_eq!(system.get_house(1).unwrap().exit_pos, None);
    }

    #[test]
    fn test_session71_apply_xml_overrides_records_missing_house_ids() {
        let mut system = HouseSystem::new();
        system.houses.insert(1, make_house(1, 0, 500));

        // id=999 is in XML but not in DB; should be reported in `missing`.
        let entries = vec![
            xml_entry(1, Some(Position::new(10, 20, 7))),
            xml_entry(999, Some(Position::new(50, 60, 7))),
        ];
        let (applied, missing) = system.apply_xml_overrides(entries);

        assert_eq!(applied, 1);
        assert_eq!(missing, vec![999]);
        // The known house got the override, no panic.
        assert_eq!(
            system.get_house(1).unwrap().exit_pos,
            Some(Position::new(10, 20, 7))
        );
    }

    #[test]
    fn test_session71_apply_xml_overrides_overwrites_previous_value() {
        let mut system = HouseSystem::new();
        let mut h = make_house(1, 0, 500);
        h.exit_pos = Some(Position::new(1, 1, 1));
        system.houses.insert(1, h);

        let entries = vec![xml_entry(1, Some(Position::new(99, 99, 7)))];
        let (applied, _) = system.apply_xml_overrides(entries);

        assert_eq!(applied, 1);
        assert_eq!(
            system.get_house(1).unwrap().exit_pos,
            Some(Position::new(99, 99, 7)),
            "later XML override wins (mirror C++ setExitPos)"
        );
    }

    #[test]
    fn test_session71_apply_xml_overrides_empty_entries_is_noop() {
        let mut system = HouseSystem::new();
        system.houses.insert(1, make_house(1, 0, 500));

        let (applied, missing) = system.apply_xml_overrides(Vec::new());

        assert_eq!(applied, 0);
        assert!(missing.is_empty());
        assert_eq!(system.get_house(1).unwrap().exit_pos, None);
    }

    #[test]
    fn test_session71_house_default_exit_pos_is_none() {
        let h = make_house(1, 0, 500);
        assert_eq!(h.exit_pos, None);
    }
}
