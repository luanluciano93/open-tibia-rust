//! Monster struct and runtime monster type data.
//!
//! Maps to C++ `src/creatures/monsters/monster.hpp`.

use crate::creatures::monster::spell::{combat_type, spells_of, MonsterSpell};
use crate::enums::combat::CombatType;
use crate::enums::creature::{RaceType, Skull};
use crate::game::condition_system::ConditionType;
use crate::items::item_type::{get_item_id_by_name, get_item_type};
use crate::utils::definitions::{CreatureId, Outfit, Position};
use fxhash::FxHashMap;
use rand::Rng;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{LazyLock, OnceLock, PoisonError, RwLock};

/// Global monster type registry (loaded from Lua monster definitions).
pub static MONSTER_TYPES: OnceLock<FxHashMap<String, MonsterType>> = OnceLock::new();

/// Types a script changed after the load, by lowercase name. They replace the
/// ones of `MONSTER_TYPES` everywhere.
static CHANGED_TYPES: LazyLock<RwLock<FxHashMap<String, &'static MonsterType>>> =
    LazyLock::new(RwLock::default);

fn changed_type(key: &str) -> Option<&'static MonsterType> {
    CHANGED_TYPES.read().unwrap_or_else(PoisonError::into_inner).get(key).copied()
}

/// Change a type for every monster of it. The game holds the types as
/// `&'static`, so the old copy is never freed: scripts only do this at startup.
pub fn change_monster_type(name: &str, change: impl FnOnce(&mut MonsterType)) -> bool {
    let Some((key, kind)) = find_type(name) else {
        return false;
    };
    let mut kind = kind.clone();
    change(&mut kind);
    put_monster_type(key, kind);
    true
}

fn put_monster_type(key: String, kind: MonsterType) {
    let mut types = CHANGED_TYPES.write().unwrap_or_else(PoisonError::into_inner);
    types.insert(key, Box::leak(Box::new(kind)));
    CHANGES.fetch_add(1, Ordering::Release);
}

/// How many times a type changed: what each thread remembers of
/// `get_monster_type` holds until the next one.
static CHANGES: AtomicU32 = AtomicU32::new(0);

thread_local! {
    static FOUND: RefCell<(u32, FxHashMap<String, &'static MonsterType>)> = RefCell::default();
}

/// Every type, with the changes.
pub fn monster_types() -> impl Iterator<Item = (&'static String, &'static MonsterType)> {
    let types = MONSTER_TYPES.get().into_iter().flatten();
    types.map(|(key, kind)| (key, changed_type(key).unwrap_or(kind)))
}

/// Type of a test, out of the ones the server loads.
#[cfg(test)]
pub fn add_monster_type(name: &str, change: impl FnOnce(&mut MonsterType)) {
    let lua = mlua::Lua::new();
    let table = lua.create_table().expect("table");
    let mut kind = parse_monster_type(name, &table);
    change(&mut kind);
    put_monster_type(name.to_lowercase(), kind);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetSearchType {
    Nearest,
    Weakest,
    /// C++ TARGETSEARCH_DAMAGE — pick the player who dealt most damage to
    /// this monster (via Creature::damage_map). Usado por bosses como
    /// Ferumbras, Soul Pit minibosses, Hazard.
    MostDamage,
    Random,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct TargetStrategyWeights {
    pub nearest: u8,
    pub health: u8,
    pub damage: u8,
    pub random: u8,
}

impl TargetStrategyWeights {
    /// Pick a target search strategy based on configured weights using the
    /// supplied RNG. Caller passes `&mut rand::thread_rng()` for production or
    /// a seeded `SmallRng` for reproducibility in tests.
    ///
    /// Mirrors C++ `Monster::searchTarget` strategy weighting (uniform_int).
    pub fn pick<R: Rng + ?Sized>(self, rng: &mut R) -> TargetSearchType {
        let nearest = u32::from(self.nearest);
        let health = u32::from(self.health);
        let damage = u32::from(self.damage);
        let random = u32::from(self.random);
        let total = nearest + health + damage + random;

        if total == 0 {
            return TargetSearchType::Nearest;
        }

        let roll: u32 = rng.gen_range(0..total);
        if roll < nearest {
            TargetSearchType::Nearest
        } else if roll < nearest + health {
            TargetSearchType::Weakest
        } else if roll < nearest + health + damage {
            TargetSearchType::MostDamage
        } else {
            TargetSearchType::Random
        }
    }

    /// Deterministic helper for tests / cross-impl validation. Maps a `u64`
    /// seed to a strategy via `seed % total` (the original behaviour). Prefer
    /// `pick(&mut rng)` for production code so multiple monsters in the same
    /// tick do not collide on the same seed.
    pub fn pick_seeded(self, seed: u64) -> TargetSearchType {
        let nearest = u32::from(self.nearest);
        let health = u32::from(self.health);
        let damage = u32::from(self.damage);
        let random = u32::from(self.random);
        let total = nearest + health + damage + random;

        if total == 0 {
            return TargetSearchType::Nearest;
        }

        let roll = (seed % u64::from(total)) as u32;
        if roll < nearest {
            TargetSearchType::Nearest
        } else if roll < nearest + health {
            TargetSearchType::Weakest
        } else if roll < nearest + health + damage {
            TargetSearchType::MostDamage
        } else {
            TargetSearchType::Random
        }
    }
}

#[derive(Debug, Clone)]
pub struct MonsterVoice {
    pub text: String,
    pub yell: bool,
}

/// Multipliers over the monster's own values (15.30).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EchoWarden {
    pub health: f32,
    pub attack: f32,
}

/// Monster type definition extracted from Lua.
#[derive(Debug, Clone, Default)]
pub struct MonsterType {
    pub name: String,
    pub name_description: String,
    pub race: RaceType,
    pub experience: u64,
    pub health: i32,
    pub health_max: i32,
    pub speed: u16,
    pub armor: i16,
    pub defense: i16,
    pub run_health: i32,
    pub light_level: u8,
    pub light_color: u8,
    pub target_distance: u8,
    pub is_hostile: bool,
    pub can_push_items: bool,
    pub can_push_creatures: bool,
    /// The `rewardBoss` flag.
    pub is_boss: bool,
    /// Listed in the Bosstiary.
    pub is_bosstiary: bool,
    pub respawn: RespawnType,
    pub corpse_id: u16,
    pub change_target_interval_ms: u32,
    pub change_target_chance: u8,
    pub target_strategy: TargetStrategyWeights,
    pub attack_spells: Vec<MonsterSpell>,
    pub defense_spells: Vec<MonsterSpell>,
    pub voice_interval_ms: u32,
    pub voice_chance: u8,
    pub voices: Vec<MonsterVoice>,
    pub loot: Vec<LootEntry>,
    pub elements: HashMap<CombatType, i16>,
    pub damage_immunities: HashSet<CombatType>,
    pub condition_immunities: HashSet<ConditionType>,
    pub faction: u8,
    pub enemy_factions: Vec<u8>,
    pub max_summons: u8,

    // ── P0 fields (C++ MonsterInfo) ──
    /// Race ID for bestiary classification (C++ raceid).
    pub race_id: u16,
    /// Whether the bestiary has it (C++ `Game::addBestiaryList`).
    pub in_bestiary: bool,
    /// Summon definitions: (monster_name, interval_ms, chance, max).
    pub summon_list: Vec<SummonBlock>,
    /// Chance to attack at all when target in range. Default 95. C++ staticAttackChance.
    pub static_attack_chance: u8,

    // ── P1 fields ──
    /// Reflect damage per combat type (C++ reflectMap).
    pub reflect_map: HashMap<CombatType, i32>,
    /// Healing bonus per combat type (C++ healingMap).
    pub healing_map: HashMap<CombatType, i32>,
    /// Damage mitigation percentage (C++ mitigation).
    pub mitigation: f32,
    /// Can be summoned by players (C++ isSummonable).
    pub is_summonable: bool,
    /// Can be convinced/tamed (C++ isConvinceable).
    pub is_convinceable: bool,
    /// Can be pushed by other creatures (C++ pushable).
    pub pushable: bool,
    /// Mana cost to summon this monster (C++ manaCost).
    pub mana_cost: u32,
    /// Can walk on fire/energy/poison fields (C++ canWalkOnXxx).
    pub can_walk_on_fire: bool,
    pub can_walk_on_energy: bool,
    pub can_walk_on_poison: bool,

    // ── Bestiary metadata (C++ MonsterInfo) ──
    pub bestiary_class: String,
    pub bestiary_stars: u8,
    pub bestiary_occurrence: u8,
    pub bestiary_locations: String,
    pub bestiary_charm_points: u16,

    // ── Extended flags (C++ MonsterInfo — parsed from flags table) ──
    /// Critical chance percentage (C++ info.critChance).
    pub crit_chance: u16,
    /// Target damage strategy weight (C++ targetStrategiesDamage).
    pub target_strategy_damage: u8,
    pub outfit: Outfit,
    /// Can be selected as a prey creature (C++ isPreyable).
    pub is_preyable: bool,
    /// Is exclusively a prey creature (C++ isPreyExclusive).
    pub is_prey_exclusive: bool,
    /// Is illusionable (Creature Illusion spell). C++ isIllusionable.
    pub is_illusionable: bool,
    /// Health bar is hidden from clients (C++ hiddenHealth).
    pub is_health_hidden: bool,
    /// Attacks are blockable (C++ isBlockable).
    pub is_blockable: bool,
    /// Is a forge monster type (C++ canSpawnForgeCreature).
    pub is_forge_creature: bool,
    /// Is a familiar (summoned by familiars system). C++ isFamiliar.
    pub is_familiar: bool,
    /// Prefers to target players over summons (C++ targetPreferPlayer).
    pub target_prefer_player: bool,
    /// Prefers to target masters over their summons (C++ targetPreferMaster).
    pub target_prefer_master: bool,
    /// `BestiaryType_t`.
    pub bestiary_race: u8,
    pub unlocks: BestiaryUnlocks,
    /// CreatureEvents every monster of this type registers.
    pub events: Vec<String>,
    pub attackable: bool,
    pub can_walk: bool,
    pub can_target: bool,
    pub variant: String,
    pub sounds: MonsterSounds,
    pub skull: Skull,
}

/// When and where the monster comes to its spawn.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RespawnType {
    /// `RESPAWNPERIOD_*`: always, by day or by night.
    pub period: u8,
    /// Whether the period counts below the ground too.
    pub underground: bool,
}

impl RespawnType {
    /// C++ `MonsterType::canSpawn`.
    pub fn allows(self, position: Position, by_day: bool) -> bool {
        let wrong_time = matches!((self.period, by_day), (2, true) | (1, false));
        !wrong_time || (position.z > 7 && self.underground)
    }
}

#[derive(Debug, Clone, Default)]
pub struct MonsterSounds {
    pub interval_ms: u32,
    pub chance: u32,
    pub ids: Vec<u16>,
    pub death: u16,
}

/// Kills that open each stage in the cyclopedia.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BestiaryUnlocks {
    pub first: u16,
    pub second: u16,
    /// Completes the entry; 0 for creatures out of the Bestiary.
    pub to_kill: u16,
    pub boss: Option<BossRarity>,
}

/// `BosstiaryRarity_t`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum BossRarity {
    Bane = 0,
    Archfoe = 1,
    Nemesis = 2,
}

impl BossRarity {
    pub fn from_u8(value: u8) -> Option<Self> {
        [Self::Bane, Self::Archfoe, Self::Nemesis].get(usize::from(value)).copied()
    }
}

/// Summon definition for a monster type (C++ summonBlock_t).
#[derive(Debug, Clone)]
pub struct SummonBlock {
    pub name: String,
    pub interval_ms: u32,
    pub chance: u8,
    pub max_count: u8,
}

impl MonsterType {
    /// What the type is found by: the name, after its variant when it has one.
    pub fn type_name(&self) -> String {
        let key = format!("{}|{}", self.variant, self.name);
        if self.variant.is_empty() || get_monster_type(&key).is_none() { self.name.clone() } else { key }
    }

    /// Whether this is its name, or its name after its variant, letter by letter.
    fn is_spelled(&self, name: &str) -> bool {
        name == self.name
            || name.split_once('|').is_some_and(|(variant, name)| variant == self.variant && name == self.name)
    }

    /// C++ `MonsterType::isBoss`.
    pub fn is_any_boss(&self) -> bool {
        self.is_boss || self.is_bosstiary
    }
    /// Lower bound (50ms = one tick) defends against zero/near-zero intervals
    /// that would burn CPU on each tick. Upper bound (10000ms = 10s) defends
    /// against runaway slow attacks from corrupted XML/Lua data; no real
    /// monster definition uses an interval that high.
    pub fn attack_speed_ms(&self) -> u32 {
        self.attack_spells
            .iter()
            .map(|spell| spell.interval_ms.clamp(50, 10000))
            .min()
            .unwrap_or(2000)
    }
}

/// Loot drop entry (C++ `LootBlock`).
#[derive(Debug, Clone)]
pub struct LootEntry {
    pub item_id: u16,
    /// Only when the script names it; the bestiary shows this.
    pub name: String,
    pub count_min: u16,
    pub count_max: u16,
    pub chance: u32,
    /// -1 when the entry does not set one.
    pub sub_type: i32,
    pub action_id: i32,
    pub text: String,
    /// At most one of these per corpse.
    pub unique: bool,
    /// What a container of the loot holds.
    pub children: Vec<LootEntry>,
}

impl Default for LootEntry {
    fn default() -> Self {
        Self {
            item_id: 0,
            name: String::new(),
            count_min: 1,
            count_max: 1,
            chance: 0,
            sub_type: -1,
            action_id: -1,
            text: String::new(),
            unique: false,
            children: Vec::new(),
        }
    }
}

/// Monster instance (extends Creature via creature_id reference).
#[derive(Debug, Clone)]
pub struct Monster {
    pub creature_id: CreatureId,
    pub type_name: String,
    pub spawn_position: crate::utils::definitions::Position,
    pub respawn_time: u32,
    pub is_idle: bool,
    /// Milliseconds of fight since every attack had its turn.
    pub attack_ticks: u32,
    pub defense_ticks: u32,
    pub last_melee_ms: i64,
    /// Range of the spell it casts, for the combats of the scripts.
    pub combat_values: (i32, i32),
    pub last_target_tick: u64,
    pub last_path_tick: u64,
    pub last_voice_tick: u64,
    pub last_sound_tick: u64,

    // ── Spawn / despawn (C++ SpawnMonster fields) ──
    pub spawn_radius: u16,
    pub despawn_radius: u16,
    pub despawn_range: u8,

    // ── Forge system (C++ Monster forge fields) ──
    pub forge_classification: u8, // 0=none, 1=influenced, 2=fiendish
    pub forge_stack: u16,
    /// Unix seconds when a fiendish monster stops being one.
    pub time_to_change_fiendish: u64,
    /// Monsters of the raids are never influenced nor fiendish.
    pub never_forged: bool,

    // ── Faction system (C++ Monster faction) ──
    pub faction: u8,

    // ── Challenge (taunt) tracking ──
    /// Keeps its target until then, in milliseconds.
    pub challenged_until_ms: i64,

    // ── Death tracking ──
    pub is_dead: bool,

    pub extra_melee_attack: bool,
    /// Hurt since its last step: it goes through a field when there is no
    /// other way (C++ `ignoreFieldDamage`).
    pub ignores_fields: bool,

    // ── Crit system (C++ Monster crit) ──
    pub critical_chance: u16,
    pub critical_damage: u16,
    /// Can this monster drop loot (false for soul pit summons, etc).
    pub can_drop_loot: bool,

    // ── Hazard system (C++ Monster hazard flags) ──
    pub hazard: bool,
    pub hazard_crit: bool,
    pub hazard_dodge: bool,
    pub hazard_damage_boost: bool,
    pub hazard_defense_boost: bool,

    // ── Soul Pit (C++ Monster soul pit) ──
    pub soul_pit: bool,

    /// Multipliers of an Echo Warden, `None` for every other monster.
    pub echo_warden: Option<EchoWarden>,
    /// Fatal Hold charm: does not run away before this time.
    pub no_flee_until_ms: i64,

    // ── Storage values (per-monster instance, used by Lua scripts) ──
    pub storage: HashMap<i32, i32>,

    // ── Registered events (C++ Monster::m_scriptNames) ──
    pub registered_events: Vec<String>,


    // ── Charm assignment (C++ Monster::getCharmId; set when a charm rune triggers) ──
    pub charm_id: u8,

    // ── Target distance override (C++ changeTargetDistance) ──
    pub target_distance_override: Option<(u8, u64)>,

    // ── Attack/Reflect per-instance overrides ──
    pub attack_override: u16,
    pub reflect_override: i16,

    // ── Chance to remove from conscience (Cults/Mantra special; 0..10000 permil) ──
    pub chance_to_remove_from_conscience: u16,

    // ── Runtime-added spells (append via Lua Monster:addAttackSpell/addDefense) ──
    pub runtime_attack_spells: Vec<MonsterSpell>,
    pub runtime_defense_spells: Vec<MonsterSpell>,

    // ── Wheel of Destiny — Drain Body debuff ──
    // Stage (0 = none, 1..=3 = stage applied by the Drain Body revelation spell).
    // Expires at `drain_body_expires_ms` (SystemTime since UNIX_EPOCH in ms).
    pub drain_body_debuff: u8,
    pub drain_body_expires_ms: u64,

    // ── Soul War — Shared Life ──
    // When enabled (via Monster:beginSharedLife), damage is distributed among
    // all monsters in the shared group. Full implementation deferred to Soul
    // War sprint; this flag is read by Lua scripts that gate behavior.
    pub shared_life_active: bool,

    // ── Runtime boss override (C++ Monster::isRewardBoss) ──
    /// Forge/hazard/event flags can elevate a non-boss monster to "reward
    /// boss" semantics at runtime (drops reward chest, ignores certain
    /// taming/charm rules, etc.). When `true`, `is_boss()` returns `true`
    /// regardless of the static `MonsterType::is_boss` flag.
    pub is_reward_boss: bool,

    // ── Spawn anchoring + orphan idle-despawn ──────────────────────────
    // `from_spawn` is `true` for monsters created by the spawn system
    // (initial OTBM/XML load + `process_respawns`). It is `false` ONLY for
    // monsters created out-of-band via the Lua `Game.createMonster` binding
    // (encounter adds / script summons). The default is `true` so any
    // creation path we don't explicitly flag stays anchored and is NEVER
    // idle-despawned — zero regression risk to real map spawns.
    //
    // Rationale: Crystal bounds script adds via master-linkage + summon
    // caps. The Rust `Game.createMonster` path sets neither, so orphaned
    // adds accumulated unbounded (soak 2026-05-15: 87k→108k creatures over
    // 7h with 600 bots → monster_ai density blowup → tick 6ms→1200ms).
    // `idle_despawn_since` records the tick the orphan first observed zero
    // players in spectator range; once that exceeds the grace window it is
    // removed. Reset to `None` the moment any player re-enters range.
    pub from_spawn: bool,
    pub idle_despawn_since: Option<u64>,
    pub scripted: Scripted,
}

/// What the scripts change on one monster.
#[derive(Debug, Clone, Default)]
pub struct Scripted {
    pub name_description: Option<String>,
    pub immune: bool,
    /// Added to the defense of the type.
    pub defense: i32,
    /// Friends and targets besides the ones it finds by itself.
    pub friends: Vec<CreatureId>,
    pub targets: Vec<CreatureId>,
    /// Taken off both lists until it looks around again.
    pub dropped: Vec<CreatureId>,
    /// Steps left of `monster:walkTo`.
    pub path: std::collections::VecDeque<crate::utils::definitions::Direction>,
}

impl Monster {
    pub fn new(creature_id: CreatureId, type_name: String) -> Self {
        Self {
            creature_id,
            type_name,
            spawn_position: crate::utils::definitions::Position::default(),
            respawn_time: 60,
            is_idle: true,
            attack_ticks: 0,
            defense_ticks: 0,
            last_melee_ms: 0,
            combat_values: (0, 0),
            last_target_tick: 0,
            last_path_tick: 0,
            last_voice_tick: 0,
            last_sound_tick: 0,
            spawn_radius: 0,
            despawn_radius: 50,
            despawn_range: 2,
            forge_classification: 0,
            forge_stack: 0,
            time_to_change_fiendish: 0,
            never_forged: false,
            faction: 0,
            challenged_until_ms: 0,
            is_dead: false,
            extra_melee_attack: false,
            ignores_fields: false,
            critical_chance: 0,
            critical_damage: 0,
            can_drop_loot: true,
            hazard: false,
            hazard_crit: false,
            hazard_dodge: false,
            hazard_damage_boost: false,
            hazard_defense_boost: false,
            soul_pit: false,
            echo_warden: None,
            no_flee_until_ms: 0,
            storage: HashMap::new(),
            registered_events: Vec::new(),
            charm_id: 0,
            target_distance_override: None,
            attack_override: 100,
            reflect_override: 0,
            chance_to_remove_from_conscience: 0,
            runtime_attack_spells: Vec::new(),
            runtime_defense_spells: Vec::new(),
            drain_body_debuff: 0,
            drain_body_expires_ms: 0,
            shared_life_active: false,
            is_reward_boss: false,
            // Default anchored: only `Game.createMonster` flips this false.
            from_spawn: true,
            idle_despawn_since: None,
            scripted: Scripted::default(),
        }
    }

    /// Return the effective Drain Body debuff stage (auto-expires if past timer).
    /// Mirrors C++ `Monster::getDrainBodyStage()` usage in `checkDrainBodyLeech`.
    pub fn effective_drain_body_stage(&mut self, now_ms: u64) -> u8 {
        if self.drain_body_debuff == 0 {
            return 0;
        }
        if now_ms >= self.drain_body_expires_ms {
            self.drain_body_debuff = 0;
            self.drain_body_expires_ms = 0;
            return 0;
        }
        self.drain_body_debuff
    }

    /// Apply a Drain Body debuff of `stage` for `duration_ms` milliseconds.
    /// Called when a Wheel Drain Body spell hits the monster (C++
    /// `SpellDrainBody::onCast`). Stacks by taking the stronger of the two.
    pub fn apply_drain_body_debuff(&mut self, stage: u8, duration_ms: u32, now_ms: u64) {
        if stage == 0 {
            return;
        }
        let expires = now_ms.saturating_add(duration_ms as u64);
        if stage > self.drain_body_debuff || expires > self.drain_body_expires_ms {
            self.drain_body_debuff = self.drain_body_debuff.max(stage);
            self.drain_body_expires_ms = self.drain_body_expires_ms.max(expires);
        }
    }

    /// Get the effective target distance (respecting overrides).
    /// C++ Monster::getTargetDistance + changeTargetDistance override.
    pub fn effective_target_distance(&mut self, now_ms: u64) -> u8 {
        if let Some((dist, expires)) = self.target_distance_override {
            if now_ms < expires {
                return dist;
            }
            self.target_distance_override = None;
        }
        self.target_distance()
    }

    /// Apply a temporary target distance override for `duration_ms`.
    /// C++ Monster::changeTargetDistance(distance, duration).
    pub fn change_target_distance(&mut self, distance: u8, duration_ms: u32, now_ms: u64) {
        self.target_distance_override = Some((distance, now_ms.saturating_add(duration_ms as u64)));
    }

    /// Damage range of the spell being cast (C++ `Monster::getCombatValues`).
    pub fn combat_range(&self) -> Option<(i32, i32)> {
        Some(self.combat_values).filter(|values| *values != (0, 0))
    }

    /// Append a runtime attack spell (C++ Monster::addAttackSpell).
    pub fn add_runtime_attack_spell(&mut self, spell: MonsterSpell) {
        self.runtime_attack_spells.push(spell);
    }

    /// Append a runtime defense spell (C++ Monster::addDefenseSpell).
    pub fn add_runtime_defense_spell(&mut self, spell: MonsterSpell) {
        self.runtime_defense_spells.push(spell);
    }

    pub fn get_charm_id(&self) -> u8 {
        self.charm_id
    }

    pub fn set_charm_id(&mut self, id: u8) {
        self.charm_id = id;
    }

    pub fn get_attack_override(&self) -> u16 {
        self.attack_override
    }

    pub fn set_attack_override(&mut self, value: u16) {
        self.attack_override = value;
    }

    pub fn get_reflect_override(&self) -> i16 {
        self.reflect_override
    }

    pub fn set_reflect_override(&mut self, value: i16) {
        self.reflect_override = value;
    }

    pub fn get_chance_to_remove_from_conscience(&self) -> u16 {
        self.chance_to_remove_from_conscience
    }

    pub fn set_chance_to_remove_from_conscience(&mut self, value: u16) {
        self.chance_to_remove_from_conscience = value;
    }

    /// Check if monster is within spawn range.
    pub fn is_in_spawn_range(&self, pos: &crate::utils::definitions::Position) -> bool {
        if self.spawn_radius == 0 {
            return true;
        }
        let dx = (pos.x as i32 - self.spawn_position.x as i32).unsigned_abs();
        let dy = (pos.y as i32 - self.spawn_position.y as i32).unsigned_abs();
        dx <= self.spawn_radius as u32
            && dy <= self.spawn_radius as u32
            && pos.z == self.spawn_position.z
    }

    /// Check if this is a fiendish monster (forge classification 2).
    pub fn is_fiendish(&self) -> bool {
        self.forge_classification == 2
    }

    /// Check if this is an influenced monster (forge classification 1).
    pub fn is_influenced(&self) -> bool {
        self.forge_classification == 1
    }

    /// C++ `Monster::isImmune(CombatType_t)`.
    pub fn is_immune_to(&self, combat_type: CombatType) -> bool {
        get_monster_type(&self.type_name)
            .is_some_and(|kind| kind.damage_immunities.contains(&combat_type))
    }

    /// Check if this monster is pushable (based on MonsterType flag).
    /// C++ Monster::isPushable() — `m_monsterType->info.pushable && baseSpeed != 0`.
    /// A monster with no `MonsterType` registered is treated as non-pushable
    /// (safer default — matches C++ behaviour where dereferencing a missing
    /// type would not allow pushing) and a stationary monster (`speed == 0`)
    /// is also never pushable, mirroring `baseSpeed != 0` in C++.
    pub fn is_pushable(&self) -> bool {
        // Runtime overrides — bosses, fiendish, influenced are never pushable.
        if self.is_boss() || self.is_fiendish() || self.is_influenced() {
            return false;
        }
        // Reference C++ monster.cpp:222: must have a registered type, must be
        // flagged pushable, and must have non-zero base speed.
        get_monster_type(&self.type_name)
            .map(|mt| mt.pushable && mt.speed != 0)
            .unwrap_or(false)
    }

    /// Get the element resistance percentage for a combat type.
    /// Returns -100 to +100 (negative = weakness, positive = resistance, 100 = immune).
    pub fn get_element_resistance(&self, combat_type: CombatType) -> i16 {
        get_monster_type(&self.type_name)
            .and_then(|mt| mt.elements.get(&combat_type))
            .copied()
            .unwrap_or(0)
    }

    /// Factor of the damage it deals: the config one, the forge stacks and the
    /// Echo Warden (C++ `getAttackMultiplier`).
    pub fn attack_multiplier(&self) -> f32 {
        let mut factor = get_monster_type(&self.type_name)
            .map_or(1.0, |kind| crate::game::rates::monster_rates(&kind).attack as f32);
        if self.forge_stack > 0 {
            factor *= 1.35 + f32::from(self.forge_stack - 1) * 0.1;
        }
        self.echo_warden.map_or(factor, |warden| factor * warden.attack)
    }

    /// Factor of its armor, defense and mitigation (C++ `getDefenseMultiplier`).
    pub fn defense_multiplier(&self) -> f32 {
        get_monster_type(&self.type_name)
            .map_or(1.0, |kind| crate::game::rates::monster_rates(&kind).defense as f32)
    }

    /// Get race ID for bestiary (C++ Monster::getRaceId).
    pub fn get_race_id(&self) -> u16 {
        get_monster_type(&self.type_name)
            .map(|mt| mt.race_id)
            .unwrap_or(0)
    }

    pub fn get_critical_chance(&self) -> u16 {
        self.critical_chance
    }
    pub fn set_critical_chance(&mut self, chance: u16) {
        self.critical_chance = chance;
    }
    pub fn get_critical_damage(&self) -> u16 {
        self.critical_damage
    }
    pub fn set_critical_damage(&mut self, damage: u16) {
        self.critical_damage = damage;
    }
    pub fn can_drop_loot(&self) -> bool {
        self.can_drop_loot
    }

    /// Check if this monster can walk on a field of a given damage type.
    /// C++ Monster::canWalkOnFieldType — immune creatures can walk on fields.
    pub fn can_walk_on_field(&self, combat_type: CombatType) -> bool {
        let allowed = get_monster_type(&self.type_name).is_some_and(|kind| match combat_type {
            CombatType::EnergyDamage => kind.can_walk_on_energy,
            CombatType::FireDamage => kind.can_walk_on_fire,
            CombatType::EarthDamage => kind.can_walk_on_poison,
            _ => true,
        });
        allowed || self.is_immune_to(combat_type)
    }

    /// Check if monster has a pending melee attack retry.
    /// C++ Monster::hasExtraSwing() — set when melee spell fails range check.
    pub fn has_extra_swing(&self) -> bool {
        self.extra_melee_attack
    }

    /// Mark that a melee attack failed range check (will retry next tick).
    pub fn set_extra_melee_attack(&mut self, value: bool) {
        self.extra_melee_attack = value;
    }

    /// Check if monster is fleeing (below run_health threshold).
    pub fn is_fleeing(&self, current_health: i32) -> bool {
        get_monster_type(&self.type_name).filter(|mt| mt.run_health > 0).map_or(false, |mt| {
            let health = self.echo_warden.map_or(1.0, |warden| warden.health)
                * crate::game::rates::monster_rates(&mt).health as f32;
            current_health <= (mt.run_health as f32 * health).ceil() as i32
        })
    }

    /// Check if this monster is hostile.
    pub fn is_hostile(&self) -> bool {
        get_monster_type(&self.type_name).map_or(true, |mt| mt.is_hostile)
    }

    /// Check if this monster is a boss (reward boss).
    ///
    /// Returns `true` if either:
    /// 1. The static `MonsterType::is_boss` flag is set (configured boss in Lua), or
    /// 2. The runtime `is_reward_boss` override is set (forge/hazard/event-elevated boss).
    ///
    /// The runtime flag mirrors C++ `Monster::isRewardBoss()` so forge/hazard
    /// systems can promote a non-boss monster into reward-boss semantics
    /// without mutating the shared `MonsterType`.
    pub fn is_boss(&self) -> bool {
        if self.is_reward_boss {
            return true;
        }
        get_monster_type(&self.type_name).is_some_and(MonsterType::is_any_boss)
    }

    /// Set the runtime reward-boss override flag.
    /// C++ `Monster::setRewardBoss` — used by forge/hazard/event scripts.
    pub fn set_reward_boss(&mut self, value: bool) {
        self.is_reward_boss = value;
    }

    /// Get the runtime reward-boss override flag (does not consult MonsterType).
    pub fn is_reward_boss_override(&self) -> bool {
        self.is_reward_boss
    }

    /// Get target distance preference from MonsterType.
    pub fn target_distance(&self) -> u8 {
        get_monster_type(&self.type_name)
            .map(|mt| mt.target_distance)
            .unwrap_or(1)
    }

    // ════════════════════════════════════════════════════════════════════════
    // Faction System (C++ Monster::getFaction / isEnemyFaction)
    // ════════════════════════════════════════════════════════════════════════

    /// Get the monster's faction. Summons inherit master's faction.
    /// C++ Monster::getFaction().
    pub fn get_faction(&self) -> u8 {
        // If summoned, we'd check master faction — caller handles this
        get_monster_type(&self.type_name)
            .map(|mt| mt.faction)
            .unwrap_or(0)
    }

    /// Check if a target faction is an enemy of this monster.
    /// C++ Monster::isEnemyFaction().
    pub fn is_enemy_faction(&self, target_faction: u8) -> bool {
        get_monster_type(&self.type_name).map_or(false, |mt| {
            if mt.enemy_factions.is_empty() {
                false
            } else {
                mt.enemy_factions.contains(&target_faction)
            }
        })
    }

    /// Check if this monster uses faction-based targeting (faction != DEFAULT).
    pub fn has_faction(&self) -> bool {
        self.get_faction() != 0
    }

    // ════════════════════════════════════════════════════════════════════════
    // Hazard System (C++ Monster hazard flags)
    // ════════════════════════════════════════════════════════════════════════

    pub fn set_hazard(&mut self, value: bool) {
        self.hazard = value;
    }

    pub fn set_hazard_crit(&mut self, value: bool) {
        self.hazard_crit = value;
    }

    pub fn set_hazard_dodge(&mut self, value: bool) {
        self.hazard_dodge = value;
    }

    pub fn set_hazard_damage_boost(&mut self, value: bool) {
        self.hazard_damage_boost = value;
    }

    pub fn set_hazard_defense_boost(&mut self, value: bool) {
        self.hazard_defense_boost = value;
    }
}

pub fn get_monster_type(name: &str) -> Option<&'static MonsterType> {
    let changes = CHANGES.load(Ordering::Acquire);
    FOUND.with_borrow_mut(|(seen, found)| {
        if *seen != changes {
            found.clear();
            *seen = changes;
        }
        if let Some(kind) = found.get(name) {
            return Some(*kind);
        }
        let (key, kind) = find_type(name)?;
        // Names come from the clients too: only the spellings of the type are kept.
        if name == key || kind.is_spelled(name) {
            found.insert(name.to_string(), kind);
        }
        Some(kind)
    })
}

/// A type and its key, looked up by the key or by the name it shows.
fn find_type(name: &str) -> Option<(String, &'static MonsterType)> {
    let key = name.to_lowercase();
    let known = || MONSTER_TYPES.get()?.get(&key);
    if let Some(kind) = changed_type(&key).or_else(known) {
        return Some((key, kind));
    }
    let types = MONSTER_TYPES.get()?;
    let (key, kind) = types.iter().find(|(_, kind)| kind.name.eq_ignore_ascii_case(name))?;
    Some((key.clone(), changed_type(key).unwrap_or(kind)))
}

// ════════════════════════════════════════════════════════════════════════
// Unit tests — sessao 35d
// ════════════════════════════════════════════════════════════════════════
#[cfg(test)]
mod tests {
    use super::*;
    use crate::utils::definitions::Position;

    /// Clients send names too (Creature Illusion): each spelling must not stay in memory.
    #[test]
    fn only_the_spellings_of_a_type_are_remembered() {
        add_monster_type("Spelled Rat", |_| ());
        add_monster_type("Odd|Spelled Cat", |kind| {
            kind.name = "Spelled Cat".into();
            kind.variant = "Odd".into();
        });
        let kept = |name: &str| {
            assert!(get_monster_type(name).is_some(), "{name}");
            FOUND.with_borrow(|(_, found)| found.contains_key(name))
        };
        for name in ["SPELLED RAT", "sPELLED rAT", "Spelled rat", "ODD|Spelled Cat", "Odd|spelled cat"] {
            assert!(!kept(name), "{name}");
        }
        // Another test may change a type in between, which forgets them all.
        for name in ["Spelled Rat", "spelled rat", "Odd|Spelled Cat", "odd|spelled cat"] {
            assert!((0..100).any(|_| kept(name)), "{name}");
        }
    }

    #[test]
    fn test_target_strategy_weights_pick_default_nearest_when_zero() {
        let weights = TargetStrategyWeights::default();
        assert_eq!(weights.pick_seeded(0), TargetSearchType::Nearest);
        assert_eq!(weights.pick_seeded(123), TargetSearchType::Nearest);
    }

    #[test]
    fn test_target_strategy_weights_pick_distribution() {
        let weights = TargetStrategyWeights {
            nearest: 1,
            health: 1,
            damage: 0,
            random: 1,
        };
        assert_eq!(weights.pick_seeded(0), TargetSearchType::Nearest);
        assert_eq!(weights.pick_seeded(1), TargetSearchType::Weakest);
        assert_eq!(weights.pick_seeded(2), TargetSearchType::Random);
        assert_eq!(weights.pick_seeded(3), TargetSearchType::Nearest); // wraps
    }

    #[test]
    fn test_target_strategy_weights_pick_with_rng_zero_total_is_nearest() {
        use rand::rngs::SmallRng;
        use rand::SeedableRng;
        let weights = TargetStrategyWeights::default();
        let mut rng = SmallRng::seed_from_u64(42);
        assert_eq!(weights.pick(&mut rng), TargetSearchType::Nearest);
    }

    #[test]
    fn test_target_strategy_weights_pick_with_rng_only_random() {
        use rand::rngs::SmallRng;
        use rand::SeedableRng;
        let weights = TargetStrategyWeights {
            nearest: 0,
            health: 0,
            damage: 0,
            random: 5,
        };
        let mut rng = SmallRng::seed_from_u64(7);
        // With only `random` weight set, RNG must always pick Random.
        for _ in 0..50 {
            assert_eq!(weights.pick(&mut rng), TargetSearchType::Random);
        }
    }

    #[test]
    fn test_in_spawn_range_zero_radius_always_true() {
        let m = Monster::new(0x40000001, "x".to_string());
        // Default spawn_radius == 0 → always within range
        let pos = Position::new(500, 500, 7);
        assert!(m.is_in_spawn_range(&pos));
    }

    #[test]
    fn test_in_spawn_range_bounds() {
        let mut m = Monster::new(0x40000001, "x".to_string());
        m.spawn_position = Position::new(100, 100, 7);
        m.spawn_radius = 5;
        assert!(m.is_in_spawn_range(&Position::new(102, 103, 7)));
        assert!(!m.is_in_spawn_range(&Position::new(106, 100, 7)));
        // different floor → out
        assert!(!m.is_in_spawn_range(&Position::new(100, 100, 6)));
    }

    #[test]
    fn test_fiendish_influenced_helpers() {
        let mut m = Monster::new(0x40000001, "x".to_string());
        assert!(!m.is_fiendish());
        assert!(!m.is_influenced());
        m.forge_classification = 1;
        assert!(m.is_influenced());
        assert!(!m.is_fiendish());
        m.forge_classification = 2;
        assert!(m.is_fiendish());
        assert!(!m.is_influenced());
    }

    #[test]
    fn test_get_attack_defense_multipliers() {
        let mut m = Monster::new(0x40000001, "x".to_string());
        // Normal
        assert!((m.attack_multiplier() - 1.0).abs() < 1e-6);
        assert!((m.defense_multiplier() - 1.0).abs() < 1e-6);
        // Stack 3: 1.35 + 0.1 for each one above the first.
        m.forge_classification = 1;
        m.forge_stack = 3;
        assert!((m.attack_multiplier() - 1.55).abs() < 1e-6);
        assert!((m.defense_multiplier() - 1.0).abs() < 1e-6);
    }

    #[test]
    fn test_drain_body_apply_and_expire() {
        let mut m = Monster::new(0x40000001, "x".to_string());
        m.apply_drain_body_debuff(2, 1000, 100); // expires at 1100
        assert_eq!(m.effective_drain_body_stage(500), 2);
        // After expiry, returns 0 and clears
        assert_eq!(m.effective_drain_body_stage(2000), 0);
        assert_eq!(m.drain_body_debuff, 0);
    }

    #[test]
    fn test_drain_body_stage_zero_noop() {
        let mut m = Monster::new(0x40000001, "x".to_string());
        m.apply_drain_body_debuff(0, 1000, 0);
        assert_eq!(m.drain_body_debuff, 0);
        assert_eq!(m.effective_drain_body_stage(0), 0);
    }

    #[test]
    fn test_drain_body_strongest_wins() {
        let mut m = Monster::new(0x40000001, "x".to_string());
        m.apply_drain_body_debuff(1, 100, 0);
        m.apply_drain_body_debuff(3, 200, 0);
        assert_eq!(m.drain_body_debuff, 3);
    }

    #[test]
    fn test_change_target_distance_override_expires() {
        let mut m = Monster::new(0x40000001, "x".to_string());
        m.change_target_distance(7, 100, 0);
        assert_eq!(m.effective_target_distance(50), 7);
        // After expiry, override clears, falls back to default (1)
        let _ = m.effective_target_distance(200);
        assert!(m.target_distance_override.is_none());
    }

    #[test]
    fn test_charm_id_get_set() {
        let mut m = Monster::new(0x40000001, "x".to_string());
        assert_eq!(m.get_charm_id(), 0);
        m.set_charm_id(7);
        assert_eq!(m.get_charm_id(), 7);
    }

    #[test]
    fn test_attack_reflect_overrides() {
        let mut m = Monster::new(0x40000001, "x".to_string());
        assert_eq!(m.get_attack_override(), 100);
        m.set_attack_override(150);
        assert_eq!(m.get_attack_override(), 150);
        m.set_reflect_override(-25);
        assert_eq!(m.get_reflect_override(), -25);
    }

    #[test]
    fn test_extra_melee_attack_flag() {
        let mut m = Monster::new(0x40000001, "x".to_string());
        assert!(!m.has_extra_swing());
        m.set_extra_melee_attack(true);
        assert!(m.has_extra_swing());
    }

    #[test]
    fn test_critical_chance_damage_setters() {
        let mut m = Monster::new(0x40000001, "x".to_string());
        assert_eq!(m.get_critical_chance(), 0);
        m.set_critical_chance(15);
        m.set_critical_damage(2000);
        assert_eq!(m.get_critical_chance(), 15);
        assert_eq!(m.get_critical_damage(), 2000);
    }

    #[test]
    fn test_can_drop_loot_default_true() {
        let m = Monster::new(0x40000001, "x".to_string());
        assert!(m.can_drop_loot());
    }

    #[test]
    fn test_chance_to_remove_from_conscience_setter() {
        let mut m = Monster::new(0x40000001, "x".to_string());
        m.set_chance_to_remove_from_conscience(5000);
        assert_eq!(m.get_chance_to_remove_from_conscience(), 5000);
    }

    #[test]
    fn test_hazard_setters() {
        let mut m = Monster::new(0x40000001, "x".to_string());
        m.set_hazard(true);
        m.set_hazard_crit(true);
        m.set_hazard_dodge(true);
        m.set_hazard_damage_boost(true);
        m.set_hazard_defense_boost(true);
        assert!(m.hazard);
        assert!(m.hazard_crit);
        assert!(m.hazard_dodge);
        assert!(m.hazard_damage_boost);
        assert!(m.hazard_defense_boost);
    }

    #[test]
    fn test_get_monster_type_returns_none_for_unknown() {
        assert!(get_monster_type("__not_a_real_monster_type__").is_none());
    }

    #[test]
    fn test_attack_speed_ms_no_spells_default() {
        let mt = MonsterType {
            events: Vec::new(),
            name: "x".into(),
            name_description: "x".into(),
            race: RaceType::Blood,
            experience: 0,
            health: 1,
            health_max: 1,
            speed: 0,
            armor: 0,
            defense: 0,
            run_health: 0,
            light_level: 0,
            light_color: 0,
            target_distance: 1,
            is_hostile: true,
            can_push_items: false,
            can_push_creatures: false,
            is_boss: false,
            is_bosstiary: false,
            attackable: true,
            can_walk: true,
            can_target: true,
            variant: String::new(),
            sounds: Default::default(),
            skull: Skull::None,
            respawn: RespawnType::default(),
            corpse_id: 0,
            change_target_interval_ms: 0,
            change_target_chance: 0,
            target_strategy: TargetStrategyWeights::default(),
            attack_spells: Vec::new(),
            defense_spells: Vec::new(),
            voice_interval_ms: 0,
            voice_chance: 0,
            voices: Vec::new(),
            loot: Vec::new(),
            elements: HashMap::new(),
            damage_immunities: HashSet::new(),
            condition_immunities: HashSet::new(),
            faction: 0,
            enemy_factions: Vec::new(),
            max_summons: 0,
            race_id: 0,
            in_bestiary: false,
            summon_list: Vec::new(),
            static_attack_chance: 95,
            reflect_map: HashMap::new(),
            healing_map: HashMap::new(),
            mitigation: 0.0,
            is_summonable: false,
            is_convinceable: false,
            pushable: false,
            mana_cost: 0,
            can_walk_on_fire: false,
            can_walk_on_energy: false,
            can_walk_on_poison: false,
            bestiary_class: String::new(),
            bestiary_stars: 0,
            bestiary_occurrence: 0,
            bestiary_locations: String::new(),
            bestiary_charm_points: 0,
            crit_chance: 0,
            target_strategy_damage: 0,
            outfit: Default::default(),
            is_preyable: false,
            is_prey_exclusive: false,
            is_illusionable: false,
            is_health_hidden: false,
            is_blockable: false,
            is_forge_creature: false,
            is_familiar: false,
            target_prefer_player: false,
            target_prefer_master: false,
            bestiary_race: 0,
            unlocks: Default::default(),
        };
        assert_eq!(mt.attack_speed_ms(), 2000);
    }

    #[test]
    fn a_changed_type_is_what_everyone_reads() {
        add_monster_type("Changed Rat", |_| ());
        assert!(change_monster_type("CHANGED rat", |kind| kind.experience = 12345));
        assert_eq!(get_monster_type("changed rat").map(|kind| kind.experience), Some(12345));
        assert!(!change_monster_type("no such monster", |_| ()));
    }

    // ─── Fase 9n — additional coverage ───

    fn fresh_monster() -> Monster {
        Monster::new(0x40000099, "__fase_9n_unique_monster__".to_string())
    }

    #[test]
    fn test_target_strategy_weights_only_health() {
        let w = TargetStrategyWeights {
            nearest: 0,
            health: 5,
            damage: 0,
            random: 0,
        };
        for s in 0u64..10 {
            assert_eq!(w.pick_seeded(s), TargetSearchType::Weakest);
        }
    }

    #[test]
    fn test_target_strategy_weights_only_random() {
        let w = TargetStrategyWeights {
            nearest: 0,
            health: 0,
            damage: 0,
            random: 7,
        };
        for s in 0u64..10 {
            assert_eq!(w.pick_seeded(s), TargetSearchType::Random);
        }
    }

    #[test]
    fn test_target_strategy_weights_proportional_buckets() {
        // 7 nearest, 3 health, 0 random → first 7 seeds nearest, next 3 weakest.
        let w = TargetStrategyWeights {
            nearest: 7,
            health: 3,
            damage: 0,
            random: 0,
        };
        for s in 0u64..7 {
            assert_eq!(w.pick_seeded(s), TargetSearchType::Nearest);
        }
        for s in 7u64..10 {
            assert_eq!(w.pick_seeded(s), TargetSearchType::Weakest);
        }
    }

    #[test]
    fn test_in_spawn_range_diagonal_distance() {
        let mut m = fresh_monster();
        m.spawn_position = Position::new(100, 100, 7);
        m.spawn_radius = 3;
        // dx=2, dy=2 → both <= 3 → in range (Chebyshev-style box).
        assert!(m.is_in_spawn_range(&Position::new(102, 102, 7)));
        // dx=4 outside.
        assert!(!m.is_in_spawn_range(&Position::new(104, 100, 7)));
    }

    #[test]
    fn test_apply_drain_body_zero_stage_is_noop() {
        let mut m = fresh_monster();
        m.apply_drain_body_debuff(0, 9999, 0);
        assert_eq!(m.drain_body_debuff, 0);
        assert_eq!(m.drain_body_expires_ms, 0);
    }

    #[test]
    fn test_apply_drain_body_weaker_keeps_strongest() {
        let mut m = fresh_monster();
        m.apply_drain_body_debuff(3, 1000, 0);
        m.apply_drain_body_debuff(1, 5000, 0);
        // Strongest stage wins; expiry takes max.
        assert_eq!(m.drain_body_debuff, 3);
        assert_eq!(m.drain_body_expires_ms, 5000);
    }

    #[test]
    fn test_change_target_distance_within_window() {
        let mut m = fresh_monster();
        m.change_target_distance(5, 1000, 100);
        assert_eq!(m.effective_target_distance(500), 5);
        assert_eq!(m.effective_target_distance(1099), 5);
    }

    #[test]
    fn test_change_target_distance_clears_after_expiry() {
        let mut m = fresh_monster();
        m.change_target_distance(8, 100, 0);
        // Past expiry — falls back to default and clears.
        assert_eq!(m.effective_target_distance(200), 1);
        assert!(m.target_distance_override.is_none());
    }

    #[test]
    fn test_attack_override_default_100() {
        let m = fresh_monster();
        assert_eq!(m.get_attack_override(), 100);
    }

    #[test]
    fn test_reflect_override_default_zero_and_can_be_negative() {
        let mut m = fresh_monster();
        assert_eq!(m.get_reflect_override(), 0);
        m.set_reflect_override(-50);
        assert_eq!(m.get_reflect_override(), -50);
        m.set_reflect_override(i16::MAX);
        assert_eq!(m.get_reflect_override(), i16::MAX);
    }

    #[test]
    fn test_chance_to_remove_from_conscience_default_zero() {
        let m = fresh_monster();
        assert_eq!(m.get_chance_to_remove_from_conscience(), 0);
    }

    #[test]
    fn test_get_attack_multiplier_normal() {
        let m = fresh_monster();
        assert!((m.attack_multiplier() - 1.0).abs() < 1e-6);
    }

    #[test]
    fn test_get_defense_multiplier_unknown_classification() {
        let mut m = fresh_monster();
        m.forge_classification = 99; // unknown
        assert!((m.defense_multiplier() - 1.0).abs() < 1e-6);
        assert!((m.attack_multiplier() - 1.0).abs() < 1e-6);
    }

    #[test]
    fn test_extra_melee_attack_default_false() {
        let m = fresh_monster();
        assert!(!m.has_extra_swing());
    }

    #[test]
    fn test_set_extra_melee_attack_toggles() {
        let mut m = fresh_monster();
        m.set_extra_melee_attack(true);
        assert!(m.has_extra_swing());
        m.set_extra_melee_attack(false);
        assert!(!m.has_extra_swing());
    }

    #[test]
    fn test_critical_chance_max_u16() {
        let mut m = fresh_monster();
        m.set_critical_chance(u16::MAX);
        assert_eq!(m.get_critical_chance(), u16::MAX);
    }

    #[test]
    fn test_critical_damage_max_u16() {
        let mut m = fresh_monster();
        m.set_critical_damage(u16::MAX);
        assert_eq!(m.get_critical_damage(), u16::MAX);
    }

    #[test]
    fn test_can_drop_loot_can_be_disabled() {
        let mut m = fresh_monster();
        m.can_drop_loot = false;
        assert!(!m.can_drop_loot());
    }

    #[test]
    fn test_chance_to_remove_max_u16() {
        let mut m = fresh_monster();
        m.set_chance_to_remove_from_conscience(u16::MAX);
        assert_eq!(m.get_chance_to_remove_from_conscience(), u16::MAX);
    }

    #[test]
    fn test_set_charm_id_zero_clears() {
        let mut m = fresh_monster();
        m.set_charm_id(5);
        assert_eq!(m.get_charm_id(), 5);
        m.set_charm_id(0);
        assert_eq!(m.get_charm_id(), 0);
    }

    #[test]
    fn test_hazard_setters_independent() {
        let mut m = fresh_monster();
        m.set_hazard(true);
        assert!(m.hazard);
        assert!(!m.hazard_crit);
        assert!(!m.hazard_dodge);
        m.set_hazard_crit(true);
        m.set_hazard(false);
        assert!(m.hazard_crit);
        assert!(!m.hazard);
    }

    #[test]
    fn test_unknown_type_is_hostile_default_true() {
        // Sem MonsterType registrado, fallback `is_hostile() = true`.
        let m = fresh_monster();
        assert!(m.is_hostile());
    }

    #[test]
    fn test_unknown_type_is_boss_default_false() {
        let m = fresh_monster();
        assert!(!m.is_boss());
    }

    #[test]
    fn test_unknown_type_target_distance_default_one() {
        let m = fresh_monster();
        assert_eq!(m.target_distance(), 1);
    }

    #[test]
    fn test_unknown_type_get_race_id_zero() {
        let m = fresh_monster();
        assert_eq!(m.get_race_id(), 0);
    }

    #[test]
    fn test_unknown_type_get_faction_zero() {
        let m = fresh_monster();
        assert_eq!(m.get_faction(), 0);
        assert!(!m.has_faction());
        assert!(!m.is_enemy_faction(99));
    }

    #[test]
    fn test_unknown_type_is_immune_to_false() {
        let m = fresh_monster();
        assert!(!m.is_immune_to(CombatType::FireDamage));
    }

    #[test]
    fn test_unknown_type_get_element_resistance_zero() {
        let m = fresh_monster();
        assert_eq!(m.get_element_resistance(CombatType::IceDamage), 0);
    }

    #[test]
    fn flags_a_monster_does_not_list_keep_the_usual_value() {
        let lua = mlua::Lua::new();
        let table = lua
            .load("return { flags = { hostile = true, canWalkOnFire = false, isBlockable = true } }")
            .eval()
            .unwrap();
        let kind = parse_monster_type("Plain Rat", &table);
        assert!(kind.can_walk && kind.can_target && kind.attackable && kind.pushable);
        assert!(kind.is_preyable && kind.is_forge_creature && kind.can_walk_on_energy);
        assert!(kind.is_blockable && !kind.can_walk_on_fire);
        assert!(!kind.is_illusionable && !kind.is_boss && !kind.is_health_hidden);
    }

    #[test]
    fn test_unknown_type_can_walk_on_field_false() {
        let m = fresh_monster();
        assert!(!m.can_walk_on_field(CombatType::FireDamage));
    }

    #[test]
    fn test_unknown_type_is_pushable_default_false() {
        // Audit fix: unknown type → must NOT be pushable (matches C++
        // monster.cpp:222 `m_monsterType->info.pushable && baseSpeed != 0`,
        // where missing the type would prevent push).
        let m = fresh_monster();
        assert!(!m.is_pushable());
    }

    #[test]
    fn test_fiendish_monster_not_pushable() {
        let mut m = fresh_monster();
        m.forge_classification = 2;
        assert!(!m.is_pushable());
    }

    #[test]
    fn test_influenced_monster_not_pushable() {
        let mut m = fresh_monster();
        m.forge_classification = 1;
        assert!(!m.is_pushable());
    }

    #[test]
    fn test_unknown_type_is_fleeing_false() {
        // Unknown type → run_health = 0 fallback → never fleeing.
        let m = fresh_monster();
        assert!(!m.is_fleeing(0));
        assert!(!m.is_fleeing(1));
    }

    // ─── MonsterSpell helpers ───

    #[test]
    fn test_summon_block_clone_preserves_fields() {
        let s = SummonBlock {
            name: "demon".into(),
            interval_ms: 1500,
            chance: 25,
            max_count: 3,
        };
        let s2 = s.clone();
        assert_eq!(s2.name, "demon");
        assert_eq!(s2.interval_ms, 1500);
        assert_eq!(s2.chance, 25);
        assert_eq!(s2.max_count, 3);
    }

    #[test]
    fn test_get_monster_type_case_insensitive_lookup() {
        // No real registry here, just confirm the lookup function returns None
        // when no such name exists in any case.
        assert!(get_monster_type("NONEXISTENT").is_none());
        assert!(get_monster_type("nonexistent").is_none());
        assert!(get_monster_type("NonExistent").is_none());
    }

    #[test]
    fn test_target_strategy_weights_default_pick_zero() {
        let w = TargetStrategyWeights::default();
        // Default = all zero → returns Nearest.
        assert_eq!(w.pick_seeded(u64::MAX), TargetSearchType::Nearest);
    }

    // ─── Audit fixes (monster+npc audit) ───

    #[test]
    fn test_is_pushable_returns_false_when_monster_type_missing() {
        // No registered MonsterType → must NOT be pushable (safer default,
        // matches C++ where dereferencing a missing type would not allow push).
        let m = Monster::new(0x40000999, "__missing_audit_type__".to_string());
        assert!(!m.is_pushable());
    }

    #[test]
    fn test_is_boss_runtime_override() {
        // Without registered MonsterType, static is_boss is false.
        let mut m = Monster::new(0x40000888, "__no_type_for_boss_test__".to_string());
        assert!(!m.is_boss());
        // Promoting via runtime flag must elevate to boss semantics.
        m.set_reward_boss(true);
        assert!(m.is_boss());
        assert!(m.is_reward_boss_override());
        // Boss is never pushable.
        assert!(!m.is_pushable());
        // Clearing the runtime flag drops back to static behaviour.
        m.set_reward_boss(false);
        assert!(!m.is_boss());
    }

}

pub fn extract_monster_types(lua: &mlua::Lua) -> FxHashMap<String, MonsterType> {
    let Ok(registry) = lua.globals().get::<mlua::Table>("__monsterTypes") else {
        return FxHashMap::default();
    };

    let mut types = FxHashMap::default();
    for pair in registry.pairs::<String, mlua::Table>() {
        let Ok((name, table)) = pair else { continue };
        types.insert(name.to_lowercase(), parse_monster_type(&name, &table));
    }

    types
}

fn parse_monster_type(name: &str, table: &mlua::Table) -> MonsterType {
    let flags = table.get::<mlua::Table>("flags").ok();
    let defenses = table.get::<mlua::Table>("defenses").ok();
    let light = table.get::<mlua::Table>("light").ok();
    let change_target = table.get::<mlua::Table>("changeTarget").ok();
    let strategy = table.get::<mlua::Table>("strategiesTarget").ok();
    let voices = table.get::<mlua::Table>("voices").ok();
    let bestiary = table.get::<mlua::Table>("Bestiary").ok();
    let bosstiary = table.get::<mlua::Table>("bosstiary").ok();
    // `get::<bool>` reads a missing key as false, hence the `Option`.
    let flag = |name: &str, usual: bool| {
        let value = flags.as_ref().and_then(|flags| flags.get::<Option<bool>>(name).ok());
        value.flatten().unwrap_or(usual)
    };
    let mitigation = [&defenses, &flags]
        .into_iter()
        .flatten()
        .find_map(|table| table.get::<f32>("mitigation").ok());

    MonsterType {
        events: table
            .get::<mlua::Table>("events")
            .map(|events| events.sequence_values::<String>().flatten().collect())
            .unwrap_or_default(),
        name: table
            .get::<String>("name")
            .or_else(|_| table.get::<String>("_name"))
            .unwrap_or_else(|_| name.to_string()),
        name_description: table
            .get::<String>("description")
            .unwrap_or_else(|_| format!("a {}", name.to_lowercase())),
        race: parse_race_type(table.get::<String>("race").ok().as_deref()),
        experience: table.get::<u64>("experience").unwrap_or(0),
        health: table
            .get::<i32>("health")
            .or_else(|_| table.get::<i32>("maxHealth"))
            .unwrap_or(100),
        health_max: table
            .get::<i32>("maxHealth")
            .or_else(|_| table.get::<i32>("health"))
            .unwrap_or(100),
        speed: table.get::<u16>("speed").unwrap_or(200),
        armor: defenses
            .as_ref()
            .and_then(|inner| inner.get::<i16>("armor").ok())
            .unwrap_or(0),
        defense: defenses
            .as_ref()
            .and_then(|inner| inner.get::<i16>("defense").ok())
            .unwrap_or(0),
        run_health: flags
            .as_ref()
            .and_then(|inner| inner.get::<i32>("runHealth").ok())
            .unwrap_or(0),
        light_level: light
            .as_ref()
            .and_then(|inner| inner.get::<u8>("level").ok())
            .unwrap_or(0),
        light_color: light
            .as_ref()
            .and_then(|inner| inner.get::<u8>("color").ok())
            .unwrap_or(0),
        target_distance: flags
            .as_ref()
            .and_then(|inner| inner.get::<u8>("targetDistance").ok())
            .unwrap_or(1),
        is_hostile: flag("hostile", true),
        can_push_items: flag("canPushItems", false),
        can_push_creatures: flag("canPushCreatures", false),
        is_boss: flag("rewardBoss", false),
        is_bosstiary: bosstiary.is_some(),
        respawn: table.get::<mlua::Table>("respawnType").map_or_else(
            |_| RespawnType::default(),
            |respawn| RespawnType {
                period: respawn.get("period").unwrap_or(0),
                underground: respawn.get("underground").unwrap_or(false),
            },
        ),
        attackable: flag("attackable", true),
        can_walk: flag("canWalk", true),
        can_target: flag("canTarget", true),
        variant: table.get("variant").unwrap_or_default(),
        skull: table.get("skull").map_or(Skull::None, |skull| read_skull(&skull)),
        sounds: table.get::<mlua::Table>("sounds").map_or_else(
            |_| MonsterSounds::default(),
            |sounds| MonsterSounds {
                interval_ms: sounds.get("ticks").unwrap_or(0),
                chance: sounds.get("chance").unwrap_or(0),
                ids: sounds.get("ids").unwrap_or_default(),
                death: sounds.get("death").unwrap_or(0),
            },
        ),
        corpse_id: table.get::<u16>("corpse").unwrap_or(0),
        change_target_interval_ms: change_target
            .as_ref()
            .and_then(|inner| inner.get::<u32>("interval").ok())
            .unwrap_or(0),
        change_target_chance: change_target
            .as_ref()
            .and_then(|inner| inner.get::<u8>("chance").ok())
            .unwrap_or(0),
        target_strategy: TargetStrategyWeights {
            nearest: strategy
                .as_ref()
                .and_then(|inner| inner.get::<u8>("nearest").ok())
                .unwrap_or(100),
            health: strategy
                .as_ref()
                .and_then(|inner| inner.get::<u8>("health").ok())
                .unwrap_or(0),
            // C++ MonsterType parser le `damage` da targetStrategies table
            // (datapack lua: e.g. monster.targetStrategies = {damage=100,
            // nearest=0, health=0, random=0} para bosses tank-on-damage).
            damage: strategy
                .as_ref()
                .and_then(|inner| inner.get::<u8>("damage").ok())
                .unwrap_or(0),
            random: strategy
                .as_ref()
                .and_then(|inner| inner.get::<u8>("random").ok())
                .unwrap_or(0),
        },
        attack_spells: spells_of(table.get("attacks").ok()),
        defense_spells: spells_of(defenses),
        voice_interval_ms: voices
            .as_ref()
            .and_then(|inner| inner.get::<u32>("interval").ok())
            .unwrap_or(0),
        voice_chance: voices
            .as_ref()
            .and_then(|inner| inner.get::<u8>("chance").ok())
            .unwrap_or(0),
        voices: parse_voices(voices),
        loot: parse_loot(table.get::<mlua::Table>("loot").ok()),
        elements: parse_elements(table.get::<mlua::Table>("elements").ok()),
        damage_immunities: parse_immunities(table, "combat", damage_immunity),
        condition_immunities: parse_immunities(table, "condition", condition_immunity),
        faction: flags
            .as_ref()
            .and_then(|inner| inner.get::<u8>("faction").ok())
            .unwrap_or(0),
        enemy_factions: parse_enemy_factions(
            flags
                .as_ref()
                .and_then(|inner| inner.get::<mlua::Table>("enemyFactions").ok()),
        ),
        max_summons: flags
            .as_ref()
            .and_then(|inner| inner.get::<u8>("maxSummons").ok())
            .unwrap_or(0),
        in_bestiary: table.get::<u16>("raceId").is_ok(),
        race_id: table
            .get::<u16>("raceid")
            .or_else(|_| table.get::<u16>("raceId"))
            .ok()
            .or_else(|| bosstiary.as_ref()?.get::<u16>("bossRaceId").ok())
            .unwrap_or(0),
        summon_list: parse_summon_list(table.get::<mlua::Table>("summons").ok()),
        static_attack_chance: flags
            .as_ref()
            .and_then(|inner| inner.get::<u8>("staticAttackChance").ok())
            .unwrap_or(95),
        reflect_map: {
            let most = crate::game::rates::max_damage_reflection();
            let mut reflects = parse_percents(table, "reflects");
            reflects.values_mut().for_each(|percent| *percent = (*percent).min(most));
            reflects
        },
        healing_map: parse_percents(table, "heals"),
        mitigation: mitigation.unwrap_or(0.0),
        is_summonable: flag("summonable", false),
        is_convinceable: flag("convinceable", false),
        pushable: flag("pushable", true),
        mana_cost: table.get::<u32>("manaCost").unwrap_or(0),
        can_walk_on_fire: flag("canWalkOnFire", true),
        can_walk_on_energy: flag("canWalkOnEnergy", true),
        can_walk_on_poison: flag("canWalkOnPoison", true),
        // Bestiary data: Lua monster scripts use a nested `Bestiary = { class, Stars, ... }` table.
        // Read the nested table once for all bestiary fields.
        // Fall back to flat field names for legacy compatibility.
        bestiary_class: bestiary.as_ref()
            .and_then(|b| b.get::<String>("class").ok())
            .or_else(|| table.get::<String>("bestiaryClass").ok())
            .unwrap_or_default(),
        bestiary_stars: bestiary.as_ref()
            .and_then(|b| b.get::<u8>("Stars").ok())
            .or_else(|| table.get::<u8>("bestiaryStars").ok())
            .unwrap_or(0),
        bestiary_occurrence: bestiary.as_ref()
            .and_then(|b| b.get::<u8>("Occurrence").ok())
            .or_else(|| table.get::<u8>("bestiaryOccurrence").ok())
            .unwrap_or(0),
        bestiary_locations: bestiary.as_ref()
            .and_then(|b| b.get::<String>("Locations").ok())
            .or_else(|| table.get::<String>("bestiaryLocations").ok())
            .unwrap_or_default(),
        bestiary_charm_points: bestiary.as_ref()
            .and_then(|b| b.get::<u16>("CharmsPoints").ok())
            .or_else(|| table.get::<u16>("bestiaryCharmsPoints").ok())
            .unwrap_or(0),

        // ── Extended flags ──
        crit_chance: flags
            .as_ref()
            .and_then(|inner| inner.get::<u16>("critChance").ok())
            .unwrap_or(0),
        target_strategy_damage: strategy
            .as_ref()
            .and_then(|inner| inner.get::<u8>("damage").ok())
            .unwrap_or(0),
        outfit: parse_outfit(table),
        is_preyable: flag("isPreyable", true),
        is_prey_exclusive: flag("isPreyExclusive", false),
        is_illusionable: flag("illusionable", false),
        is_health_hidden: flag("healthHidden", false),
        is_blockable: flag("isBlockable", false),
        is_forge_creature: flag("isForgeCreature", true),
        is_familiar: flag("familiar", false),
        target_prefer_player: flag("targetPreferPlayer", false),
        target_prefer_master: flag("targetPreferMaster", false),
        bestiary_race: bestiary.as_ref()
            .and_then(|b| b.get::<u8>("race").ok())
            .unwrap_or(0),
        unlocks: {
            let kills = |key: &str| {
                bestiary.as_ref().and_then(|b| b.get::<u16>(key).ok()).unwrap_or(0)
            };
            BestiaryUnlocks {
                first: kills("FirstUnlock"),
                second: kills("SecondUnlock"),
                to_kill: kills("toKill"),
                boss: bosstiary
                    .as_ref()
                    .and_then(|b| b.get::<u8>("bossRace").ok())
                    .and_then(BossRarity::from_u8),
            }
        },
    }
}

fn parse_race_type(value: Option<&str>) -> RaceType {
    match value.unwrap_or("").to_ascii_lowercase().as_str() {
        "venom" => RaceType::Venom,
        "blood" => RaceType::Blood,
        "undead" => RaceType::Undead,
        "fire" => RaceType::Fire,
        "energy" => RaceType::Energy,
        "ink" => RaceType::Ink,
        "chocolate" => RaceType::Chocolate,
        "candy" => RaceType::Candy,
        _ => RaceType::None,
    }
}

fn parse_outfit(table: &mlua::Table) -> Outfit {
    let Ok(outfit) = table.get::<mlua::Table>("outfit") else {
        return Outfit::default();
    };
    let part = |key| outfit.get::<u8>(key).unwrap_or(0);
    Outfit {
        look_type: outfit.get("lookType").unwrap_or(0),
        look_type_ex: outfit.get("lookTypeEx").unwrap_or(0),
        look_head: part("lookHead"),
        look_body: part("lookBody"),
        look_legs: part("lookLegs"),
        look_feet: part("lookFeet"),
        look_addons: part("lookAddons"),
        ..Outfit::default()
    }
}

fn parse_loot(table: Option<mlua::Table>) -> Vec<LootEntry> {
    let Some(table) = table else {
        return Vec::new();
    };

    let mut entries = Vec::new();
    for item in table.sequence_values::<mlua::Table>() {
        let Ok(entry) = item else { continue };
        let item_id = if let Ok(id) = entry.get::<u16>("id") {
            id
        } else if let Ok(name) = entry.get::<String>("name") {
            get_item_id_by_name(&name).unwrap_or(0)
        } else {
            0
        };

        if item_id == 0 {
            continue;
        }

        let charges = get_item_type(item_id).map_or(0, |item| i32::from(item.charges));
        entries.push(LootEntry {
            item_id,
            name: entry.get::<String>("name").unwrap_or_default(),
            count_min: entry.get::<u16>("minCount").unwrap_or(1),
            count_max: entry.get::<u16>("maxCount").unwrap_or(1).max(1),
            chance: entry.get::<u32>("chance").unwrap_or(0),
            sub_type: entry
                .get::<i32>("subType")
                .or_else(|_| entry.get::<i32>("charges"))
                .unwrap_or(if charges > 1 { charges } else { -1 }),
            action_id: entry
                .get::<i32>("aid")
                .or_else(|_| entry.get::<i32>("actionId"))
                .unwrap_or(0),
            text: entry
                .get::<String>("text")
                .or_else(|_| entry.get::<String>("description"))
                .unwrap_or_default(),
            unique: entry.get::<bool>("unique").unwrap_or(false),
            children: parse_loot(entry.get::<mlua::Table>("child").ok()),
        });
    }

    entries
}

fn parse_elements(table: Option<mlua::Table>) -> HashMap<CombatType, i16> {
    let Some(table) = table else {
        return HashMap::new();
    };

    let mut elements = HashMap::new();
    for entry in table.sequence_values::<mlua::Table>() {
        let Ok(element) = entry else { continue };
        let combat_type = element.get("type").map_or(CombatType::PhysicalDamage, combat_type);
        elements.insert(combat_type, element.get::<i16>("percent").unwrap_or(0));
    }

    elements
}

/// A skull by its number or its name (C++ `getSkullType`).
pub fn read_skull(value: &mlua::Value) -> Skull {
    let name = match value {
        mlua::Value::Integer(value) => return Skull::from_u8(*value as u8),
        mlua::Value::Number(value) => return Skull::from_u8(*value as u8),
        mlua::Value::String(name) => name.to_string_lossy().to_lowercase(),
        _ => return Skull::None,
    };
    const NAMES: [&str; 7] = ["none", "yellow", "green", "white", "red", "black", "orange"];
    let index = NAMES.iter().position(|known| *known == name);
    Skull::from_u8(index.unwrap_or(0) as u8)
}

/// `reflects` and `heals`: the percent of each element.
fn parse_percents(monster: &mlua::Table, name: &str) -> HashMap<CombatType, i32> {
    let Ok(table) = monster.get::<mlua::Table>(name) else {
        return HashMap::new();
    };
    let entries = table.sequence_values::<mlua::Table>().flatten();
    entries
        .filter_map(|entry| {
            Some((combat_type(entry.get("type").ok()?), entry.get("percent").ok()?))
        })
        .collect()
}

/// `immunities` of the monster table: the names marked as `combat` or
/// `condition` (C++ `combatImmunities` and `conditionImmunities`).
fn parse_immunities<T: Eq + std::hash::Hash>(
    monster: &mlua::Table,
    mark: &str,
    read: fn(&str) -> Option<T>,
) -> HashSet<T> {
    let Ok(table) = monster.get::<mlua::Table>("immunities") else {
        return HashSet::new();
    };
    table
        .sequence_values::<mlua::Table>()
        .flatten()
        .filter(|entry| entry.get::<bool>(mark).unwrap_or(false))
        .filter_map(|entry| {
            let name = entry.get::<String>("type").ok()?;
            let immunity = read(&name);
            if immunity.is_none() {
                tracing::warn!("Unknown {mark} immunity: {name}");
            }
            immunity
        })
        .collect()
}

pub fn damage_immunity(name: &str) -> Option<CombatType> {
    Some(match name {
        "physical" => CombatType::PhysicalDamage,
        "energy" => CombatType::EnergyDamage,
        "fire" => CombatType::FireDamage,
        "poison" | "earth" => CombatType::EarthDamage,
        "drown" => CombatType::DrownDamage,
        "ice" => CombatType::IceDamage,
        "holy" => CombatType::HolyDamage,
        "death" => CombatType::DeathDamage,
        "lifedrain" => CombatType::LifeDrain,
        "manadrain" => CombatType::ManaDrain,
        "agony" => CombatType::AgonyDamage,
        "neutral" => CombatType::NeutralDamage,
        _ => return None,
    })
}

pub fn condition_immunity(name: &str) -> Option<ConditionType> {
    Some(match name {
        "physical" | "bleed" => ConditionType::Bleeding,
        "energy" => ConditionType::Energy,
        "fire" => ConditionType::Fire,
        "poison" | "earth" => ConditionType::Poison,
        "agony" => ConditionType::Agony,
        "drown" => ConditionType::Drown,
        "ice" => ConditionType::Freeze,
        "holy" => ConditionType::Dazzled,
        "death" => ConditionType::Cursed,
        "paralyze" => ConditionType::Paralyze,
        "outfit" => ConditionType::Outfit,
        "drunk" => ConditionType::Drunk,
        "invisible" | "invisibility" => ConditionType::Invisible,
        _ => return None,
    })
}

fn parse_summon_list(table: Option<mlua::Table>) -> Vec<SummonBlock> {
    let Some(table) = table else {
        return Vec::new();
    };
    let mut summons = Vec::new();
    for entry in table.sequence_values::<mlua::Table>() {
        let Ok(s) = entry else { continue };
        let name = s.get::<String>("name").unwrap_or_default();
        if name.is_empty() {
            continue;
        }
        summons.push(SummonBlock {
            name,
            interval_ms: s.get::<u32>("interval").unwrap_or(2000),
            chance: s.get::<u8>("chance").unwrap_or(100),
            max_count: s.get::<u8>("count").unwrap_or(1),
        });
    }
    summons
}

fn parse_enemy_factions(table: Option<mlua::Table>) -> Vec<u8> {
    let Some(table) = table else {
        return Vec::new();
    };
    table
        .sequence_values::<u8>()
        .filter_map(|v| v.ok())
        .collect()
}

fn parse_voices(table: Option<mlua::Table>) -> Vec<MonsterVoice> {
    let Some(table) = table else {
        return Vec::new();
    };

    let mut voices = Vec::new();
    for entry in table.sequence_values::<mlua::Table>() {
        let Ok(voice) = entry else { continue };
        let Ok(text) = voice.get::<String>("text") else {
            continue;
        };

        voices.push(MonsterVoice {
            text,
            yell: voice.get::<bool>("yell").unwrap_or(false),
        });
    }

    voices
}
