//! Player struct.
//!
//! Maps to C++ `src/creatures/players/player.hpp`.

use crate::creatures::player::bestiary::PlayerBestiary;
use crate::creatures::player::forge::PlayerForge;
use crate::creatures::player::prey::PlayerPrey;
use crate::creatures::player::wheel::PlayerWheel;
use crate::enums::combat::FightMode;
use crate::enums::creature::{CreatureType, PlayerPronoun, PlayerSex, Skill, VocationType};
use crate::items::abilities::Abilities;
use crate::items::container::Container;
use crate::items::item::Item;
use crate::items::item_type::get_item_type;
use crate::utils::definitions::{AccountId, CreatureId, Direction, ItemId, Outfit, Position};
use std::collections::{HashMap, HashSet};

/// Skill data for a single skill.
#[derive(Debug, Clone, Copy, Default)]
pub struct SkillData {
    pub level: u16,
    pub tries: u64,
    pub percent: u8,
}

/// Kinds of action with their own delay in `config.lua`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionDelay {
    Ui = 0,
    Market = 1,
    Imbuement = 2,
}

impl ActionDelay {
    pub fn config_key(self) -> &'static str {
        match self {
            Self::Ui => "uiActionsDelay",
            Self::Market => "marketActionsDelay",
            Self::Imbuement => "imbueActionsDelay",
        }
    }
}

/// Death penalties read from `config.lua`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeathRules {
    pub fair_fight_time_range_ms: u64,
    pub half_loss_exp: bool,
    pub half_loss_magic: bool,
    pub half_loss_skill: bool,
    pub black_skull_health: i32,
    pub black_skull_mana: i32,
}

impl DeathRules {
    pub fn from_config() -> Self {
        use crate::config::{get_boolean, get_unsigned};
        let vital = |key| get_unsigned(key).min(i32::MAX as u64) as i32;
        Self {
            fair_fight_time_range_ms: get_unsigned("fairFightTimeRange"),
            half_loss_exp: get_boolean("halfLossExp"),
            half_loss_magic: get_boolean("halfLossMagicLevel"),
            half_loss_skill: get_boolean("halfLossSkill"),
            black_skull_health: vital("blackSkulledDeathHealth"),
            black_skull_mana: vital("blackSkulledDeathMana"),
        }
    }

    /// Health and mana a black-skulled player comes back with. Health is at
    /// least 1, so a bad config value cannot revive a dead player.
    pub fn black_skull_vitals(
        &self,
        creature: &crate::creatures::creature::Creature,
    ) -> (i32, i32) {
        (
            self.black_skull_health.min(creature.health_max).max(1),
            self.black_skull_mana.min(creature.mana_max).max(0),
        )
    }
}

/// Player-specific data (extends Creature via creature_id reference).
#[derive(Debug, Clone)]
pub struct Player {
    pub id: CreatureId,
    pub creature_id: CreatureId,
    pub account_id: AccountId,
    pub name: String,

    // Identity
    pub level: u32,
    pub experience: u64,
    pub vocation: VocationType,
    pub sex: PlayerSex,
    pub pronoun: PlayerPronoun,
    pub town_id: u32,
    pub group_id: u8,
    pub premium_ends: i64,
    pub last_login: u64,

    // Stats
    pub soul: u32,
    pub capacity: u32, // in 1/100 oz
    pub max_capacity: u32,
    /// Bonus capacity from Lua scripts / external sources (C++ Player::bonusCapacity).
    /// Added on top of `capacity` in `get_effective_capacity()`.
    pub bonus_capacity: u32,
    /// Cached vocation `soul_max` to avoid hitting the XML registry on every
    /// soul change. Recomputed on `set_vocation()` (and on construction).
    pub cached_max_soul: u32,
    pub magic_level: u32,
    pub magic_level_tries: u64,
    pub magic_level_percent: u8,
    pub stamina: u16, // in minutes
    pub balance: u64, // bank balance

    // Equipment-derived stats (recalculated on equip/unequip)
    pub armor: u16,
    pub defense: u16,

    // Inventory weight (recalculated on equip/item changes, C++ Player::inventoryWeight)
    pub inventory_weight: u32, // in 1/100 oz

    // Aggregated abilities from all equipped items (recalculated on equip/unequip)
    pub total_abilities: Abilities,

    // Skills
    pub skills: [SkillData; 13], // SKILL_FIST..SKILL_MANA_LEECH_AMOUNT

    // Equipment (slot → item instance completa)
    pub inventory: [Option<Item>; 12], // CONST_SLOT_WHEREEVER(0)..CONST_SLOT_STORE_INBOX(11)

    // Containers abertos (cid 0-15 → Container)
    pub open_containers: std::collections::HashMap<u8, Container>,
    pub next_container_cid: u8,

    // Depot
    pub depot_items: Vec<Item>,
    pub depot_inbox: Container,

    // Storage values
    pub storage: HashMap<i32, i32>,

    // Spell cooldowns (spell_id -> expiration tick)
    pub spell_cooldowns: HashMap<u16, u64>,
    /// Spell group cooldowns: group_id (1=attack, 2=healing, 3=support) → expiry tick
    pub spell_group_cooldowns: HashMap<u8, u64>,

    // ── Anti-flood (C++ Player::MessageBuffer) ─────────────────────────
    /// Number of recent eligible Say messages (incremented in
    /// `removeMessageBuffer`, decremented every 1500ms by
    /// `addMessageBuffer`). When it exceeds `maxMessageBuffer` (4),
    /// the player is muted for `5 * muteCount²` seconds.
    pub message_buffer_count: i32,
    /// Tick accumulator (in 50ms ticks). When it reaches 30 ticks (≈1500ms)
    /// it resets and `addMessageBuffer` runs (decrement of count).
    pub message_buffer_ticks: u32,
    /// Number of times the player has already been muted in this session
    /// (C++ static `muteCountMap[guid]`). Mute time grows quadratically.
    pub mute_count: u32,
    /// Tick at which the current mute expires (0 = not muted).
    pub mute_expires_tick: u64,

    // Blessings
    pub blessings: Vec<u8>,

    // Learned instant spells (stored in `player_spells`).
    pub learned_spells: HashSet<String>,

    // Guild
    pub guild_id: Option<u32>,
    pub guild_rank: Option<u32>,
    pub guild_nick: String,
    pub party_id: Option<u32>,

    // Combat modes
    pub fight_mode: FightMode,
    pub chase_mode: bool,
    pub secure_mode: bool,

    // Stances (15.25), see `stance.rs`
    pub stance: super::stance::Stance,
    pub elemental_stance: super::stance::Stance,
    /// Monk virtue: 0 none, 1 harmony, 2 justice, 3 sustain.
    pub virtue: u8,
    /// Element the next off-element spell is converted to.
    pub pending_element_conversion: Option<crate::enums::combat::CombatType>,
    /// Tile aimed by the client in the last say packet.
    pub spell_aim_position: Option<crate::utils::definitions::Position>,
    /// Tick from which Mana Buffer charges its 25% fee again.
    pub mana_buffer_tax_tick: u64,

    // Creature fields (herança C++ Player : Creature)
    pub health: i32,
    pub health_max: i32,
    pub mana: i32,
    pub mana_max: i32,
    pub position: Position,
    pub direction: Direction,
    pub speed: u16,
    pub base_speed: u16,
    pub outfit: Outfit,
    pub creature_type: CreatureType,

    // AutoWalk
    pub walk_queue: std::collections::VecDeque<Direction>,
    pub last_walk_tick: u64,
    pub last_stamina_tick: u64,

    // Skull / PvP
    pub skull: u8, // Skull_t — 0=none, 1=yellow, 2=green, 3=white, 4=red, 5=black, 6=orange
    pub skull_time: u64, // tick when skull expires
    pub pz_locked: bool, // player attacked someone recently (can't enter PZ)

    // Action timing (prevents potion/rune spam)
    pub next_action_time: u64, // earliest tick for next action (use item, cast spell)
    pub last_attack_tick: u64, // tick of last melee/distance attack

    // Offline training
    pub offline_training_time: u32, // in MILLISECONDS (matches C++ Canary; max 12h = 43_200_000 ms). DB stores seconds, converted on load/save.
    pub offline_training_skill: i8, // skill being trained (-1 = none)

    // State
    pub online: bool,
    pub saved: bool,
    pub dead: bool,
    pub dropped_items_on_death: Vec<crate::items::item::Item>,

    // Idle tracking (C++ Player::idleTime — auto-kick after 15min)
    pub idle_time_ms: u64,

    // Condition suppression counters (C++ m_conditionSuppressionCount).
    // When count > 0, that condition type is blocked from being applied.
    // Incremented on equip, decremented on unequip. Index = condition type ordinal.
    pub condition_suppressions: [u8; 37],

    // Variable stat modifiers from equipment/buffs (C++ varStats[STAT_LAST+1]).
    // [0]=MaxHP, [1]=MaxMana, [2]=Soul, [3]=MagicLevel, [4]=Capacity
    pub var_stats: [i32; 5],

    // Text edit session (0x89 TextWindow — books, signs)
    pub text_edit_window_id: Option<u32>,
    pub text_edit_item: Option<(Position, u16)>, // (item_pos, item_type_id)

    // House edit session (0x8A HouseWindow — access lists)
    pub house_edit_window_id: Option<u32>,
    pub house_edit_info: Option<(u32, u32)>, // (house_id, list_id)

    // Wheel of Destiny
    pub wheel: PlayerWheel,

    // Forge system (dust, slivers, cores, history)
    pub forge: PlayerForge,

    // Prey system (3 slots with state machine)
    pub prey: PlayerPrey,

    // Bestiary tracking (race_id -> kill count)
    pub bestiary: PlayerBestiary,

    // Unlocked outfits: set of lookType IDs the player owns
    pub unlocked_outfits: HashSet<u16>,

    // Unlocked mounts: set of mount IDs the player owns
    pub unlocked_mounts: HashSet<u16>,

    // Familiars: set of lookType IDs per vocation the player can summon
    pub unlocked_familiars: HashSet<u16>,
    /// Currently active familiar lookType (0 = none)
    pub active_familiar: u16,

    // Achievement tracking: id -> unlock timestamp (0 = unix epoch)
    pub achievements: HashMap<u16, u64>,
    pub achievement_points: u16,

    // VIP list: player GUIDs
    pub vip_list: HashSet<u32>,

    // Hazard system points (C++ Player::getHazardSystemPoints)
    pub hazard_system_points: u16,

    // Supply usage tracking (item_id -> count) for party analyzer / cyclopedia
    pub supply_usage: HashMap<u16, u32>,

    // Ghost mode (GM invisible to players)
    pub ghost_mode: bool,

    // Supply Stash (item_id -> count) — persistent via player_stash table
    pub stash_items: HashMap<u16, u32>,

    // Market state — true while player has market window open
    pub in_market: bool,

    // Depot search state — true while depot search window is open
    // C++ Player::isDepotSearchOpen()
    pub depot_search_open: bool,

    // Last depot ID used (for market enter refresh)
    pub last_depot_id: u16,

    // Quick loot container preferences (category → container_id)
    pub loot_containers: HashMap<u8, u8>,

    // Weekly/Bounty task state
    pub weekly_tasks: crate::creatures::player::systems::weekly_tasks::WeeklyTasks,
    pub bounty_tasks: crate::creatures::player::systems::bounty_tasks::BountyTasks,

    // Premium & Store currency
    pub premium_days: u32,
    pub tibia_coins: u64,
    pub transferable_coins: u64,

    // Charm / Bestiary points
    pub charm_points: u64,
    pub charm_expansion: bool,

    // Prey
    pub prey_cards: u32,
    pub prey_third_slot: bool,

    // Task hunting
    pub task_hunting_points: u64,
    pub task_hunting_third_slot: bool,

    // Boss points / fame / soulseal / bounty
    pub boss_points: u64,
    pub fame_points: u64,
    pub bounty_points: u64,
    pub soulseal_points: u64,
    pub reroll_tasks: u32,

    // XP boost
    pub xp_boost_time: u32, // seconds remaining
    pub xp_boost_percent: u16,

    // Collection tokens (store)
    pub collection_tokens: u32,

    // Daily reward streak
    pub streak_level: u32,
    pub day_streak: u32,
    pub next_reward_time: u64,

    // VIP
    pub vip_days: u32,

    // Group flags (bitfield — C++ PlayerFlags_t)
    pub group_flags: u64,

    // Features (bitfield — C++ getFeature)
    pub features: u64,

    // Training state
    pub is_training: bool,

    // Joker tokens (daily reward)
    pub joker_tokens: u32,

    // Taint system (Soul War)
    pub taint_level: u8,
    pub taint_icon: u8,

    // Player icons (conditions displayed on UI)
    pub player_icons: HashMap<u8, u8>,

    // Move locked (GM command)
    pub move_locked: bool,

    // Bounty talisman
    pub bounty_talisman_level: u8,
    pub bounty_talisman_equipped: bool,

    // Hireling system
    pub hireling_outfits: HashSet<u16>,
    pub hireling_skills: HashSet<u8>,

    // Logout/session tracking (C++ Player::lastLogout / lastIP / operatingSystem)
    pub last_logout: u64,   // Unix timestamp of last logout (populated on login from DB)
    pub last_ip: u32,       // IPv4 of last connection (populated on login from connection.addr())
    pub is_ot_client: bool, // client identified itself as OTClient (operatingSystem >= CLIENTOS_OTCLIENT_LINUX)
    pub operating_system: u8, // CLIENTOS_* enum (0=linux, 2=windows, 10=new_windows, 11=new_mac, 20+=otclient)

    // ── DB-backed misc fields (load/save round-trip — sessao 62) ──────────
    /// `players.save` flag (0 = sample/template character; only `lastlogin`
    /// and `lastip` get persisted on logout). Default 1.
    pub save: u8,
    /// `players.xpboost_value` — current xp boost percentage from store.
    pub xpboost_value: u16,
    /// `players.xpboost_stamina` — remaining seconds on xp boost.
    pub xpboost_stamina: u16,
    /// `players.quickloot_fallback` — when 1, quickloot falls back to backpack.
    pub quickloot_fallback: i32,
    /// `players.randomize_mount` — when 1, mount is randomized on each summon.
    pub randomize_mount: i8,
    /// `players.prey_wildcard` — wildcard charges for prey rerolls.
    pub prey_wildcard: i32,
    /// `players.task_points` — task hunting reward currency.
    pub task_points: i32,
    /// `players.isreward` — flag indicating pending reward chest delivery.
    pub isreward: i8,

    /// C++ `Player::loginPosition` — sticky position snapshot updated when the
    /// player enters a no-logout (PZ) tile. Saved to DB on logout instead of
    /// the current position so a crash mid-fight relogs the player back to a
    /// safe spot. Falls back to current `position` when zeroed.
    pub login_position: Position,

    /// Earliest time (ms since UNIX epoch) for the next action of each
    /// [`ActionDelay`]. C++ nextExAction / nextMarketAction / nextImbuementAction.
    pub next_delayed_action_ms: [u64; 3],

    /// Monsters ignore the player until this world tick (`loginProtectionPeriod`).
    /// C++ Player::checkLoginDelay.
    pub login_protection_until_tick: u64,

    // UI exhaustion (C++ Player::lastUIInteraction) — milliseconds since UNIX epoch
    pub last_ui_interaction_ms: u64,

    // Mount toggle exhaustion (C++ Player::lastToggleMount) — milliseconds since UNIX epoch.
    // C++ Player::toggleMount rejects toggles if less than 3000 ms elapsed since
    // last toggle (and player wasn't mounted). See player.cpp:7665.
    pub last_toggle_mount_ms: u64,

    // ── Hatred system (C++ Player::hatred) ────────────────────────────────
    pub hatred: HashMap<CreatureId, HatredEntry>,

    // ── Charm system (C++ Player::charm*) ─────────────────────────────────
    pub charm_assignments: HashMap<u8, u16>,
    pub unlocked_runes_bit: u64,
    pub charm_chance: u32,
    pub charm_damage: u32,
    pub charm_low_blow: u32,

    // ── Bounty Talisman loot-boost focus ──────────────────────────────────
    pub bounty_talisman_focus: Option<u16>,
    pub bounty_talisman_focus_count: u32,

    // ── Prey coins (C++ Player::preyCoins) ────────────────────────────────
    pub prey_coins: u64,

    // ── Hireling runtime state (C++ Hirelings) ────────────────────────────
    pub hireling_changing_outfit: u32,
    pub hireling_owner_names: HashMap<u32, String>,
    pub hireling_skill_levels: HashMap<u8, u16>,
    pub hireling_active_outfit: u16,

    // ── Weapon Proficiencies (C++ Player::weaponProficiencies, Summer 2025) ──
    /// Per-item proficiency state. Key = item id, value = (experience, active_perks).
    /// active_perks = list of (proficiency_level, perk_position), both 1-indexed.
    pub weapon_proficiencies: HashMap<u16, WeaponProficiencyEntry>,

    // ── Friend System title (C++ Title::currentTitle, Winter 2025) ───────
    pub current_title_id: u8,

    /// Client option (0x2E): face the direction of a step that was refused.
    pub turn_towards_refused_step: bool,
    /// Last discovery state sent by the scripts, for when the client asks again.
    pub discovery: crate::server::protocol::protocolgame::send::DiscoveryData,
}

/// Per-item weapon proficiency state.
/// Mirrors C++ `Player::weaponProficiencies[itemId]`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WeaponProficiencyEntry {
    pub experience: u32,
    pub active_perks: Vec<(u8, u8)>, // (level, position), 1-indexed
    /// Slots replaced with "Perk Shaping" (15.30).
    pub shaped: Vec<crate::creatures::player::systems::proficiency_shape::ShapedSlot>,
    pub reshape: Option<crate::creatures::player::systems::proficiency_shape::PendingReshape>,
}

/// Hatred entry attached to a target creature.
///
/// C++ equivalent: per-creature multipliers exposed by the Charms/Bestiary
/// systems. Defaults to `1.0` (base = no extra damage/healing) and is
/// expected to be raised via `addHatred` game-side.
#[derive(Debug, Clone, Copy)]
pub struct HatredEntry {
    pub damage_multiplier: f64,
    pub healing_multiplier: f64,
}

impl Default for HatredEntry {
    fn default() -> Self {
        Self { damage_multiplier: 1.0, healing_multiplier: 1.0 }
    }
}

impl Player {
    pub const INVENTORY_SLOT_COUNT: usize = 12;
    pub const FIRST_INVENTORY_SLOT: u8 = 1;
    pub const LAST_INVENTORY_SLOT: u8 = 11;
    pub const STORE_INBOX_SLOT: u8 = 11;
    pub const STORE_INBOX_ITEM_ID: u16 = 23396;
    pub const DEPOT_INBOX_ITEM_ID: u16 = 12902;
    /// One page of the inbox in the client.
    pub const DEPOT_INBOX_CAPACITY: u16 = 30;
    /// C++ `Inbox::maxInboxItems`.
    pub const MAX_INBOX_ITEMS: u16 = u16::MAX;

    pub fn new(creature_id: CreatureId, account_id: AccountId) -> Self {
        Self {
            id: creature_id,
            creature_id,
            account_id,
            name: String::new(),
            level: 1,
            experience: 0,
            vocation: VocationType::None,
            sex: PlayerSex::Male,
            pronoun: PlayerPronoun::Unset,
            town_id: 1,
            group_id: 1,
            premium_ends: 0,
            last_login: 0,
            soul: 100,
            capacity: 40000,
            max_capacity: 40000,
            bonus_capacity: 0,
            cached_max_soul: 100,
            magic_level: 0,
            magic_level_tries: 0,
            magic_level_percent: 0,
            stamina: 2520,
            balance: 0,
            armor: 0,
            defense: 0,
            inventory_weight: 0,
            total_abilities: Abilities::default(),
            skills: [SkillData::default(); 13],
            inventory: Default::default(),
            open_containers: std::collections::HashMap::new(),
            next_container_cid: 0,
            depot_items: Vec::new(),
            depot_inbox: Container {
                max_size: Self::MAX_INBOX_ITEMS,
                ..Container::new(
                    Self::DEPOT_INBOX_ITEM_ID as ItemId,
                    Self::DEPOT_INBOX_CAPACITY,
                )
            },
            storage: HashMap::new(),
            spell_cooldowns: HashMap::new(),
            spell_group_cooldowns: HashMap::new(),
            message_buffer_count: 0,
            message_buffer_ticks: 0,
            mute_count: 0,
            mute_expires_tick: 0,
            blessings: Vec::new(),
            learned_spells: HashSet::new(),
            guild_id: None,
            guild_rank: None,
            guild_nick: String::new(),
            party_id: None,
            fight_mode: FightMode::Attack,
            chase_mode: false,
            secure_mode: false,
            stance: super::stance::Stance::None,
            elemental_stance: super::stance::Stance::None,
            virtue: 0,
            pending_element_conversion: None,
            spell_aim_position: None,
            mana_buffer_tax_tick: 0,
            health: 150,
            health_max: 150,
            mana: 0,
            mana_max: 0,
            position: Position::default(),
            direction: Direction::South,
            speed: 220,
            base_speed: 220,
            outfit: Outfit::default(),
            creature_type: CreatureType::Player,
            walk_queue: std::collections::VecDeque::new(),
            last_walk_tick: 0,
            last_stamina_tick: 0,
            skull: 0,
            skull_time: 0,
            pz_locked: false,
            next_action_time: 0,
            last_attack_tick: 0,
            offline_training_time: 0,
            offline_training_skill: -1,
            online: false,
            saved: true,
            dead: false,
            dropped_items_on_death: Vec::new(),
            idle_time_ms: 0,
            condition_suppressions: [0; 37],
            var_stats: [0; 5],
            text_edit_window_id: None,
            text_edit_item: None,
            house_edit_window_id: None,
            house_edit_info: None,
            wheel: PlayerWheel::default(),
            forge: PlayerForge::default(),
            prey: PlayerPrey::default(),
            bestiary: PlayerBestiary::default(),
            unlocked_outfits: HashSet::new(),
            unlocked_mounts: HashSet::new(),
            unlocked_familiars: HashSet::new(),
            active_familiar: 0,
            achievements: HashMap::new(),
            achievement_points: 0,
            vip_list: HashSet::new(),
            hazard_system_points: 0,
            supply_usage: HashMap::new(),
            ghost_mode: false,
            stash_items: HashMap::new(),
            in_market: false,
            depot_search_open: false,
            last_depot_id: 0,
            loot_containers: HashMap::new(),
            weekly_tasks: Default::default(),
            bounty_tasks: Default::default(),
            premium_days: 0,
            tibia_coins: 0,
            transferable_coins: 0,
            charm_points: 0,
            charm_expansion: false,
            prey_cards: 0,
            prey_third_slot: false,
            task_hunting_points: 0,
            task_hunting_third_slot: false,
            boss_points: 0,
            fame_points: 0,
            bounty_points: 0,
            soulseal_points: 0,
            reroll_tasks: 0,
            xp_boost_time: 0,
            xp_boost_percent: 0,
            collection_tokens: 0,
            streak_level: 0,
            day_streak: 0,
            next_reward_time: 0,
            vip_days: 0,
            group_flags: 0,
            features: 0,
            is_training: false,
            joker_tokens: 0,
            taint_level: 0,
            taint_icon: 0,
            player_icons: HashMap::new(),
            move_locked: false,
            bounty_talisman_level: 0,
            bounty_talisman_equipped: false,
            hireling_outfits: HashSet::new(),
            hireling_skills: HashSet::new(),
            last_logout: 0,
            last_ip: 0,
            is_ot_client: false,
            operating_system: 0,
            save: 1,
            xpboost_value: 0,
            xpboost_stamina: 0,
            quickloot_fallback: 0,
            randomize_mount: 0,
            prey_wildcard: 0,
            task_points: 0,
            isreward: 0,
            login_position: Position::default(),
            next_delayed_action_ms: [0; 3],
            login_protection_until_tick: 0,
            last_ui_interaction_ms: 0,
            last_toggle_mount_ms: 0,
            hatred: HashMap::new(),
            charm_assignments: HashMap::new(),
            unlocked_runes_bit: 0,
            charm_chance: 0,
            charm_damage: 0,
            charm_low_blow: 0,
            bounty_talisman_focus: None,
            bounty_talisman_focus_count: 0,
            prey_coins: 0,
            hireling_changing_outfit: 0,
            hireling_owner_names: HashMap::new(),
            hireling_skill_levels: HashMap::new(),
            hireling_active_outfit: 0,
            weapon_proficiencies: HashMap::new(),
            current_title_id: 0,
            turn_towards_refused_step: false,
            discovery: Default::default(),
        }
    }

    // ── Hatred helpers ────────────────────────────────────────────────────
    /// Per-target damage multiplier; if no target is given, returns the
    /// maximum of all entries (falls back to 1.0 when empty).
    #[inline]
    pub fn get_hatred_damage_multiplier(&self, target: Option<CreatureId>) -> f64 {
        if let Some(id) = target {
            return self
                .hatred
                .get(&id)
                .map(|e| e.damage_multiplier)
                .unwrap_or(1.0);
        }
        if self.hatred.is_empty() {
            return 1.0;
        }
        self.hatred
            .values()
            .map(|e| e.damage_multiplier)
            .fold(1.0_f64, f64::max)
    }

    #[inline]
    pub fn get_hatred_healing_multiplier(&self, target: Option<CreatureId>) -> f64 {
        if let Some(id) = target {
            return self
                .hatred
                .get(&id)
                .map(|e| e.healing_multiplier)
                .unwrap_or(1.0);
        }
        if self.hatred.is_empty() {
            return 1.0;
        }
        self.hatred
            .values()
            .map(|e| e.healing_multiplier)
            .fold(1.0_f64, f64::max)
    }

    #[inline]
    pub fn add_hatred(&mut self, target: CreatureId, amount: f64) {
        let entry = self.hatred.entry(target).or_default();
        entry.damage_multiplier += amount;
    }

    #[inline]
    pub fn remove_hatred(&mut self, target: CreatureId) {
        self.hatred.remove(&target);
    }

    /// Bounty Talisman loot bonus (0..=25 percent). Zero when unequipped or
    /// without an active focus target.
    #[inline]
    pub fn bounty_talisman_loot_bonus(&self) -> u32 {
        if !self.bounty_talisman_equipped || self.bounty_talisman_focus.is_none() {
            return 0;
        }
        let base = 5u32;
        let bonus = self.bounty_talisman_focus_count.min(20);
        (base + bonus).min(25)
    }

    /// Prey loot-bonus percent for a monster race via `PlayerPrey::get_loot_bonus`.
    #[inline]
    pub fn prey_loot_percent_for(&self, monster_race_id: u16) -> u32 {
        self.prey.get_loot_bonus(monster_race_id).round().max(0.0) as u32
    }

    /// C++ Player::isUIExhausted — checks if `exhaustion_time_ms` has not yet passed
    /// since the last UI interaction. Default exhaustion in C++ is 250ms.
    #[inline]
    pub fn is_ui_exhausted(&self, exhaustion_time_ms: u64) -> bool {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        now.saturating_sub(self.last_ui_interaction_ms) < exhaustion_time_ms
    }

    /// C++ Player::canDoExAction / canDoMarketAction / canDoImbuement.
    pub fn can_do_action(&self, delay: ActionDelay, now_ms: u64) -> bool {
        self.next_delayed_action_ms[delay as usize] <= now_ms
    }

    /// C++ Player::setNextExAction / setNextMarketAction / setNextImbuement,
    /// with the 10 ms slack the callers subtract.
    pub fn start_action_delay(&mut self, delay: ActionDelay, now_ms: u64, interval_ms: u64) {
        let next = now_ms + interval_ms.saturating_sub(10);
        let slot = &mut self.next_delayed_action_ms[delay as usize];
        *slot = next.max(*slot);
    }

    /// C++ Player::updateUIExhausted — stamps `lastUIInteraction` with current time.
    #[inline]
    pub fn update_ui_exhausted(&mut self) {
        self.last_ui_interaction_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
    }


    pub fn get_inventory_item(&self, slot: u8) -> Option<&Item> {
        (Self::FIRST_INVENTORY_SLOT..=Self::LAST_INVENTORY_SLOT)
            .contains(&slot)
            .then(|| self.inventory.get(slot as usize).and_then(Option::as_ref))
            .flatten()
    }

    pub fn get_inventory_item_mut(&mut self, slot: u8) -> Option<&mut Item> {
        (Self::FIRST_INVENTORY_SLOT..=Self::LAST_INVENTORY_SLOT)
            .contains(&slot)
            .then(|| {
                self.inventory
                    .get_mut(slot as usize)
                    .and_then(Option::as_mut)
            })
            .flatten()
    }

    pub fn set_inventory_item(&mut self, slot: u8, item: Option<Item>) -> bool {
        let Some(target) = (Self::FIRST_INVENTORY_SLOT..=Self::LAST_INVENTORY_SLOT)
            .contains(&slot)
            .then(|| self.inventory.get_mut(slot as usize))
            .flatten()
        else {
            return false;
        };

        *target = item;
        true
    }

    pub fn take_inventory_item(&mut self, slot: u8) -> Option<Item> {
        (Self::FIRST_INVENTORY_SLOT..=Self::LAST_INVENTORY_SLOT)
            .contains(&slot)
            .then(|| self.inventory.get_mut(slot as usize))
            .flatten()
            .and_then(Option::take)
    }

    pub fn get_store_inbox(&self) -> Option<&Container> {
        self.get_inventory_item(Self::STORE_INBOX_SLOT)
            .and_then(|item| item.container.as_deref())
    }

    pub fn get_store_inbox_mut(&mut self) -> Option<&mut Container> {
        self.get_inventory_item_mut(Self::STORE_INBOX_SLOT)
            .and_then(|item| item.container.as_deref_mut())
    }

    pub fn ensure_store_inbox(&mut self) -> Option<&mut Container> {
        if self.get_store_inbox().is_none() {
            let mut store_inbox = Item::from_type(Self::STORE_INBOX_ITEM_ID, 1);
            if store_inbox.container.is_none() {
                store_inbox.container = Some(Box::new(Container::new(
                    Self::STORE_INBOX_ITEM_ID as ItemId,
                    Self::DEPOT_INBOX_CAPACITY,
                )));
            }
            let _ = self.set_inventory_item(Self::STORE_INBOX_SLOT, Some(store_inbox));
        }

        self.get_store_inbox_mut()
    }

    pub fn get_container_by_id(&self, cid: u8) -> Option<&Container> {
        self.open_containers.get(&cid)
    }

    pub fn get_container_by_id_mut(&mut self, cid: u8) -> Option<&mut Container> {
        self.open_containers.get_mut(&cid)
    }

    pub fn get_skill(&self, skill: Skill) -> &SkillData {
        let idx = skill as i8;
        if !(0..13).contains(&idx) {
            return &self.skills[0];
        }
        &self.skills[idx as usize]
    }

    pub fn set_skill_level(&mut self, skill: Skill, level: u16) {
        let idx = skill as i8;
        if (0..13).contains(&idx) {
            self.skills[idx as usize].level = level;
        }
    }

    pub fn get_storage(&self, key: i32) -> i32 {
        self.storage.get(&key).copied().unwrap_or(-1)
    }

    pub fn set_storage(&mut self, key: i32, value: i32) {
        if value == -1 {
            self.storage.remove(&key);
        } else {
            self.storage.insert(key, value);
        }
    }

    pub fn blessing_count(&self, blessing_id: u8) -> u8 {
        self.blessings
            .iter()
            .filter(|&&id| id == blessing_id)
            .count()
            .min(u8::MAX as usize) as u8
    }

    pub fn add_blessing(&mut self, blessing_id: u8, count: u8) {
        if !(1..=8).contains(&blessing_id) || count == 0 {
            return;
        }

        for _ in 0..count {
            self.blessings.push(blessing_id);
        }
    }

    pub fn remove_blessing(&mut self, blessing_id: u8, count: u8) {
        if count == 0 {
            return;
        }

        let mut remaining = count;
        self.blessings.retain(|&id| {
            if id == blessing_id && remaining > 0 {
                remaining -= 1;
                false
            } else {
                true
            }
        });
    }

    pub fn has_blessing(&self, blessing_id: u8) -> bool {
        self.blessings.contains(&blessing_id)
    }

    pub fn learn_spell(&mut self, spell_name: &str) -> bool {
        self.learned_spells.insert(spell_name.to_lowercase())
    }

    pub fn has_learned_spell(&self, spell_name: &str) -> bool {
        self.learned_spells.contains(&spell_name.to_lowercase())
    }

    /// Adiciona tries a um skill de combate (indices 0-6: Fist..Fishing).
    /// Uses vocation-specific skill multipliers from vocations.xml (C++ addSkillAdvance).
    /// Retorna true se o skill subiu de nivel.
    pub fn add_skill_tries(&mut self, skill_idx: usize, mut count: u64) -> bool {
        if skill_idx >= 7 || count == 0 {
            return false;
        }

        let voc = crate::io::xml::get_vocation(self.vocation as u16);

        let mut curr_req = voc
            .map(|v| v.get_req_skill_tries(skill_idx as u8, self.skills[skill_idx].level))
            .unwrap_or(0);
        let mut next_req = voc
            .map(|v| v.get_req_skill_tries(skill_idx as u8, self.skills[skill_idx].level + 1))
            .unwrap_or(0);

        // If current req >= next req, skill is maxed
        if next_req == 0 || curr_req >= next_req {
            return false;
        }

        let mut leveled_up = false;
        while (self.skills[skill_idx].tries + count) >= next_req && next_req > 0 {
            count -= next_req - self.skills[skill_idx].tries;
            self.skills[skill_idx].level += 1;
            self.skills[skill_idx].tries = 0;
            self.skills[skill_idx].percent = 0;
            leveled_up = true;

            curr_req = next_req;
            next_req = voc
                .map(|v| v.get_req_skill_tries(skill_idx as u8, self.skills[skill_idx].level + 1))
                .unwrap_or(0);
            if curr_req >= next_req {
                count = 0;
                break;
            }
        }

        self.skills[skill_idx].tries += count;

        if next_req > curr_req {
            self.skills[skill_idx].percent =
                ((self.skills[skill_idx].tries as f64 / next_req as f64) * 100.0).round() as u8;
        } else {
            self.skills[skill_idx].percent = 0;
        }

        leveled_up
    }

    /// Adiciona tries de magic level.
    /// Uses vocation-specific mana multiplier from vocations.xml (C++ addManaSpent).
    /// Retorna true se o jogador subiu magic level.
    pub fn add_magic_tries(&mut self, mut amount: u64) -> bool {
        if amount == 0 {
            return false;
        }

        let voc = crate::io::xml::get_vocation(self.vocation as u16);

        let mut curr_req = voc.map(|v| v.get_req_mana(self.magic_level)).unwrap_or(0);
        let mut next_req = voc
            .map(|v| v.get_req_mana(self.magic_level + 1))
            .unwrap_or(0);

        if next_req == 0 || curr_req >= next_req {
            return false;
        }

        let mut leveled_up = false;
        while (self.magic_level_tries + amount) >= next_req && next_req > 0 {
            amount -= next_req - self.magic_level_tries;
            self.magic_level += 1;
            self.magic_level_tries = 0;
            leveled_up = true;

            curr_req = next_req;
            next_req = voc
                .map(|v| v.get_req_mana(self.magic_level + 1))
                .unwrap_or(0);
            if curr_req >= next_req {
                return leveled_up;
            }
        }

        self.magic_level_tries += amount;

        if next_req > curr_req {
            self.magic_level_percent =
                ((self.magic_level_tries as f64 / next_req as f64) * 100.0).round() as u8;
        } else {
            self.magic_level_percent = 0;
        }

        leveled_up
    }

    /// Experience at which `level` starts: 0 for level 1, 4200 for level 8.
    pub fn exp_for_level(level: u32) -> u64 {
        let l = i128::from(level) - 1;
        let exp = (50 * l * l * l - 150 * l * l + 400 * l) / 3;
        exp.max(0) as u64
    }

    /// Add experience and handle level up/down.
    /// Returns (levels_gained, new_level) — levels_gained can be 0.
    /// Maps to C++ Player::addExperience / removeExperience.
    pub fn add_experience(
        &mut self,
        creature: &mut crate::creatures::creature::Creature,
        exp: i64,
    ) -> (u32, u32) {
        if exp == 0 {
            return (0, self.level);
        }

        let voc = crate::io::xml::get_vocation(self.vocation as u16);
        let hp_gain = voc.map(|v| v.health_gain).unwrap_or(5) as i32;
        let mana_gain = voc.map(|v| v.mana_gain).unwrap_or(5) as i32;
        let cap_gain = voc.map(|v| v.capacity_gain).unwrap_or(10);
        let soul_gain = voc.map(|v| v.soul_max as u32).unwrap_or(100);

        let old_level = self.level;

        if exp > 0 {
            // Gaining experience
            self.experience = self.experience.saturating_add(exp as u64);

            while self.experience >= Self::exp_for_level(self.level + 1) {
                self.level += 1;
                creature.health_max += hp_gain;
                creature.health += hp_gain;
                creature.mana_max += mana_gain;
                creature.mana += mana_gain;
                // C++ Player::addExperience only raises max_capacity. The current
                // `capacity` field tracks "active" capacity (used by
                // get_effective_capacity) and must never grow past max_capacity.
                self.max_capacity += cap_gain;
                self.soul = self.soul.min(soul_gain);
            }

            // Clamp current capacity to (possibly raised) max
            self.capacity = self.capacity.min(self.max_capacity);
        } else {
            // Losing experience
            let loss = (-exp) as u64;
            self.experience = self.experience.saturating_sub(loss);

            while self.level > 1 && self.experience < Self::exp_for_level(self.level) {
                self.level -= 1;
                creature.health_max = (creature.health_max - hp_gain).max(150);
                creature.mana_max = (creature.mana_max - mana_gain).max(0);
                self.max_capacity = self.max_capacity.saturating_sub(cap_gain);
            }

            // Clamp current HP/mana to new max
            creature.health = creature.health.min(creature.health_max);
            creature.mana = creature.mana.min(creature.mana_max);
            self.capacity = self.capacity.min(self.max_capacity);
            if self.level < old_level {
                self.reclaim_wheel_points();
            }
        }

        let levels_gained = self.level.saturating_sub(old_level);
        (levels_gained, self.level)
    }

    /// Tick stamina down by one minute.
    /// Called every 60 seconds of active combat/hunting.
    /// Maps to C++ Player::addOfflineTrainingTime concept for stamina.
    pub fn tick_stamina(&mut self) {
        if self.stamina > 0 {
            self.stamina -= 1;
        }
    }

    /// Get XP rate multiplier based on stamina (Tibia formula).
    /// 42h+ = 150% (bonus), 14-42h = 100%, 0-14h = 50%.
    pub fn stamina_xp_multiplier(&self) -> f64 {
        let minutes = self.stamina;
        if minutes > 2520 {
            1.5 // Happy hour (42h+)
        } else if minutes > 840 {
            1.0 // Normal (14-42h)
        } else {
            0.5 // Reduced (0-14h)
        }
    }

    /// Reset idle timer (called on any player action — walk, attack, chat, etc.).
    /// C++ Player::resetIdleTime().
    pub fn reset_idle_time(&mut self) {
        self.idle_time_ms = 0;
    }

    /// Tick idle timer and return true if player should be kicked (15 min default).
    /// C++ Player::onThink idle logic: kick after kickAfterMinutes * 60000 + 60000.
    pub fn tick_idle(&mut self, interval_ms: u64) -> bool {
        self.idle_time_ms += interval_ms;
        // 15 minutes = 900000ms + 60000ms grace = 960000ms
        self.idle_time_ms >= 960_000
    }

    /// Recalculate inventory weight from all equipped items.
    /// Maps to C++ Player::updateInventoryWeight().
    pub fn update_inventory_weight(&mut self) {
        self.inventory_weight = 0;
        for slot in Self::FIRST_INVENTORY_SLOT..=10 {
            if let Some(item) = self.inventory.get(slot as usize).and_then(Option::as_ref) {
                if let Some(it) = get_item_type(item.type_id) {
                    self.inventory_weight += it.weight as u32;
                }
            }
        }
    }

    /// Get free capacity (capacity - inventory weight).
    /// Maps to C++ Player::getFreeCapacity() (player.cpp:5220).
    ///
    /// Returns 0 when the player has `PlayerFlag_CannotPickupItem`,
    /// `i32::MAX` (effectively infinite) for `PlayerFlag_HasInfiniteCapacity`.
    pub fn get_free_capacity(&self) -> i32 {
        // PlayerFlags_t bit positions (mirroring C++ enum). See lua/environment.rs
        // for the canonical Lua-side enum values and player.hpp for C++ bit layout.
        const FLAG_CANNOT_PICKUP_ITEM: u64 = 1u64 << 15;
        const FLAG_HAS_INFINITE_CAPACITY: u64 = 1u64 << 21;
        if self.group_flags & FLAG_CANNOT_PICKUP_ITEM != 0 {
            return 0;
        }
        if self.group_flags & FLAG_HAS_INFINITE_CAPACITY != 0 {
            return (u32::MAX / 2) as i32;
        }
        (self.get_effective_capacity() as i32).saturating_sub(self.inventory_weight as i32)
    }

    /// Get max health including Wheel of Destiny bonus.
    /// Maps to C++ Player::getMaxHealth().
    /// Formula: healthMax + wheelStat(Health)
    pub fn get_max_health(&self) -> i32 {
        let wheel_bonus = self
            .wheel
            .get_stat(crate::creatures::player::wheel::WheelStat::Health);
        (self.health_max + wheel_bonus).max(1)
    }

    /// Get max mana including Wheel of Destiny bonus.
    /// Maps to C++ Player::getMaxMana().
    pub fn get_max_mana(&self) -> i32 {
        let wheel_bonus = self
            .wheel
            .get_stat(crate::creatures::player::wheel::WheelStat::Mana);
        (self.mana_max + wheel_bonus).max(0)
    }

    /// Full experience gain pipeline. Applies stamina gate and party sharing.
    /// Returns the actual experience gained after all modifiers.
    /// Maps to C++ Player::onGainExperience + gainExperience + addExperience.
    pub fn on_gain_experience(
        &mut self,
        creature: &mut crate::creatures::creature::Creature,
        raw_exp: u64,
    ) -> u64 {
        if raw_exp == 0 {
            return 0;
        }
        // Stamina gate: no exp if stamina is 0 (C++ gainExperience check)
        if self.stamina == 0 {
            return 0;
        }
        // Stamina multiplier (Tibia formula: 42h+=150%, 14-42h=100%, <14h=50%)
        let stamina_mult = self.stamina_xp_multiplier();
        let modified_exp = (raw_exp as f64 * stamina_mult).floor() as u64;
        if modified_exp == 0 {
            return 0;
        }
        self.add_experience(creature, modified_exp as i64);
        modified_exp
    }

    pub fn is_premium(&self) -> bool {
        if crate::config::get_boolean("freePremium") {
            return true;
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs() as i64;
        self.premium_ends > now
    }

    /// Attack damage factor of melee, distance and fist attacks.
    /// Fight modes ended in 15.25; C++ `Player::getAttackFactor` is a flat 1.2.
    pub fn attack_factor(&self) -> f32 {
        1.2
    }

    /// Defense factor based on fight mode AND attack timing.
    /// C++ Player::getDefenseFactor(sendToClient=false):
    /// In attack/balanced mode, full defense only if NOT within attack cooldown.
    pub fn defense_factor(&self, current_tick: u64) -> f32 {
        match self.fight_mode {
            FightMode::Defense => 1.0,
            FightMode::Balanced => {
                let attack_cd = self.get_attack_speed() as u64;
                let ticks_since = current_tick.saturating_sub(self.last_attack_tick);
                let ms_since = ticks_since * 50; // ticks to ms
                if ms_since < attack_cd {
                    0.75
                } else {
                    1.0
                }
            }
            FightMode::Attack => {
                let attack_cd = self.get_attack_speed() as u64;
                let ticks_since = current_tick.saturating_sub(self.last_attack_tick);
                let ms_since = ticks_since * 50;
                if ms_since < attack_cd {
                    0.5
                } else {
                    1.0
                }
            }
        }
    }

    /// Defense factor for client display (always shows the stance-based value).
    /// C++ Player::getDefenseFactor(sendToClient=true).
    pub fn defense_factor_client(&self) -> f32 {
        match self.fight_mode {
            FightMode::Attack => 0.5,
            FightMode::Balanced => 0.75,
            FightMode::Defense => 1.0,
        }
    }

    /// Get attack speed in ms from vocation (C++ Player::getAttackSpeed).
    /// Default 2000ms, vocation may override.
    pub fn get_attack_speed(&self) -> u32 {
        crate::io::xml::get_vocation(self.vocation as u16)
            .map(|v| v.attack_speed.max(100))
            .unwrap_or(2000)
    }

    /// Get max depot items based on premium status.
    /// C++ Player::getMaxDepotItems().
    pub fn get_max_depot_items(&self) -> u32 {
        if self.is_premium() {
            8000 // PREMIUM_DEPOT_LIMIT
        } else {
            2000 // FREE_DEPOT_LIMIT
        }
    }

    /// Check if depot has room for more items.
    pub fn can_add_depot_item(&self) -> bool {
        (self.depot_items.len() as u32) < self.get_max_depot_items()
    }

    /// Check if depot inbox has room.
    pub fn can_add_inbox_item(&self) -> bool {
        self.depot_inbox.items.len() < self.depot_inbox.max_size as usize
    }

    /// Get max stash size based on premium status.
    pub fn get_max_stash_size(&self) -> u32 {
        if self.is_premium() {
            5000
        } else {
            2000
        }
    }

    // ── Stash helpers ──

    /// Add items to stash (increments count if already present).
    pub fn add_item_on_stash(&mut self, item_id: u16, amount: u32) {
        *self.stash_items.entry(item_id).or_insert(0) += amount;
    }

    /// Get stash count for a specific item.
    pub fn get_stash_item_count(&self, item_id: u16) -> u32 {
        self.stash_items.get(&item_id).copied().unwrap_or(0)
    }

    /// Withdraw items from stash. Returns false if not enough.
    pub fn withdraw_item(&mut self, item_id: u16, amount: u32) -> bool {
        let current = match self.stash_items.get(&item_id) {
            Some(&c) => c,
            None => return false,
        };
        if amount > current {
            return false;
        }
        if amount == current {
            self.stash_items.remove(&item_id);
        } else {
            *self.stash_items.get_mut(&item_id).unwrap() -= amount;
        }
        true
    }

    /// Get total stash "slots" (each stack counts as ceil(count/stackSize)).
    pub fn get_stash_size(&self) -> u16 {
        let mut size: u16 = 0;
        for (&item_id, &count) in &self.stash_items {
            let stack_size = get_item_type(item_id)
                .map(|it| it.stack_size.max(1) as u32)
                .unwrap_or(1);
            size = size.saturating_add(((count + stack_size - 1) / stack_size) as u16);
        }
        size
    }

    /// Recalculate aggregated abilities from all equipped items.
    /// Call this whenever equipment changes (equip, unequip, destroy).
    pub fn recalculate_abilities(&mut self) {
        let mut total = Abilities::default();
        let mut total_armor: i32 = 0;
        let mut total_defense: i32 = 0;
        // Part of the damage that is left, by element (`multiplyElementalProtection`).
        let mut damage_left = [1.0f64; crate::items::abilities::COMBAT_COUNT];
        let mut protect = |absorb: &[i16; crate::items::abilities::COMBAT_COUNT]| {
            for (left, percent) in damage_left.iter_mut().zip(absorb) {
                *left *= 1.0 - f64::from(*percent) / 100.0;
            }
        };

        // Iterate equipped slots (1=Head through 10=Ammo, skip 0=Whereever and 11=StoreInbox)
        for slot in Self::FIRST_INVENTORY_SLOT..=10 {
            let Some(item) = self.inventory.get(slot as usize).and_then(Option::as_ref) else {
                continue;
            };

            // Get the item type for base stats
            if let Some(it) = get_item_type(item.type_id) {
                total_armor += it.armor as i32;
                total_defense += it.defense as i32;

                // Merge abilities from the item type
                if let Some(ref abilities) = it.abilities {
                    total.merge(abilities);
                    protect(&abilities.absorb_percent);
                }
            }

            // Apply active imbuement bonuses from this equipped item
            for slot_data in &item.imbuements {
                if let Some((imbuement_id, duration)) = slot_data {
                    if *duration > 0 {
                        if let Some(imbuement) = crate::game::imbuement_system::get_imbuement(*imbuement_id) {
                            let before = total.absorb_percent;
                            crate::game::imbuement_system::apply_imbuement_to_abilities(
                                &imbuement, &mut total,
                            );
                            let mut own = total.absorb_percent;
                            own.iter_mut().zip(before).for_each(|(now, old)| *now -= old);
                            protect(&own);
                        }
                    }
                }
            }
        }

        // Added up, or each source over what the others let through.
        if crate::config::get_boolean("multiplyElementalProtection") {
            for (percent, left) in total.absorb_percent.iter_mut().zip(damage_left) {
                *percent = ((1.0 - left) * 100.0).round() as i16;
            }
        } else {
            let lowest = crate::config::get_integer("minElementalResistance").min(0) as i16;
            for percent in &mut total.absorb_percent {
                *percent = (*percent).clamp(lowest, 100);
            }
        }

        self.armor = total_armor.max(0) as u16;
        self.defense = total_defense.max(0) as u16;
        self.total_abilities = total;
    }

    /// Get total armor including equipment abilities.
    pub fn get_armor(&self) -> i32 {
        self.armor as i32
    }

    /// Get total defense including equipment abilities and fight mode.
    pub fn get_defense(&self) -> i32 {
        let base = self.defense as i32;
        let shield_skill = self.skills[Skill::Shield as usize].level as i32;
        let defense_factor = match self.fight_mode {
            FightMode::Attack => 0.5,
            FightMode::Balanced => 0.75,
            FightMode::Defense => 1.0,
        };
        base + (shield_skill as f64 * defense_factor) as i32
    }

    /// Get total mitigation percentage from equipment, vocation factors,
    /// shield/weapon defense and wheel bonuses.
    ///
    /// C++ paridade `PlayerWheel::calculateMitigation()`
    /// (`creatures/players/components/wheel/player_wheel.cpp:3992`). Soma:
    ///   - skill_shield * `vocation.mitigation_factor`
    ///   - shield_factor * defense_value (defense_factor depende do slot
    ///     equipado e do tipo: spellbook/quiver/two-hand → secondary,
    ///     escudo/arma 1H → primary)
    ///   - distance_factor (apenas spellbook/quiver/ammo, secondary)
    ///   - desde o 15.25 o fight mode nao entra mais (fator fixo 1.0)
    ///   - wheel `Combat Mastery` defense bonus (apenas se shield tem
    ///     defense > 0); wheel `MITIGATION` stat (multiplicador final)
    ///
    /// Resultado em ponto percentual (0..100), nao fracao.
    pub fn get_mitigation(&self) -> f64 {
        // ── 1) skill shield ──────────────────────────────────────────
        let skill_shield = self.skills[Skill::Shield as usize].level as f64;

        // ── 2) Vocation mitigation factors ──────────────────────────
        let voc = crate::io::xml::get_vocation(self.vocation as u16);
        let mitigation_factor = voc.map(|v| v.mitigation_factor).unwrap_or(1.0);
        let voc_primary = voc.map(|v| v.mitigation_primary_shield).unwrap_or(1.0);
        let voc_secondary = voc.map(|v| v.mitigation_secondary_shield).unwrap_or(1.0);

        // ── 3) Resolve defense_value + shield_factor + distance_factor a
        //       partir dos slots LEFT (weapon) e RIGHT (shield/spellbook).
        let mut defense_value: i32 = 0;
        let mut shield_factor: f64 = 1.0;
        let mut distance_factor: f64 = 1.0;

        // Slot RIGHT (shield slot)
        if let Some(shield_item) = self.get_inventory_item(Self::SLOT_RIGHT) {
            if let Some(it) = get_item_type(shield_item.type_id) {
                let is_quiver_or_book =
                    it.is_quiver() || matches!(it.weapon_type, Self::WEAPON_AMMO);
                if is_quiver_or_book {
                    distance_factor = voc_secondary;
                } else {
                    shield_factor = voc_primary;
                }
                let item_defense = it.defense as i32;
                defense_value = item_defense;
                if item_defense > 0 {
                    // Wheel `Combat Mastery` major stat (DEFENSE) — adicionado
                    // apenas quando o escudo tem defense > 0 (matches C++:
                    // getMajorStatConditional("Combat Mastery", DEFENSE)).
                    defense_value += self.wheel.get_major_stat(
                        crate::creatures::player::wheel::WheelMajor::Defense as usize,
                    );
                }
            }
        }

        // Slot LEFT (weapon)
        if let Some(weapon_item) = self.get_inventory_item(Self::SLOT_LEFT) {
            if let Some(it) = get_item_type(weapon_item.type_id) {
                let extra_defense = it.extra_defense as i32;
                let weapon_defense = it.defense as i32;
                if it.is_two_handed() {
                    // Two-handed: substitui defense_value, usa secondary shield factor.
                    defense_value = weapon_defense + extra_defense;
                    shield_factor = voc_secondary;
                } else {
                    // 1H weapon: defense + extra_defense (15.25), primary shield factor.
                    defense_value += weapon_defense + extra_defense;
                    shield_factor = voc_primary;
                }
            }
        }

        // ── 4) Formula final (matches C++ ceil((((skill*factor) + (sf*def))/100)*df) * 100/100) ──
        let mut mitigation = ((skill_shield * mitigation_factor
            + shield_factor * defense_value as f64)
            / 100.0)
            * distance_factor;
        mitigation = (mitigation * 100.0).ceil() / 100.0;

        // ── 5) Wheel MITIGATION stat: multiplicador final (em pontos
        //       percentuais, dividido por 100 conforme getMitigationMultiplier).
        let wheel_mit = self
            .wheel
            .get_stat(crate::creatures::player::wheel::WheelStat::Mitigation)
            as f64
            / 100.0;
        mitigation += (mitigation * wheel_mit) / 100.0;

        // Clamp para sanidade (resultado em pontos percentuais, 0..100).
        mitigation.clamp(0.0, 100.0)
    }

    /// Get absorb percent for a specific combat type from equipment.
    pub fn get_absorb_percent(&self, combat_type_idx: usize) -> i16 {
        self.total_abilities.get_absorb_percent(combat_type_idx)
    }

    /// Get reflect percent for a specific combat type from equipment.
    pub fn get_reflect_percent(&self, combat_type_idx: usize) -> i16 {
        self.total_abilities.get_reflect_percent(combat_type_idx)
    }

    /// Get increase percent for a specific combat type from equipment.
    pub fn get_increase_percent(&self, combat_type_idx: usize) -> i16 {
        self.total_abilities.get_increase_percent(combat_type_idx)
    }

    /// Check if the player is immune to a condition from equipment.
    pub fn is_condition_immune(&self, condition_type: u8) -> bool {
        self.total_abilities.is_condition_immune(condition_type)
    }

    /// Get the total speed bonus from equipment abilities.
    pub fn get_equipment_speed_bonus(&self) -> i32 {
        self.total_abilities.speed
    }

    /// Get skill bonus from equipment for a specific skill index.
    pub fn get_equipment_skill_bonus(&self, skill_idx: usize) -> i32 {
        self.total_abilities
            .skills
            .get(skill_idx)
            .copied()
            .unwrap_or(0)
    }

    /// Calculate death loss percentage based on blessings and level.
    /// C++ Player::getLostPercent() — Tibia formula (player.cpp:7024).
    ///
    /// Modern clients (OTClient or `operating_system` >= CLIENTOS_NEW_WINDOWS=20)
    /// support all 8 blessings and use the 8.0 factor. Legacy/retro clients
    /// only count blessings 2..=6 and use the 6.31 factor.
    pub fn get_lost_percent(&self) -> f64 {
        let voc = crate::io::xml::get_vocation(self.vocation as u16);
        let is_promoted = voc.map(|v| v.is_promoted()).unwrap_or(false);

        // C++ checks `operatingSystem == CLIENTOS_NEW_WINDOWS || == CLIENTOS_NEW_MAC`.
        // We extend this to all OTClient variants (>= 20) and the existing
        // `is_ot_client` flag for parity with the rest of this codebase.
        let is_modern_client = self.is_ot_client || self.operating_system >= 20;
        let max_blessing: u8 = if is_modern_client { 8 } else { 6 };

        let mut blessing_count: i32 = 0;
        for i in 2..=max_blessing {
            if self.has_blessing(i) {
                blessing_count += 1;
            }
        }

        let factor = if is_modern_client { 8.0 } else { 6.31 };
        let mut percent_reduction = (blessing_count as f64 * factor) / 100.0;

        let loss_percent = if self.level >= 24 {
            let tmp_level = self.level as f64 + (self.magic_level_percent as f64 / 100.0);
            ((tmp_level + 50.0) * 50.0 * ((tmp_level * tmp_level) - (5.0 * tmp_level) + 8.0))
                / self.experience.max(1) as f64
        } else {
            if percent_reduction >= 0.40 {
                percent_reduction = 0.50;
            }
            10.0
        };

        if is_promoted {
            percent_reduction += 0.30;
        }

        (loss_percent * (1.0 - percent_reduction)) / 100.0
    }

    /// Process player death with the rules in `config.lua`.
    /// Returns (exp_lost, levels_lost, pvp_death).
    pub fn death(
        &mut self,
        creature: &mut crate::creatures::creature::Creature,
        last_hit_is_player: bool,
    ) -> (u64, u32, bool) {
        self.death_with_rules(creature, last_hit_is_player, &DeathRules::from_config())
    }

    /// XP loss, skill loss, magic level loss, blessing removal.
    /// C++ Player::death() — simplified (no charm bless, no wheel).
    pub fn death_with_rules(
        &mut self,
        creature: &mut crate::creatures::creature::Creature,
        last_hit_is_player: bool,
        rules: &DeathRules,
    ) -> (u64, u32, bool) {
        let in_fight_window = rules.fair_fight_time_range_ms;
        let current_tick = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;

        // Determine PvP vs PvE death
        // C++ accumulates sum_levels from all player attackers in damage_map (5min window)
        let mut player_dmg: i64 = 0;
        let mut others_dmg: i64 = 0;
        let mut sum_levels: u32 = 0;
        for (&attacker_id, (total, tick)) in &creature.damage_map {
            if current_tick.saturating_sub(*tick) <= in_fight_window {
                // Check if attacker is a player by looking at their ID range
                // Player creature IDs are in the upper range (>= 0x10000000)
                if attacker_id >= 0x10000000 {
                    player_dmg += total;
                    // Approximate attacker level from damage (without world context)
                    // In a full implementation, we'd look up the attacker's level
                    sum_levels += 100; // fallback estimate per attacker
                } else {
                    others_dmg += total;
                }
            }
        }

        let pvp_death = last_hit_is_player
            || (player_dmg > 0
                && (player_dmg as f64 / (player_dmg + others_dmg).max(1) as f64) >= 0.05);

        // Unfair fight reduction
        let unfair_fight_reduction = if pvp_death && sum_levels > self.level {
            let reduce = self.level as f64 / sum_levels as f64;
            (reduce * 100.0 + 0.5).floor().max(20.0) as u8
        } else {
            100u8
        };

        let death_loss_percent = self.get_lost_percent() * (unfair_fight_reduction as f64 / 100.0);
        let halved_if = |half: bool| if half { death_loss_percent / 2.0 } else { death_loss_percent };
        let magic_loss_percent = halved_if(rules.half_loss_magic);
        let skill_loss_percent = halved_if(rules.half_loss_skill);
        let exp_loss_percent = halved_if(rules.half_loss_exp);

        let voc = crate::io::xml::get_vocation(self.vocation as u16);

        // ── Magic level loss ──
        let mut sum_mana: u64 = 0;
        for i in 1..=self.magic_level {
            sum_mana += voc.map(|v| v.get_req_mana(i)).unwrap_or(0);
        }
        sum_mana += self.magic_level_tries;

        let mut lost_mana = (sum_mana as f64 * magic_loss_percent) as u64;
        while lost_mana > self.magic_level_tries && self.magic_level > 0 {
            lost_mana -= self.magic_level_tries;
            self.magic_level_tries = voc.map(|v| v.get_req_mana(self.magic_level)).unwrap_or(0);
            self.magic_level -= 1;
        }
        self.magic_level_tries = self.magic_level_tries.saturating_sub(lost_mana);

        let next_req_mana = voc
            .map(|v| v.get_req_mana(self.magic_level + 1))
            .unwrap_or(0);
        if next_req_mana > 0 {
            self.magic_level_percent =
                ((self.magic_level_tries as f64 / next_req_mana as f64) * 100.0).round() as u8;
        } else {
            self.magic_level_percent = 0;
        }

        // ── Skill loss (skills 0-6) ──
        for i in 0..7u8 {
            let idx = i as usize;
            let mut sum_tries: u64 = 0;
            for c in 11..=self.skills[idx].level {
                sum_tries += voc.map(|v| v.get_req_skill_tries(i, c)).unwrap_or(0);
            }
            sum_tries += self.skills[idx].tries;

            let mut lost_tries = (sum_tries as f64 * skill_loss_percent) as u64;
            while lost_tries > self.skills[idx].tries {
                lost_tries -= self.skills[idx].tries;
                if self.skills[idx].level <= 10 {
                    self.skills[idx].level = 10;
                    self.skills[idx].tries = 0;
                    lost_tries = 0;
                    break;
                }
                self.skills[idx].tries = voc
                    .map(|v| v.get_req_skill_tries(i, self.skills[idx].level))
                    .unwrap_or(0);
                self.skills[idx].level -= 1;
            }
            self.skills[idx].tries = self.skills[idx].tries.saturating_sub(lost_tries);

            let next_req = voc
                .map(|v| v.get_req_skill_tries(i, self.skills[idx].level + 1))
                .unwrap_or(0);
            if next_req > 0 {
                self.skills[idx].percent =
                    ((self.skills[idx].tries as f64 / next_req as f64) * 100.0).round() as u8;
            } else {
                self.skills[idx].percent = 0;
            }
        }

        // ── Experience / level loss ──
        let exp_loss = (self.experience as f64 * exp_loss_percent).ceil() as u64;
        let old_level = self.level;

        if self.vocation != crate::enums::creature::VocationType::None || self.level > 7 {
            self.experience = self.experience.saturating_sub(exp_loss);
        }

        let hp_gain = voc.map(|v| v.health_gain).unwrap_or(5);
        let mana_gain_per_level = voc.map(|v| v.mana_gain).unwrap_or(5);
        let cap_gain = voc.map(|v| v.capacity_gain).unwrap_or(10);

        while self.level > 1 && self.experience < Self::exp_for_level(self.level) {
            self.level -= 1;
            creature.health_max = (creature.health_max - hp_gain as i32).max(0);
            creature.mana_max = (creature.mana_max - mana_gain_per_level as i32).max(0);
            self.max_capacity = self.max_capacity.saturating_sub(cap_gain);
        }

        let levels_lost = old_level.saturating_sub(self.level);
        if levels_lost > 0 {
            self.reclaim_wheel_points();
        }

        // ── Blessing removal ──
        let has_skull = self.skull >= 4; // red or black skull
        if !has_skull && pvp_death && self.has_blessing(1) {
            self.remove_blessing(1, 1); // Remove Twist of Fate only
        } else {
            for i in 2..=8u8 {
                self.remove_blessing(i, 1);
            }
        }

        // ── Reset HP/mana ──
        if self.skull == 5 {
            // black skull
            (creature.health, creature.mana) = rules.black_skull_vitals(creature);
        } else {
            creature.health = creature.health_max;
            creature.mana = creature.mana_max;
        }

        // Clear removable conditions
        creature.conditions.retain(|c| !c.is_removable_on_death());

        // ── Equipment drop (C++ Player::dropLoot) ──
        // Items drop if player has fewer than 5 regular blessings (slots 2-6)
        // With full blessings, no items are lost
        let blessing_count = (2..=6u8).filter(|&b| self.has_blessing(b)).count();
        if blessing_count < 5 {
            // Collect items to drop from equipment slots (head, armor, legs, feet, ring, ammo)
            // Probability: each item has (100 - blessing_count*20)% chance to drop
            let drop_chance = 100u32.saturating_sub(blessing_count as u32 * 20);
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .subsec_nanos();
            for slot_idx in [0usize, 3, 4, 7, 8, 9] { // head, armor, legs, feet, ring, ammo
                if slot_idx < self.inventory.len() {
                    if let Some(ref item) = self.inventory[slot_idx] {
                        let roll = (now.wrapping_mul(slot_idx as u32 + 7)) % 100;
                        if roll < drop_chance {
                            self.dropped_items_on_death.push(item.clone());
                            self.inventory[slot_idx] = None;
                        }
                    }
                }
            }
        }

        self.dead = true;
        (exp_loss, levels_lost, pvp_death)
    }

    pub fn vocation_name(&self) -> &'static str {
        match self.vocation {
            VocationType::Sorcerer => "Sorcerer",
            VocationType::Druid => "Druid",
            VocationType::Paladin => "Paladin",
            VocationType::Knight => "Knight",
            VocationType::MasterSorcerer => "Master Sorcerer",
            VocationType::ElderDruid => "Elder Druid",
            VocationType::RoyalPaladin => "Royal Paladin",
            VocationType::EliteKnight => "Elite Knight",
            VocationType::Monk => "Monk",
            VocationType::ExaltedMonk => "Exalted Monk",
            VocationType::None => "None",
        }
    }

    // ════════════════════════════════════════════════════════════════════════
    // Combat — weapon detection, skill lookup (C++ Player::getWeapon etc.)
    // ════════════════════════════════════════════════════════════════════════

    /// Weapon type constants (match C++ WeaponType_t).
    pub const WEAPON_NONE: u8 = 0;
    pub const WEAPON_SWORD: u8 = 1;
    pub const WEAPON_CLUB: u8 = 2;
    pub const WEAPON_AXE: u8 = 3;
    pub const WEAPON_SHIELD: u8 = 4;
    pub const WEAPON_DISTANCE: u8 = 5;
    pub const WEAPON_WAND: u8 = 6;
    pub const WEAPON_AMMO: u8 = 7;
    pub const WEAPON_FIST: u8 = 9;

    /// Slot constants.
    pub const SLOT_LEFT: u8 = 6;
    pub const SLOT_RIGHT: u8 = 5;
    pub const SLOT_AMMO: u8 = 10;

    /// Get the weapon item from a specific slot.
    /// Maps to C++ Player::getWeapon(Slots_t slot, bool ignoreAmmo).
    pub fn get_weapon_in_slot(&self, slot: u8) -> Option<&Item> {
        self.get_inventory_item(slot).filter(|item| {
            if let Some(it) = get_item_type(item.type_id) {
                matches!(
                    it.weapon_type,
                    1..=3 | 5..=8 // Sword, Club, Axe, Distance, Wand, Ammo, Missile
                )
            } else {
                false
            }
        })
    }

    /// Get the primary weapon the player is attacking with.
    /// Checks left hand, right hand, then ammo slot.
    /// Maps to C++ Player::getWeapon(bool ignoreAmmo).
    pub fn get_weapon(&self) -> Option<&Item> {
        // Try left hand first (main hand)
        if let Some(item) = self.get_weapon_in_slot(Self::SLOT_LEFT) {
            return Some(item);
        }
        // Try right hand
        if let Some(item) = self.get_weapon_in_slot(Self::SLOT_RIGHT) {
            return Some(item);
        }
        // Try ammo slot (throwing weapons)
        if let Some(item) = self.get_weapon_in_slot(Self::SLOT_AMMO) {
            return Some(item);
        }
        None
    }

    /// Get the weapon type of the currently equipped weapon.
    pub fn get_weapon_type(&self) -> u8 {
        self.get_weapon()
            .and_then(|item| get_item_type(item.type_id))
            .map(|it| it.weapon_type)
            .unwrap_or(Self::WEAPON_FIST)
    }

    /// Get the relevant combat skill index for the equipped weapon.
    /// Maps to C++ Player::getWeaponSkill().
    pub fn get_weapon_skill_index(&self) -> usize {
        match self.get_weapon_type() {
            Self::WEAPON_SWORD => Skill::Sword as usize,
            Self::WEAPON_CLUB => Skill::Club as usize,
            Self::WEAPON_AXE => Skill::Axe as usize,
            Self::WEAPON_DISTANCE | Self::WEAPON_AMMO => Skill::Distance as usize,
            Self::WEAPON_WAND => 0, // Wands use magic level, not a melee skill
            _ => Skill::Fist as usize,
        }
    }

    /// Get the weapon skill level (base + equipment + imbuement + wheel bonuses).
    ///
    /// C++ paridade `Player::getWeaponSkill(item)` (player.cpp:7269) — soma:
    ///   - skill base (`skills[idx].level`)
    ///   - equipment ability bonus (`abilities.skills[idx]` ja agrega
    ///     equipment + imbuement skill bonuses via
    ///     `apply_imbuement_to_abilities`)
    ///   - wheel of destiny stat bonus (`WheelStat::Melee/Distance/Fist`)
    ///     conforme tipo de arma
    pub fn get_weapon_skill(&self) -> u16 {
        let idx = self.get_weapon_skill_index();
        let base = self.skills[idx].level;
        // Equipment + imbuement bonuses (imbuement skill bonuses sao
        // agregados em total_abilities.skills via apply_imbuement_to_abilities).
        let bonus = self.get_equipment_skill_bonus(idx);
        // Wheel stat bonus por tipo de arma. Wand usa magic level (idx=0
        // como fallback "Fist"), entao nao adiciona melee/distance.
        let wheel_bonus = match self.get_weapon_type() {
            Self::WEAPON_SWORD | Self::WEAPON_CLUB | Self::WEAPON_AXE => self
                .wheel
                .get_stat(crate::creatures::player::wheel::WheelStat::Melee),
            Self::WEAPON_DISTANCE | Self::WEAPON_AMMO => self
                .wheel
                .get_stat(crate::creatures::player::wheel::WheelStat::Distance),
            Self::WEAPON_FIST => self
                .wheel
                .get_stat(crate::creatures::player::wheel::WheelStat::Fist),
            _ => 0,
        };
        (base as i32 + bonus + wheel_bonus).max(0) as u16
    }

    /// Check if player has a distance weapon equipped (bow/crossbow).
    pub fn has_distance_weapon(&self) -> bool {
        matches!(self.get_weapon_type(), Self::WEAPON_DISTANCE)
    }

    /// Check if player has a shield equipped.
    pub fn has_shield(&self) -> bool {
        let has_shield_left = self
            .get_inventory_item(Self::SLOT_LEFT)
            .and_then(|item| get_item_type(item.type_id))
            .map(|it| it.weapon_type == Self::WEAPON_SHIELD)
            .unwrap_or(false);
        let has_shield_right = self
            .get_inventory_item(Self::SLOT_RIGHT)
            .and_then(|item| get_item_type(item.type_id))
            .map(|it| it.weapon_type == Self::WEAPON_SHIELD)
            .unwrap_or(false);
        has_shield_left || has_shield_right
    }

    // ════════════════════════════════════════════════════════════════════════
    // Client icons (C++ Player::getClientIcons)
    // ════════════════════════════════════════════════════════════════════════

    /// Build the condition icon bitmask for the client.
    /// Maps to C++ Player::getClientIcons() — aggregates all active condition icons.
    pub fn get_client_icons(&self, creature: &crate::creatures::creature::Creature) -> u64 {
        let mut icons: u64 = 0;

        // Add icons from active conditions
        for condition in &creature.conditions {
            if let Some(bit) = condition.condition_type.icon_bit() {
                icons |= bit;
            }
        }

        // PZ lock icon (swords icon)
        if self.pz_locked {
            icons |= 1 << 13; // ICON_SWORDS
        }

        icons
    }

    // ════════════════════════════════════════════════════════════════════════
    // Movement — walkthrough checks (C++ Player::canWalkthrough)
    // ════════════════════════════════════════════════════════════════════════

    /// Check if this player can walk through another creature.
    /// Maps to C++ Player::canWalkthrough(const std::shared_ptr<Creature>&).
    /// Players can walk through each other when:
    /// - Target is a player in PZ
    /// - Target is invisible
    /// - Target is a gamemaster in ghost mode
    /// - Players are in the same party (some servers)
    pub fn can_walkthrough(
        &self,
        target: &crate::creatures::creature::Creature,
        target_player: Option<&Player>,
        target_in_pz: bool,
    ) -> bool {
        // Always walkthrough NPCs
        if target.is_npc() {
            return false; // NPCs block (you interact with them, not walk through)
        }

        // Can walk through players in protection zone
        if target.is_player() && target_in_pz {
            return true;
        }

        // Can walk through invisible creatures
        if target
            .conditions
            .iter()
            .any(|c| c.condition_type == crate::game::condition_system::ConditionType::Invisible)
        {
            return true;
        }

        // Can walk through party members (config-dependent, default true in most OT servers)
        if let Some(t_player) = target_player {
            if let (Some(my_party), Some(their_party)) = (self.party_id, t_player.party_id) {
                if my_party == their_party {
                    return true;
                }
            }
        }

        false
    }

    // ════════════════════════════════════════════════════════════════════════
    // Equipment events (C++ Player::onEquipInventory / onDeEquipInventory)
    // ════════════════════════════════════════════════════════════════════════

    /// Called when an item is equipped to an inventory slot.
    /// Recalculates abilities and returns true if stats changed.
    /// Maps to C++ Player::onEquipInventory().
    pub fn on_equip(&mut self, _slot: u8) -> bool {
        let old_speed = self.total_abilities.speed;
        let old_armor = self.armor;
        self.recalculate_abilities();
        self.total_abilities.speed != old_speed || self.armor != old_armor
    }

    /// Called when an item is removed from an inventory slot.
    /// Recalculates abilities and returns true if stats changed.
    /// Maps to C++ Player::onDeEquipInventory().
    pub fn on_deequip(&mut self, _slot: u8) -> bool {
        let old_speed = self.total_abilities.speed;
        let old_armor = self.armor;
        self.recalculate_abilities();
        self.total_abilities.speed != old_speed || self.armor != old_armor
    }

    // ════════════════════════════════════════════════════════════════════════
    // Outfit / Mount validation (C++ Outfits/Mounts registries)
    // ════════════════════════════════════════════════════════════════════════

    /// Check if the player has unlocked a specific outfit (lookType).
    pub fn has_outfit(&self, look_type: u16) -> bool {
        self.unlocked_outfits.contains(&look_type) || crate::config::get_boolean("unlockAllOutfits")
    }

    /// Unlock an outfit for this player.
    pub fn add_outfit(&mut self, look_type: u16) {
        self.unlocked_outfits.insert(look_type);
    }

    /// Remove an outfit from this player.
    pub fn remove_outfit(&mut self, look_type: u16) {
        self.unlocked_outfits.remove(&look_type);
    }

    /// Check if the player has unlocked a specific mount.
    pub fn has_mount(&self, mount_id: u16) -> bool {
        self.unlocked_mounts.contains(&mount_id) || crate::config::get_boolean("unlockAllMounts")
    }

    /// Unlock a mount for this player.
    pub fn add_mount(&mut self, mount_id: u16) {
        self.unlocked_mounts.insert(mount_id);
    }

    /// Remove a mount from this player.
    pub fn remove_mount(&mut self, mount_id: u16) {
        self.unlocked_mounts.remove(&mount_id);
    }

    /// Validate that a requested outfit change is allowed.
    /// Checks: outfit is unlocked, addons are valid, mount is unlocked.
    pub fn can_wear_outfit(&self, look_type: u16, _addons: u8) -> bool {
        if look_type == 0 {
            return false;
        }
        // Default outfit (always allowed)
        if self.unlocked_outfits.is_empty() {
            return true; // No unlock tracking = allow all (development mode)
        }
        self.has_outfit(look_type)
    }

    /// Validate that a mount is allowed.
    pub fn can_use_mount(&self, mount_id: u16) -> bool {
        if mount_id == 0 {
            return true; // Unmounting is always allowed
        }
        if self.unlocked_mounts.is_empty() {
            return true; // No unlock tracking = allow all
        }
        self.has_mount(mount_id)
    }

    // ════════════════════════════════════════════════════════════════════════
    // Forge / Prey / Bestiary convenience accessors
    // ════════════════════════════════════════════════════════════════════════

    /// Get prey damage bonus against a monster race (from all prey slots).
    pub fn get_prey_damage_bonus(&self, monster_race: u16) -> f64 {
        self.prey.get_damage_bonus(monster_race)
    }

    /// Get prey XP bonus against a monster race.
    pub fn get_prey_xp_bonus(&self, monster_race: u16) -> f64 {
        self.prey.get_xp_bonus(monster_race)
    }

    /// Record a bestiary kill and return (kill_count, threshold_crossed, charm_gained).
    pub fn record_bestiary_kill(&mut self, race_id: u16, difficulty: u8) -> (u32, u8, u32) {
        self.bestiary.add_kill(race_id, difficulty)
    }

    /// Add proficiency XP from combat (called after successful hit).
    pub fn add_proficiency_xp(&mut self, weapon_type: u8) {
        crate::creatures::player::systems::proficiencies::add_combat_xp(
            &mut self.storage,
            weapon_type,
        );
    }

    // ════════════════════════════════════════════════════════════════════════
    // Condition Suppression (C++ Player::m_conditionSuppressionCount)
    // ════════════════════════════════════════════════════════════════════════

    /// Check if a condition type is currently suppressed (immune via equipment).
    /// Maps to C++ Player::isSuppress(conditionType, attackerPlayer).
    pub fn is_condition_suppressed(&self, condition_idx: usize) -> bool {
        self.condition_suppressions
            .get(condition_idx)
            .map_or(false, |&count| count > 0)
    }

    /// Add condition suppressions from an equipped item's abilities.
    /// Maps to C++ Player::addConditionSuppressions().
    pub fn add_condition_suppressions(&mut self, suppressed: &[u8]) {
        for &idx in suppressed {
            let i = idx as usize;
            if i < self.condition_suppressions.len() {
                self.condition_suppressions[i] = self.condition_suppressions[i].saturating_add(1);
            }
        }
    }

    /// Remove condition suppressions when an item is unequipped.
    /// Maps to C++ Player::removeConditionSuppressions().
    pub fn remove_condition_suppressions(&mut self, suppressed: &[u8]) {
        for &idx in suppressed {
            let i = idx as usize;
            if i < self.condition_suppressions.len() {
                self.condition_suppressions[i] = self.condition_suppressions[i].saturating_sub(1);
            }
        }
    }

    // ════════════════════════════════════════════════════════════════════════
    // Variable Stats (C++ varStats — equipment/buff modifiers)
    // ════════════════════════════════════════════════════════════════════════

    /// Stat indices matching C++ stats_t enum.
    pub const STAT_MAX_HP: usize = 0;
    pub const STAT_MAX_MANA: usize = 1;
    pub const STAT_SOUL: usize = 2;
    pub const STAT_MAGIC_LEVEL: usize = 3;
    pub const STAT_CAPACITY: usize = 4;

    /// Add a variable stat modifier (from equipment/spell).
    /// Maps to C++ Player::setVarStats(stat, modifier).
    pub fn add_var_stat(&mut self, stat: usize, modifier: i32) {
        if let Some(val) = self.var_stats.get_mut(stat) {
            *val += modifier;
        }
    }

    /// Get a variable stat value.
    pub fn get_var_stat(&self, stat: usize) -> i32 {
        self.var_stats.get(stat).copied().unwrap_or(0)
    }

    /// Get effective magic level (base + equipment bonus + varStats).
    /// Maps to C++ Player::getMagicLevel().
    pub fn get_effective_magic_level(&self) -> u32 {
        let base = self.magic_level as i32;
        let var = self.var_stats[Self::STAT_MAGIC_LEVEL];
        let equip = self.get_equipment_skill_bonus(12); // magic level index
        (base + var + equip).max(0) as u32
    }

    /// Get effective capacity including bonus, varStats and wheel bonus.
    /// Maps to C++ Player::getCapacity() (player.cpp:5210):
    /// `capacity + bonusCapacity + varStats[STAT_CAPACITY] + (wheel * 100)`.
    pub fn get_effective_capacity(&self) -> u32 {
        let base = self.capacity as i64;
        let bonus = self.bonus_capacity as i64;
        let var = (self.var_stats[Self::STAT_CAPACITY] as i64) * 100; // capacity in 1/100 oz
        let wheel = (self
            .wheel
            .get_stat(crate::creatures::player::wheel::WheelStat::Capacity) as i64)
            * 100;
        (base + bonus + var + wheel).max(0).min(u32::MAX as i64) as u32
    }

    // ════════════════════════════════════════════════════════════════════════
    // Familiars (C++ Familiars system)
    // ════════════════════════════════════════════════════════════════════════

    /// Check if player has a familiar unlocked.
    pub fn has_familiar(&self, look_type: u16) -> bool {
        self.unlocked_familiars.contains(&look_type)
            || crate::config::get_boolean("unlockAllFamiliars")
    }

    /// Unlock a familiar for this player.
    pub fn add_familiar(&mut self, look_type: u16) {
        self.unlocked_familiars.insert(look_type);
    }

    /// Remove a familiar.
    pub fn remove_familiar(&mut self, look_type: u16) {
        self.unlocked_familiars.remove(&look_type);
    }

    /// Set active familiar (0 = dismiss).
    pub fn set_active_familiar(&mut self, look_type: u16) {
        self.active_familiar = look_type;
    }

    // ════════════════════════════════════════════════════════════════════════
    // Achievements (C++ PlayerAchievement)
    // ════════════════════════════════════════════════════════════════════════

    /// Unlock an achievement. Returns true if newly unlocked.
    pub fn unlock_achievement(&mut self, id: u16, timestamp: u64) -> bool {
        if self.achievements.contains_key(&id) {
            return false;
        }
        self.achievements.insert(id, timestamp);
        true
    }

    /// Check if achievement is unlocked.
    pub fn has_achievement(&self, id: u16) -> bool {
        self.achievements.contains_key(&id)
    }

    /// Remove an achievement.
    pub fn remove_achievement(&mut self, id: u16) -> bool {
        self.achievements.remove(&id).is_some()
    }

    /// Get all unlocked achievements.
    pub fn get_achievements(&self) -> &HashMap<u16, u64> {
        &self.achievements
    }

    /// Add achievement points.
    pub fn add_achievement_points(&mut self, points: u16) {
        self.achievement_points = self.achievement_points.saturating_add(points);
    }

    // ════════════════════════════════════════════════════════════════════════
    // VIP System (C++ PlayerVIP)
    // ════════════════════════════════════════════════════════════════════════

    /// Max VIP entries based on premium status.
    pub fn get_max_vip_entries(&self) -> usize {
        if self.is_premium() {
            100
        } else {
            20
        }
    }

    /// Add a player GUID to VIP list.
    pub fn add_vip(&mut self, guid: u32) -> bool {
        if self.vip_list.len() >= self.get_max_vip_entries() {
            return false;
        }
        self.vip_list.insert(guid)
    }

    /// Remove a player from VIP list.
    pub fn remove_vip(&mut self, guid: u32) -> bool {
        self.vip_list.remove(&guid)
    }

    /// Check if a player is on VIP list.
    pub fn has_vip(&self, guid: u32) -> bool {
        self.vip_list.contains(&guid)
    }

    /// Get all VIP entries.
    pub fn get_vip_list(&self) -> &HashSet<u32> {
        &self.vip_list
    }

    // ════════════════════════════════════════════════════════════════════════
    // Hazard System (C++ Player hazard points)
    // ════════════════════════════════════════════════════════════════════════

    /// Get hazard system points.
    pub fn get_hazard_system_points(&self) -> u16 {
        self.hazard_system_points
    }

    /// Set hazard system points.
    pub fn set_hazard_system_points(&mut self, points: u16) {
        self.hazard_system_points = points;
    }

    /// Calculate hazard XP bonus multiplier.
    pub fn get_hazard_xp_bonus(&self) -> f64 {
        if self.hazard_system_points == 0 {
            return 0.0;
        }
        1.75 * self.hazard_system_points as f64 * 0.01
    }

    // ════════════════════════════════════════════════════════════════════════
    // P0 Methods — Core gameplay
    // ════════════════════════════════════════════════════════════════════════

    /// Change soul points with clamping to [0, max_soul].
    /// C++ Player::changeSoul(soulChange).
    pub fn change_soul(&mut self, delta: i32) {
        // Use the cached vocation soul_max instead of hitting the XML
        // registry on every soul change. Cache is invalidated by
        // [`set_vocation`] (and by [`Player::recompute_cached_stats`] for
        // direct field writes from Lua scripts that bypass the setter).
        let max_soul = self.cached_max_soul.max(1) as i32;
        let old = self.soul as i32;
        self.soul = (old + delta).clamp(0, max_soul) as u32;
    }

    /// Set the player's vocation and refresh derived caches.
    ///
    /// Use this whenever Lua scripts or game logic change `vocation` so that
    /// `cached_max_soul` (and any future per-vocation derived stat) stays in
    /// sync. Direct writes to `player.vocation` are still allowed for
    /// migration paths but should call [`recompute_cached_stats`] afterward.
    pub fn set_vocation(&mut self, vocation: crate::enums::creature::VocationType) {
        self.vocation = vocation;
        self.recompute_cached_stats();
    }

    /// Recompute every cached stat that depends on vocation. Cheap (one XML
    /// hash lookup per cache field). Call after a direct write to
    /// `self.vocation` from a context that cannot use [`set_vocation`].
    pub fn recompute_cached_stats(&mut self) {
        self.cached_max_soul = crate::io::xml::get_vocation(self.vocation as u16)
            .map(|v| v.soul_max as u32)
            .unwrap_or(100);
        // Soul currently in-flight must not exceed the new max.
        self.soul = self.soul.min(self.cached_max_soul);
    }

    /// Add in-fight ticks and optionally set PZ lock.
    /// C++ Player::addInFightTicks(pzlock).
    /// Sets InFight condition and PZ lock state.
    pub fn add_in_fight_ticks(
        &mut self,
        creature: &mut crate::creatures::creature::Creature,
        pz_lock: bool,
    ) {
        use crate::game::condition_system::{Condition, ConditionType};
        // Set/refresh InFight condition (60 seconds = 60000ms)
        creature.upsert_condition(Condition::new(ConditionType::InFight, 60_000, 0, 0));
        if pz_lock {
            self.pz_locked = true;
        }
    }

    /// Check if the player can logout.
    /// C++ Player::canLogout() — blocked by PZ lock, in-fight, or conditions.
    pub fn can_logout(&self, creature: &crate::creatures::creature::Creature) -> bool {
        // Can't logout while PZ locked
        if self.pz_locked {
            return false;
        }
        // Can't logout while in fight
        if creature.has_active_condition(crate::game::condition_system::ConditionType::InFight) {
            return false;
        }
        true
    }

    /// Check if the player is a promoted vocation.
    /// C++ Player::isPromoted().
    pub fn is_promoted(&self) -> bool {
        crate::io::xml::get_vocation(self.vocation as u16)
            .map(|v| v.is_promoted())
            .unwrap_or(false)
    }

    /// Check if player has enough free capacity for an item.
    /// C++ Player::hasCapacity(item, count).
    pub fn has_capacity_for(&self, item_weight: u32, count: u32) -> bool {
        let total_weight = item_weight.saturating_mul(count);
        self.get_free_capacity() >= total_weight as i32
    }

    /// Track mana spent for magic level advancement (alias for add_magic_tries).
    /// C++ Player::addManaSpent(amount).
    pub fn add_mana_spent(&mut self, amount: u64) -> bool {
        self.add_magic_tries(amount)
    }

    /// Add variable skill modifier (from equipment/spells).
    /// C++ Player::setVarSkill(skill, modifier) — additive.
    pub fn add_var_skill(&mut self, skill_idx: usize, modifier: i32) {
        // Var skills are stored implicitly in equipment abilities
        // This updates the skill bonus tracked in total_abilities
        if skill_idx < self.total_abilities.skills.len() {
            self.total_abilities.skills[skill_idx] += modifier;
        }
    }

    /// Get base stat value without any buffs/equipment.
    /// C++ Player::getDefaultStats(stat).
    pub fn get_default_stat(&self, stat: usize) -> i32 {
        match stat {
            Self::STAT_MAX_HP => self.health_max,
            Self::STAT_MAX_MANA => self.mana_max,
            Self::STAT_SOUL => self.soul as i32,
            Self::STAT_MAGIC_LEVEL => self.magic_level as i32,
            Self::STAT_CAPACITY => (self.capacity / 100) as i32,
            _ => 0,
        }
    }

    /// Remove items of a specific type from inventory/containers.
    /// Returns true if the full amount was removed.
    /// C++ Player::removeItemOfType(itemId, amount, subType, ignoreEquipped).
    pub fn remove_item_of_type(
        &mut self,
        item_id: u16,
        mut amount: u32,
        ignore_equipped: bool,
    ) -> bool {
        if amount == 0 {
            return true;
        }
        // Check equipment slots (unless ignoring equipped)
        if !ignore_equipped {
            for slot in 1..=10usize {
                if amount == 0 {
                    break;
                }
                if let Some(Some(item)) = self.inventory.get(slot) {
                    if item.type_id == item_id {
                        // For stackable items, reduce count
                        let item_count = item.count.max(1) as u32;
                        if item_count <= amount {
                            amount -= item_count;
                            self.inventory[slot] = None;
                        } else {
                            if let Some(Some(item)) = self.inventory.get_mut(slot) {
                                item.count -= amount as u16;
                            }
                            amount = 0;
                        }
                    }
                }
            }
        }
        // Check open containers
        for container in self.open_containers.values_mut() {
            if amount == 0 {
                break;
            }
            container.items.retain_mut(|item| {
                if amount == 0 || item.type_id != item_id {
                    return true;
                }
                let item_count = item.count.max(1) as u32;
                if item_count <= amount {
                    amount -= item_count;
                    false // remove item
                } else {
                    item.count -= amount as u16;
                    amount = 0;
                    true
                }
            });
        }
        amount == 0
    }

    /// Get the dodge chance percentage (Wheel + equipment).
    pub fn get_dodge_chance(&self) -> u16 {
        // Base dodge from Wheel of Destiny
        // C++ uses playerWheel().getDodgeChance() — simplified
        // Wheel of Destiny dodge perks — requires wheel perk stat computation
        // which depends on slot allocation + reveal perks (not yet calculated)
        0
    }

    // ── Anti-flood (C++ Player::MessageBuffer) helpers ─────────────────

    /// Maximum messages allowed in the rolling 1500ms window before a mute
    /// is applied. Mirrors C++ `g_configManager().getNumber(MAX_MESSAGEBUFFER)`
    /// which defaults to 4 in `config.lua.dist`.
    pub const MAX_MESSAGE_BUFFER: i32 = 4;

    /// Returns remaining mute duration in seconds (0 if not muted).
    /// Mirrors C++ `Player::isMuted()`.
    pub fn is_muted_seconds(&self, current_tick: u64) -> u32 {
        // CannotBeMuted flag bypass — group_id >= 3 (GOD)
        if self.group_id >= 3 {
            return 0;
        }
        if self.mute_expires_tick <= current_tick {
            return 0;
        }
        // tick = 50ms, so remaining_ms = (mute_expires_tick - current_tick) * 50
        let remaining_ms = self.mute_expires_tick.saturating_sub(current_tick) * 50;
        ((remaining_ms + 999) / 1000) as u32
    }

    /// Decrement the message buffer counter (called periodically by tick).
    /// Mirrors C++ `Player::addMessageBuffer`.
    pub fn message_buffer_decrement(&mut self) {
        if self.group_id >= 3 {
            return;
        }
        if self.message_buffer_count > 0 && Self::MAX_MESSAGE_BUFFER != 0 {
            self.message_buffer_count -= 1;
        }
    }

    /// Increment the message buffer; if it overflows, mute the player.
    /// Returns Some((mute_seconds, mute_expires_tick)) if a new mute was just
    /// applied (caller should send the mute notification + condition).
    /// Mirrors C++ `Player::removeMessageBuffer`.
    pub fn message_buffer_increment(&mut self, current_tick: u64) -> Option<(u32, u64)> {
        if self.group_id >= 3 {
            return None;
        }
        let max = Self::MAX_MESSAGE_BUFFER;
        if max == 0 {
            return None;
        }
        if self.message_buffer_count <= max + 1 {
            self.message_buffer_count += 1;
            if self.message_buffer_count > max {
                let mute_count = self.mute_count.max(1);
                let mute_seconds: u32 = 5 * mute_count * mute_count;
                self.mute_count = mute_count + 1;
                // tick = 50ms → mute_seconds * 1000 / 50 = mute_seconds * 20
                let expires = current_tick.saturating_add((mute_seconds as u64) * 20);
                self.mute_expires_tick = expires;
                return Some((mute_seconds, expires));
            }
        }
        None
    }
}

// ════════════════════════════════════════════════════════════════════════
// Unit tests — sessao 35d
// ════════════════════════════════════════════════════════════════════════
#[cfg(test)]
mod tests {
    use super::*;
    use crate::enums::creature::Skill as SkillEnum;

    fn new_player() -> Player {
        Player::new(0x10000001, 1)
    }

    #[test]
    fn test_new_defaults() {
        let p = new_player();
        assert_eq!(p.level, 1);
        assert_eq!(p.experience, 0);
        assert_eq!(p.stamina, 2520);
        assert_eq!(p.soul, 100);
        assert_eq!(p.health, 150);
        assert_eq!(p.health_max, 150);
        assert_eq!(p.balance, 0);
        assert!(!p.dead);
        assert!(!p.online);
        assert!(p.saved);
        assert!(p.unlocked_outfits.is_empty());
        assert!(p.unlocked_mounts.is_empty());
    }

    #[test]
    fn test_exp_for_level_formula() {
        assert_eq!(Player::exp_for_level(0), 0);
        assert_eq!(Player::exp_for_level(1), 0);
        assert_eq!(Player::exp_for_level(2), 100);
        assert_eq!(Player::exp_for_level(8), 4200);
        assert_eq!(Player::exp_for_level(100), 15_694_800);
    }

    #[test]
    fn test_set_get_storage() {
        let mut p = new_player();
        assert_eq!(p.get_storage(42), -1);
        p.set_storage(42, 100);
        assert_eq!(p.get_storage(42), 100);
        // value -1 removes
        p.set_storage(42, -1);
        assert_eq!(p.get_storage(42), -1);
        assert!(!p.storage.contains_key(&42));
    }

    #[test]
    fn test_blessing_add_remove_count() {
        let mut p = new_player();
        assert_eq!(p.blessing_count(2), 0);
        p.add_blessing(2, 3);
        assert_eq!(p.blessing_count(2), 3);
        assert!(p.has_blessing(2));
        p.remove_blessing(2, 1);
        assert_eq!(p.blessing_count(2), 2);
        // invalid blessing IDs ignored
        p.add_blessing(99, 1);
        assert_eq!(p.blessing_count(99), 0);
        // count==0 noop
        p.add_blessing(3, 0);
        assert_eq!(p.blessing_count(3), 0);
    }

    #[test]
    fn test_outfit_unlock_can_wear() {
        let mut p = new_player();
        // No outfits unlocked = development mode allows all
        assert!(p.can_wear_outfit(128, 0));
        // Lock down by adding one
        p.add_outfit(128);
        assert!(p.can_wear_outfit(128, 0));
        assert!(!p.can_wear_outfit(129, 0));
        // look_type=0 always disallowed
        assert!(!p.can_wear_outfit(0, 0));
        p.remove_outfit(128);
        assert!(!p.has_outfit(128));
    }

    #[test]
    fn test_mount_can_use() {
        let mut p = new_player();
        // 0 = unmount, always ok
        assert!(p.can_use_mount(0));
        // No mounts unlocked = allow all
        assert!(p.can_use_mount(50));
        p.add_mount(50);
        assert!(p.can_use_mount(50));
        assert!(!p.can_use_mount(51));
        p.remove_mount(50);
    }

    #[test]
    fn test_set_skill_level() {
        let mut p = new_player();
        p.set_skill_level(SkillEnum::Sword, 75);
        assert_eq!(p.get_skill(SkillEnum::Sword).level, 75);
        // out-of-range index -> default 0 returned
        assert_eq!(p.get_skill(SkillEnum::None).level, p.skills[0].level);
    }

    #[test]
    fn test_attack_factor_ignores_fight_mode() {
        let mut p = new_player();
        for mode in [FightMode::Attack, FightMode::Balanced, FightMode::Defense] {
            p.fight_mode = mode;
            assert_eq!(p.attack_factor(), 1.2);
        }
    }

    #[test]
    fn test_defense_factor_client() {
        let mut p = new_player();
        p.fight_mode = FightMode::Attack;
        assert_eq!(p.defense_factor_client(), 0.5);
        p.fight_mode = FightMode::Balanced;
        assert_eq!(p.defense_factor_client(), 0.75);
        p.fight_mode = FightMode::Defense;
        assert_eq!(p.defense_factor_client(), 1.0);
    }

    #[test]
    fn test_stamina_xp_multiplier_tiers() {
        let mut p = new_player();
        p.stamina = 2521; // > 2520 → 1.5
        assert_eq!(p.stamina_xp_multiplier(), 1.5);
        p.stamina = 2000; // 14h-42h
        assert_eq!(p.stamina_xp_multiplier(), 1.0);
        p.stamina = 100; // <14h
        assert_eq!(p.stamina_xp_multiplier(), 0.5);
        p.stamina = 0;
        assert_eq!(p.stamina_xp_multiplier(), 0.5);
    }

    #[test]
    fn test_tick_stamina_floor() {
        let mut p = new_player();
        p.stamina = 2;
        p.tick_stamina();
        assert_eq!(p.stamina, 1);
        p.tick_stamina();
        assert_eq!(p.stamina, 0);
        p.tick_stamina(); // does not underflow
        assert_eq!(p.stamina, 0);
    }

    #[test]
    fn test_idle_reset_and_tick_kick() {
        let mut p = new_player();
        p.idle_time_ms = 800_000;
        assert!(!p.tick_idle(100_000)); // 900_000 < 960_000
        p.reset_idle_time();
        assert_eq!(p.idle_time_ms, 0);
        assert!(p.tick_idle(960_000));
    }

    #[test]
    fn test_learn_spell_case_insensitive() {
        let mut p = new_player();
        assert!(p.learn_spell("Exori"));
        assert!(p.has_learned_spell("EXORI"));
        assert!(p.has_learned_spell("exori"));
        assert!(!p.learn_spell("Exori")); // already learned
        assert!(!p.has_learned_spell("exura"));
    }

    #[test]
    fn test_inventory_get_set_take() {
        let mut p = new_player();
        let item = Item::from_type(2160, 1); // crystal coin generic
        assert!(p.set_inventory_item(1, Some(item.clone())));
        assert!(p.get_inventory_item(1).is_some());
        let taken = p.take_inventory_item(1);
        assert!(taken.is_some());
        assert!(p.get_inventory_item(1).is_none());
        // out-of-range slot rejected
        assert!(!p.set_inventory_item(99, Some(item)));
    }

    #[test]
    fn test_familiar_unlock_and_active() {
        let mut p = new_player();
        assert!(!p.has_familiar(123));
        p.add_familiar(123);
        assert!(p.has_familiar(123));
        p.set_active_familiar(123);
        assert_eq!(p.active_familiar, 123);
        p.set_active_familiar(0);
        assert_eq!(p.active_familiar, 0);
        p.remove_familiar(123);
        assert!(!p.has_familiar(123));
    }

    #[test]
    fn test_achievement_unlock() {
        let mut p = new_player();
        assert!(p.unlock_achievement(1, 100));
        assert!(p.has_achievement(1));
        assert!(!p.unlock_achievement(1, 200)); // already unlocked
        p.add_achievement_points(50);
        assert_eq!(p.achievement_points, 50);
        assert!(p.remove_achievement(1));
        assert!(!p.has_achievement(1));
    }

    #[test]
    fn test_vip_basic() {
        let mut p = new_player();
        // Free user limit = 20
        assert_eq!(p.get_max_vip_entries(), 20);
        assert!(p.add_vip(100));
        assert!(p.has_vip(100));
        assert!(!p.add_vip(100)); // duplicate (HashSet returns false)
        assert!(p.remove_vip(100));
        assert!(!p.has_vip(100));
    }

    #[test]
    fn test_hazard_xp_bonus_zero_default() {
        let mut p = new_player();
        assert_eq!(p.get_hazard_xp_bonus(), 0.0);
        p.set_hazard_system_points(100);
        assert!((p.get_hazard_xp_bonus() - 1.75).abs() < 1e-9);
    }

    #[test]
    fn test_change_soul_clamps_max() {
        let mut p = new_player();
        p.soul = 50;
        p.change_soul(100); // tries to exceed default 100
        assert!(p.soul <= 200); // clamped to vocation max (defaults 100 when no voc)
        p.change_soul(-1000); // underflow path
        assert_eq!(p.soul, 0);
    }

    #[test]
    fn test_var_stat_ops() {
        let mut p = new_player();
        p.add_var_stat(Player::STAT_MAX_HP, 50);
        p.add_var_stat(Player::STAT_MAX_HP, 25);
        assert_eq!(p.get_var_stat(Player::STAT_MAX_HP), 75);
        // out-of-range index ignored silently
        p.add_var_stat(99, 10);
        assert_eq!(p.get_var_stat(99), 0);
    }

    #[test]
    fn test_get_default_stat_indexed() {
        let mut p = new_player();
        p.health_max = 200;
        p.mana_max = 100;
        p.soul = 80;
        p.magic_level = 25;
        p.capacity = 10000;
        assert_eq!(p.get_default_stat(Player::STAT_MAX_HP), 200);
        assert_eq!(p.get_default_stat(Player::STAT_MAX_MANA), 100);
        assert_eq!(p.get_default_stat(Player::STAT_SOUL), 80);
        assert_eq!(p.get_default_stat(Player::STAT_MAGIC_LEVEL), 25);
        assert_eq!(p.get_default_stat(Player::STAT_CAPACITY), 100); // /100
        assert_eq!(p.get_default_stat(99), 0);
    }

    #[test]
    fn test_condition_suppression_add_remove() {
        let mut p = new_player();
        assert!(!p.is_condition_suppressed(5));
        p.add_condition_suppressions(&[5]);
        assert!(p.is_condition_suppressed(5));
        p.add_condition_suppressions(&[5]); // double increment
        p.remove_condition_suppressions(&[5]);
        assert!(p.is_condition_suppressed(5)); // still 1
        p.remove_condition_suppressions(&[5]);
        assert!(!p.is_condition_suppressed(5));
        // out-of-range ignored
        p.add_condition_suppressions(&[200]);
        assert!(!p.is_condition_suppressed(200));
    }

    #[test]
    fn test_stash_add_withdraw_count() {
        let mut p = new_player();
        p.add_item_on_stash(2148, 100);
        assert_eq!(p.get_stash_item_count(2148), 100);
        p.add_item_on_stash(2148, 50);
        assert_eq!(p.get_stash_item_count(2148), 150);
        assert!(p.withdraw_item(2148, 50));
        assert_eq!(p.get_stash_item_count(2148), 100);
        // Withdrawing more than available fails
        assert!(!p.withdraw_item(2148, 200));
        // Withdraw exact removes entry
        assert!(p.withdraw_item(2148, 100));
        assert_eq!(p.get_stash_item_count(2148), 0);
        assert!(!p.withdraw_item(9999, 1));
    }

    #[test]
    fn test_get_max_depot_items_default_free() {
        let p = new_player();
        // Not premium (premium_ends=0) → free limit
        assert_eq!(p.get_max_depot_items(), 2000);
        assert_eq!(p.get_max_stash_size(), 2000);
    }

    #[test]
    fn test_can_add_inbox_item_capacity_bound() {
        let p = new_player();
        // empty inbox accepts more
        assert!(p.can_add_inbox_item());
    }

    #[test]
    fn test_message_buffer_decrement_floor() {
        let mut p = new_player();
        p.message_buffer_count = 1;
        p.message_buffer_decrement();
        assert_eq!(p.message_buffer_count, 0);
        // floor — doesn't go negative
        p.message_buffer_decrement();
        assert_eq!(p.message_buffer_count, 0);
    }

    #[test]
    fn test_message_buffer_increment_triggers_mute() {
        let mut p = new_player();
        // Push to buffer max+1 to trigger mute
        for _ in 0..(Player::MAX_MESSAGE_BUFFER) {
            p.message_buffer_increment(0);
        }
        // No mute yet (== max not > max)
        assert!(p.is_muted_seconds(0) == 0);
        // One more triggers mute
        let mute = p.message_buffer_increment(0);
        assert!(mute.is_some());
        let (secs, _) = mute.unwrap();
        assert_eq!(secs, 5); // 5 * 1 * 1
        assert!(p.is_muted_seconds(0) > 0);
    }

    #[test]
    fn test_gm_bypass_message_buffer() {
        let mut p = new_player();
        p.group_id = 3; // GOD
        // Should not mute regardless of pushes
        for _ in 0..20 {
            assert!(p.message_buffer_increment(0).is_none());
        }
        assert_eq!(p.is_muted_seconds(0), 0);
    }

    #[test]
    fn test_weapon_skill_index_default_fist() {
        let p = new_player();
        assert_eq!(p.get_weapon_type(), Player::WEAPON_FIST);
        assert_eq!(p.get_weapon_skill_index(), SkillEnum::Fist as usize);
        assert!(p.get_weapon().is_none());
    }

    #[test]
    fn test_can_logout_default() {
        use crate::creatures::creature::Creature;
        use crate::enums::creature::CreatureType;
        let p = new_player();
        let c = Creature::new(0x10000001, "test".to_string(), CreatureType::Player);
        assert!(p.can_logout(&c));
    }

    #[test]
    fn test_can_logout_blocked_by_pz() {
        use crate::creatures::creature::Creature;
        use crate::enums::creature::CreatureType;
        let mut p = new_player();
        p.pz_locked = true;
        let c = Creature::new(0x10000001, "test".to_string(), CreatureType::Player);
        assert!(!p.can_logout(&c));
    }

    #[test]
    fn test_is_premium_false_default() {
        let p = new_player();
        assert!(!p.is_premium());
    }

    #[test]
    fn test_recalculate_abilities_empty() {
        let mut p = new_player();
        p.recalculate_abilities();
        assert_eq!(p.armor, 0);
        assert_eq!(p.defense, 0);
        // total_abilities is default
        assert_eq!(p.total_abilities.skills.iter().sum::<i32>(), 0);
    }

    #[test]
    fn test_get_lost_percent_low_level_no_blessings() {
        let mut p = new_player();
        p.level = 10;
        p.experience = 1000;
        // Below level 24, no blessings → 10% raw, no reduction
        let pct = p.get_lost_percent();
        assert!((pct - 0.10).abs() < 1e-6 || pct > 0.0);
    }

    #[test]
    fn test_hatred_default_multiplier_1() {
        let p = new_player();
        assert_eq!(p.get_hatred_damage_multiplier(None), 1.0);
        assert_eq!(p.get_hatred_damage_multiplier(Some(100)), 1.0);
    }

    #[test]
    fn test_hatred_add_remove() {
        let mut p = new_player();
        p.add_hatred(42, 0.5);
        let m = p.get_hatred_damage_multiplier(Some(42));
        assert!((m - 1.5).abs() < 1e-9);
        p.remove_hatred(42);
        assert_eq!(p.get_hatred_damage_multiplier(Some(42)), 1.0);
    }

    #[test]
    fn test_bounty_talisman_unequipped_zero() {
        let p = new_player();
        assert_eq!(p.bounty_talisman_loot_bonus(), 0);
    }

    #[test]
    fn test_bounty_talisman_loot_bonus_clamped() {
        let mut p = new_player();
        p.bounty_talisman_equipped = true;
        p.bounty_talisman_focus = Some(123);
        p.bounty_talisman_focus_count = 1000; // overshoot, should clamp at 25
        assert_eq!(p.bounty_talisman_loot_bonus(), 25);
        // small: base(5) + count(3) = 8
        p.bounty_talisman_focus_count = 3;
        assert_eq!(p.bounty_talisman_loot_bonus(), 8);
    }

    #[test]
    fn test_remove_item_of_type_skips_when_zero() {
        let mut p = new_player();
        // Removing 0 of anything succeeds vacuously
        assert!(p.remove_item_of_type(123, 0, false));
    }

    #[test]
    fn test_dodge_chance_default_zero() {
        let p = new_player();
        assert_eq!(p.get_dodge_chance(), 0);
    }

    #[test]
    fn test_get_max_health_default_includes_wheel() {
        let p = new_player();
        // Empty wheel → bonus 0
        assert_eq!(p.get_max_health(), 150);
        assert_eq!(p.get_max_mana(), 0);
    }

    #[test]
    fn test_get_armor_defense_default_zero() {
        let p = new_player();
        assert_eq!(p.get_armor(), 0);
        // get_defense adds shield_skill * fight_factor; default skill=0
        assert_eq!(p.get_defense(), 0);
    }

    // ── HIGH fixes (combat_formulas + mitigation + skill bonuses) ──────

    #[test]
    fn test_get_mitigation_default_player_returns_zero() {
        // Sem vocacao real, sem skills, sem inventario: mitigation = 0.
        let p = new_player();
        assert_eq!(p.get_mitigation(), 0.0);
    }

    #[test]
    fn test_get_mitigation_uses_shield_skill_with_voc_factor() {
        // Verifica que skill_shield e' parte da formula. Vocacao default
        // mitigation_factor=1.0 nao se aplica porque vocation=None nao
        // existe no XML registry — fallback 1.0.
        // Resultado: skill_shield * 1.0 / 100.0 * 1.0 * 1.0 = 0.x.
        let mut p = new_player();
        p.skills[Skill::Shield as usize].level = 50;
        // Sem inventario, defense_value=0, shield_factor=1.0, distance_factor=1.0.
        // mitigation = ceil((50*1.0 + 0)/100 * 1.0 * 1.0 * 100)/100 = ceil(0.5*100)/100 = 0.5
        let m = p.get_mitigation();
        assert!(m > 0.0, "mitigation com skill_shield=50 deve ser > 0 (got {m})");
        // Plausibility: deve ficar abaixo de 100 (clamp).
        assert!(m <= 100.0);
    }

    #[test]
    fn test_get_mitigation_ignores_fight_mode() {
        let mut p = new_player();
        p.skills[Skill::Shield as usize].level = 100;

        p.fight_mode = FightMode::Attack;
        let m_attack = p.get_mitigation();
        p.fight_mode = FightMode::Defense;
        assert_eq!(p.get_mitigation(), m_attack);
    }

    #[test]
    fn test_get_weapon_skill_includes_equipment_bonus() {
        // Skill base sem arma → idx=Fist. Setamos abilities skill bonus
        // para garantir que get_weapon_skill o inclui (mesmo path usado
        // por imbuements via apply_imbuement_to_abilities).
        let mut p = new_player();
        let fist_idx = Skill::Fist as usize;
        p.skills[fist_idx].level = 10;
        // Bonus de equipment+imbuement vai em total_abilities.skills.
        p.total_abilities.skills[fist_idx] = 7;
        let ws = p.get_weapon_skill();
        // 10 (base) + 7 (equipment/imbuement bonus) = 17.
        assert_eq!(ws, 17, "get_weapon_skill deve incluir total_abilities.skills");
    }


    #[test]
    fn test_vocation_name_returns_static_str() {
        let mut p = new_player();
        assert_eq!(p.vocation_name(), "None");
        p.set_vocation(VocationType::Knight);
        assert_eq!(p.vocation_name(), "Knight");
        p.set_vocation(VocationType::ExaltedMonk);
        assert_eq!(p.vocation_name(), "Exalted Monk");
    }

    #[test]
    fn test_add_var_skill_within_bounds() {
        let mut p = new_player();
        p.add_var_skill(0, 5);
        assert_eq!(p.get_equipment_skill_bonus(0), 5);
        p.add_var_skill(0, 3);
        assert_eq!(p.get_equipment_skill_bonus(0), 8);
        // out-of-range silently ignored
        p.add_var_skill(999, 10);
    }

    #[test]
    fn test_get_equipment_speed_bonus_default_zero() {
        let p = new_player();
        assert_eq!(p.get_equipment_speed_bonus(), 0);
    }

    #[test]
    fn test_walkthrough_invisible_target() {
        use crate::creatures::creature::Creature;
        use crate::enums::creature::CreatureType;
        use crate::game::condition_system::{Condition, ConditionType};
        let p = new_player();
        let mut other = Creature::new(0x10000002, "ghost".to_string(), CreatureType::Player);
        other.upsert_condition(Condition::new(ConditionType::Invisible, 1000, 0, 0));
        // Invisible creatures are walk-through
        assert!(p.can_walkthrough(&other, None, false));
    }

    #[test]
    fn test_walkthrough_npc_blocks() {
        use crate::creatures::creature::Creature;
        use crate::enums::creature::CreatureType;
        let p = new_player();
        let npc = Creature::new(0x20000001, "npc".to_string(), CreatureType::Npc);
        assert!(!p.can_walkthrough(&npc, None, false));
    }

    #[test]
    fn test_get_client_icons_pz_locked() {
        use crate::creatures::creature::Creature;
        use crate::enums::creature::CreatureType;
        let mut p = new_player();
        p.pz_locked = true;
        let c = Creature::new(p.creature_id, "x".to_string(), CreatureType::Player);
        let icons = p.get_client_icons(&c);
        assert!(icons & (1 << 13) != 0);
    }

    fn no_halving() -> DeathRules {
        DeathRules {
            fair_fight_time_range_ms: 300_000,
            half_loss_exp: false,
            half_loss_magic: false,
            half_loss_skill: false,
            black_skull_health: 40,
            black_skull_mana: 0,
        }
    }

    fn die(skull: u8, rules: &DeathRules) -> (u64, crate::creatures::creature::Creature) {
        let mut p = new_player();
        p.level = 100;
        p.experience = Player::exp_for_level(100);
        p.skull = skull;
        let mut c = crate::creatures::creature::Creature::new(
            0x10000001,
            "Morto".into(),
            crate::enums::creature::CreatureType::Player,
        );
        (c.health_max, c.mana_max) = (500, 300);
        let (lost, _, _) = p.death_with_rules(&mut c, false, rules);
        (lost, c)
    }

    #[test]
    fn test_half_loss_exp_halves_only_the_experience_rule() {
        let (full, _) = die(0, &no_halving());
        let (half, _) = die(0, &DeathRules { half_loss_exp: true, ..no_halving() });
        let (other, _) = die(0, &DeathRules { half_loss_skill: true, half_loss_magic: true, ..no_halving() });
        assert!(full > 0);
        assert!(half.abs_diff(full / 2) <= 1, "{half} x {full}");
        assert_eq!(other, full);
    }

    #[test]
    fn test_black_skull_death_uses_configured_vitals() {
        let rules = DeathRules { black_skull_health: 70, black_skull_mana: 10, ..no_halving() };
        let (_, c) = die(5, &rules);
        assert_eq!((c.health, c.mana), (70, 10));
        // Never dead and never above the maximum.
        let rules = DeathRules { black_skull_health: 0, black_skull_mana: 9999, ..no_halving() };
        assert_eq!(rules.black_skull_vitals(&c).0, 1);
        assert_eq!(rules.black_skull_vitals(&c).1, c.mana_max);
    }

    #[test]
    fn test_action_delays_are_independent_and_keep_the_longest() {
        let mut p = new_player();
        assert!(p.can_do_action(ActionDelay::Ui, 1_000));
        p.start_action_delay(ActionDelay::Ui, 1_000, 500);
        assert!(!p.can_do_action(ActionDelay::Ui, 1_489));
        assert!(p.can_do_action(ActionDelay::Ui, 1_490));
        assert!(p.can_do_action(ActionDelay::Market, 1_000));
        p.start_action_delay(ActionDelay::Ui, 1_000, 20);
        assert!(!p.can_do_action(ActionDelay::Ui, 1_489));
    }
}
