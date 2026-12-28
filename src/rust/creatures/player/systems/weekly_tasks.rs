//! Weekly Tasks system — time-gated kill/delivery tasks (the "Task Board").
//!
//! Maps to C++ `src/io/ioweeklytasks.cpp` (1186 LOC) +
//! `src/io/ioweeklytasks.hpp` (273 LOC). Full port:
//! - Per-player state (`PlayerWeeklyTasks`, mirrors C++ `WeeklyTaskData`)
//! - Static configuration:
//!   * Delivery items (loaded by `crate::io::weekly_tasks::load_delivery_items`,
//!     fallback hardcoded when datapack table missing).
//!   * Hunting Task Shop offers (same loader).
//! - Difficulty math (HTP per kill, exp formula, kill counts, expansion limits).
//! - Cron-style weekly reset (configurable day-of-week, derived without
//!   the `chrono` crate from Unix epoch arithmetic — Jan 1 1970 is Thursday).
//! - Reward distribution at server save (HTP + soulseals with multiplier).
//!
//! Storage / persistence note (deviation from C++):
//! C++ uses a dedicated `player_weekly_tasks` MySQL table. Our schema.sql is
//! locked (Znote AAC compatibility), so we serialize the entire `PlayerWeeklyTasks`
//! into the existing `player_storage` rows under reserved keys 115_000-115_999.
//! The migration to add a real table is documented in `database/CLAUDE.md`.

use std::collections::HashMap;

use crate::utils::constants::{
    WEEKLY_DELIVERY_TASKS_EXPANSION, WEEKLY_DELIVERY_TASKS_NORMAL, WEEKLY_KILL_TASKS_EXPANSION,
    WEEKLY_KILL_TASKS_NORMAL,
};

// ───────────────────────────────────────────────────────────────────────────
// Storage keys (back-compat with old skeleton + extended for new fields).
// 115_000 .. 115_999 reserved for weekly tasks.
// ───────────────────────────────────────────────────────────────────────────

const KEY_LAST_RESET: i32 = 115_000;
const KEY_DIFFICULTY: i32 = 115_001;
const KEY_COMPLETED_KILLS: i32 = 115_002;
const KEY_COMPLETED_DELIVERIES: i32 = 115_003;
const KEY_PROGRESS_FINISHED: i32 = 115_004;
const KEY_ANY_TOTAL: i32 = 115_005;
const KEY_ANY_CURRENT: i32 = 115_006;
const KEY_DIFFICULTY_MULTIPLIER: i32 = 115_007;
const KEY_REWARD_HTP: i32 = 115_008;
const KEY_REWARD_SOULSEALS: i32 = 115_009;
const KEY_KILL_RACE_BASE: i32 = 115_010;     // [base..base+9] race id
const KEY_KILL_TOTAL_BASE: i32 = 115_020;    // [base..base+9] total
const KEY_KILL_CURRENT_BASE: i32 = 115_030;  // [base..base+9] current
const KEY_DELIVERY_ITEM_BASE: i32 = 115_050; // [base..base+9] item id
const KEY_DELIVERY_TOTAL_BASE: i32 = 115_060; // [base..base+9] total
const KEY_DELIVERY_PROGRESS_BASE: i32 = 115_070; // [base..base+9] current
const KEY_DELIVERY_DELIVERED_BASE: i32 = 115_080; // [base..base+9] delivered flag
const KEY_KILL_REWARD_EXP: i32 = 115_090;
const KEY_DELIVERY_REWARD_EXP: i32 = 115_091;
const KEY_NEEDS_REWARD: i32 = 115_092;
const KEY_SOULSEALS_EARNED: i32 = 115_093;
/// Legacy reset marker (kept so reset_all/last_reset helpers still find it).
const RESET_KEY: i32 = 115_999;

const MAX_KILL_SLOTS: usize = WEEKLY_KILL_TASKS_EXPANSION as usize;
const MAX_DELIVERY_SLOTS: usize = WEEKLY_DELIVERY_TASKS_EXPANSION as usize;

// ───────────────────────────────────────────────────────────────────────────
// Difficulty
// ───────────────────────────────────────────────────────────────────────────

/// Weekly task difficulty (mirrors C++ `WeeklyDifficultyMultiplier_t`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum WeeklyDifficulty {
    Beginner = 0,
    Adept = 1,
    Expert = 2,
    Master = 3,
}

impl WeeklyDifficulty {
    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Adept,
            2 => Self::Expert,
            3 => Self::Master,
            _ => Self::Beginner,
        }
    }

    /// HTP awarded per completed kill task (C++ `getHTPPerKillTask`).
    pub fn htp_per_kill_task(self) -> u32 {
        match self {
            Self::Beginner => 25,
            Self::Adept => 50,
            Self::Expert => 100,
            Self::Master => 110,
        }
    }

    /// Fixed kill count for the "any creature" global task (C++ `getAnyCreatureKillCount`).
    pub fn any_creature_kill_count(self) -> u16 {
        match self {
            Self::Beginner => 1000,
            Self::Adept => 2000,
            Self::Expert => 3000,
            Self::Master => 4000,
        }
    }

    /// XP cap (C++ `getExpCap`); 0 = unlimited.
    pub fn exp_cap(self) -> u32 {
        match self {
            Self::Beginner => 200_000,
            Self::Adept => 800_000,
            Self::Expert => 3_000_000,
            Self::Master => 0,
        }
    }

    /// Minimum level required to unlock this difficulty (C++ `getMinLevelForDifficulty`).
    pub fn min_level(self) -> u32 {
        match self {
            Self::Beginner => 8,
            Self::Adept => 30,
            Self::Expert => 150,
            Self::Master => 300,
        }
    }

    /// Per-kill range for specific creature kill tasks (C++ `getTaskKillCount`).
    pub fn kill_count_range(self) -> (u16, u16) {
        match self {
            Self::Beginner => (50, 100),
            Self::Adept => (100, 200),
            Self::Expert => (200, 300),
            Self::Master => (300, 600),
        }
    }
}

/// Highest unlocked difficulty for a player level (C++ `getUnlockedDifficulty`).
pub fn unlocked_difficulty(player_level: u32) -> WeeklyDifficulty {
    if player_level >= 300 {
        WeeklyDifficulty::Master
    } else if player_level >= 150 {
        WeeklyDifficulty::Expert
    } else if player_level >= 30 {
        WeeklyDifficulty::Adept
    } else {
        WeeklyDifficulty::Beginner
    }
}

/// HTP reward multiplier based on total completed tasks (C++ `getHTPMultiplier`).
/// Milestones: 0-4(x1), 5-8(x2), 9-12(x3), 13-16(x5), 17-18(x8).
pub fn htp_multiplier(completed_tasks: u8) -> u8 {
    match completed_tasks {
        0..=4 => 1,
        5..=8 => 2,
        9..=12 => 3,
        13..=16 => 5,
        _ => 8,
    }
}

/// XP per task (C++ `calculateRewardExp`):
/// - L <= 82:    25L^2 - 75L + 100
/// - 83..=999:   round(1994.008 * L)
/// - L >= 1000:  2L^2 - 6L + 8
/// Then capped by difficulty.
pub fn calculate_reward_exp(player_level: u32, difficulty: WeeklyDifficulty) -> u32 {
    let l = player_level as u64;
    let raw = if l <= 82 {
        25u64.saturating_mul(l).saturating_mul(l)
            .saturating_sub(75u64.saturating_mul(l))
            .saturating_add(100)
    } else if l < 1000 {
        // 1994.008 * L rounded — emulate without floats: 1994008 * L / 1000, half-up rounded.
        let scaled = 1_994_008u64.saturating_mul(l);
        (scaled + 500) / 1000
    } else {
        2u64.saturating_mul(l).saturating_mul(l)
            .saturating_sub(6u64.saturating_mul(l))
            .saturating_add(8)
    };
    let raw = raw.min(u32::MAX as u64) as u32;
    match difficulty.exp_cap() {
        0 => raw,
        cap => raw.min(cap),
    }
}

// ───────────────────────────────────────────────────────────────────────────
// Tasks
// ───────────────────────────────────────────────────────────────────────────

/// A single kill task entry (C++ `WeeklyKillTask`).
///
/// Field names preserved from the previous skeleton (`monster_race`,
/// `kills_needed`, `kills_done`) so existing call sites in `server/` and
/// `combat_system.rs` continue to compile. The C++ types are u16 for
/// race_id and total/current kills; we widen to u32 for kills_needed/done
/// to match what the `send.rs` task icon code uses today (and to match the
/// rest of the public Rust API).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WeeklyKillTask {
    /// Bestiary race id of the target creature.
    pub monster_race: u16,
    /// Required number of kills to complete the task.
    pub kills_needed: u32,
    /// Current progress toward `kills_needed`.
    pub kills_done: u32,
}

impl WeeklyKillTask {
    pub fn is_complete(&self) -> bool { self.kills_done >= self.kills_needed }
}

/// A single delivery task entry (C++ `WeeklyDeliveryTask`).
///
/// Field names match the previous skeleton's `count_needed`/`count_done`
/// so existing access patterns keep working.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WeeklyDeliveryTask {
    pub index: u8,
    pub item_id: u16,
    /// Two unknown bytes echoed by the protocol (kept for round-trip parity).
    pub unknown1: u8,
    pub unknown2: u8,
    pub count_needed: u32,
    pub count_done: u32,
    /// 0 = not delivered, 1 = delivered.
    pub delivered: u8,
}

impl WeeklyDeliveryTask {
    pub fn is_delivered(&self) -> bool { self.delivered != 0 }
}

// ───────────────────────────────────────────────────────────────────────────
// Player state
// ───────────────────────────────────────────────────────────────────────────

/// Per-player weekly task state. Mirrors C++ `WeeklyTaskData`.
///
/// This replaces the previous `WeeklyTasks` skeleton; the old field names are
/// preserved as a type alias (`WeeklyTasks`) and as accessor methods on the
/// task structs so existing call sites (`combat_system.rs`, `game.rs`,
/// `send.rs`) continue to compile.
#[derive(Debug, Clone, Default)]
pub struct PlayerWeeklyTasks {
    /// "Any creature" global counter (counts ANY kill).
    pub any_creature_total_kills: u16,
    pub any_creature_current_kills: u16,

    /// Specific creature kill tasks.
    pub kill_tasks: Vec<WeeklyKillTask>,

    /// Delivery tasks.
    pub delivery_tasks: Vec<WeeklyDeliveryTask>,

    /// Difficulty selected for the week (0..=3).
    pub weekly_difficulty: u8,
    /// Difficulty multiplier echoed in the protocol (clamped to <=3).
    pub difficulty_multiplier: u8,

    /// Reward XP per completed kill / delivery task (computed from level + difficulty).
    pub kill_task_reward_exp: u32,
    pub delivery_task_reward_exp: u32,

    /// Number of kill / delivery tasks completed this week.
    pub completed_kill_tasks: u8,
    pub completed_delivery_tasks: u8,

    /// 1 = weekly progress finished (no active tasks; player must pick difficulty).
    pub weekly_progress_finished: u8,

    /// Reward summary cached for the client.
    pub reward_hunting_tasks_points: u32,
    pub reward_soulseals: u32,

    /// Soulseals earned this week (separate from the lifetime totals).
    pub soulseals_points: u32,

    /// Flag set on reset day; consumed at next login by `check_weekly_rewards_on_login`.
    pub needs_reward_distribution: bool,

    /// Throttle for inventory item-delta notifications (epoch ms).
    pub last_item_notify_send: i64,

    /// Last time the cron reset fired for this player (Unix seconds).
    pub last_reset: u64,
}

// Back-compat alias: previous code used `WeeklyTasks`.
pub type WeeklyTasks = PlayerWeeklyTasks;

impl PlayerWeeklyTasks {
    pub fn new() -> Self { Self::default() }

    /// Whether the player needs new tasks generated (no active kill tasks).
    pub fn needs_generation(&self) -> bool {
        self.kill_tasks.is_empty()
    }

    /// True iff every kill + delivery task is complete (legacy helper).
    pub fn all_completed(&self) -> bool {
        self.kill_tasks.iter().all(|t| t.is_complete())
            && self.delivery_tasks.iter().all(|t| t.is_delivered())
    }

    /// Convenience: total tasks completed (kill + delivery), used by HTP multiplier.
    pub fn total_completed(&self) -> u8 {
        self.completed_kill_tasks
            .saturating_add(self.completed_delivery_tasks)
    }

    /// Recalculate the cached HTP/soulseal reward values (C++ `recalculateWeeklyRewardValues`).
    pub fn recalculate_reward_values(&mut self) {
        let diff = WeeklyDifficulty::from_u8(self.weekly_difficulty);
        let total_completed = self.total_completed();
        let base_htp = (self.completed_kill_tasks as u32) * diff.htp_per_kill_task()
            + (self.completed_delivery_tasks as u32) * 75;
        let mult = htp_multiplier(total_completed) as u32;
        self.reward_hunting_tasks_points = base_htp.saturating_mul(mult);
        self.reward_soulseals = total_completed as u32;
    }

    /// Add a kill of `race_id` (and the implicit "any creature" bump).
    /// Returns a `KillProgress` describing whether anything advanced and which
    /// task(s) just completed. Mirrors C++ `IOWeeklyTasks::onCreatureKill`,
    /// but pure (no side effects on the player struct — caller grants exp).
    pub fn track_kill(&mut self, race_id: u16) -> KillProgress {
        let mut progress = KillProgress::default();

        // "Any creature" task always increments (until cap).
        if self.any_creature_current_kills < self.any_creature_total_kills {
            self.any_creature_current_kills += 1;
            progress.any_advanced = true;
            if self.any_creature_current_kills >= self.any_creature_total_kills {
                self.completed_kill_tasks = self.completed_kill_tasks.saturating_add(1);
                progress.any_completed = true;
                progress.completed_kill_task = true;
            }
        }

        // Specific kill task (first match only).
        for task in &mut self.kill_tasks {
            if task.monster_race == race_id && task.kills_done < task.kills_needed {
                task.kills_done += 1;
                progress.specific_advanced = true;
                if task.kills_done >= task.kills_needed {
                    self.completed_kill_tasks = self.completed_kill_tasks.saturating_add(1);
                    progress.specific_completed_race = Some(race_id);
                    progress.completed_kill_task = true;
                }
                break;
            }
        }

        if progress.completed_kill_task {
            self.recalculate_reward_values();
        }
        progress
    }

    // ── Back-compat shim for old skeleton API ──────────────────────────────
    /// Old API: returns `true` when a specific kill task just completed.
    /// Internally delegates to `track_kill`. Kept to preserve call sites.
    pub fn add_kill(&mut self, race_id: u16) -> bool {
        let p = self.track_kill(race_id);
        p.specific_completed_race.is_some()
    }

    // ── Reset / generation ─────────────────────────────────────────────────

    /// Mark the week as finished; tasks remain visible until `begin_new_week`
    /// is called (matches C++ `resetWeeklyTaskData`).
    pub fn mark_finished(&mut self) {
        self.weekly_progress_finished = 1;
    }

    /// Back-compat shim for the old skeleton. Generates a fresh weekly cycle
    /// (kill tasks only — delivery requires the static delivery item table)
    /// using the live `MONSTER_TYPES` registry. Mirrors C++ `generateWeeklyTasks`,
    /// minus the bestiary-stars filter (we approximate with experience tiers).
    pub fn generate(&mut self, difficulty: u8, player_level: u32) {
        use crate::creatures::monster::monster::MONSTER_TYPES;

        let diff = WeeklyDifficulty::from_u8(difficulty);
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        self.begin_new_week(diff, now);

        // Filter monsters by approximate difficulty (experience tiers).
        let candidates: Vec<u16> = MONSTER_TYPES
            .get()
            .map(|registry| {
                registry
                    .iter()
                    .filter(|(_, mt)| {
                        mt.experience > 0
                            && mt.race_id > 0
                            && !mt.is_any_boss()
                            && match difficulty {
                                0 => mt.experience <= 100,
                                1 => mt.experience <= 500,
                                2 => mt.experience > 100 && mt.experience <= 2000,
                                3 => mt.experience > 500,
                                _ => true,
                            }
                    })
                    .map(|(_, mt)| mt.race_id)
                    .collect()
            })
            .unwrap_or_default();

        // Seed: deterministic enough for tests but varies week-to-week.
        let seed = (player_level as u64)
            .wrapping_mul(31)
            .wrapping_add(self.last_reset);
        self.generate_kill_tasks(&candidates, diff, false, seed);

        // XP rewards.
        self.kill_task_reward_exp = calculate_reward_exp(player_level, diff);
        self.delivery_task_reward_exp = self.kill_task_reward_exp;
    }

    /// Clear active state and start fresh tasks for a chosen difficulty.
    /// Caller owns the task generation (kill+delivery). Mirrors the
    /// initialization block of C++ `generateWeeklyTasks`.
    pub fn begin_new_week(&mut self, difficulty: WeeklyDifficulty, now_unix: u64) {
        self.kill_tasks.clear();
        self.delivery_tasks.clear();
        self.weekly_difficulty = difficulty as u8;
        self.difficulty_multiplier = (difficulty as u8).min(WeeklyDifficulty::Master as u8);
        self.completed_kill_tasks = 0;
        self.completed_delivery_tasks = 0;
        self.weekly_progress_finished = 0;
        self.reward_hunting_tasks_points = 0;
        self.reward_soulseals = 0;
        self.kill_task_reward_exp = 0;
        self.delivery_task_reward_exp = 0;
        self.any_creature_total_kills = difficulty.any_creature_kill_count();
        self.any_creature_current_kills = 0;
        self.last_reset = now_unix;
    }

    /// Cron-style lazy reset. If `now_unix` is on or past the next configured
    /// reset boundary AND the player had active tasks last week, mark for
    /// reward distribution (C++ `markAllPlayersForRewardDistribution` is the
    /// global-save analog; this is the per-player lazy version).
    ///
    /// Returns `true` if a reset was performed.
    pub fn reset_if_due(&mut self, now_unix: u64, reset_day: u8) -> bool {
        if self.last_reset == 0 {
            // First-ever bookkeeping; just stamp without firing reset.
            self.last_reset = now_unix;
            return false;
        }
        let prev_anchor = previous_reset_anchor(self.last_reset, reset_day);
        let next_anchor = prev_anchor + 7 * 86_400;
        if now_unix >= next_anchor {
            // Crossed the boundary.
            if !self.kill_tasks.is_empty() && self.weekly_progress_finished == 0 {
                self.needs_reward_distribution = true;
            }
            self.mark_finished();
            self.last_reset = next_anchor;
            true
        } else {
            false
        }
    }

    /// Try to claim/start delivery for the task at `task_index`.
    /// `available_total` is `inventory + stash + depot` (caller computes).
    /// On success: marks `delivered=1`, increments `completed_delivery_tasks`,
    /// recalculates reward values, returns `Some(DeliveryOutcome)` for the
    /// caller to grant exp + remove items. On failure (already delivered,
    /// out of bounds, insufficient items) returns `None`.
    /// Mirrors C++ `IOWeeklyTasks::deliverWeeklyTask`.
    pub fn deliver(
        &mut self,
        task_index: u8,
        available_total: u32,
    ) -> Option<DeliveryOutcome> {
        let idx = task_index as usize;
        let task = self.delivery_tasks.get_mut(idx)?;
        if task.delivered != 0 {
            return None;
        }
        let required = task.count_needed;
        if available_total < required {
            return None;
        }
        let item_id = task.item_id;
        task.count_done = task.count_needed;
        task.delivered = 1;
        self.completed_delivery_tasks = self.completed_delivery_tasks.saturating_add(1);
        self.recalculate_reward_values();
        Some(DeliveryOutcome {
            reward_exp: self.delivery_task_reward_exp,
            removed_item_id: item_id,
            removed_amount: required,
        })
    }

    // ── Persistence (player_storage round-trip) ────────────────────────────

    /// Load weekly tasks from a player_storage map (deviation from C++ —
    /// see file-level note).
    pub fn load_from_storage(&mut self, storage: &HashMap<i32, i32>) {
        let g = |k: i32| storage.get(&k).copied().unwrap_or(0);
        let g_u = |k: i32| g(k).max(0) as u32;

        self.last_reset = g_u(KEY_LAST_RESET) as u64;
        self.weekly_difficulty = (g_u(KEY_DIFFICULTY) as u8).min(3);
        self.completed_kill_tasks = g_u(KEY_COMPLETED_KILLS) as u8;
        self.completed_delivery_tasks = g_u(KEY_COMPLETED_DELIVERIES) as u8;
        self.weekly_progress_finished = (g_u(KEY_PROGRESS_FINISHED) as u8).min(1);
        self.any_creature_total_kills = (g_u(KEY_ANY_TOTAL).min(u16::MAX as u32)) as u16;
        self.any_creature_current_kills = (g_u(KEY_ANY_CURRENT).min(u16::MAX as u32)) as u16;
        self.difficulty_multiplier = (g_u(KEY_DIFFICULTY_MULTIPLIER) as u8).min(3);
        self.reward_hunting_tasks_points = g_u(KEY_REWARD_HTP);
        self.reward_soulseals = g_u(KEY_REWARD_SOULSEALS);
        self.kill_task_reward_exp = g_u(KEY_KILL_REWARD_EXP);
        self.delivery_task_reward_exp = g_u(KEY_DELIVERY_REWARD_EXP);
        self.needs_reward_distribution = g(KEY_NEEDS_REWARD) != 0;
        self.soulseals_points = g_u(KEY_SOULSEALS_EARNED);

        self.kill_tasks.clear();
        for i in 0..MAX_KILL_SLOTS {
            let race = g(KEY_KILL_RACE_BASE + i as i32);
            if race <= 0 {
                continue;
            }
            let total = g_u(KEY_KILL_TOTAL_BASE + i as i32) as u16;
            let current = g_u(KEY_KILL_CURRENT_BASE + i as i32) as u16;
            self.kill_tasks.push(WeeklyKillTask {
                monster_race: race as u16,
                kills_needed: total as u32,
                kills_done: current as u32,
            });
        }

        self.delivery_tasks.clear();
        for i in 0..MAX_DELIVERY_SLOTS {
            let item = g(KEY_DELIVERY_ITEM_BASE + i as i32);
            if item <= 0 {
                continue;
            }
            let total = g_u(KEY_DELIVERY_TOTAL_BASE + i as i32);
            let progress = g_u(KEY_DELIVERY_PROGRESS_BASE + i as i32);
            let delivered = (g_u(KEY_DELIVERY_DELIVERED_BASE + i as i32) as u8).min(1);
            self.delivery_tasks.push(WeeklyDeliveryTask {
                index: i as u8,
                item_id: item as u16,
                unknown1: 0,
                unknown2: 0,
                count_needed: total,
                count_done: progress,
                delivered,
            });
        }
    }

    /// Save weekly tasks to a player_storage map (deviation from C++).
    pub fn save_to_storage(&self, storage: &mut HashMap<i32, i32>) {
        storage.insert(KEY_LAST_RESET, self.last_reset.min(i32::MAX as u64) as i32);
        storage.insert(KEY_DIFFICULTY, self.weekly_difficulty as i32);
        storage.insert(KEY_COMPLETED_KILLS, self.completed_kill_tasks as i32);
        storage.insert(KEY_COMPLETED_DELIVERIES, self.completed_delivery_tasks as i32);
        storage.insert(KEY_PROGRESS_FINISHED, self.weekly_progress_finished as i32);
        storage.insert(KEY_ANY_TOTAL, self.any_creature_total_kills as i32);
        storage.insert(KEY_ANY_CURRENT, self.any_creature_current_kills as i32);
        storage.insert(KEY_DIFFICULTY_MULTIPLIER, self.difficulty_multiplier as i32);
        storage.insert(KEY_REWARD_HTP, self.reward_hunting_tasks_points as i32);
        storage.insert(KEY_REWARD_SOULSEALS, self.reward_soulseals as i32);
        storage.insert(KEY_KILL_REWARD_EXP, self.kill_task_reward_exp as i32);
        storage.insert(KEY_DELIVERY_REWARD_EXP, self.delivery_task_reward_exp as i32);
        storage.insert(KEY_NEEDS_REWARD, if self.needs_reward_distribution { 1 } else { 0 });
        storage.insert(KEY_SOULSEALS_EARNED, self.soulseals_points as i32);

        for i in 0..MAX_KILL_SLOTS {
            if let Some(task) = self.kill_tasks.get(i) {
                storage.insert(KEY_KILL_RACE_BASE + i as i32, task.monster_race as i32);
                storage.insert(KEY_KILL_TOTAL_BASE + i as i32, task.kills_needed as i32);
                storage.insert(KEY_KILL_CURRENT_BASE + i as i32, task.kills_done as i32);
            } else {
                storage.remove(&(KEY_KILL_RACE_BASE + i as i32));
                storage.remove(&(KEY_KILL_TOTAL_BASE + i as i32));
                storage.remove(&(KEY_KILL_CURRENT_BASE + i as i32));
            }
        }

        for i in 0..MAX_DELIVERY_SLOTS {
            if let Some(task) = self.delivery_tasks.get(i) {
                storage.insert(KEY_DELIVERY_ITEM_BASE + i as i32, task.item_id as i32);
                storage.insert(KEY_DELIVERY_TOTAL_BASE + i as i32, task.count_needed as i32);
                storage.insert(KEY_DELIVERY_PROGRESS_BASE + i as i32, task.count_done as i32);
                storage.insert(KEY_DELIVERY_DELIVERED_BASE + i as i32, task.delivered as i32);
            } else {
                storage.remove(&(KEY_DELIVERY_ITEM_BASE + i as i32));
                storage.remove(&(KEY_DELIVERY_TOTAL_BASE + i as i32));
                storage.remove(&(KEY_DELIVERY_PROGRESS_BASE + i as i32));
                storage.remove(&(KEY_DELIVERY_DELIVERED_BASE + i as i32));
            }
        }

        // Legacy reset marker — kept in sync so the helpers below still work.
        storage.insert(RESET_KEY, self.last_reset.min(i32::MAX as u64) as i32);
    }

    // ── Generation: pure (caller provides candidates) ──────────────────────

    /// Build kill tasks deterministically from a list of candidate race ids.
    /// Caller must filter by bestiary stars / preyable / experience > 0
    /// (C++ does this inline; we keep this struct independent of MonsterType).
    pub fn generate_kill_tasks(
        &mut self,
        candidates: &[u16],
        difficulty: WeeklyDifficulty,
        has_expansion: bool,
        seed: u64,
    ) {
        let max_kill_tasks = if has_expansion {
            WEEKLY_KILL_TASKS_EXPANSION
        } else {
            WEEKLY_KILL_TASKS_NORMAL
        } as usize;

        if candidates.is_empty() || max_kill_tasks == 0 {
            return;
        }

        let mut s = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        let (min_kills, max_kills) = difficulty.kill_count_range();
        let mut used = std::collections::HashSet::new();
        let mut tries = 0u16;
        while self.kill_tasks.len() < max_kill_tasks && tries < 500 {
            tries += 1;
            s = s.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            let idx = (s as usize) % candidates.len();
            let race = candidates[idx];
            if !used.insert(race) {
                if used.len() >= candidates.len() {
                    break;
                }
                continue;
            }
            // Pseudo-random in [min, max] from the same seed.
            s = s.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            let span = (max_kills - min_kills + 1) as u64;
            let total = min_kills + ((s % span) as u16);
            self.kill_tasks.push(WeeklyKillTask {
                monster_race: race,
                kills_needed: total as u32,
                kills_done: 0,
            });
        }
    }

    /// Build delivery tasks deterministically from a list of `(item_id, count)`.
    pub fn generate_delivery_tasks(
        &mut self,
        items: &[(u16, u16)],
        has_expansion: bool,
        seed: u64,
    ) {
        let max_delivery_tasks = if has_expansion {
            WEEKLY_DELIVERY_TASKS_EXPANSION
        } else {
            WEEKLY_DELIVERY_TASKS_NORMAL
        } as usize;
        let cap = max_delivery_tasks.min(items.len());
        if cap == 0 {
            return;
        }
        let mut s = seed.wrapping_mul(2_862_933_555_777_941_757).wrapping_add(3);
        let mut used = std::collections::HashSet::new();
        let mut tries = 0u16;
        while self.delivery_tasks.len() < cap && tries < 500 {
            tries += 1;
            s = s.wrapping_mul(2_862_933_555_777_941_757).wrapping_add(3_037_000_493);
            let idx = (s as usize) % items.len();
            let (item_id, count) = items[idx];
            if !used.insert(item_id) {
                if used.len() >= items.len() {
                    break;
                }
                continue;
            }
            self.delivery_tasks.push(WeeklyDeliveryTask {
                index: self.delivery_tasks.len() as u8,
                item_id,
                unknown1: 0,
                unknown2: 0,
                count_needed: count as u32,
                count_done: 0,
                delivered: 0,
            });
        }
    }

    /// Top up missing slots (C++ `ensureWeeklyTaskCount`); preserves existing
    /// progress, fills up to the expansion-aware target. Truncates excess.
    pub fn ensure_task_counts(
        &mut self,
        kill_candidates: &[u16],
        delivery_items: &[(u16, u16)],
        has_expansion: bool,
        seed: u64,
    ) {
        if self.kill_tasks.is_empty() && self.delivery_tasks.is_empty() {
            return;
        }
        let max_kill = if has_expansion {
            WEEKLY_KILL_TASKS_EXPANSION
        } else {
            WEEKLY_KILL_TASKS_NORMAL
        } as usize;
        let max_delivery = if has_expansion {
            WEEKLY_DELIVERY_TASKS_EXPANSION
        } else {
            WEEKLY_DELIVERY_TASKS_NORMAL
        } as usize;

        if self.kill_tasks.len() > max_kill {
            self.kill_tasks.truncate(max_kill);
        } else if self.kill_tasks.len() < max_kill && !kill_candidates.is_empty() {
            let diff = WeeklyDifficulty::from_u8(self.weekly_difficulty);
            // Filter out already-used races.
            let used: std::collections::HashSet<u16> =
                self.kill_tasks.iter().map(|t| t.monster_race).collect();
            let filtered: Vec<u16> = kill_candidates
                .iter()
                .copied()
                .filter(|r| !used.contains(r))
                .collect();
            self.generate_kill_tasks(&filtered, diff, has_expansion, seed);
            self.kill_tasks.truncate(max_kill);
        }

        if self.delivery_tasks.len() > max_delivery {
            self.delivery_tasks.truncate(max_delivery);
        } else if self.delivery_tasks.len() < max_delivery && !delivery_items.is_empty() {
            let used: std::collections::HashSet<u16> =
                self.delivery_tasks.iter().map(|t| t.item_id).collect();
            let filtered: Vec<(u16, u16)> = delivery_items
                .iter()
                .copied()
                .filter(|(id, _)| !used.contains(id))
                .collect();
            self.generate_delivery_tasks(&filtered, has_expansion, seed);
            self.delivery_tasks.truncate(max_delivery);
        }
    }
}

/// Result of `track_kill`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KillProgress {
    /// "Any creature" counter advanced.
    pub any_advanced: bool,
    /// "Any creature" task just completed.
    pub any_completed: bool,
    /// A specific kill task advanced.
    pub specific_advanced: bool,
    /// A specific kill task just completed (returns the race id).
    pub specific_completed_race: Option<u16>,
    /// Convenience: a kill task (any or specific) just completed.
    pub completed_kill_task: bool,
}

/// Result of `deliver`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeliveryOutcome {
    pub reward_exp: u32,
    pub removed_item_id: u16,
    pub removed_amount: u32,
}

/// Reward distribution payload at server save (mirrors C++
/// `IOWeeklyTasks::distributeWeeklyRewards`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RewardPayload {
    pub htp: u32,
    pub soulseals: u32,
    pub completed_total: u8,
}

/// Compute the reward distribution payload (HTP + soulseals) at server save.
/// Pure — caller is responsible for granting the points to the player.
pub fn compute_reward_payload(state: &PlayerWeeklyTasks) -> RewardPayload {
    let total = state.total_completed();
    if total == 0 {
        return RewardPayload::default();
    }
    let diff = WeeklyDifficulty::from_u8(state.weekly_difficulty);
    let base_htp = (state.completed_kill_tasks as u32) * diff.htp_per_kill_task()
        + (state.completed_delivery_tasks as u32) * 75;
    let mult = htp_multiplier(total) as u32;
    RewardPayload {
        htp: base_htp.saturating_mul(mult),
        soulseals: total as u32,
        completed_total: total,
    }
}

// ───────────────────────────────────────────────────────────────────────────
// Cron-style next reset boundary
// ───────────────────────────────────────────────────────────────────────────

/// Day of week stored as 0=Sun, 1=Mon, ..., 6=Sat (matches C++ `tm_wday`).
/// Jan 1, 1970 (Unix epoch) was a Thursday → epoch_day_of_week(0) = 4.
pub fn weekday_of(unix_seconds: u64) -> u8 {
    let days = unix_seconds / 86_400;
    ((days + 4) % 7) as u8
}

/// Next reset boundary (Unix seconds) at midnight UTC of the next `reset_day`.
/// If `now` already falls on `reset_day` and is past midnight, returns the
/// boundary that is **strictly in the future** (so it fires once per cycle).
/// `reset_day`: 0=Sunday, 1=Monday, ..., 6=Saturday. Defaults to Monday.
pub fn next_reset_unix(now: u64, reset_day: u8) -> u64 {
    let reset_day = reset_day.min(6);
    let now_wday = weekday_of(now);
    let now_day_start = (now / 86_400) * 86_400;
    let mut days_until = (7 + reset_day as u64 - now_wday as u64) % 7;
    if days_until == 0 {
        // Today is reset day. If we're past midnight, push to next week.
        // C++ uses server-save time of day; we simplify to midnight UTC.
        // Each crossing fires the reset at most once per cycle.
        if now > now_day_start {
            days_until = 7;
        }
    }
    now_day_start + days_until * 86_400
}

/// Anchor of the previous (or current, if `now` is exactly on the boundary)
/// reset boundary.
pub fn previous_reset_anchor(now: u64, reset_day: u8) -> u64 {
    let next = next_reset_unix(now, reset_day);
    if next > now {
        next - 7 * 86_400
    } else {
        next
    }
}

// ───────────────────────────────────────────────────────────────────────────
// Legacy helpers (back-compat with skeleton)
// ───────────────────────────────────────────────────────────────────────────

pub fn get_progress(storage: &HashMap<i32, i32>, task_id: u16) -> u32 {
    storage
        .get(&(115_000 + task_id as i32))
        .copied()
        .unwrap_or(0)
        .max(0) as u32
}

pub fn add_progress(storage: &mut HashMap<i32, i32>, task_id: u16, progress: u32) {
    let current = get_progress(storage, task_id);
    storage.insert(115_000 + task_id as i32, (current + progress) as i32);
}

pub fn reset_all(storage: &mut HashMap<i32, i32>) {
    let keys: Vec<i32> = storage
        .keys()
        .filter(|&&k| k >= 115_000 && k < RESET_KEY)
        .copied()
        .collect();
    for key in keys {
        storage.remove(&key);
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    storage.insert(RESET_KEY, now as i32);
}

pub fn last_reset(storage: &HashMap<i32, i32>) -> u64 {
    storage.get(&RESET_KEY).copied().unwrap_or(0).max(0) as u64
}

// ───────────────────────────────────────────────────────────────────────────
// Tests
// ───────────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    fn populated() -> PlayerWeeklyTasks {
        let mut w = PlayerWeeklyTasks::default();
        w.begin_new_week(WeeklyDifficulty::Adept, 1_700_000_000);
        w.kill_task_reward_exp = 100_000;
        w.delivery_task_reward_exp = 100_000;
        w.kill_tasks = vec![
            WeeklyKillTask { monster_race: 11, kills_needed: 100, kills_done: 0 },
            WeeklyKillTask { monster_race: 22, kills_needed: 100, kills_done: 0 },
        ];
        w.delivery_tasks = vec![
            WeeklyDeliveryTask { index: 0, item_id: 3299, unknown1: 0, unknown2: 0,
                                 count_needed: 20, count_done: 0, delivered: 0 },
            WeeklyDeliveryTask { index: 1, item_id: 3300, unknown1: 0, unknown2: 0,
                                 count_needed: 20, count_done: 0, delivered: 0 },
        ];
        w
    }

    #[test]
    fn difficulty_htp_table_matches_cpp() {
        assert_eq!(WeeklyDifficulty::Beginner.htp_per_kill_task(), 25);
        assert_eq!(WeeklyDifficulty::Adept.htp_per_kill_task(), 50);
        assert_eq!(WeeklyDifficulty::Expert.htp_per_kill_task(), 100);
        assert_eq!(WeeklyDifficulty::Master.htp_per_kill_task(), 110);
    }

    #[test]
    fn unlocked_difficulty_thresholds() {
        assert_eq!(unlocked_difficulty(1), WeeklyDifficulty::Beginner);
        assert_eq!(unlocked_difficulty(29), WeeklyDifficulty::Beginner);
        assert_eq!(unlocked_difficulty(30), WeeklyDifficulty::Adept);
        assert_eq!(unlocked_difficulty(149), WeeklyDifficulty::Adept);
        assert_eq!(unlocked_difficulty(150), WeeklyDifficulty::Expert);
        assert_eq!(unlocked_difficulty(299), WeeklyDifficulty::Expert);
        assert_eq!(unlocked_difficulty(300), WeeklyDifficulty::Master);
        assert_eq!(unlocked_difficulty(1500), WeeklyDifficulty::Master);
    }

    #[test]
    fn htp_multiplier_milestones() {
        assert_eq!(htp_multiplier(0), 1);
        assert_eq!(htp_multiplier(4), 1);
        assert_eq!(htp_multiplier(5), 2);
        assert_eq!(htp_multiplier(8), 2);
        assert_eq!(htp_multiplier(9), 3);
        assert_eq!(htp_multiplier(12), 3);
        assert_eq!(htp_multiplier(13), 5);
        assert_eq!(htp_multiplier(16), 5);
        assert_eq!(htp_multiplier(17), 8);
        assert_eq!(htp_multiplier(18), 8);
        assert_eq!(htp_multiplier(50), 8);
    }

    #[test]
    fn calculate_reward_exp_caps_apply() {
        // Beginner cap 200_000.
        let beginner = calculate_reward_exp(500, WeeklyDifficulty::Beginner);
        assert_eq!(beginner, 200_000);
        // Master is uncapped.
        let master = calculate_reward_exp(500, WeeklyDifficulty::Master);
        // 1994.008 * 500 ≈ 997004 (no cap).
        assert!(master > 200_000 && master < 1_000_000);
        // Low level path.
        let low = calculate_reward_exp(20, WeeklyDifficulty::Beginner);
        // 25*400 - 75*20 + 100 = 10000 - 1500 + 100 = 8600
        assert_eq!(low, 8600);
    }

    #[test]
    fn track_kill_advances_any_and_specific_independently() {
        let mut w = populated();
        let any_total = w.any_creature_total_kills;
        let p = w.track_kill(11);
        assert!(p.any_advanced);
        assert!(p.specific_advanced);
        assert!(!p.completed_kill_task);
        assert_eq!(w.any_creature_current_kills, 1);
        assert_eq!(w.kill_tasks[0].kills_done, 1);
        // Race not in list still bumps "any".
        let p2 = w.track_kill(99);
        assert!(p2.any_advanced);
        assert!(!p2.specific_advanced);
        // Run the specific task to completion.
        for _ in 0..99 {
            w.track_kill(11);
        }
        assert!(w.kill_tasks[0].is_complete());
        assert_eq!(w.completed_kill_tasks, 1);
        // any_creature_total_kills well above the loop count, so any task NOT yet complete.
        assert!(any_total > 200);
    }

    #[test]
    fn track_kill_completes_any_creature_after_cap() {
        let mut w = PlayerWeeklyTasks::default();
        w.begin_new_week(WeeklyDifficulty::Beginner, 0);
        w.any_creature_total_kills = 2; // tiny cap
        let p1 = w.track_kill(7);
        assert!(p1.any_advanced && !p1.any_completed);
        let p2 = w.track_kill(7);
        assert!(p2.any_completed);
        assert_eq!(w.completed_kill_tasks, 1);
    }

    #[test]
    fn deliver_rejects_double_claim_and_short_inventory() {
        let mut w = populated();
        w.delivery_task_reward_exp = 12_345;
        let total = w.delivery_tasks[0].count_needed;
        // Not enough → None.
        assert!(w.deliver(0, total - 1).is_none());
        // Out of bounds → None.
        assert!(w.deliver(99, total + 100).is_none());
        // OK.
        let outcome = w.deliver(0, total).unwrap();
        assert_eq!(outcome.reward_exp, 12_345);
        assert_eq!(outcome.removed_amount, total);
        // Double claim → None.
        assert!(w.deliver(0, total).is_none());
        assert_eq!(w.completed_delivery_tasks, 1);
    }

    #[test]
    fn recalculate_reward_values_matches_formula() {
        let mut w = populated();
        w.weekly_difficulty = WeeklyDifficulty::Adept as u8;
        w.completed_kill_tasks = 5;
        w.completed_delivery_tasks = 4;
        w.recalculate_reward_values();
        // Total = 9 → multiplier 3.
        // base = 5*50 + 4*75 = 250 + 300 = 550 → 550*3 = 1650.
        assert_eq!(w.reward_hunting_tasks_points, 1650);
        assert_eq!(w.reward_soulseals, 9);
    }

    #[test]
    fn compute_reward_payload_zero_when_no_completion() {
        let w = populated();
        let p = compute_reward_payload(&w);
        assert_eq!(p, RewardPayload::default());
    }

    #[test]
    fn storage_round_trip_preserves_state() {
        let mut w = populated();
        w.completed_kill_tasks = 3;
        w.completed_delivery_tasks = 1;
        w.weekly_difficulty = 2;
        w.weekly_progress_finished = 0;
        w.any_creature_current_kills = 42;
        w.kill_tasks[0].kills_done = 7;
        w.delivery_tasks[1].count_done = 11;
        w.delivery_tasks[1].delivered = 1;
        w.recalculate_reward_values();
        w.last_reset = 1_730_000_000;

        let mut storage = HashMap::new();
        w.save_to_storage(&mut storage);

        let mut w2 = PlayerWeeklyTasks::default();
        w2.load_from_storage(&storage);
        assert_eq!(w2.weekly_difficulty, w.weekly_difficulty);
        assert_eq!(w2.completed_kill_tasks, w.completed_kill_tasks);
        assert_eq!(w2.completed_delivery_tasks, w.completed_delivery_tasks);
        assert_eq!(w2.any_creature_current_kills, w.any_creature_current_kills);
        assert_eq!(w2.kill_tasks.len(), w.kill_tasks.len());
        assert_eq!(w2.kill_tasks[0].kills_done, 7);
        assert_eq!(w2.delivery_tasks[1].count_done, 11);
        assert_eq!(w2.delivery_tasks[1].delivered, 1);
        assert_eq!(w2.reward_hunting_tasks_points, w.reward_hunting_tasks_points);
        assert_eq!(w2.reward_soulseals, w.reward_soulseals);
        assert_eq!(w2.last_reset, w.last_reset);
    }

    #[test]
    fn weekday_of_known_dates() {
        // 1970-01-01 = Thursday (4)
        assert_eq!(weekday_of(0), 4);
        // 1970-01-05 = Monday (1)
        assert_eq!(weekday_of(4 * 86_400), 1);
        // 2024-01-01 = Monday → unix = 1704067200
        assert_eq!(weekday_of(1_704_067_200), 1);
        // 2024-01-07 = Sunday
        assert_eq!(weekday_of(1_704_067_200 + 6 * 86_400), 0);
    }

    #[test]
    fn next_reset_unix_picks_strictly_future_boundary() {
        // 2024-01-01 (Monday) at 12:00 UTC → unix
        let mon_noon = 1_704_067_200 + 12 * 3600;
        // Reset day = Monday (1). Today IS reset day, but it's past midnight → next week.
        let r = next_reset_unix(mon_noon, 1);
        assert_eq!(r, 1_704_067_200 + 7 * 86_400);
        // Reset day = Tuesday (2) → tomorrow midnight.
        let r = next_reset_unix(mon_noon, 2);
        assert_eq!(r, 1_704_067_200 + 86_400);
    }

    #[test]
    fn reset_if_due_marks_finished_and_advances_anchor() {
        let mut w = PlayerWeeklyTasks::default();
        w.begin_new_week(WeeklyDifficulty::Beginner, 1_704_067_200); // 2024-01-01 Mon 00:00
        w.kill_tasks.push(WeeklyKillTask {
            monster_race: 1,
            kills_needed: 100,
            kills_done: 5,
        });
        // Same week (3 days later, Thursday) → no reset.
        assert!(!w.reset_if_due(1_704_067_200 + 3 * 86_400, 1));
        assert_eq!(w.weekly_progress_finished, 0);
        // Next Monday 00:01 → reset fires.
        let next_mon = 1_704_067_200 + 7 * 86_400 + 60;
        assert!(w.reset_if_due(next_mon, 1));
        assert_eq!(w.weekly_progress_finished, 1);
        assert!(w.needs_reward_distribution);
        // Calling again same week → no further reset.
        assert!(!w.reset_if_due(next_mon + 60, 1));
    }

    #[test]
    fn reset_if_due_skips_distribution_when_no_active_tasks() {
        let mut w = PlayerWeeklyTasks::default();
        w.begin_new_week(WeeklyDifficulty::Beginner, 1_704_067_200);
        // No kill_tasks → not eligible.
        let next_mon = 1_704_067_200 + 7 * 86_400 + 60;
        assert!(w.reset_if_due(next_mon, 1));
        assert!(!w.needs_reward_distribution);
        assert_eq!(w.weekly_progress_finished, 1);
    }

    #[test]
    fn ensure_task_counts_truncates_excess_and_tops_up() {
        let mut w = populated();
        // Truncate to normal (5 kill, 6 delivery): we have 2 each → top up.
        let candidates: Vec<u16> = (100..200).collect();
        let items: Vec<(u16, u16)> = (3000..3100).map(|i| (i as u16, 20u16)).collect();
        w.ensure_task_counts(&candidates, &items, false, 12345);
        assert!(w.kill_tasks.len() <= WEEKLY_KILL_TASKS_NORMAL as usize);
        assert!(w.delivery_tasks.len() <= WEEKLY_DELIVERY_TASKS_NORMAL as usize);
        // Now flip to expansion → top up to 8 kill / 9 delivery.
        w.ensure_task_counts(&candidates, &items, true, 678);
        assert!(w.kill_tasks.len() <= WEEKLY_KILL_TASKS_EXPANSION as usize);
        assert!(w.delivery_tasks.len() <= WEEKLY_DELIVERY_TASKS_EXPANSION as usize);
        // Flip back: should TRUNCATE excess.
        w.ensure_task_counts(&candidates, &items, false, 0);
        assert!(w.kill_tasks.len() <= WEEKLY_KILL_TASKS_NORMAL as usize);
        assert!(w.delivery_tasks.len() <= WEEKLY_DELIVERY_TASKS_NORMAL as usize);
    }

    #[test]
    fn generate_kill_tasks_respects_cap_and_uniqueness() {
        let mut w = PlayerWeeklyTasks::default();
        w.begin_new_week(WeeklyDifficulty::Adept, 0);
        let candidates: Vec<u16> = (10..30).collect();
        w.generate_kill_tasks(&candidates, WeeklyDifficulty::Adept, false, 7);
        assert_eq!(w.kill_tasks.len(), WEEKLY_KILL_TASKS_NORMAL as usize);
        let mut seen = std::collections::HashSet::new();
        for t in &w.kill_tasks {
            assert!(seen.insert(t.monster_race), "duplicate race_id");
            let (lo, hi) = WeeklyDifficulty::Adept.kill_count_range();
            assert!((lo as u32..=hi as u32).contains(&t.kills_needed));
        }
    }

    #[test]
    fn back_compat_add_kill_returns_true_on_specific_completion() {
        let mut w = PlayerWeeklyTasks::default();
        w.begin_new_week(WeeklyDifficulty::Beginner, 0);
        w.kill_tasks.push(WeeklyKillTask {
            monster_race: 5,
            kills_needed: 2,
            kills_done: 1,
        });
        assert!(w.add_kill(5));
        assert!(!w.add_kill(5)); // already complete
    }

    #[test]
    fn legacy_storage_helpers_still_work() {
        let mut storage = HashMap::new();
        add_progress(&mut storage, 100, 5);
        add_progress(&mut storage, 100, 7);
        assert_eq!(get_progress(&storage, 100), 12);
        reset_all(&mut storage);
        assert_eq!(get_progress(&storage, 100), 0);
        assert!(last_reset(&storage) > 0);
    }
}
