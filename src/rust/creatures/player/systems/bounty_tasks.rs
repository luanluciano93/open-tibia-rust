//! Bounty Tasks — hunting bounties for rewards.
//!
//! Maps to C++ `src/io/iobountytasks.cpp` (768 lines) + `iobountytasks.hpp` (220 lines).
//!
//! Players choose 1 of 3 randomly generated creatures from a difficulty bucket
//! (Beginner/Adept/Expert/Master), hunt them for a required-kill count, then
//! claim experience + bounty points. Bounty points fund:
//! - Talisman path upgrades (4 paths: Damage, LifeLeech, Loot, Bestiary)
//! - Preferred-list slot unlocks (5 slots)
//! - Clearing preferred/unwanted monster filters (10 pts each)
//!
//! Daily reroll cooldown is `bountyTasksFreeRerollTime` seconds (default 72000 = 20h).
//!
//! ## C++ enum mapping
//!
//! | Rust | C++ |
//! |------|-----|
//! | `BountyTaskState::None/Selection/Active/Completed` | `BOUNTY_STATE_NONE/SELECTION/ACTIVE/COMPLETED` |
//! | `BountyTaskDifficulty::Beginner/Adept/Expert/Master` | `BOUNTY_DIFFICULTY_BEGINNER/ADEPT/EXPERT/MASTER` |
//! | `BountyTaskGrade::Normal/Silver/Gold` | `BOUNTY_GRADE_NORMAL/SILVER/GOLD` (2x/4x rewards) |
//! | Talisman path 0/1/2/3 | `BOUNTY_TALISMAN_DAMAGE/LIFELEECH/LOOT/BESTIARY` |
//!
//! ## Constants
//!
//! - `TALISMAN_PATH_COUNT = 4`
//! - `BOUNTY_MAX_CREATURES = 3` (creature list size)
//! - `BOUNTY_MAX_LIST_SLOTS = 5` (preferred/unwanted filter slots)
//! - `BOUNTY_MAX_REROLL_TASKS = 10` (cap on daily reroll tokens)

use std::collections::HashMap;

// ─────────────────────────────────────────────────────────────────────────────
// Storage keys (legacy — kept so old saves still load).
// New code persists via the `player_bounty_tasks` table; storage keys remain
// readable so test harnesses and existing characters pick up state.
// ─────────────────────────────────────────────────────────────────────────────

const KEY_CURRENT_RACE: i32 = 116_000;
const KEY_KILLS_DONE: i32 = 116_001;
const KEY_KILLS_NEEDED: i32 = 116_002;
const KEY_DIFFICULTY: i32 = 116_003;
const KEY_REWARD_TIER: i32 = 116_004;
const KEY_OFFER_BASE: i32 = 116_010;

const MAX_OFFERS: usize = 10;

// ─────────────────────────────────────────────────────────────────────────────
// C++ public constants (mirror `iobountytasks.hpp`)
// ─────────────────────────────────────────────────────────────────────────────

pub const TALISMAN_PATH_COUNT: usize = 4;
pub const BOUNTY_MAX_CREATURES: usize = 3;
pub const BOUNTY_MAX_LIST_SLOTS: usize = 5;
pub const BOUNTY_MAX_REROLL_TASKS: u8 = 10;

/// Default free-reroll cooldown (seconds). C++ `bountyTasksFreeRerollTime` default = 72000.
pub const DEFAULT_FREE_REROLL_SECONDS: u64 = 72_000;

/// Cost (in bounty points) to clear a preferred/unwanted slot.
pub const CLEAR_SLOT_COST: u32 = 10;

/// Slot unlock costs per slot index. `[0, 300, 600, 900, 1200]`.
pub const SLOT_UNLOCK_COSTS: [u32; BOUNTY_MAX_LIST_SLOTS] = [0, 300, 600, 900, 1200];

// ─────────────────────────────────────────────────────────────────────────────
// Enums
// ─────────────────────────────────────────────────────────────────────────────

/// Bounty task state. Mirrors C++ `BountyTaskState_t`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum BountyTaskState {
    #[default]
    None = 0,
    Selection = 1,
    Active = 2,
    Completed = 3,
}

impl BountyTaskState {
    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Selection,
            2 => Self::Active,
            3 => Self::Completed,
            _ => Self::None,
        }
    }
    pub fn as_u8(self) -> u8 { self as u8 }
}

/// Difficulty band. Mirrors C++ `BountyTaskDifficulty_t`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum BountyTaskDifficulty {
    #[default]
    Beginner = 0,
    Adept = 1,
    Expert = 2,
    Master = 3,
}

impl BountyTaskDifficulty {
    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Adept,
            2 => Self::Expert,
            3 => Self::Master,
            _ => Self::Beginner,
        }
    }
    pub fn as_u8(self) -> u8 { self as u8 }

    /// Minimum player level for the difficulty (mirrors C++ `IOWeeklyTasks::getMinLevelForDifficulty`).
    pub fn min_level(self) -> u32 {
        match self {
            Self::Beginner => 8,
            Self::Adept => 30,
            Self::Expert => 150,
            Self::Master => 300,
        }
    }
}

/// Quality of a generated task. Silver/Gold multiply rewards 2x/4x.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum BountyTaskGrade {
    #[default]
    Normal = 0,
    Silver = 1,
    Gold = 2,
}

impl BountyTaskGrade {
    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Silver,
            2 => Self::Gold,
            _ => Self::Normal,
        }
    }
    pub fn as_u8(self) -> u8 { self as u8 }
}

/// Talisman path indices (mirror C++ `BountyTalismanPath_t`).
pub const BOUNTY_TALISMAN_DAMAGE: usize = 0;
pub const BOUNTY_TALISMAN_LIFELEECH: usize = 1;
pub const BOUNTY_TALISMAN_LOOT: usize = 2;
pub const BOUNTY_TALISMAN_BESTIARY: usize = 3;

// ─────────────────────────────────────────────────────────────────────────────
// Sub-structs (1:1 with C++ POD structs)
// ─────────────────────────────────────────────────────────────────────────────

/// Talisman tier slot (one per path). Mirrors `BountyTalismanTier`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BountyTalismanTier {
    /// Cached level value sent to client as `multiplier1` (the client computes
    /// the display percentage from level + path).
    pub multiplier1: u8,
    /// Always 0 — kept for protocol byte parity.
    pub multiplier2: u8,
    /// `1` while the upgrade button is clickable; `0` once at max level.
    pub is_actived_upgrade: u8,
    /// Cost in bounty points for the next upgrade.
    pub bounty_points_to_upgrade: u16,
    /// Current upgrade level.
    pub level: u8,
    /// Cached bonus in hundredths of percent (e.g. 250 = 2.50%).
    pub bonus_hundredths: u32,
}

/// Filter slot (one per `BOUNTY_MAX_LIST_SLOTS`). Mirrors `BountyListSlot`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BountyListSlot {
    /// `0` = locked, `1` = unlocked.
    pub actived_list: u8,
    pub preferred_race_id: u16,
    pub unwanted_race_id: u16,
}

/// One row in the choose-from list (3 entries max). Mirrors `BountyCreatureEntry`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BountyCreatureEntry {
    pub race_id: u16,
    pub required_kills: u16,
    pub reward_exp: u32,
    pub reward_bounty_points: u8,
    pub current_kills: u16,
    pub claim_reward_type: u8,
    pub task_grade: u8,
    pub task_index: u8,
}

/// The currently active task. Mirrors `BountyTaskActive`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BountyTaskActive {
    pub race_id: u16,
    pub required_kills: u16,
    pub current_kills: u16,
    pub reward_exp: u32,
    pub reward_bounty_points: u8,
    pub task_grade: u8,
    pub difficulty: u8,
    pub task_index: u8,
}

// ─────────────────────────────────────────────────────────────────────────────
// Top-level state — matches C++ `BountyTaskData`
// ─────────────────────────────────────────────────────────────────────────────

/// Per-player bounty task state. The single source of truth — what gets
/// persisted to `player_bounty_tasks` and serialized to the 0x5B packet.
///
/// Field naming matches `BountyTasks` (the legacy struct) so existing
/// references (`player.bounty_tasks.current_race`, etc.) keep working.
#[derive(Debug, Clone, Default)]
pub struct BountyTasks {
    // ── Active bounty (the original public surface — kept for back-compat) ──
    pub current_race: u16,
    pub kills_done: u32,
    pub kills_needed: u32,
    pub difficulty: u8,
    pub reward_tier: u8,
    pub offers: Vec<u16>,

    // ── New full state (mirror `BountyTaskData`) ────────────────────────────
    pub state: BountyTaskState,
    pub selected_difficulty: BountyTaskDifficulty,
    /// Up to 3 tasks the player picks from while `state == Selection`.
    pub creature_list: Vec<BountyCreatureEntry>,
    /// The currently active task — populated when state goes Selection→Active.
    pub active_task: BountyTaskActive,
    /// 4 talisman paths (0=Damage, 1=LifeLeech, 2=Loot, 3=Bestiary).
    pub talisman_tiers: [BountyTalismanTier; TALISMAN_PATH_COUNT],
    /// Up to 5 preferred/unwanted filter slots.
    pub preferred_lists: Vec<BountyListSlot>,
    /// Bounty points balance — spent on talisman upgrades, slot unlocks, etc.
    pub bounty_points: u32,
    /// Stockpile of reroll tokens (cap = `BOUNTY_MAX_REROLL_TASKS`).
    pub reroll_tasks: u8,
    /// Free-reroll cooldown end timestamp (Unix epoch milliseconds).
    pub free_reroll_timestamp_ms: i64,

    // ── Talisman levels (kept for bestiary-icon compute path) ───────────────
    pub talisman_levels: [u8; TALISMAN_PATH_COUNT],
    /// Whether bounty talisman is equipped (gates `getBountyTalismanBonus`).
    pub talisman_equipped: bool,
}

impl BountyTasks {
    pub fn new() -> Self { Self::default() }

    /// Mirrors C++ `IOBountyTasks::initializeListSlots`. Idempotent: only
    /// runs when slots haven't been initialized yet.
    pub fn initialize_list_slots(&mut self) {
        if self.preferred_lists.is_empty() {
            self.preferred_lists = vec![BountyListSlot::default(); BOUNTY_MAX_LIST_SLOTS];
            self.preferred_lists[0].actived_list = 1; // first slot free
        }
        // Initialize talisman bonuses if not yet calculated (new player).
        let t0 = &self.talisman_tiers[0];
        if t0.is_actived_upgrade == 0 && t0.level == 0 && t0.bounty_points_to_upgrade == 0 {
            for i in 0..TALISMAN_PATH_COUNT {
                let mut tier = self.talisman_tiers[i];
                recalculate_talisman_bonuses(&mut tier, i as u8);
                self.talisman_tiers[i] = tier;
                self.talisman_levels[i] = tier.level;
            }
        }
    }

    /// Load from player storage (legacy fallback path — DB is canonical).
    pub fn load_from_storage(&mut self, storage: &HashMap<i32, i32>) {
        self.current_race = storage.get(&KEY_CURRENT_RACE).copied().unwrap_or(0) as u16;
        self.kills_done = storage.get(&KEY_KILLS_DONE).copied().unwrap_or(0) as u32;
        self.kills_needed = storage.get(&KEY_KILLS_NEEDED).copied().unwrap_or(0) as u32;
        self.difficulty = storage.get(&KEY_DIFFICULTY).copied().unwrap_or(0) as u8;
        self.reward_tier = storage.get(&KEY_REWARD_TIER).copied().unwrap_or(0) as u8;

        self.offers.clear();
        for i in 0..MAX_OFFERS {
            let race = storage.get(&(KEY_OFFER_BASE + i as i32)).copied().unwrap_or(0);
            if race > 0 {
                self.offers.push(race as u16);
            }
        }
    }

    /// Save to player storage (legacy companion of `load_from_storage`).
    pub fn save_to_storage(&self, storage: &mut HashMap<i32, i32>) {
        storage.insert(KEY_CURRENT_RACE, self.current_race as i32);
        storage.insert(KEY_KILLS_DONE, self.kills_done as i32);
        storage.insert(KEY_KILLS_NEEDED, self.kills_needed as i32);
        storage.insert(KEY_DIFFICULTY, self.difficulty as i32);
        storage.insert(KEY_REWARD_TIER, self.reward_tier as i32);

        for i in 0..MAX_OFFERS {
            if let Some(&race) = self.offers.get(i) {
                storage.insert(KEY_OFFER_BASE + i as i32, race as i32);
            } else {
                storage.remove(&(KEY_OFFER_BASE + i as i32));
            }
        }
    }

    /// Add a kill to the legacy `current_race` slot. Returns true on completion.
    /// Kept for the existing combat-system call path. The new `track_kill`
    /// (below) is what bestiary integration should use.
    pub fn add_kill(&mut self, monster_race: u16) -> bool {
        // Legacy path — keep for back-compat with current call site.
        if self.current_race == monster_race && self.kills_done < self.kills_needed {
            self.kills_done += 1;
            if self.kills_done >= self.kills_needed {
                self.state = BountyTaskState::Completed;
                return true;
            }
        }
        // New path — track against the active task too. Idempotent.
        self.track_kill(monster_race)
    }

    /// New-style kill tracking against the active task.
    /// Mirrors C++ `IOBountyTasks::onCreatureKill` body.
    /// Returns true if the kill completed the task.
    pub fn track_kill(&mut self, race_id: u16) -> bool {
        let kills = crate::config::get_unsigned("bountyTasksKillMultiplier");
        self.track_kills(race_id, kills.min(u64::from(u16::MAX)) as u16)
    }

    /// [`Self::track_kill`] with the number of kills one death is worth.
    pub fn track_kills(&mut self, race_id: u16, kills: u16) -> bool {
        if self.state != BountyTaskState::Active {
            return false;
        }
        if self.active_task.race_id != race_id || race_id == 0 {
            return false;
        }
        if self.active_task.current_kills >= self.active_task.required_kills {
            return false;
        }
        self.active_task.current_kills = self
            .active_task
            .current_kills
            .saturating_add(kills)
            .min(self.active_task.required_kills);
        // Mirror legacy progress so the existing icon path (in send.rs) still
        // works the same way.
        self.current_race = self.active_task.race_id;
        self.kills_done = self.active_task.current_kills as u32;
        self.kills_needed = self.active_task.required_kills as u32;
        if self.active_task.current_kills >= self.active_task.required_kills {
            self.state = BountyTaskState::Completed;
            return true;
        }
        false
    }

    /// Accept a bounty from the offer list (legacy helper, kept).
    pub fn accept_bounty(&mut self, race: u16, kills_needed: u32) {
        self.current_race = race;
        self.kills_done = 0;
        self.kills_needed = kills_needed;
    }

    /// Active in the legacy sense (used by view-icon code in send.rs).
    pub fn is_active(&self) -> bool {
        self.current_race > 0 && self.kills_done < self.kills_needed
    }

    pub fn is_completed(&self) -> bool {
        self.state == BountyTaskState::Completed
            || (self.current_race > 0 && self.kills_done >= self.kills_needed)
    }

    pub fn get_reward_exp(&self, player_level: u32) -> u64 {
        let mult = match self.difficulty {
            1 => 2u64,
            2 => 3,
            3 => 4,
            _ => 1,
        };
        (player_level as u64) * 50 * mult
    }

    pub fn clear(&mut self) {
        self.current_race = 0;
        self.kills_done = 0;
        self.kills_needed = 0;
    }

    /// Returns true if the active task has been finished but not yet claimed.
    pub fn can_claim_reward(&self) -> bool {
        self.state == BountyTaskState::Completed
    }

    /// Returns true if the player has a task currently being hunted.
    pub fn is_task_active(&self) -> bool {
        self.state == BountyTaskState::Active
            && self.active_task.race_id != 0
            && self.active_task.current_kills < self.active_task.required_kills
    }

    /// Progress toward the active task. (current_kills, required_kills).
    pub fn task_progress(&self) -> (u16, u16) {
        (self.active_task.current_kills, self.active_task.required_kills)
    }

    /// Returns `true` once the active task has at least one progress tick.
    pub fn is_task_in_progress(&self) -> bool {
        self.is_task_active() && self.active_task.current_kills > 0
    }

    /// Talisman bonus (in hundredths of percent) for `(race_id, path)`.
    /// Mirrors C++ `IOBountyTasks::getBountyTalismanBonus`.
    pub fn talisman_bonus_for(&self, race_id: u16, path_index: usize) -> u16 {
        if path_index >= TALISMAN_PATH_COUNT { return 0; }
        if !self.talisman_equipped { return 0; }
        if self.state != BountyTaskState::Active { return 0; }
        if self.active_task.race_id != race_id { return 0; }
        let h = self.talisman_tiers[path_index].bonus_hundredths;
        h.min(u16::MAX as u32) as u16
    }

    // ─────────────────────────────────────────────────────────────────────
    // Public-facing API used by Lua bindings + DB persistence layer.
    // ─────────────────────────────────────────────────────────────────────

    /// Convenience for Lua / external callers: per-task progress in C++ semantics.
    /// `task_id` is interpreted as the **race_id** (the original C++ data model
    /// keys progress by race because there's a single active task at a time).
    /// Returns the `current_kills` count for that race, or `0` if the active
    /// task doesn't match.
    pub fn get_task_progress(&self, task_id: u16) -> u16 {
        if self.active_task.race_id == task_id {
            self.active_task.current_kills
        } else {
            0
        }
    }

    /// True iff the active task targets `task_id` and is fully complete.
    /// Mirrors the predicate Lua scripts use to gate UI hints.
    pub fn is_task_complete(&self, task_id: u16) -> bool {
        self.state == BountyTaskState::Completed
            && self.active_task.race_id == task_id
            && self.active_task.current_kills >= self.active_task.required_kills
    }

    /// Claim the reward for the active task. Returns `Some(reward)` once;
    /// further calls return `None`. The caller is responsible for paying out
    /// the exp / bounty points (we just clear the slot atomically).
    ///
    /// Mirrors C++ `IOBountyTasks::claimTaskReward` — moves the active task to
    /// the legacy "cleared" state so the player can pick a new one.
    pub fn claim_reward(&mut self, task_id: u16) -> Option<BountyTaskReward> {
        if !self.is_task_complete(task_id) {
            return None;
        }
        let reward = BountyTaskReward {
            race_id: self.active_task.race_id,
            exp: self.active_task.reward_exp,
            bounty_points: self.active_task.reward_bounty_points,
            grade: BountyTaskGrade::from_u8(self.active_task.task_grade),
        };
        // Bank the bounty points immediately so the next packet round-trip
        // sees the new balance (matches C++).
        self.bounty_points = self.bounty_points.saturating_add(reward.bounty_points as u32);
        // Clear active task, return state to None so the next selection can
        // generate a fresh creature list.
        self.active_task = BountyTaskActive::default();
        self.state = BountyTaskState::None;
        // Legacy mirror — keep the old icon path consistent.
        self.current_race = 0;
        self.kills_done = 0;
        self.kills_needed = 0;
        Some(reward)
    }

    /// Lazy daily reset. Call from `track_kill` / `claim_reward` paths.
    /// If `now_unix` (seconds since epoch) crossed the next UTC midnight after
    /// the stored `free_reroll_timestamp_ms`, refund the daily reroll quota:
    /// stockpile +1 reroll token (capped at `BOUNTY_MAX_REROLL_TASKS`) and
    /// stamp the new midnight timestamp.
    ///
    /// Returns `true` if a reset actually happened.
    pub fn reset_if_due(&mut self, now_unix_secs: u64) -> bool {
        let now_ms = (now_unix_secs as i64).saturating_mul(1000);
        // Compute the most recent midnight (UTC) before `now_unix_secs`.
        // `secs_in_day = 86400`. We treat ms-precision but only need second granularity.
        let secs_in_day: u64 = 86_400;
        let today_midnight_unix = (now_unix_secs / secs_in_day) * secs_in_day;
        let today_midnight_ms = (today_midnight_unix as i64).saturating_mul(1000);

        // First-touch: stamp and grant a token immediately so the player has
        // a reroll available the very first time they interact with the system.
        if self.free_reroll_timestamp_ms == 0 {
            self.free_reroll_timestamp_ms = today_midnight_ms;
            if self.reroll_tasks < BOUNTY_MAX_REROLL_TASKS {
                self.reroll_tasks = self.reroll_tasks.saturating_add(1);
            }
            return true;
        }

        // Subsequent calls: only act if the stored midnight is older than today.
        if today_midnight_ms > self.free_reroll_timestamp_ms {
            self.free_reroll_timestamp_ms = today_midnight_ms;
            if self.reroll_tasks < BOUNTY_MAX_REROLL_TASKS {
                self.reroll_tasks = self.reroll_tasks.saturating_add(1);
            }
            // Defensive: clamp now_ms (unused, but keeps the silly "dead store"
            // lint quiet without touching surrounding logic).
            let _ = now_ms;
            return true;
        }
        false
    }
}

/// Payload returned from `BountyTasks::claim_reward`. Lua bindings pack this
/// into a table; native call sites (combat / quest hooks) consume directly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BountyTaskReward {
    pub race_id: u16,
    pub exp: u32,
    pub bounty_points: u8,
    pub grade: BountyTaskGrade,
}

// ─────────────────────────────────────────────────────────────────────────────
// DB row round-trip — companion of `database::queries::PlayerBountyTasksRow`.
//
// Wiring is intentionally one-directional: the player crate doesn't depend on
// `database::queries`, so we expose plain accessor methods and let the caller
// in `server::protocol::game_loop` build the DB row. This keeps the dep graph
// flat (no circular references between creatures/ and database/).
// ─────────────────────────────────────────────────────────────────────────────

impl BountyTasks {
    /// Pack the in-memory state into the field tuple persisted in
    /// `player_bounty_tasks`. Caller copies into `PlayerBountyTasksRow`.
    /// The blob fields use the `serialize_*_lists` helpers above.
    pub fn db_snapshot(&self) -> BountyTasksDbSnapshot {
        BountyTasksDbSnapshot {
            state: self.state.as_u8(),
            difficulty: self.selected_difficulty.as_u8(),
            bounty_points: self.bounty_points,
            reroll_tokens: self.reroll_tasks,
            free_reroll_ms: self.free_reroll_timestamp_ms,
            active_raceid: self.active_task.race_id,
            active_kills: self.active_task.current_kills,
            active_required_kills: self.active_task.required_kills,
            active_reward_exp: self.active_task.reward_exp,
            active_reward_points: self.active_task.reward_bounty_points,
            active_task_grade: self.active_task.task_grade,
            active_task_difficulty: self.active_task.difficulty,
            talisman_damage_level: self.talisman_tiers[BOUNTY_TALISMAN_DAMAGE].level,
            talisman_lifeleech_level: self.talisman_tiers[BOUNTY_TALISMAN_LIFELEECH].level,
            talisman_loot_level: self.talisman_tiers[BOUNTY_TALISMAN_LOOT].level,
            talisman_bestiary_level: self.talisman_tiers[BOUNTY_TALISMAN_BESTIARY].level,
            preferred_lists_blob: serialize_preferred_lists(&self.preferred_lists),
            current_creatures_list_blob: serialize_creature_list(&self.creature_list),
        }
    }

    /// Inverse of `db_snapshot`. Restores the in-memory state from a row read
    /// out of `player_bounty_tasks`. Idempotent — call again on reload.
    pub fn restore_from_db(&mut self, snap: &BountyTasksDbSnapshot) {
        self.state = BountyTaskState::from_u8(snap.state);
        self.selected_difficulty = BountyTaskDifficulty::from_u8(snap.difficulty);
        self.bounty_points = snap.bounty_points;
        self.reroll_tasks = snap.reroll_tokens.min(BOUNTY_MAX_REROLL_TASKS);
        self.free_reroll_timestamp_ms = snap.free_reroll_ms;

        self.active_task = BountyTaskActive {
            race_id: snap.active_raceid,
            required_kills: snap.active_required_kills,
            current_kills: snap.active_kills,
            reward_exp: snap.active_reward_exp,
            reward_bounty_points: snap.active_reward_points,
            task_grade: snap.active_task_grade,
            difficulty: snap.active_task_difficulty,
            task_index: 0,
        };

        // Talisman levels — recalculate the protocol/cached fields.
        let levels = [
            snap.talisman_damage_level,
            snap.talisman_lifeleech_level,
            snap.talisman_loot_level,
            snap.talisman_bestiary_level,
        ];
        for (i, lvl) in levels.iter().enumerate() {
            self.talisman_tiers[i].level = *lvl;
            self.talisman_levels[i] = *lvl;
            let mut tier = self.talisman_tiers[i];
            recalculate_talisman_bonuses(&mut tier, i as u8);
            self.talisman_tiers[i] = tier;
        }

        self.preferred_lists = deserialize_preferred_lists(&snap.preferred_lists_blob);
        if self.preferred_lists.is_empty() {
            self.initialize_list_slots();
        }
        self.creature_list = deserialize_creature_list(&snap.current_creatures_list_blob);

        // Mirror legacy fields so the existing icon path stays consistent.
        self.current_race = self.active_task.race_id;
        self.kills_done = self.active_task.current_kills as u32;
        self.kills_needed = self.active_task.required_kills as u32;
        self.difficulty = self.active_task.difficulty;
    }
}

/// Plain-data shape mirroring `database::queries::PlayerBountyTasksRow`.
/// Lives here so the player crate doesn't depend on the DB crate; the
/// game_loop layer copies fields between the two.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BountyTasksDbSnapshot {
    pub state: u8,
    pub difficulty: u8,
    pub bounty_points: u32,
    pub reroll_tokens: u8,
    pub free_reroll_ms: i64,
    pub active_raceid: u16,
    pub active_kills: u16,
    pub active_required_kills: u16,
    pub active_reward_exp: u32,
    pub active_reward_points: u8,
    pub active_task_grade: u8,
    pub active_task_difficulty: u8,
    pub talisman_damage_level: u8,
    pub talisman_lifeleech_level: u8,
    pub talisman_loot_level: u8,
    pub talisman_bestiary_level: u8,
    pub preferred_lists_blob: Vec<u8>,
    pub current_creatures_list_blob: Vec<u8>,
}

// ─────────────────────────────────────────────────────────────────────────────
// Talisman maths (free functions — match C++ static methods)
// ─────────────────────────────────────────────────────────────────────────────

/// Mirrors C++ `IOBountyTasks::getTalismanUpgradeCost`.
pub fn talisman_upgrade_cost(current_level: u8) -> u16 {
    5u16.saturating_add((current_level as u16).saturating_mul(12))
}

/// Mirrors C++ `IOBountyTasks::getTalismanBonusHundredths`.
///
/// Paths 0-2 (Damage, Life Leech, Loot):
///   L1=2.5%, +0.5%/lvl until L26=15.0%, then +0.25%/lvl until L166=50.0%.
/// Path 3 (Bestiary):
///   +1%/lvl until L20=20%, then +0.5%/lvl until L180=100%.
pub fn talisman_bonus_hundredths(level: u8, path_index: u8) -> u32 {
    if level == 0 { return 0; }
    let l = level as u32;
    match path_index {
        x if x == BOUNTY_TALISMAN_DAMAGE as u8
            || x == BOUNTY_TALISMAN_LIFELEECH as u8
            || x == BOUNTY_TALISMAN_LOOT as u8 =>
        {
            if l <= 26 {
                250 + (l - 1) * 50
            } else {
                (1500 + (l - 26) * 25).min(5000)
            }
        }
        x if x == BOUNTY_TALISMAN_BESTIARY as u8 => {
            if l <= 20 {
                l * 100
            } else {
                (2000 + (l - 20) * 50).min(10000)
            }
        }
        _ => 0,
    }
}

/// Max level for a path (cap from `talisman_bonus_hundredths`).
pub fn talisman_max_level(path_index: u8) -> u8 {
    match path_index {
        x if x == BOUNTY_TALISMAN_BESTIARY as u8 => 180,
        _ => 166, // 0,1,2 + fallback
    }
}

/// Mirrors C++ `IOBountyTasks::recalculateTalismanBonuses`.
pub fn recalculate_talisman_bonuses(tier: &mut BountyTalismanTier, path_index: u8) {
    if tier.level == 0 {
        tier.multiplier1 = 0;
        tier.multiplier2 = 0;
        tier.is_actived_upgrade = 1;
        tier.bonus_hundredths = 0;
        tier.bounty_points_to_upgrade = talisman_upgrade_cost(0);
        return;
    }

    tier.multiplier1 = tier.level;
    tier.multiplier2 = 0;
    tier.bonus_hundredths = talisman_bonus_hundredths(tier.level, path_index);

    let max_level = talisman_max_level(path_index);
    if tier.level >= max_level {
        tier.is_actived_upgrade = 0;
        tier.bounty_points_to_upgrade = 0;
    } else {
        tier.is_actived_upgrade = 1;
        tier.bounty_points_to_upgrade = talisman_upgrade_cost(tier.level);
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Difficulty maths
// ─────────────────────────────────────────────────────────────────────────────

/// Random kill count for a difficulty band. Mirrors C++ `IOBountyTasks::getRequiredKills`.
pub fn random_required_kills(difficulty: BountyTaskDifficulty, rng_u32: u32) -> u16 {
    let (min_k, max_k) = match difficulty {
        BountyTaskDifficulty::Beginner => (50u16, 100u16),
        BountyTaskDifficulty::Adept => (100, 200),
        BountyTaskDifficulty::Expert => (200, 300),
        BountyTaskDifficulty::Master => (300, 600),
    };
    let span = (max_k - min_k + 1) as u32;
    let pick = rng_u32 % span;
    min_k + pick as u16
}

/// Random exp multiplier for a difficulty band. Mirrors C++ `IOBountyTasks::getExpReward`.
pub fn random_exp_reward(difficulty: BountyTaskDifficulty, creature_exp: u32, rng_u32: u32) -> u32 {
    let (min_m, max_m) = match difficulty {
        BountyTaskDifficulty::Beginner => (30u32, 50u32),
        BountyTaskDifficulty::Adept => (70, 100),
        BountyTaskDifficulty::Expert => (150, 200),
        BountyTaskDifficulty::Master => (300, 400),
    };
    let span = max_m - min_m + 1;
    let pick = rng_u32 % span;
    let mult = min_m + pick;
    creature_exp.saturating_mul(mult)
}

/// Bounty points reward for a difficulty band. Mirrors C++ `IOBountyTasks::getBountyPointsReward`.
pub fn bounty_points_reward(difficulty: BountyTaskDifficulty) -> u8 {
    match difficulty {
        BountyTaskDifficulty::Beginner => 3,
        BountyTaskDifficulty::Adept => 7,
        BountyTaskDifficulty::Expert => 16,
        BountyTaskDifficulty::Master => 27,
    }
}

/// Returns true if a creature's bestiary stars qualify for the given difficulty.
/// Mirrors the switch inside C++ `generateCreatureList`.
pub fn difficulty_accepts_stars(difficulty: BountyTaskDifficulty, stars: u8) -> bool {
    match difficulty {
        BountyTaskDifficulty::Beginner => stars <= 1,
        BountyTaskDifficulty::Adept => stars <= 3,
        BountyTaskDifficulty::Expert => (2..=5).contains(&stars),
        BountyTaskDifficulty::Master => stars >= 4,
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Cheap RNG (deterministic, reproducible) — mirrors `uniform_random` usage.
// We don't pull `rand` here because it's not in the player crate's dep tree
// and we only need ~8 random rolls per generate(). Splitmix64 is plenty.
// ─────────────────────────────────────────────────────────────────────────────

/// Splitmix64 step. Returns a fresh u64; updates state.
#[inline]
pub fn splitmix64_step(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

// ─────────────────────────────────────────────────────────────────────────────
// XML loader (loads bestiary monster set used as the bounty creature pool).
//
// The C++ implementation pulls from `g_game().getBestiaryList()` — a global
// in-memory map populated by the bestiary loader. Here we accept the same
// map externally so the loader stays decoupled. `BountyMonsterEntry` carries
// only the fields `generateCreatureList` actually consumes.
// ─────────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BountyMonsterEntry {
    pub race_id: u16,
    pub bestiary_stars: u8,
    pub experience: u32,
    pub is_preyable: bool,
    pub is_prey_exclusive: bool,
}

/// Picks 3 (`BOUNTY_MAX_CREATURES`) creatures from `pool` matching the
/// difficulty filter + preferred/unwanted hints. Mirrors C++
/// `IOBountyTasks::generateCreatureList` body, *minus* the player-facing
/// side-effects (state mutation, packet send) which the caller drives.
///
/// Returns the populated `Vec<BountyCreatureEntry>` so callers can write it
/// straight into `BountyTasks::creature_list`.
pub fn generate_creature_list(
    pool: &[BountyMonsterEntry],
    difficulty: BountyTaskDifficulty,
    preferred: &std::collections::HashSet<u16>,
    unwanted: &std::collections::HashSet<u16>,
    rng_seed: u64,
) -> Vec<BountyCreatureEntry> {
    let mut state = if rng_seed == 0 { 0xC0FFEE_DEAD_BEEFu64 } else { rng_seed };
    let mut out: Vec<BountyCreatureEntry> = Vec::with_capacity(BOUNTY_MAX_CREATURES);

    if pool.len() < 36 {
        // C++ also bails when bestiary < 36 entries (same heuristic).
        return out;
    }

    let max_index = (pool.len() - 1) as u32;
    let mut tries = 0u32;
    let mut blacklist: Vec<u16> = Vec::with_capacity(BOUNTY_MAX_CREATURES + 16);

    while out.len() < BOUNTY_MAX_CREATURES && tries < 1000 {
        tries += 1;
        let r = (splitmix64_step(&mut state) as u32) % (max_index + 1);
        let entry = &pool[r as usize];
        let race_id = entry.race_id;
        if race_id == 0 { continue; }
        if blacklist.contains(&race_id) { continue; }
        if unwanted.contains(&race_id) { continue; }
        if entry.experience == 0 || !entry.is_preyable || entry.is_prey_exclusive { continue; }

        let mut valid = difficulty_accepts_stars(difficulty, entry.bestiary_stars);
        if !valid {
            // Preferred bypasses the difficulty filter (C++ semantics).
            if preferred.contains(&race_id) {
                valid = true;
            } else {
                continue;
            }
        }
        if !valid { continue; }

        blacklist.push(race_id);

        let kills_rng = splitmix64_step(&mut state) as u32;
        let exp_rng = splitmix64_step(&mut state) as u32;
        let grade_roll = (splitmix64_step(&mut state) as u32) % 100 + 1; // 1..=100

        let required_kills = random_required_kills(difficulty, kills_rng);
        let mut reward_exp = random_exp_reward(difficulty, entry.experience, exp_rng);
        let mut reward_points = bounty_points_reward(difficulty);

        let task_grade = if grade_roll <= 2 {
            reward_exp = reward_exp.saturating_mul(4);
            reward_points = reward_points.saturating_mul(4).min(255);
            BountyTaskGrade::Gold
        } else if grade_roll <= 10 {
            reward_exp = reward_exp.saturating_mul(2);
            reward_points = reward_points.saturating_mul(2).min(255);
            BountyTaskGrade::Silver
        } else {
            BountyTaskGrade::Normal
        };

        out.push(BountyCreatureEntry {
            race_id,
            required_kills,
            reward_exp,
            reward_bounty_points: reward_points,
            current_kills: 0,
            claim_reward_type: 0, // BOUNTY_CLAIM_SELECT_TASK
            task_grade: task_grade.as_u8(),
            task_index: out.len() as u8,
        });
    }
    out
}

// ─────────────────────────────────────────────────────────────────────────────
// BLOB serialization (matches the C++ wire format used by the DB columns
// `preferred_lists` and `current_creatures_list`).
// ─────────────────────────────────────────────────────────────────────────────

/// Serialize `preferred_lists` as 5 bytes per slot: `u8 actived | u16 preferred | u16 unwanted`.
pub fn serialize_preferred_lists(slots: &[BountyListSlot]) -> Vec<u8> {
    let mut out = Vec::with_capacity(slots.len() * 5);
    for s in slots {
        out.push(s.actived_list);
        out.extend_from_slice(&s.preferred_race_id.to_le_bytes());
        out.extend_from_slice(&s.unwanted_race_id.to_le_bytes());
    }
    out
}

/// Mirror of `serialize_preferred_lists`. Tolerates trailing bytes by
/// truncating to a multiple of 5.
pub fn deserialize_preferred_lists(data: &[u8]) -> Vec<BountyListSlot> {
    let mut out = Vec::with_capacity(data.len() / 5);
    let mut i = 0;
    while i + 5 <= data.len() {
        out.push(BountyListSlot {
            actived_list: data[i],
            preferred_race_id: u16::from_le_bytes([data[i + 1], data[i + 2]]),
            unwanted_race_id: u16::from_le_bytes([data[i + 3], data[i + 4]]),
        });
        i += 5;
    }
    out
}

/// Serialize the creature list as 14 bytes per entry — see C++
/// `iologindata_save_player.cpp:771` for the byte layout.
pub fn serialize_creature_list(list: &[BountyCreatureEntry]) -> Vec<u8> {
    let mut out = Vec::with_capacity(list.len() * 14);
    for c in list {
        out.extend_from_slice(&c.race_id.to_le_bytes());
        out.extend_from_slice(&c.required_kills.to_le_bytes());
        out.extend_from_slice(&c.reward_exp.to_le_bytes());
        out.push(c.reward_bounty_points);
        out.extend_from_slice(&c.current_kills.to_le_bytes());
        out.push(c.claim_reward_type);
        out.push(c.task_grade);
        out.push(c.task_index);
    }
    out
}

/// Mirror of `serialize_creature_list`.
pub fn deserialize_creature_list(data: &[u8]) -> Vec<BountyCreatureEntry> {
    let mut out = Vec::with_capacity(data.len() / 14);
    let mut i = 0;
    while i + 14 <= data.len() {
        out.push(BountyCreatureEntry {
            race_id: u16::from_le_bytes([data[i], data[i + 1]]),
            required_kills: u16::from_le_bytes([data[i + 2], data[i + 3]]),
            reward_exp: u32::from_le_bytes([data[i + 4], data[i + 5], data[i + 6], data[i + 7]]),
            reward_bounty_points: data[i + 8],
            current_kills: u16::from_le_bytes([data[i + 9], data[i + 10]]),
            claim_reward_type: data[i + 11],
            task_grade: data[i + 12],
            task_index: data[i + 13],
        });
        i += 14;
    }
    out
}

// ─────────────────────────────────────────────────────────────────────────────
// Legacy free-function helpers (kept for callsites that haven't migrated).
// ─────────────────────────────────────────────────────────────────────────────

pub fn get_kills(storage: &HashMap<i32, i32>, bounty_id: u16) -> u32 {
    storage.get(&(116_000 + bounty_id as i32)).copied().unwrap_or(0).max(0) as u32
}

pub fn add_kill(storage: &mut HashMap<i32, i32>, bounty_id: u16) {
    let current = get_kills(storage, bounty_id);
    storage.insert(116_000 + bounty_id as i32, (current + 1) as i32);
}

pub fn is_completed(storage: &HashMap<i32, i32>, bounty_id: u16, required: u32) -> bool {
    get_kills(storage, bounty_id) >= required
}

pub fn reset(storage: &mut HashMap<i32, i32>, bounty_id: u16) {
    storage.remove(&(116_000 + bounty_id as i32));
}

// ─────────────────────────────────────────────────────────────────────────────
// Tests — 14 tests covering enums, talisman maths, generation pipeline,
// blob serialization round-trip, kill tracking, and back-compat helpers.
// ─────────────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn talisman_cost_progression() {
        // 5, 17, 29, 41, 53...
        assert_eq!(talisman_upgrade_cost(0), 5);
        assert_eq!(talisman_upgrade_cost(1), 17);
        assert_eq!(talisman_upgrade_cost(2), 29);
        assert_eq!(talisman_upgrade_cost(10), 125);
    }

    #[test]
    fn talisman_bonus_paths_0_2() {
        // L1 = 250 (2.5%), L2 = 300, L26 = 1500, L27 = 1525, L166 = 5000 (cap).
        for path in [BOUNTY_TALISMAN_DAMAGE as u8, BOUNTY_TALISMAN_LIFELEECH as u8, BOUNTY_TALISMAN_LOOT as u8] {
            assert_eq!(talisman_bonus_hundredths(0, path), 0);
            assert_eq!(talisman_bonus_hundredths(1, path), 250);
            assert_eq!(talisman_bonus_hundredths(2, path), 300);
            assert_eq!(talisman_bonus_hundredths(26, path), 1500);
            assert_eq!(talisman_bonus_hundredths(27, path), 1525);
            assert_eq!(talisman_bonus_hundredths(166, path), 5000);
            assert_eq!(talisman_bonus_hundredths(200, path), 5000); // capped
        }
    }

    #[test]
    fn talisman_bonus_path_3_bestiary() {
        let p = BOUNTY_TALISMAN_BESTIARY as u8;
        assert_eq!(talisman_bonus_hundredths(0, p), 0);
        assert_eq!(talisman_bonus_hundredths(1, p), 100);
        assert_eq!(talisman_bonus_hundredths(20, p), 2000);
        assert_eq!(talisman_bonus_hundredths(21, p), 2050);
        assert_eq!(talisman_bonus_hundredths(180, p), 10000);
        assert_eq!(talisman_bonus_hundredths(250, p), 10000); // capped
    }

    #[test]
    fn recalculate_talisman_zero_level() {
        let mut t = BountyTalismanTier::default();
        recalculate_talisman_bonuses(&mut t, 0);
        assert_eq!(t.is_actived_upgrade, 1);
        assert_eq!(t.bounty_points_to_upgrade, 5);
        assert_eq!(t.bonus_hundredths, 0);
        assert_eq!(t.multiplier1, 0);
        assert_eq!(t.multiplier2, 0);
    }

    #[test]
    fn recalculate_talisman_at_max() {
        let mut t = BountyTalismanTier { level: 166, ..Default::default() };
        recalculate_talisman_bonuses(&mut t, BOUNTY_TALISMAN_DAMAGE as u8);
        assert_eq!(t.is_actived_upgrade, 0);
        assert_eq!(t.bounty_points_to_upgrade, 0);
        assert_eq!(t.bonus_hundredths, 5000);
        assert_eq!(t.multiplier1, 166);

        let mut b = BountyTalismanTier { level: 180, ..Default::default() };
        recalculate_talisman_bonuses(&mut b, BOUNTY_TALISMAN_BESTIARY as u8);
        assert_eq!(b.is_actived_upgrade, 0);
        assert_eq!(b.bonus_hundredths, 10000);
    }

    #[test]
    fn difficulty_min_levels_match_cpp() {
        assert_eq!(BountyTaskDifficulty::Beginner.min_level(), 8);
        assert_eq!(BountyTaskDifficulty::Adept.min_level(), 30);
        assert_eq!(BountyTaskDifficulty::Expert.min_level(), 150);
        assert_eq!(BountyTaskDifficulty::Master.min_level(), 300);
    }

    #[test]
    fn difficulty_accepts_stars_table() {
        // Beginner: 0,1; Adept: 0..=3; Expert: 2..=5; Master: >=4.
        assert!(difficulty_accepts_stars(BountyTaskDifficulty::Beginner, 0));
        assert!(difficulty_accepts_stars(BountyTaskDifficulty::Beginner, 1));
        assert!(!difficulty_accepts_stars(BountyTaskDifficulty::Beginner, 2));
        assert!(difficulty_accepts_stars(BountyTaskDifficulty::Adept, 3));
        assert!(!difficulty_accepts_stars(BountyTaskDifficulty::Adept, 4));
        assert!(!difficulty_accepts_stars(BountyTaskDifficulty::Expert, 1));
        assert!(difficulty_accepts_stars(BountyTaskDifficulty::Expert, 4));
        assert!(!difficulty_accepts_stars(BountyTaskDifficulty::Expert, 6));
        assert!(!difficulty_accepts_stars(BountyTaskDifficulty::Master, 3));
        assert!(difficulty_accepts_stars(BountyTaskDifficulty::Master, 4));
        assert!(difficulty_accepts_stars(BountyTaskDifficulty::Master, 6));
    }

    #[test]
    fn generate_returns_3_creatures_when_enough_pool() {
        // Build 50 entries spanning star bands so any difficulty has matches.
        let mut pool = Vec::new();
        for i in 0u16..50 {
            pool.push(BountyMonsterEntry {
                race_id: 100 + i,
                bestiary_stars: (i % 7) as u8, // 0..6
                experience: 50 + i as u32 * 5,
                is_preyable: true,
                is_prey_exclusive: false,
            });
        }
        let preferred = HashSet::new();
        let unwanted = HashSet::new();
        let list = generate_creature_list(&pool, BountyTaskDifficulty::Adept, &preferred, &unwanted, 1234);
        assert_eq!(list.len(), 3);
        // Each entry has unique race_id.
        let mut ids: Vec<u16> = list.iter().map(|e| e.race_id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), 3);
        // Task indices are 0/1/2.
        assert_eq!(list[0].task_index, 0);
        assert_eq!(list[1].task_index, 1);
        assert_eq!(list[2].task_index, 2);
        // required_kills ∈ [100, 200] for Adept.
        for c in &list {
            assert!((100..=200).contains(&c.required_kills));
        }
    }

    #[test]
    fn generate_skips_prey_exclusive_and_zero_exp() {
        let mut pool = Vec::new();
        for i in 0u16..40 {
            pool.push(BountyMonsterEntry {
                race_id: 200 + i,
                bestiary_stars: 1,
                experience: if i % 3 == 0 { 0 } else { 100 }, // some zeros
                is_preyable: i % 4 != 0, // some not preyable
                is_prey_exclusive: i % 5 == 0, // some exclusive
            });
        }
        let preferred = HashSet::new();
        let unwanted = HashSet::new();
        let list = generate_creature_list(&pool, BountyTaskDifficulty::Beginner, &preferred, &unwanted, 7);
        for c in &list {
            // Find the source entry — must satisfy all three filters.
            let src = pool.iter().find(|e| e.race_id == c.race_id).unwrap();
            assert!(src.experience > 0);
            assert!(src.is_preyable);
            assert!(!src.is_prey_exclusive);
        }
    }

    #[test]
    fn generate_respects_unwanted() {
        let mut pool = Vec::new();
        for i in 0u16..40 {
            pool.push(BountyMonsterEntry {
                race_id: 300 + i,
                bestiary_stars: 1, // all Beginner-eligible
                experience: 100,
                is_preyable: true,
                is_prey_exclusive: false,
            });
        }
        let mut unwanted = HashSet::new();
        unwanted.insert(310u16);
        unwanted.insert(311u16);
        unwanted.insert(312u16);
        let preferred = HashSet::new();
        // Run a few seeds, all should avoid the unwanted set.
        for seed in [1u64, 2, 3, 4, 5, 6] {
            let list = generate_creature_list(&pool, BountyTaskDifficulty::Beginner, &preferred, &unwanted, seed);
            for c in &list {
                assert!(!unwanted.contains(&c.race_id));
            }
        }
    }

    #[test]
    fn generate_too_small_pool_returns_empty() {
        let pool: Vec<BountyMonsterEntry> = (0..20).map(|i| BountyMonsterEntry {
            race_id: 400 + i,
            bestiary_stars: 1,
            experience: 100,
            is_preyable: true,
            is_prey_exclusive: false,
        }).collect();
        let preferred = HashSet::new();
        let unwanted = HashSet::new();
        let list = generate_creature_list(&pool, BountyTaskDifficulty::Beginner, &preferred, &unwanted, 42);
        assert!(list.is_empty());
    }

    #[test]
    fn track_kill_advances_active_task() {
        let mut bt = BountyTasks::default();
        bt.state = BountyTaskState::Active;
        bt.active_task = BountyTaskActive {
            race_id: 999,
            required_kills: 3,
            current_kills: 0,
            ..Default::default()
        };
        assert!(!bt.track_kill(123)); // non-matching race
        assert_eq!(bt.active_task.current_kills, 0);
        assert!(!bt.track_kill(999));
        assert_eq!(bt.active_task.current_kills, 1);
        assert!(!bt.track_kill(999));
        assert!(bt.track_kill(999)); // 3rd kill completes
        assert_eq!(bt.state, BountyTaskState::Completed);
        // Subsequent kills are no-ops.
        assert!(!bt.track_kill(999));
        assert_eq!(bt.active_task.current_kills, 3);
    }

    #[test]
    fn talisman_bonus_for_gates_correctly() {
        let mut bt = BountyTasks::default();
        // Inactive — no bonus.
        bt.talisman_tiers[BOUNTY_TALISMAN_DAMAGE].bonus_hundredths = 1500;
        assert_eq!(bt.talisman_bonus_for(42, BOUNTY_TALISMAN_DAMAGE), 0);

        // Equip but no active task — still 0.
        bt.talisman_equipped = true;
        assert_eq!(bt.talisman_bonus_for(42, BOUNTY_TALISMAN_DAMAGE), 0);

        // Active but mismatched race — 0.
        bt.state = BountyTaskState::Active;
        bt.active_task.race_id = 100;
        assert_eq!(bt.talisman_bonus_for(42, BOUNTY_TALISMAN_DAMAGE), 0);

        // Race matches → bonus delivered.
        bt.active_task.race_id = 42;
        assert_eq!(bt.talisman_bonus_for(42, BOUNTY_TALISMAN_DAMAGE), 1500);

        // Bad path index → 0.
        assert_eq!(bt.talisman_bonus_for(42, 99), 0);
    }

    #[test]
    fn preferred_list_blob_round_trip() {
        let slots = vec![
            BountyListSlot { actived_list: 1, preferred_race_id: 100, unwanted_race_id: 200 },
            BountyListSlot { actived_list: 0, preferred_race_id: 0, unwanted_race_id: 0 },
            BountyListSlot { actived_list: 1, preferred_race_id: 65535, unwanted_race_id: 1 },
        ];
        let bytes = serialize_preferred_lists(&slots);
        assert_eq!(bytes.len(), 15);
        let back = deserialize_preferred_lists(&bytes);
        assert_eq!(slots, back);
    }

    #[test]
    fn creature_list_blob_round_trip() {
        let list = vec![
            BountyCreatureEntry {
                race_id: 42, required_kills: 100, reward_exp: 5_000_000,
                reward_bounty_points: 7, current_kills: 12,
                claim_reward_type: 2, task_grade: 1, task_index: 0,
            },
            BountyCreatureEntry {
                race_id: 7, required_kills: 200, reward_exp: 99_999_999,
                reward_bounty_points: 27, current_kills: 200,
                claim_reward_type: 0, task_grade: 2, task_index: 1,
            },
        ];
        let bytes = serialize_creature_list(&list);
        assert_eq!(bytes.len(), 28);
        let back = deserialize_creature_list(&bytes);
        assert_eq!(list, back);
    }

    #[test]
    fn initialize_list_slots_idempotent() {
        let mut bt = BountyTasks::default();
        bt.initialize_list_slots();
        assert_eq!(bt.preferred_lists.len(), BOUNTY_MAX_LIST_SLOTS);
        assert_eq!(bt.preferred_lists[0].actived_list, 1);
        assert_eq!(bt.preferred_lists[1].actived_list, 0);
        assert_eq!(bt.talisman_tiers[0].is_actived_upgrade, 1);
        assert_eq!(bt.talisman_tiers[0].bounty_points_to_upgrade, 5);

        // Calling again must not reset.
        bt.preferred_lists[0].preferred_race_id = 12345;
        bt.initialize_list_slots();
        assert_eq!(bt.preferred_lists[0].preferred_race_id, 12345);
    }

    #[test]
    fn legacy_storage_round_trip() {
        let mut bt = BountyTasks::default();
        bt.current_race = 4242;
        bt.kills_done = 7;
        bt.kills_needed = 50;
        bt.difficulty = 2;
        bt.reward_tier = 1;
        bt.offers = vec![1, 2, 3];

        let mut storage = HashMap::new();
        bt.save_to_storage(&mut storage);

        let mut bt2 = BountyTasks::default();
        bt2.load_from_storage(&storage);
        assert_eq!(bt2.current_race, 4242);
        assert_eq!(bt2.kills_done, 7);
        assert_eq!(bt2.kills_needed, 50);
        assert_eq!(bt2.difficulty, 2);
        assert_eq!(bt2.reward_tier, 1);
        assert_eq!(bt2.offers, vec![1, 2, 3]);
    }

    #[test]
    fn legacy_add_kill_still_works() {
        let mut bt = BountyTasks::default();
        bt.current_race = 100;
        bt.kills_needed = 2;
        assert!(!bt.add_kill(99));
        assert!(!bt.add_kill(100));
        assert_eq!(bt.kills_done, 1);
        // Second matching kill completes (kills_done becomes 2 == kills_needed).
        assert!(bt.add_kill(100));
        assert_eq!(bt.kills_done, 2);
    }

    #[test]
    fn enums_round_trip_via_u8() {
        assert_eq!(BountyTaskState::from_u8(0).as_u8(), 0);
        assert_eq!(BountyTaskState::from_u8(1).as_u8(), 1);
        assert_eq!(BountyTaskState::from_u8(2).as_u8(), 2);
        assert_eq!(BountyTaskState::from_u8(3).as_u8(), 3);
        assert_eq!(BountyTaskState::from_u8(99), BountyTaskState::None); // fallback

        assert_eq!(BountyTaskDifficulty::from_u8(0).as_u8(), 0);
        assert_eq!(BountyTaskDifficulty::from_u8(3).as_u8(), 3);
        assert_eq!(BountyTaskDifficulty::from_u8(99), BountyTaskDifficulty::Beginner);

        assert_eq!(BountyTaskGrade::from_u8(0), BountyTaskGrade::Normal);
        assert_eq!(BountyTaskGrade::from_u8(1), BountyTaskGrade::Silver);
        assert_eq!(BountyTaskGrade::from_u8(2), BountyTaskGrade::Gold);
        assert_eq!(BountyTaskGrade::from_u8(99), BountyTaskGrade::Normal);
    }

    // ─────────────────────────────────────────────────────────────────────
    // Sessao 71 — claim/reset/Lua-facing helpers
    // ─────────────────────────────────────────────────────────────────────

    fn make_active(race_id: u16, kills: u16, required: u16) -> BountyTasks {
        let mut bt = BountyTasks::default();
        bt.state = BountyTaskState::Active;
        bt.active_task = BountyTaskActive {
            race_id,
            current_kills: kills,
            required_kills: required,
            reward_exp: 50_000,
            reward_bounty_points: 7,
            task_grade: BountyTaskGrade::Normal as u8,
            difficulty: BountyTaskDifficulty::Adept as u8,
            task_index: 0,
        };
        bt
    }

    #[test]
    fn get_task_progress_keys_by_race_id() {
        let bt = make_active(123, 7, 50);
        assert_eq!(bt.get_task_progress(123), 7);
        // Mismatched race -> 0 (no leakage from another tracked race).
        assert_eq!(bt.get_task_progress(456), 0);
    }

    #[test]
    fn is_task_complete_requires_state_and_match() {
        let mut bt = make_active(42, 50, 50);
        // Active state with full kills is NOT yet "complete" — track_kill flips state.
        assert!(!bt.is_task_complete(42));
        bt.state = BountyTaskState::Completed;
        assert!(bt.is_task_complete(42));
        // Wrong race -> false even when completed.
        assert!(!bt.is_task_complete(99));
    }

    #[test]
    fn claim_reward_pays_out_and_clears_active() {
        let mut bt = make_active(42, 50, 50);
        bt.state = BountyTaskState::Completed;
        bt.bounty_points = 10;

        let reward = bt.claim_reward(42).expect("first claim returns Some");
        assert_eq!(reward.race_id, 42);
        assert_eq!(reward.exp, 50_000);
        assert_eq!(reward.bounty_points, 7);
        assert_eq!(reward.grade, BountyTaskGrade::Normal);

        // Bounty points credited.
        assert_eq!(bt.bounty_points, 17);
        // Active task cleared and state reset.
        assert_eq!(bt.state, BountyTaskState::None);
        assert_eq!(bt.active_task.race_id, 0);
        assert_eq!(bt.current_race, 0);
    }

    #[test]
    fn claim_reward_guards_against_double_claim() {
        let mut bt = make_active(42, 50, 50);
        bt.state = BountyTaskState::Completed;
        assert!(bt.claim_reward(42).is_some());
        // Second claim must return None — no exp/bounty point inflation.
        let pts_before = bt.bounty_points;
        assert!(bt.claim_reward(42).is_none());
        assert_eq!(bt.bounty_points, pts_before);
    }

    #[test]
    fn claim_reward_rejects_when_active_not_complete() {
        let mut bt = make_active(42, 25, 50); // half-done
        // Still Active, not Completed -> reject.
        assert!(bt.claim_reward(42).is_none());
        // State unchanged.
        assert_eq!(bt.state, BountyTaskState::Active);
        assert_eq!(bt.active_task.race_id, 42);
    }

    #[test]
    fn reset_if_due_first_touch_grants_token() {
        let mut bt = BountyTasks::default();
        // Day 19_750 epoch (arbitrary — Apr 30, 2024).
        let now = 1_714_435_200u64;
        assert!(bt.reset_if_due(now));
        assert_eq!(bt.reroll_tasks, 1);
        // Subsequent same-day call is a no-op.
        assert!(!bt.reset_if_due(now + 100));
        assert_eq!(bt.reroll_tasks, 1);
    }

    #[test]
    fn reset_if_due_grants_one_token_per_utc_midnight() {
        let mut bt = BountyTasks::default();
        let day0 = 86_400u64; // Jan 2 1970 00:00 UTC
        assert!(bt.reset_if_due(day0));
        assert_eq!(bt.reroll_tasks, 1);

        // Same day, mid-day -> no reset.
        assert!(!bt.reset_if_due(day0 + 30_000));
        assert_eq!(bt.reroll_tasks, 1);

        // Cross UTC midnight -> +1 token.
        let day1 = day0 + 86_400;
        assert!(bt.reset_if_due(day1));
        assert_eq!(bt.reroll_tasks, 2);

        // Skip 5 days, only 1 token credited per call (no make-up grant —
        // matches C++ semantics: the daily reroll is a quota refresh, not a
        // backfill).
        let day6 = day1 + 5 * 86_400;
        assert!(bt.reset_if_due(day6));
        assert_eq!(bt.reroll_tasks, 3);
    }

    #[test]
    fn reset_if_due_caps_at_max_reroll_tokens() {
        let mut bt = BountyTasks::default();
        bt.reroll_tasks = BOUNTY_MAX_REROLL_TASKS; // already capped
        let now = 86_400u64;
        // First-touch path bumps timestamp but does not exceed cap.
        assert!(bt.reset_if_due(now));
        assert_eq!(bt.reroll_tasks, BOUNTY_MAX_REROLL_TASKS);

        // Cross midnight again — still capped.
        let next = now + 86_400;
        assert!(bt.reset_if_due(next));
        assert_eq!(bt.reroll_tasks, BOUNTY_MAX_REROLL_TASKS);
    }

    #[test]
    fn db_snapshot_round_trip_preserves_state() {
        let mut bt = BountyTasks::default();
        bt.state = BountyTaskState::Active;
        bt.selected_difficulty = BountyTaskDifficulty::Expert;
        bt.bounty_points = 1234;
        bt.reroll_tasks = 4;
        bt.free_reroll_timestamp_ms = 1_700_000_000_000;
        bt.active_task = BountyTaskActive {
            race_id: 555,
            required_kills: 250,
            current_kills: 47,
            reward_exp: 9_999_999,
            reward_bounty_points: 27,
            task_grade: BountyTaskGrade::Silver as u8,
            difficulty: BountyTaskDifficulty::Expert as u8,
            task_index: 0,
        };
        bt.talisman_tiers[BOUNTY_TALISMAN_DAMAGE].level = 5;
        bt.talisman_tiers[BOUNTY_TALISMAN_LOOT].level = 10;
        bt.talisman_tiers[BOUNTY_TALISMAN_BESTIARY].level = 25;
        bt.preferred_lists = vec![BountyListSlot {
            actived_list: 1,
            preferred_race_id: 100,
            unwanted_race_id: 200,
        }];
        bt.creature_list = vec![BountyCreatureEntry {
            race_id: 7, required_kills: 50, reward_exp: 1000,
            reward_bounty_points: 3, current_kills: 0,
            claim_reward_type: 0, task_grade: 0, task_index: 0,
        }];

        let snap = bt.db_snapshot();
        let mut bt2 = BountyTasks::default();
        bt2.restore_from_db(&snap);

        assert_eq!(bt2.state, BountyTaskState::Active);
        assert_eq!(bt2.selected_difficulty, BountyTaskDifficulty::Expert);
        assert_eq!(bt2.bounty_points, 1234);
        assert_eq!(bt2.reroll_tasks, 4);
        assert_eq!(bt2.free_reroll_timestamp_ms, 1_700_000_000_000);
        assert_eq!(bt2.active_task.race_id, 555);
        assert_eq!(bt2.active_task.current_kills, 47);
        assert_eq!(bt2.active_task.task_grade, BountyTaskGrade::Silver as u8);
        assert_eq!(bt2.talisman_tiers[BOUNTY_TALISMAN_DAMAGE].level, 5);
        assert_eq!(bt2.talisman_tiers[BOUNTY_TALISMAN_LOOT].level, 10);
        assert_eq!(bt2.talisman_tiers[BOUNTY_TALISMAN_BESTIARY].level, 25);
        // Talisman bonus_hundredths recomputed correctly post-restore.
        assert!(bt2.talisman_tiers[BOUNTY_TALISMAN_BESTIARY].bonus_hundredths > 0);
        assert_eq!(bt2.preferred_lists.len(), 1);
        assert_eq!(bt2.preferred_lists[0].preferred_race_id, 100);
        assert_eq!(bt2.creature_list.len(), 1);
        assert_eq!(bt2.creature_list[0].race_id, 7);
        // Legacy mirror fields are populated from active_task.
        assert_eq!(bt2.current_race, 555);
        assert_eq!(bt2.kills_done, 47);
        assert_eq!(bt2.kills_needed, 250);
    }

    #[test]
    fn track_kill_then_claim_full_lifecycle() {
        let mut bt = make_active(7777, 0, 3);
        // 3 kills to complete.
        assert!(!bt.track_kill(7777));
        assert!(!bt.track_kill(7777));
        assert!(bt.track_kill(7777));
        assert_eq!(bt.state, BountyTaskState::Completed);
        assert!(bt.is_task_complete(7777));

        let reward = bt.claim_reward(7777).expect("claim ok");
        assert_eq!(reward.race_id, 7777);

        // Post-claim: a new track_kill on the same race is a no-op (cleared).
        assert!(!bt.track_kill(7777));
        assert!(!bt.is_task_complete(7777));
    }

    #[test]
    fn track_kills_applies_multiplier_and_caps_at_required() {
        let mut bt = make_active(7777, 0, 10);
        assert!(!bt.track_kills(7777, 4));
        assert_eq!(bt.active_task.current_kills, 4);
        assert!(!bt.track_kills(7777, 4));
        assert!(bt.track_kills(7777, 4));
        assert_eq!(bt.active_task.current_kills, 10);
        assert_eq!(bt.state, BountyTaskState::Completed);
    }
}
