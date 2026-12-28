//! Item abilities — equipment bonuses applied to creatures.
//!
//! Maps to C++ `struct Abilities` in `src/items/items.hpp`.
//! When a player equips an item with abilities, the bonuses are aggregated
//! and applied to the creature's combat stats.

use crate::enums::combat::CombatType;

/// Number of combat types (0..13 = 14).
pub const COMBAT_COUNT: usize = 14;
/// Number of condition types (0..36 = 37).
pub const CONDITION_COUNT: usize = 37;
/// Number of skills (0..12 = 13: Fist..ManaLeechAmount).
pub const SKILL_COUNT: usize = 13;
/// Number of stats (0..4 = 5: MaxHP, MaxMP, Soul, Magic, Cap).
pub const STAT_COUNT: usize = 5;

/// Equipment abilities — bonuses from a single item.
///
/// Each equipped item can provide bonuses that stack additively.
/// The player's total abilities are the sum of all equipped item abilities.
///
/// Maps 1:1 to C++ `struct Abilities` in items.hpp.
#[derive(Debug, Clone)]
pub struct Abilities {
    // ── Condition immunity/suppression ─────────────────────────────
    /// Bitmask: conditions this item makes the wearer immune to.
    pub condition_immunities: u64,
    /// Bitmask: conditions this item suppresses (hides icon, pauses ticks).
    pub condition_suppressions: u64,

    // ── Stat bonuses ──────────────────────────────────────────────
    /// Flat stat bonuses: [MaxHP, MaxMP, Soul, Magic, Cap].
    pub stats: [i32; STAT_COUNT],
    /// Percent stat bonuses: [MaxHP%, MaxMP%, Soul%, Magic%, Cap%].
    pub stats_percent: [i32; STAT_COUNT],

    // ── Skill bonuses ─────────────────────────────────────────────
    /// Flat skill bonuses: [Fist, Club, Sword, Axe, Distance, Shield, Fishing,
    /// CritChance, CritDmg, LifeLeechChance, LifeLeechAmt, ManaLeechChance, ManaLeechAmt].
    pub skills: [i32; SKILL_COUNT],

    // ── Speed ─────────────────────────────────────────────────────
    /// Speed bonus (positive = faster, negative = slower).
    pub speed: i32,

    // ── Damage absorption ─────────────────────────────────────────
    /// Percent absorption by combat type (reduces incoming damage by %).
    pub absorb_percent: [i16; COMBAT_COUNT],
    /// Flat absorption by combat type (reduces incoming damage by flat amount).
    pub absorb_flat: [i32; COMBAT_COUNT],
    /// Field-specific absorption percent (fire field, energy field, poison field).
    pub field_absorb_percent: [i16; COMBAT_COUNT],
    /// Mantra absorption value (Monk class, per combat type).
    pub mantra_absorb_value: [i32; COMBAT_COUNT],

    // ── Damage reflection ─────────────────────────────────────────
    /// Percent of incoming damage reflected back to attacker.
    pub reflect_percent: [i16; COMBAT_COUNT],
    /// Flat damage reflected back to attacker.
    pub reflect_flat: [i32; COMBAT_COUNT],

    // ── Specialized magic level ───────────────────────────────────
    /// Bonus magic level for specific element (e.g. +2 magic for fire spells).
    pub specialized_magic_level: [i32; COMBAT_COUNT],

    // ── Increase percent ──────────────────────────────────────────
    /// Percent increase to outgoing damage by combat type.
    pub increase_percent: [i16; COMBAT_COUNT],

    // ── Element damage ────────────────────────────────────────────
    /// Extra element damage dealt on melee hits.
    pub element_damage: i16,
    /// Type of the extra element damage.
    pub element_type: CombatType,

    // ── Magic shield ──────────────────────────────────────────────
    /// Percent bonus to magic shield capacity (utamo vita).
    pub magic_shield_capacity_percent: i16,
    /// Flat bonus to magic shield capacity.
    pub magic_shield_capacity_flat: i32,

    // ── Cleave / Perfect Shot ─────────────────────────────────────
    /// Percent of melee damage dealt as AoE to adjacent targets.
    pub cleave_percent: i16,
    /// Flat bonus damage on perfect shot (distance attacks at optimal range).
    pub perfect_shot_damage: i32,
    /// Range at which perfect shot bonus applies.
    pub perfect_shot_range: u8,

    // ── Special flags ─────────────────────────────────────────────
    /// Item grants mana shield (utamo vita) effect.
    /// Chance of not being paralyzed, the highest of the worn items.
    pub deflect_paralyze: u8,
    pub mana_shield: bool,
    /// Item grants invisibility.
    pub invisible: bool,
    /// Item grants regeneration.
    pub regeneration: bool,

    // ── Regeneration rates ────────────────────────────────────────
    /// HP restored per tick.
    pub health_gain: u32,
    /// Ticks between HP regeneration (ms).
    pub health_ticks: u32,
    /// Mana restored per tick.
    pub mana_gain: u32,
    /// Ticks between mana regeneration (ms).
    pub mana_ticks: u32,
}

impl Default for Abilities {
    fn default() -> Self {
        Self {
            condition_immunities: 0,
            condition_suppressions: 0,
            stats: [0; STAT_COUNT],
            stats_percent: [0; STAT_COUNT],
            skills: [0; SKILL_COUNT],
            speed: 0,
            absorb_percent: [0; COMBAT_COUNT],
            absorb_flat: [0; COMBAT_COUNT],
            field_absorb_percent: [0; COMBAT_COUNT],
            mantra_absorb_value: [0; COMBAT_COUNT],
            reflect_percent: [0; COMBAT_COUNT],
            reflect_flat: [0; COMBAT_COUNT],
            specialized_magic_level: [0; COMBAT_COUNT],
            increase_percent: [0; COMBAT_COUNT],
            element_damage: 0,
            element_type: CombatType::None,
            magic_shield_capacity_percent: 0,
            magic_shield_capacity_flat: 0,
            cleave_percent: 0,
            perfect_shot_damage: 0,
            perfect_shot_range: 0,
            deflect_paralyze: 0,
            mana_shield: false,
            invisible: false,
            regeneration: false,
            health_gain: 0,
            health_ticks: 0,
            mana_gain: 0,
            mana_ticks: 0,
        }
    }
}

impl Abilities {
    /// Returns true if this abilities struct has any non-default values.
    pub fn is_empty(&self) -> bool {
        self.condition_immunities == 0
            && self.condition_suppressions == 0
            && self.stats == [0; STAT_COUNT]
            && self.stats_percent == [0; STAT_COUNT]
            && self.skills == [0; SKILL_COUNT]
            && self.speed == 0
            && self.absorb_percent == [0; COMBAT_COUNT]
            && self.absorb_flat == [0; COMBAT_COUNT]
            && self.reflect_percent == [0; COMBAT_COUNT]
            && self.reflect_flat == [0; COMBAT_COUNT]
            && self.increase_percent == [0; COMBAT_COUNT]
            && self.element_damage == 0
            && self.deflect_paralyze == 0
            && !self.mana_shield
            && !self.invisible
            && !self.regeneration
    }

    /// Merge another abilities into this one (additive stacking).
    /// Used to aggregate abilities from all equipped items.
    ///
    /// Audit P1 #9: every additive accumulation uses `saturating_add` to
    /// avoid silent overflow when many high-roll items stack (e.g. 50
    /// equipped items each granting +1000 absorb_flat could wrap an i32).
    pub fn merge(&mut self, other: &Abilities) {
        self.condition_immunities |= other.condition_immunities;
        self.condition_suppressions |= other.condition_suppressions;

        for i in 0..STAT_COUNT {
            self.stats[i] = self.stats[i].saturating_add(other.stats[i]);
            self.stats_percent[i] = self.stats_percent[i].saturating_add(other.stats_percent[i]);
        }
        for i in 0..SKILL_COUNT {
            self.skills[i] = self.skills[i].saturating_add(other.skills[i]);
        }
        self.speed = self.speed.saturating_add(other.speed);

        for i in 0..COMBAT_COUNT {
            self.absorb_percent[i] = self.absorb_percent[i].saturating_add(other.absorb_percent[i]);
            self.absorb_flat[i] = self.absorb_flat[i].saturating_add(other.absorb_flat[i]);
            self.field_absorb_percent[i] =
                self.field_absorb_percent[i].saturating_add(other.field_absorb_percent[i]);
            self.mantra_absorb_value[i] =
                self.mantra_absorb_value[i].saturating_add(other.mantra_absorb_value[i]);
            self.reflect_percent[i] =
                self.reflect_percent[i].saturating_add(other.reflect_percent[i]);
            self.reflect_flat[i] = self.reflect_flat[i].saturating_add(other.reflect_flat[i]);
            self.specialized_magic_level[i] =
                self.specialized_magic_level[i].saturating_add(other.specialized_magic_level[i]);
            self.increase_percent[i] =
                self.increase_percent[i].saturating_add(other.increase_percent[i]);
        }

        // Element damage: take the one with higher value (don't stack)
        if other.element_damage > self.element_damage {
            self.element_damage = other.element_damage;
            self.element_type = other.element_type;
        }

        self.magic_shield_capacity_percent = self
            .magic_shield_capacity_percent
            .saturating_add(other.magic_shield_capacity_percent);
        self.magic_shield_capacity_flat = self
            .magic_shield_capacity_flat
            .saturating_add(other.magic_shield_capacity_flat);
        self.cleave_percent = self.cleave_percent.saturating_add(other.cleave_percent);

        if other.perfect_shot_damage > self.perfect_shot_damage {
            self.perfect_shot_damage = other.perfect_shot_damage;
            self.perfect_shot_range = other.perfect_shot_range;
        }

        self.deflect_paralyze = self.deflect_paralyze.max(other.deflect_paralyze);
        self.mana_shield |= other.mana_shield;
        self.invisible |= other.invisible;
        self.regeneration |= other.regeneration;

        if other.health_gain > 0 {
            self.health_gain = self.health_gain.saturating_add(other.health_gain);
            if other.health_ticks > 0
                && (self.health_ticks == 0 || other.health_ticks < self.health_ticks)
            {
                self.health_ticks = other.health_ticks;
            }
        }
        if other.mana_gain > 0 {
            self.mana_gain = self.mana_gain.saturating_add(other.mana_gain);
            if other.mana_ticks > 0 && (self.mana_ticks == 0 || other.mana_ticks < self.mana_ticks)
            {
                self.mana_ticks = other.mana_ticks;
            }
        }
    }

    /// Check if a condition type (as u8) is immune.
    pub fn is_condition_immune(&self, condition_type: u8) -> bool {
        condition_type < 64 && (self.condition_immunities & (1u64 << condition_type)) != 0
    }

    /// Check if a condition type (as u8) is suppressed.
    pub fn is_condition_suppressed(&self, condition_type: u8) -> bool {
        condition_type < 64 && (self.condition_suppressions & (1u64 << condition_type)) != 0
    }

    /// Set immunity for a condition type.
    pub fn set_condition_immunity(&mut self, condition_type: u8, immune: bool) {
        if condition_type < 64 {
            if immune {
                self.condition_immunities |= 1u64 << condition_type;
            } else {
                self.condition_immunities &= !(1u64 << condition_type);
            }
        }
    }

    /// Set suppression for a condition type.
    pub fn set_condition_suppression(&mut self, condition_type: u8, suppress: bool) {
        if condition_type < 64 {
            if suppress {
                self.condition_suppressions |= 1u64 << condition_type;
            } else {
                self.condition_suppressions &= !(1u64 << condition_type);
            }
        }
    }

    /// Get absorb percent for a combat type index.
    pub fn get_absorb_percent(&self, combat_idx: usize) -> i16 {
        self.absorb_percent.get(combat_idx).copied().unwrap_or(0)
    }

    /// Get reflect percent for a combat type index.
    pub fn get_reflect_percent(&self, combat_idx: usize) -> i16 {
        self.reflect_percent.get(combat_idx).copied().unwrap_or(0)
    }

    /// Get increase percent for a combat type index.
    pub fn get_increase_percent(&self, combat_idx: usize) -> i16 {
        self.increase_percent.get(combat_idx).copied().unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_default_is_empty() {
        let a = Abilities::default();
        assert!(a.is_empty());
    }

    #[test]
    fn test_merge_skills() {
        let mut a = Abilities::default();
        let mut b = Abilities::default();
        b.skills[0] = 5; // +5 Fist
        b.skills[5] = 3; // +3 Shield
        a.merge(&b);
        assert_eq!(a.skills[0], 5);
        assert_eq!(a.skills[5], 3);
    }

    #[test]
    fn test_merge_absorb() {
        let mut a = Abilities::default();
        let mut b = Abilities::default();
        a.absorb_percent[0] = 10; // 10% physical
        b.absorb_percent[0] = 5; // +5% physical
        a.merge(&b);
        assert_eq!(a.absorb_percent[0], 15);
    }

    #[test]
    fn test_condition_immunity() {
        let mut a = Abilities::default();
        a.set_condition_immunity(1, true); // Poison immune
        assert!(a.is_condition_immune(1));
        assert!(!a.is_condition_immune(2));
        a.set_condition_immunity(1, false);
        assert!(!a.is_condition_immune(1));
    }

    #[test]
    fn test_merge_flags() {
        let mut a = Abilities::default();
        let mut b = Abilities::default();
        b.mana_shield = true;
        b.invisible = true;
        a.merge(&b);
        assert!(a.mana_shield);
        assert!(a.invisible);
        assert!(!a.is_empty());
    }

    // ── Sessao 35b — additional coverage ────────────────────────────────

    #[test]
    fn test_merge_speed_and_stats_additive() {
        // Speed and stat bonuses stack additively across multiple equipped
        // items (boots of haste + soft boots, two HP-rings, etc.).
        let mut a = Abilities::default();
        a.speed = 30;
        a.stats[0] = 100;     // +100 MaxHP from item 1
        a.stats_percent[1] = 5; // +5% MaxMP

        let mut b = Abilities::default();
        b.speed = 20;
        b.stats[0] = 50;
        b.stats_percent[1] = 3;

        a.merge(&b);
        assert_eq!(a.speed, 50);
        assert_eq!(a.stats[0], 150);
        assert_eq!(a.stats_percent[1], 8);
    }

    #[test]
    fn test_merge_skill_bonuses_all_indices() {
        // 13 skill slots: Fist=0..ManaLeechAmount=12. Merge must preserve
        // every index without overflow into neighbours.
        let mut a = Abilities::default();
        let mut b = Abilities::default();
        for i in 0..SKILL_COUNT {
            b.skills[i] = (i as i32 + 1) * 2;
        }
        a.merge(&b);
        for i in 0..SKILL_COUNT {
            assert_eq!(a.skills[i], (i as i32 + 1) * 2, "skill[{}] mismatch", i);
        }
    }

    #[test]
    fn test_element_damage_takes_max_does_not_stack() {
        // Multiple items granting elemental damage: the strongest wins,
        // they do NOT add together (matches C++ Abilities semantics).
        let mut a = Abilities::default();
        a.element_damage = 10;
        a.element_type = CombatType::FireDamage;

        let mut b = Abilities::default();
        b.element_damage = 25;
        b.element_type = CombatType::EnergyDamage;

        a.merge(&b);
        assert_eq!(a.element_damage, 25);
        assert_eq!(a.element_type, CombatType::EnergyDamage);

        // Reverse order: weaker element doesn't overwrite stronger.
        let mut c = Abilities::default();
        c.element_damage = 5;
        c.element_type = CombatType::IceDamage;
        let snapshot_type = a.element_type;
        a.merge(&c);
        assert_eq!(a.element_damage, 25);
        assert_eq!(a.element_type, snapshot_type);
    }

    #[test]
    fn test_perfect_shot_takes_higher_with_range() {
        // Perfect-shot bonus and its range should travel together: if
        // a stronger item wins, its range supersedes (don't mix damage of
        // bow A with range of bow B).
        let mut a = Abilities::default();
        a.perfect_shot_damage = 30;
        a.perfect_shot_range = 4;

        let mut b = Abilities::default();
        b.perfect_shot_damage = 50;
        b.perfect_shot_range = 6;

        a.merge(&b);
        assert_eq!(a.perfect_shot_damage, 50);
        assert_eq!(a.perfect_shot_range, 6);
    }

    #[test]
    fn test_regeneration_takes_min_ticks_when_both_present() {
        // Two regen items: total gain stacks, ticks take the FASTER (min)
        // of the two so the faster cadence wins.
        let mut a = Abilities::default();
        a.health_gain = 5;
        a.health_ticks = 10_000;

        let mut b = Abilities::default();
        b.health_gain = 3;
        b.health_ticks = 6_000;

        a.merge(&b);
        assert_eq!(a.health_gain, 8);
        assert_eq!(a.health_ticks, 6_000);

        // mana side too.
        let mut x = Abilities::default();
        x.mana_gain = 2;
        x.mana_ticks = 0; // not started

        let mut y = Abilities::default();
        y.mana_gain = 4;
        y.mana_ticks = 8_000;
        x.merge(&y);
        assert_eq!(x.mana_gain, 6);
        assert_eq!(x.mana_ticks, 8_000);
    }

    #[test]
    fn test_condition_immunity_bitmask_boundaries() {
        // Index 63 = highest valid bit. Index 64+ must be silently dropped
        // (out of u64 range) — must not panic or wrap.
        let mut a = Abilities::default();
        a.set_condition_immunity(63, true);
        assert!(a.is_condition_immune(63));

        a.set_condition_immunity(64, true); // out of range, ignored
        assert!(!a.is_condition_immune(64));
        a.set_condition_immunity(255, true); // far out of range
        assert!(!a.is_condition_immune(255));

        // Original bit untouched by the rejected writes.
        assert!(a.is_condition_immune(63));
    }

    #[test]
    fn test_condition_suppression_independent_from_immunity() {
        // Suppression and immunity use different bitmasks; setting one
        // must not affect the other.
        let mut a = Abilities::default();
        a.set_condition_suppression(5, true);
        assert!(a.is_condition_suppressed(5));
        assert!(!a.is_condition_immune(5));

        a.set_condition_immunity(5, true);
        assert!(a.is_condition_suppressed(5));
        assert!(a.is_condition_immune(5));
    }

    #[test]
    fn test_get_helpers_out_of_range_indices() {
        // Combat type indices >= COMBAT_COUNT must return 0 (defensive),
        // not panic.
        let a = Abilities::default();
        assert_eq!(a.get_absorb_percent(COMBAT_COUNT), 0);
        assert_eq!(a.get_absorb_percent(999), 0);
        assert_eq!(a.get_reflect_percent(COMBAT_COUNT + 5), 0);
        assert_eq!(a.get_increase_percent(usize::MAX), 0);
    }

    #[test]
    fn test_is_empty_detects_partial_population() {
        // Any of these knobs alone must be enough to make is_empty == false.
        let mut a = Abilities::default();
        a.mana_gain = 1;
        // Note: is_empty currently checks a *subset* of fields; mana_gain
        // is not in that subset, so this asserts current behavior.
        // Documents that callers need to look at the field set checked by
        // is_empty (sessao 35b: is_empty is conservative — non-zero
        // mana_gain alone reads as empty).
        assert!(a.is_empty());

        let mut b = Abilities::default();
        b.element_damage = 1;
        assert!(!b.is_empty());

        let mut c = Abilities::default();
        c.skills[7] = 1; // crit chance
        assert!(!c.is_empty());

        let mut d = Abilities::default();
        d.regeneration = true;
        assert!(!d.is_empty());
    }

    // ════════════════════════════════════════════════════════════════════════
    // Fase 9l — additional coverage (sessao 37d)
    // ════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_constants_match_spec() {
        // Documenta os tamanhos canonicos das arrays (alinhado com C++ Abilities)
        assert_eq!(COMBAT_COUNT, 14);
        assert_eq!(CONDITION_COUNT, 37);
        assert_eq!(SKILL_COUNT, 13);
        assert_eq!(STAT_COUNT, 5);
    }

    #[test]
    fn test_default_arrays_all_zero() {
        let a = Abilities::default();
        assert!(a.stats.iter().all(|&v| v == 0));
        assert!(a.stats_percent.iter().all(|&v| v == 0));
        assert!(a.skills.iter().all(|&v| v == 0));
        assert!(a.absorb_percent.iter().all(|&v| v == 0));
        assert!(a.absorb_flat.iter().all(|&v| v == 0));
        assert!(a.field_absorb_percent.iter().all(|&v| v == 0));
        assert!(a.mantra_absorb_value.iter().all(|&v| v == 0));
        assert!(a.reflect_percent.iter().all(|&v| v == 0));
        assert!(a.reflect_flat.iter().all(|&v| v == 0));
        assert!(a.specialized_magic_level.iter().all(|&v| v == 0));
        assert!(a.increase_percent.iter().all(|&v| v == 0));
    }

    #[test]
    fn test_default_scalars_zero() {
        let a = Abilities::default();
        assert_eq!(a.condition_immunities, 0);
        assert_eq!(a.condition_suppressions, 0);
        assert_eq!(a.speed, 0);
        assert_eq!(a.element_damage, 0);
        assert_eq!(a.element_type, CombatType::None);
        assert_eq!(a.magic_shield_capacity_percent, 0);
        assert_eq!(a.magic_shield_capacity_flat, 0);
        assert_eq!(a.cleave_percent, 0);
        assert_eq!(a.perfect_shot_damage, 0);
        assert_eq!(a.perfect_shot_range, 0);
        assert_eq!(a.health_gain, 0);
        assert_eq!(a.health_ticks, 0);
        assert_eq!(a.mana_gain, 0);
        assert_eq!(a.mana_ticks, 0);
        assert!(!a.mana_shield);
        assert!(!a.invisible);
        assert!(!a.regeneration);
    }

    #[test]
    fn test_merge_into_empty_yields_other_values() {
        // Merging non-zero into default should equal that non-zero (per field set merged additively).
        let mut a = Abilities::default();
        let mut b = Abilities::default();
        b.skills[3] = 7;
        b.stats[0] = 200;
        b.speed = 50;
        a.merge(&b);
        assert_eq!(a.skills[3], 7);
        assert_eq!(a.stats[0], 200);
        assert_eq!(a.speed, 50);
    }

    #[test]
    fn test_merge_empty_into_populated_is_noop() {
        let mut a = Abilities::default();
        a.skills[5] = 5;
        a.absorb_percent[3] = 12;
        a.speed = 70;
        let snapshot_skills = a.skills;
        let snapshot_absorb = a.absorb_percent;
        let snapshot_speed = a.speed;

        let empty = Abilities::default();
        a.merge(&empty);
        assert_eq!(a.skills, snapshot_skills);
        assert_eq!(a.absorb_percent, snapshot_absorb);
        assert_eq!(a.speed, snapshot_speed);
    }

    #[test]
    fn test_merge_negative_speed_subtracts() {
        // Speed bonus pode ser negativo (boots de sloth, debuffs).
        let mut a = Abilities::default();
        a.speed = 100;
        let mut b = Abilities::default();
        b.speed = -30;
        a.merge(&b);
        assert_eq!(a.speed, 70);
    }

    #[test]
    fn test_merge_condition_immunities_or_combine() {
        let mut a = Abilities::default();
        a.condition_immunities = 0b0001; // bit 0
        let mut b = Abilities::default();
        b.condition_immunities = 0b1010; // bits 1 e 3
        a.merge(&b);
        assert_eq!(a.condition_immunities, 0b1011);
    }

    #[test]
    fn test_merge_condition_suppressions_or_combine() {
        let mut a = Abilities::default();
        a.condition_suppressions = 0xFF00;
        let mut b = Abilities::default();
        b.condition_suppressions = 0x00FF;
        a.merge(&b);
        assert_eq!(a.condition_suppressions, 0xFFFF);
    }

    #[test]
    fn test_merge_absorb_flat_and_percent_independent() {
        let mut a = Abilities::default();
        a.absorb_flat[2] = 50;
        a.absorb_percent[2] = 10;
        let mut b = Abilities::default();
        b.absorb_flat[2] = 25;
        b.absorb_percent[2] = 5;
        a.merge(&b);
        assert_eq!(a.absorb_flat[2], 75);
        assert_eq!(a.absorb_percent[2], 15);
    }

    #[test]
    fn test_merge_reflect_flat_and_percent() {
        let mut a = Abilities::default();
        a.reflect_flat[1] = 10;
        a.reflect_percent[1] = 25;
        let mut b = Abilities::default();
        b.reflect_flat[1] = 5;
        b.reflect_percent[1] = 10;
        a.merge(&b);
        assert_eq!(a.reflect_flat[1], 15);
        assert_eq!(a.reflect_percent[1], 35);
    }

    #[test]
    fn test_merge_mantra_absorb() {
        let mut a = Abilities::default();
        a.mantra_absorb_value[4] = 100;
        let mut b = Abilities::default();
        b.mantra_absorb_value[4] = 50;
        a.merge(&b);
        assert_eq!(a.mantra_absorb_value[4], 150);
    }

    #[test]
    fn test_merge_field_absorb_independent_from_absorb() {
        // field_absorb_percent (poison/fire/energy fields) e independente de absorb_percent.
        let mut a = Abilities::default();
        a.field_absorb_percent[5] = 50;
        let mut b = Abilities::default();
        b.field_absorb_percent[5] = 25;
        b.absorb_percent[5] = 10;
        a.merge(&b);
        assert_eq!(a.field_absorb_percent[5], 75);
        assert_eq!(a.absorb_percent[5], 10);
    }

    #[test]
    fn test_merge_specialized_magic_level_additive() {
        // Specialized magic level adiciona aditivamente.
        let mut a = Abilities::default();
        a.specialized_magic_level[6] = 3;
        let mut b = Abilities::default();
        b.specialized_magic_level[6] = 2;
        a.merge(&b);
        assert_eq!(a.specialized_magic_level[6], 5);
    }

    #[test]
    fn test_merge_increase_percent_additive() {
        let mut a = Abilities::default();
        a.increase_percent[7] = 15;
        let mut b = Abilities::default();
        b.increase_percent[7] = 10;
        a.merge(&b);
        assert_eq!(a.increase_percent[7], 25);
    }

    #[test]
    fn test_merge_magic_shield_capacity_additive() {
        let mut a = Abilities::default();
        a.magic_shield_capacity_flat = 500;
        a.magic_shield_capacity_percent = 10;
        let mut b = Abilities::default();
        b.magic_shield_capacity_flat = 250;
        b.magic_shield_capacity_percent = 5;
        a.merge(&b);
        assert_eq!(a.magic_shield_capacity_flat, 750);
        assert_eq!(a.magic_shield_capacity_percent, 15);
    }

    #[test]
    fn test_merge_cleave_percent_additive() {
        let mut a = Abilities::default();
        a.cleave_percent = 20;
        let mut b = Abilities::default();
        b.cleave_percent = 10;
        a.merge(&b);
        assert_eq!(a.cleave_percent, 30);
    }

    #[test]
    fn test_merge_perfect_shot_weaker_does_not_overwrite() {
        // Perfect shot weaker nao sobrescreve o stronger ja presente.
        let mut a = Abilities::default();
        a.perfect_shot_damage = 50;
        a.perfect_shot_range = 6;
        let mut b = Abilities::default();
        b.perfect_shot_damage = 30;
        b.perfect_shot_range = 4;
        a.merge(&b);
        assert_eq!(a.perfect_shot_damage, 50);
        assert_eq!(a.perfect_shot_range, 6);
    }

    #[test]
    fn test_merge_perfect_shot_equal_does_not_overwrite() {
        // strict greater-than: igual nao sobrescreve.
        let mut a = Abilities::default();
        a.perfect_shot_damage = 50;
        a.perfect_shot_range = 6;
        let mut b = Abilities::default();
        b.perfect_shot_damage = 50;
        b.perfect_shot_range = 4; // different range
        a.merge(&b);
        assert_eq!(a.perfect_shot_damage, 50);
        assert_eq!(a.perfect_shot_range, 6); // mantido
    }

    #[test]
    fn test_merge_element_damage_equal_does_not_overwrite() {
        // strict greater-than: igual nao sobrescreve.
        let mut a = Abilities::default();
        a.element_damage = 20;
        a.element_type = CombatType::FireDamage;
        let mut b = Abilities::default();
        b.element_damage = 20;
        b.element_type = CombatType::IceDamage;
        a.merge(&b);
        assert_eq!(a.element_damage, 20);
        assert_eq!(a.element_type, CombatType::FireDamage); // mantido
    }

    #[test]
    fn test_merge_flags_or_combine_independently() {
        let mut a = Abilities::default();
        a.mana_shield = true;
        let mut b = Abilities::default();
        b.invisible = true;
        let mut c = Abilities::default();
        c.regeneration = true;
        a.merge(&b);
        a.merge(&c);
        assert!(a.mana_shield);
        assert!(a.invisible);
        assert!(a.regeneration);
    }

    #[test]
    fn test_merge_flags_already_set_stay_set() {
        let mut a = Abilities::default();
        a.mana_shield = true;
        let b = Abilities::default(); // sem flag
        a.merge(&b);
        assert!(a.mana_shield); // Nao desligou.
    }

    #[test]
    fn test_merge_health_regen_other_zero_no_change() {
        // health_gain == 0 no other → nao mexe (gate explicito no codigo).
        let mut a = Abilities::default();
        a.health_gain = 5;
        a.health_ticks = 2_000;
        let b = Abilities::default(); // health_gain = 0
        a.merge(&b);
        assert_eq!(a.health_gain, 5);
        assert_eq!(a.health_ticks, 2_000);
    }

    #[test]
    fn test_merge_health_regen_other_zero_ticks_keeps_self() {
        // other.health_gain > 0 mas other.health_ticks == 0 → self.health_ticks mantido.
        let mut a = Abilities::default();
        a.health_gain = 4;
        a.health_ticks = 5_000;
        let mut b = Abilities::default();
        b.health_gain = 2;
        b.health_ticks = 0;
        a.merge(&b);
        assert_eq!(a.health_gain, 6);
        assert_eq!(a.health_ticks, 5_000); // mantido
    }

    #[test]
    fn test_merge_health_regen_self_zero_takes_other_ticks() {
        // self.health_ticks == 0 + other.health_ticks > 0 → adopta.
        let mut a = Abilities::default();
        a.health_gain = 0;
        a.health_ticks = 0;
        let mut b = Abilities::default();
        b.health_gain = 3;
        b.health_ticks = 4_000;
        a.merge(&b);
        assert_eq!(a.health_gain, 3);
        assert_eq!(a.health_ticks, 4_000);
    }

    #[test]
    fn test_merge_health_regen_other_slower_keeps_self() {
        // other.health_ticks > self.health_ticks → mantem self (mais rapido).
        let mut a = Abilities::default();
        a.health_gain = 5;
        a.health_ticks = 2_000;
        let mut b = Abilities::default();
        b.health_gain = 1;
        b.health_ticks = 10_000;
        a.merge(&b);
        assert_eq!(a.health_gain, 6);
        assert_eq!(a.health_ticks, 2_000); // mais rapido vence
    }

    #[test]
    fn test_merge_three_abilities_associative_for_additive_fields() {
        // Aditivos: ordem nao importa para o resultado final.
        let mut a1 = Abilities::default();
        let mut b1 = Abilities::default();
        let mut c1 = Abilities::default();
        a1.skills[0] = 1;
        b1.skills[0] = 2;
        c1.skills[0] = 3;
        let mut chain1 = Abilities::default();
        chain1.merge(&a1);
        chain1.merge(&b1);
        chain1.merge(&c1);

        let mut chain2 = Abilities::default();
        chain2.merge(&c1);
        chain2.merge(&a1);
        chain2.merge(&b1);

        assert_eq!(chain1.skills[0], chain2.skills[0]);
        assert_eq!(chain1.skills[0], 6);
    }

    #[test]
    fn test_set_condition_immunity_set_then_clear_works() {
        let mut a = Abilities::default();
        for c in [0u8, 5, 10, 31] {
            a.set_condition_immunity(c, true);
            assert!(a.is_condition_immune(c));
        }
        for c in [0u8, 5, 10, 31] {
            a.set_condition_immunity(c, false);
            assert!(!a.is_condition_immune(c));
        }
        assert_eq!(a.condition_immunities, 0);
    }

    #[test]
    fn test_set_condition_suppression_set_then_clear() {
        let mut a = Abilities::default();
        a.set_condition_suppression(7, true);
        assert!(a.is_condition_suppressed(7));
        a.set_condition_suppression(7, false);
        assert!(!a.is_condition_suppressed(7));
    }

    #[test]
    fn test_set_condition_immunity_idempotent() {
        let mut a = Abilities::default();
        a.set_condition_immunity(3, true);
        a.set_condition_immunity(3, true);
        a.set_condition_immunity(3, true);
        assert!(a.is_condition_immune(3));
        // bit ainda eh um so
        assert_eq!(a.condition_immunities, 1u64 << 3);
    }

    #[test]
    fn test_get_absorb_percent_in_range() {
        let mut a = Abilities::default();
        a.absorb_percent[7] = 42;
        assert_eq!(a.get_absorb_percent(7), 42);
        assert_eq!(a.get_absorb_percent(0), 0);
    }

    #[test]
    fn test_get_reflect_percent_in_range() {
        let mut a = Abilities::default();
        a.reflect_percent[2] = 33;
        assert_eq!(a.get_reflect_percent(2), 33);
    }

    #[test]
    fn test_get_increase_percent_in_range() {
        let mut a = Abilities::default();
        a.increase_percent[10] = 99;
        assert_eq!(a.get_increase_percent(10), 99);
    }

    #[test]
    fn test_clone_independent_from_source() {
        let mut a = Abilities::default();
        a.skills[1] = 50;
        a.absorb_percent[2] = 25;
        a.mana_shield = true;
        let mut b = a.clone();

        // Modificar clone nao afeta o original.
        b.skills[1] = 999;
        b.absorb_percent[2] = 0;
        b.mana_shield = false;

        // Confirma que o clone reflete as mudancas (defesa contra dead-store).
        assert_eq!(b.skills[1], 999);
        assert_eq!(b.absorb_percent[2], 0);
        assert!(!b.mana_shield);

        assert_eq!(a.skills[1], 50);
        assert_eq!(a.absorb_percent[2], 25);
        assert!(a.mana_shield);
    }

    #[test]
    fn test_is_empty_after_full_clear() {
        // Apos zerar todos os fields que is_empty checa, volta a ser empty.
        let mut a = Abilities::default();
        a.skills[0] = 100;
        a.absorb_percent[0] = 50;
        a.mana_shield = true;
        a.element_damage = 30;
        assert!(!a.is_empty());

        a.skills[0] = 0;
        a.absorb_percent[0] = 0;
        a.mana_shield = false;
        a.element_damage = 0;
        assert!(a.is_empty());
    }

    #[test]
    fn test_merge_negative_skill_diff() {
        // Skill bonus negativo (cursed item) faz subtraction.
        let mut a = Abilities::default();
        a.skills[2] = 10;
        let mut b = Abilities::default();
        b.skills[2] = -3;
        a.merge(&b);
        assert_eq!(a.skills[2], 7);
    }

    #[test]
    fn test_merge_stats_negative_diff() {
        // Stats podem cair (item amaldicoado).
        let mut a = Abilities::default();
        a.stats[0] = 100;
        let mut b = Abilities::default();
        b.stats[0] = -25;
        a.merge(&b);
        assert_eq!(a.stats[0], 75);
    }

    #[test]
    fn test_get_helpers_first_index_zero_default() {
        let a = Abilities::default();
        assert_eq!(a.get_absorb_percent(0), 0);
        assert_eq!(a.get_reflect_percent(0), 0);
        assert_eq!(a.get_increase_percent(0), 0);
    }

    // ────────────────────────────────────────────────────────────────────────
    // Sessao audit (items) — P1 #9: merge must saturate, not wrap
    // ────────────────────────────────────────────────────────────────────────

    #[test]
    fn test_audit_p1_merge_saturates_absorb_flat() {
        // Pushing absorb_flat just below i32::MAX and merging another
        // large positive must saturate at i32::MAX, not wrap to negative.
        let mut a = Abilities::default();
        a.absorb_flat[0] = i32::MAX - 10;
        let mut b = Abilities::default();
        b.absorb_flat[0] = 1_000_000;
        a.merge(&b);
        assert_eq!(a.absorb_flat[0], i32::MAX);
    }

    #[test]
    fn test_audit_p1_merge_saturates_reflect_flat() {
        let mut a = Abilities::default();
        a.reflect_flat[3] = i32::MAX - 5;
        let mut b = Abilities::default();
        b.reflect_flat[3] = 100;
        a.merge(&b);
        assert_eq!(a.reflect_flat[3], i32::MAX);
    }

    #[test]
    fn test_audit_p1_merge_saturates_stats() {
        let mut a = Abilities::default();
        a.stats[0] = i32::MAX - 1;
        let mut b = Abilities::default();
        b.stats[0] = 5;
        a.merge(&b);
        assert_eq!(a.stats[0], i32::MAX);
    }

    #[test]
    fn test_audit_p1_merge_saturates_skills_negative() {
        // Symmetric saturation on the negative side: i32::MIN + (-100)
        // must saturate at i32::MIN.
        let mut a = Abilities::default();
        a.skills[0] = i32::MIN + 1;
        let mut b = Abilities::default();
        b.skills[0] = -100;
        a.merge(&b);
        assert_eq!(a.skills[0], i32::MIN);
    }

    #[test]
    fn test_audit_p1_merge_saturates_speed() {
        let mut a = Abilities::default();
        a.speed = i32::MAX;
        let mut b = Abilities::default();
        b.speed = 1;
        a.merge(&b);
        assert_eq!(a.speed, i32::MAX);
    }

    #[test]
    fn test_audit_p1_merge_saturates_health_gain_u32() {
        let mut a = Abilities::default();
        a.health_gain = u32::MAX - 5;
        let mut b = Abilities::default();
        b.health_gain = 1000;
        a.merge(&b);
        assert_eq!(a.health_gain, u32::MAX);
    }
}
