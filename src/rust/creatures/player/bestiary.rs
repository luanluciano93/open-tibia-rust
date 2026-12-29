//! Bestiary, bosstiary and charms of one player.
//!
//! The kills are storages, as in C++ (`STORAGEVALUE_BESTIARYKILLCOUNT` + race);
//! the rest lives in `PlayerBestiary` and is saved in `player_charms` and
//! `player_bosstiary`. What the client asks for is in `game/bestiary.rs` and
//! `game/bosstiary.rs`.

use crate::creatures::monster::monster::{BossRarity, MonsterType, MONSTER_TYPES};
use crate::creatures::player::player::Player;
use crate::enums::combat::CombatType;
use std::collections::HashMap;
use std::sync::{OnceLock, PoisonError, RwLock};

const KILL_STORAGE: i32 = 61_305_000;
pub const MAX_CHARM_TIER: u8 = 3;
pub const CHARM_COUNT: u8 = 25;
/// Entries C++ writes in the `charms` blob: `enum_count<charmRune_t>() + 1`.
const CHARM_BLOB_ENTRIES: u8 = 27;

/// Charm rune types. Discriminants match C++ `charmRune_t` enum
/// (`creatures/creatures_definitions.hpp:403`). Variants 19-24 were added in
/// the winter-update-2025 expansion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum CharmType {
    /// CHARM_MAJOR_WOUND
    Wound = 0,
    /// CHARM_MAJOR_ENFLAME
    Enflame = 1,
    /// CHARM_MAJOR_POISON
    Poison = 2,
    /// CHARM_MAJOR_FREEZE
    Freeze = 3,
    /// CHARM_MAJOR_ZAP
    Zap = 4,
    /// CHARM_MAJOR_CURSE
    Curse = 5,
    /// CHARM_MINOR_CRIPPLE
    Cripple = 6,
    /// CHARM_MAJOR_PARRY
    Parry = 7,
    /// CHARM_MAJOR_DODGE
    Dodge = 8,
    /// CHARM_MINOR_ADRENALINEBURST
    Adrenaline = 9,
    /// CHARM_MINOR_NUMB
    Numb = 10,
    /// CHARM_MINOR_CLEANSE
    Cleanse = 11,
    /// CHARM_MINOR_BLESS
    Bless = 12,
    /// CHARM_MINOR_SCAVENGE
    Scavenge = 13,
    /// CHARM_MINOR_GUT
    Gut = 14,
    /// CHARM_MAJOR_LOWBLOW
    LowBlow = 15,
    /// CHARM_MAJOR_DIVINEWRATH
    DivineWrath = 16,
    /// CHARM_MINOR_VAMPIRIC
    VoidsBane = 17,
    /// CHARM_MINOR_VOIDSCALL
    Carnage = 18,
    /// CHARM_MAJOR_SAVAGEBLOW (winter-update-2025)
    SavageBlow = 19,
    /// CHARM_MINOR_FATALHOLD (winter-update-2025)
    FatalHold = 20,
    /// CHARM_MINOR_VOIDINVERSION (winter-update-2025)
    VoidInversion = 21,
    /// CHARM_MAJOR_CARNAGE (winter-update-2025)
    CarnageMajor = 22,
    /// CHARM_MAJOR_OVERPOWER (winter-update-2025)
    Overpower = 23,
    /// CHARM_MAJOR_OVERFLUX (winter-update-2025)
    Overflux = 24,
}

impl CharmType {
    /// Map a u8 value to the corresponding `CharmType`.
    /// Returns `None` for unknown discriminants.
    pub fn from_u8(value: u8) -> Option<Self> {
        Some(match value {
            0 => CharmType::Wound,
            1 => CharmType::Enflame,
            2 => CharmType::Poison,
            3 => CharmType::Freeze,
            4 => CharmType::Zap,
            5 => CharmType::Curse,
            6 => CharmType::Cripple,
            7 => CharmType::Parry,
            8 => CharmType::Dodge,
            9 => CharmType::Adrenaline,
            10 => CharmType::Numb,
            11 => CharmType::Cleanse,
            12 => CharmType::Bless,
            13 => CharmType::Scavenge,
            14 => CharmType::Gut,
            15 => CharmType::LowBlow,
            16 => CharmType::DivineWrath,
            17 => CharmType::VoidsBane,
            18 => CharmType::Carnage,
            19 => CharmType::SavageBlow,
            20 => CharmType::FatalHold,
            21 => CharmType::VoidInversion,
            22 => CharmType::CarnageMajor,
            23 => CharmType::Overpower,
            24 => CharmType::Overflux,
            _ => return None,
        })
    }
}

/// Charm combat category.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CharmCategory {
    Offensive,
    Defensive,
    Passive,
}

/// Charm definition.
#[derive(Debug, Clone, PartialEq)]
pub struct CharmDef {
    pub id: u8,
    pub charm_type: CharmType,
    pub name: &'static str,
    pub description: &'static str,
    pub category: CharmCategory,
    /// Chance per tier bought (1 to 3), in percent. Read it with
    /// [`PlayerBestiary::charm_chance`], which answers 0 for a locked charm.
    pub chance: [f64; 3],
    pub percent: f64,
    pub damage_type: CombatType,
    pub effect: u16,
    /// Sent as a cancel message when the charm triggers.
    pub cancel_message: &'static str,
    /// Whether the damage text carries "(name charm)".
    pub log_message: bool,
    /// true = CHARM_MAJOR (uses charm points), false = CHARM_MINOR (uses minor echoes).
    /// Maps to C++ `charmCategory_t`: CHARM_MAJOR vs CHARM_MINOR.
    pub major: bool,
    /// Cost per tier \[tier0_unlock, tier1_upgrade, tier2_upgrade\].
    /// From `data/scripts/systems/bestiary_charms.lua`.
    pub points_per_tier: [u16; 3],
}

/// The charm with that id, with what the scripts changed in it.
pub fn charm_def(id: u8) -> Option<&'static CharmDef> {
    let index = usize::from(id);
    let scripted = SCRIPTED_CHARMS
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .get(index)
        .copied()
        .flatten();
    scripted.or_else(|| CHARM_DEFS.get(index))
}

static SCRIPTED_CHARMS: RwLock<[Option<&'static CharmDef>; CHARM_COUNT as usize]> =
    RwLock::new([None; CHARM_COUNT as usize]);

/// Lua `Charm:<field>(value)`. False for an unknown charm.
pub fn edit_charm(id: u8, edit: impl FnOnce(&mut CharmDef)) -> bool {
    let Some(current) = charm_def(id) else {
        return false;
    };
    let mut changed = current.clone();
    edit(&mut changed);
    if changed != *current {
        // Charms are shared as 'static; the few that a script changes at start stay.
        SCRIPTED_CHARMS
            .write()
            .unwrap_or_else(PoisonError::into_inner)[usize::from(id)] =
            Some(Box::leak(Box::new(changed)));
    }
    true
}

/// The registered creatures by race id.
pub struct RaceIndex {
    /// Bestiary entries, C++ `Game::getBestiaryList`.
    pub creatures: Vec<&'static MonsterType>,
    /// Bosstiary entries, C++ `IOBosstiary::getBosstiaryMap`.
    pub bosses: Vec<&'static MonsterType>,
}

impl RaceIndex {
    fn find(list: &[&'static MonsterType], race_id: u16) -> Option<&'static MonsterType> {
        let index = list.binary_search_by_key(&race_id, |monster| monster.race_id);
        index.ok().map(|index| list[index])
    }

    pub fn creature(&self, race_id: u16) -> Option<&'static MonsterType> {
        Self::find(&self.creatures, race_id)
    }

    pub fn boss(&self, race_id: u16) -> Option<&'static MonsterType> {
        Self::find(&self.bosses, race_id)
    }
}

/// Empty until the monsters are loaded.
pub fn race_index() -> &'static RaceIndex {
    static INDEX: OnceLock<RaceIndex> = OnceLock::new();
    static EMPTY: RaceIndex = RaceIndex { creatures: Vec::new(), bosses: Vec::new() };
    let Some(types) = MONSTER_TYPES.get() else {
        return &EMPTY;
    };
    INDEX.get_or_init(|| {
        let mut all: Vec<_> = types.values().collect();
        all.sort_by(|a, b| (a.race_id, &a.name).cmp(&(b.race_id, &b.name)));
        let (mut bosses, mut creatures): (Vec<_>, Vec<_>) =
            all.into_iter().partition(|monster| monster.unlocks.boss.is_some());
        creatures.retain(|monster| monster.in_bestiary);
        creatures.dedup_by_key(|monster| monster.race_id);
        bosses.retain(|monster| monster.race_id != 0);
        bosses.dedup_by_key(|monster| monster.race_id);
        RaceIndex { creatures, bosses }
    })
}

/// 1 to 4: how much of the entry `kills` show. C++ `IOBestiary::getKillStatus`.
pub fn kill_status(monster: &MonsterType, kills: u32) -> u8 {
    let unlocks = &monster.unlocks;
    1 + [unlocks.first, unlocks.second, unlocks.to_kill]
        .iter()
        .take_while(|&&needed| kills >= u32::from(needed))
        .count() as u8
}

/// Kills and points of each bosstiary level.
pub fn boss_levels(rarity: BossRarity) -> [(u32, u32); 3] {
    match rarity {
        BossRarity::Bane => [(25, 5), (100, 15), (300, 30)],
        BossRarity::Archfoe => [(5, 10), (20, 30), (60, 60)],
        BossRarity::Nemesis => [(1, 10), (3, 30), (5, 60)],
    }
}

/// 0 to 3. C++ `IOBosstiary::getBossCurrentLevel`.
pub fn boss_level(rarity: BossRarity, kills: u32) -> u8 {
    boss_levels(rarity).iter().filter(|(needed, _)| kills >= *needed).count() as u8
}

/// Loot bonus of the points. C++ `IOBosstiary::calculateLootBonus`.
pub fn boss_loot_bonus(points: u32) -> u16 {
    match points {
        0..=250 => (25 + points / 10) as u16,
        251..=1249 => (37.5 + f64::from(points / 20)) as u16,
        _ => {
            let steps = f64::from((points - 1250) / 5);
            (100.0 + 0.5 * ((8.0 * steps + 81.0).sqrt() - 9.0)) as u16
        }
    }
}

/// Points a loot bonus asks for. C++ `IOBosstiary::calculateBossPoints`.
pub fn boss_points_for(loot_bonus: u16) -> u32 {
    let bonus = u32::from(loot_bonus);
    match loot_bonus {
        0..=25 => 0,
        26..=50 => 10 * bonus - 250,
        51..=100 => 20 * bonus - 750,
        _ => (2.5 * f64::from(bonus * bonus) - 477.5 * f64::from(bonus) + 24_000.0) as u32,
    }
}

/// Gold to take a boss out of a slot. C++ `IOBosstiary::calculteRemoveBoss`.
pub fn boss_remove_price(remove_times: u8) -> u32 {
    match remove_times {
        0 | 1 => 0,
        times => 300_000 * u32::from(times) - 500_000,
    }
}

/// Player bestiary state.
#[derive(Debug, Clone)]
pub struct PlayerBestiary {
    pub charm_points: u32,
    pub minor_echoes: u32,
    pub max_charm_points: u32,
    pub max_minor_echoes: u32,
    pub charm_expansion: bool,
    /// Charm to the race it is on. C++ `UsedRunesBit` are the keys.
    pub active_charms: HashMap<u8, u16>,
    charm_tiers: [u8; CHARM_COUNT as usize],
    /// Bit per charm the player has. C++ `UnlockedRunesBit`.
    unlocked: u32,
    /// Races on the tracker of the client.
    pub tracker: Vec<u16>,
    pub boss_tracker: Vec<u16>,
    /// Bosses chosen for the two slots of the bosstiary.
    pub boss_slots: [u32; 2],
    pub boss_remove_times: u8,
}

impl Default for PlayerBestiary {
    fn default() -> Self {
        Self {
            charm_points: 0,
            minor_echoes: 0,
            max_charm_points: 0,
            max_minor_echoes: 0,
            charm_expansion: false,
            active_charms: HashMap::new(),
            charm_tiers: [0; CHARM_COUNT as usize],
            unlocked: 0,
            tracker: Vec::new(),
            boss_tracker: Vec::new(),
            boss_slots: [0; 2],
            boss_remove_times: 1,
        }
    }
}

/// Row of `player_charms`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CharmsRow {
    pub charm_points: u32,
    pub minor_charm_echoes: u32,
    pub max_charm_points: u32,
    pub max_minor_charm_echoes: u32,
    pub charm_expansion: bool,
    pub used_runes: i32,
    pub unlocked_runes: i32,
    pub charms: Vec<u8>,
    pub tracker: Vec<u8>,
}

/// Row of `player_bosstiary`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BosstiaryRow {
    pub slots: [i32; 2],
    pub remove_times: i32,
    pub tracker: Vec<u8>,
}

fn races_from_blob(blob: &[u8]) -> Vec<u16> {
    let mut races = Vec::new();
    for pair in blob.chunks_exact(2) {
        let race_id = u16::from_le_bytes([pair[0], pair[1]]);
        if !races.contains(&race_id) {
            races.push(race_id);
        }
    }
    races
}

fn races_to_blob(races: &[u16]) -> Vec<u8> {
    races.iter().flat_map(|race_id| race_id.to_le_bytes()).collect()
}

impl PlayerBestiary {
    /// The major and the minor charm assigned to a race.
    pub fn charms_for_race(
        &self,
        race_id: u16,
    ) -> (Option<&'static CharmDef>, Option<&'static CharmDef>) {
        let mut found = (None, None);
        if race_id == 0 {
            return found;
        }
        for (&charm_id, _) in self.active_charms.iter().filter(|(_, &race)| race == race_id) {
            match charm_def(charm_id) {
                Some(charm) if charm.major => found.0 = Some(charm),
                Some(charm) => found.1 = Some(charm),
                None => {}
            }
        }
        found
    }

    pub fn get_charm_for_race(&self, race_id: u16) -> Option<u8> {
        let (major, minor) = self.charms_for_race(race_id);
        major.or(minor).map(|charm| charm.id)
    }

    /// Whether `charm_type` is the charm assigned to a race.
    pub fn has_charm_on(&self, charm_type: CharmType, race_id: u16) -> bool {
        race_id != 0 && self.active_charms.get(&(charm_type as u8)) == Some(&race_id)
    }

    /// Chance (or strength, for the passive ones) of a charm at the tier the
    /// player bought. 0 while it is locked.
    pub fn charm_chance(&self, charm_type: CharmType) -> f64 {
        let id = charm_type as u8;
        match (charm_def(id), self.get_charm_tier(id)) {
            (Some(charm), tier @ 1..=3) => charm.chance[usize::from(tier) - 1],
            _ => 0.0,
        }
    }

    pub fn get_charm_def(&self, charm_id: u8) -> Option<&'static CharmDef> {
        charm_def(charm_id)
    }

    pub fn is_charm_unlocked(&self, charm_id: u8) -> bool {
        charm_id < CHARM_COUNT && self.unlocked & (1 << charm_id) != 0
    }

    pub fn get_charm_tier(&self, charm_id: u8) -> u8 {
        self.charm_tiers.get(usize::from(charm_id)).copied().unwrap_or(0)
    }

    /// Tier 1 or more also unlocks the charm; 0 takes it away.
    pub fn set_charm_tier(&mut self, charm_id: u8, tier: u8) {
        let Some(slot) = self.charm_tiers.get_mut(usize::from(charm_id)) else {
            return;
        };
        *slot = tier.min(MAX_CHARM_TIER);
        if tier == 0 {
            self.unlocked &= !(1 << charm_id);
            self.active_charms.remove(&charm_id);
        } else {
            self.unlocked |= 1 << charm_id;
        }
    }

    /// Lua `Player:unlockAllCharmRunes`: the tiers stay as they are.
    pub fn unlock_all_charms(&mut self) {
        self.unlocked = (1 << CHARM_COUNT) - 1;
    }

    /// Takes every charm away and gives all the points back.
    pub fn reset_charms(&mut self, promoted: bool) {
        self.active_charms.clear();
        self.charm_tiers = [0; CHARM_COUNT as usize];
        self.unlocked = 0;
        self.charm_points = self.max_charm_points;
        self.minor_echoes = if promoted { 100 } else { 0 };
        self.max_minor_echoes = self.minor_echoes;
    }

    /// Lua `Player:resetCharmsBestiary`.
    pub fn clear_charms(&mut self) {
        self.charm_points = 0;
        self.charm_expansion = false;
        self.active_charms.clear();
        self.unlocked = 0;
    }

    /// What is earned also raises the total that a reset gives back.
    pub fn change_charm_points(&mut self, amount: i64) {
        change_points(&mut self.charm_points, &mut self.max_charm_points, amount);
    }

    pub fn change_minor_echoes(&mut self, amount: i64) {
        change_points(&mut self.minor_echoes, &mut self.max_minor_echoes, amount);
    }

    pub fn charms_row(&self) -> CharmsRow {
        let mut charms = Vec::with_capacity(usize::from(CHARM_BLOB_ENTRIES) * 3);
        for id in 0..CHARM_BLOB_ENTRIES {
            let race_id = self.active_charms.get(&id).copied().unwrap_or(0);
            charms.extend_from_slice(&race_id.to_le_bytes());
            charms.push(self.get_charm_tier(id));
        }
        let used = self
            .active_charms
            .keys()
            .filter(|&&id| id < CHARM_COUNT)
            .fold(0u32, |bits, &id| bits | 1 << id);
        CharmsRow {
            charm_points: self.charm_points,
            minor_charm_echoes: self.minor_echoes,
            max_charm_points: self.max_charm_points,
            max_minor_charm_echoes: self.max_minor_echoes,
            charm_expansion: self.charm_expansion,
            used_runes: used as i32,
            unlocked_runes: self.unlocked as i32,
            charms,
            tracker: races_to_blob(&self.tracker),
        }
    }

    pub fn load_charms_row(&mut self, row: &CharmsRow) {
        self.charm_points = row.charm_points;
        self.minor_echoes = row.minor_charm_echoes;
        self.max_charm_points = row.max_charm_points;
        self.max_minor_echoes = row.max_minor_charm_echoes;
        self.charm_expansion = row.charm_expansion;
        self.unlocked = row.unlocked_runes as u32;
        self.active_charms.clear();
        for (id, entry) in (0..CHARM_COUNT).zip(row.charms.chunks_exact(3)) {
            let race_id = u16::from_le_bytes([entry[0], entry[1]]);
            self.charm_tiers[usize::from(id)] = entry[2].min(MAX_CHARM_TIER);
            if race_id != 0 && row.used_runes as u32 & (1 << id) != 0 {
                self.active_charms.insert(id, race_id);
            }
        }
        self.tracker = races_from_blob(&row.tracker);
    }

    pub fn bosstiary_row(&self) -> BosstiaryRow {
        BosstiaryRow {
            slots: self.boss_slots.map(|boss_id| boss_id as i32),
            remove_times: i32::from(self.boss_remove_times),
            tracker: races_to_blob(&self.boss_tracker),
        }
    }

    pub fn load_bosstiary_row(&mut self, row: &BosstiaryRow) {
        self.boss_slots = row.slots.map(|boss_id| boss_id.max(0) as u32);
        self.boss_remove_times = row.remove_times.clamp(0, i32::from(u8::MAX)) as u8;
        self.boss_tracker = races_from_blob(&row.tracker);
    }
}

fn change_points(points: &mut u32, max: &mut u32, amount: i64) {
    let size = amount.unsigned_abs().min(u64::from(u32::MAX)) as u32;
    if amount < 0 {
        *points = points.saturating_sub(size);
    } else {
        *points = points.saturating_add(size);
        *max = max.saturating_add(size);
    }
}

impl Player {
    /// Kills of a creature or boss. C++ `Player::getBestiaryKillCount`.
    pub fn bestiary_kills(&self, race_id: u16) -> u32 {
        self.get_storage(KILL_STORAGE + i32::from(race_id)).max(0) as u32
    }

    /// Adds to the count and returns the new one, without telling the client.
    pub fn add_bestiary_kills(&mut self, race_id: u16, amount: u32) -> u32 {
        let kills = self.bestiary_kills(race_id).saturating_add(amount).min(i32::MAX as u32);
        self.set_storage(KILL_STORAGE + i32::from(race_id), kills as i32);
        kills
    }

    /// The bestiary entry of the race is complete.
    pub fn completed_race(&self, monster: &MonsterType) -> bool {
        self.bestiary_kills(monster.race_id) >= u32::from(monster.unlocks.to_kill)
    }

    /// Charm points of every complete entry.
    fn completed_charm_points(&self) -> (u32, u32) {
        let complete = race_index().creatures.iter().filter(|monster| self.completed_race(monster));
        complete.fold((0, 0), |(count, points), monster| {
            (count + 1, points + u32::from(monster.bestiary_charm_points))
        })
    }

    /// Lua `Player:resetOldCharms`, used once when the charms got tiers.
    pub fn reset_old_charms(&mut self) {
        let (complete, mut refund) = self.completed_charm_points();
        // C++ adds the unlocked charms and the complete entries in one count.
        if self.bestiary.unlocked.count_ones() + complete == 19 {
            refund += 17_400;
        }
        refund = refund.saturating_add(self.bestiary.charm_points);
        self.bestiary.max_charm_points = refund;
        self.bestiary.charm_points = refund;
    }

    /// Moves what older versions of this server kept in other storages.
    pub fn migrate_bestiary_storages(&mut self) {
        const KILLS: i32 = 100_000;
        const BOSS_KILLS: i32 = 500_000;
        const CHARM_TIERS: i32 = 520_000;
        const ECHOES: i32 = 520_100;
        const MAX_POINTS: i32 = 520_101;
        const MAX_ECHOES: i32 = 520_102;
        const BOSS_SLOTS: i32 = 510_000;

        let races = race_index();
        for monster in races.creatures.iter().chain(&races.bosses) {
            let race = i32::from(monster.race_id);
            let old = self.storage.remove(&(KILLS + race));
            self.storage.remove(&(BOSS_KILLS + race));
            let missing = (old.unwrap_or(0).max(0) as u32)
                .saturating_sub(self.bestiary_kills(monster.race_id));
            if missing == 0 {
                continue;
            }
            let kills = self.add_bestiary_kills(monster.race_id, missing);
            if let Some(rarity) = monster.unlocks.boss {
                let earned = boss_levels(rarity)
                    .into_iter()
                    .filter(|(needed, _)| kills >= *needed && kills - missing < *needed);
                self.boss_points += earned.map(|(_, points)| u64::from(points)).sum::<u64>();
            } else if kills >= u32::from(monster.unlocks.to_kill)
                && kills - missing < u32::from(monster.unlocks.to_kill)
            {
                self.bestiary.change_charm_points(i64::from(monster.bestiary_charm_points));
            }
        }

        for id in 0..CHARM_COUNT {
            let tier = self.storage.remove(&(CHARM_TIERS + i32::from(id))).unwrap_or(0);
            if tier > 0 && self.bestiary.get_charm_tier(id) == 0 {
                self.bestiary.set_charm_tier(id, tier.min(3) as u8);
                let spent = charm_def(id).filter(|charm| charm.major).map_or(0, |charm| {
                    charm.points_per_tier.iter().take(tier as usize).map(|p| u32::from(*p)).sum()
                });
                self.bestiary.charm_points = self.bestiary.charm_points.saturating_sub(spent);
            }
        }
        let mut take = |key: i32| self.storage.remove(&key).unwrap_or(0).max(0) as u32;
        let (echoes, max_points, max_echoes) = (take(ECHOES), take(MAX_POINTS), take(MAX_ECHOES));
        let slots = [take(BOSS_SLOTS + 1), take(BOSS_SLOTS + 2)];
        for key in [BOSS_SLOTS, BOSS_SLOTS + 3, BOSS_SLOTS + 4] {
            take(key);
        }
        let bestiary = &mut self.bestiary;
        bestiary.minor_echoes = bestiary.minor_echoes.max(echoes);
        bestiary.max_minor_echoes = bestiary.max_minor_echoes.max(max_echoes).max(echoes);
        bestiary.max_charm_points = bestiary.max_charm_points.max(max_points);
        for (slot, old) in bestiary.boss_slots.iter_mut().zip(slots) {
            let known = u16::try_from(old).is_ok_and(|race_id| races.boss(race_id).is_some());
            if *slot == 0 && known {
                *slot = old;
            }
        }
    }
}

/// Hardcoded charm definitions used by combat and Cyclopedia.
/// IDs follow C++ `charmRune_t` enum (0-24) and Lua `bestiary_charms.lua`.
/// `major` maps to C++ `CHARM_MAJOR` (uses charm points) vs `CHARM_MINOR` (uses minor echoes).
/// `points_per_tier` from `data/scripts/systems/bestiary_charms.lua`.
pub static CHARM_DEFS: &[CharmDef] = &[
    // C++ CHARM_MAJOR_WOUND = 0
    CharmDef {
        id: 0, charm_type: CharmType::Wound, name: "Wound",
        description: "Triggers physical damage",
        category: CharmCategory::Offensive, chance: [5.0, 10.0, 11.0], percent: 5.0,
        damage_type: CombatType::PhysicalDamage, effect: 10,
        cancel_message: "", log_message: true,
        major: true, points_per_tier: [240, 360, 1200],
    },
    // C++ CHARM_MAJOR_ENFLAME = 1
    CharmDef {
        id: 1, charm_type: CharmType::Enflame, name: "Enflame",
        description: "Triggers fire damage",
        category: CharmCategory::Offensive, chance: [5.0, 10.0, 11.0], percent: 5.0,
        damage_type: CombatType::FireDamage, effect: 16,
        cancel_message: "", log_message: true,
        major: true, points_per_tier: [400, 600, 2000],
    },
    // C++ CHARM_MAJOR_POISON = 2
    CharmDef {
        id: 2, charm_type: CharmType::Poison, name: "Poison",
        description: "Triggers earth damage",
        category: CharmCategory::Offensive, chance: [5.0, 10.0, 11.0], percent: 5.0,
        damage_type: CombatType::EarthDamage, effect: 9,
        cancel_message: "", log_message: true,
        major: true, points_per_tier: [240, 360, 1200],
    },
    // C++ CHARM_MAJOR_FREEZE = 3
    CharmDef {
        id: 3, charm_type: CharmType::Freeze, name: "Freeze",
        description: "Triggers ice damage",
        category: CharmCategory::Offensive, chance: [5.0, 10.0, 11.0], percent: 5.0,
        damage_type: CombatType::IceDamage, effect: 44,
        cancel_message: "", log_message: true,
        major: true, points_per_tier: [320, 480, 1600],
    },
    // C++ CHARM_MAJOR_ZAP = 4
    CharmDef {
        id: 4, charm_type: CharmType::Zap, name: "Zap",
        description: "Triggers energy damage",
        category: CharmCategory::Offensive, chance: [5.0, 10.0, 11.0], percent: 5.0,
        damage_type: CombatType::EnergyDamage, effect: 12,
        cancel_message: "", log_message: true,
        major: true, points_per_tier: [320, 480, 1600],
    },
    // C++ CHARM_MAJOR_CURSE = 5
    CharmDef {
        id: 5, charm_type: CharmType::Curse, name: "Curse",
        description: "Triggers death damage",
        category: CharmCategory::Offensive, chance: [5.0, 10.0, 11.0], percent: 5.0,
        damage_type: CombatType::DeathDamage, effect: 39,
        cancel_message: "", log_message: true,
        major: true, points_per_tier: [360, 540, 1800],
    },
    // C++ CHARM_MINOR_CRIPPLE = 6
    CharmDef {
        id: 6, charm_type: CharmType::Cripple, name: "Cripple",
        description: "Reduces target speed",
        category: CharmCategory::Offensive, chance: [6.0, 9.0, 12.0], percent: 0.0,
        damage_type: CombatType::None, effect: 0,
        cancel_message: "You crippled a monster. (cripple charm)", log_message: false,
        major: false, points_per_tier: [100, 150, 225],
    },
    // C++ CHARM_MAJOR_PARRY = 7
    CharmDef {
        id: 7, charm_type: CharmType::Parry, name: "Parry",
        description: "Reflects incoming damage",
        category: CharmCategory::Defensive, chance: [5.0, 10.0, 11.0], percent: 0.0,
        damage_type: CombatType::PhysicalDamage, effect: 5,
        cancel_message: "You parried an attack. (parry charm)", log_message: false,
        major: true, points_per_tier: [400, 600, 2000],
    },
    // C++ CHARM_MAJOR_DODGE = 8
    CharmDef {
        id: 8, charm_type: CharmType::Dodge, name: "Dodge",
        description: "Chance to avoid damage",
        category: CharmCategory::Defensive, chance: [5.0, 10.0, 11.0], percent: 0.0,
        damage_type: CombatType::None, effect: 3,
        cancel_message: "You dodged an attack. (dodge charm)", log_message: false,
        major: true, points_per_tier: [240, 360, 1200],
    },
    // C++ CHARM_MINOR_ADRENALINEBURST = 9
    CharmDef {
        id: 9, charm_type: CharmType::Adrenaline, name: "Adrenaline Burst",
        description: "Speed boost on kill",
        category: CharmCategory::Defensive, chance: [6.0, 9.0, 12.0], percent: 0.0,
        damage_type: CombatType::None, effect: 0,
        cancel_message: "Your movements where bursted. (adrenaline burst charm)", log_message: false,
        major: false, points_per_tier: [100, 150, 225],
    },
    // C++ CHARM_MINOR_NUMB = 10
    CharmDef {
        id: 10, charm_type: CharmType::Numb, name: "Numb",
        description: "Paralyze resistance",
        category: CharmCategory::Defensive, chance: [6.0, 9.0, 12.0], percent: 0.0,
        damage_type: CombatType::None, effect: 0,
        cancel_message: "You numbed a monster. (numb charm)", log_message: false,
        major: false, points_per_tier: [100, 150, 225],
    },
    // C++ CHARM_MINOR_CLEANSE = 11
    CharmDef {
        id: 11, charm_type: CharmType::Cleanse, name: "Cleanse",
        description: "Remove negative conditions",
        category: CharmCategory::Defensive, chance: [6.0, 9.0, 12.0], percent: 0.0,
        damage_type: CombatType::None, effect: 0,
        cancel_message: "You purified an attack. (cleanse charm)", log_message: false,
        major: false, points_per_tier: [100, 150, 225],
    },
    // C++ CHARM_MINOR_BLESS = 12
    CharmDef {
        id: 12, charm_type: CharmType::Bless, name: "Bless",
        description: "Lower death penalty",
        category: CharmCategory::Passive, chance: [6.0, 9.0, 12.0], percent: 10.0,
        damage_type: CombatType::None, effect: 0,
        cancel_message: "", log_message: false,
        major: false, points_per_tier: [100, 150, 225],
    },
    // C++ CHARM_MINOR_SCAVENGE = 13
    CharmDef {
        id: 13, charm_type: CharmType::Scavenge, name: "Scavenge",
        description: "Bonus loot chance",
        category: CharmCategory::Passive, chance: [60.0, 90.0, 120.0], percent: 0.0,
        damage_type: CombatType::None, effect: 0,
        cancel_message: "", log_message: false,
        major: false, points_per_tier: [100, 150, 225],
    },
    // C++ CHARM_MINOR_GUT = 14
    CharmDef {
        id: 14, charm_type: CharmType::Gut, name: "Gut",
        description: "Bonus skinning products",
        category: CharmCategory::Passive, chance: [6.0, 9.0, 12.0], percent: 0.0,
        damage_type: CombatType::None, effect: 0,
        cancel_message: "", log_message: false,
        major: false, points_per_tier: [100, 150, 225],
    },
    // C++ CHARM_MAJOR_LOWBLOW = 15
    CharmDef {
        id: 15, charm_type: CharmType::LowBlow, name: "Low Blow",
        description: "Bonus critical hit chance",
        category: CharmCategory::Passive, chance: [4.0, 8.0, 9.0], percent: 0.0,
        damage_type: CombatType::None, effect: 0,
        cancel_message: "", log_message: false,
        major: true, points_per_tier: [800, 1200, 4000],
    },
    // C++ CHARM_MAJOR_DIVINEWRATH = 16
    CharmDef {
        id: 16, charm_type: CharmType::DivineWrath, name: "Divine Wrath",
        description: "Triggers holy damage",
        category: CharmCategory::Offensive, chance: [5.0, 10.0, 11.0], percent: 5.0,
        damage_type: CombatType::HolyDamage, effect: 40,
        cancel_message: "", log_message: true,
        major: true, points_per_tier: [600, 900, 3000],
    },
    // C++ CHARM_MINOR_VAMPIRIC = 17
    CharmDef {
        id: 17, charm_type: CharmType::VoidsBane, name: "Vampiric Embrace",
        description: "Adds Life Leech",
        category: CharmCategory::Passive, chance: [1.6, 2.4, 3.2], percent: 0.0,
        damage_type: CombatType::None, effect: 0,
        cancel_message: "", log_message: false,
        major: false, points_per_tier: [100, 150, 225],
    },
    // C++ CHARM_MINOR_VOIDSCALL = 18
    CharmDef {
        id: 18, charm_type: CharmType::Carnage, name: "Void's Call",
        description: "Adds Mana Leech",
        category: CharmCategory::Passive, chance: [0.8, 1.2, 1.6], percent: 0.0,
        damage_type: CombatType::None, effect: 0,
        cancel_message: "", log_message: false,
        major: false, points_per_tier: [100, 150, 225],
    },
    // C++ CHARM_MAJOR_SAVAGEBLOW = 19 (winter-update-2025)
    CharmDef {
        id: 19, charm_type: CharmType::SavageBlow, name: "Savage Blow",
        description: "Bonus critical damage on melee",
        category: CharmCategory::Passive, chance: [20.0, 40.0, 44.0], percent: 0.0,
        damage_type: CombatType::None, effect: 0,
        cancel_message: "", log_message: false,
        major: true, points_per_tier: [800, 1200, 4000],
    },
    // C++ CHARM_MINOR_FATALHOLD = 20 (winter-update-2025)
    CharmDef {
        id: 20, charm_type: CharmType::FatalHold, name: "Fatal Hold",
        description: "Roots the target on hit",
        category: CharmCategory::Passive, chance: [30.0, 45.0, 60.0], percent: 0.0,
        damage_type: CombatType::None, effect: 0,
        cancel_message: "Your enemy is not able to flee now for 30 seconds. (fatal hold charm)", log_message: false,
        major: false, points_per_tier: [100, 150, 225],
    },
    // C++ CHARM_MINOR_VOIDINVERSION = 21 (winter-update-2025)
    CharmDef {
        id: 21, charm_type: CharmType::VoidInversion, name: "Void Inversion",
        description: "Reflects mana drain",
        category: CharmCategory::Passive, chance: [20.0, 30.0, 40.0], percent: 0.0,
        damage_type: CombatType::None, effect: 0,
        cancel_message: "", log_message: false,
        major: false, points_per_tier: [100, 150, 225],
    },
    // C++ CHARM_MAJOR_CARNAGE = 22 (winter-update-2025)
    CharmDef {
        id: 22, charm_type: CharmType::CarnageMajor, name: "Carnage",
        description: "Bonus damage to wounded targets",
        category: CharmCategory::Offensive, chance: [10.0, 20.0, 22.0], percent: 15.0,
        damage_type: CombatType::NeutralDamage, effect: 0,
        cancel_message: "", log_message: true,
        major: true, points_per_tier: [600, 900, 3000],
    },
    // C++ CHARM_MAJOR_OVERPOWER = 23 (winter-update-2025)
    CharmDef {
        id: 23, charm_type: CharmType::Overpower, name: "Overpower",
        description: "Bonus damage when full HP",
        category: CharmCategory::Offensive, chance: [5.0, 10.0, 11.0], percent: 5.0,
        damage_type: CombatType::NeutralDamage, effect: 0,
        cancel_message: "", log_message: true,
        major: true, points_per_tier: [600, 900, 3000],
    },
    // C++ CHARM_MAJOR_OVERFLUX = 24 (winter-update-2025)
    CharmDef {
        id: 24, charm_type: CharmType::Overflux, name: "Overflux",
        description: "Bonus damage when full mana",
        category: CharmCategory::Offensive, chance: [5.0, 10.0, 11.0], percent: 2.5,
        damage_type: CombatType::NeutralDamage, effect: 0,
        cancel_message: "", log_message: true,
        major: true, points_per_tier: [600, 900, 3000],
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_charm_sits_at_its_id() {
        assert_eq!(CHARM_DEFS.len(), usize::from(CHARM_COUNT));
        for (id, charm) in CHARM_DEFS.iter().enumerate() {
            assert_eq!(usize::from(charm.id), id);
            assert_eq!(CharmType::from_u8(charm.id), Some(charm.charm_type));
            assert!(charm.points_per_tier.windows(2).all(|p| p[0] < p[1]), "{}", charm.name);
        }
    }

    #[test]
    fn boss_bonus_and_points_as_in_cpp() {
        for (points, bonus) in [(0, 25), (250, 50), (259, 49), (300, 52), (1249, 99), (1250, 100)] {
            assert_eq!(boss_loot_bonus(points), bonus, "{points}");
        }
        for (bonus, points) in [(25, 0), (26, 10), (50, 250), (51, 270), (100, 1250), (101, 1275)] {
            assert_eq!(boss_points_for(bonus), points, "{bonus}");
        }
        assert_eq!([0, 1, 2, 3].map(boss_remove_price), [0, 0, 100_000, 400_000]);
        assert_eq!(boss_level(BossRarity::Archfoe, 20), 2);
        assert_eq!(boss_level(BossRarity::Bane, 24), 0);
    }

    #[test]
    fn charms_survive_the_database() {
        let mut state = PlayerBestiary::default();
        state.change_charm_points(500);
        state.change_charm_points(-240);
        state.change_minor_echoes(50);
        state.set_charm_tier(0, 2);
        state.set_charm_tier(24, 1);
        state.active_charms.insert(24, 77);
        state.tracker = vec![5, 9];
        state.boss_tracker = vec![12];
        state.boss_slots = [100, 0];
        state.boss_remove_times = 4;

        let row = state.charms_row();
        assert_eq!(row.charms.len(), 81);
        assert_eq!(row.charms[..3], [0, 0, 2]);
        assert_eq!(row.charms[72..75], [77, 0, 1]);
        assert_eq!((row.used_runes, row.unlocked_runes), (1 << 24, 1 << 24 | 1));

        let mut loaded = PlayerBestiary::default();
        loaded.load_charms_row(&row);
        loaded.load_bosstiary_row(&state.bosstiary_row());
        assert_eq!(loaded.charms_row(), row);
        assert_eq!(loaded.bosstiary_row(), state.bosstiary_row());
        assert_eq!((loaded.charm_points, loaded.max_charm_points), (260, 500));
        assert!(loaded.has_charm_on(CharmType::Overflux, 77));
    }

    #[test]
    fn a_short_or_missing_blob_loads_empty() {
        let mut state = PlayerBestiary::default();
        let row = CharmsRow { used_runes: -1, charms: vec![1, 0], ..Default::default() };
        state.load_charms_row(&row);
        assert!(state.active_charms.is_empty());
    }

    #[test]
    fn reset_gives_the_points_back() {
        let mut state = PlayerBestiary::default();
        state.change_charm_points(1000);
        state.change_charm_points(-900);
        state.change_minor_echoes(300);
        state.set_charm_tier(3, 1);
        state.active_charms.insert(3, 8);
        state.reset_charms(true);
        assert_eq!((state.charm_points, state.minor_echoes, state.max_minor_echoes), (1000, 100, 100));
        assert!(!state.is_charm_unlocked(3) && state.active_charms.is_empty());
        state.reset_charms(false);
        assert_eq!(state.max_minor_echoes, 0);
    }

    #[test]
    fn one_major_and_one_minor_charm_on_a_race() {
        let mut state = PlayerBestiary::default();
        state.active_charms.extend([(0, 7), (13, 7), (1, 8)]);
        let (major, minor) = state.charms_for_race(7);
        assert_eq!((major.map(|c| c.id), minor.map(|c| c.id)), (Some(0), Some(13)));
        assert_eq!(state.charm_chance(CharmType::Wound), 0.0);
        state.set_charm_tier(0, 2);
        assert_eq!(state.charm_chance(CharmType::Wound), 10.0);
    }

    #[test]
    fn old_storages_move_to_the_new_state() {
        let mut player = Player::new(1, 1);
        for (key, value) in [(520_000, 1), (520_004, -1), (520_100, 60), (520_101, 900), (520_102, 90)] {
            player.set_storage(key, value);
        }
        player.migrate_bestiary_storages();
        assert_eq!(player.bestiary.get_charm_tier(0), 1);
        assert!(!player.bestiary.is_charm_unlocked(4));
        assert_eq!((player.bestiary.minor_echoes, player.bestiary.max_minor_echoes), (60, 90));
        assert_eq!(player.bestiary.max_charm_points, 900);
        assert!(player.storage.is_empty());
    }
}
