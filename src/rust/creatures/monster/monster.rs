//! Monster struct and runtime monster type data.
//!
//! Maps to C++ `src/creatures/monsters/monster.hpp`.

use crate::enums::combat::{CombatType, ConditionType as LegacyConditionType};
use crate::enums::creature::RaceType;
use crate::game::condition_system::ConditionType;
use crate::items::item_type::get_item_id_by_name;
use crate::utils::definitions::CreatureId;
use rand::Rng;
use std::collections::HashMap;
use std::sync::{OnceLock, RwLock};

/// Global monster type registry (loaded from Lua monster definitions).
pub static MONSTER_TYPES: OnceLock<HashMap<String, MonsterType>> = OnceLock::new();

/// Runtime mutable overrides for MonsterType. Scripts can modify monster types at
/// runtime (e.g. `mt:health(new_max)`) — the override layer stores those changes
/// without having to make MONSTER_TYPES writable. Lookups consult this first.
///
/// Key: lowercase monster type name. Value: field overrides.
pub static MONSTER_TYPE_OVERRIDES: OnceLock<RwLock<HashMap<String, MonsterTypeOverride>>> =
    OnceLock::new();

#[derive(Debug, Default, Clone)]
pub struct MonsterTypeOverride {
    pub name_description: Option<String>,
    pub race: Option<RaceType>,
    pub experience: Option<u64>,
    pub health_max: Option<i32>,
    pub speed: Option<u16>,
    pub corpse_id: Option<u16>,
    pub race_id: Option<u16>,
    pub armor: Option<i16>,
    pub defense: Option<i16>,
    pub run_health: Option<i32>,
    pub target_distance: Option<u8>,
    pub static_attack_chance: Option<u8>,
    pub mana_cost: Option<u32>,
    pub mitigation: Option<f32>,
    pub max_summons: Option<u8>,
    pub is_hostile: Option<bool>,
    pub is_boss: Option<bool>,
    pub is_pushable: Option<bool>,
    pub can_push_items: Option<bool>,
    pub can_push_creatures: Option<bool>,
    pub is_health_hidden: Option<bool>,
    pub is_summonable: Option<bool>,
    pub is_convinceable: Option<bool>,
    pub is_attackable: Option<bool>,
    pub is_illusionable: Option<bool>,
    pub is_preyable: Option<bool>,
    pub is_prey_exclusive: Option<bool>,
    pub is_blockable: Option<bool>,
    pub is_forge_creature: Option<bool>,
    pub is_familiar: Option<bool>,
    pub target_prefer_player: Option<bool>,
    pub target_prefer_master: Option<bool>,
    pub can_walk_on_fire: Option<bool>,
    pub can_walk_on_energy: Option<bool>,
    pub can_walk_on_poison: Option<bool>,
    pub crit_chance: Option<u16>,
    pub change_target_interval_ms: Option<u32>,
    pub change_target_chance: Option<u8>,
    pub voice_interval_ms: Option<u32>,
    pub voice_chance: Option<u8>,
    pub faction: Option<u8>,
    pub bestiary_class: Option<String>,
    pub bestiary_stars: Option<u8>,
    pub bestiary_occurrence: Option<u8>,
    pub bestiary_locations: Option<String>,
    pub bestiary_charm_points: Option<u16>,
    pub bestiary_race: Option<u8>,
    pub added_loot: Vec<LootEntry>,
    pub added_attack_spells: Vec<MonsterSpell>,
    pub added_defense_spells: Vec<MonsterSpell>,
    pub added_voices: Vec<MonsterVoice>,
    pub added_summons: Vec<SummonBlock>,
    pub added_elements: Vec<(CombatType, i16)>,
    pub added_reflects: Vec<(CombatType, i32)>,
    pub added_healings: Vec<(CombatType, i32)>,
    pub added_immunities: Vec<CombatType>,
    pub registered: bool,
}

fn overrides_map() -> &'static RwLock<HashMap<String, MonsterTypeOverride>> {
    MONSTER_TYPE_OVERRIDES.get_or_init(|| RwLock::new(HashMap::new()))
}

/// Apply a mutation to a monster type override entry (creates if absent).
pub fn with_monster_type_override_mut<F, R>(name: &str, f: F) -> R
where
    F: FnOnce(&mut MonsterTypeOverride) -> R,
{
    let key = name.to_ascii_lowercase();
    let map = overrides_map();
    let mut guard = match map.write() {
        Ok(g) => g,
        Err(poisoned) => poisoned.into_inner(),
    };
    let entry = guard.entry(key).or_default();
    f(entry)
}

/// Inspect a monster type override entry (returns None if no override set).
pub fn with_monster_type_override<F, R>(name: &str, f: F) -> Option<R>
where
    F: FnOnce(&MonsterTypeOverride) -> R,
{
    let key = name.to_ascii_lowercase();
    let map = overrides_map();
    let guard = map.read().ok()?;
    guard.get(&key).map(f)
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

#[derive(Debug, Clone, Copy)]
pub struct MonsterConditionSpec {
    pub condition_type: ConditionType,
    pub total_damage: i32,
    pub tick_interval_ms: u32,
}

#[derive(Debug, Clone)]
pub struct MonsterSpell {
    pub name: String,
    pub interval_ms: u32,
    pub chance: u8,
    pub combat_type: CombatType,
    pub min_damage: i32,
    pub max_damage: i32,
    pub range: u8,
    pub radius: u8,
    pub length: u8,
    pub spread: u8,
    pub target: bool,
    pub shoot_effect: u16,
    pub effect: u16,
    pub speed_change: i16,
    pub duration_ms: u32,
    pub condition: Option<MonsterConditionSpec>,
}

impl MonsterSpell {
    pub fn is_melee(&self) -> bool {
        self.name.eq_ignore_ascii_case("melee")
    }

    pub fn is_healing(&self) -> bool {
        self.combat_type == CombatType::Healing
    }

    pub fn is_speed(&self) -> bool {
        self.name.eq_ignore_ascii_case("speed") || self.speed_change != 0
    }

    pub fn has_direct_damage(&self) -> bool {
        self.min_damage != 0 || self.max_damage != 0
    }

    pub fn is_offensive(&self) -> bool {
        self.has_direct_damage()
            || self.condition.is_some()
            || (self.is_speed() && self.target)
            || self.name.eq_ignore_ascii_case("firefield")
            || self.name.eq_ignore_ascii_case("poisonfield")
            || self.name.eq_ignore_ascii_case("energyfield")
    }

    pub fn is_supportive(&self) -> bool {
        self.is_healing() || (self.is_speed() && !self.target)
    }

    pub fn effective_range(&self) -> u8 {
        if self.range > 0 {
            self.range
        } else if self.is_melee() {
            1
        } else if self.length > 0 {
            self.length
        } else if self.radius > 0 {
            self.radius
        } else {
            1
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
#[derive(Debug, Clone)]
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
    pub respawn_type: u8,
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
    pub faction: u8,
    pub enemy_factions: Vec<u8>,
    pub max_summons: u8,

    // ── P0 fields (C++ MonsterInfo) ──
    /// Race ID for bestiary classification (C++ raceid).
    pub race_id: u16,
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
    /// Bestiary race category (C++ BestiaryInfo::raceId / typed enum).
    pub bestiary_race: u8,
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

/// Loot drop entry.
#[derive(Debug, Clone)]
pub struct LootEntry {
    pub item_id: u16,
    pub count_max: u16,
    pub chance: u32,
    pub sub_type: i32,
}

/// Monster instance (extends Creature via creature_id reference).
#[derive(Debug, Clone)]
pub struct Monster {
    pub creature_id: CreatureId,
    pub type_name: String,
    pub spawn_position: crate::utils::definitions::Position,
    pub respawn_time: u32,
    pub is_idle: bool,
    pub target_ticks: u32,
    pub target_change_ticks: u32,
    pub defense_ticks: u32,
    pub last_target_tick: u64,
    pub last_path_tick: u64,
    pub last_voice_tick: u64,
    pub attack_cooldowns: Vec<u64>,
    pub defense_cooldowns: Vec<u64>,

    // ── Spawn / despawn (C++ SpawnMonster fields) ──
    pub spawn_radius: u16,
    pub despawn_radius: u16,
    pub despawn_range: u8,

    // ── Forge system (C++ Monster forge fields) ──
    pub is_forge_monster: bool,
    pub forge_classification: u8, // 0=none, 1=influenced, 2=fiendish
    pub forge_stack: u16,

    // ── Faction system (C++ Monster faction) ──
    pub faction: u8,

    // ── Challenge (taunt) tracking ──
    pub challenged_by: Option<CreatureId>,

    // ── Death tracking ──
    pub is_dead: bool,

    pub extra_melee_attack: bool,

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

    // ── Storage values (per-monster instance, used by Lua scripts) ──
    pub storage: HashMap<i32, i32>,

    // ── Registered events (C++ Monster::m_scriptNames) ──
    pub registered_events: Vec<String>,

    // ── Soul Pit stack (per-monster instance; C++ Monster::soulPitStack) ──
    pub soul_pit_stack: u8,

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
    // Rationale: Canary bounds script adds via master-linkage + summon
    // caps. The Rust `Game.createMonster` path sets neither, so orphaned
    // adds accumulated unbounded (soak 2026-05-15: 87k→108k creatures over
    // 7h with 600 bots → monster_ai density blowup → tick 6ms→1200ms).
    // `idle_despawn_since` records the tick the orphan first observed zero
    // players in spectator range; once that exceeds the grace window it is
    // removed. Reset to `None` the moment any player re-enters range.
    pub from_spawn: bool,
    pub idle_despawn_since: Option<u64>,
}

impl Monster {
    pub fn new(creature_id: CreatureId, type_name: String) -> Self {
        let (attack_len, defense_len, attack_ticks) = get_monster_type(&type_name)
            .map(|monster_type| {
                (
                    monster_type.attack_spells.len(),
                    monster_type.defense_spells.len(),
                    monster_type.attack_speed_ms(),
                )
            })
            .unwrap_or((0, 0, 2000));

        Self {
            creature_id,
            type_name,
            spawn_position: crate::utils::definitions::Position::default(),
            respawn_time: 60,
            is_idle: true,
            target_ticks: attack_ticks,
            target_change_ticks: 0,
            defense_ticks: 0,
            last_target_tick: 0,
            last_path_tick: 0,
            last_voice_tick: 0,
            attack_cooldowns: vec![0; attack_len],
            defense_cooldowns: vec![0; defense_len],
            spawn_radius: 0,
            despawn_radius: 50,
            despawn_range: 2,
            is_forge_monster: false,
            forge_classification: 0,
            forge_stack: 0,
            faction: 0,
            challenged_by: None,
            is_dead: false,
            extra_melee_attack: false,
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
            storage: HashMap::new(),
            registered_events: Vec::new(),
            soul_pit_stack: 0,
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

    /// Append a runtime attack spell (C++ Monster::addAttackSpell).
    pub fn add_runtime_attack_spell(&mut self, spell: MonsterSpell) {
        self.attack_cooldowns.push(0);
        self.runtime_attack_spells.push(spell);
    }

    /// Append a runtime defense spell (C++ Monster::addDefenseSpell).
    pub fn add_runtime_defense_spell(&mut self, spell: MonsterSpell) {
        self.defense_cooldowns.push(0);
        self.runtime_defense_spells.push(spell);
    }

    pub fn get_soul_pit_stack(&self) -> u8 {
        self.soul_pit_stack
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

    /// Check if this monster is immune to a combat type based on its element resistances.
    /// C++ Monster::isImmune(CombatType_t) — immune if elements[type] >= 100.
    pub fn is_immune_to(&self, combat_type: CombatType) -> bool {
        get_monster_type(&self.type_name)
            .and_then(|mt| mt.elements.get(&combat_type))
            .map_or(false, |&percent| percent >= 100)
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

    /// Get the attack speed multiplier from forge classification.
    /// Influenced: 1.1x, Fiendish: 1.3x, Normal: 1.0x.
    pub fn get_attack_multiplier(&self) -> f32 {
        match self.forge_classification {
            1 => 1.1, // Influenced
            2 => 1.3, // Fiendish
            _ => 1.0,
        }
    }

    /// Get the defense multiplier from forge classification.
    /// Influenced: 1.1x, Fiendish: 1.3x, Normal: 1.0x.
    pub fn get_defense_multiplier(&self) -> f32 {
        match self.forge_classification {
            1 => 1.1,
            2 => 1.3,
            _ => 1.0,
        }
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

    /// Clear fiendish/influenced status. C++ Monster::clearFiendishStatus().
    pub fn clear_fiendish_status(&mut self) {
        self.forge_classification = 0;
        self.forge_stack = 0;
        self.is_forge_monster = false;
    }

    /// Check if this monster can walk on a field of a given damage type.
    /// C++ Monster::canWalkOnFieldType — immune creatures can walk on fields.
    pub fn can_walk_on_field(&self, combat_type: CombatType) -> bool {
        self.is_immune_to(combat_type)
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
        get_monster_type(&self.type_name).map_or(false, |mt| {
            let health = self.echo_warden.map_or(1.0, |warden| warden.health);
            mt.run_health > 0 && current_health <= (mt.run_health as f32 * health).ceil() as i32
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

    // ════════════════════════════════════════════════════════════════════════
    // Soul Pit (C++ Monster soul pit)
    // ════════════════════════════════════════════════════════════════════════

    /// Set soul pit state and configure forge stack/icon.
    /// C++ Monster::setSoulPitStack(stack, isSummon).
    pub fn set_soul_pit_stack(&mut self, stack: u8, _is_summon: bool) {
        self.soul_pit = true;
        self.soul_pit_stack = stack;
        self.forge_stack = stack as u16;
        // Boss variant = stack 40
        let is_boss = stack == 40;
        if is_boss {
            // Icon: ReducedHealthExclamation (category=4)
            // forge_classification can mark this
        }
    }

    // ════════════════════════════════════════════════════════════════════════
    // Configure Forge System (C++ Monster::configureForgeSystem)
    // ════════════════════════════════════════════════════════════════════════

    /// Initialize forge system for this monster (called on spawn).
    /// C++ Monster::configureForgeSystem().
    pub fn configure_forge_system(&mut self) {
        // Must have forge_classification set and not be a boss/summon
        if self.forge_classification == 0 || self.is_boss() {
            return;
        }
        match self.forge_classification {
            2 => {
                // Fiendish: stack = 15
                self.forge_stack = 15;
            }
            1 => {
                // Influenced: stack = random 1-5
                let seed = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .subsec_nanos();
                self.forge_stack = (seed % 5 + 1) as u16;
            }
            _ => {}
        }
        self.is_forge_monster = true;
    }
}

pub fn get_monster_type(name: &str) -> Option<&'static MonsterType> {
    MONSTER_TYPES.get().and_then(|registry| {
        registry.get(&name.to_lowercase()).or_else(|| {
            registry
                .values()
                .find(|monster_type| monster_type.name.eq_ignore_ascii_case(name))
        })
    })
}

// ════════════════════════════════════════════════════════════════════════
// Unit tests — sessao 35d
// ════════════════════════════════════════════════════════════════════════
#[cfg(test)]
mod tests {
    use super::*;
    use crate::utils::definitions::Position;

    #[test]
    fn test_monster_new_defaults_no_type() {
        // No registered monster type → falls back to defaults (attack_speed=2000)
        let m = Monster::new(0x40000001, "nonexistent_test_monster".to_string());
        assert_eq!(m.creature_id, 0x40000001);
        assert_eq!(m.target_ticks, 2000);
        assert!(m.is_idle);
        assert!(!m.is_dead);
        assert_eq!(m.respawn_time, 60);
        assert_eq!(m.spawn_radius, 0);
        assert_eq!(m.despawn_radius, 50);
        assert_eq!(m.forge_classification, 0);
        assert!(m.attack_cooldowns.is_empty());
        assert!(!m.is_forge_monster);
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
        assert!((m.get_attack_multiplier() - 1.0).abs() < 1e-6);
        assert!((m.get_defense_multiplier() - 1.0).abs() < 1e-6);
        m.forge_classification = 1;
        assert!((m.get_attack_multiplier() - 1.1).abs() < 1e-6);
        assert!((m.get_defense_multiplier() - 1.1).abs() < 1e-6);
        m.forge_classification = 2;
        assert!((m.get_attack_multiplier() - 1.3).abs() < 1e-6);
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
    fn test_runtime_attack_spell_extends_cooldowns() {
        let mut m = Monster::new(0x40000001, "x".to_string());
        let prev = m.attack_cooldowns.len();
        let spell = MonsterSpell {
            name: "test".into(),
            interval_ms: 1000,
            chance: 100,
            combat_type: CombatType::Healing,
            min_damage: 0,
            max_damage: 0,
            range: 0,
            radius: 0,
            length: 0,
            spread: 0,
            target: false,
            shoot_effect: 0,
            effect: 0,
            speed_change: 0,
            duration_ms: 0,
            condition: None,
        };
        m.add_runtime_attack_spell(spell);
        assert_eq!(m.attack_cooldowns.len(), prev + 1);
        assert_eq!(m.runtime_attack_spells.len(), 1);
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
    fn test_clear_fiendish_status_resets_all() {
        let mut m = Monster::new(0x40000001, "x".to_string());
        m.forge_classification = 2;
        m.forge_stack = 15;
        m.is_forge_monster = true;
        m.clear_fiendish_status();
        assert_eq!(m.forge_classification, 0);
        assert_eq!(m.forge_stack, 0);
        assert!(!m.is_forge_monster);
    }

    #[test]
    fn test_set_soul_pit_stack() {
        let mut m = Monster::new(0x40000001, "x".to_string());
        m.set_soul_pit_stack(10, false);
        assert!(m.soul_pit);
        assert_eq!(m.soul_pit_stack, 10);
        assert_eq!(m.forge_stack, 10);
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
    fn test_configure_forge_system_skips_classification_zero() {
        let mut m = Monster::new(0x40000001, "x".to_string());
        m.configure_forge_system();
        assert!(!m.is_forge_monster);
    }

    #[test]
    fn test_configure_forge_system_fiendish_sets_stack_15() {
        let mut m = Monster::new(0x40000001, "x".to_string());
        m.forge_classification = 2;
        m.configure_forge_system();
        assert_eq!(m.forge_stack, 15);
        assert!(m.is_forge_monster);
    }

    #[test]
    fn test_get_monster_type_returns_none_for_unknown() {
        assert!(get_monster_type("__not_a_real_monster_type__").is_none());
    }

    #[test]
    fn test_monster_spell_helpers() {
        let mut spell = MonsterSpell {
            name: "melee".into(),
            interval_ms: 0,
            chance: 0,
            combat_type: CombatType::Healing,
            min_damage: 0,
            max_damage: 0,
            range: 0,
            radius: 0,
            length: 0,
            spread: 0,
            target: false,
            shoot_effect: 0,
            effect: 0,
            speed_change: 0,
            duration_ms: 0,
            condition: None,
        };
        assert!(spell.is_melee());
        assert!(spell.is_healing());
        assert!(!spell.has_direct_damage());
        spell.min_damage = 1;
        assert!(spell.has_direct_damage());
        // melee spell range: returns 1 by default
        spell.range = 0;
        spell.name = "melee".into();
        assert_eq!(spell.effective_range(), 1);
    }

    #[test]
    fn test_monster_spell_offensive_supportive() {
        let mut s = MonsterSpell {
            name: "speed".into(),
            interval_ms: 0,
            chance: 0,
            combat_type: CombatType::Healing,
            min_damage: 0,
            max_damage: 0,
            range: 0,
            radius: 0,
            length: 0,
            spread: 0,
            target: false,
            shoot_effect: 0,
            effect: 0,
            speed_change: 100,
            duration_ms: 0,
            condition: None,
        };
        assert!(s.is_supportive());
        // self-speed (target=false) is supportive but not offensive
        assert!(!s.is_offensive());
        s.target = true;
        assert!(s.is_offensive());
    }

    #[test]
    fn test_attack_speed_ms_no_spells_default() {
        let mt = MonsterType {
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
            respawn_type: 0,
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
            faction: 0,
            enemy_factions: Vec::new(),
            max_summons: 0,
            race_id: 0,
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
        };
        assert_eq!(mt.attack_speed_ms(), 2000);
    }

    #[test]
    fn test_monster_type_overrides_set_get() {
        // Use a unique name to avoid collisions with other test runs
        let key = "__test_monster_overrides_unique__";
        with_monster_type_override_mut(key, |o| {
            o.experience = Some(12345);
            o.health_max = Some(999);
        });
        let exp = with_monster_type_override(key, |o| o.experience).flatten();
        assert_eq!(exp, Some(12345));
        let hp = with_monster_type_override(key, |o| o.health_max).flatten();
        assert_eq!(hp, Some(999));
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
    fn test_runtime_attack_spell_grows_cooldowns_pari_passu() {
        let mut m = fresh_monster();
        let len_before = m.attack_cooldowns.len();
        let spell = MonsterSpell {
            name: "claw".into(),
            interval_ms: 0,
            chance: 0,
            combat_type: CombatType::PhysicalDamage,
            min_damage: 0,
            max_damage: 0,
            range: 0,
            radius: 0,
            length: 0,
            spread: 0,
            target: false,
            shoot_effect: 0,
            effect: 0,
            speed_change: 0,
            duration_ms: 0,
            condition: None,
        };
        m.add_runtime_attack_spell(spell.clone());
        m.add_runtime_attack_spell(spell);
        assert_eq!(m.attack_cooldowns.len(), len_before + 2);
        assert_eq!(m.runtime_attack_spells.len(), 2);
    }

    #[test]
    fn test_runtime_defense_spell_grows() {
        let mut m = fresh_monster();
        let len_before = m.defense_cooldowns.len();
        let spell = MonsterSpell {
            name: "heal".into(),
            interval_ms: 0,
            chance: 0,
            combat_type: CombatType::Healing,
            min_damage: 0,
            max_damage: 0,
            range: 0,
            radius: 0,
            length: 0,
            spread: 0,
            target: false,
            shoot_effect: 0,
            effect: 0,
            speed_change: 0,
            duration_ms: 0,
            condition: None,
        };
        m.add_runtime_defense_spell(spell);
        assert_eq!(m.defense_cooldowns.len(), len_before + 1);
        assert_eq!(m.runtime_defense_spells.len(), 1);
    }

    #[test]
    fn test_get_soul_pit_stack_default_zero() {
        let m = fresh_monster();
        assert_eq!(m.get_soul_pit_stack(), 0);
    }

    #[test]
    fn test_set_soul_pit_stack_boss_variant_sets_flag_only() {
        let mut m = fresh_monster();
        m.set_soul_pit_stack(40, false);
        assert!(m.soul_pit);
        assert_eq!(m.soul_pit_stack, 40);
        assert_eq!(m.forge_stack, 40);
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
    fn test_clear_fiendish_status_idempotent() {
        let mut m = fresh_monster();
        m.clear_fiendish_status();
        m.clear_fiendish_status();
        assert_eq!(m.forge_classification, 0);
    }

    #[test]
    fn test_get_attack_multiplier_normal() {
        let m = fresh_monster();
        assert!((m.get_attack_multiplier() - 1.0).abs() < 1e-6);
    }

    #[test]
    fn test_get_defense_multiplier_unknown_classification() {
        let mut m = fresh_monster();
        m.forge_classification = 99; // unknown
        assert!((m.get_defense_multiplier() - 1.0).abs() < 1e-6);
        assert!((m.get_attack_multiplier() - 1.0).abs() < 1e-6);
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

    fn empty_spell(name: &str) -> MonsterSpell {
        MonsterSpell {
            name: name.into(),
            interval_ms: 0,
            chance: 0,
            combat_type: CombatType::PhysicalDamage,
            min_damage: 0,
            max_damage: 0,
            range: 0,
            radius: 0,
            length: 0,
            spread: 0,
            target: false,
            shoot_effect: 0,
            effect: 0,
            speed_change: 0,
            duration_ms: 0,
            condition: None,
        }
    }

    #[test]
    fn test_monster_spell_is_melee_case_insensitive() {
        let mut s = empty_spell("MeLeE");
        assert!(s.is_melee());
        s.name = "ranged".into();
        assert!(!s.is_melee());
    }

    #[test]
    fn test_monster_spell_is_speed_via_speed_change() {
        let mut s = empty_spell("custom_buff");
        assert!(!s.is_speed());
        s.speed_change = -50;
        assert!(s.is_speed());
    }

    #[test]
    fn test_monster_spell_is_speed_via_name() {
        let s = empty_spell("speed");
        assert!(s.is_speed());
    }

    #[test]
    fn test_monster_spell_has_direct_damage_via_max() {
        let mut s = empty_spell("attack");
        s.max_damage = 10;
        assert!(s.has_direct_damage());
    }

    #[test]
    fn test_monster_spell_offensive_field_names() {
        for n in ["firefield", "poisonfield", "energyfield"] {
            let s = empty_spell(n);
            assert!(s.is_offensive(), "{} expected offensive", n);
        }
    }

    #[test]
    fn test_monster_spell_offensive_with_condition() {
        let mut s = empty_spell("custom");
        s.condition = Some(MonsterConditionSpec {
            condition_type: ConditionType::Poison,
            total_damage: 100,
            tick_interval_ms: 1000,
        });
        assert!(s.is_offensive());
    }

    #[test]
    fn test_monster_spell_supportive_self_speed() {
        let mut s = empty_spell("speed");
        s.target = false;
        assert!(s.is_supportive());
        assert!(!s.is_offensive());
    }

    #[test]
    fn test_monster_spell_supportive_healing() {
        let mut s = empty_spell("heal");
        s.combat_type = CombatType::Healing;
        assert!(s.is_supportive());
    }

    #[test]
    fn test_monster_spell_effective_range_explicit_range() {
        let mut s = empty_spell("ranged");
        s.range = 7;
        assert_eq!(s.effective_range(), 7);
    }

    #[test]
    fn test_monster_spell_effective_range_falls_back_to_length() {
        let mut s = empty_spell("beam");
        s.length = 4;
        assert_eq!(s.effective_range(), 4);
    }

    #[test]
    fn test_monster_spell_effective_range_falls_back_to_radius() {
        let mut s = empty_spell("aoe");
        s.radius = 6;
        assert_eq!(s.effective_range(), 6);
    }

    #[test]
    fn test_monster_spell_effective_range_default_one() {
        let s = empty_spell("misc");
        assert_eq!(s.effective_range(), 1);
    }

    #[test]
    fn test_monster_type_overrides_case_insensitive() {
        let key_lower = "__case_test_monster_unique_lower__";
        with_monster_type_override_mut(key_lower, |o| {
            o.experience = Some(777);
        });
        // Lookup with mixed case.
        let upper = with_monster_type_override(&key_lower.to_uppercase(), |o| o.experience)
            .flatten();
        assert_eq!(upper, Some(777));
    }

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
    fn test_loot_entry_clone_independent() {
        let l = LootEntry {
            item_id: 3031,
            count_max: 100,
            chance: 100000,
            sub_type: -1,
        };
        let l2 = l.clone();
        assert_eq!(l.item_id, l2.item_id);
        assert_eq!(l.count_max, l2.count_max);
        assert_eq!(l.chance, l2.chance);
        assert_eq!(l.sub_type, l2.sub_type);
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

    #[test]
    fn test_attack_speed_ms_upper_clamp_prevents_runaway_slow_attacks() {
        // A spell with corrupted interval (e.g. parsed garbage) of 9_999_999
        // ms must clamp to 10_000 ms instead of letting the monster sit idle.
        let spell = MonsterSpell {
            name: "corrupted".into(),
            interval_ms: 9_999_999,
            chance: 100,
            combat_type: CombatType::PhysicalDamage,
            min_damage: 0,
            max_damage: 0,
            range: 0,
            radius: 0,
            length: 0,
            spread: 0,
            target: false,
            shoot_effect: 0,
            effect: 0,
            speed_change: 0,
            duration_ms: 0,
            condition: None,
        };
        let mt = MonsterType {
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
            respawn_type: 0,
            corpse_id: 0,
            change_target_interval_ms: 0,
            change_target_chance: 0,
            target_strategy: TargetStrategyWeights::default(),
            attack_spells: vec![spell],
            defense_spells: Vec::new(),
            voice_interval_ms: 0,
            voice_chance: 0,
            voices: Vec::new(),
            loot: Vec::new(),
            elements: HashMap::new(),
            faction: 0,
            enemy_factions: Vec::new(),
            max_summons: 0,
            race_id: 0,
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
        };
        assert_eq!(mt.attack_speed_ms(), 10_000);
    }

    #[test]
    fn test_attack_speed_ms_lower_clamp_still_at_50() {
        // Sanity: lower bound (50) still works.
        let spell = MonsterSpell {
            name: "instant".into(),
            interval_ms: 0,
            chance: 100,
            combat_type: CombatType::PhysicalDamage,
            min_damage: 0,
            max_damage: 0,
            range: 0,
            radius: 0,
            length: 0,
            spread: 0,
            target: false,
            shoot_effect: 0,
            effect: 0,
            speed_change: 0,
            duration_ms: 0,
            condition: None,
        };
        let mt = MonsterType {
            name: "y".into(),
            name_description: "y".into(),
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
            respawn_type: 0,
            corpse_id: 0,
            change_target_interval_ms: 0,
            change_target_chance: 0,
            target_strategy: TargetStrategyWeights::default(),
            attack_spells: vec![spell],
            defense_spells: Vec::new(),
            voice_interval_ms: 0,
            voice_chance: 0,
            voices: Vec::new(),
            loot: Vec::new(),
            elements: HashMap::new(),
            faction: 0,
            enemy_factions: Vec::new(),
            max_summons: 0,
            race_id: 0,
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
        };
        assert_eq!(mt.attack_speed_ms(), 50);
    }
}

pub fn extract_monster_types(lua: &mlua::Lua) -> HashMap<String, MonsterType> {
    let Ok(registry) = lua.globals().get::<mlua::Table>("__monsterTypes") else {
        return HashMap::new();
    };

    let mut types = HashMap::new();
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

    MonsterType {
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
        is_hostile: flags
            .as_ref()
            .and_then(|inner| inner.get::<bool>("hostile").ok())
            .unwrap_or(true),
        can_push_items: flags
            .as_ref()
            .and_then(|inner| inner.get::<bool>("canPushItems").ok())
            .unwrap_or(false),
        can_push_creatures: flags
            .as_ref()
            .and_then(|inner| inner.get::<bool>("canPushCreatures").ok())
            .unwrap_or(false),
        is_boss: flags
            .as_ref()
            .and_then(|inner| inner.get::<bool>("rewardBoss").ok())
            .unwrap_or(false),
        is_bosstiary: table.get::<mlua::Table>("bosstiary").is_ok(),
        respawn_type: 0,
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
        attack_spells: parse_spell_list(table.get::<mlua::Table>("attacks").ok()),
        defense_spells: parse_spell_list(defenses),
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
        race_id: table
            .get::<u16>("raceid")
            .or_else(|_| table.get::<u16>("raceId"))
            .unwrap_or(0),
        summon_list: parse_summon_list(table.get::<mlua::Table>("summons").ok()),
        static_attack_chance: flags
            .as_ref()
            .and_then(|inner| inner.get::<u8>("staticAttackChance").ok())
            .unwrap_or(95),
        reflect_map: HashMap::new(), // populated from abilities in Lua
        healing_map: HashMap::new(),
        mitigation: flags
            .as_ref()
            .and_then(|inner| inner.get::<f32>("mitigation").ok())
            .unwrap_or(0.0),
        is_summonable: flags
            .as_ref()
            .and_then(|inner| inner.get::<bool>("summonable").ok())
            .unwrap_or(false),
        is_convinceable: flags
            .as_ref()
            .and_then(|inner| inner.get::<bool>("convinceable").ok())
            .unwrap_or(false),
        pushable: flags
            .as_ref()
            .and_then(|inner| inner.get::<bool>("pushable").ok())
            .unwrap_or(false),
        mana_cost: table.get::<u32>("manaCost").unwrap_or(0),
        can_walk_on_fire: flags
            .as_ref()
            .and_then(|inner| inner.get::<bool>("canWalkOnFire").ok())
            .unwrap_or(false),
        can_walk_on_energy: flags
            .as_ref()
            .and_then(|inner| inner.get::<bool>("canWalkOnEnergy").ok())
            .unwrap_or(false),
        can_walk_on_poison: flags
            .as_ref()
            .and_then(|inner| inner.get::<bool>("canWalkOnPoison").ok())
            .unwrap_or(false),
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
        is_preyable: flags
            .as_ref()
            .and_then(|inner| inner.get::<bool>("isPreyable").ok())
            .unwrap_or(true),
        is_prey_exclusive: flags
            .as_ref()
            .and_then(|inner| inner.get::<bool>("isPreyExclusive").ok())
            .unwrap_or(false),
        is_illusionable: flags
            .as_ref()
            .and_then(|inner| inner.get::<bool>("illusionable").ok())
            .unwrap_or(true),
        is_health_hidden: flags
            .as_ref()
            .and_then(|inner| inner.get::<bool>("hiddenHealth").ok())
            .unwrap_or(false),
        is_blockable: flags
            .as_ref()
            .and_then(|inner| inner.get::<bool>("isBlockable").ok())
            .unwrap_or(false),
        is_forge_creature: flags
            .as_ref()
            .and_then(|inner| inner.get::<bool>("canSpawnForgeCreature").ok())
            .unwrap_or(false),
        is_familiar: flags
            .as_ref()
            .and_then(|inner| inner.get::<bool>("familiar").ok())
            .unwrap_or(false),
        target_prefer_player: flags
            .as_ref()
            .and_then(|inner| inner.get::<bool>("targetPreferPlayer").ok())
            .unwrap_or(false),
        target_prefer_master: flags
            .as_ref()
            .and_then(|inner| inner.get::<bool>("targetPreferMaster").ok())
            .unwrap_or(false),
        bestiary_race: bestiary.as_ref()
            .and_then(|b| b.get::<u8>("race").ok())
            .unwrap_or_else(|| {
                // Default: map bestiary_class to a numeric race code (matches C++ BestiaryType_t).
                let class = bestiary.as_ref()
                    .and_then(|b| b.get::<String>("class").ok())
                    .unwrap_or_default();
                match class.to_ascii_lowercase().as_str() {
                    "mammal" => 1,
                    "reptile" => 2,
                    "bird" => 3,
                    "amphibic" => 4,
                    "fey" => 5,
                    "dragon" => 6,
                    "elemental" => 7,
                    "demon" => 8,
                    "undead" => 9,
                    "construct" => 10,
                    "plant" => 11,
                    "aquatic" => 12,
                    "humanoid" => 13,
                    "magical" => 14,
                    "slime" => 15,
                    "vermin" => 16,
                    "extra dimensional" => 17,
                    "giant" => 18,
                    "human" => 19,
                    _ => 0,
                }
            }),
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

fn parse_spell_list(table: Option<mlua::Table>) -> Vec<MonsterSpell> {
    let Some(table) = table else {
        return Vec::new();
    };

    let mut spells = Vec::new();
    for entry in table.sequence_values::<mlua::Table>() {
        let Ok(spell) = entry else { continue };
        let Ok(name) = spell.get::<String>("name") else {
            continue;
        };

        spells.push(MonsterSpell {
            name,
            interval_ms: spell.get::<u32>("interval").unwrap_or(2000),
            chance: spell.get::<u8>("chance").unwrap_or(100),
            combat_type: parse_combat_type(spell.get::<i64>("type").ok()),
            min_damage: spell
                .get::<i32>("minDamage")
                .or_else(|_| spell.get::<i32>("minCombatValue"))
                .unwrap_or(0),
            max_damage: spell
                .get::<i32>("maxDamage")
                .or_else(|_| spell.get::<i32>("maxCombatValue"))
                .unwrap_or(0),
            range: spell.get::<u8>("range").unwrap_or(0),
            radius: spell.get::<u8>("radius").unwrap_or(0),
            length: spell.get::<u8>("length").unwrap_or(0),
            spread: spell.get::<u8>("spread").unwrap_or(0),
            target: spell.get::<bool>("target").unwrap_or(true),
            shoot_effect: spell
                .get::<u16>("shootEffect")
                .or_else(|_| spell.get::<u16>("shoot"))
                .unwrap_or(0),
            effect: spell.get::<u16>("effect").unwrap_or(0),
            speed_change: spell.get::<i16>("speedChange").unwrap_or(0),
            duration_ms: spell.get::<u32>("duration").unwrap_or(0),
            condition: parse_spell_condition(&spell),
        });
    }

    spells
}

fn parse_spell_condition(spell: &mlua::Table) -> Option<MonsterConditionSpec> {
    let condition_table = spell.get::<mlua::Table>("condition").ok()?;
    let condition_type = condition_table
        .get::<i64>("type")
        .ok()
        .and_then(parse_runtime_condition_type)?;

    Some(MonsterConditionSpec {
        condition_type,
        total_damage: condition_table.get::<i32>("totalDamage").unwrap_or(0).abs(),
        tick_interval_ms: condition_table.get::<u32>("interval").unwrap_or(2000),
    })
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

        entries.push(LootEntry {
            item_id,
            count_max: entry.get::<u16>("maxCount").unwrap_or(1).max(1),
            chance: entry.get::<u32>("chance").unwrap_or(0),
            sub_type: entry.get::<i32>("subType").unwrap_or(1),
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
        let combat_type = parse_combat_type(element.get::<i64>("type").ok());
        elements.insert(combat_type, element.get::<i16>("percent").unwrap_or(0));
    }

    elements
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
            max_count: s.get::<u8>("max").unwrap_or(1),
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

fn parse_combat_type(value: Option<i64>) -> CombatType {
    match value.unwrap_or(CombatType::PhysicalDamage as i64) as i32 {
        0 => CombatType::PhysicalDamage,
        1 => CombatType::EnergyDamage,
        2 => CombatType::EarthDamage,
        3 => CombatType::FireDamage,
        4 => CombatType::UndefinedDamage,
        5 => CombatType::LifeDrain,
        6 => CombatType::ManaDrain,
        7 => CombatType::Healing,
        8 => CombatType::DrownDamage,
        9 => CombatType::IceDamage,
        10 => CombatType::HolyDamage,
        11 => CombatType::DeathDamage,
        12 => CombatType::AgonyDamage,
        13 => CombatType::NeutralDamage,
        255 => CombatType::None,
        _ => CombatType::PhysicalDamage,
    }
}

fn parse_runtime_condition_type(value: i64) -> Option<ConditionType> {
    match value as i32 {
        x if x == LegacyConditionType::Poison as i32 => Some(ConditionType::Poison),
        x if x == LegacyConditionType::Fire as i32 => Some(ConditionType::Fire),
        x if x == LegacyConditionType::Energy as i32 => Some(ConditionType::Energy),
        x if x == LegacyConditionType::Bleeding as i32 => Some(ConditionType::Bleeding),
        x if x == LegacyConditionType::Cursed as i32 => Some(ConditionType::Cursed),
        x if x == LegacyConditionType::Drown as i32 => Some(ConditionType::Drown),
        x if x == LegacyConditionType::Freezing as i32 => Some(ConditionType::Freeze),
        x if x == LegacyConditionType::Dazzled as i32 => Some(ConditionType::Dazzled),
        x if x == LegacyConditionType::Haste as i32 => Some(ConditionType::Haste),
        x if x == LegacyConditionType::Paralyze as i32 => Some(ConditionType::Paralyze),
        x if x == LegacyConditionType::Invisible as i32 => Some(ConditionType::Invisible),
        _ => None,
    }
}
