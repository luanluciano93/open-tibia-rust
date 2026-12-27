//! Bestiary state, thresholds, and charm helpers.
//!
//! The goal here is to keep the player-facing state close to Canary's
//! bestiary/charm rules while remaining compatible with the current Rust
//! handlers and packet builders.

use crate::creatures::monster::monster::{MonsterType, MONSTER_TYPES};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const MAX_CHARM_TIER: u8 = 3;

#[derive(Debug, Clone, Copy, Default)]
struct BestiaryMeta {
    first_unlock: u16,
    second_unlock: u16,
    to_kill: u16,
}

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
#[derive(Debug, Clone)]
pub struct CharmDef {
    pub id: u8,
    pub charm_type: CharmType,
    pub name: &'static str,
    pub description: &'static str,
    pub category: CharmCategory,
    pub chance: u8,
    pub percent: i32,
    pub points_cost: u16,
    pub damage_type: u8,
    pub effect: u16,
    /// true = CHARM_MAJOR (uses charm points), false = CHARM_MINOR (uses minor echoes).
    /// Maps to C++ `charmCategory_t`: CHARM_MAJOR vs CHARM_MINOR.
    pub major: bool,
    /// Cost per tier \[tier0_unlock, tier1_upgrade, tier2_upgrade\].
    /// From `data/scripts/systems/bestiary_charms.lua`.
    pub points_per_tier: [u16; 3],
}

/// Bestiary thresholds for a race.
#[derive(Debug, Clone, Copy)]
pub struct BestiaryThresholds {
    pub first: u32,
    pub second: u32,
    pub third: u32,
}

/// Bestiary entry for a single race.
#[derive(Debug, Clone)]
pub struct BestiaryEntry {
    pub race_id: u16,
    pub kill_count: u32,
    pub completed: bool,
}

/// Player bestiary state.
#[derive(Debug, Clone, Default)]
pub struct PlayerBestiary {
    pub entries: HashMap<u16, BestiaryEntry>,
    pub charm_points: u32,
    pub active_charms: HashMap<u8, u16>,
    pub unlocked_charms: HashSet<u8>,
    pub charm_tiers: HashMap<u8, u8>,
    /// Boss cooldowns: raceId → expires_at (unix timestamp, seconds).
    /// C++ equivalent: Player::getBossCooldown(boss_race_id).
    pub boss_cooldowns: HashMap<u16, u64>,
}

impl BestiaryThresholds {
    /// Legacy fallback thresholds by generic difficulty.
    pub fn for_difficulty(difficulty: u8) -> Self {
        match difficulty {
            0 => Self {
                first: 25,
                second: 250,
                third: 500,
            },
            1 => Self {
                first: 50,
                second: 500,
                third: 1_000,
            },
            2 => Self {
                first: 100,
                second: 1_000,
                third: 2_000,
            },
            3 => Self {
                first: 250,
                second: 2_500,
                third: 5_000,
            },
            4 => Self {
                first: 500,
                second: 5_000,
                third: 10_000,
            },
            _ => Self {
                first: 1_000,
                second: 10_000,
                third: 25_000,
            },
        }
    }

    /// Canary-compatible fallback thresholds by bestiary stars.
    pub fn for_stars(stars: u8) -> Self {
        match stars {
            0 | 1 => Self {
                first: 10,
                second: 100,
                third: 250,
            },
            2 => Self {
                first: 25,
                second: 250,
                third: 500,
            },
            3 => Self {
                first: 50,
                second: 500,
                third: 1_000,
            },
            4 => Self {
                first: 100,
                second: 1_000,
                third: 2_500,
            },
            5 => Self {
                first: 250,
                second: 2_500,
                third: 5_000,
            },
            _ => Self {
                first: 500,
                second: 5_000,
                third: 10_000,
            },
        }
    }

    pub fn for_race(race_id: u16, fallback_stars: u8) -> Self {
        if let Some(meta) = bestiary_meta_map().get(&race_id).copied() {
            if meta.to_kill > 0 {
                return Self {
                    first: u32::from(meta.first_unlock),
                    second: u32::from(meta.second_unlock),
                    third: u32::from(meta.to_kill),
                };
            }
        }

        if let Some(monster) = monster_type_by_race_id(race_id) {
            return Self::for_stars(monster.bestiary_stars);
        }

        Self::for_stars(fallback_stars)
    }

    /// Legacy fallback charm points by difficulty.
    pub fn charm_points(difficulty: u8) -> u32 {
        match difficulty {
            0 => 1,
            1 => 2,
            2 => 5,
            3 => 15,
            4 => 25,
            _ => 50,
        }
    }
}

impl PlayerBestiary {
    /// Add one kill and report the crossed milestone.
    ///
    /// Returns `(new_kill_count, threshold_crossed, charm_points_gained)`.
    /// `threshold_crossed` follows the C++ progression markers:
    /// 0 = none, 1 = first unlock, 2 = second unlock, 3 = completed.
    pub fn add_kill(&mut self, race_id: u16, difficulty: u8) -> (u32, u8, u32) {
        let thresholds = BestiaryThresholds::for_race(race_id, difficulty);

        let (old_count, new_count, was_completed);
        {
            let entry = self.entries.entry(race_id).or_insert(BestiaryEntry {
                race_id,
                kill_count: 0,
                completed: false,
            });

            old_count = entry.kill_count;
            entry.kill_count = entry.kill_count.saturating_add(1);
            new_count = entry.kill_count;
            was_completed = entry.completed;
            entry.completed = new_count >= thresholds.third;
        }

        let mut threshold_crossed = 0;
        if old_count < thresholds.first && new_count >= thresholds.first {
            threshold_crossed = 1;
        }
        if old_count < thresholds.second && new_count >= thresholds.second {
            threshold_crossed = 2;
        }

        let mut charm_gained = 0;
        if old_count < thresholds.third && new_count >= thresholds.third {
            threshold_crossed = 3;
            if !was_completed {
                charm_gained = charm_points_for_race(race_id)
                    .unwrap_or_else(|| BestiaryThresholds::charm_points(difficulty));
                self.charm_points = self.charm_points.saturating_add(charm_gained);
            }
        }

        (new_count, threshold_crossed, charm_gained)
    }

    /// Compatibility helper used by Lua and older call sites.
    pub fn add_kill_simple(&mut self, race_id: u16) {
        let fallback_stars = monster_type_by_race_id(race_id)
            .map(|monster| monster.bestiary_stars)
            .unwrap_or_default();
        let _ = self.add_kill(race_id, fallback_stars);
    }

    pub fn get_kill_count(&self, race_id: u16) -> u32 {
        self.entries
            .get(&race_id)
            .map_or(0, |entry| entry.kill_count)
    }

    /// Returns 0 for hidden races, otherwise Canary's 1..=4 level.
    pub fn get_stage(&self, race_id: u16, difficulty: u8) -> u8 {
        let kills = self.get_kill_count(race_id);
        if kills == 0 {
            return 0;
        }

        let thresholds = BestiaryThresholds::for_race(race_id, difficulty);
        if kills < thresholds.first {
            1
        } else if kills < thresholds.second {
            2
        } else if kills < thresholds.third {
            3
        } else {
            4
        }
    }

    pub fn completed_count(&self) -> usize {
        self.entries
            .values()
            .filter(|entry| entry.completed)
            .count()
    }

    pub fn tracked_races(&self) -> Vec<u16> {
        let mut races: Vec<u16> = self
            .entries
            .values()
            .filter(|entry| entry.kill_count > 0)
            .map(|entry| entry.race_id)
            .collect();
        races.sort_unstable();
        races
    }

    /// Unlock or assign a charm.
    ///
    /// `race_id == 0` is treated as the current "unlock only" compatibility
    /// path because some handlers still route action 0 through this method.
    pub fn assign_charm(&mut self, charm_id: u8, race_id: u16) -> bool {
        if self.get_charm_def(charm_id).is_none() {
            return false;
        }

        if race_id == 0 {
            return self.unlock_charm(charm_id);
        }

        if !self.is_charm_unlocked(charm_id) || !self.is_race_completed(race_id) {
            return false;
        }

        let existing_assignments = self
            .active_charms
            .iter()
            .filter(|(id, assigned_race)| **id != charm_id && **assigned_race == race_id)
            .count();
        if existing_assignments >= 2 {
            return false;
        }

        self.active_charms.insert(charm_id, race_id);
        true
    }

    pub fn remove_charm(&mut self, charm_id: u8) -> bool {
        self.active_charms.remove(&charm_id).is_some()
    }

    pub fn get_charm_for_race(&self, race_id: u16) -> Option<u8> {
        self.active_charms
            .iter()
            .filter_map(|(&charm_id, &assigned_race)| {
                (assigned_race == race_id).then_some(charm_id)
            })
            .min()
    }

    pub fn reset_all_charms(&mut self) {
        self.active_charms.clear();
    }

    pub fn completed_race_ids(&self) -> Vec<u16> {
        let mut races: Vec<u16> = self
            .entries
            .values()
            .filter(|entry| entry.completed)
            .map(|entry| entry.race_id)
            .collect();
        races.sort_unstable();
        races
    }

    pub fn stage_two_race_ids(&self) -> Vec<u16> {
        let mut races: Vec<u16> = self
            .entries
            .values()
            .filter(|entry| {
                let fallback_stars = monster_type_by_race_id(entry.race_id)
                    .map(|monster| monster.bestiary_stars)
                    .unwrap_or_default();
                let thresholds = BestiaryThresholds::for_race(entry.race_id, fallback_stars);
                entry.kill_count >= thresholds.second
            })
            .map(|entry| entry.race_id)
            .collect();
        races.sort_unstable();
        races
    }

    pub fn unlock_charm(&mut self, charm_id: u8) -> bool {
        if self.get_charm_def(charm_id).is_none() {
            return false;
        }

        let next_tier = self.get_charm_tier(charm_id).saturating_add(1);
        if next_tier > MAX_CHARM_TIER {
            return false;
        }

        self.set_charm_tier(charm_id, next_tier);
        true
    }

    pub fn is_charm_unlocked(&self, charm_id: u8) -> bool {
        self.unlocked_charms.contains(&charm_id) || self.get_charm_tier(charm_id) > 0
    }

    pub fn get_charm_tier(&self, charm_id: u8) -> u8 {
        self.charm_tiers
            .get(&charm_id)
            .copied()
            .unwrap_or_else(|| u8::from(self.unlocked_charms.contains(&charm_id)))
    }

    pub fn set_charm_tier(&mut self, charm_id: u8, tier: u8) {
        if tier == 0 {
            self.charm_tiers.remove(&charm_id);
            self.unlocked_charms.remove(&charm_id);
            self.active_charms.remove(&charm_id);
            return;
        }

        let clamped = tier.min(MAX_CHARM_TIER);
        self.charm_tiers.insert(charm_id, clamped);
        self.unlocked_charms.insert(charm_id);
    }

    pub fn total_charm_points_earned(&self) -> u32 {
        self.completed_race_ids()
            .into_iter()
            .filter_map(charm_points_for_race)
            .sum()
    }

    /// Approximation of spent charm points using the currently available cost
    /// table. The datapack has tier-specific prices, but only the base unlock
    /// cost is modeled in Rust today.
    pub fn spent_charm_points(&self) -> u32 {
        CHARM_DEFS
            .iter()
            .map(|charm| u32::from(self.get_charm_tier(charm.id)) * u32::from(charm.points_cost))
            .sum()
    }

    pub fn recompute_charm_points(&mut self) {
        let earned = self.total_charm_points_earned();
        let spent = self.spent_charm_points();
        self.charm_points = earned.saturating_sub(spent);
    }

    pub fn refresh_completion_flags(&mut self) {
        for entry in self.entries.values_mut() {
            let fallback_stars = monster_type_by_race_id(entry.race_id)
                .map(|monster| monster.bestiary_stars)
                .unwrap_or_default();
            let thresholds = BestiaryThresholds::for_race(entry.race_id, fallback_stars);
            entry.completed = entry.kill_count >= thresholds.third;
        }
    }

    pub fn roll_charm_trigger(chance: u8) -> bool {
        if chance >= 100 {
            return true;
        }
        if chance == 0 {
            return false;
        }

        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .subsec_nanos();
        (seed % 100) < u32::from(chance)
    }

    pub fn calculate_offensive_charm_damage(charm: &CharmDef, target_max_hp: i32) -> i32 {
        (target_max_hp as f64 * charm.percent as f64 / 100.0).round() as i32
    }

    pub fn calculate_defensive_charm_reflect(charm: &CharmDef, incoming_damage: i32) -> i32 {
        (incoming_damage as f64 * charm.percent as f64 / 100.0).round() as i32
    }

    pub fn get_charm_def(&self, charm_id: u8) -> Option<&'static CharmDef> {
        CHARM_DEFS.iter().find(|charm| charm.id == charm_id)
    }

    fn is_race_completed(&self, race_id: u16) -> bool {
        let Some(entry) = self.entries.get(&race_id) else {
            return false;
        };

        let fallback_stars = monster_type_by_race_id(race_id)
            .map(|monster| monster.bestiary_stars)
            .unwrap_or_default();
        let thresholds = BestiaryThresholds::for_race(race_id, fallback_stars);
        entry.kill_count >= thresholds.third
    }
}

fn monster_type_by_race_id(race_id: u16) -> Option<&'static MonsterType> {
    MONSTER_TYPES
        .get()
        .and_then(|registry| registry.values().find(|monster| monster.race_id == race_id))
}

fn charm_points_for_race(race_id: u16) -> Option<u32> {
    monster_type_by_race_id(race_id).map(|monster| u32::from(monster.bestiary_charm_points))
}

fn bestiary_meta_map() -> &'static HashMap<u16, BestiaryMeta> {
    static BESTIARY_META: OnceLock<HashMap<u16, BestiaryMeta>> = OnceLock::new();
    BESTIARY_META.get_or_init(load_bestiary_meta_map)
}

fn load_bestiary_meta_map() -> HashMap<u16, BestiaryMeta> {
    let root = Path::new("data-otservbr-global").join("monster");
    let mut files = Vec::new();
    collect_lua_files(&root, &mut files);

    let mut meta_map = HashMap::new();
    for file in files {
        let Ok(contents) = fs::read_to_string(&file) else {
            continue;
        };

        let mut race_id = None;
        let mut first_unlock = None;
        let mut second_unlock = None;
        let mut to_kill = None;

        for raw_line in contents.lines() {
            let line = raw_line.trim();
            if race_id.is_none() {
                race_id = parse_u16_assignment(line, "monster.raceId");
            }
            if first_unlock.is_none() {
                first_unlock = parse_u16_assignment(line, "FirstUnlock");
            }
            if second_unlock.is_none() {
                second_unlock = parse_u16_assignment(line, "SecondUnlock");
            }
            if to_kill.is_none() {
                to_kill = parse_u16_assignment(line, "toKill");
            }
        }

        let Some(race_id) = race_id else {
            continue;
        };
        meta_map.insert(
            race_id,
            BestiaryMeta {
                first_unlock: first_unlock.unwrap_or_default(),
                second_unlock: second_unlock.unwrap_or_default(),
                to_kill: to_kill.unwrap_or_default(),
            },
        );
    }

    meta_map
}

fn collect_lua_files(dir: &Path, files: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };

    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_lua_files(&path, files);
        } else if path
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("lua"))
        {
            files.push(path);
        }
    }
}

fn parse_u16_assignment(line: &str, key: &str) -> Option<u16> {
    let rest = line.strip_prefix(key)?.trim_start();
    let rest = rest.strip_prefix('=')?.trim_start();
    let digits: String = rest
        .chars()
        .take_while(|character| character.is_ascii_digit())
        .collect();
    (!digits.is_empty()).then(|| digits.parse().ok()).flatten()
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
        category: CharmCategory::Offensive, chance: 10, percent: 5,
        points_cost: 600, damage_type: 1, effect: 1,
        major: true, points_per_tier: [240, 360, 1200],
    },
    // C++ CHARM_MAJOR_ENFLAME = 1
    CharmDef {
        id: 1, charm_type: CharmType::Enflame, name: "Enflame",
        description: "Triggers fire damage",
        category: CharmCategory::Offensive, chance: 10, percent: 5,
        points_cost: 1000, damage_type: 2, effect: 15,
        major: true, points_per_tier: [400, 600, 2000],
    },
    // C++ CHARM_MAJOR_POISON = 2
    CharmDef {
        id: 2, charm_type: CharmType::Poison, name: "Poison",
        description: "Triggers earth damage",
        category: CharmCategory::Offensive, chance: 10, percent: 5,
        points_cost: 600, damage_type: 4, effect: 5,
        major: true, points_per_tier: [240, 360, 1200],
    },
    // C++ CHARM_MAJOR_FREEZE = 3
    CharmDef {
        id: 3, charm_type: CharmType::Freeze, name: "Freeze",
        description: "Triggers ice damage",
        category: CharmCategory::Offensive, chance: 10, percent: 5,
        points_cost: 800, damage_type: 8, effect: 31,
        major: true, points_per_tier: [320, 480, 1600],
    },
    // C++ CHARM_MAJOR_ZAP = 4
    CharmDef {
        id: 4, charm_type: CharmType::Zap, name: "Zap",
        description: "Triggers energy damage",
        category: CharmCategory::Offensive, chance: 10, percent: 5,
        points_cost: 800, damage_type: 16, effect: 11,
        major: true, points_per_tier: [320, 480, 1600],
    },
    // C++ CHARM_MAJOR_CURSE = 5
    CharmDef {
        id: 5, charm_type: CharmType::Curse, name: "Curse",
        description: "Triggers death damage",
        category: CharmCategory::Offensive, chance: 10, percent: 5,
        points_cost: 900, damage_type: 32, effect: 18,
        major: true, points_per_tier: [360, 540, 1800],
    },
    // C++ CHARM_MINOR_CRIPPLE = 6
    CharmDef {
        id: 6, charm_type: CharmType::Cripple, name: "Cripple",
        description: "Reduces target speed",
        category: CharmCategory::Offensive, chance: 10, percent: 10,
        points_cost: 500, damage_type: 0, effect: 0,
        major: false, points_per_tier: [100, 150, 225],
    },
    // C++ CHARM_MAJOR_PARRY = 7
    CharmDef {
        id: 7, charm_type: CharmType::Parry, name: "Parry",
        description: "Reflects incoming damage",
        category: CharmCategory::Defensive, chance: 10, percent: 10,
        points_cost: 1000, damage_type: 1, effect: 132,
        major: true, points_per_tier: [400, 600, 2000],
    },
    // C++ CHARM_MAJOR_DODGE = 8
    CharmDef {
        id: 8, charm_type: CharmType::Dodge, name: "Dodge",
        description: "Chance to avoid damage",
        category: CharmCategory::Defensive, chance: 10, percent: 0,
        points_cost: 600, damage_type: 0, effect: 138,
        major: true, points_per_tier: [240, 360, 1200],
    },
    // C++ CHARM_MINOR_ADRENALINEBURST = 9
    CharmDef {
        id: 9, charm_type: CharmType::Adrenaline, name: "Adrenaline Burst",
        description: "Speed boost on kill",
        category: CharmCategory::Passive, chance: 10, percent: 0,
        points_cost: 500, damage_type: 0, effect: 0,
        major: false, points_per_tier: [100, 150, 225],
    },
    // C++ CHARM_MINOR_NUMB = 10
    CharmDef {
        id: 10, charm_type: CharmType::Numb, name: "Numb",
        description: "Paralyze resistance",
        category: CharmCategory::Passive, chance: 10, percent: 0,
        points_cost: 500, damage_type: 0, effect: 0,
        major: false, points_per_tier: [100, 150, 225],
    },
    // C++ CHARM_MINOR_CLEANSE = 11
    CharmDef {
        id: 11, charm_type: CharmType::Cleanse, name: "Cleanse",
        description: "Remove negative conditions",
        category: CharmCategory::Passive, chance: 10, percent: 0,
        points_cost: 700, damage_type: 0, effect: 0,
        major: false, points_per_tier: [100, 150, 225],
    },
    // C++ CHARM_MINOR_BLESS = 12
    CharmDef {
        id: 12, charm_type: CharmType::Bless, name: "Bless",
        description: "Lower death penalty",
        category: CharmCategory::Passive, chance: 100, percent: 0,
        points_cost: 2000, damage_type: 0, effect: 0,
        major: false, points_per_tier: [100, 150, 225],
    },
    // C++ CHARM_MINOR_SCAVENGE = 13
    CharmDef {
        id: 13, charm_type: CharmType::Scavenge, name: "Scavenge",
        description: "Bonus loot chance",
        category: CharmCategory::Passive, chance: 25, percent: 0,
        points_cost: 1500, damage_type: 0, effect: 0,
        major: false, points_per_tier: [100, 150, 225],
    },
    // C++ CHARM_MINOR_GUT = 14
    CharmDef {
        id: 14, charm_type: CharmType::Gut, name: "Gut",
        description: "Bonus skinning products",
        category: CharmCategory::Passive, chance: 20, percent: 0,
        points_cost: 800, damage_type: 0, effect: 0,
        major: false, points_per_tier: [100, 150, 225],
    },
    // C++ CHARM_MAJOR_LOWBLOW = 15
    CharmDef {
        id: 15, charm_type: CharmType::LowBlow, name: "Low Blow",
        description: "Bonus critical hit chance",
        category: CharmCategory::Passive, chance: 8, percent: 0,
        points_cost: 2000, damage_type: 0, effect: 0,
        major: true, points_per_tier: [800, 1200, 4000],
    },
    // C++ CHARM_MAJOR_DIVINEWRATH = 16
    CharmDef {
        id: 16, charm_type: CharmType::DivineWrath, name: "Divine Wrath",
        description: "Triggers holy damage",
        category: CharmCategory::Offensive, chance: 10, percent: 5,
        points_cost: 1500, damage_type: 64, effect: 33,
        major: true, points_per_tier: [600, 900, 3000],
    },
    // C++ CHARM_MINOR_VAMPIRIC = 17
    CharmDef {
        id: 17, charm_type: CharmType::VoidsBane, name: "Vampiric Embrace",
        description: "Adds Life Leech",
        category: CharmCategory::Passive, chance: 10, percent: 0,
        points_cost: 500, damage_type: 0, effect: 0,
        major: false, points_per_tier: [100, 150, 225],
    },
    // C++ CHARM_MINOR_VOIDSCALL = 18
    CharmDef {
        id: 18, charm_type: CharmType::Carnage, name: "Void's Call",
        description: "Adds Mana Leech",
        category: CharmCategory::Passive, chance: 10, percent: 0,
        points_cost: 500, damage_type: 0, effect: 0,
        major: false, points_per_tier: [100, 150, 225],
    },
    // C++ CHARM_MAJOR_SAVAGEBLOW = 19 (winter-update-2025)
    CharmDef {
        id: 19, charm_type: CharmType::SavageBlow, name: "Savage Blow",
        description: "Bonus critical damage on melee",
        category: CharmCategory::Passive, chance: 8, percent: 0,
        points_cost: 2000, damage_type: 0, effect: 0,
        major: true, points_per_tier: [800, 1200, 4000],
    },
    // C++ CHARM_MINOR_FATALHOLD = 20 (winter-update-2025)
    CharmDef {
        id: 20, charm_type: CharmType::FatalHold, name: "Fatal Hold",
        description: "Roots the target on hit",
        category: CharmCategory::Offensive, chance: 5, percent: 0,
        points_cost: 600, damage_type: 0, effect: 0,
        major: false, points_per_tier: [100, 150, 225],
    },
    // C++ CHARM_MINOR_VOIDINVERSION = 21 (winter-update-2025)
    CharmDef {
        id: 21, charm_type: CharmType::VoidInversion, name: "Void Inversion",
        description: "Reflects mana drain",
        category: CharmCategory::Defensive, chance: 10, percent: 0,
        points_cost: 700, damage_type: 0, effect: 0,
        major: false, points_per_tier: [100, 150, 225],
    },
    // C++ CHARM_MAJOR_CARNAGE = 22 (winter-update-2025)
    CharmDef {
        id: 22, charm_type: CharmType::CarnageMajor, name: "Carnage",
        description: "Bonus damage to wounded targets",
        category: CharmCategory::Offensive, chance: 10, percent: 5,
        points_cost: 1500, damage_type: 1, effect: 0,
        major: true, points_per_tier: [600, 900, 3000],
    },
    // C++ CHARM_MAJOR_OVERPOWER = 23 (winter-update-2025)
    CharmDef {
        id: 23, charm_type: CharmType::Overpower, name: "Overpower",
        description: "Bonus damage when full HP",
        category: CharmCategory::Offensive, chance: 10, percent: 5,
        points_cost: 1500, damage_type: 1, effect: 0,
        major: true, points_per_tier: [600, 900, 3000],
    },
    // C++ CHARM_MAJOR_OVERFLUX = 24 (winter-update-2025)
    CharmDef {
        id: 24, charm_type: CharmType::Overflux, name: "Overflux",
        description: "Bonus damage when full mana",
        category: CharmCategory::Offensive, chance: 10, percent: 5,
        points_cost: 1500, damage_type: 16, effect: 0,
        major: true, points_per_tier: [600, 900, 3000],
    },
];

// ════════════════════════════════════════════════════════════════════════
// Unit tests — sessao 35d
// ════════════════════════════════════════════════════════════════════════
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_charm_defs_count_and_ids() {
        // 25 charms (IDs 0-24) per C++ charmRune_t in winter-update-2025.
        assert_eq!(CHARM_DEFS.len(), 25);
        for (i, def) in CHARM_DEFS.iter().enumerate() {
            assert_eq!(def.id as usize, i, "charm def {} has unexpected id", i);
        }
    }

    #[test]
    fn test_charm_type_from_u8_all_known_values() {
        // All 25 known variants round-trip via from_u8.
        for id in 0u8..=24 {
            let ct = CharmType::from_u8(id).unwrap_or_else(|| panic!("missing variant for {}", id));
            assert_eq!(ct as u8, id);
        }
        // Unknown discriminants return None.
        assert!(CharmType::from_u8(25).is_none());
        assert!(CharmType::from_u8(99).is_none());
        assert!(CharmType::from_u8(255).is_none());
    }

    #[test]
    fn test_charm_type_from_u8_winter_update_variants() {
        // Variants added in winter-update-2025 must map correctly.
        assert_eq!(CharmType::from_u8(19), Some(CharmType::SavageBlow));
        assert_eq!(CharmType::from_u8(20), Some(CharmType::FatalHold));
        assert_eq!(CharmType::from_u8(21), Some(CharmType::VoidInversion));
        assert_eq!(CharmType::from_u8(22), Some(CharmType::CarnageMajor));
        assert_eq!(CharmType::from_u8(23), Some(CharmType::Overpower));
        assert_eq!(CharmType::from_u8(24), Some(CharmType::Overflux));
    }

    #[test]
    fn test_charm_def_lookup_by_id() {
        let pb = PlayerBestiary::default();
        // Major charm exists (Wound, id=0)
        let wound = pb.get_charm_def(0).expect("Wound should exist");
        assert_eq!(wound.charm_type, CharmType::Wound);
        assert!(wound.major);
        // Minor charm exists (Cripple, id=6)
        let cripple = pb.get_charm_def(6).expect("Cripple should exist");
        assert!(!cripple.major);
        // Out-of-range
        assert!(pb.get_charm_def(100).is_none());
    }

    #[test]
    fn test_thresholds_for_difficulty_brackets() {
        let t0 = BestiaryThresholds::for_difficulty(0);
        assert_eq!(t0.first, 25);
        assert_eq!(t0.third, 500);
        let t4 = BestiaryThresholds::for_difficulty(4);
        assert_eq!(t4.third, 10_000);
        // Beyond range
        let high = BestiaryThresholds::for_difficulty(99);
        assert_eq!(high.first, 1_000);
    }

    #[test]
    fn test_thresholds_for_stars() {
        let s0 = BestiaryThresholds::for_stars(0);
        assert_eq!(s0.first, 10);
        let s5 = BestiaryThresholds::for_stars(5);
        assert_eq!(s5.first, 250);
        let high = BestiaryThresholds::for_stars(99);
        assert_eq!(high.first, 500);
    }

    #[test]
    fn test_charm_points_for_difficulty() {
        assert_eq!(BestiaryThresholds::charm_points(0), 1);
        assert_eq!(BestiaryThresholds::charm_points(4), 25);
        assert_eq!(BestiaryThresholds::charm_points(99), 50);
    }

    #[test]
    fn test_add_kill_threshold_progression() {
        let mut pb = PlayerBestiary::default();
        // Race 9999 has no metadata and no monster registry → for_stars(0): first=10, second=100, third=250
        let race = 9999u16;
        // First 9 kills: no threshold crossed
        for _ in 0..9 {
            let (_, crossed, _) = pb.add_kill(race, 0);
            assert_eq!(crossed, 0);
        }
        // 10th kill crosses first threshold
        let (count, crossed, _) = pb.add_kill(race, 0);
        assert_eq!(count, 10);
        assert_eq!(crossed, 1);
    }

    #[test]
    fn test_kill_count_starts_at_zero() {
        let pb = PlayerBestiary::default();
        assert_eq!(pb.get_kill_count(123), 0);
    }

    #[test]
    fn test_get_stage_zero_until_first_kill() {
        let mut pb = PlayerBestiary::default();
        assert_eq!(pb.get_stage(9999, 0), 0);
        let _ = pb.add_kill(9999, 0);
        assert_eq!(pb.get_stage(9999, 0), 1);
    }

    #[test]
    fn test_unlock_charm_increments_tier() {
        let mut pb = PlayerBestiary::default();
        assert_eq!(pb.get_charm_tier(0), 0);
        assert!(pb.unlock_charm(0));
        assert_eq!(pb.get_charm_tier(0), 1);
        assert!(pb.is_charm_unlocked(0));
        // Unlock 2 more times to hit max
        assert!(pb.unlock_charm(0));
        assert!(pb.unlock_charm(0));
        assert_eq!(pb.get_charm_tier(0), 3);
        // Past max → false
        assert!(!pb.unlock_charm(0));
    }

    #[test]
    fn test_unlock_charm_invalid_id() {
        let mut pb = PlayerBestiary::default();
        assert!(!pb.unlock_charm(255));
    }

    #[test]
    fn test_set_charm_tier_zero_clears() {
        let mut pb = PlayerBestiary::default();
        pb.set_charm_tier(1, 2);
        assert!(pb.is_charm_unlocked(1));
        pb.set_charm_tier(1, 0);
        assert!(!pb.is_charm_unlocked(1));
        assert_eq!(pb.get_charm_tier(1), 0);
    }

    #[test]
    fn test_set_charm_tier_clamped_to_max() {
        let mut pb = PlayerBestiary::default();
        pb.set_charm_tier(1, 99);
        assert_eq!(pb.get_charm_tier(1), 3);
    }

    #[test]
    fn test_assign_charm_requires_unlock_and_completion() {
        let mut pb = PlayerBestiary::default();
        // Unknown charm rejected
        assert!(!pb.assign_charm(255, 1));
        // Unlocked charm but race not completed → fails
        pb.unlock_charm(0);
        assert!(!pb.assign_charm(0, 9999));
        // race==0 routes to unlock
        let prev = pb.get_charm_tier(2);
        assert!(pb.assign_charm(2, 0));
        assert_eq!(pb.get_charm_tier(2), prev + 1);
    }

    #[test]
    fn test_remove_charm() {
        let mut pb = PlayerBestiary::default();
        pb.active_charms.insert(7, 100);
        assert!(pb.remove_charm(7));
        assert!(!pb.remove_charm(7));
    }

    #[test]
    fn test_get_charm_for_race_returns_min_id() {
        let mut pb = PlayerBestiary::default();
        pb.active_charms.insert(5, 100);
        pb.active_charms.insert(2, 100);
        pb.active_charms.insert(7, 200);
        // Lowest charm_id assigned to race 100 is 2
        assert_eq!(pb.get_charm_for_race(100), Some(2));
        assert_eq!(pb.get_charm_for_race(200), Some(7));
        assert_eq!(pb.get_charm_for_race(999), None);
    }

    #[test]
    fn test_reset_all_charms_clears_assignments() {
        let mut pb = PlayerBestiary::default();
        pb.active_charms.insert(1, 100);
        pb.active_charms.insert(2, 200);
        pb.reset_all_charms();
        assert!(pb.active_charms.is_empty());
    }

    #[test]
    fn test_completed_count_zero_default() {
        let pb = PlayerBestiary::default();
        assert_eq!(pb.completed_count(), 0);
        assert!(pb.completed_race_ids().is_empty());
        assert!(pb.tracked_races().is_empty());
        assert!(pb.stage_two_race_ids().is_empty());
    }

    #[test]
    fn test_calculate_offensive_charm_damage_5pct() {
        let charm = &CHARM_DEFS[0]; // Wound — 5%
        let dmg = PlayerBestiary::calculate_offensive_charm_damage(charm, 1000);
        assert_eq!(dmg, 50);
    }

    #[test]
    fn test_calculate_defensive_charm_reflect_10pct() {
        let charm = CHARM_DEFS.iter().find(|c| c.charm_type == CharmType::Parry).unwrap();
        let reflected = PlayerBestiary::calculate_defensive_charm_reflect(charm, 200);
        assert_eq!(reflected, 20);
    }

    #[test]
    fn test_roll_charm_trigger_extremes() {
        assert!(PlayerBestiary::roll_charm_trigger(100));
        assert!(PlayerBestiary::roll_charm_trigger(255));
        assert!(!PlayerBestiary::roll_charm_trigger(0));
    }

    #[test]
    fn test_add_kill_simple_increments_count() {
        let mut pb = PlayerBestiary::default();
        pb.add_kill_simple(9999);
        assert_eq!(pb.get_kill_count(9999), 1);
    }

    // ════════════════════════════════════════════════════════════════════════
    // Fase 9m — testes adicionais
    // ════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_charm_def_all_offensive_have_damage_type() {
        for charm in CHARM_DEFS {
            if charm.category == CharmCategory::Offensive
                && matches!(
                    charm.charm_type,
                    CharmType::Wound
                        | CharmType::Enflame
                        | CharmType::Poison
                        | CharmType::Freeze
                        | CharmType::Zap
                        | CharmType::Curse
                        | CharmType::DivineWrath
                )
            {
                assert!(charm.damage_type > 0, "charm {} has zero damage_type", charm.name);
            }
        }
    }

    #[test]
    fn test_charm_def_major_charms_count() {
        // Major charms in CHARM_DEFS (C++ CHARM_MAJOR_* ids):
        // Wound(0), Enflame(1), Poison(2), Freeze(3), Zap(4), Curse(5),
        // Parry(7), Dodge(8), LowBlow(15), DivineWrath(16),
        // SavageBlow(19), CarnageMajor(22), Overpower(23), Overflux(24).
        let major_count = CHARM_DEFS.iter().filter(|c| c.major).count();
        assert_eq!(major_count, 14);
    }

    #[test]
    fn test_charm_def_minor_charms_count() {
        // Minor charms = 25 total - 14 major = 11.
        // Cripple(6), Adrenaline(9), Numb(10), Cleanse(11), Bless(12),
        // Scavenge(13), Gut(14), VoidsBane(17), Carnage(18),
        // FatalHold(20), VoidInversion(21).
        let minor_count = CHARM_DEFS.iter().filter(|c| !c.major).count();
        assert_eq!(minor_count, 11);
    }

    #[test]
    fn test_charm_def_points_per_tier_increasing() {
        // Some charms have escalating costs across tiers.
        for c in CHARM_DEFS {
            if c.major {
                // Major tier costs are non-decreasing: tier 0 <= tier 1 <= tier 2.
                assert!(
                    c.points_per_tier[0] <= c.points_per_tier[1],
                    "charm {} non-monotonic at 0->1",
                    c.name
                );
                assert!(
                    c.points_per_tier[1] <= c.points_per_tier[2],
                    "charm {} non-monotonic at 1->2",
                    c.name
                );
            }
        }
    }

    #[test]
    fn test_charm_def_points_cost_positive() {
        for c in CHARM_DEFS {
            assert!(c.points_cost > 0, "charm {} has zero points_cost", c.name);
        }
    }

    #[test]
    fn test_charm_type_repr_u8_distinct() {
        // Verify discriminants are unique across the enum.
        let ids = [
            CharmType::Wound as u8,
            CharmType::Enflame as u8,
            CharmType::Poison as u8,
            CharmType::Freeze as u8,
            CharmType::Zap as u8,
            CharmType::Curse as u8,
        ];
        for i in 0..ids.len() {
            for j in (i + 1)..ids.len() {
                assert_ne!(ids[i], ids[j]);
            }
        }
    }

    #[test]
    fn test_thresholds_difficulty_5_max_bracket() {
        let t5 = BestiaryThresholds::for_difficulty(5);
        // Maps to "high" branch.
        assert_eq!(t5.first, 1_000);
        assert_eq!(t5.second, 10_000);
        assert_eq!(t5.third, 25_000);
    }

    #[test]
    fn test_thresholds_for_stars_specific_brackets() {
        let s2 = BestiaryThresholds::for_stars(2);
        assert_eq!(s2.first, 25);
        assert_eq!(s2.second, 250);
        assert_eq!(s2.third, 500);

        let s3 = BestiaryThresholds::for_stars(3);
        assert_eq!(s3.first, 50);

        let s4 = BestiaryThresholds::for_stars(4);
        assert_eq!(s4.first, 100);
        assert_eq!(s4.third, 2_500);
    }

    #[test]
    fn test_charm_points_for_difficulty_brackets() {
        assert_eq!(BestiaryThresholds::charm_points(1), 2);
        assert_eq!(BestiaryThresholds::charm_points(2), 5);
        assert_eq!(BestiaryThresholds::charm_points(3), 15);
        assert_eq!(BestiaryThresholds::charm_points(5), 50);
    }

    #[test]
    fn test_player_bestiary_default_empty() {
        let pb = PlayerBestiary::default();
        assert!(pb.entries.is_empty());
        assert_eq!(pb.charm_points, 0);
        assert!(pb.active_charms.is_empty());
        assert!(pb.unlocked_charms.is_empty());
        assert!(pb.charm_tiers.is_empty());
        assert!(pb.boss_cooldowns.is_empty());
    }

    #[test]
    fn test_add_kill_first_threshold_marks_first() {
        let mut pb = PlayerBestiary::default();
        // Race 9999 → for_stars(0): first=10. Cross with 10 kills.
        for _ in 0..9 {
            pb.add_kill(9999, 0);
        }
        let (count, crossed, _) = pb.add_kill(9999, 0);
        assert_eq!(count, 10);
        assert_eq!(crossed, 1);
    }

    #[test]
    fn test_add_kill_second_threshold_marks_second() {
        let mut pb = PlayerBestiary::default();
        // for_stars(0): second = 100.
        for _ in 0..99 {
            pb.add_kill(9999, 0);
        }
        let (_, crossed, _) = pb.add_kill(9999, 0);
        assert_eq!(crossed, 2);
    }

    #[test]
    fn test_add_kill_no_double_charm_award() {
        let mut pb = PlayerBestiary::default();
        // Cross third threshold (250 kills for stars=0).
        for _ in 0..250 {
            pb.add_kill(9999, 0);
        }
        let pre = pb.charm_points;
        // Subsequent kills: no extra charm points.
        let (_, _, gained) = pb.add_kill(9999, 0);
        assert_eq!(gained, 0);
        assert_eq!(pb.charm_points, pre);
    }

    #[test]
    fn test_add_kill_completion_flag_set() {
        let mut pb = PlayerBestiary::default();
        for _ in 0..250 {
            pb.add_kill(9999, 0);
        }
        let entry = pb.entries.get(&9999).unwrap();
        assert!(entry.completed);
    }

    #[test]
    fn test_get_stage_thresholds_progression() {
        let mut pb = PlayerBestiary::default();
        // for_stars(0): first=10, second=100, third=250.
        // 5 kills → stage 1.
        for _ in 0..5 {
            pb.add_kill(9999, 0);
        }
        assert_eq!(pb.get_stage(9999, 0), 1);
        // Cross to 50 → stage 2.
        for _ in 0..45 {
            pb.add_kill(9999, 0);
        }
        assert_eq!(pb.get_stage(9999, 0), 2);
        // Cross to 200 → stage 3.
        for _ in 0..150 {
            pb.add_kill(9999, 0);
        }
        assert_eq!(pb.get_stage(9999, 0), 3);
        // Cross to 250+ → stage 4.
        for _ in 0..50 {
            pb.add_kill(9999, 0);
        }
        assert_eq!(pb.get_stage(9999, 0), 4);
    }

    #[test]
    fn test_completed_count_after_one_completion() {
        let mut pb = PlayerBestiary::default();
        for _ in 0..250 {
            pb.add_kill(9999, 0);
        }
        assert_eq!(pb.completed_count(), 1);
    }

    #[test]
    fn test_tracked_races_returns_sorted_unique() {
        let mut pb = PlayerBestiary::default();
        pb.add_kill_simple(300);
        pb.add_kill_simple(100);
        pb.add_kill_simple(200);
        let tracked = pb.tracked_races();
        assert_eq!(tracked, vec![100, 200, 300]);
    }

    #[test]
    fn test_completed_race_ids_sorted() {
        let mut pb = PlayerBestiary::default();
        // Race IDs 60000+ are above any real Canary monster — guaranteed
        // to fall through bestiary_meta_map() and use for_stars(0).
        // for_stars(0): third = 250.
        for _ in 0..250 {
            pb.add_kill(60001, 0);
            pb.add_kill(60002, 0);
        }
        let ids = pb.completed_race_ids();
        assert!(ids.contains(&60001));
        assert!(ids.contains(&60002));
        // Sorted.
        assert!(ids.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn test_stage_two_race_ids_only_includes_above_second() {
        let mut pb = PlayerBestiary::default();
        // Use synthetic race IDs above the real-monster range.
        // for_stars(0): second = 100.
        for _ in 0..100 {
            pb.add_kill(60010, 0);
        }
        for _ in 0..50 {
            pb.add_kill(60011, 0);
        }
        let stage2 = pb.stage_two_race_ids();
        assert!(stage2.contains(&60010));
        assert!(!stage2.contains(&60011));
    }

    #[test]
    fn test_assign_charm_succeeds_for_completed_race() {
        let mut pb = PlayerBestiary::default();
        // Complete race 60500 (synthetic, above real monster IDs).
        for _ in 0..250 {
            pb.add_kill(60500, 0);
        }
        // Unlock charm 0.
        pb.unlock_charm(0);
        // Now assign.
        assert!(pb.assign_charm(0, 60500));
        assert_eq!(pb.active_charms.get(&0).copied(), Some(60500));
    }

    #[test]
    fn test_assign_charm_blocks_third_per_race() {
        let mut pb = PlayerBestiary::default();
        for _ in 0..250 {
            pb.add_kill(60501, 0);
        }
        pb.unlock_charm(0);
        pb.unlock_charm(1);
        pb.unlock_charm(2);
        assert!(pb.assign_charm(0, 60501));
        assert!(pb.assign_charm(1, 60501));
        // Third → blocked.
        assert!(!pb.assign_charm(2, 60501));
    }

    #[test]
    fn test_unlock_charm_is_charm_unlocked_returns_true() {
        let mut pb = PlayerBestiary::default();
        assert!(!pb.is_charm_unlocked(5));
        pb.unlock_charm(5);
        assert!(pb.is_charm_unlocked(5));
    }

    #[test]
    fn test_set_charm_tier_max_clamped() {
        let mut pb = PlayerBestiary::default();
        pb.set_charm_tier(2, 100);
        assert_eq!(pb.get_charm_tier(2), 3); // MAX_CHARM_TIER
    }

    #[test]
    fn test_set_charm_tier_zero_unlocks_state_cleared() {
        let mut pb = PlayerBestiary::default();
        pb.set_charm_tier(3, 2);
        pb.active_charms.insert(3, 100);
        pb.set_charm_tier(3, 0);
        // Cleared.
        assert!(!pb.unlocked_charms.contains(&3));
        assert_eq!(pb.get_charm_tier(3), 0);
        assert!(!pb.active_charms.contains_key(&3));
    }

    #[test]
    fn test_charm_def_lookup_all_25_present() {
        let pb = PlayerBestiary::default();
        for id in 0..=24 {
            assert!(pb.get_charm_def(id).is_some(), "charm {} missing", id);
        }
        assert!(pb.get_charm_def(25).is_none());
    }

    #[test]
    fn test_calculate_offensive_charm_damage_zero_max_hp() {
        let charm = &CHARM_DEFS[0];
        let dmg = PlayerBestiary::calculate_offensive_charm_damage(charm, 0);
        assert_eq!(dmg, 0);
    }

    #[test]
    fn test_calculate_offensive_charm_damage_round_up() {
        // 5% of 33 = 1.65 → rounds to 2.
        let charm = &CHARM_DEFS[0];
        let dmg = PlayerBestiary::calculate_offensive_charm_damage(charm, 33);
        assert_eq!(dmg, 2);
    }

    #[test]
    fn test_calculate_defensive_charm_zero_input() {
        let parry = CHARM_DEFS.iter().find(|c| c.charm_type == CharmType::Parry).unwrap();
        assert_eq!(PlayerBestiary::calculate_defensive_charm_reflect(parry, 0), 0);
    }

    #[test]
    fn test_total_charm_points_earned_zero_for_empty() {
        let pb = PlayerBestiary::default();
        assert_eq!(pb.total_charm_points_earned(), 0);
    }

    #[test]
    fn test_spent_charm_points_zero_for_default() {
        let pb = PlayerBestiary::default();
        assert_eq!(pb.spent_charm_points(), 0);
    }

    #[test]
    fn test_spent_charm_points_after_unlock() {
        let mut pb = PlayerBestiary::default();
        pb.unlock_charm(0); // tier 1 of charm 0
        let cost = CHARM_DEFS[0].points_cost as u32;
        assert_eq!(pb.spent_charm_points(), cost);
    }

    #[test]
    fn test_recompute_charm_points_clamps_to_zero() {
        let mut pb = PlayerBestiary::default();
        // Unlock with no kills → spent > earned → clamped to 0.
        pb.unlock_charm(0);
        pb.recompute_charm_points();
        assert_eq!(pb.charm_points, 0);
    }

    #[test]
    fn test_refresh_completion_flags_no_panic_empty() {
        let mut pb = PlayerBestiary::default();
        pb.refresh_completion_flags();
        // No-op on empty.
        assert!(pb.entries.is_empty());
    }

    #[test]
    fn test_refresh_completion_flags_fixes_stale_flag() {
        let mut pb = PlayerBestiary::default();
        // Force stale entry: low kills + completed=true.
        pb.entries.insert(
            9999,
            BestiaryEntry {
                race_id: 9999,
                kill_count: 1,
                completed: true,
            },
        );
        pb.refresh_completion_flags();
        // stars=0 third=250 → 1 kill is not complete; flag corrected.
        assert!(!pb.entries[&9999].completed);
    }

    #[test]
    fn test_charm_def_struct_is_clone() {
        let c = CHARM_DEFS[0].clone();
        assert_eq!(c.id, CHARM_DEFS[0].id);
        assert_eq!(c.name, CHARM_DEFS[0].name);
    }

    #[test]
    fn test_bestiary_entry_clone() {
        let e = BestiaryEntry {
            race_id: 100,
            kill_count: 50,
            completed: false,
        };
        let cloned = e.clone();
        assert_eq!(cloned.race_id, e.race_id);
        assert_eq!(cloned.kill_count, e.kill_count);
        assert_eq!(cloned.completed, e.completed);
    }

    #[test]
    fn test_thresholds_clone_copy() {
        let t = BestiaryThresholds::for_stars(3);
        let c = t; // Copy
        assert_eq!(c.first, t.first);
    }

    #[test]
    fn test_charm_category_distinguishable() {
        let off = CharmCategory::Offensive;
        let def = CharmCategory::Defensive;
        let pas = CharmCategory::Passive;
        assert_ne!(off, def);
        assert_ne!(off, pas);
        assert_ne!(def, pas);
        // Same is equal.
        assert_eq!(off, CharmCategory::Offensive);
    }

    #[test]
    fn test_get_charm_for_race_no_assignment_returns_none() {
        let pb = PlayerBestiary::default();
        assert!(pb.get_charm_for_race(123).is_none());
    }

    #[test]
    fn test_remove_charm_returns_false_when_not_assigned() {
        let mut pb = PlayerBestiary::default();
        assert!(!pb.remove_charm(0));
    }

    #[test]
    fn test_player_bestiary_charm_tier_default_zero_when_unset() {
        let pb = PlayerBestiary::default();
        assert_eq!(pb.get_charm_tier(0), 0);
        assert_eq!(pb.get_charm_tier(255), 0);
    }

    #[test]
    fn test_unlock_charm_starts_at_one() {
        let mut pb = PlayerBestiary::default();
        pb.unlock_charm(7);
        assert_eq!(pb.get_charm_tier(7), 1);
    }

    #[test]
    fn test_assign_charm_unknown_charm_returns_false() {
        let mut pb = PlayerBestiary::default();
        assert!(!pb.assign_charm(99, 100));
    }

    #[test]
    fn test_roll_charm_trigger_in_middle_range_does_not_panic() {
        // 50% — non-deterministic but must not panic.
        let _ = PlayerBestiary::roll_charm_trigger(50);
    }

    #[test]
    fn test_player_bestiary_clone_independent() {
        let mut pb = PlayerBestiary::default();
        pb.add_kill_simple(100);
        let mut cloned = pb.clone();
        cloned.add_kill_simple(100);
        assert_eq!(pb.get_kill_count(100), 1);
        assert_eq!(cloned.get_kill_count(100), 2);
    }

    #[test]
    fn test_charm_def_descriptions_non_empty() {
        for c in CHARM_DEFS {
            assert!(!c.name.is_empty());
            assert!(!c.description.is_empty());
        }
    }

    #[test]
    fn test_boss_cooldowns_can_be_set() {
        let mut pb = PlayerBestiary::default();
        pb.boss_cooldowns.insert(123, 1_000_000);
        assert_eq!(pb.boss_cooldowns.get(&123).copied(), Some(1_000_000));
    }

    #[test]
    fn test_assign_charm_already_assigned_overwrite_passes() {
        // Reassigning the same charm to the same race is allowed (count -1 vs others).
        let mut pb = PlayerBestiary::default();
        for _ in 0..250 {
            pb.add_kill(60502, 0);
        }
        pb.unlock_charm(0);
        assert!(pb.assign_charm(0, 60502));
        // Reassign — still ok.
        assert!(pb.assign_charm(0, 60502));
    }
}
