//! Game constants.
//!
//! Maps to C++ `src/utils/const.hpp`, `src/server/server_definitions.hpp`,
//! and `src/game/game.hpp`.

use std::time::Duration;

// ── Network ──────────────────────────────────────────────────────────────────

pub const NETWORKMESSAGE_MAXSIZE: usize = 65_500;
pub const NETWORKMESSAGE_PLAYERNAME_MAXLENGTH: usize = 30;
pub const INPUTMESSAGE_MAXSIZE: usize = 4_096;

pub const HEADER_LENGTH: usize = 2;
pub const CHECKSUM_LENGTH: usize = 4;
pub const XTEA_MULTIPLE: usize = 8;
pub const MAX_BODY_LENGTH: usize =
    NETWORKMESSAGE_MAXSIZE - HEADER_LENGTH - CHECKSUM_LENGTH - XTEA_MULTIPLE;
pub const MAX_PROTOCOL_BODY_LENGTH: usize = MAX_BODY_LENGTH - 10;
pub const INITIAL_BUFFER_POSITION: usize = 7; // header + checksum + padding byte

pub const CONNECTION_WRITE_TIMEOUT: Duration = Duration::from_secs(30);
pub const CONNECTION_READ_TIMEOUT: Duration = Duration::from_secs(30);

// ── Server ───────────────────────────────────────────────────────────────────

/// Server tick interval in milliseconds (50ms = 20 ticks/second).
pub const SERVER_BEAT: u16 = 50; // 0x32

pub const CLIENT_VERSION: u32 = 1524;
pub const SERVER_RELEASE_VERSION: &str = "3.2.0";

pub const AUTHENTICATOR_DIGITS: u32 = 6;
pub const AUTHENTICATOR_PERIOD: u32 = 30;

// ── Event Intervals ──────────────────────────────────────────────────────────

/// Light update interval (10 seconds).
pub const EVENT_LIGHTINTERVAL_MS: u32 = 10_000;

/// Item decay check interval (250ms).
pub const EVENT_DECAYINTERVAL: u32 = 250;

/// Number of decay buckets.
pub const EVENT_DECAY_BUCKETS: u32 = 4;

/// Lua garbage collection interval (10 minutes).
pub const EVENT_LUA_GARBAGE_COLLECTION: u32 = 600_000;

/// Creature think interval (1 second).
pub const EVENT_CREATURE_THINK_INTERVAL: u32 = 1_000;

/// Creature check interval (100ms).
pub const EVENT_CHECK_CREATURE_INTERVAL: u32 = 100;

/// Number of creatures to process per check.
pub const EVENT_CREATURECOUNT: u32 = 10;

/// Forgeable monster check interval (5 minutes).
pub const EVENT_FORGEABLEMONSTERCHECKINTERVAL: u32 = 300_000;

/// Player online DB update interval (10 minutes).
pub const UPDATE_PLAYERS_ONLINE_DB: u32 = 600_000;

/// Dispatcher task expiration (2 seconds).
pub const DISPATCHER_TASK_EXPIRATION: u16 = 2_000;

/// Minimum scheduler tick interval (50ms).
pub const SCHEDULER_MINTICKS: u16 = 50;

/// Minimum raid tick interval (1 second).
pub const RAID_MINTICKS: u32 = 1_000;

/// Check raids interval (60 seconds).
pub const CHECK_RAIDS_INTERVAL: u32 = 60;

/// Default delay for network operations (1 second).
pub const DEFAULT_DELAY_MS: u32 = 1_000;

// ── Light / Day-Night Cycle ──────────────────────────────────────────────────

/// 1 real hour = 1 Tibian day.
pub const DAY_LENGTH_SECONDS: u32 = 3_600;

/// Tibian day length in light units.
pub const LIGHT_DAY_LENGTH: u32 = 1_440;

/// Brightness during day.
pub const LIGHT_LEVEL_DAY: u32 = 250;

/// Brightness during night.
pub const LIGHT_LEVEL_NIGHT: u32 = 40;

/// Tibian hour when sunset starts.
pub const SUNSET: u32 = 1_050;

/// Tibian hour when sunrise occurs.
pub const SUNRISE: u32 = 360;

// ── Map ──────────────────────────────────────────────────────────────────────

pub const MAP_MAX_CLIENT_VIEW_PORT_X: i32 = 8;
pub const MAP_MAX_CLIENT_VIEW_PORT_Y: i32 = 6;
pub const MAP_MAX_VIEW_PORT_X: i32 = MAP_MAX_CLIENT_VIEW_PORT_X + 3;
pub const MAP_MAX_VIEW_PORT_Y: i32 = MAP_MAX_CLIENT_VIEW_PORT_Y + 5;

pub const MAP_MAX_LAYERS: i8 = 16;
pub const MAP_INIT_SURFACE_LAYER: i8 = 7; // MAP_MAX_LAYERS / 2 - 1
pub const MAP_LAYER_VIEW_LIMIT: i8 = 2;

pub const SECTOR_SIZE: i32 = 16;
pub const SECTOR_MASK: i32 = SECTOR_SIZE - 1;

// ── Pathfinding ──────────────────────────────────────────────────────────────

pub const MAX_NODES: i32 = 512;
pub const MAP_NORMALWALKCOST: i32 = 10;
pub const MAP_PREFERDIAGONALWALKCOST: i32 = 14;
pub const MAP_DIAGONALWALKCOST: i32 = 25;

// ── Creature Speed ───────────────────────────────────────────────────────────

pub const SPEED_A: f64 = 857.36;
pub const SPEED_B: f64 = 261.29;
pub const SPEED_C: f64 = -4795.01;

pub const PLAYER_MAX_SPEED: u16 = u16::MAX;
pub const PLAYER_MAX_STAFF_SPEED: u16 = 1500;
pub const PLAYER_MIN_SPEED: u16 = 10;
pub const PLAYER_SOUND_HEALTH_CHANGE: u8 = 10;

pub const WALK_TARGET_NEARBY_EXTRA_COST: u8 = 2;
pub const WALK_FLOOR_CHANGE_EXTRA_COST: u8 = 2;
pub const WALK_DIAGONAL_EXTRA_COST: u8 = 3;

// ── Spawn ────────────────────────────────────────────────────────────────────

pub const NONBLOCKABLE_SPAWN_MONSTER_INTERVAL: u32 = 1_400;
pub const NONBLOCKABLE_SPAWN_NPC_INTERVAL: u32 = 1_400;
pub const MAXIMUM_TRIES_PER_MONSTER: u32 = 10;

// ── Items & Loot ─────────────────────────────────────────────────────────────

pub const MAX_LOOTCHANCE: u32 = 100_000;
pub const MAX_STATICWALK: u32 = 100;
pub const IMBUEMENT_MAX_TIER: u8 = 3;
pub const SCALING_BASE: f64 = 10.0;
pub const IMMOVABLE_ACTION_ID: i32 = 100;
pub const INDEX_WHEREEVER: i32 = -1;

/// Maximum number of items a single container can hold.
///
/// Mirrors the C++ Canary default (`MAX_CONTAINER` config key, default 32 in
/// the protocol when the server reports a generic container). The
/// `Container::max_size` field per-instance can be smaller (e.g. backpack
/// with 20 slots) but never larger than this hard ceiling.
pub const MAX_CONTAINER_SIZE: usize = 32;

/// Maximum number of nested container levels the server is willing to scan
/// (loot drop, depot search, etc). Matches `MAX_CONTAINER_DEPTH` used by the
/// OTBM parser and the C++ `MAX_CONTAINER_DEPTH` config default.
pub const MAX_CONTAINER_DEPTH: usize = 16;

// ── Party & Depot ────────────────────────────────────────────────────────────

/// Maximum players in a single party (excluding leader).
///
/// C++ Canary uses no compile-time const; this matches the long-standing
/// gameplay rule and aligns with party-window UI capacity.
pub const MAX_PARTY_MEMBERS: usize = 30;

/// Maximum items a single player can have stored in their depot. Used as
/// the final gating check after `maxDepotItems` (config key) is applied.
/// Mirrors `Player::getMaxDepotItems()` semantics in C++.
pub const MAX_DEPOT_ITEMS_PER_PLAYER: u32 = 20_000;

// ── Chat Channels ────────────────────────────────────────────────────────────

pub const CHANNEL_GUILD: i32 = 0x00;
pub const CHANNEL_PARTY: i32 = 0x01;
pub const CHANNEL_PRIVATE: i32 = 0xFFFF;

// ── Storage Values ───────────────────────────────────────────────────────────

pub const STORAGEVALUE_EMOTE: i32 = 30_008;
pub const STORAGEVALUE_PODIUM: i32 = 30_020;
pub const STORAGEVALUE_BESTIARYKILLCOUNT: i32 = 61_305_000;
pub const STORAGEVALUE_HAZARDCOUNT: i32 = 112_550;
pub const STORAGEVALUE_GIFT_OF_LIFE_COOLDOWN_WOD: i32 = 43_200;

pub const PSTRG_RESERVED_RANGE_START: i32 = 10_000_000;
pub const PSTRG_RESERVED_RANGE_SIZE: i32 = 10_000_000;
pub const PSTRG_OUTFITS_RANGE_START: i32 = 10_001_000;
pub const PSTRG_OUTFITS_RANGE_SIZE: i32 = 500;
pub const PSTRG_MOUNTS_RANGE_START: i32 = 10_002_001;
pub const PSTRG_MOUNTS_RANGE_SIZE: i32 = 10;
pub const PSTRG_MOUNTS_CURRENTMOUNT: i32 = 10_002_011;
pub const PSTRG_FAMILIARS_RANGE_START: i32 = 10_003_000;
pub const PSTRG_FAMILIARS_RANGE_SIZE: i32 = 500;

// ── Bounty & Weekly Tasks ────────────────────────────────────────────────────

pub const BOUNTY_MAX_CREATURES: u8 = 3;
pub const BOUNTY_MAX_LIST_SLOTS: u8 = 5;
pub const BOUNTY_MAX_REROLL_TASKS: u8 = 10;

pub const WEEKLY_KILL_TASKS_NORMAL: u8 = 5;
pub const WEEKLY_KILL_TASKS_EXPANSION: u8 = 8;
pub const WEEKLY_DELIVERY_TASKS_NORMAL: u8 = 6;
pub const WEEKLY_DELIVERY_TASKS_EXPANSION: u8 = 9;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn network_constants_match_cpp() {
        assert_eq!(NETWORKMESSAGE_MAXSIZE, 65_500);
        assert_eq!(NETWORKMESSAGE_PLAYERNAME_MAXLENGTH, 30);
        assert_eq!(INPUTMESSAGE_MAXSIZE, 4_096);
        assert_eq!(HEADER_LENGTH, 2);
        assert_eq!(CHECKSUM_LENGTH, 4);
        assert_eq!(XTEA_MULTIPLE, 8);
        assert_eq!(INITIAL_BUFFER_POSITION, 7);
    }

    #[test]
    fn max_body_length_derivation() {
        // MAX_BODY_LENGTH = NETWORKMESSAGE_MAXSIZE - HEADER - CHECKSUM - XTEA_MULTIPLE
        let expected = NETWORKMESSAGE_MAXSIZE - HEADER_LENGTH - CHECKSUM_LENGTH - XTEA_MULTIPLE;
        assert_eq!(MAX_BODY_LENGTH, expected);
        assert_eq!(MAX_PROTOCOL_BODY_LENGTH, expected - 10);
    }

    #[test]
    fn server_beat_is_50ms() {
        assert_eq!(SERVER_BEAT, 50);
    }

    #[test]
    fn client_version_is_1524() {
        assert_eq!(CLIENT_VERSION, 1524);
    }

    #[test]
    fn event_intervals_match_cpp_documentation() {
        assert_eq!(EVENT_LIGHTINTERVAL_MS, 10_000);
        assert_eq!(EVENT_DECAYINTERVAL, 250);
        assert_eq!(EVENT_DECAY_BUCKETS, 4);
        assert_eq!(EVENT_LUA_GARBAGE_COLLECTION, 600_000);
        assert_eq!(EVENT_CREATURE_THINK_INTERVAL, 1_000);
        assert_eq!(EVENT_CHECK_CREATURE_INTERVAL, 100);
        assert_eq!(EVENT_FORGEABLEMONSTERCHECKINTERVAL, 300_000);
        assert_eq!(UPDATE_PLAYERS_ONLINE_DB, 600_000);
    }

    #[test]
    fn light_constants_match_cpp() {
        assert_eq!(DAY_LENGTH_SECONDS, 3_600);
        assert_eq!(LIGHT_DAY_LENGTH, 1_440);
        assert_eq!(LIGHT_LEVEL_DAY, 250);
        assert_eq!(LIGHT_LEVEL_NIGHT, 40);
        assert_eq!(SUNSET, 1_050);
        assert_eq!(SUNRISE, 360);
        assert!(SUNSET > SUNRISE);
    }

    #[test]
    fn map_constants_match_cpp() {
        assert_eq!(MAP_MAX_CLIENT_VIEW_PORT_X, 8);
        assert_eq!(MAP_MAX_CLIENT_VIEW_PORT_Y, 6);
        assert_eq!(MAP_MAX_VIEW_PORT_X, 11);
        assert_eq!(MAP_MAX_VIEW_PORT_Y, 11);
        assert_eq!(MAP_MAX_LAYERS, 16);
        assert_eq!(MAP_INIT_SURFACE_LAYER, 7);
        assert_eq!(MAP_LAYER_VIEW_LIMIT, 2);
        assert_eq!(SECTOR_SIZE, 16);
        assert_eq!(SECTOR_MASK, 15);
    }

    #[test]
    fn pathfinding_costs_match_cpp() {
        assert_eq!(MAX_NODES, 512);
        assert_eq!(MAP_NORMALWALKCOST, 10);
        assert_eq!(MAP_PREFERDIAGONALWALKCOST, 14);
        assert_eq!(MAP_DIAGONALWALKCOST, 25);
    }

    #[test]
    fn speed_formula_constants_match_cpp() {
        assert_eq!(SPEED_A, 857.36);
        assert_eq!(SPEED_B, 261.29);
        assert_eq!(SPEED_C, -4795.01);
        assert_eq!(PLAYER_MAX_SPEED, u16::MAX);
        assert_eq!(PLAYER_MAX_STAFF_SPEED, 1500);
        assert_eq!(PLAYER_MIN_SPEED, 10);
    }

    #[test]
    fn channel_ids_match_cpp() {
        assert_eq!(CHANNEL_GUILD, 0x00);
        assert_eq!(CHANNEL_PARTY, 0x01);
        assert_eq!(CHANNEL_PRIVATE, 0xFFFF);
    }

    #[test]
    fn storage_value_ranges() {
        assert_eq!(STORAGEVALUE_EMOTE, 30_008);
        assert_eq!(STORAGEVALUE_PODIUM, 30_020);
        assert_eq!(STORAGEVALUE_BESTIARYKILLCOUNT, 61_305_000);
        assert_eq!(PSTRG_RESERVED_RANGE_START, 10_000_000);
        assert_eq!(PSTRG_RESERVED_RANGE_SIZE, 10_000_000);
        // Outfit start dentro do reserved range
        assert!(PSTRG_OUTFITS_RANGE_START >= PSTRG_RESERVED_RANGE_START);
        assert!(
            PSTRG_OUTFITS_RANGE_START + PSTRG_OUTFITS_RANGE_SIZE
                <= PSTRG_RESERVED_RANGE_START + PSTRG_RESERVED_RANGE_SIZE
        );
    }

    #[test]
    fn imbuement_max_tier_is_3() {
        assert_eq!(IMBUEMENT_MAX_TIER, 3);
    }

    #[test]
    fn max_container_size_is_32() {
        assert_eq!(MAX_CONTAINER_SIZE, 32);
        // A backpack-like container must fit in u8 slot index space (client
        // uses 1 byte for slot indices in container packets).
        assert!(MAX_CONTAINER_SIZE <= u8::MAX as usize);
    }

    #[test]
    fn max_container_size_is_used_by_items_module() {
        // Sanity-check that the constant flows into the Container struct.
        // Creating a container with a `max_size` larger than the global
        // ceiling clamps to MAX_CONTAINER_SIZE.
        use crate::items::container::Container;
        let c = Container::new(100, (MAX_CONTAINER_SIZE as u16) + 50);
        assert_eq!(c.max_size as usize, MAX_CONTAINER_SIZE);
    }

    #[test]
    fn max_container_depth_is_16() {
        assert_eq!(MAX_CONTAINER_DEPTH, 16);
    }

    #[test]
    fn max_party_members_is_30() {
        assert_eq!(MAX_PARTY_MEMBERS, 30);
    }

    #[test]
    fn max_depot_items_per_player_is_20k() {
        assert_eq!(MAX_DEPOT_ITEMS_PER_PLAYER, 20_000);
    }

    #[test]
    fn max_lootchance_is_100k() {
        assert_eq!(MAX_LOOTCHANCE, 100_000);
    }

    #[test]
    fn connection_timeouts_are_30s() {
        assert_eq!(CONNECTION_WRITE_TIMEOUT.as_secs(), 30);
        assert_eq!(CONNECTION_READ_TIMEOUT.as_secs(), 30);
    }

    #[test]
    fn weekly_task_constants_have_expansion_gte_normal() {
        assert!(WEEKLY_KILL_TASKS_EXPANSION >= WEEKLY_KILL_TASKS_NORMAL);
        assert!(WEEKLY_DELIVERY_TASKS_EXPANSION >= WEEKLY_DELIVERY_TASKS_NORMAL);
        assert_eq!(WEEKLY_KILL_TASKS_NORMAL, 5);
        assert_eq!(WEEKLY_KILL_TASKS_EXPANSION, 8);
        assert_eq!(WEEKLY_DELIVERY_TASKS_NORMAL, 6);
        assert_eq!(WEEKLY_DELIVERY_TASKS_EXPANSION, 9);
    }

    #[test]
    fn bounty_constants() {
        assert_eq!(BOUNTY_MAX_CREATURES, 3);
        assert_eq!(BOUNTY_MAX_LIST_SLOTS, 5);
        assert_eq!(BOUNTY_MAX_REROLL_TASKS, 10);
    }

    #[test]
    fn dispatcher_and_scheduler() {
        assert_eq!(DISPATCHER_TASK_EXPIRATION, 2_000);
        assert_eq!(SCHEDULER_MINTICKS, 50);
    }
}
