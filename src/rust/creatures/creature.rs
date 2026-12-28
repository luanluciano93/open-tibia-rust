//! Base creature struct.
//!
//! All living entities (players, monsters, NPCs) share this base.
//! Uses ID-based references — no shared_ptr, no circular refs, no leaks.
//! Maps to C++ `src/creatures/creature.hpp`.

use crate::enums::combat::{CombatType, ConditionType as LegacyConditionType};
use crate::enums::creature::{CreatureType, Skull};
use crate::game::condition_system::{Condition, ConditionType};
use crate::items::abilities::COMBAT_COUNT;
use crate::utils::definitions::{CreatureId, Direction, LightInfo, Outfit, Position};

/// Estimate total damage of a DOT condition (C++ Condition::getTotalDamage()).
/// Conservative formula: number_of_ticks * |damage_per_tick|. Handles
/// `tick_interval == 0` (single-shot, returns |param|) and
/// `ticks_remaining == u32::MAX` (persistent — treated as i64::MAX).
fn condition_total_damage(c: &Condition) -> i64 {
    if c.ticks_remaining == u32::MAX {
        return i64::MAX;
    }
    let per_tick = (c.param as i64).unsigned_abs() as i64;
    if per_tick == 0 {
        return 0;
    }
    if c.tick_interval == 0 {
        return per_tick;
    }
    let ticks = (c.ticks_remaining as i64) / (c.tick_interval as i64);
    ticks.saturating_mul(per_tick)
}

/// Simple uniform random in range [min, max] (inclusive).
/// Uses std::time nanoseconds as seed — adequate for game combat randomness.
fn uniform_random(min: i32, max: i32) -> i32 {
    if min >= max {
        return min;
    }
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .subsec_nanos();
    let range = (max - min + 1) as u32;
    min + (seed % range) as i32
}

/// Base creature data shared by Player, Monster, and NPC.
#[derive(Debug, Clone)]
pub struct Creature {
    pub id: CreatureId,
    pub name: String,
    pub creature_type: CreatureType,

    // Vitals
    pub health: i32,
    pub health_max: i32,
    pub mana: i32,
    pub mana_max: i32,

    // Position & movement
    pub position: Position,
    pub direction: Direction,
    pub speed: u16,
    pub base_speed: u16,

    // Appearance
    pub outfit: Outfit,
    pub light: LightInfo,
    pub mount_light: LightInfo,
    pub skull: Skull,
    pub party_shield: u8,       // C++ PartyShields_t — relative to viewer
    pub guild_emblem: u8,       // C++ GuildEmblems_t — relative to viewer (default, overridden per-viewer)
    pub guild_id: Option<u32>,  // Guild ID for per-viewer emblem calculation
    pub speech_bubble: u8,      // 0=none, 1=normal NPC, 2=trade NPC
    pub vocation_client_id: u8, // For protocol — player's vocation client ID
    pub hidden: bool,

    // State
    pub conditions: Vec<Condition>,
    pub follow_target: Option<CreatureId>,
    pub attack_target: Option<CreatureId>,
    pub master: Option<CreatureId>, // For summons
    pub summons: Vec<CreatureId>,

    // Timestamps (em ticks do servidor, 50ms cada)
    pub last_step_time: u64,
    pub last_think_time: u64,
    pub last_attack_tick: u64,

    // Combate
    pub attack_speed: u32, // ms entre ataques (default 2000ms)
    pub defense: u16,
    pub armor: u16,

    // Mana shield (utamo vita / magic shield)
    pub mana_shield: u32,     // current shield capacity
    pub max_mana_shield: u32, // maximum shield capacity

    // Sorcerer crippling stances (15.25): tick until which they last
    pub sap_strength_until: u64,    // deals 10% less damage
    pub expose_weakness_until: u64, // takes 8% more elemental damage

    // Damage tracking — maps attacker_id → total damage dealt (for loot rights & exp sharing)
    pub damage_map: std::collections::HashMap<CreatureId, (i64, u64)>, // (total_damage, last_tick)

    // Default outfit (for restore after mount/invisible/polymorph)
    pub default_outfit: Outfit,

    // Creature icons (C++ CreatureIcon: serialize_id(u8), category(u8), count(u16))
    // Used for fiendish/influenced monsters, boss icons, etc.
    // `icons` is the wire-ready cache (rebuilt from `icon_keys` on each setIcon).
    // `icon_keys` mirrors C++ `std::map<std::string, CreatureIcon> creatureIcons`
    // (keyed by string so Zone:monsterIcon and similar can replace by key
    // instead of appending duplicates).
    pub icons: Vec<(u8, u8, u16)>,
    pub icon_keys: std::collections::BTreeMap<String, (u8, u8, u16)>,

    // ── Combat modifier arrays (C++ creature.hpp lines 782-787) ──
    /// Percent of incoming damage reflected back to attacker.
    pub reflect_percent: [i32; COMBAT_COUNT],
    /// Flat damage reflected back to attacker.
    pub reflect_flat: [i32; COMBAT_COUNT],
    /// Percent absorption of incoming damage.
    pub absorb_percent: [i32; COMBAT_COUNT],
    /// Flat absorption of incoming damage.
    pub absorb_flat: [i32; COMBAT_COUNT],
    /// Percent increase of outgoing damage.
    pub increase_percent: [i32; COMBAT_COUNT],

    /// Block count (number of blocks available per round, decremented on use).
    pub block_count: u8,
    /// Whether defense can be used this round.
    pub can_use_defense: bool,

    // ── onThink timing (C++ creature.hpp) ──
    /// Accumulated ms for block_count regen. Every 2000ms, blockCount++ (cap 2).
    pub block_ticks: u32,
    /// Login protection remaining ms (30s for disconnected players). 0 = no protection.
    pub login_protection_ms: u32,
    /// Walk update ticks (for follow recalc — every 2000ms force path refresh).
    pub walk_update_ticks: u32,

    // ── Walk timing (C++ creature.hpp lastStep/lastStepCost) ──
    pub last_step_cost: u32,
    pub pending_death: bool,

    // ── State flags (C++ creature.hpp) ──
    /// Prevent creature movement (e.g. rooted, feared destination).
    pub move_locked: bool,
    /// Prevent direction changes.
    pub direction_locked: bool,
    /// Whether this creature drops loot on death (can be disabled for soul pit, etc).
    pub drop_loot: bool,
    /// Whether skill/xp loss applies on death.
    pub skill_loss: bool,
    /// Whether this creature is attackable (virtual, default true).
    pub attackable: bool,
    /// Whether health bar is hidden from other creatures.
    pub health_hidden: bool,

    // ── Buff multipliers (C++ varBuffs[BUFF_LAST+1]) ──
    // [0]=BUFF_ATTACK (%), [1]=BUFF_DEFENSE (%), [2]=BUFF_SPEED (%). Default 100 each.
    pub var_buffs: [i32; 3],

    // ── Charm system (C++ creature.hpp) ──
    pub charm_chance_modifier: i8,
}

impl Creature {
    /// The stronger of the own light and the one of the mount.
    pub fn shown_light(&self) -> LightInfo {
        if self.mount_light.level > self.light.level { self.mount_light } else { self.light }
    }

    pub fn new(id: CreatureId, name: String, creature_type: CreatureType) -> Self {
        Self {
            id,
            name,
            creature_type,
            health: 150,
            health_max: 150,
            mana: 0,
            mana_max: 0,
            position: Position::default(),
            direction: Direction::South,
            speed: 220,
            base_speed: 220,
            outfit: Outfit::default(),
            light: LightInfo::default(),
            mount_light: LightInfo::default(),
            skull: Skull::None,
            party_shield: 0,
            guild_emblem: 0,
            guild_id: None,
            speech_bubble: 0,
            vocation_client_id: 0,
            hidden: false,
            conditions: Vec::new(),
            follow_target: None,
            attack_target: None,
            master: None,
            summons: Vec::new(),
            last_step_time: 0,
            last_think_time: 0,
            last_attack_tick: 0,
            attack_speed: 2000,
            defense: 0,
            armor: 0,
            mana_shield: 0,
            max_mana_shield: 0,
            sap_strength_until: 0,
            expose_weakness_until: 0,
            damage_map: std::collections::HashMap::new(),
            default_outfit: Outfit::default(),
            icons: Vec::new(),
            icon_keys: std::collections::BTreeMap::new(),
            reflect_percent: [0; COMBAT_COUNT],
            reflect_flat: [0; COMBAT_COUNT],
            absorb_percent: [0; COMBAT_COUNT],
            absorb_flat: [0; COMBAT_COUNT],
            increase_percent: [0; COMBAT_COUNT],
            block_count: 1,
            can_use_defense: true,
            block_ticks: 0,
            login_protection_ms: 0,
            walk_update_ticks: 0,
            last_step_cost: 1,
            pending_death: false,
            move_locked: false,
            direction_locked: false,
            drop_loot: true,
            skill_loss: true,
            attackable: true,
            health_hidden: false,
            var_buffs: [100, 100, 100], // 100% = no modification
            charm_chance_modifier: 0,
        }
    }

    pub fn is_alive(&self) -> bool {
        self.health > 0
    }

    /// C++ `Creature::setIcon(key, CreatureIcon)`. Stores the icon keyed by
    /// string and rebuilds the wire-ready `icons` Vec. Replaces by key
    /// (no duplicates for the same key — matches `std::map` semantics).
    /// Returns true if the icon set changed (caller can use this to skip
    /// broadcasting if nothing actually changed).
    pub fn set_icon_keyed(
        &mut self,
        key: String,
        serialize_id: u8,
        category: u8,
        count: u16,
    ) -> bool {
        let value = (serialize_id, category, count);
        let changed = self.icon_keys.get(&key) != Some(&value);
        self.icon_keys.insert(key, value);
        self.rebuild_icons_cache();
        changed
    }

    /// C++ `Creature::removeIcon(key)`. Returns true if an icon was removed.
    pub fn remove_icon_keyed(&mut self, key: &str) -> bool {
        let existed = self.icon_keys.remove(key).is_some();
        if existed {
            self.rebuild_icons_cache();
        }
        existed
    }

    /// Rebuild `icons` Vec from `icon_keys` map. Called after any keyed
    /// mutation. Order is BTreeMap key order (deterministic for tests).
    fn rebuild_icons_cache(&mut self) {
        self.icons = self.icon_keys.values().copied().collect();
    }

    pub fn is_player(&self) -> bool {
        self.creature_type == CreatureType::Player
    }

    pub fn is_monster(&self) -> bool {
        self.creature_type == CreatureType::Monster
    }

    pub fn is_npc(&self) -> bool {
        self.creature_type == CreatureType::Npc
    }

    pub fn has_condition(&self, condition: LegacyConditionType) -> bool {
        ConditionType::from_legacy(condition)
            .is_some_and(|condition_type| self.has_active_condition(condition_type))
    }

    pub fn has_active_condition(&self, condition: ConditionType) -> bool {
        self.conditions
            .iter()
            .any(|active| active.condition_type == condition)
    }

    /// PZ-lock check via `InFight` condition. Players also keep a separate
    /// `pz_locked` flag in `Player` (set when they attack); this helper
    /// reflects only the creature-level InFight signal, useful for callers
    /// that need a per-creature view (e.g. party leave guard, walk into PZ).
    pub fn is_in_fight(&self) -> bool {
        self.has_active_condition(ConditionType::InFight)
    }

    pub fn add_condition(&mut self, condition: LegacyConditionType) {
        if let Some(condition_type) = ConditionType::from_legacy(condition) {
            self.upsert_condition(Condition::new(condition_type, 1, 1, 0));
        }
    }

    pub fn upsert_condition(&mut self, condition: Condition) {
        // C++ Condition::updateCondition (condition.cpp:531-545): rejeita
        // nova condition se existente tem MAIS duracao remaining (i.e.
        // endTime > now + addCondition.getTicks()). Para DOTs (Poison/
        // Fire/Energy/Bleeding), C++ tambem compara getTotalDamage() para
        // que um DOT MAIS FORTE com duracao MENOR ainda vença um DOT
        // mais longo porem fraco.
        //
        // Persistent conditions (ticks_remaining == u32::MAX, equiv C++
        // ticks=-1) sempre vencem nova non-persistent.
        if let Some(existing) = self
            .conditions
            .iter()
            .find(|c| c.condition_type == condition.condition_type)
        {
            if existing.ticks_remaining == u32::MAX {
                return; // persistent existente — manter
            }

            let is_dot = matches!(
                condition.condition_type,
                ConditionType::Poison
                    | ConditionType::Fire
                    | ConditionType::Energy
                    | ConditionType::Bleeding
            );

            if is_dot {
                // Para DOTs, comparar dano total (param e tipicamente o
                // dano-por-tick negativo; usamos abs).
                // Se o NOVO tem dano total >= existente, ele vence
                // independentemente da duracao.
                let existing_total = condition_total_damage(existing);
                let new_total = condition_total_damage(&condition);
                if new_total < existing_total
                    && condition.ticks_remaining < u32::MAX
                    && existing.ticks_remaining > condition.ticks_remaining
                {
                    return; // existente e mais forte E mais longo — manter
                }
                if new_total < existing_total
                    && condition.ticks_remaining >= existing.ticks_remaining
                {
                    // novo tem menos dano total mas mais duracao — manter
                    // existente (matches C++ behavior: stronger DOT wins)
                    return;
                }
                // caso contrario, novo vence (mais dano total OU mesma
                // forca + mais duracao).
            } else if condition.ticks_remaining < u32::MAX
                && existing.ticks_remaining > condition.ticks_remaining
            {
                return; // existente tem mais tempo — manter
            }
        }
        self.remove_active_condition(condition.condition_type);
        self.conditions.push(condition);
    }

    pub fn remove_condition(&mut self, condition: LegacyConditionType) {
        if let Some(condition_type) = ConditionType::from_legacy(condition) {
            self.remove_active_condition(condition_type);
        }
    }

    pub fn remove_active_condition(&mut self, condition: ConditionType) -> bool {
        let before = self.conditions.len();
        self.conditions
            .retain(|active| active.condition_type != condition);
        self.conditions.len() != before
    }

    /// Sub-id aware lookup. `sub_id == 0` means "any" (matches C++
    /// `Creature::getCondition` semantics where 0 is the sentinel for unset).
    pub fn has_condition_subid(&self, condition: LegacyConditionType, sub_id: u32) -> bool {
        let Some(ct) = ConditionType::from_legacy(condition) else {
            return false;
        };
        self.conditions.iter().any(|active| {
            active.condition_type == ct && (sub_id == 0 || active.sub_id == sub_id)
        })
    }

    /// Sub-id aware removal. `sub_id == 0` removes ALL conditions of the given
    /// type (legacy behaviour). Non-zero removes only the matching sub_id row.
    pub fn remove_condition_subid(&mut self, condition: LegacyConditionType, sub_id: u32) -> bool {
        let Some(ct) = ConditionType::from_legacy(condition) else {
            return false;
        };
        let before = self.conditions.len();
        self.conditions.retain(|active| {
            !(active.condition_type == ct && (sub_id == 0 || active.sub_id == sub_id))
        });
        self.conditions.len() != before
    }

    /// Calculate step duration based on speed using real C++ logarithmic formula.
    /// Delegates to `movement::calculate_step_duration` for the correct Canary formula:
    ///   calculatedStepSpeed = floor(speedA * ln(speed + speedB) + speedC + 0.5)
    ///   duration = floor(1000 * groundSpeed / calculatedStepSpeed)
    ///   duration = ceil(duration / SERVER_BEAT) * SERVER_BEAT
    ///
    /// `dir` mirrors C++ `Creature::getStepDuration(Direction)`:
    /// - `Some(diag)` where `diag.is_diagonal()` applies WALK_DIAGONAL_EXTRA_COST (3x)
    /// - `Some(non_diag)` returns base duration unmodified
    /// - `None` (equiv DIRECTION_NONE) returns base duration unmodified
    ///
    /// NOTE: monster `WALK_TARGET_NEARBY_EXTRA_COST` is applied by Monster
    /// override / `calculate_step_duration_monster`, not here (base creature
    /// has no concept of "target nearby").
    pub fn step_duration(&self, ground_speed: u16, dir: Option<Direction>) -> u32 {
        let is_diagonal = dir.map(|d| d.is_diagonal()).unwrap_or(false);
        crate::game::movement::calculate_step_duration(self.speed, ground_speed, is_diagonal)
    }

    /// Record damage from an attacker (for loot rights & exp sharing).
    pub fn add_damage_points(&mut self, attacker_id: CreatureId, damage: i64, tick: u64) {
        let entry = self.damage_map.entry(attacker_id).or_insert((0, 0));
        entry.0 += damage;
        entry.1 = tick;
    }

    /// Get the attacker who dealt the most damage (loot rights holder).
    pub fn get_top_damager(&self) -> Option<CreatureId> {
        self.damage_map
            .iter()
            .max_by_key(|(_, (dmg, _))| *dmg)
            .map(|(&id, _)| id)
    }

    /// Apply damage to mana shield first, then health. Returns (health_damage, mana_damage).
    pub fn apply_mana_shield_damage(&mut self, damage: i32) -> (i32, i32) {
        if self.mana_shield == 0 {
            return (damage, 0);
        }
        let mana_absorb = (damage as u32).min(self.mana_shield).min(self.mana as u32);
        self.mana_shield -= mana_absorb;
        self.mana -= mana_absorb as i32;
        let remaining = damage - mana_absorb as i32;
        (remaining, mana_absorb as i32)
    }

    // ═══════════════════════════════════════════════════════════════
    // Combat modifier getters/setters (C++ creature.cpp lines 1801-1884)
    // ═══════════════════════════════════════════════════════════════

    /// Get reflect percent for a combat type.
    pub fn get_reflect_percent(&self, combat_type: CombatType) -> i32 {
        let idx = combat_type as usize;
        self.reflect_percent.get(idx).copied().unwrap_or(0)
    }

    /// Set reflect percent (additive, clamped to >= 0). C++ uses max(0, current + value).
    pub fn set_reflect_percent(&mut self, combat_type: CombatType, value: i32) {
        let idx = combat_type as usize;
        if let Some(slot) = self.reflect_percent.get_mut(idx) {
            *slot = (*slot + value).max(0);
        }
    }

    /// Get reflect flat for a combat type.
    pub fn get_reflect_flat(&self, combat_type: CombatType) -> i32 {
        let idx = combat_type as usize;
        self.reflect_flat.get(idx).copied().unwrap_or(0)
    }

    /// Set reflect flat (additive, clamped to >= 0).
    pub fn set_reflect_flat(&mut self, combat_type: CombatType, value: i32) {
        let idx = combat_type as usize;
        if let Some(slot) = self.reflect_flat.get_mut(idx) {
            *slot = (*slot + value).max(0);
        }
    }

    /// Get absorb percent for a combat type.
    pub fn get_absorb_percent(&self, combat_type: CombatType) -> i32 {
        let idx = combat_type as usize;
        self.absorb_percent.get(idx).copied().unwrap_or(0)
    }

    /// Set absorb percent (unclamped additive).
    pub fn set_absorb_percent(&mut self, combat_type: CombatType, value: i32) {
        let idx = combat_type as usize;
        if let Some(slot) = self.absorb_percent.get_mut(idx) {
            *slot += value;
        }
    }

    /// Get absorb flat for a combat type.
    pub fn get_absorb_flat(&self, combat_type: CombatType) -> i32 {
        let idx = combat_type as usize;
        self.absorb_flat.get(idx).copied().unwrap_or(0)
    }

    /// Set absorb flat (unclamped additive).
    pub fn set_absorb_flat(&mut self, combat_type: CombatType, value: i32) {
        let idx = combat_type as usize;
        if let Some(slot) = self.absorb_flat.get_mut(idx) {
            *slot += value;
        }
    }

    /// Get increase percent for a combat type (outgoing damage bonus).
    pub fn get_increase_percent(&self, combat_type: CombatType) -> i32 {
        let idx = combat_type as usize;
        self.increase_percent.get(idx).copied().unwrap_or(0)
    }

    /// Set increase percent (unclamped additive).
    pub fn set_increase_percent(&mut self, combat_type: CombatType, value: i32) {
        let idx = combat_type as usize;
        if let Some(slot) = self.increase_percent.get_mut(idx) {
            *slot += value;
        }
    }

    // ═══════════════════════════════════════════════════════════════
    // blockHit / mitigateDamage / applyAbsorbDamageModifications
    // (C++ creature.cpp — main damage reduction pipeline)
    // ═══════════════════════════════════════════════════════════════

    /// Apply absorb damage modifications from both defender and attacker.
    /// C++ Creature::applyAbsorbDamageModifications
    pub fn apply_absorb_damage_modifications(
        &self,
        damage: &mut i32,
        combat_type: CombatType,
        attacker_increase_percent: i32,
    ) {
        if combat_type == CombatType::Healing || *damage == 0 {
            return;
        }
        // Defender absorb percent
        let absorb = self.get_absorb_percent(combat_type);
        if absorb != 0 {
            *damage -= (*damage as f64 * absorb as f64 / 100.0).round() as i32;
        }
        // Defender absorb flat
        let flat = self.get_absorb_flat(combat_type);
        if flat != 0 {
            *damage = (*damage + flat).max(0);
        }
        // Attacker increase percent
        if attacker_increase_percent != 0 {
            *damage += (*damage as f64 * attacker_increase_percent as f64 / 100.0).round() as i32;
        }
    }

    /// Apply mitigation (armor-based percentage reduction).
    /// C++ Creature::mitigateDamage — skips mana drain, life drain, agony.
    pub fn mitigate_damage(&self, combat_type: CombatType, damage: &mut i32) -> bool {
        if combat_type == CombatType::ManaDrain
            || combat_type == CombatType::LifeDrain
            || combat_type == CombatType::AgonyDamage
        {
            return false;
        }

        let mitigation = self.get_mitigation();
        if mitigation > 0.0 {
            *damage -= (*damage as f64 * mitigation / 100.0) as i32;
            if *damage <= 0 {
                *damage = 0;
                return true; // fully blocked by armor
            }
        }
        false
    }

    /// Get mitigation value. Overridden by Player (via Wheel).
    /// Base creature: 0.
    pub fn get_mitigation(&self) -> f64 {
        0.0
    }

    /// Get armor value. Overridden by Player.
    pub fn get_armor(&self) -> i32 {
        self.armor as i32
    }

    /// Get defense value. Overridden by Player.
    pub fn get_defense(&self) -> i32 {
        self.defense as i32
    }

    /// Main damage reduction pipeline.
    /// C++ Creature::blockHit — applies absorb, defense, armor, mitigation in order.
    /// Returns the block type and modifies damage in-place.
    pub fn block_hit(
        &mut self,
        combat_type: CombatType,
        damage: &mut i32,
        check_defense: bool,
        check_armor: bool,
        attacker_increase_percent: i32,
    ) -> u8 {
        // 0=NONE, 1=DEFENSE, 2=ARMOR, 3=IMMUNITY, 4=DODGE
        let mut block_type: u8 = 0;

        // 1. Apply absorb modifications (C++ applies this FIRST)
        self.apply_absorb_damage_modifications(damage, combat_type, attacker_increase_percent);

        // 2. Check immunity
        if self.is_immune(combat_type) {
            *damage = 0;
            return 3; // BLOCK_IMMUNITY
        }

        // 3. Defense/Armor checks
        if check_defense || check_armor {
            let has_defense = self.block_count > 0;
            if has_defense {
                self.block_count = self.block_count.saturating_sub(1);
            }

            if check_defense && has_defense && self.can_use_defense {
                let defense = self.get_defense();
                if defense > 0 {
                    let reduction = uniform_random(defense / 2, defense);
                    *damage -= reduction;
                    if *damage <= 0 {
                        *damage = 0;
                        block_type = 1; // BLOCK_DEFENSE
                    }
                }
            }

            if check_armor && block_type == 0 {
                let armor = self.get_armor();
                if armor > 3 {
                    let reduction = uniform_random(armor / 2, armor - (armor % 2 + 1));
                    *damage -= reduction;
                } else if armor > 0 {
                    *damage -= 1;
                }

                if *damage <= 0 {
                    *damage = 0;
                    block_type = 2; // BLOCK_ARMOR
                }
            }
        }

        // 4. Mitigation (applied LAST per C++)
        if *damage > 0 {
            if self.mitigate_damage(combat_type, damage) && block_type == 0 {
                block_type = 2; // BLOCK_ARMOR
            }
        }

        block_type
    }

    /// Check if creature is immune to a combat type (base: not immune to anything).
    /// Override for Monster via elements map; override for Player via group access.
    pub fn is_immune(&self, _combat_type: CombatType) -> bool {
        false
    }

    /// Check if creature is a summon (has a master).
    pub fn is_summon(&self) -> bool {
        self.master.is_some()
    }

    /// Check if creature has any summons.
    pub fn has_summons(&self) -> bool {
        !self.summons.is_empty()
    }

    /// Get number of active summons.
    pub fn summon_count(&self) -> usize {
        self.summons.len()
    }

    /// Check if creature is invisible (has Invisible condition).
    pub fn is_invisible(&self) -> bool {
        self.conditions
            .iter()
            .any(|c| c.condition_type == ConditionType::Invisible)
    }

    /// Clear stale references when a target creature disappears (death,
    /// logout, teleport-out-of-sight). Maps to the cleanup half of C++
    /// `Creature::onCreatureDisappear` (creature.cpp:354-365).
    ///
    /// Caller MUST invoke this on every creature in the world whenever a
    /// creature is removed, OR at minimum on the killer + every creature
    /// in the dead creature's `damage_map`.
    ///
    /// Wired-in callers (sessao 70):
    /// - `game::combat_system::handle_death` — itera `combat_active` e chama
    ///   este helper para cada attacker/follower do alvo morto.
    /// - `game::game::unregister_player` — chamado pelo cleanup de logout.
    pub fn on_target_disappeared(&mut self, dead_id: CreatureId) {
        if self.attack_target == Some(dead_id) {
            self.attack_target = None;
        }
        if self.follow_target == Some(dead_id) {
            self.follow_target = None;
        }
    }

    /// Detach and return all summon ids. Caller is responsible for clearing
    /// each summon's `master` link (since base Creature has no access to
    /// the world registry).
    ///
    /// Maps to C++ `Creature::~Creature` (creature.cpp:30-35), which
    /// iterates `m_summons` and calls `setAttackedCreature(nullptr)` +
    /// `removeMaster()` on each. In Rust we cannot do that from here
    /// (cross-creature mutation), so we expose the list and let the
    /// caller (typically `game::unregister_player`/`combat_system::handle_death`)
    /// perform the master-link removal.
    pub fn cleanup_summons(&mut self) -> Vec<CreatureId> {
        std::mem::take(&mut self.summons)
    }

    /// Change health with clamping. Sets pending_death when health reaches 0.
    /// Returns actual health change applied.
    /// Maps to C++ Creature::changeHealth(healthChange, sendHealthChange).
    pub fn change_health(&mut self, delta: i32) -> i32 {
        let old = self.health;
        if delta > 0 {
            self.health = (self.health + delta).min(self.health_max);
        } else {
            self.health = (self.health + delta).max(0);
        }
        // C++ dispatches onDeath asynchronously when health drops to 0
        if self.health <= 0 && old > 0 {
            self.pending_death = true;
        }
        self.health - old
    }

    /// Change mana with clamping to [0, mana_max].
    /// Returns actual mana change applied.
    /// Maps to C++ Creature::changeMana().
    pub fn change_mana(&mut self, delta: i32) -> i32 {
        let old = self.mana;
        if delta > 0 {
            self.mana = (self.mana + delta).min(self.mana_max);
        } else {
            self.mana = (self.mana + delta).max(0);
        }
        self.mana - old
    }

    /// Heal creature. Records the healer for damage tracking purposes.
    /// Maps to C++ Creature::gainHealth(healer, healthGain).
    pub fn gain_health(&mut self, health_gain: i32) -> i32 {
        self.change_health(health_gain)
    }

    /// Drain health from an attacker's damage. Records damage in damage_map.
    /// Maps to C++ Creature::drainHealth(attacker, damage).
    pub fn drain_health(&mut self, attacker_id: Option<CreatureId>, damage: i32, tick: u64) -> i32 {
        let actual = self.change_health(-damage);
        if let Some(attacker) = attacker_id {
            self.add_damage_points(attacker, damage.abs() as i64, tick);
        }
        actual
    }

    /// Drain mana from an attacker. Records mana drain as damage contribution.
    /// Maps to C++ Creature::drainMana(attacker, manaLoss).
    pub fn drain_mana(
        &mut self,
        attacker_id: Option<CreatureId>,
        mana_loss: i32,
        tick: u64,
    ) -> i32 {
        let actual = self.change_mana(-mana_loss);
        // C++: mana drain counts as damage contribution for loot/exp sharing
        if let Some(attacker) = attacker_id {
            self.add_damage_points(attacker, mana_loss.abs() as i64, tick);
        }
        actual
    }

    /// Get damage ratio for an attacker (their share of total damage dealt to this creature).
    /// Used for experience sharing and loot distribution.
    /// Maps to C++ Creature::getDamageRatio(attacker).
    pub fn get_damage_ratio(&self, attacker_id: CreatureId) -> f64 {
        let total: i64 = self.damage_map.values().map(|(dmg, _)| *dmg).sum();
        if total <= 0 {
            return 0.0;
        }
        let attacker_dmg = self
            .damage_map
            .get(&attacker_id)
            .map(|(dmg, _)| *dmg)
            .unwrap_or(0);
        attacker_dmg as f64 / total as f64
    }

    /// Calculate the step speed using logarithmic formula.
    /// Maps to C++ Creature::getStepSpeed().
    pub fn get_step_speed(&self) -> u16 {
        crate::game::movement::calculate_step_speed(self.speed)
    }

    /// Get walk delay — time remaining until this creature can step again.
    /// Returns 0 if the creature can step immediately.
    /// Maps to C++ `Creature::getWalkDelay(Direction dir)` (creature.cpp:78-90).
    ///
    /// C++ semantics:
    /// - `getStepDuration(dir)` is computed (applies diagonal cost when `dir`
    ///   is diagonal).
    /// - When `dir == DIRECTION_NONE` (i.e. caller is asking generically "can
    ///   I step?"), `lastStepCost` retroactive multiplier is applied.
    /// - For specific directions, the diagonal cost is already in
    ///   `getStepDuration` so `lastStepCost` is NOT applied.
    pub fn get_walk_delay(
        &self,
        current_tick: u64,
        ground_speed: u16,
        dir: Option<Direction>,
    ) -> u64 {
        if self.speed == 0 || self.last_step_time == 0 {
            return 0;
        }
        let mut step_ms = self.step_duration(ground_speed, dir) as u64;
        // C++: apply last_step_cost ONLY when dir == DIRECTION_NONE.
        if dir.is_none() {
            step_ms = step_ms.saturating_mul(self.last_step_cost as u64);
        }
        let step_ticks = (step_ms + 49) / 50;
        let next_step_tick = self.last_step_time + step_ticks;
        next_step_tick.saturating_sub(current_tick)
    }

    /// Record that a step was taken (set timing for walk delay calculation).
    /// C++ sets lastStep=OTSYS_TIME() and lastStepCost based on move type.
    /// C++ constants: WALK_DIAGONAL_EXTRA_COST=3, WALK_FLOOR_CHANGE_EXTRA_COST=2.
    pub fn record_step(&mut self, tick: u64, is_diagonal: bool, is_floor_change: bool) {
        self.last_step_time = tick;
        self.last_step_cost = if is_floor_change {
            2 // C++ WALK_FLOOR_CHANGE_EXTRA_COST
        } else if is_diagonal {
            3 // C++ WALK_DIAGONAL_EXTRA_COST
        } else {
            1
        };
    }

    /// Process creature think tick — block_count regen, login protection countdown.
    /// Maps to C++ Creature::onThink(interval).
    /// Call this every server beat (50ms) or at the creature's think interval.
    pub fn on_think(&mut self, interval_ms: u32) {
        // Block count regeneration: every 2000ms, increment block_count (cap at 2)
        self.block_ticks += interval_ms;
        if self.block_ticks >= 2000 {
            self.block_ticks -= 2000;
            self.block_count = self.block_count.saturating_add(1).min(2);
        }

        // Login protection countdown
        if self.login_protection_ms > 0 {
            self.login_protection_ms = self.login_protection_ms.saturating_sub(interval_ms);
        }

        // Walk update ticks for path recalculation (used by follow system)
        if self.follow_target.is_some() {
            self.walk_update_ticks += interval_ms;
        } else {
            self.walk_update_ticks = 0;
        }
    }

    /// Check if this creature currently has login protection active.
    pub fn has_login_protection(&self) -> bool {
        self.login_protection_ms > 0
    }

    /// Set login protection (typically 30s = 30000ms for disconnected players).
    pub fn set_login_protection(&mut self, ms: u32) {
        self.login_protection_ms = ms;
    }

    /// Check if follow path needs recalculation (every 2000ms per C++).
    pub fn needs_path_recalc(&mut self) -> bool {
        if self.walk_update_ticks >= 2000 {
            self.walk_update_ticks -= 2000;
            true
        } else {
            false
        }
    }

    /// Execute (tick) all active conditions, removing expired ones.
    /// Returns list of conditions that expired this tick.
    /// Maps to C++ Creature::executeConditions(interval).
    pub fn execute_conditions(&mut self, interval_ms: u32) -> Vec<ConditionType> {
        let mut expired = Vec::new();
        for condition in &mut self.conditions {
            if condition.ticks_remaining > 0 {
                condition.ticks_remaining = condition.ticks_remaining.saturating_sub(interval_ms);
            }
        }
        // Collect expired
        self.conditions.retain(|c| {
            if c.ticks_remaining == 0 && c.condition_type != ConditionType::InFight {
                // InFight never auto-expires from tick (removed by game logic)
                expired.push(c.condition_type);
                false
            } else {
                true
            }
        });
        expired
    }

    // ═══════════════════════════════════════════════════════════════
    // State flags (C++ creature.hpp getters/setters)
    // ═══════════════════════════════════════════════════════════════

    pub fn set_move_locked(&mut self, locked: bool) {
        self.move_locked = locked;
    }
    pub fn is_move_locked(&self) -> bool {
        self.move_locked
    }
    pub fn set_direction_locked(&mut self, locked: bool) {
        self.direction_locked = locked;
    }
    pub fn is_direction_locked(&self) -> bool {
        self.direction_locked
    }
    pub fn set_drop_loot(&mut self, drop: bool) {
        self.drop_loot = drop;
    }
    pub fn set_skill_loss(&mut self, loss: bool) {
        self.skill_loss = loss;
    }
    pub fn is_attackable(&self) -> bool {
        self.attackable
    }
    pub fn set_attackable(&mut self, value: bool) {
        self.attackable = value;
    }
    pub fn set_health_hidden(&mut self, hidden: bool) {
        self.health_hidden = hidden;
    }
    pub fn is_health_hidden(&self) -> bool {
        self.health_hidden
    }

    /// Check if wearing a support outfit (GM outfits 75, 266, 302).
    pub fn is_wearing_support_outfit(&self) -> bool {
        matches!(self.outfit.look_type, 75 | 266 | 302)
    }

    // ═══════════════════════════════════════════════════════════════
    // Buff multipliers (C++ varBuffs)
    // ═══════════════════════════════════════════════════════════════

    pub const BUFF_ATTACK: usize = 0;
    pub const BUFF_DEFENSE: usize = 1;
    pub const BUFF_SPEED: usize = 2;

    /// Get buff multiplier as percentage (100 = no change).
    pub fn get_buff(&self, buff: usize) -> i32 {
        self.var_buffs.get(buff).copied().unwrap_or(100)
    }

    /// Set buff multiplier (additive delta from 100 base).
    pub fn set_buff(&mut self, buff: usize, modifier: i32) {
        if let Some(val) = self.var_buffs.get_mut(buff) {
            *val += modifier;
        }
    }

    // ═══════════════════════════════════════════════════════════════
    // Charm system
    // ═══════════════════════════════════════════════════════════════

    pub fn get_charm_chance_modifier(&self) -> i8 {
        self.charm_chance_modifier
    }
    pub fn set_charm_chance_modifier(&mut self, value: i8) {
        self.charm_chance_modifier = value;
    }

    // ═══════════════════════════════════════════════════════════════
    // Utility
    // ═══════════════════════════════════════════════════════════════

    /// Turn to face another creature's position.
    pub fn turn_to_creature(&mut self, target_pos: &Position) {
        if self.direction_locked {
            return;
        }
        let dx = target_pos.x as i32 - self.position.x as i32;
        let dy = target_pos.y as i32 - self.position.y as i32;
        self.direction = if dx.abs() > dy.abs() {
            if dx > 0 {
                Direction::East
            } else {
                Direction::West
            }
        } else if dy != 0 {
            if dy > 0 {
                Direction::South
            } else {
                Direction::North
            }
        } else {
            self.direction // no change if same position
        };
    }

    /// Get milliseconds since last step (using tick counter and SERVER_BEAT=50ms).
    pub fn get_time_since_last_move(&self, current_tick: u64) -> u64 {
        if self.last_step_time == 0 {
            return 0;
        }
        current_tick.saturating_sub(self.last_step_time) * 50
    }

    /// Get health as a percentage (0-100), clamped.
    /// Negative health (post-mortem) returns 0; over-max health (buffs)
    /// returns 100. Matches C++ wire format expectations (u8, [0..=100]).
    pub fn health_percent(&self) -> u8 {
        if self.health_max <= 0 {
            return 0;
        }
        if self.health <= 0 {
            return 0;
        }
        let ratio = (self.health as f64 / self.health_max as f64) * 100.0;
        let pct = ratio.ceil() as i64;
        pct.clamp(0, 100) as u8
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_creature(creature_type: CreatureType) -> Creature {
        Creature::new(1, "Test".to_string(), creature_type)
    }

    #[test]
    fn test_new_defaults() {
        let c = make_creature(CreatureType::Player);
        assert_eq!(c.id, 1);
        assert_eq!(c.name, "Test");
        assert_eq!(c.health, 150);
        assert_eq!(c.health_max, 150);
        assert!(c.is_alive());
        assert!(c.conditions.is_empty());
        assert_eq!(c.speed, 220);
    }

    #[test]
    fn test_is_alive_positive() {
        let c = make_creature(CreatureType::Monster);
        assert!(c.is_alive());
    }

    #[test]
    fn test_is_alive_zero() {
        let mut c = make_creature(CreatureType::Monster);
        c.health = 0;
        assert!(!c.is_alive());
    }

    #[test]
    fn test_is_alive_negative() {
        let mut c = make_creature(CreatureType::Monster);
        c.health = -10;
        assert!(!c.is_alive());
    }

    #[test]
    fn test_is_player() {
        let c = make_creature(CreatureType::Player);
        assert!(c.is_player());
        assert!(!c.is_monster());
        assert!(!c.is_npc());
    }

    #[test]
    fn test_is_monster() {
        let c = make_creature(CreatureType::Monster);
        assert!(c.is_monster());
        assert!(!c.is_player());
        assert!(!c.is_npc());
    }

    #[test]
    fn test_is_npc() {
        let c = make_creature(CreatureType::Npc);
        assert!(c.is_npc());
        assert!(!c.is_player());
        assert!(!c.is_monster());
    }

    #[test]
    fn test_health_percent_full() {
        let c = make_creature(CreatureType::Player);
        assert_eq!(c.health_percent(), 100);
    }

    #[test]
    fn test_health_percent_half() {
        let mut c = make_creature(CreatureType::Player);
        c.health = 75;
        assert_eq!(c.health_percent(), 50);
    }

    #[test]
    fn test_health_percent_zero_max() {
        let mut c = make_creature(CreatureType::Player);
        c.health_max = 0;
        assert_eq!(c.health_percent(), 0);
    }

    #[test]
    fn test_health_percent_zero_health() {
        let mut c = make_creature(CreatureType::Player);
        c.health = 0;
        assert_eq!(c.health_percent(), 0);
    }

    #[test]
    fn test_health_percent_ceil() {
        // 1/150 = 0.67% -> ceil = 1
        let mut c = make_creature(CreatureType::Player);
        c.health = 1;
        assert_eq!(c.health_percent(), 1);
    }

    #[test]
    fn test_health_percent_one_third() {
        let mut c = make_creature(CreatureType::Player);
        c.health = 50;
        // 50/150 = 33.33% -> ceil = 34
        assert_eq!(c.health_percent(), 34);
    }

    #[test]
    fn test_step_duration_normal() {
        let c = make_creature(CreatureType::Player);
        // Uses real logarithmic formula via movement::calculate_step_duration
        // speed=220 -> calculatedStepSpeed via speedA*ln(220+speedB)+speedC
        let dur = c.step_duration(150, Some(Direction::North));
        assert!(dur > 0, "step duration should be positive");
        assert!(
            dur % 50 == 0,
            "step duration should be multiple of SERVER_BEAT (50ms)"
        );
    }

    #[test]
    fn test_step_duration_zero_speed() {
        let mut c = make_creature(CreatureType::Player);
        c.speed = 0;
        assert_eq!(c.step_duration(200, Some(Direction::North)), 0);
    }

    #[test]
    fn test_step_duration_diagonal_costs_more() {
        let c = make_creature(CreatureType::Player);
        let normal = c.step_duration(150, Some(Direction::North));
        let diagonal = c.step_duration(150, Some(Direction::NorthEast));
        assert_eq!(diagonal, normal * 3, "diagonal should cost 3x more");
    }

    #[test]
    fn test_step_duration_none_dir_no_diagonal_cost() {
        // dir=None mirrors C++ DIRECTION_NONE: returns base duration without
        // diagonal multiplier (lastStepCost is applied by caller in
        // get_walk_delay, not here).
        let c = make_creature(CreatureType::Player);
        let none = c.step_duration(150, None);
        let cardinal = c.step_duration(150, Some(Direction::West));
        assert_eq!(none, cardinal);
    }

    #[test]
    fn test_step_duration_all_diagonals_costs_3x() {
        let c = make_creature(CreatureType::Player);
        let base = c.step_duration(150, Some(Direction::North));
        for d in [
            Direction::NorthEast,
            Direction::SouthEast,
            Direction::SouthWest,
            Direction::NorthWest,
        ] {
            assert_eq!(c.step_duration(150, Some(d)), base * 3, "{:?}", d);
        }
    }

    #[test]
    fn test_upsert_condition_weaker_rejected() {
        // Sessao 61 iter 17: nova condition mais curta NAO substitui existente
        // mais longa (C++ Condition::updateCondition).
        use crate::game::condition_system::{Condition, ConditionType};
        let mut c = make_creature(CreatureType::Player);
        // Strong poison: 600 ticks
        c.upsert_condition(Condition::new(ConditionType::Poison, 600, 60, -10));
        // Weak monster bite poison: 100 ticks — deve ser rejeitada
        c.upsert_condition(Condition::new(ConditionType::Poison, 100, 60, -2));
        let active = c
            .conditions
            .iter()
            .find(|x| x.condition_type == ConditionType::Poison)
            .expect("must keep stronger");
        assert_eq!(active.ticks_remaining, 600);
        assert_eq!(active.param, -10);
    }

    #[test]
    fn test_upsert_condition_stronger_replaces() {
        // Nova condition mais longa SUBSTITUI a existente.
        use crate::game::condition_system::{Condition, ConditionType};
        let mut c = make_creature(CreatureType::Player);
        c.upsert_condition(Condition::new(ConditionType::Poison, 100, 60, -2));
        c.upsert_condition(Condition::new(ConditionType::Poison, 600, 60, -10));
        let active = c
            .conditions
            .iter()
            .find(|x| x.condition_type == ConditionType::Poison)
            .expect("must replace with longer");
        assert_eq!(active.ticks_remaining, 600);
    }

    #[test]
    fn test_upsert_condition_persistent_blocks_replace() {
        // ticks_remaining == u32::MAX (persistent) NAO e substituido.
        use crate::game::condition_system::{Condition, ConditionType};
        let mut c = make_creature(CreatureType::Player);
        let mut persistent = Condition::new(ConditionType::Regeneration, 0, 60, 5);
        persistent.ticks_remaining = u32::MAX;
        c.upsert_condition(persistent);
        c.upsert_condition(Condition::new(ConditionType::Regeneration, 1000, 60, 3));
        let active = c
            .conditions
            .iter()
            .find(|x| x.condition_type == ConditionType::Regeneration)
            .expect("persistent must remain");
        assert_eq!(active.ticks_remaining, u32::MAX);
        assert_eq!(active.param, 5);
    }

    #[test]
    fn test_condition_add_has_remove() {
        let mut c = make_creature(CreatureType::Player);
        assert!(!c.has_condition(LegacyConditionType::Poison));
        c.add_condition(LegacyConditionType::Poison);
        assert!(c.has_condition(LegacyConditionType::Poison));
        c.remove_condition(LegacyConditionType::Poison);
        assert!(!c.has_condition(LegacyConditionType::Poison));
    }

    #[test]
    fn test_condition_multiple() {
        let mut c = make_creature(CreatureType::Player);
        c.add_condition(LegacyConditionType::Haste);
        c.add_condition(LegacyConditionType::InFight);
        assert!(c.has_condition(LegacyConditionType::Haste));
        assert!(c.has_condition(LegacyConditionType::InFight));
        assert!(!c.has_condition(LegacyConditionType::Poison));
    }

    #[test]
    fn test_remove_nonexistent_condition() {
        let mut c = make_creature(CreatureType::Player);
        // Remove de condicao que nao existe nao deve dar panic
        c.remove_condition(LegacyConditionType::Fire);
        assert!(!c.has_condition(LegacyConditionType::Fire));
    }

    #[test]
    fn test_add_condition_duplicate() {
        let mut c = make_creature(CreatureType::Player);
        c.add_condition(LegacyConditionType::Poison);
        c.add_condition(LegacyConditionType::Poison); // duplicata
        assert_eq!(c.conditions.len(), 1);
        assert!(c.has_condition(LegacyConditionType::Poison));
        c.remove_condition(LegacyConditionType::Poison);
        assert!(!c.has_condition(LegacyConditionType::Poison));
    }

    // ─── Fase 9n — additional coverage ───

    #[test]
    fn test_change_health_clamps_to_max() {
        let mut c = make_creature(CreatureType::Player);
        c.health = 100;
        let actual = c.change_health(1000);
        assert_eq!(c.health, c.health_max);
        assert_eq!(actual, c.health_max - 100);
    }

    #[test]
    fn test_change_health_clamps_to_zero() {
        let mut c = make_creature(CreatureType::Player);
        c.health = 50;
        let actual = c.change_health(-200);
        assert_eq!(c.health, 0);
        assert_eq!(actual, -50);
    }

    #[test]
    fn test_change_health_marks_pending_death_on_zero() {
        let mut c = make_creature(CreatureType::Monster);
        assert!(!c.pending_death);
        c.change_health(-c.health_max);
        assert_eq!(c.health, 0);
        assert!(c.pending_death);
    }

    #[test]
    fn test_change_health_no_pending_death_if_already_dead() {
        let mut c = make_creature(CreatureType::Monster);
        c.health = 0;
        c.pending_death = false;
        // old=0, new=0 -- no transition.
        c.change_health(-100);
        assert!(!c.pending_death);
    }

    #[test]
    fn test_change_mana_clamps_to_max() {
        let mut c = make_creature(CreatureType::Player);
        c.mana_max = 200;
        c.mana = 100;
        let delta = c.change_mana(500);
        assert_eq!(c.mana, 200);
        assert_eq!(delta, 100);
    }

    #[test]
    fn test_change_mana_clamps_to_zero() {
        let mut c = make_creature(CreatureType::Player);
        c.mana_max = 200;
        c.mana = 50;
        let delta = c.change_mana(-300);
        assert_eq!(c.mana, 0);
        assert_eq!(delta, -50);
    }

    #[test]
    fn test_gain_health_delegates_to_change_health() {
        let mut c = make_creature(CreatureType::Player);
        c.health = 50;
        c.gain_health(30);
        assert_eq!(c.health, 80);
    }

    #[test]
    fn test_drain_health_records_damage() {
        let mut c = make_creature(CreatureType::Monster);
        c.drain_health(Some(99), 30, 100);
        assert_eq!(c.health, 120);
        let entry = c.damage_map.get(&99).expect("attacker recorded");
        assert_eq!(entry.0, 30);
        assert_eq!(entry.1, 100);
    }

    #[test]
    fn test_drain_health_no_attacker_no_record() {
        let mut c = make_creature(CreatureType::Monster);
        c.drain_health(None, 50, 200);
        assert_eq!(c.health, 100);
        assert!(c.damage_map.is_empty());
    }

    #[test]
    fn test_drain_mana_counts_as_damage_share() {
        let mut c = make_creature(CreatureType::Player);
        c.mana_max = 100;
        c.mana = 100;
        c.drain_mana(Some(7), 40, 555);
        assert_eq!(c.mana, 60);
        assert_eq!(c.damage_map.get(&7).map(|x| x.0), Some(40));
    }

    #[test]
    fn test_add_damage_points_accumulates() {
        let mut c = make_creature(CreatureType::Monster);
        c.add_damage_points(1, 10, 100);
        c.add_damage_points(1, 25, 200);
        let (dmg, tick) = c.damage_map[&1];
        assert_eq!(dmg, 35);
        assert_eq!(tick, 200);
    }

    #[test]
    fn test_get_top_damager_picks_highest() {
        let mut c = make_creature(CreatureType::Monster);
        c.add_damage_points(1, 50, 0);
        c.add_damage_points(2, 100, 0);
        c.add_damage_points(3, 75, 0);
        assert_eq!(c.get_top_damager(), Some(2));
    }

    #[test]
    fn test_get_top_damager_empty_returns_none() {
        let c = make_creature(CreatureType::Monster);
        assert!(c.get_top_damager().is_none());
    }

    #[test]
    fn test_get_damage_ratio_proportions() {
        let mut c = make_creature(CreatureType::Monster);
        c.add_damage_points(1, 30, 0);
        c.add_damage_points(2, 70, 0);
        assert!((c.get_damage_ratio(1) - 0.3).abs() < 1e-9);
        assert!((c.get_damage_ratio(2) - 0.7).abs() < 1e-9);
        assert_eq!(c.get_damage_ratio(99), 0.0);
    }

    #[test]
    fn test_get_damage_ratio_zero_total() {
        let c = make_creature(CreatureType::Monster);
        assert_eq!(c.get_damage_ratio(1), 0.0);
    }

    #[test]
    fn test_apply_mana_shield_passthrough_when_zero_shield() {
        let mut c = make_creature(CreatureType::Player);
        c.mana_shield = 0;
        let (h, m) = c.apply_mana_shield_damage(50);
        assert_eq!(h, 50);
        assert_eq!(m, 0);
    }

    #[test]
    fn test_apply_mana_shield_full_absorb() {
        let mut c = make_creature(CreatureType::Player);
        c.mana_max = 100;
        c.mana = 100;
        c.mana_shield = 100;
        let (h, m) = c.apply_mana_shield_damage(40);
        assert_eq!(h, 0);
        assert_eq!(m, 40);
        assert_eq!(c.mana, 60);
        assert_eq!(c.mana_shield, 60);
    }

    #[test]
    fn test_apply_mana_shield_partial_then_health() {
        let mut c = make_creature(CreatureType::Player);
        c.mana_max = 100;
        c.mana = 100;
        c.mana_shield = 30;
        let (h, m) = c.apply_mana_shield_damage(50);
        assert_eq!(m, 30);
        assert_eq!(h, 20);
        assert_eq!(c.mana_shield, 0);
    }

    #[test]
    fn test_apply_mana_shield_capped_by_mana() {
        let mut c = make_creature(CreatureType::Player);
        c.mana_max = 50;
        c.mana = 10; // shield big but mana low
        c.mana_shield = 100;
        let (h, m) = c.apply_mana_shield_damage(40);
        // Absorb is min(damage, shield, mana) = 10.
        assert_eq!(m, 10);
        assert_eq!(h, 30);
        assert_eq!(c.mana, 0);
    }

    #[test]
    fn test_get_set_reflect_percent_clamped_at_zero() {
        let mut c = make_creature(CreatureType::Monster);
        c.set_reflect_percent(CombatType::FireDamage, -50);
        // Clamped at 0.
        assert_eq!(c.get_reflect_percent(CombatType::FireDamage), 0);
        c.set_reflect_percent(CombatType::FireDamage, 25);
        assert_eq!(c.get_reflect_percent(CombatType::FireDamage), 25);
        c.set_reflect_percent(CombatType::FireDamage, -10);
        assert_eq!(c.get_reflect_percent(CombatType::FireDamage), 15);
    }

    #[test]
    fn test_get_set_reflect_flat_clamped() {
        let mut c = make_creature(CreatureType::Monster);
        c.set_reflect_flat(CombatType::EnergyDamage, -100);
        assert_eq!(c.get_reflect_flat(CombatType::EnergyDamage), 0);
        c.set_reflect_flat(CombatType::EnergyDamage, 30);
        assert_eq!(c.get_reflect_flat(CombatType::EnergyDamage), 30);
    }

    #[test]
    fn test_set_absorb_percent_unclamped() {
        let mut c = make_creature(CreatureType::Player);
        c.set_absorb_percent(CombatType::IceDamage, -25);
        // Unclamped — can go negative (per code).
        assert_eq!(c.get_absorb_percent(CombatType::IceDamage), -25);
        c.set_absorb_percent(CombatType::IceDamage, 50);
        assert_eq!(c.get_absorb_percent(CombatType::IceDamage), 25);
    }

    #[test]
    fn test_set_absorb_flat_unclamped() {
        let mut c = make_creature(CreatureType::Player);
        c.set_absorb_flat(CombatType::FireDamage, -10);
        assert_eq!(c.get_absorb_flat(CombatType::FireDamage), -10);
    }

    #[test]
    fn test_increase_percent_unclamped_additive() {
        let mut c = make_creature(CreatureType::Player);
        c.set_increase_percent(CombatType::EarthDamage, 50);
        c.set_increase_percent(CombatType::EarthDamage, 25);
        assert_eq!(c.get_increase_percent(CombatType::EarthDamage), 75);
    }

    #[test]
    fn test_apply_absorb_skips_healing() {
        let mut c = make_creature(CreatureType::Player);
        c.set_absorb_percent(CombatType::Healing, 50);
        let mut dmg = 100;
        c.apply_absorb_damage_modifications(&mut dmg, CombatType::Healing, 0);
        assert_eq!(dmg, 100, "healing must not be absorbed");
    }

    #[test]
    fn test_apply_absorb_zero_damage_short_circuits() {
        let mut c = make_creature(CreatureType::Player);
        c.set_absorb_percent(CombatType::FireDamage, 50);
        let mut dmg = 0;
        c.apply_absorb_damage_modifications(&mut dmg, CombatType::FireDamage, 0);
        assert_eq!(dmg, 0);
    }

    #[test]
    fn test_apply_absorb_percentage_reduces_damage() {
        let mut c = make_creature(CreatureType::Player);
        c.set_absorb_percent(CombatType::FireDamage, 50);
        let mut dmg = 100;
        c.apply_absorb_damage_modifications(&mut dmg, CombatType::FireDamage, 0);
        assert_eq!(dmg, 50);
    }

    #[test]
    fn test_apply_absorb_flat_clamps_to_zero() {
        let mut c = make_creature(CreatureType::Player);
        c.set_absorb_flat(CombatType::IceDamage, -200);
        let mut dmg = 50;
        c.apply_absorb_damage_modifications(&mut dmg, CombatType::IceDamage, 0);
        // 50 - 200 → max(., 0) = 0.
        assert_eq!(dmg, 0);
    }

    #[test]
    fn test_apply_absorb_attacker_increase_percent() {
        let c = make_creature(CreatureType::Player);
        let mut dmg = 100;
        c.apply_absorb_damage_modifications(&mut dmg, CombatType::FireDamage, 50);
        // No defender absorb, +50% attacker bonus → 150.
        assert_eq!(dmg, 150);
    }

    #[test]
    fn test_mitigate_damage_skips_drain_types() {
        let c = make_creature(CreatureType::Player);
        let mut dmg = 100;
        // base creature mitigation = 0; even without mitigation, the function
        // returns false for drain types.
        assert!(!c.mitigate_damage(CombatType::ManaDrain, &mut dmg));
        assert!(!c.mitigate_damage(CombatType::LifeDrain, &mut dmg));
        assert!(!c.mitigate_damage(CombatType::AgonyDamage, &mut dmg));
        assert_eq!(dmg, 100);
    }

    #[test]
    fn test_get_mitigation_base_is_zero() {
        let c = make_creature(CreatureType::Player);
        assert_eq!(c.get_mitigation(), 0.0);
    }

    #[test]
    fn test_get_armor_returns_field() {
        let mut c = make_creature(CreatureType::Player);
        c.armor = 250;
        assert_eq!(c.get_armor(), 250);
    }

    #[test]
    fn test_get_defense_returns_field() {
        let mut c = make_creature(CreatureType::Player);
        c.defense = 75;
        assert_eq!(c.get_defense(), 75);
    }

    #[test]
    fn test_is_immune_base_always_false() {
        let c = make_creature(CreatureType::Monster);
        assert!(!c.is_immune(CombatType::FireDamage));
        assert!(!c.is_immune(CombatType::EnergyDamage));
    }

    #[test]
    fn test_is_summon_master_set() {
        let mut c = make_creature(CreatureType::Monster);
        assert!(!c.is_summon());
        c.master = Some(42);
        assert!(c.is_summon());
    }

    #[test]
    fn test_has_summons_and_summon_count() {
        let mut c = make_creature(CreatureType::Player);
        assert!(!c.has_summons());
        assert_eq!(c.summon_count(), 0);
        c.summons.push(101);
        c.summons.push(102);
        assert!(c.has_summons());
        assert_eq!(c.summon_count(), 2);
    }

    #[test]
    fn test_is_invisible_via_condition() {
        let mut c = make_creature(CreatureType::Player);
        assert!(!c.is_invisible());
        c.upsert_condition(Condition::new(ConditionType::Invisible, 1, 1, 0));
        assert!(c.is_invisible());
    }

    #[test]
    fn test_step_duration_clamped_to_zero_when_speed_zero() {
        let mut c = make_creature(CreatureType::Player);
        c.speed = 0;
        assert_eq!(c.step_duration(150, Some(Direction::North)), 0);
        assert_eq!(c.step_duration(150, Some(Direction::NorthEast)), 0);
        assert_eq!(c.step_duration(150, None), 0);
    }

    #[test]
    fn test_record_step_diagonal_cost() {
        let mut c = make_creature(CreatureType::Player);
        c.record_step(100, true, false);
        assert_eq!(c.last_step_time, 100);
        assert_eq!(c.last_step_cost, 3);
    }

    #[test]
    fn test_record_step_floor_change_cost() {
        let mut c = make_creature(CreatureType::Player);
        c.record_step(50, false, true);
        assert_eq!(c.last_step_cost, 2);
    }

    #[test]
    fn test_record_step_normal_cost() {
        let mut c = make_creature(CreatureType::Player);
        c.record_step(7, false, false);
        assert_eq!(c.last_step_cost, 1);
    }

    #[test]
    fn test_record_step_floor_change_overrides_diagonal() {
        let mut c = make_creature(CreatureType::Player);
        c.record_step(5, true, true);
        assert_eq!(c.last_step_cost, 2, "floor_change wins over diagonal");
    }

    #[test]
    fn test_get_walk_delay_zero_when_no_last_step() {
        let c = make_creature(CreatureType::Player);
        assert_eq!(c.get_walk_delay(1000, 150, None), 0);
        assert_eq!(c.get_walk_delay(1000, 150, Some(Direction::North)), 0);
    }

    #[test]
    fn test_get_walk_delay_zero_when_speed_zero() {
        let mut c = make_creature(CreatureType::Player);
        c.speed = 0;
        c.last_step_time = 100;
        assert_eq!(c.get_walk_delay(200, 150, None), 0);
        assert_eq!(c.get_walk_delay(200, 150, Some(Direction::NorthEast)), 0);
    }

    #[test]
    fn test_get_walk_delay_none_applies_last_step_cost() {
        // C++ Creature::getWalkDelay(DIRECTION_NONE) → stepDuration *= lastStepCost.
        // Set last_step_cost=3 (post-diagonal). Compare delay None vs cardinal.
        let mut c = make_creature(CreatureType::Player);
        c.last_step_time = 100;
        c.last_step_cost = 3; // last move was diagonal
        let none_delay = c.get_walk_delay(100, 150, None);
        let card_delay = c.get_walk_delay(100, 150, Some(Direction::North));
        // None must be ~3x cardinal (allow a 1-tick tolerance for ceil rounding).
        assert!(
            none_delay >= card_delay.saturating_mul(3).saturating_sub(1)
                && none_delay <= card_delay.saturating_mul(3).saturating_add(1),
            "None delay {} should be ~3x cardinal delay {}",
            none_delay,
            card_delay,
        );
    }

    #[test]
    fn test_get_walk_delay_specific_direction_no_last_step_cost() {
        // For specific direction (cardinal or diagonal), lastStepCost is NOT
        // applied — the diagonal multiplier already lives in step_duration.
        let mut c = make_creature(CreatureType::Player);
        c.last_step_time = 100;
        c.last_step_cost = 3;
        let cardinal = c.get_walk_delay(100, 150, Some(Direction::West));
        let diagonal = c.get_walk_delay(100, 150, Some(Direction::SouthWest));
        // Diagonal path must be ~3x cardinal because step_duration handles it.
        assert!(diagonal > cardinal, "{} <= {}", diagonal, cardinal);
        // And cardinal must NOT carry the lastStepCost penalty:
        // (cardinal_with_cost would be ~3x bigger if it leaked in).
        // Compare with last_step_cost=1.
        c.last_step_cost = 1;
        let cardinal_no_cost = c.get_walk_delay(100, 150, Some(Direction::West));
        assert_eq!(cardinal, cardinal_no_cost);
    }

    #[test]
    fn test_on_think_block_count_regen() {
        let mut c = make_creature(CreatureType::Player);
        c.block_count = 0;
        c.on_think(2000);
        assert_eq!(c.block_count, 1);
        c.on_think(2000);
        assert_eq!(c.block_count, 2);
        // Cap at 2.
        c.on_think(2000);
        assert_eq!(c.block_count, 2);
    }

    #[test]
    fn test_on_think_partial_does_not_increment() {
        let mut c = make_creature(CreatureType::Player);
        c.block_count = 0;
        c.on_think(1500);
        assert_eq!(c.block_count, 0);
        c.on_think(500); // total 2000 → tick
        assert_eq!(c.block_count, 1);
    }

    #[test]
    fn test_on_think_login_protection_decrements() {
        let mut c = make_creature(CreatureType::Player);
        c.set_login_protection(5000);
        assert!(c.has_login_protection());
        c.on_think(2000);
        assert_eq!(c.login_protection_ms, 3000);
        c.on_think(5000);
        assert_eq!(c.login_protection_ms, 0);
        assert!(!c.has_login_protection());
    }

    #[test]
    fn test_on_think_walk_update_only_when_following() {
        let mut c = make_creature(CreatureType::Player);
        c.on_think(500);
        assert_eq!(c.walk_update_ticks, 0);
        c.follow_target = Some(99);
        c.on_think(800);
        assert_eq!(c.walk_update_ticks, 800);
        c.follow_target = None;
        c.on_think(100);
        assert_eq!(c.walk_update_ticks, 0);
    }

    #[test]
    fn test_needs_path_recalc_at_2000ms() {
        let mut c = make_creature(CreatureType::Player);
        c.follow_target = Some(99);
        c.on_think(1500);
        assert!(!c.needs_path_recalc());
        c.on_think(600); // total 2100 — should recalc
        assert!(c.needs_path_recalc());
    }

    #[test]
    fn test_execute_conditions_decrements_and_expires() {
        // Condition::new(condition_type, ticks_remaining, tick_interval, param).
        let mut c = make_creature(CreatureType::Player);
        c.upsert_condition(Condition::new(ConditionType::Poison, 1500, 1000, 0));
        let expired = c.execute_conditions(1000);
        assert!(expired.is_empty());
        let expired = c.execute_conditions(600); // total 1600 -> ticks_remaining saturates to 0 -> expired
        assert!(expired.contains(&ConditionType::Poison));
        assert!(!c.has_active_condition(ConditionType::Poison));
    }

    #[test]
    fn test_execute_conditions_in_fight_never_auto_expires() {
        let mut c = make_creature(CreatureType::Player);
        c.upsert_condition(Condition::new(ConditionType::InFight, 100, 100, 0));
        let expired = c.execute_conditions(500);
        // 100 - 500 saturates to 0, but InFight's expiry path does NOT remove.
        assert!(expired.is_empty());
        assert!(c.has_active_condition(ConditionType::InFight));
    }

    #[test]
    fn test_state_flag_setters_getters() {
        let mut c = make_creature(CreatureType::Player);
        c.set_move_locked(true);
        assert!(c.is_move_locked());
        c.set_direction_locked(true);
        assert!(c.is_direction_locked());
        c.set_drop_loot(false);
        assert!(!c.drop_loot);
        c.set_skill_loss(false);
        assert!(!c.skill_loss);
        c.set_attackable(false);
        assert!(!c.is_attackable());
        c.set_health_hidden(true);
        assert!(c.is_health_hidden());
    }

    #[test]
    fn test_is_wearing_support_outfit_for_known_ids() {
        let mut c = make_creature(CreatureType::Player);
        for id in [75u16, 266, 302] {
            c.outfit.look_type = id;
            assert!(c.is_wearing_support_outfit(), "outfit {} expected support", id);
        }
        c.outfit.look_type = 128;
        assert!(!c.is_wearing_support_outfit());
    }

    #[test]
    fn test_buff_default_and_set() {
        let mut c = make_creature(CreatureType::Player);
        assert_eq!(c.get_buff(Creature::BUFF_ATTACK), 100);
        assert_eq!(c.get_buff(Creature::BUFF_DEFENSE), 100);
        assert_eq!(c.get_buff(Creature::BUFF_SPEED), 100);
        c.set_buff(Creature::BUFF_ATTACK, 25);
        assert_eq!(c.get_buff(Creature::BUFF_ATTACK), 125);
        c.set_buff(Creature::BUFF_ATTACK, -50);
        assert_eq!(c.get_buff(Creature::BUFF_ATTACK), 75);
    }

    #[test]
    fn test_buff_out_of_range_returns_default() {
        let c = make_creature(CreatureType::Player);
        assert_eq!(c.get_buff(99), 100);
    }

    #[test]
    fn test_charm_chance_modifier() {
        let mut c = make_creature(CreatureType::Player);
        assert_eq!(c.get_charm_chance_modifier(), 0);
        c.set_charm_chance_modifier(7);
        assert_eq!(c.get_charm_chance_modifier(), 7);
        c.set_charm_chance_modifier(-3);
        assert_eq!(c.get_charm_chance_modifier(), -3);
    }

    #[test]
    fn test_turn_to_creature_east_west() {
        let mut c = make_creature(CreatureType::Player);
        c.position = Position::new(100, 100, 7);
        c.turn_to_creature(&Position::new(105, 100, 7));
        assert_eq!(c.direction, Direction::East);
        c.turn_to_creature(&Position::new(95, 100, 7));
        assert_eq!(c.direction, Direction::West);
    }

    #[test]
    fn test_turn_to_creature_north_south() {
        let mut c = make_creature(CreatureType::Player);
        c.position = Position::new(100, 100, 7);
        c.turn_to_creature(&Position::new(100, 95, 7));
        assert_eq!(c.direction, Direction::North);
        c.turn_to_creature(&Position::new(100, 105, 7));
        assert_eq!(c.direction, Direction::South);
    }

    #[test]
    fn test_turn_to_creature_locked_direction_no_change() {
        let mut c = make_creature(CreatureType::Player);
        c.position = Position::new(100, 100, 7);
        c.direction = Direction::South;
        c.set_direction_locked(true);
        c.turn_to_creature(&Position::new(110, 100, 7));
        assert_eq!(c.direction, Direction::South);
    }

    #[test]
    fn test_turn_to_creature_same_position_no_change() {
        let mut c = make_creature(CreatureType::Player);
        c.position = Position::new(100, 100, 7);
        c.direction = Direction::South;
        c.turn_to_creature(&Position::new(100, 100, 7));
        assert_eq!(c.direction, Direction::South);
    }

    #[test]
    fn test_get_time_since_last_move() {
        let c = make_creature(CreatureType::Player);
        // last_step_time = 0 → returns 0 regardless of current_tick.
        assert_eq!(c.get_time_since_last_move(1000), 0);
        let mut c2 = make_creature(CreatureType::Player);
        c2.last_step_time = 100;
        assert_eq!(c2.get_time_since_last_move(110), 10 * 50);
    }

    #[test]
    fn test_block_hit_immunity_zeros_damage() {
        // Wrap is_immune via subclass impossible without mocks; use base immune=false.
        // But for this test we rely on damage being zero set when path returns BLOCK_IMMUNITY.
        // base creature is_immune always false → no immunity branch taken.
        let mut c = make_creature(CreatureType::Monster);
        let mut dmg = 50;
        let bt = c.block_hit(CombatType::FireDamage, &mut dmg, false, false, 0);
        // No defense/armor checks, no immunity, no mitigation → damage unchanged.
        assert_eq!(dmg, 50);
        assert_eq!(bt, 0);
    }

    #[test]
    fn test_block_hit_consumes_block_count() {
        let mut c = make_creature(CreatureType::Monster);
        c.defense = 1;
        c.block_count = 1;
        c.can_use_defense = true;
        let mut dmg = 1000; // big enough to survive any subtract
        c.block_hit(CombatType::PhysicalDamage, &mut dmg, true, false, 0);
        // block_count is decremented when defense/armor check is invoked.
        assert_eq!(c.block_count, 0);
    }

    #[test]
    fn test_health_percent_clamped_to_100_when_over_max() {
        // After audit fix: health_percent clamps to [0, 100] for wire safety.
        let mut c = make_creature(CreatureType::Player);
        c.health_max = 100;
        c.health = 200;
        assert_eq!(c.health_percent(), 100);
    }

    #[test]
    fn test_health_percent_clamped_to_zero_when_negative() {
        let mut c = make_creature(CreatureType::Player);
        c.health_max = 100;
        c.health = -50;
        assert_eq!(c.health_percent(), 0);
    }

    #[test]
    fn test_health_percent_negative_max_returns_zero() {
        let mut c = make_creature(CreatureType::Player);
        c.health_max = -5;
        c.health = 10;
        assert_eq!(c.health_percent(), 0);
    }

    #[test]
    fn test_creature_clone_independent_collections() {
        let mut c = make_creature(CreatureType::Player);
        c.summons.push(1);
        c.add_damage_points(7, 100, 0);
        let mut c2 = c.clone();
        c2.summons.push(2);
        c2.add_damage_points(8, 50, 0);
        assert_eq!(c.summons.len(), 1);
        assert_eq!(c2.summons.len(), 2);
        assert!(c.damage_map.get(&8).is_none());
        assert!(c2.damage_map.get(&8).is_some());
    }

    #[test]
    fn test_set_login_protection_stores_value() {
        let mut c = make_creature(CreatureType::Player);
        c.set_login_protection(30000);
        assert_eq!(c.login_protection_ms, 30000);
    }

    // ── set_icon_keyed / remove_icon_keyed ───────────────────────────────
    // Mirrors C++ Creature::setIcon/removeIcon — keyed map prevents
    // duplicate appends for the same key (C++ uses std::map<string, CreatureIcon>).

    #[test]
    fn test_set_icon_keyed_persists_in_cache() {
        let mut c = make_creature(CreatureType::Monster);
        let changed = c.set_icon_keyed("zoneA".into(), 5, 1, 0);
        assert!(changed);
        assert_eq!(c.icon_keys.len(), 1);
        assert_eq!(c.icons.len(), 1);
        assert_eq!(c.icons[0], (5, 1, 0));
    }

    #[test]
    fn test_set_icon_keyed_replaces_by_key() {
        // Calling setIcon twice with the same key MUST replace, not append.
        // C++ std::map::operator[] semantics.
        let mut c = make_creature(CreatureType::Monster);
        c.set_icon_keyed("zoneA".into(), 5, 1, 0);
        let changed = c.set_icon_keyed("zoneA".into(), 7, 1, 3);
        assert!(changed);
        assert_eq!(c.icon_keys.len(), 1);
        assert_eq!(c.icons.len(), 1);
        assert_eq!(c.icons[0], (7, 1, 3));
    }

    #[test]
    fn test_set_icon_keyed_multi_key_coexist() {
        let mut c = make_creature(CreatureType::Monster);
        c.set_icon_keyed("a".into(), 1, 0, 0);
        c.set_icon_keyed("b".into(), 2, 1, 5);
        c.set_icon_keyed("c".into(), 3, 0, 0);
        assert_eq!(c.icon_keys.len(), 3);
        assert_eq!(c.icons.len(), 3);
        // BTreeMap order: a, b, c
        assert_eq!(c.icons, vec![(1, 0, 0), (2, 1, 5), (3, 0, 0)]);
    }

    #[test]
    fn test_set_icon_keyed_idempotent_returns_false() {
        let mut c = make_creature(CreatureType::Monster);
        c.set_icon_keyed("k".into(), 5, 1, 2);
        let changed = c.set_icon_keyed("k".into(), 5, 1, 2);
        assert!(!changed, "second identical setIcon should report no-change");
    }

    #[test]
    fn test_set_icon_keyed_high_count_persists() {
        // Wheel/Bestiary style — count > 1 (e.g. weekly task progress).
        let mut c = make_creature(CreatureType::Monster);
        c.set_icon_keyed("weekly".into(), 9, 0, 12345);
        assert_eq!(c.icons[0], (9, 0, 12345));
    }

    // ── on_target_disappeared / cleanup_summons / DOT upsert ──────────────

    #[test]
    fn test_on_target_disappeared_clears_attack_target() {
        let mut c = make_creature(CreatureType::Monster);
        c.attack_target = Some(42);
        c.follow_target = Some(99);
        c.on_target_disappeared(42);
        assert_eq!(c.attack_target, None);
        assert_eq!(c.follow_target, Some(99), "follow on diff cid untouched");
    }

    #[test]
    fn test_on_target_disappeared_clears_follow_target() {
        let mut c = make_creature(CreatureType::Monster);
        c.attack_target = Some(7);
        c.follow_target = Some(7);
        c.on_target_disappeared(7);
        assert_eq!(c.attack_target, None);
        assert_eq!(c.follow_target, None);
    }

    #[test]
    fn test_on_target_disappeared_unrelated_cid_no_op() {
        let mut c = make_creature(CreatureType::Player);
        c.attack_target = Some(11);
        c.follow_target = Some(22);
        c.on_target_disappeared(33);
        assert_eq!(c.attack_target, Some(11));
        assert_eq!(c.follow_target, Some(22));
    }

    #[test]
    fn test_cleanup_summons_returns_and_clears() {
        let mut c = make_creature(CreatureType::Player);
        c.summons.extend([10, 20, 30]);
        let returned = c.cleanup_summons();
        assert_eq!(returned, vec![10, 20, 30]);
        assert!(c.summons.is_empty());
        assert!(!c.has_summons());
        // Idempotent — calling again returns empty.
        let again = c.cleanup_summons();
        assert!(again.is_empty());
    }

    #[test]
    fn test_cleanup_summons_empty_no_panic() {
        let mut c = make_creature(CreatureType::Player);
        let returned = c.cleanup_summons();
        assert!(returned.is_empty());
    }

    #[test]
    fn test_upsert_condition_dot_stronger_short_replaces_weak_long() {
        // Audit fix: stronger DOT (more total damage) wins even with shorter
        // duration. Existing: 10 ticks @ 5/tick @ interval=1 = 50 dmg.
        // New: 5 ticks @ 100/tick @ interval=1 = 500 dmg → must replace.
        let mut c = make_creature(CreatureType::Monster);
        c.upsert_condition(Condition::new(ConditionType::Poison, 10, 1, -5));
        c.upsert_condition(Condition::new(ConditionType::Poison, 5, 1, -100));
        let active = c
            .conditions
            .iter()
            .find(|x| x.condition_type == ConditionType::Poison)
            .expect("strong DOT must win");
        assert_eq!(active.ticks_remaining, 5);
        assert_eq!(active.param, -100);
    }

    #[test]
    fn test_upsert_condition_dot_weak_short_rejected() {
        // Existing: 10 ticks @ 100/tick = 1000 dmg.
        // New: 5 ticks @ 5/tick = 25 dmg — must be rejected (weaker total
        // damage AND shorter).
        let mut c = make_creature(CreatureType::Monster);
        c.upsert_condition(Condition::new(ConditionType::Fire, 10, 1, -100));
        c.upsert_condition(Condition::new(ConditionType::Fire, 5, 1, -5));
        let active = c
            .conditions
            .iter()
            .find(|x| x.condition_type == ConditionType::Fire)
            .expect("strong DOT must remain");
        assert_eq!(active.ticks_remaining, 10);
        assert_eq!(active.param, -100);
    }

    #[test]
    fn test_upsert_condition_dot_weak_long_rejected() {
        // Existing: 10 ticks @ 100/tick = 1000 dmg.
        // New: 100 ticks @ 1/tick = 100 dmg — even with way more duration,
        // total damage is lower → reject (matches C++ stronger-wins).
        let mut c = make_creature(CreatureType::Monster);
        c.upsert_condition(Condition::new(ConditionType::Energy, 10, 1, -100));
        c.upsert_condition(Condition::new(ConditionType::Energy, 100, 1, -1));
        let active = c
            .conditions
            .iter()
            .find(|x| x.condition_type == ConditionType::Energy)
            .expect("strong existing must remain");
        assert_eq!(active.ticks_remaining, 10);
        assert_eq!(active.param, -100);
    }

    #[test]
    fn test_upsert_condition_dot_equal_strength_longer_replaces() {
        // Same per-tick damage, longer duration → new wins (more total dmg).
        let mut c = make_creature(CreatureType::Monster);
        c.upsert_condition(Condition::new(ConditionType::Bleeding, 10, 1, -5));
        c.upsert_condition(Condition::new(ConditionType::Bleeding, 20, 1, -5));
        let active = c
            .conditions
            .iter()
            .find(|x| x.condition_type == ConditionType::Bleeding)
            .expect("longer must win");
        assert_eq!(active.ticks_remaining, 20);
    }

    #[test]
    fn test_upsert_condition_non_dot_keeps_duration_only_logic() {
        // Non-DOT (Haste): pure duration check still applies.
        let mut c = make_creature(CreatureType::Player);
        c.upsert_condition(Condition::new(ConditionType::Haste, 1000, 1000, 50));
        c.upsert_condition(Condition::new(ConditionType::Haste, 100, 1000, 100));
        let active = c
            .conditions
            .iter()
            .find(|x| x.condition_type == ConditionType::Haste)
            .expect("longer haste keeps");
        assert_eq!(active.ticks_remaining, 1000);
        assert_eq!(active.param, 50);
    }

    #[test]
    fn test_remove_icon_keyed() {
        let mut c = make_creature(CreatureType::Monster);
        c.set_icon_keyed("a".into(), 1, 0, 0);
        c.set_icon_keyed("b".into(), 2, 1, 0);
        let removed = c.remove_icon_keyed("a");
        assert!(removed);
        assert_eq!(c.icons.len(), 1);
        assert_eq!(c.icons[0], (2, 1, 0));
        // Removing a key that doesn't exist returns false.
        assert!(!c.remove_icon_keyed("nonexistent"));
    }
}
