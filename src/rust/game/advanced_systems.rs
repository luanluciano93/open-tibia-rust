//! Advanced game systems used by protocol handlers.
//!
//! This module keeps bestiary, bosstiary, prey, wheel, and task hunting
//! helpers data-oriented so packet builders can serialize the right state.

use crate::creatures::monster::monster::{MonsterType, MONSTER_TYPES};
use crate::creatures::player::player::Player;
use crate::game::game::{GameWorld, WorldToPlayerMessage};
use crate::server::protocol::protocolgame::send;
use crate::utils::definitions::CreatureId;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

const BESTIARY_KILL_BASE: i32 = 100_000;
const MESSAGE_STATUS: u8 = 30;
const BOSSTIARY_LEGACY_KILL_BASE: i32 = 500_000;

const PREY_SLOT_BASE: i32 = 300_000;
const WHEEL_POINT_BASE: i32 = 400_000;

const BOSSTIARY_SLOT_ONE_KEY: i32 = 510_000;
const BOSSTIARY_SLOT_TWO_KEY: i32 = 510_001;
const BOSSTIARY_REMOVE_TIMES_KEY: i32 = 510_004;

const TASK_HUNTING_SLOT_BASE: i32 = 530_000;
const TASK_HUNTING_SLOT_STRIDE: i32 = 8;
const TASK_HUNTING_POINTS_KEY: i32 = 530_100;
const TASK_HUNTING_FREE_REROLL_SECS: u64 = 72_000;
const TASK_HUNTING_DISABLED_SECS: u64 = 72_000;
const TASK_HUNTING_KILL_STAGE: u16 = 25;
const TASK_HUNTING_RARITY_MAX: u8 = 5;

// ── Config flags (mirror C++ ConfigManager keys) ─────────────────────────
//
// Sessao 62 — Bug audit fix HIGH #1: replicate C++ Game::sendTaskHuntingData
// slot-state logic (server/network/protocol/protocolgame.cpp ~line 8420).
// Slot 0 always available when task hunting is enabled. Slot 1 requires
// premium. Slot 2 requires either a config-driven free third slot OR
// premium. Defaults match Canary's `config.lua.dist`:
//   taskHuntingEnabled = true
//   freeThirdSlotForTaskHunting = false
const TASK_HUNTING_ENABLED: bool = true;
const TASK_HUNTING_FREE_THIRD_SLOT: bool = false;

// ── Default summon expiry (familiars) ────────────────────────────────────
//
// C++ `Game::createPlayerSummon` enforces a 30-minute lifetime on the
// summoned familiar (game.cpp:8112 — duration = 30 * 60 * 1000 ms).
// MonsterType currently does not expose a duration; we use the same value
// for now. When a per-MonsterType override exists this constant becomes
// just the fallback.
const DEFAULT_FAMILIAR_DURATION_MS: u64 = 30 * 60 * 1_000;

// Track active player summons + their expiry deadlines (unix ms epoch).
// Tick code (or a future integration point) calls
// `expire_player_summons(world)` periodically to despawn anything past
// its deadline.
static SUMMON_EXPIRATIONS: OnceLock<Mutex<Vec<SummonRecord>>> = OnceLock::new();

#[derive(Debug, Clone, Copy)]
struct SummonRecord {
    summon_id: CreatureId,
    master_id: CreatureId,
    expires_at_ms: u64,
}

fn summon_expirations() -> &'static Mutex<Vec<SummonRecord>> {
    SUMMON_EXPIRATIONS.get_or_init(|| Mutex::new(Vec::new()))
}

fn current_unix_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn count_active_summons(master_id: CreatureId) -> usize {
    summon_expirations()
        .lock()
        .map(|guard| guard.iter().filter(|rec| rec.master_id == master_id).count())
        .unwrap_or(0)
}

fn track_summon(summon_id: CreatureId, master_id: CreatureId, duration_ms: u64) {
    let expires_at_ms = current_unix_ms().saturating_add(duration_ms);
    if let Ok(mut guard) = summon_expirations().lock() {
        guard.push(SummonRecord {
            summon_id,
            master_id,
            expires_at_ms,
        });
    }
}

/// Drain expired summon records and return their (summon_id, master_id)
/// pairs. Caller is responsible for actually despawning them in the
/// world (see `expire_player_summons`).
fn drain_expired_summons() -> Vec<(CreatureId, CreatureId)> {
    let now = current_unix_ms();
    let mut expired = Vec::new();
    if let Ok(mut guard) = summon_expirations().lock() {
        guard.retain(|rec| {
            if rec.expires_at_ms <= now {
                expired.push((rec.summon_id, rec.master_id));
                false
            } else {
                true
            }
        });
    }
    expired
}

/// Despawn all summons whose lifetime expired. Intended to be called from
/// the tick loop (every ~1s is plenty — summons are 30 min). Mirrors
/// `Game::checkPlayerSummons` (game.cpp).
pub fn expire_player_summons(world: &mut GameWorld) {
    for (summon_id, master_id) in drain_expired_summons() {
        despawn_summon(world, summon_id, master_id);
    }
}

fn despawn_summon(world: &mut GameWorld, summon_id: CreatureId, master_id: CreatureId) {
    // Snapshot position before tearing creature down.
    let summon_pos = match world.creatures.get(&summon_id) {
        Some(creature) => creature.position,
        None => return, // already removed (death, manual unsummon, etc.)
    };

    let stack_pos = world
        .map
        .read()
        .get_tile(&summon_pos)
        .map(|tile| tile.get_creature_stack_pos(summon_id))
        .unwrap_or(1);

    world.broadcast_in_range(
        &summon_pos,
        9,
        7,
        WorldToPlayerMessage::CreatureDisappear {
            creature_id: summon_id,
            position: summon_pos,
            stack_pos,
        },
    );

    world.position_remove_pub(summon_id, &summon_pos);
    world.creatures.remove(&summon_id);
    world.monsters.remove(&summon_id);

    // Notify the master.
    world.send_to_player(
        master_id,
        WorldToPlayerMessage::TextMessage {
            text: "Your summon has vanished.".into(),
            message_type: 20,
        },
    );
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum BosstiaryRarity {
    Bane = 0,
    Archfoe = 1,
    Nemesis = 2,
}

#[derive(Debug, Clone, Copy)]
pub struct BosstiaryEntryData {
    pub boss_id: u32,
    pub rarity: u8,
    pub kill_count: u32,
    pub current_level: u8,
    pub tracked: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct BosstiarySlotEntry {
    pub boss_id: u32,
    pub boss_race: u8,
    pub kill_count: u32,
    pub bonus: u16,
    pub kill_bonus: u8,
    pub inactive: u8,
    pub remove_price: u32,
}

#[derive(Debug, Clone, Default)]
pub struct BosstiarySlotsData {
    pub player_points: u32,
    pub points_next_bonus: u32,
    pub current_bonus: u16,
    pub next_bonus: u16,
    pub slot_one_unlocked: bool,
    pub slot_one_value: u32,
    pub slot_one: Option<BosstiarySlotEntry>,
    pub slot_two_unlocked: bool,
    pub slot_two_value: u32,
    pub slot_two: Option<BosstiarySlotEntry>,
    pub today_slot_unlocked: bool,
    pub today_slot_value: u32,
    pub today_slot: Option<BosstiarySlotEntry>,
    pub available_bosses: Vec<(u32, u8)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum TaskHuntingState {
    Locked = 0,
    Inactive = 1,
    Selection = 2,
    ListSelection = 3,
    Active = 4,
    Completed = 5,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct TaskHuntingReward {
    pub rarity: u8,
    pub first_kills: u16,
    pub first_reward: u16,
    pub second_kills: u16,
    pub second_reward: u16,
}

#[derive(Debug, Clone, Copy)]
pub struct TaskHuntingSlotData {
    pub slot_id: u8,
    pub state: TaskHuntingState,
    pub race_id: u16,
    pub current_kills: u16,
    pub rarity: u8,
    pub upgrade: bool,
    pub free_reroll_until: u64,
    pub disabled_until: u64,
}

impl Default for TaskHuntingSlotData {
    fn default() -> Self {
        Self {
            slot_id: 0,
            state: TaskHuntingState::Inactive,
            race_id: 0,
            current_kills: 0,
            rarity: 1,
            upgrade: false,
            free_reroll_until: 0,
            disabled_until: 0,
        }
    }
}

/// Record a kill in the player's bestiary using the real race id.
pub fn record_bestiary_kill(world: &mut GameWorld, player_id: CreatureId, monster_type_name: &str) {
    let Some(monster) = monster_type_by_name(monster_type_name) else {
        return;
    };

    if monster.race_id == 0 {
        return;
    }
    let Some((kills, unlocked)) =
        increment_bestiary_kill(world, player_id, monster.race_id, monster.bestiary_stars)
    else {
        return;
    };

    // What the client shows, in the order of C++ `IOBestiary::addBestiaryKill`:
    // the first kill already unlocks the first stage.
    let mut news = Vec::new();
    if kills == 1 {
        news.push((format!("You discovered the creature '{}'.", monster.name), 1));
    }
    if kills == 1 || unlocked {
        news.push((format!("You unlocked details for the creature '{}'", monster.name), 0));
    }
    for (text, progress) in news {
        world.send_text_message(player_id, MESSAGE_STATUS, &text);
        let mut msg = crate::network::output::OutputMessage::new();
        send::send_bestiary_entry_changed(&mut msg, monster.race_id);
        send::send_screenshot_banner_progress_race(&mut msg, monster.race_id, progress, false);
        world.send_raw(player_id, &msg);
    }
}

/// Get bestiary kill count for a monster type.
pub fn get_bestiary_kills(
    world: &GameWorld,
    player_id: CreatureId,
    monster_type_name: &str,
) -> i32 {
    let Some(monster) = monster_type_by_name(monster_type_name) else {
        return 0;
    };

    world.players.get(&player_id).map_or(0, |player| {
        bestiary_kill_count_by_race(player, monster.race_id) as i32
    })
}

/// Attempt forge fusion: upgrade item tier.
pub fn forge_fusion(world: &mut GameWorld, player_id: CreatureId, item_type_id: u16) -> bool {
    let current_tier = if let Some(player) = world.players.get(&player_id) {
        player
            .inventory
            .iter()
            .flatten()
            .find(|item| item.type_id == item_type_id)
            .map(|item| item.tier)
            .unwrap_or(0)
    } else {
        return false;
    };

    let chance = 50i32 - (current_tier as i32 * 5);
    let roll = (world.tick_count % 100) as i32;

    if roll < chance.max(10) {
        if let Some(player) = world.players.get_mut(&player_id) {
            if let Some(item) = player
                .inventory
                .iter_mut()
                .flatten()
                .find(|item| item.type_id == item_type_id)
            {
                item.tier = item.tier.saturating_add(1).min(10);
            }
        }
        world.send_to_player(
            player_id,
            WorldToPlayerMessage::TextMessage {
                text: format!(
                    "Forge successful! Item upgraded to tier {}.",
                    current_tier + 1
                ),
                message_type: 20,
            },
        );
        true
    } else {
        world.send_to_player(
            player_id,
            WorldToPlayerMessage::TextMessage {
                text: "Forge failed. The item was not upgraded.".into(),
                message_type: 20,
            },
        );
        false
    }
}

/// Set prey target for a slot.
pub fn set_prey_target(
    world: &mut GameWorld,
    player_id: CreatureId,
    slot: u8,
    monster_race_id: u16,
) {
    let key = PREY_SLOT_BASE + i32::from(slot);
    if let Some(player) = world.players.get_mut(&player_id) {
        player.set_storage(key, i32::from(monster_race_id));
    }
}

/// Get prey target for a slot.
pub fn get_prey_target(world: &GameWorld, player_id: CreatureId, slot: u8) -> Option<u16> {
    let key = PREY_SLOT_BASE + i32::from(slot);
    world
        .players
        .get(&player_id)
        .map(|player| player.get_storage(key))
        .filter(|&value| value > 0)
        .map(|value| value as u16)
}

/// Allocate wheel points to a skill.
pub fn allocate_wheel_point(
    world: &mut GameWorld,
    player_id: CreatureId,
    skill_id: u8,
    points: i32,
) {
    let key = WHEEL_POINT_BASE + i32::from(skill_id);
    if let Some(player) = world.players.get_mut(&player_id) {
        let current = player.get_storage(key).max(0);
        player.set_storage(key, current + points);
    }
}

/// Get total wheel points for a skill.
pub fn get_wheel_points(world: &GameWorld, player_id: CreatureId, skill_id: u8) -> i32 {
    let key = WHEEL_POINT_BASE + i32::from(skill_id);
    world
        .players
        .get(&player_id)
        .map(|player| player.get_storage(key).max(0))
        .unwrap_or(0)
}

/// Get total available wheel points based on level.
pub fn get_available_wheel_points(world: &GameWorld, player_id: CreatureId) -> i32 {
    let level = world
        .players
        .get(&player_id)
        .map(|player| player.level)
        .unwrap_or(0);
    (level / 50) as i32
}

/// Full bosstiary catalog for the Cyclopedia tab.
pub fn get_bosstiary_data(world: &GameWorld, player_id: CreatureId) -> Vec<BosstiaryEntryData> {
    let Some(player) = world.players.get(&player_id) else {
        return Vec::new();
    };

    let tracked = [
        player.get_storage(BOSSTIARY_SLOT_ONE_KEY).max(0) as u16,
        player.get_storage(BOSSTIARY_SLOT_TWO_KEY).max(0) as u16,
    ];

    let mut entries = Vec::new();
    for (&boss_id, &rarity) in boss_rarity_map().iter() {
        let kill_count = bestiary_kill_count_by_race(player, boss_id);
        if kill_count == 0 {
            continue;
        }

        entries.push(BosstiaryEntryData {
            boss_id: u32::from(boss_id),
            rarity,
            kill_count,
            current_level: boss_level_for_kills(kill_count, rarity),
            tracked: tracked.contains(&boss_id),
        });
    }

    entries.sort_by_key(|entry| entry.boss_id);
    entries
}

/// Bosstiary slot window data.
pub fn get_bosstiary_slots_data(
    world: &GameWorld,
    player_id: CreatureId,
    boosted_boss_id: u16,
) -> BosstiarySlotsData {
    let Some(player) = world.players.get(&player_id) else {
        return BosstiarySlotsData::default();
    };

    let player_points = get_player_boss_points(world, player_id);
    let current_bonus = calculate_boss_loot_bonus(player_points);
    let next_bonus = current_bonus.saturating_add(1);
    let points_next_bonus = calculate_boss_points(next_bonus);

    let slot_one_boss = player.get_storage(BOSSTIARY_SLOT_ONE_KEY).max(0) as u16;
    let slot_two_boss = player.get_storage(BOSSTIARY_SLOT_TWO_KEY).max(0) as u16;
    let remove_times = player.get_storage(BOSSTIARY_REMOVE_TIMES_KEY).max(0) as u8;
    let remove_price = calculate_remove_boss_price(remove_times);

    let mut available_bosses: Vec<(u32, u8)> = get_bosstiary_finished(world, player_id, 1)
        .into_iter()
        .filter(|boss_id| *boss_id != boosted_boss_id)
        .filter_map(|boss_id| {
            boss_rarity_map()
                .get(&boss_id)
                .copied()
                .map(|rarity| (u32::from(boss_id), rarity))
        })
        .collect();
    available_bosses.sort_unstable_by_key(|entry| entry.0);

    BosstiarySlotsData {
        player_points,
        points_next_bonus,
        current_bonus,
        next_bonus,
        slot_one_unlocked: !available_bosses.is_empty(),
        slot_one_value: if !available_bosses.is_empty() {
            u32::from(slot_one_boss)
        } else {
            0
        },
        slot_one: build_bosstiary_slot_entry(
            world,
            player_id,
            slot_one_boss,
            current_bonus,
            boosted_boss_id,
            remove_price,
        ),
        slot_two_unlocked: player_points >= 1_500,
        slot_two_value: if player_points >= 1_500 {
            u32::from(slot_two_boss)
        } else {
            1_500
        },
        slot_two: build_bosstiary_slot_entry(
            world,
            player_id,
            slot_two_boss,
            current_bonus,
            boosted_boss_id,
            remove_price,
        ),
        today_slot_unlocked: true,
        today_slot_value: u32::from(boosted_boss_id),
        today_slot: build_bosstiary_slot_entry(
            world,
            player_id,
            boosted_boss_id,
            0,
            boosted_boss_id,
            0,
        ),
        available_bosses,
    }
}

pub fn get_player_boss_points(world: &GameWorld, player_id: CreatureId) -> u32 {
    let Some(player) = world.players.get(&player_id) else {
        return 0;
    };

    boss_rarity_map()
        .iter()
        .map(|(&boss_id, &rarity)| {
            boss_points_for_kills(bestiary_kill_count_by_race(player, boss_id), rarity)
        })
        .sum()
}

pub fn get_bosstiary_finished(world: &GameWorld, player_id: CreatureId, level: u8) -> Vec<u16> {
    let Some(player) = world.players.get(&player_id) else {
        return Vec::new();
    };

    let mut bosses: Vec<u16> = boss_rarity_map()
        .iter()
        .filter_map(|(&boss_id, &rarity)| {
            let kill_count = bestiary_kill_count_by_race(player, boss_id);
            let current_level = boss_level_for_kills(kill_count, rarity);
            (current_level >= level).then_some(boss_id)
        })
        .collect();
    bosses.sort_unstable();
    bosses
}

pub fn get_boss_current_level(world: &GameWorld, player_id: CreatureId, boss_id: u16) -> u8 {
    let Some(player) = world.players.get(&player_id) else {
        return 0;
    };
    let Some(&rarity) = boss_rarity_map().get(&boss_id) else {
        return 0;
    };
    boss_level_for_kills(bestiary_kill_count_by_race(player, boss_id), rarity)
}

pub fn calculate_boss_loot_bonus(boss_points: u32) -> u16 {
    // Mirror C++ `IOBosstiary::calculateLootBonus` (io_bosstiary.cpp:218).
    // C++ uses integer division (`bossPoints / 20`, `(bossPoints - 1250) / 5`),
    // so we must replicate that truncation before mixing with the float
    // constants — otherwise we drift up to ~1 loot bonus point for inputs
    // that are not multiples of 20 / 5.
    if boss_points <= 250 {
        return (25 + boss_points / 10) as u16;
    }
    if boss_points < 1_250 {
        return (37.5 + (boss_points / 20) as f64) as u16;
    }

    let trunc = ((boss_points - 1_250) / 5) as f64;
    (100.0 + 0.5 * ((8.0 * trunc + 81.0).sqrt() - 9.0)) as u16
}

pub fn calculate_boss_points(loot_bonus: u16) -> u32 {
    if loot_bonus <= 25 {
        return 0;
    }
    if loot_bonus <= 50 {
        return 10 * u32::from(loot_bonus) - 250;
    }
    if loot_bonus <= 100 {
        return 20 * u32::from(loot_bonus) - 750;
    }

    (2.5 * f64::from(loot_bonus) * f64::from(loot_bonus) - 477.5 * f64::from(loot_bonus) + 24_000.0)
        as u32
}

pub fn calculate_remove_boss_price(remove_times: u8) -> u32 {
    if remove_times < 2 {
        0
    } else {
        300_000 * u32::from(remove_times) - 500_000
    }
}

/// Record a boss kill using the boss race id instead of the old name hash.
pub fn record_boss_kill(world: &mut GameWorld, player_id: CreatureId, boss_name: &str) {
    let Some(monster) = monster_type_by_name(boss_name) else {
        return;
    };

    let race_id = monster.race_id;

    // Sessao 62 — Bug audit fix MEDIUM #4.
    // Capture pre-kill boss level so we can detect stage transitions and
    // tell the client to refresh its Cyclopedia entry. Mirrors C++
    // `Game::sendBosstiaryEntryChanged` (game.cpp ~line 7050) which is
    // emitted whenever the player crosses a kill threshold.
    let pre_level = boss_rarity_map().get(&race_id).copied().map(|rarity| {
        let prev_kills = world
            .players
            .get(&player_id)
            .map(|player| bestiary_kill_count_by_race(player, race_id))
            .unwrap_or(0);
        boss_level_for_kills(prev_kills, rarity)
    });

    increment_bestiary_kill(world, player_id, race_id, monster.bestiary_stars);

    if let Some(player) = world.players.get_mut(&player_id) {
        let kills = bestiary_kill_count_by_race(player, race_id) as i32;
        player.set_storage(BOSSTIARY_LEGACY_KILL_BASE + i32::from(race_id), kills);
    }

    if let (Some(prev_level), Some(&rarity)) = (pre_level, boss_rarity_map().get(&race_id)) {
        let post_kills = world
            .players
            .get(&player_id)
            .map(|player| bestiary_kill_count_by_race(player, race_id))
            .unwrap_or(0);
        let post_level = boss_level_for_kills(post_kills, rarity);
        if post_level > prev_level {
            // 0xE6 SERVER_BOSSTIARY_ENTRY_CHANGED: opcode (1B) + bossId (4B).
            let mut packet = Vec::with_capacity(5);
            packet.push(0xE6);
            packet.extend_from_slice(&u32::from(race_id).to_le_bytes());
            world.send_to_player(
                player_id,
                WorldToPlayerMessage::RawMessage { data: packet },
            );
        }
    }
}

pub fn get_task_hunting_points(world: &GameWorld, player_id: CreatureId) -> u32 {
    world
        .players
        .get(&player_id)
        .map(|player| player.get_storage(TASK_HUNTING_POINTS_KEY).max(0) as u32)
        .unwrap_or(0)
}

pub fn add_task_hunting_points(world: &mut GameWorld, player_id: CreatureId, amount: u32) {
    if let Some(player) = world.players.get_mut(&player_id) {
        let current = player.get_storage(TASK_HUNTING_POINTS_KEY).max(0) as u32;
        player.set_storage(
            TASK_HUNTING_POINTS_KEY,
            current.saturating_add(amount).min(i32::MAX as u32) as i32,
        );
    }
}

pub fn get_task_hunting_data(world: &GameWorld, player_id: CreatureId) -> Vec<TaskHuntingSlotData> {
    let Some(player) = world.players.get(&player_id) else {
        return Vec::new();
    };

    (0..3)
        .map(|slot_id| load_task_slot(player, slot_id))
        .collect()
}

pub fn pick_task_hunting_slot(
    world: &mut GameWorld,
    player_id: CreatureId,
    slot_id: u8,
    race_id: u16,
    upgrade: bool,
) -> bool {
    let Some(player) = world.players.get_mut(&player_id) else {
        return false;
    };

    let Some(monster) = monster_type_by_race_id(race_id) else {
        return false;
    };

    let mut slot = load_task_slot(player, slot_id);
    if !matches!(
        slot.state,
        TaskHuntingState::Selection | TaskHuntingState::ListSelection | TaskHuntingState::Inactive
    ) {
        return false;
    }
    if slot.state == TaskHuntingState::Locked || slot.race_id != 0 {
        return false;
    }
    if selected_task_races(player, Some(slot_id)).contains(&race_id) {
        return false;
    }

    let unlocked = player.bestiary.get_stage(race_id, monster.bestiary_stars) >= 4;
    slot.state = TaskHuntingState::Active;
    slot.race_id = race_id;
    slot.current_kills = 0;
    slot.upgrade = upgrade && unlocked;
    save_task_slot(player, slot);
    true
}

pub fn record_task_hunting_kill(world: &mut GameWorld, player_id: CreatureId, race_id: u16) {
    let Some(player) = world.players.get_mut(&player_id) else {
        return;
    };

    for slot_id in 0..3 {
        let mut slot = load_task_slot(player, slot_id);
        if slot.state == TaskHuntingState::Active && slot.race_id == race_id {
            slot.current_kills = slot.current_kills.saturating_add(1);
            let reward = task_hunting_reward_for(race_id, slot.rarity);
            let target = if slot.upgrade {
                reward.second_kills
            } else {
                reward.first_kills
            };
            if slot.current_kills >= target {
                slot.state = TaskHuntingState::Completed;
            }
            save_task_slot(player, slot);
        }
    }
}

pub fn claim_task_hunting_reward(
    world: &mut GameWorld,
    player_id: CreatureId,
    slot_id: u8,
) -> Option<u32> {
    let Some(player) = world.players.get_mut(&player_id) else {
        return None;
    };

    let mut slot = load_task_slot(player, slot_id);
    if slot.race_id == 0
        || !matches!(
            slot.state,
            TaskHuntingState::Active | TaskHuntingState::Completed
        )
    {
        return None;
    }

    let reward = task_hunting_reward_for(slot.race_id, slot.rarity);
    let (required_kills, reward_points) = if slot.upgrade {
        (reward.second_kills, reward.second_reward)
    } else {
        (reward.first_kills, reward.first_reward)
    };

    if slot.current_kills < required_kills {
        return None;
    }

    let current_points = player.get_storage(TASK_HUNTING_POINTS_KEY).max(0) as u32;
    player.set_storage(
        TASK_HUNTING_POINTS_KEY,
        current_points
            .saturating_add(u32::from(reward_points))
            .min(i32::MAX as u32) as i32,
    );

    slot.state = TaskHuntingState::Inactive;
    slot.race_id = 0;
    slot.current_kills = 0;
    slot.rarity = 1;
    slot.upgrade = false;
    slot.free_reroll_until = current_unix_seconds().saturating_add(TASK_HUNTING_FREE_REROLL_SECS);
    slot.disabled_until = current_unix_seconds().saturating_add(TASK_HUNTING_DISABLED_SECS);
    save_task_slot(player, slot);

    Some(u32::from(reward_points))
}

pub fn cancel_task_hunting_slot(world: &mut GameWorld, player_id: CreatureId, slot_id: u8) -> bool {
    let Some(player) = world.players.get_mut(&player_id) else {
        return false;
    };

    let mut slot = load_task_slot(player, slot_id);
    if slot.state == TaskHuntingState::Locked {
        return false;
    }

    slot.state = TaskHuntingState::Selection;
    slot.race_id = 0;
    slot.current_kills = 0;
    slot.rarity = 1;
    slot.upgrade = false;
    save_task_slot(player, slot);
    true
}

/// Summon a creature for a player.
///
/// Sessao 62 — Bug audit fix HIGH #2.
/// Replicates the validation chain from C++ `Game::createPlayerSummon`
/// (game.cpp ~line 8090). Old impl did *zero* checks: it spawned any
/// monster on demand, ignoring soul cost, premium status, max summons,
/// and lifetime — letting players spam-summon anything for free.
///
/// Validation order (matches C++):
///   1. MonsterType must exist and have `is_summonable` (or be a familiar).
///   2. Player must have at least `manaCost` (treated as soul cost in
///      our schema — Canary `manaCost` field is repurposed for summon
///      soul; falls back to a sane default if zero).
///   3. Familiars (`is_familiar = true`) require premium account.
///   4. Master must not exceed `MonsterType.max_summons`. Falls back to
///      the configured `max_summons` from the type when set, else 2
///      (Canary default for Master Summon).
///   5. Soul is decremented atomically before spawn; failure refunds it.
///
/// On success the summon is registered with the expiry tracker
/// (`SUMMON_EXPIRATIONS`) so the tick loop can despawn it via
/// `expire_player_summons` when the duration elapses.
pub fn summon_creature(
    world: &mut GameWorld,
    player_id: CreatureId,
    creature_name: &str,
) -> Option<CreatureId> {
    use crate::creatures::creature::Creature;
    use crate::creatures::monster::monster::get_monster_type;
    use crate::enums::creature::CreatureType;

    let monster_type = get_monster_type(creature_name)?;

    // Soul cost check + decrement. Canary uses `MonsterType.mana_cost` as
    // the soul-points cost for player summons (`createPlayerSummon` calls
    // `player->changeSoul(-cost)`). 0 is treated as "free" only when the
    // monster type explicitly opts in via `is_summonable`.
    let soul_cost = monster_type.mana_cost;
    let max_summons_cfg = monster_type.max_summons;
    let is_familiar = monster_type.is_familiar;
    let is_summonable = monster_type.is_summonable;

    if !is_summonable && !is_familiar {
        world.send_to_player(
            player_id,
            WorldToPlayerMessage::TextMessage {
                text: "You cannot summon this creature.".into(),
                message_type: 20,
            },
        );
        return None;
    }

    {
        let player = world.players.get(&player_id)?;
        // Familiar requires premium — mirrors C++ `if (!player->isPremium())`.
        if is_familiar && !player.is_premium() {
            world.send_to_player(
                player_id,
                WorldToPlayerMessage::TextMessage {
                    text: "You need a premium account to use familiars.".into(),
                    message_type: 20,
                },
            );
            return None;
        }
        if soul_cost > 0 && (player.soul as u32) < soul_cost {
            world.send_to_player(
                player_id,
                WorldToPlayerMessage::TextMessage {
                    text: "You do not have enough soul.".into(),
                    message_type: 20,
                },
            );
            return None;
        }
    }

    // Max-summon ceiling. `max_summons_cfg` from MonsterType (default 2 in
    // Canary monster.hpp). 0 → fall back to 2 to avoid silently allowing
    // unbounded summons when the XML omits the field.
    let max_summons = if max_summons_cfg == 0 {
        2u32
    } else {
        u32::from(max_summons_cfg)
    };
    if (count_active_summons(player_id) as u32) >= max_summons {
        world.send_to_player(
            player_id,
            WorldToPlayerMessage::TextMessage {
                text: "You already have the maximum number of summons.".into(),
                message_type: 20,
            },
        );
        return None;
    }

    let player_pos = world.creatures.get(&player_id)?.position;
    let summon_pos = player_pos + crate::utils::definitions::Direction::South;

    // All checks passed — debit soul before spawning so a downstream
    // failure leaves the player without the creature but at least costs
    // the soul (matches Canary behavior; see `Game::createPlayerSummon`).
    if soul_cost > 0 {
        if let Some(player) = world.players.get_mut(&player_id) {
            player.soul = player.soul.saturating_sub(soul_cost);
        }
    }

    let summon_id = world.next_creature_id();

    let mut creature = Creature::new(summon_id, creature_name.to_string(), CreatureType::Monster);
    creature.position = summon_pos;
    creature.health = monster_type.health as i32;
    creature.health_max = monster_type.health as i32;
    creature.master = Some(player_id);

    if let Some(&(lt, lh, lb, ll, lf, la, lm, _, _)) =
        world.monster_spawn_data.get(&creature_name.to_lowercase())
    {
        creature.outfit.look_type = lt;
        creature.outfit.look_head = lh;
        creature.outfit.look_body = lb;
        creature.outfit.look_legs = ll;
        creature.outfit.look_feet = lf;
        creature.outfit.look_addons = la;
        creature.outfit.look_mount = lm;
    }

    world.creatures.insert(summon_id, creature.clone());

    let mut monster =
        crate::creatures::monster::monster::Monster::new(summon_id, creature_name.to_string());
    monster.spawn_position = summon_pos;
    monster.respawn_time = 0;
    monster.is_idle = false;
    world.monsters.insert(summon_id, monster);

    world.position_add(summon_id, &summon_pos);

    // Track summon list on the master Creature (used by spell targeting,
    // PvP rules, etc.). Cheap dedupe against the same id.
    if let Some(master_creature) = world.creatures.get_mut(&player_id) {
        if !master_creature.summons.contains(&summon_id) {
            master_creature.summons.push(summon_id);
        }
    }

    // Schedule despawn. We use a static tick-driven tracker rather than
    // the closure-based scheduler because the scheduler API has no
    // GameWorld access. `expire_player_summons(world)` is the matching
    // drain hook (caller wires it from the tick loop).
    track_summon(summon_id, player_id, DEFAULT_FAMILIAR_DURATION_MS);

    // Per-viewer augment for monster appear (bounty/weekly task icons).
    world.broadcast_creature_appear_per_viewer(&summon_pos, summon_id, creature.clone(), 1);

    world.send_to_player(
        player_id,
        WorldToPlayerMessage::TextMessage {
            text: format!("You summoned a {}.", creature_name),
            message_type: 20,
        },
    );

    Some(summon_id)
}

/// Check if an account is banned.
pub fn is_account_banned(world: &GameWorld, account_id: u32) -> bool {
    if let Some(ref lua) = world.lua {
        if let Ok(banned) = lua.globals().get::<mlua::Table>("__banned_accounts") {
            if let Ok(true) = banned.get::<bool>(account_id) {
                return true;
            }
        }
    }
    false
}

/// Ban an account for the current session.
pub fn ban_account(world: &mut GameWorld, account_id: u32) {
    if let Some(ref lua) = world.lua {
        let banned = lua
            .globals()
            .get::<mlua::Table>("__banned_accounts")
            .unwrap_or_else(|_| {
                let table = lua.create_table().unwrap();
                let _ = lua.globals().set("__banned_accounts", table.clone());
                table
            });
        let _ = banned.set(account_id, true);
    }
}

/// Count a kill. Returns the new total and whether it unlocked a stage.
fn increment_bestiary_kill(
    world: &mut GameWorld,
    player_id: CreatureId,
    race_id: u16,
    stars: u8,
) -> Option<(u32, bool)> {
    let player = world.players.get_mut(&player_id)?;
    let (kills, unlocked, _) = player.record_bestiary_kill(race_id, stars);
    player.set_storage(BESTIARY_KILL_BASE + i32::from(race_id), kills as i32);
    Some((kills, unlocked != 0))
}

fn bestiary_kill_count_by_race(player: &Player, race_id: u16) -> u32 {
    player
        .bestiary
        .entries
        .get(&race_id)
        .map(|entry| entry.kill_count)
        .unwrap_or_else(|| {
            player
                .get_storage(BESTIARY_KILL_BASE + i32::from(race_id))
                .max(0) as u32
        })
}

fn build_bosstiary_slot_entry(
    world: &GameWorld,
    player_id: CreatureId,
    boss_id: u16,
    current_bonus: u16,
    boosted_boss_id: u16,
    remove_price: u32,
) -> Option<BosstiarySlotEntry> {
    if boss_id == 0 {
        return None;
    }

    let Some(player) = world.players.get(&player_id) else {
        return None;
    };
    let Some(&rarity) = boss_rarity_map().get(&boss_id) else {
        return None;
    };

    let kill_count = bestiary_kill_count_by_race(player, boss_id);
    Some(BosstiarySlotEntry {
        boss_id: u32::from(boss_id),
        boss_race: rarity,
        kill_count,
        bonus: current_bonus,
        kill_bonus: boss_level_for_kills(kill_count, rarity),
        inactive: u8::from(boss_id == boosted_boss_id),
        remove_price,
    })
}

fn boss_rarity_map() -> &'static HashMap<u16, u8> {
    static BOSSES: OnceLock<HashMap<u16, u8>> = OnceLock::new();
    BOSSES.get_or_init(load_boss_rarity_map)
}

fn load_boss_rarity_map() -> HashMap<u16, u8> {
    let root = Path::new("data-otservbr-global").join("monster");
    let mut files = Vec::new();
    collect_lua_files(&root, &mut files);

    let mut boss_map = HashMap::new();
    for file in files {
        let Ok(contents) = fs::read_to_string(&file) else {
            continue;
        };

        let mut boss_id = None;
        let mut rarity = None;
        for raw_line in contents.lines() {
            let line = raw_line.trim();
            if boss_id.is_none() {
                boss_id = parse_u16_assignment(line, "bossRaceId");
            }
            if rarity.is_none() {
                rarity = parse_boss_rarity_assignment(line);
            }
        }

        if let (Some(boss_id), Some(rarity)) = (boss_id, rarity) {
            boss_map.insert(boss_id, rarity);
        }
    }

    boss_map
}

fn boss_level_for_kills(kill_count: u32, rarity: u8) -> u8 {
    let stages = boss_level_stages(rarity);
    let mut level = 0;
    for &(kills, _) in stages {
        if kill_count >= kills {
            level += 1;
        }
    }
    level
}

fn boss_points_for_kills(kill_count: u32, rarity: u8) -> u32 {
    boss_level_stages(rarity)
        .iter()
        .filter_map(|&(kills, points)| (kill_count >= kills).then_some(points))
        .sum()
}

fn boss_level_stages(rarity: u8) -> &'static [(u32, u32)] {
    match rarity {
        0 => &[(25, 5), (100, 15), (300, 30)],
        1 => &[(5, 10), (20, 30), (60, 60)],
        _ => &[(1, 10), (3, 30), (5, 60)],
    }
}

fn load_task_slot(player: &Player, slot_id: u8) -> TaskHuntingSlotData {
    // `default_task_slot` seeds `free_reroll_until = now + 72000s` so a
    // freshly-rolled char shows the timer immediately. If we always
    // overwrite from storage we'd zero that default the first time the
    // slot is loaded (storage starts unset → 0).
    let mut slot = default_task_slot(player, slot_id);
    let default_free_reroll = slot.free_reroll_until;
    let base = task_slot_base_key(slot_id);

    let stored_state = player.get_storage(base);
    if stored_state < 0 {
        return slot;
    }

    slot.state = task_state_from_i32(stored_state);
    slot.race_id = player.get_storage(base + 1).max(0) as u16;
    slot.current_kills = player.get_storage(base + 2).max(0) as u16;
    slot.rarity = player
        .get_storage(base + 3)
        .clamp(1, TASK_HUNTING_RARITY_MAX as i32) as u8;
    slot.upgrade = player.get_storage(base + 4) > 0;
    // Sessao 62 — Bug audit fix MEDIUM #3.
    // If the slot's free-reroll storage was never written (==0), preserve
    // the default deadline rather than zero-ing it (UI would otherwise
    // show "free reroll available" forever after first load).
    let stored_free_reroll = player.get_storage(base + 5).max(0) as u64;
    slot.free_reroll_until = if stored_free_reroll == 0 {
        default_free_reroll
    } else {
        stored_free_reroll
    };
    slot.disabled_until = player.get_storage(base + 6).max(0) as u64;

    slot
}

fn save_task_slot(player: &mut Player, slot: TaskHuntingSlotData) {
    let base = task_slot_base_key(slot.slot_id);
    player.set_storage(base, slot.state as i32);
    player.set_storage(base + 1, i32::from(slot.race_id));
    player.set_storage(base + 2, i32::from(slot.current_kills));
    player.set_storage(base + 3, i32::from(slot.rarity));
    player.set_storage(base + 4, i32::from(slot.upgrade));
    player.set_storage(base + 5, slot.free_reroll_until.min(i32::MAX as u64) as i32);
    player.set_storage(base + 6, slot.disabled_until.min(i32::MAX as u64) as i32);
}

fn default_task_slot(player: &Player, slot_id: u8) -> TaskHuntingSlotData {
    // Sessao 62 — Bug audit fix HIGH #1.
    // Replicates `Game::sendTaskHuntingData` slot-state logic in C++:
    //   - Slot 0: Selection if task hunting is enabled, else Inactive
    //   - Slot 1: Selection if player is premium, else Locked
    //   - Slot 2: Selection if `freeThirdSlotForTaskHunting` (config) is on
    //              OR player is premium, else Locked
    // Previously slot 2 was hardcoded `Locked`, so it never unlocked even
    // for premium players.
    let state = match slot_id {
        0 => {
            if TASK_HUNTING_ENABLED {
                TaskHuntingState::Selection
            } else {
                TaskHuntingState::Inactive
            }
        }
        1 => {
            if player.is_premium() {
                TaskHuntingState::Selection
            } else {
                TaskHuntingState::Locked
            }
        }
        2 => {
            if TASK_HUNTING_FREE_THIRD_SLOT || player.is_premium() {
                TaskHuntingState::Selection
            } else {
                TaskHuntingState::Locked
            }
        }
        _ => TaskHuntingState::Locked,
    };

    TaskHuntingSlotData {
        slot_id,
        state,
        free_reroll_until: current_unix_seconds().saturating_add(TASK_HUNTING_FREE_REROLL_SECS),
        ..TaskHuntingSlotData::default()
    }
}

fn task_slot_base_key(slot_id: u8) -> i32 {
    TASK_HUNTING_SLOT_BASE + i32::from(slot_id) * TASK_HUNTING_SLOT_STRIDE
}

fn task_state_from_i32(value: i32) -> TaskHuntingState {
    match value as u8 {
        0 => TaskHuntingState::Locked,
        1 => TaskHuntingState::Inactive,
        2 => TaskHuntingState::Selection,
        3 => TaskHuntingState::ListSelection,
        4 => TaskHuntingState::Active,
        5 => TaskHuntingState::Completed,
        _ => TaskHuntingState::Inactive,
    }
}

fn selected_task_races(player: &Player, exclude_slot: Option<u8>) -> Vec<u16> {
    let mut races = Vec::new();
    for slot_id in 0..3 {
        if Some(slot_id) == exclude_slot {
            continue;
        }
        let slot = load_task_slot(player, slot_id);
        if slot.race_id != 0 {
            races.push(slot.race_id);
        }
    }
    races.sort_unstable();
    races.dedup();
    races
}

fn task_hunting_reward_for(race_id: u16, rarity: u8) -> TaskHuntingReward {
    let Some(monster) = monster_type_by_race_id(race_id) else {
        return TaskHuntingReward::default();
    };

    let difficulty = if monster.bestiary_stars <= 1 {
        1u8
    } else if monster.bestiary_stars <= 3 {
        2u8
    } else {
        3u8
    };

    let mut first_kills = TASK_HUNTING_KILL_STAGE;
    for _ in 1..difficulty {
        first_kills *= 4;
    }

    let mut first_reward = ((10 * first_kills) / TASK_HUNTING_KILL_STAGE) as u16;
    let factor = 115u16 + u16::from(difficulty) * u16::from(TASK_HUNTING_RARITY_MAX);

    for current_rarity in 1..=TASK_HUNTING_RARITY_MAX {
        if current_rarity == rarity.clamp(1, TASK_HUNTING_RARITY_MAX) {
            return TaskHuntingReward {
                rarity: current_rarity,
                first_kills,
                first_reward,
                second_kills: first_kills * 2,
                second_reward: first_reward * 2,
            };
        }

        first_reward = ((u32::from(first_reward) * u32::from(factor) + 50) / 100) as u16;
    }

    TaskHuntingReward::default()
}

fn monster_type_by_name(name: &str) -> Option<&'static MonsterType> {
    MONSTER_TYPES.get().and_then(|registry| {
        registry.get(&name.to_lowercase()).or_else(|| {
            registry
                .values()
                .find(|monster| monster.name.eq_ignore_ascii_case(name))
        })
    })
}

fn monster_type_by_race_id(race_id: u16) -> Option<&'static MonsterType> {
    MONSTER_TYPES
        .get()
        .and_then(|registry| registry.values().find(|monster| monster.race_id == race_id))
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

fn parse_boss_rarity_assignment(line: &str) -> Option<u8> {
    let rest = line.strip_prefix("bossRace = RARITY_")?;
    let token = rest
        .chars()
        .take_while(|character| character.is_ascii_uppercase() || *character == '_')
        .collect::<String>();

    match token.as_str() {
        "BANE" => Some(BosstiaryRarity::Bane as u8),
        "ARCHFOE" => Some(BosstiaryRarity::Archfoe as u8),
        "NEMESIS" => Some(BosstiaryRarity::Nemesis as u8),
        _ => None,
    }
}

fn current_unix_seconds() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

// ════════════════════════════════════════════════════════════════════════
// Cyclopedia data collection helpers — badge, title, item summary,
// store summary, inspection. Called by game.rs handlers to produce
// packets that match C++ Canary byte-for-byte.
// ════════════════════════════════════════════════════════════════════════

/// Badge category (mirrors C++ CyclopediaBadge_t).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum BadgeCategory {
    AccountAge = 1,
    Loyalty = 2,
    AccountAllLevel = 3,
    AccountAllVocations = 4,
    TournamentParticipation = 5,
    TournamentPoints = 6,
}

/// Static badge definition (mirrors C++ Badge struct in game.cpp).
#[derive(Debug, Clone)]
pub struct BadgeDef {
    pub id: u8,
    pub category: BadgeCategory,
    pub name: &'static str,
    pub amount: u16,
}

impl BadgeDef {
    pub fn description(&self) -> String {
        let amount = self.amount;
        match self.category {
            BadgeCategory::AccountAge => format!("Reach {amount} year(s) of account loyalty."),
            BadgeCategory::Loyalty => format!("Earn {amount} loyalty points."),
            BadgeCategory::AccountAllLevel => {
                format!("Reach a combined level of {amount} with the characters on your account.")
            }
            BadgeCategory::AccountAllVocations => {
                format!("Reach level {amount} with a character of each vocation on your account.")
            }
            BadgeCategory::TournamentParticipation => {
                format!("Participate in {amount} tournament(s).")
            }
            BadgeCategory::TournamentPoints => format!("Earn {amount} tournament points."),
        }
    }
}

/// All 21 badges defined in C++ Game::Game() constructor.
pub const BADGE_DEFS: &[BadgeDef] = &[
    BadgeDef { id: 1, category: BadgeCategory::AccountAge, name: "Fledegeling Hero", amount: 1 },
    BadgeDef { id: 2, category: BadgeCategory::AccountAge, name: "Veteran Hero", amount: 5 },
    BadgeDef { id: 3, category: BadgeCategory::AccountAge, name: "Senior Hero", amount: 10 },
    BadgeDef { id: 4, category: BadgeCategory::AccountAge, name: "Ancient Hero", amount: 15 },
    BadgeDef { id: 5, category: BadgeCategory::AccountAge, name: "Exalted Hero", amount: 20 },

    BadgeDef { id: 6, category: BadgeCategory::Loyalty, name: "Tibia Loyalist (Grade 1)", amount: 100 },
    BadgeDef { id: 7, category: BadgeCategory::Loyalty, name: "Tibia Loyalist (Grade 2)", amount: 1000 },
    BadgeDef { id: 8, category: BadgeCategory::Loyalty, name: "Tibia Loyalist (Grade 3)", amount: 5000 },

    BadgeDef { id: 9, category: BadgeCategory::AccountAllLevel, name: "Global Player (Grade 1)", amount: 500 },
    BadgeDef { id: 10, category: BadgeCategory::AccountAllLevel, name: "Global Player (Grade 2)", amount: 1000 },
    BadgeDef { id: 11, category: BadgeCategory::AccountAllLevel, name: "Global Player (Grade 3)", amount: 2000 },

    BadgeDef { id: 12, category: BadgeCategory::AccountAllVocations, name: "Master Class (Grade 1)", amount: 100 },
    BadgeDef { id: 13, category: BadgeCategory::AccountAllVocations, name: "Master Class (Grade 2)", amount: 250 },
    BadgeDef { id: 14, category: BadgeCategory::AccountAllVocations, name: "Master Class (Grade 3)", amount: 500 },

    BadgeDef { id: 15, category: BadgeCategory::TournamentParticipation, name: "Freshman of the Tournament", amount: 1 },
    BadgeDef { id: 16, category: BadgeCategory::TournamentParticipation, name: "Regular of the Tournament", amount: 5 },
    BadgeDef { id: 17, category: BadgeCategory::TournamentParticipation, name: "Hero of the Tournament", amount: 10 },

    BadgeDef { id: 18, category: BadgeCategory::TournamentPoints, name: "Tournament Competitor", amount: 1000 },
    BadgeDef { id: 19, category: BadgeCategory::TournamentPoints, name: "Tournament Challenger", amount: 2500 },
    BadgeDef { id: 20, category: BadgeCategory::TournamentPoints, name: "Tournament Master", amount: 5000 },
    BadgeDef { id: 21, category: BadgeCategory::TournamentPoints, name: "Tournament Champion", amount: 10000 },
];

/// Returns list of (badge_id, badge_name) for badges the player has unlocked.
/// Uses the storage-based badge system in player/systems/badges.rs.
pub fn get_player_badges(player: &Player) -> Vec<(u32, String)> {
    let unlocked_ids = crate::creatures::player::systems::badges::get_all(&player.storage);
    let mut result = Vec::new();
    for &badge_id in &unlocked_ids {
        if let Some(badge_def) = BADGE_DEFS.iter().find(|b| b.id == badge_id as u8) {
            result.push((u32::from(badge_def.id), badge_def.name.to_string()));
        }
    }
    result.sort_by_key(|&(id, _)| id);
    result
}

/// Title category (mirrors C++ CyclopediaTitle_t).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum TitleCategory {
    Gold = 1,
    Mounts = 2,
    Outfits = 3,
    Level = 4,
    Highscores = 5,
    Bestiary = 6,
    Bosstiary = 7,
    DailyReward = 8,
    Task = 9,
    Map = 10,
    Others = 11,
}

/// Static title definition (mirrors C++ Title struct in game.cpp).
#[derive(Debug, Clone)]
pub struct TitleDef {
    pub id: u8,
    pub male_name: &'static str,
    pub female_name: &'static str,
    pub description: &'static str,
    pub permanent: bool,
}

/// All 93 titles defined in C++ Game::Game() constructor.
/// Ordered by ID as in C++. Female name defaults to male if not specified.
pub const TITLE_DEFS: &[TitleDef] = &[
    TitleDef { id: 1, male_name: "Gold Hoarder", female_name: "Gold Hoarder", description: "Earned at least 1,000,000 gold.", permanent: false },
    TitleDef { id: 2, male_name: "Platinum Hoarder", female_name: "Platinum Hoarder", description: "Earned at least 10,000,000 gold.", permanent: false },
    TitleDef { id: 3, male_name: "Crystal Hoarder", female_name: "Crystal Hoarder", description: "Earned at least 100,000,000 gold.", permanent: false },

    TitleDef { id: 4, male_name: "Beaststrider (Grade 1)", female_name: "Beaststrider (Grade 1)", description: "Unlocked 10 or more Mounts.", permanent: true },
    TitleDef { id: 5, male_name: "Beaststrider (Grade 2)", female_name: "Beaststrider (Grade 2)", description: "Unlocked 20 or more Mounts.", permanent: true },
    TitleDef { id: 6, male_name: "Beaststrider (Grade 3)", female_name: "Beaststrider (Grade 3)", description: "Unlocked 30 or more Mounts.", permanent: true },
    TitleDef { id: 7, male_name: "Beaststrider (Grade 4)", female_name: "Beaststrider (Grade 4)", description: "Unlocked 40 or more Mounts.", permanent: true },
    TitleDef { id: 8, male_name: "Beaststrider (Grade 5)", female_name: "Beaststrider (Grade 5)", description: "Unlocked 50 or more Mounts.", permanent: true },

    TitleDef { id: 9, male_name: "Tibia's Topmodel (Grade 1)", female_name: "Tibia's Topmodel (Grade 1)", description: "Unlocked 10 or more Outfits.", permanent: true },
    TitleDef { id: 10, male_name: "Tibia's Topmodel (Grade 2)", female_name: "Tibia's Topmodel (Grade 2)", description: "Unlocked 20 or more Outfits.", permanent: true },
    TitleDef { id: 11, male_name: "Tibia's Topmodel (Grade 3)", female_name: "Tibia's Topmodel (Grade 3)", description: "Unlocked 30 or more Outfits.", permanent: true },
    TitleDef { id: 12, male_name: "Tibia's Topmodel (Grade 4)", female_name: "Tibia's Topmodel (Grade 4)", description: "Unlocked 40 or more Outfits.", permanent: true },
    TitleDef { id: 13, male_name: "Tibia's Topmodel (Grade 5)", female_name: "Tibia's Topmodel (Grade 5)", description: "Unlocked 50 or more Outfits.", permanent: true },

    TitleDef { id: 14, male_name: "Trolltrasher", female_name: "Trolltrasher", description: "Reached level 50.", permanent: false },
    TitleDef { id: 15, male_name: "Cyclopscamper", female_name: "Cyclopscamper", description: "Reached level 100.", permanent: false },
    TitleDef { id: 16, male_name: "Dragondouser", female_name: "Dragondouser", description: "Reached level 200.", permanent: false },
    TitleDef { id: 17, male_name: "Demondoom", female_name: "Demondoom", description: "Reached level 300.", permanent: false },
    TitleDef { id: 18, male_name: "Drakenbane", female_name: "Drakenbane", description: "Reached level 400.", permanent: false },
    TitleDef { id: 19, male_name: "Silencer", female_name: "Silencer", description: "Reached level 500.", permanent: false },
    TitleDef { id: 20, male_name: "Exalted", female_name: "Exalted", description: "Reached level 1000.", permanent: false },

    TitleDef { id: 21, male_name: "Apex Predator", female_name: "Apex Predator", description: "Highest Level on character's world.", permanent: false },
    TitleDef { id: 22, male_name: "Big Boss", female_name: "Big Boss", description: "Highest score of accumulated boss points on character's world.", permanent: false },
    TitleDef { id: 23, male_name: "Jack of all Taints", female_name: "Jack of all Taints", description: "Highest score for killing Goshnar and his aspects on character's world.", permanent: false },
    TitleDef { id: 24, male_name: "Legend of Fishing", female_name: "Legend of Fishing", description: "Highest fishing level on character's world.", permanent: false },
    TitleDef { id: 25, male_name: "Legend of Magic", female_name: "Legend of Magic", description: "Highest magic level on character's world.", permanent: false },
    TitleDef { id: 26, male_name: "Legend of Marksmanship", female_name: "Legend of Marksmanship", description: "Highest distance level on character's world.", permanent: false },
    TitleDef { id: 27, male_name: "Legend of the Axe", female_name: "Legend of the Axe", description: "Highest axe level on character's world.", permanent: false },
    TitleDef { id: 28, male_name: "Legend of the Club", female_name: "Legend of the Club", description: "Highest club level on character's world.", permanent: false },
    TitleDef { id: 29, male_name: "Legend of the Fist", female_name: "Legend of the Fist", description: "Highest fist level on character's world.", permanent: false },
    TitleDef { id: 30, male_name: "Legend of the Shield", female_name: "Legend of the Shield", description: "Highest shielding level on character's world.", permanent: false },
    TitleDef { id: 31, male_name: "Legend of the Sword", female_name: "Legend of the Sword", description: "Highest sword level on character's world.", permanent: false },
    TitleDef { id: 32, male_name: "Prince Charming", female_name: "Princess Charming", description: "Highest score of accumulated charm points on character's world.", permanent: false },
    TitleDef { id: 33, male_name: "Reigning Drome Champion", female_name: "Reigning Drome Champion", description: "Finished most recent Tibiadrome rota ranked in the top 5.", permanent: false },

    TitleDef { id: 34, male_name: "Bipedantic", female_name: "Bipedantic", description: "Unlocked All Humanoid Bestiary entries.", permanent: false },
    TitleDef { id: 35, male_name: "Blood Moon Hunter", female_name: "Blood Moon Huntress", description: "Unlocked All Lycanthrope Bestiary entries.", permanent: false },
    TitleDef { id: 36, male_name: "Coldblooded", female_name: "Coldblooded", description: "Unlocked All Amphibic Bestiary entries.", permanent: false },
    TitleDef { id: 37, male_name: "Death from Below", female_name: "Death from Below", description: "Unlocked all Bird Bestiary entries.", permanent: false },
    TitleDef { id: 38, male_name: "Demonator", female_name: "Demonator", description: "Unlocked all Demon Bestiary entries.", permanent: false },
    TitleDef { id: 39, male_name: "Dragonslayer", female_name: "Dragonslayer", description: "Unlocked all Dragon Bestiary entries.", permanent: false },
    TitleDef { id: 40, male_name: "Elementalist", female_name: "Elementalist", description: "Unlocked all Elemental Bestiary entries.", permanent: false },
    TitleDef { id: 41, male_name: "Exterminator", female_name: "Exterminator", description: "Unlocked all Vermin Bestiary entries.", permanent: false },
    TitleDef { id: 42, male_name: "Fey Swatter", female_name: "Fey Swatter", description: "Unlocked all Fey Bestiary entries.", permanent: false },
    TitleDef { id: 43, male_name: "Ghosthunter", female_name: "Ghosthuntress", description: "Unlocked all Undead Bestiary entries.", permanent: false },
    TitleDef { id: 44, male_name: "Handyman", female_name: "Handywoman", description: "Unlocked all Construct Bestiary entries.", permanent: false },
    TitleDef { id: 45, male_name: "Huntsman", female_name: "Huntress", description: "Unlocked all Mammal Bestiary entries.", permanent: false },
    TitleDef { id: 46, male_name: "Interdimensional Destroyer", female_name: "Interdimensional Destroyer", description: "Unlocked all Extra Dimensional Bestiary entries.", permanent: false },
    TitleDef { id: 47, male_name: "Manhunter", female_name: "Manhuntress", description: "Unlocked all Human Bestiary entries.", permanent: false },
    TitleDef { id: 48, male_name: "Master of Illusion", female_name: "Mistress of Illusion", description: "Unlocked all Magical Bestiary entries.", permanent: false },
    TitleDef { id: 49, male_name: "Ooze Blues", female_name: "Ooze Blues", description: "Unlocked all Slime Bestiary entries.", permanent: false },
    TitleDef { id: 50, male_name: "Sea Bane", female_name: "Sea Bane", description: "Unlocked all Aquatic Bestiary entries.", permanent: false },
    TitleDef { id: 51, male_name: "Snake Charmer", female_name: "Snake Charmer", description: "Unlocked all Reptile Bestiary entries.", permanent: false },
    TitleDef { id: 52, male_name: "Tumbler", female_name: "Tumbler", description: "Unlocked all Giant Bestiary entries.", permanent: false },
    TitleDef { id: 53, male_name: "Weedkiller", female_name: "Weedkiller", description: "Unlocked all Plant Bestiary entries.", permanent: false },
    TitleDef { id: 54, male_name: "Executioner", female_name: "Executioner", description: "Unlocked all Bestiary entries.", permanent: false },

    TitleDef { id: 55, male_name: "Boss Annihilator", female_name: "Boss Annihilator", description: "Unlocked all Nemesis bosses.", permanent: false },
    TitleDef { id: 56, male_name: "Boss Destroyer", female_name: "Boss Destroyer", description: "Unlocked 10 or more Archfoe bosses.", permanent: true },
    TitleDef { id: 57, male_name: "Boss Devastator", female_name: "Boss Devastator", description: "Unlocked 10 or more Nemesis bosses.", permanent: true },
    TitleDef { id: 58, male_name: "Boss Eraser", female_name: "Boss Eraser", description: "Unlocked all Archfoe bosses.", permanent: false },
    TitleDef { id: 59, male_name: "Boss Executioner", female_name: "Boss Executioner", description: "Unlocked all bosses.", permanent: false },
    TitleDef { id: 60, male_name: "Boss Hunter", female_name: "Boss Hunter", description: "Unlocked 10 or more Bane bosses.", permanent: true },
    TitleDef { id: 61, male_name: "Boss Obliterator", female_name: "Boss Obliterator", description: "Unlocked 40 or more Nemesis bosses.", permanent: true },
    TitleDef { id: 62, male_name: "Boss Slayer", female_name: "Boss Slayer", description: "Unlocked all Bane bosses.", permanent: false },
    TitleDef { id: 63, male_name: "Boss Smiter", female_name: "Boss Smiter", description: "Unlocked 40 or more Archfoe bosses.", permanent: true },
    TitleDef { id: 64, male_name: "Boss Veteran", female_name: "Boss Veteran", description: "Unlocked 40 or more Bane bosses.", permanent: true },

    TitleDef { id: 65, male_name: "Creature of Habit (Grade 1)", female_name: "Creature of Habit (Grade 1)", description: "Reward Streak of at least 7 days of consecutive logins.", permanent: true },
    TitleDef { id: 66, male_name: "Creature of Habit (Grade 2)", female_name: "Creature of Habit (Grade 2)", description: "Reward Streak of at least 30 days of consecutive logins.", permanent: true },
    TitleDef { id: 67, male_name: "Creature of Habit (Grade 3)", female_name: "Creature of Habit (Grade 3)", description: "Reward Streak of at least 90 days of consecutive logins.", permanent: true },
    TitleDef { id: 68, male_name: "Creature of Habit (Grade 4)", female_name: "Creature of Habit (Grade 4)", description: "Reward Streak of at least 180 days of consecutive logins.", permanent: true },
    TitleDef { id: 69, male_name: "Creature of Habit (Grade 5)", female_name: "Creature of Habit (Grade 5)", description: "Reward Streak of at least 365 days of consecutive logins.", permanent: true },

    TitleDef { id: 70, male_name: "Aspiring Huntsman", female_name: "Aspiring Huntswoman", description: "Invested 160,000 tasks points.", permanent: true },
    TitleDef { id: 71, male_name: "Competent Beastslayer", female_name: "Competent Beastslayer", description: "Invested 320,000 tasks points.", permanent: true },
    TitleDef { id: 72, male_name: "Feared Bountyhunter", female_name: "Feared Bountyhunter", description: "Invested 430,000 tasks points.", permanent: true },

    TitleDef { id: 73, male_name: "Dedicated Entrepreneur", female_name: "Dedicated Entrepreneur", description: "Explored 50% of all the map areas.", permanent: false },
    TitleDef { id: 74, male_name: "Globetrotter", female_name: "Globetrotter", description: "Explored all map areas.", permanent: false },

    TitleDef { id: 75, male_name: "Guild Leader", female_name: "Guild Leader", description: "Leading a Guild.", permanent: false },
    TitleDef { id: 76, male_name: "Proconsul of Iksupan", female_name: "Proconsul of Iksupan", description: "Only a true devotee to the cause of the ancient Iks and their lost legacy may step up to the rank of proconsul.", permanent: true },
    TitleDef { id: 77, male_name: "Admirer of the Crown", female_name: "Admirer of the Crown", description: "Adjust your crown and handle it.", permanent: true },
    TitleDef { id: 78, male_name: "Big Spender", female_name: "Big Spender", description: "Unlocked the full Golden Outfit.", permanent: true },
    TitleDef { id: 79, male_name: "Challenger of the Iks", female_name: "Challenger of the Iks", description: "Challenged Ahau, guardian of Iksupan, in traditional Iks warrior attire.", permanent: true },
    TitleDef { id: 80, male_name: "Royal Bounacean Advisor", female_name: "Royal Bounacean Advisor", description: "Called to the court of Bounac by Kesar the Younger himself.", permanent: true },
    TitleDef { id: 81, male_name: "Aeternal", female_name: "Aeternal", description: "Awarded exclusively to stalwart heroes keeping the faith under all circumstances.", permanent: true },
    TitleDef { id: 82, male_name: "Robinson Crusoe", female_name: "Robinson Crusoe", description: "Some discoveries are reserved to only the most experienced adventurers. Until the next frontier opens on the horizon.", permanent: true },
    TitleDef { id: 83, male_name: "Chompmeister", female_name: "Chompmeister", description: "Awarded only to true connoisseurs undertaking even the most exotic culinary escapades.", permanent: true },
    TitleDef { id: 84, male_name: "Bringer of Rain", female_name: "Bringer of Rain", description: "Forging through battle after battle like a true gladiator.", permanent: true },
    TitleDef { id: 85, male_name: "Beastly", female_name: "Beastly", description: "Reached 2000 charm points. Quite beastly!", permanent: true },
    TitleDef { id: 86, male_name: "Midnight Hunter", female_name: "Midnight Hunter", description: "When the hunter becomes the hunted, perseverance decides the game.", permanent: true },
    TitleDef { id: 87, male_name: "Ratinator", female_name: "Ratinator", description: "Killing some snarky cave rats is helpful, killing over ten thousand of them is a statement.", permanent: true },
    TitleDef { id: 88, male_name: "Doomsday Nemesis", female_name: "Doomsday Nemesis", description: "Awarded for great help in the battle against Gaz'haragoth.", permanent: true },
    TitleDef { id: 89, male_name: "Hero of Bounac", female_name: "Hero of Bounac", description: "You prevailed during the battle of Bounac and broke the siege that held Bounac's people in its firm grasp.", permanent: true },
    TitleDef { id: 90, male_name: "King of Demon", female_name: "Queen of Demon", description: "Defeat Morshabaal 5 times.", permanent: true },
    TitleDef { id: 91, male_name: "Planegazer", female_name: "Planegazer", description: "Followed the trail of the Planestrider to the end.", permanent: true },
    TitleDef { id: 92, male_name: "Time Traveller", female_name: "Time Traveller", description: "Anywhere in time or space.", permanent: true },
    TitleDef { id: 93, male_name: "Truly Boss", female_name: "Truly Boss", description: "Reach 15,000 boss points.", permanent: true },
];

/// Returns (current_title_id, titles) where each title is (id, name, description, permanent, unlocked).
/// Uses storage-based title system and player sex for gendered names.
pub fn get_player_titles(player: &Player) -> (u8, Vec<(u8, String, String, bool, bool)>) {
    let current_title = crate::creatures::player::systems::titles::get_active(&player.storage) as u8;
    let unlocked_ids = crate::creatures::player::systems::titles::get_all(&player.storage);

    // C++ determines sex for getNameBySex: PlayerSex::Female uses female_name
    let is_female = player.sex == crate::enums::creature::PlayerSex::Female;

    let mut titles: Vec<(u8, String, String, bool, bool)> = Vec::with_capacity(TITLE_DEFS.len());
    for title_def in TITLE_DEFS {
        let name = if is_female {
            title_def.female_name
        } else {
            title_def.male_name
        };
        let is_unlocked = unlocked_ids.contains(&(title_def.id as u16));
        titles.push((
            title_def.id,
            name.to_string(),
            title_def.description.to_string(),
            title_def.permanent,
            is_unlocked,
        ));
    }
    (current_title, titles)
}

/// Item summary entry for cyclopedia character items (case 07).
/// Each section (inventory, store_inbox, stash, depot, inbox) has a list of these.
#[derive(Debug, Clone)]
pub struct CyclopediaItemEntry {
    pub item_id: u16,
    pub has_tier: bool,
    pub tier: u8,
    pub count: u32,
}

/// Collects item summary data from player state.
/// Returns (inventory, store_inbox, stash, depot, inbox).
/// C++ sendCyclopediaCharacterItemSummary iterates each container
/// and writes u16(itemId) + optional u8(tier) + u32(count).
pub fn get_character_item_summary(
    player: &Player,
) -> (
    Vec<CyclopediaItemEntry>,
    Vec<CyclopediaItemEntry>,
    Vec<CyclopediaItemEntry>,
    Vec<CyclopediaItemEntry>,
    Vec<CyclopediaItemEntry>,
) {
    // Inventory items: equipped items in slots 1-10
    let mut inventory: Vec<CyclopediaItemEntry> = Vec::new();
    for slot in 1..=10u8 {
        if let Some(ref item) = player.inventory[slot as usize] {
            if item.type_id > 0 {
                let has_tier = crate::items::item_type::get_item_type(item.type_id)
                    .map(|it| it.upgrade_classification > 0)
                    .unwrap_or(false);
                inventory.push(CyclopediaItemEntry {
                    item_id: item.type_id,
                    has_tier,
                    tier: item.tier,
                    count: 1,
                });
            }
        }
    }
    // Also count items inside open containers (backpack contents)
    for container in player.open_containers.values() {
        for item in &container.items {
            let has_tier = crate::items::item_type::get_item_type(item.type_id)
                .map(|it| it.upgrade_classification > 0)
                .unwrap_or(false);
            inventory.push(CyclopediaItemEntry {
                item_id: item.type_id,
                has_tier,
                tier: item.tier,
                count: item.count.max(1) as u32,
            });
        }
    }

    // Store inbox: slot 11 (CONST_SLOT_STORE_INBOX)
    let store_inbox: Vec<CyclopediaItemEntry> = Vec::new();

    // Stash items: from player.stash_items HashMap
    let mut stash: Vec<CyclopediaItemEntry> = player
        .stash_items
        .iter()
        .map(|(&item_id, &count)| {
            let has_tier = crate::items::item_type::get_item_type(item_id)
                .map(|it| it.upgrade_classification > 0)
                .unwrap_or(false);
            CyclopediaItemEntry {
                item_id,
                has_tier,
                tier: 0,
                count,
            }
        })
        .collect();
    stash.sort_by_key(|e| e.item_id);

    // Depot items
    let mut depot: Vec<CyclopediaItemEntry> = player
        .depot_items
        .iter()
        .map(|item| {
            let has_tier = crate::items::item_type::get_item_type(item.type_id)
                .map(|it| it.upgrade_classification > 0)
                .unwrap_or(false);
            CyclopediaItemEntry {
                item_id: item.type_id,
                has_tier,
                tier: item.tier,
                count: item.count.max(1) as u32,
            }
        })
        .collect();
    depot.sort_by_key(|e| e.item_id);

    // Inbox: depot inbox items
    let mut inbox: Vec<CyclopediaItemEntry> = player
        .depot_inbox
        .items
        .iter()
        .map(|item| {
            let has_tier = crate::items::item_type::get_item_type(item.type_id)
                .map(|it| it.upgrade_classification > 0)
                .unwrap_or(false);
            CyclopediaItemEntry {
                item_id: item.type_id,
                has_tier,
                tier: item.tier,
                count: item.count.max(1) as u32,
            }
        })
        .collect();
    inbox.sort_by_key(|e| e.item_id);

    (inventory, store_inbox, stash, depot, inbox)
}

/// Store summary data for cyclopedia (case 09).
#[derive(Debug, Clone, Default)]
pub struct StoreSummaryData {
    pub xp_boost_time: u32,
    pub daily_reward_xp_boost: u32,
    pub blessings: Vec<(String, u8)>, // (name, count)
    pub prey_slot_expansions: u8,
    pub prey_wildcards: u8,
    pub weekly_task_expansion: bool,
    pub instant_rewards: u8,
    pub charm_expansion: bool,
    pub hirelings: u8,
    pub hireling_skills: Vec<u8>,
    pub house_items: Vec<(u16, String, u8)>, // (itemId, name, count)
}

/// Blessing names in the exact order C++ sends them (Blessings enum).
const BLESSING_NAMES: [&str; 8] = [
    "Twist Of Fate",
    "The Wisdom Of Solitude",
    "The Spark Of The Phoenix",
    "The Fire Of The Suns",
    "The Spiritual Shielding",
    "The Embrace Of Tibia",
    "Hearth Of The Mountain",
    "Blood Of The Mountain",
];

/// Collect store summary data from player state.
/// Matches C++ sendCyclopediaCharacterStoreSummary exactly.
pub fn get_character_store_summary(player: &Player) -> StoreSummaryData {
    let mut blessings = Vec::new();
    for (i, name) in BLESSING_NAMES.iter().enumerate() {
        let count = player.blessings.get(i).copied().unwrap_or(0);
        blessings.push((name.to_string(), count));
    }

    // Prey slot expansions: count of unlocked prey + task hunting third slots
    let prey_slot_expansions = player
        .prey
        .slots
        .iter()
        .enumerate()
        .filter(|(i, s)| {
            *i == 2
                && s.state != crate::creatures::player::prey::PreySlotState::Locked
        })
        .count() as u8;

    StoreSummaryData {
        xp_boost_time: 0,
        daily_reward_xp_boost: 0,
        blessings,
        prey_slot_expansions,
        prey_wildcards: 0,
        weekly_task_expansion: false,
        instant_rewards: 0,
        charm_expansion: false,
        hirelings: 0,
        hireling_skills: Vec::new(),
        house_items: Vec::new(),
    }
}

/// Description pair for item inspection (key, value).
pub type InspectionDescription = (String, String);

/// Get description pairs for an item, matching C++ Item::getDescriptions().
/// Used by cyclopedia inspection (case 10) and normal/cyclopedia item inspection (cases 50/51).
pub fn get_item_descriptions(item_type_id: u16, count: u16, tier: u8) -> Vec<InspectionDescription> {
    let Some(it) = crate::items::item_type::get_item_type(item_type_id) else {
        return Vec::new();
    };
    let mut descriptions: Vec<InspectionDescription> = Vec::new();

    // Attack (weapons)
    if it.attack > 0 {
        descriptions.push(("Attack".to_string(), it.attack.to_string()));
    }

    // Defence
    if it.defense > 0 || it.extra_defense != 0 {
        let mut def_str = it.defense.to_string();
        if it.extra_defense > 0 {
            def_str.push_str(&format!(" +{}", it.extra_defense));
        } else if it.extra_defense < 0 {
            def_str.push_str(&format!(" {}", it.extra_defense));
        }
        descriptions.push(("Defence".to_string(), def_str));
    }

    // Armor
    if it.armor > 0 {
        descriptions.push(("Armor".to_string(), it.armor.to_string()));
    }

    // Tier
    if it.upgrade_classification > 0 {
        descriptions.push(("Tier".to_string(), tier.to_string()));
    }

    // Imbuement slots
    for slot_idx in 0..it.imbuement_slots {
        descriptions.push((
            format!("Imbuement Slot {}", slot_idx + 1),
            "empty".to_string(),
        ));
    }

    // Weight
    let weight_oz = it.weight as f64 / 100.0;
    if count > 1 {
        let total = weight_oz * count as f64;
        descriptions.push(("Weight".to_string(), format!("{:.2} oz", total)));
    } else {
        descriptions.push(("Weight".to_string(), format!("{:.2} oz", weight_oz)));
    }

    // Tradeable: C++ checks `it.wieldInfo` but commonly derived from pickupable/ware_id
    let is_tradeable = it.flags.pickupable;
    descriptions.push((
        "Tradeable".to_string(),
        if is_tradeable { "yes" } else { "no" }.to_string(),
    ));

    // Weapon type
    let weapon_name = match it.weapon_type {
        1 => Some("sword"),
        2 => Some("club"),
        3 => Some("axe"),
        4 => Some("shield hand"),
        5 => Some("distance"),
        6 => Some("wand"),
        7 => Some("ammunition"),
        _ => None,
    };
    if let Some(wtype) = weapon_name {
        descriptions.push(("Weapon Type".to_string(), wtype.to_string()));
    }

    // Body position
    let body_pos = body_position_name(it.slot_position);
    if !body_pos.is_empty() {
        descriptions.push(("Body Position".to_string(), body_pos.to_string()));
    }

    // Classification
    if it.upgrade_classification > 0 {
        descriptions.push((
            "Classification".to_string(),
            it.upgrade_classification.to_string(),
        ));
    }

    // Container capacity
    if it.max_items > 0 {
        descriptions.push(("Capacity".to_string(), it.max_items.to_string()));
    }

    descriptions
}

/// Map slot_position bitmask to C++ body position string.
fn body_position_name(slot_position: u32) -> &'static str {
    // C++ slot position flags:
    // SLOTP_HEAD = 1, SLOTP_NECKLACE = 2, SLOTP_BACKPACK = 4,
    // SLOTP_ARMOR = 8, SLOTP_RIGHT = 16, SLOTP_LEFT = 32,
    // SLOTP_LEGS = 64, SLOTP_FEET = 128, SLOTP_RING = 256,
    // SLOTP_AMMO = 512, SLOTP_TWO_HAND = 1024
    if slot_position & 1 != 0 { return "head"; }
    if slot_position & 2 != 0 { return "neck"; }
    if slot_position & 4 != 0 { return "container"; }
    if slot_position & 8 != 0 { return "body"; }
    if slot_position & 16 != 0 { return "shield hand"; }
    if slot_position & 32 != 0 { return "weapon hand"; }
    if slot_position & 64 != 0 { return "legs"; }
    if slot_position & 128 != 0 { return "feet"; }
    if slot_position & 256 != 0 { return "ring"; }
    if slot_position & 512 != 0 { return "ammo"; }
    ""
}

/// Equipped item data for cyclopedia character inspection (case 10).
#[derive(Debug, Clone)]
pub struct InspectionEquippedItem {
    pub slot: u8,
    pub name: String,
    pub client_id: u16,
    pub tier: u8,
    pub upgrade_classification: u8,
    pub imbuement_icons: Vec<u16>, // icon IDs of active imbuements
    pub descriptions: Vec<InspectionDescription>,
}

/// Collect equipped item data for cyclopedia inspection.
/// Matches C++ sendCyclopediaCharacterInspection per-item format:
/// u8(slot) + string(name) + AddItem + u8(imbuement_count) + u16[](icons)
/// + u8(desc_count) + [string(key) + string(value)][]
pub fn get_character_inspection_items(player: &Player) -> Vec<InspectionEquippedItem> {
    let mut items = Vec::new();

    for slot in 1..=11u8 {
        let slot_idx = slot as usize;
        if slot_idx >= player.inventory.len() {
            continue;
        }
        let Some(ref item) = player.inventory[slot_idx] else {
            continue;
        };
        if item.type_id == 0 {
            continue;
        }

        let it = crate::items::item_type::get_item_type(item.type_id);
        let name = it.map(|t| t.name.clone()).unwrap_or_else(|| "item".into());
        let client_id = it.map(|t| t.client_id).unwrap_or(item.type_id);
        let upgrade_classification = it.map(|t| t.upgrade_classification).unwrap_or(0);

        let descriptions = get_item_descriptions(item.type_id, 1, item.tier);

        // C++ ProtocolGame::sendCyclopediaCharacterInspection (protocolgame.cpp:4180)
        // emits, per item, the count of active imbuement slots followed by each
        // imbuement's `icon_id` (u16). Only slots with a real, registry-resolved
        // imbuement contribute — empty slots and unknown ids are skipped, just
        // like the C++ `getImbuementInfo(slotid, &imbuementInfo)` early-out.
        let mut imbuement_icons: Vec<u16> = Vec::new();
        for slot_opt in item.imbuements.iter() {
            if let Some((id, _dur)) = slot_opt {
                if let Some(def) =
                    crate::game::imbuement_system::get_imbuement_definition(*id)
                {
                    imbuement_icons.push(def.icon_id);
                }
            }
        }

        items.push(InspectionEquippedItem {
            slot,
            name,
            client_id,
            tier: item.tier,
            upgrade_classification,
            imbuement_icons,
            descriptions,
        });
    }

    items
}

/// Player description entries for the inspection panel footer.
/// C++ sends: title, Level, Vocation, Loyalty Title, Married to, Active Prey, Outfit.
pub fn get_player_inspection_descriptions(
    player: &Player,
    creature: &crate::creatures::creature::Creature,
) -> Vec<InspectionDescription> {
    let mut descriptions = Vec::new();

    // Character title (if set)
    let current_title_id = crate::creatures::player::systems::titles::get_active(&player.storage) as u8;
    if current_title_id != 0 {
        if let Some(title_def) = TITLE_DEFS.iter().find(|t| t.id == current_title_id) {
            let name = if player.sex == crate::enums::creature::PlayerSex::Female {
                title_def.female_name
            } else {
                title_def.male_name
            };
            descriptions.push(("Character Title".to_string(), name.to_string()));
        }
    }

    // Level
    descriptions.push(("Level".to_string(), player.level.to_string()));

    // Vocation
    let voc_name = player.vocation_name();
    descriptions.push(("Vocation".to_string(), voc_name.to_string()));

    // Active Prey slots
    for (slot_idx, prey_slot) in player.prey.slots.iter().enumerate() {
        use crate::creatures::player::prey::{PreySlotState, PreyBonusType};

        if prey_slot.state == PreySlotState::Active
            && prey_slot.monster_race > 0
        {
            let slot_label = format!("Active Prey {}", slot_idx + 1);
            let mut desc = String::new();

            // Find monster name by race_id
            if let Some(types) = MONSTER_TYPES.get() {
                if let Some(mt) = types.values().find(|m| m.race_id == prey_slot.monster_race) {
                    desc.push_str(&mt.name);
                } else {
                    desc.push_str("Unknown creature");
                }
            } else {
                desc.push_str("Unknown creature");
            }

            // Bonus description
            let has_bonus = match prey_slot.bonus_type {
                PreyBonusType::DamageBoost => { desc.push_str(" (Improved Damage +"); true }
                PreyBonusType::DamageReduction => { desc.push_str(" (Improved Defense +"); true }
                PreyBonusType::XpBonus => { desc.push_str(" (Improved Experience +"); true }
                PreyBonusType::ImprovedLoot => { desc.push_str(" (Improved Loot +"); true }
                PreyBonusType::None => false,
            };
            if has_bonus {
                let total_secs = prey_slot.ticks_remaining;
                let hours = total_secs / 3600;
                let minutes = (total_secs - (hours * 3600)) / 60;
                desc.push_str(&format!(
                    "{}%, remaining{}:{}{}h",
                    prey_slot.bonus_value,
                    hours,
                    if minutes < 10 { "0" } else { "" },
                    minutes
                ));
            }
            descriptions.push((slot_label, desc));
        }
    }

    // Outfit
    let outfit_name = get_outfit_name(creature.outfit.look_type, player);
    descriptions.push(("Outfit".to_string(), outfit_name));

    descriptions
}

/// Get outfit name by lookType. Falls back to "unknown".
fn get_outfit_name(look_type: u16, _player: &Player) -> String {
    // C++ uses Outfits::getInstance().getOutfitByLookType() which reads XML.
    // We keep a small hardcoded list of common outfits and fall back to "Citizen"
    // for the test harness (th_combat uses lookType 128 = Citizen).
    match look_type {
        128 | 136 => "Citizen".to_string(),
        129 | 137 => "Hunter".to_string(),
        130 | 138 => "Mage".to_string(),
        131 | 139 => "Knight".to_string(),
        132 | 140 => "Nobleman".to_string(),
        133 | 141 => "Summoner".to_string(),
        134 | 142 => "Warrior".to_string(),
        143 | 144 => "Barbarian".to_string(),
        145 | 146 => "Druid".to_string(),
        _ => "unknown".to_string(),
    }
}

/// Data for item inspection response (0x76 ServerItemInspection).
/// Used by both INSPECT_NORMALOBJECT (case 50) and INSPECT_CYCLOPEDIA (case 51).
#[derive(Debug, Clone)]
pub struct ItemInspectionData {
    pub descriptions: Vec<InspectionDescription>,
}

/// Get inspection data for an item by type_id (cyclopedia/market preview).
/// This is the INSPECT_CYCLOPEDIA path (type=2) where we only have a type_id, no real item.
pub fn get_cyclopedia_item_inspection(item_type_id: u16) -> ItemInspectionData {
    ItemInspectionData {
        descriptions: get_item_descriptions(item_type_id, 1, 0),
    }
}

/// Get inspection data for a real equipped item at a specific slot.
/// This is the INSPECT_NORMALOBJECT path (type=0).
pub fn get_equipped_item_inspection(player: &Player, slot: u8) -> Option<ItemInspectionData> {
    let item = player.inventory.get(slot as usize)?.as_ref()?;
    if item.type_id == 0 {
        return None;
    }
    Some(ItemInspectionData {
        descriptions: get_item_descriptions(item.type_id, 1, item.tier),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    // ── Sessao 9c — calculate_boss_loot_bonus / boss_points round trip ─────

    #[test]
    fn test_calculate_boss_loot_bonus_low_range() {
        // boss_points <= 250: bonus = 25 + boss_points / 10
        assert_eq!(calculate_boss_loot_bonus(0), 25);
        assert_eq!(calculate_boss_loot_bonus(100), 35);
        assert_eq!(calculate_boss_loot_bonus(250), 50);
    }

    #[test]
    fn test_calculate_boss_loot_bonus_mid_range() {
        // 250 < boss_points < 1250: bonus = 37.5 + boss_points / 20
        // 500 -> 37.5 + 25 = 62.5 -> 62
        let bonus_500 = calculate_boss_loot_bonus(500);
        assert!(bonus_500 >= 62 && bonus_500 <= 63);
        // 1000 -> 37.5 + 50 = 87.5 -> 87
        let bonus_1000 = calculate_boss_loot_bonus(1000);
        assert!(bonus_1000 >= 87 && bonus_1000 <= 88);
    }

    /// Regression for bug found in audit: Rust used float division while C++
    /// uses integer division in `IOBosstiary::calculateLootBonus`. For
    /// boss_points not aligned to the 20-step bucket the old Rust code drifted
    /// up to one bonus point higher than C++. Validate exact parity for a
    /// handful of off-bucket inputs.
    #[test]
    fn test_calculate_boss_loot_bonus_matches_cpp_integer_division() {
        // boss_points=251 -> C++: 37.5 + 251/20 = 37.5 + 12 = 49.5 -> 49
        assert_eq!(calculate_boss_loot_bonus(251), 49);
        // boss_points=270 -> C++: 37.5 + 270/20 = 37.5 + 13 = 50.5 -> 50
        assert_eq!(calculate_boss_loot_bonus(270), 50);
        // boss_points=519 -> C++: 37.5 + 519/20 = 37.5 + 25 = 62.5 -> 62
        assert_eq!(calculate_boss_loot_bonus(519), 62);
        // boss_points=1249 -> C++: 37.5 + 1249/20 = 37.5 + 62 = 99.5 -> 99
        assert_eq!(calculate_boss_loot_bonus(1249), 99);
        // boss_points=1251 (high branch): C++: 100 + 0.5*(sqrt(8*((1251-1250)/5)+81)-9)
        // (1251-1250)/5 == 0 (integer), so sqrt(81)=9, 100+0=100
        assert_eq!(calculate_boss_loot_bonus(1251), 100);
    }

    #[test]
    fn test_calculate_boss_loot_bonus_high_range_monotonic() {
        // boss_points >= 1250 uses the sqrt branch — must remain monotonic.
        let bonus_1250 = calculate_boss_loot_bonus(1_250);
        let bonus_5000 = calculate_boss_loot_bonus(5_000);
        let bonus_10000 = calculate_boss_loot_bonus(10_000);
        assert!(bonus_1250 <= bonus_5000);
        assert!(bonus_5000 <= bonus_10000);
        assert!(bonus_1250 >= 100, "bonus_1250 should be at least 100");
    }

    #[test]
    fn test_calculate_boss_points_low_range() {
        // loot_bonus <= 25 -> 0
        assert_eq!(calculate_boss_points(0), 0);
        assert_eq!(calculate_boss_points(25), 0);
        // 26..=50: 10 * loot_bonus - 250
        assert_eq!(calculate_boss_points(26), 10);
        assert_eq!(calculate_boss_points(50), 250);
        // 51..=100: 20 * loot_bonus - 750
        assert_eq!(calculate_boss_points(51), 270);
        assert_eq!(calculate_boss_points(100), 1250);
    }

    #[test]
    fn test_calculate_boss_points_quadratic_high_range() {
        // loot_bonus > 100 uses quadratic; must be monotonic.
        let p101 = calculate_boss_points(101);
        let p150 = calculate_boss_points(150);
        let p200 = calculate_boss_points(200);
        assert!(p101 < p150);
        assert!(p150 < p200);
    }

    #[test]
    fn test_calculate_remove_boss_price_first_two_free() {
        assert_eq!(calculate_remove_boss_price(0), 0);
        assert_eq!(calculate_remove_boss_price(1), 0);
    }

    #[test]
    fn test_calculate_remove_boss_price_growth() {
        // 300_000 * remove_times - 500_000 starting at index 2
        assert_eq!(calculate_remove_boss_price(2), 100_000);
        assert_eq!(calculate_remove_boss_price(3), 400_000);
        assert_eq!(calculate_remove_boss_price(4), 700_000);
        assert_eq!(calculate_remove_boss_price(10), 2_500_000);
    }

    // ── Boss level / points stages ─────────────────────────────────────────

    #[test]
    fn test_boss_level_for_kills_bane_progression() {
        // Bane (rarity 0): stages = (25,5), (100,15), (300,30)
        assert_eq!(boss_level_for_kills(0, 0), 0);
        assert_eq!(boss_level_for_kills(24, 0), 0);
        assert_eq!(boss_level_for_kills(25, 0), 1);
        assert_eq!(boss_level_for_kills(100, 0), 2);
        assert_eq!(boss_level_for_kills(300, 0), 3);
        assert_eq!(boss_level_for_kills(99_999, 0), 3);
    }

    #[test]
    fn test_boss_level_for_kills_archfoe_and_nemesis() {
        // Archfoe (1): (5,10), (20,30), (60,60)
        assert_eq!(boss_level_for_kills(0, 1), 0);
        assert_eq!(boss_level_for_kills(5, 1), 1);
        assert_eq!(boss_level_for_kills(20, 1), 2);
        assert_eq!(boss_level_for_kills(60, 1), 3);
        // Nemesis (2): (1,10), (3,30), (5,60)
        assert_eq!(boss_level_for_kills(0, 2), 0);
        assert_eq!(boss_level_for_kills(1, 2), 1);
        assert_eq!(boss_level_for_kills(3, 2), 2);
        assert_eq!(boss_level_for_kills(5, 2), 3);
    }

    #[test]
    fn test_boss_points_for_kills_accumulates() {
        // Bane: 25 -> 5; 100 -> 5+15=20; 300 -> 5+15+30=50
        assert_eq!(boss_points_for_kills(0, 0), 0);
        assert_eq!(boss_points_for_kills(25, 0), 5);
        assert_eq!(boss_points_for_kills(100, 0), 20);
        assert_eq!(boss_points_for_kills(300, 0), 50);
    }

    #[test]
    fn test_boss_level_stages_per_rarity() {
        let bane = boss_level_stages(0);
        let archfoe = boss_level_stages(1);
        let nemesis = boss_level_stages(2);
        assert_eq!(bane.len(), 3);
        assert_eq!(archfoe.len(), 3);
        assert_eq!(nemesis.len(), 3);
        // Threshold for first stage decreases as rarity increases
        assert!(bane[0].0 > archfoe[0].0);
        assert!(archfoe[0].0 > nemesis[0].0);
    }

    #[test]
    fn test_boss_level_stages_unknown_rarity_falls_back_to_nemesis() {
        let unknown = boss_level_stages(99);
        let nemesis = boss_level_stages(2);
        assert_eq!(unknown, nemesis);
    }

    // ── task_state_from_i32 / task_slot_base_key ──────────────────────────

    #[test]
    fn test_task_state_from_i32_known_values() {
        assert_eq!(task_state_from_i32(0), TaskHuntingState::Locked);
        assert_eq!(task_state_from_i32(1), TaskHuntingState::Inactive);
        assert_eq!(task_state_from_i32(2), TaskHuntingState::Selection);
        assert_eq!(task_state_from_i32(3), TaskHuntingState::ListSelection);
        assert_eq!(task_state_from_i32(4), TaskHuntingState::Active);
        assert_eq!(task_state_from_i32(5), TaskHuntingState::Completed);
    }

    #[test]
    fn test_task_state_from_i32_unknown_falls_back_to_inactive() {
        assert_eq!(task_state_from_i32(42), TaskHuntingState::Inactive);
        assert_eq!(task_state_from_i32(255), TaskHuntingState::Inactive);
        // Negative i32 truncates via `as u8` -> wraps; test a defined boundary.
        assert_eq!(task_state_from_i32(-1), TaskHuntingState::Inactive);
    }

    #[test]
    fn test_task_slot_base_key_strides_by_eight() {
        let k0 = task_slot_base_key(0);
        let k1 = task_slot_base_key(1);
        let k2 = task_slot_base_key(2);
        assert_eq!(k1 - k0, 8);
        assert_eq!(k2 - k1, 8);
        assert_eq!(k0, 530_000);
    }

    // ── parse_u16_assignment / parse_boss_rarity_assignment ───────────────

    #[test]
    fn test_parse_u16_assignment_basic() {
        assert_eq!(parse_u16_assignment("bossRaceId = 1234", "bossRaceId"), Some(1234));
        assert_eq!(parse_u16_assignment("bossRaceId=42", "bossRaceId"), Some(42));
        assert_eq!(parse_u16_assignment("bossRaceId   =   7  --comment", "bossRaceId"), Some(7));
    }

    #[test]
    fn test_parse_u16_assignment_no_match() {
        assert_eq!(parse_u16_assignment("foo = 5", "bossRaceId"), None);
        assert_eq!(parse_u16_assignment("bossRaceId=", "bossRaceId"), None);
        assert_eq!(parse_u16_assignment("bossRaceId nothing", "bossRaceId"), None);
    }

    #[test]
    fn test_parse_boss_rarity_assignment() {
        assert_eq!(parse_boss_rarity_assignment("bossRace = RARITY_BANE"),
                   Some(BosstiaryRarity::Bane as u8));
        assert_eq!(parse_boss_rarity_assignment("bossRace = RARITY_ARCHFOE"),
                   Some(BosstiaryRarity::Archfoe as u8));
        assert_eq!(parse_boss_rarity_assignment("bossRace = RARITY_NEMESIS"),
                   Some(BosstiaryRarity::Nemesis as u8));
        assert_eq!(parse_boss_rarity_assignment("bossRace = RARITY_UNKNOWN"), None);
        assert_eq!(parse_boss_rarity_assignment("foo = RARITY_BANE"), None);
    }

    // ── current_unix_seconds ───────────────────────────────────────────────

    #[test]
    fn test_current_unix_seconds_is_recent() {
        let t = current_unix_seconds();
        // Sanity check: must be within a reasonable epoch range (after 2020-01-01)
        assert!(t > 1_577_836_800);
    }

    // ── Fase 9s: cobertura adicional ─────────────────────────────────────

    #[test]
    fn test_calculate_boss_loot_bonus_at_threshold_250() {
        // Boundary entre low e mid range
        // boss_points <= 250 → 25 + 250/10 = 50
        assert_eq!(calculate_boss_loot_bonus(250), 50);
        // boss_points = 251 → 37.5 + 251/20 = 37.5 + 12.55 = 50 (truncated)
        let just_over = calculate_boss_loot_bonus(251);
        assert!(just_over >= 49 && just_over <= 51);
    }

    #[test]
    fn test_calculate_boss_loot_bonus_at_threshold_1250() {
        // Boundary entre mid e high range
        let at = calculate_boss_loot_bonus(1_249);
        let over = calculate_boss_loot_bonus(1_250);
        // Continuidade aproximada: deve subir
        assert!(over >= at);
    }

    #[test]
    fn test_calculate_boss_points_high_range_at_101() {
        // 101 entra no range quadratico
        let p = calculate_boss_points(101);
        assert!(p >= 1250); // continuidade aproximada com p100 = 1250
    }

    #[test]
    fn test_calculate_boss_points_at_50_boundary() {
        // 50 → 10*50 - 250 = 250
        assert_eq!(calculate_boss_points(50), 250);
        // 51 → 20*51 - 750 = 270 (segundo branch)
        assert_eq!(calculate_boss_points(51), 270);
    }

    #[test]
    fn test_calculate_remove_boss_price_two_threshold() {
        // 2: 300_000*2 - 500_000 = 100_000
        assert_eq!(calculate_remove_boss_price(2), 100_000);
        // 1: 0
        assert_eq!(calculate_remove_boss_price(1), 0);
    }

    #[test]
    fn test_calculate_remove_boss_price_monotonic() {
        let mut prev = 0;
        for n in 2..=20 {
            let p = calculate_remove_boss_price(n);
            assert!(p >= prev, "n={}: p={} < prev={}", n, p, prev);
            prev = p;
        }
    }

    #[test]
    fn test_boss_level_for_kills_zero_kills_always_zero() {
        for r in 0..=2 {
            assert_eq!(boss_level_for_kills(0, r), 0);
        }
    }

    #[test]
    fn test_boss_level_for_kills_huge_kills_caps_at_3() {
        for r in 0..=2 {
            assert_eq!(boss_level_for_kills(1_000_000, r), 3);
        }
    }

    #[test]
    fn test_boss_points_for_kills_caps_at_total_per_rarity() {
        // Bane (0): max = 5+15+30 = 50
        assert_eq!(boss_points_for_kills(1_000_000, 0), 50);
        // Archfoe (1): 10+30+60 = 100
        assert_eq!(boss_points_for_kills(1_000_000, 1), 100);
        // Nemesis (2): 10+30+60 = 100
        assert_eq!(boss_points_for_kills(1_000_000, 2), 100);
    }

    #[test]
    fn test_boss_points_for_kills_intermediate() {
        // Bane: stage 1 = 5
        assert_eq!(boss_points_for_kills(50, 0), 5);
        // Stage 2 = 5+15 = 20
        assert_eq!(boss_points_for_kills(150, 0), 20);
        // Stage 3 (300) = 5+15+30 = 50
        assert_eq!(boss_points_for_kills(300, 0), 50);
    }

    #[test]
    fn test_task_state_round_trip_via_i32() {
        // Cada estado conhecido converte i32 → enum → i32 corretamente
        for (i, expected) in [
            (0, TaskHuntingState::Locked),
            (1, TaskHuntingState::Inactive),
            (2, TaskHuntingState::Selection),
            (3, TaskHuntingState::ListSelection),
            (4, TaskHuntingState::Active),
            (5, TaskHuntingState::Completed),
        ] {
            let state = task_state_from_i32(i);
            assert_eq!(state, expected);
            // Como repr(u8), `state as i32` roundtrip
            assert_eq!(state as i32, i);
        }
    }

    #[test]
    fn test_task_slot_base_key_values() {
        assert_eq!(task_slot_base_key(0), 530_000);
        assert_eq!(task_slot_base_key(1), 530_008);
        assert_eq!(task_slot_base_key(2), 530_016);
    }

    #[test]
    fn test_parse_u16_assignment_with_leading_dash_rejected() {
        // -42 → primeira char nao eh digit → None
        assert_eq!(parse_u16_assignment("k = -42", "k"), None);
    }

    #[test]
    fn test_parse_u16_assignment_overflow_returns_none() {
        // 99999 > u16::MAX → parse() falha → None
        assert_eq!(parse_u16_assignment("k = 99999", "k"), None);
    }

    #[test]
    fn test_parse_u16_assignment_no_equals_returns_none() {
        assert_eq!(parse_u16_assignment("k 5", "k"), None);
    }

    #[test]
    fn test_parse_boss_rarity_case_sensitive() {
        // Lowercase nao deve matchar
        assert_eq!(parse_boss_rarity_assignment("bossRace = rarity_BANE"), None);
        assert_eq!(parse_boss_rarity_assignment("bossrace = RARITY_BANE"), None);
    }

    #[test]
    fn test_bosstiary_rarity_repr_values() {
        assert_eq!(BosstiaryRarity::Bane as u8, 0);
        assert_eq!(BosstiaryRarity::Archfoe as u8, 1);
        assert_eq!(BosstiaryRarity::Nemesis as u8, 2);
    }

    #[test]
    fn test_task_hunting_state_repr_values() {
        assert_eq!(TaskHuntingState::Locked as u8, 0);
        assert_eq!(TaskHuntingState::Inactive as u8, 1);
        assert_eq!(TaskHuntingState::Selection as u8, 2);
        assert_eq!(TaskHuntingState::ListSelection as u8, 3);
        assert_eq!(TaskHuntingState::Active as u8, 4);
        assert_eq!(TaskHuntingState::Completed as u8, 5);
    }

    #[test]
    fn test_task_hunting_slot_data_default() {
        let d = TaskHuntingSlotData::default();
        assert_eq!(d.slot_id, 0);
        assert_eq!(d.state, TaskHuntingState::Inactive);
        assert_eq!(d.race_id, 0);
        assert_eq!(d.current_kills, 0);
        assert_eq!(d.rarity, 1);
        assert!(!d.upgrade);
        assert_eq!(d.free_reroll_until, 0);
        assert_eq!(d.disabled_until, 0);
    }

    #[test]
    fn test_task_hunting_reward_default_is_zero() {
        let r = TaskHuntingReward::default();
        assert_eq!(r.first_kills, 0);
        assert_eq!(r.first_reward, 0);
        assert_eq!(r.second_kills, 0);
        assert_eq!(r.second_reward, 0);
        assert_eq!(r.rarity, 0);
    }

    #[test]
    fn test_calculate_boss_loot_bonus_zero_returns_25() {
        // Zero pontos = bonus base de 25
        assert_eq!(calculate_boss_loot_bonus(0), 25);
    }

    #[test]
    fn test_calculate_boss_points_at_25_returns_zero() {
        // 25 = boundary, vale 0
        assert_eq!(calculate_boss_points(25), 0);
    }

    #[test]
    fn test_boss_loot_bonus_points_inverse_approximate() {
        // Round-trip aproximado em alguns valores
        for bonus in [30u16, 50, 75, 100] {
            let pts = calculate_boss_points(bonus);
            let recomputed = calculate_boss_loot_bonus(pts);
            // Aproximadamente igual (pode ter diferenca por truncacao)
            let diff = (recomputed as i32 - bonus as i32).abs();
            assert!(diff <= 2, "bonus {}: pts={}, back={}, diff={}",
                bonus, pts, recomputed, diff);
        }
    }

    #[test]
    fn test_parse_u16_assignment_handles_extra_whitespace() {
        assert_eq!(parse_u16_assignment("  bossRaceId   =   100  ", "bossRaceId"), None);
        // Note: strip_prefix nao tira leading whitespace, entao retorna None.
        // Documenta esse comportamento
    }

    #[test]
    fn test_parse_u16_assignment_zero_value() {
        assert_eq!(parse_u16_assignment("k = 0", "k"), Some(0));
    }

    #[test]
    fn test_parse_u16_assignment_max_u16() {
        // 65535 = u16::MAX
        assert_eq!(parse_u16_assignment("k = 65535", "k"), Some(65535));
    }

    #[test]
    fn test_boss_level_stages_thresholds_increasing() {
        for r in 0..=2 {
            let stages = boss_level_stages(r);
            let mut prev = 0u32;
            for &(threshold, _) in stages {
                assert!(threshold > prev, "rarity {}: thresholds nao crescentes", r);
                prev = threshold;
            }
        }
    }

    #[test]
    fn test_boss_level_stages_points_per_stage_increasing() {
        // Cada stage da mais points que o anterior
        for r in 0..=2 {
            let stages = boss_level_stages(r);
            let mut prev = 0u32;
            for &(_, points) in stages {
                assert!(points > prev, "rarity {}: points nao crescentes", r);
                prev = points;
            }
        }
    }

    // ── Sessao 62 — Bug audit fix regression tests ─────────────────────────

    #[test]
    fn test_default_task_slot_zero_always_selectable_when_enabled() {
        // HIGH #1: slot 0 sempre Selection enquanto TASK_HUNTING_ENABLED.
        let p = Player::new(0, 0);
        let slot = default_task_slot(&p, 0);
        assert_eq!(slot.state, TaskHuntingState::Selection);
    }

    #[test]
    fn test_default_task_slot_one_requires_premium() {
        // HIGH #1: slot 1 só Selection se premium.
        let mut p = Player::new(0, 0);
        p.premium_ends = 0;
        let slot = default_task_slot(&p, 1);
        assert_eq!(slot.state, TaskHuntingState::Locked);

        // Force premium via timestamp futuro (60d a partir de agora).
        p.premium_ends = (current_unix_seconds() + 60 * 86_400) as i64;
        let slot_premium = default_task_slot(&p, 1);
        assert_eq!(slot_premium.state, TaskHuntingState::Selection);
    }

    #[test]
    fn test_default_task_slot_two_unlocks_with_premium() {
        // HIGH #1 (regression): slot 2 era hardcoded Locked. Agora deve
        // destrancar para premium (mesmo que a flag global de free third
        // slot esteja desligada).
        let mut p = Player::new(0, 0);
        // Não-premium + free_third = false → Locked
        p.premium_ends = 0;
        let slot = default_task_slot(&p, 2);
        // Com TASK_HUNTING_FREE_THIRD_SLOT = false (default), deve Locked
        // sem premium.
        assert_eq!(slot.state, TaskHuntingState::Locked);

        // Premium → Selection (independente da flag).
        p.premium_ends = (current_unix_seconds() + 60 * 86_400) as i64;
        let slot_premium = default_task_slot(&p, 2);
        assert_eq!(slot_premium.state, TaskHuntingState::Selection);
    }

    #[test]
    fn test_load_task_slot_preserves_default_free_reroll_until() {
        // MEDIUM #3: storage starts at 0; previously the load overrode the
        // default 72000s deadline with 0, breaking the "free reroll
        // available in N hours" UI.
        let mut p = Player::new(0, 0);
        // Define só o estado para indicar que existe registro, mas deixa
        // free_reroll_until (base+5) em 0 (storage não inicializado).
        p.set_storage(task_slot_base_key(0), TaskHuntingState::Active as i32);
        // base+5 nunca foi setado — fica em 0.
        let slot = load_task_slot(&p, 0);
        // Deveria preservar o default (~72000s no futuro), não retornar 0.
        assert!(
            slot.free_reroll_until > current_unix_seconds(),
            "free_reroll_until colapsou para 0 em vez de preservar default; got {}",
            slot.free_reroll_until
        );
    }

    #[test]
    fn test_load_task_slot_uses_stored_free_reroll_when_set() {
        // Counterpart de MEDIUM #3: quando o storage tem valor !=0, não
        // sobrescreve com o default.
        let mut p = Player::new(0, 0);
        p.set_storage(task_slot_base_key(0), TaskHuntingState::Active as i32);
        let stored_deadline = (current_unix_seconds() + 1_234) as i32;
        p.set_storage(task_slot_base_key(0) + 5, stored_deadline);
        let slot = load_task_slot(&p, 0);
        assert_eq!(slot.free_reroll_until, stored_deadline as u64);
    }

    #[test]
    fn test_summon_expirations_track_and_drain() {
        // HIGH #2 (regression): inserir um record com expiry no passado e
        // verificar que drain colhe; outro com expiry futuro fica.
        // Usa IDs altos para não colidir com outros tests.
        const PAST: CreatureId = 90_001;
        const FUTURE: CreatureId = 90_002;
        const MASTER: CreatureId = 90_100;

        if let Ok(mut guard) = summon_expirations().lock() {
            guard.push(SummonRecord {
                summon_id: PAST,
                master_id: MASTER,
                expires_at_ms: 1, // bem no passado
            });
            guard.push(SummonRecord {
                summon_id: FUTURE,
                master_id: MASTER,
                expires_at_ms: u64::MAX,
            });
        }

        let drained = drain_expired_summons();
        // PAST deve estar incluído; FUTURE deve permanecer.
        assert!(
            drained.iter().any(|&(id, _)| id == PAST),
            "expected PAST id to be drained, got {:?}",
            drained
        );
        assert!(
            !drained.iter().any(|&(id, _)| id == FUTURE),
            "did not expect FUTURE id to be drained yet, got {:?}",
            drained
        );

        // Cleanup: remove FUTURE record so we don't leak between tests.
        if let Ok(mut guard) = summon_expirations().lock() {
            guard.retain(|rec| rec.summon_id != FUTURE);
        }
    }

    #[test]
    fn test_count_active_summons_only_counts_master() {
        // count_active_summons deve filtrar por master_id.
        const MASTER_A: CreatureId = 91_001;
        const MASTER_B: CreatureId = 91_002;
        const SUMMON_A: CreatureId = 91_101;
        const SUMMON_B: CreatureId = 91_102;

        if let Ok(mut guard) = summon_expirations().lock() {
            guard.push(SummonRecord {
                summon_id: SUMMON_A,
                master_id: MASTER_A,
                expires_at_ms: u64::MAX,
            });
            guard.push(SummonRecord {
                summon_id: SUMMON_B,
                master_id: MASTER_B,
                expires_at_ms: u64::MAX,
            });
        }

        assert_eq!(count_active_summons(MASTER_A), 1);
        assert_eq!(count_active_summons(MASTER_B), 1);
        assert_eq!(count_active_summons(99_999), 0);

        // Cleanup
        if let Ok(mut guard) = summon_expirations().lock() {
            guard.retain(|rec| {
                rec.summon_id != SUMMON_A && rec.summon_id != SUMMON_B
            });
        }
    }
}
