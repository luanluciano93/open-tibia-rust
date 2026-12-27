//! Combat system â€” damage resolution and area effects.
//!
//! Maps to C++ `src/creatures/combat/combat.hpp`.

use crate::enums::combat::{CombatOrigin, CombatType};
use crate::utils::definitions::Position;

/// Default critical hit chance used by the simplified Rust combat pipeline.
pub const DEFAULT_CRITICAL_HIT_CHANCE_PERCENT: u8 = 10;
/// Default critical hit multiplier numerator (`2 / 1 = 200%` damage).
pub const DEFAULT_CRITICAL_HIT_MULTIPLIER_NUMERATOR: i32 = 2;
/// Default critical hit multiplier denominator.
pub const DEFAULT_CRITICAL_HIT_MULTIPLIER_DENOMINATOR: i32 = 1;

/// Combat event â€” a single instance of damage/healing.
#[derive(Debug, Clone)]
pub struct CombatDamage {
    pub primary_type: CombatType,
    pub primary_value: i32,
    pub secondary_type: CombatType,
    pub secondary_value: i32,
    pub origin: CombatOrigin,
    pub critical: bool,
    pub affected_by_pvp: bool,
}

impl CombatDamage {
    pub fn new(damage_type: CombatType, value: i32) -> Self {
        Self {
            primary_type: damage_type,
            primary_value: value,
            secondary_type: CombatType::None,
            secondary_value: 0,
            origin: CombatOrigin::None,
            critical: false,
            affected_by_pvp: false,
        }
    }

    pub fn total_damage(&self) -> i32 {
        self.primary_value + self.secondary_value
    }

    /// Apply a critical-hit multiplier to BOTH primary and secondary damage.
    ///
    /// Mirrors C++ `Combat::doDamage`: dual-element spells (e.g. fire+earth
    /// runes) crit on both elements simultaneously. The previous Rust path
    /// only multiplied `primary_value`, silently halving the actual crit
    /// output for any spell with a secondary component.
    ///
    /// Caller is responsible for the chance roll; this method assumes the
    /// crit has already fired (it always applies the multiplier and sets
    /// `critical = true`). Use [`DamageFormula::apply_critical_hit_with_multiplier`]
    /// for the gated form.
    pub fn apply_critical_to_both(&mut self, multiplier_numerator: i32, multiplier_denominator: i32) {
        if multiplier_numerator <= 0 || multiplier_denominator <= 0 {
            return;
        }
        let scale = |v: i32| -> i32 {
            (i64::from(v).saturating_mul(i64::from(multiplier_numerator))
                / i64::from(multiplier_denominator))
            .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
        };
        // Healing values are negative in this engine; multiply magnitude
        // regardless of sign so heal-crits also apply to the secondary slot.
        self.primary_value = scale(self.primary_value);
        if self.secondary_value != 0 {
            self.secondary_value = scale(self.secondary_value);
        }
        self.critical = true;
    }
}

/// Combat area definition (for AoE spells).
#[derive(Debug, Clone)]
pub struct CombatArea {
    pub matrix: Vec<Vec<bool>>,
    pub center_x: usize,
    pub center_y: usize,
}

impl CombatArea {
    /// Create a circular area with given radius.
    pub fn circle(radius: u8) -> Self {
        let size = (radius as usize * 2) + 1;
        let center = radius as usize;
        let mut matrix = vec![vec![false; size]; size];

        for y in 0..size {
            for x in 0..size {
                let dx = x as i32 - center as i32;
                let dy = y as i32 - center as i32;
                if dx * dx + dy * dy <= (radius as i32) * (radius as i32) {
                    matrix[y][x] = true;
                }
            }
        }

        Self {
            matrix,
            center_x: center,
            center_y: center,
        }
    }

    /// Get all affected positions relative to a center position.
    pub fn get_affected_positions(&self, center: Position) -> Vec<Position> {
        let mut positions = Vec::new();

        for (y, row) in self.matrix.iter().enumerate() {
            for (x, &active) in row.iter().enumerate() {
                if active {
                    let dx = x as i32 - self.center_x as i32;
                    let dy = y as i32 - self.center_y as i32;
                    let px = (center.x as i32 + dx) as u16;
                    let py = (center.y as i32 + dy) as u16;
                    positions.push(Position::new(px, py, center.z));
                }
            }
        }

        positions
    }
}

/// Damage formula calculator (matches C++ combat formulas).
pub struct DamageFormula;

impl DamageFormula {
    /// Deterministic splitmix64 hash used as a lightweight PRNG source.
    fn mix_seed(seed: u64) -> u64 {
        let mut z = seed.wrapping_add(0x9E3779B97F4A7C15);
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
        z ^ (z >> 31)
    }

    /// Roll a `0..=99` percentage bucket from a deterministic seed.
    pub fn roll_percent(seed: u64) -> u8 {
        (Self::mix_seed(seed) % 100) as u8
    }

    /// Roll a value within an inclusive range using a deterministic seed.
    pub fn roll_damage(min: i32, max: i32, seed: u64) -> i32 {
        let (low, high) = if min <= max { (min, max) } else { (max, min) };
        if low == high {
            return low;
        }

        let span = (high - low + 1) as u64;
        low + (Self::mix_seed(seed) % span) as i32
    }

    /// Calculate physical damage (melee/distance).
    pub fn physical_damage(attack_skill: u32, attack_value: i32, level: u32) -> (i32, i32) {
        let min = (level as f64 / 5.0) as i32;
        let max = (0.085 * attack_skill as f64 * attack_value as f64 + level as f64 / 5.0) as i32;
        (min, max)
    }

    /// Calculate magic damage.
    pub fn magic_damage(
        magic_level: u32,
        min_dmg_a: f64,
        min_dmg_b: f64,
        max_dmg_a: f64,
        max_dmg_b: f64,
        level: u32,
    ) -> (i32, i32) {
        let min = (level as f64 / 5.0 + min_dmg_a * magic_level as f64 + min_dmg_b) as i32;
        let max = (level as f64 / 5.0 + max_dmg_a * magic_level as f64 + max_dmg_b) as i32;
        (min, max)
    }

    /// Calculate spell damage from a fixed min/max range.
    pub fn spell_damage(base_min: i32, base_max: i32, seed: u64) -> i32 {
        Self::roll_damage(base_min, base_max, seed).max(0)
    }

    /// Estimate how much raw damage is absorbed by defense, armor, and shielding.
    ///
    /// This keeps the Rust-side combat deterministic while roughly following the
    /// Canary split between shield/defense mitigation and armor mitigation.
    pub fn calculate_defense(target_armor: u16, target_defense: u16, shield_skill: u16) -> i32 {
        let target_armor = i32::from(target_armor);
        let target_defense = i32::from(target_defense);
        let shield_skill = i32::from(shield_skill);

        let defense_block = if target_defense > 0 {
            ((target_defense * 3) / 4) + shield_skill / 6
        } else {
            shield_skill / 8
        };

        let armor_block = match target_armor {
            armor if armor > 3 => {
                let max_armor_block = armor - (armor % 2 + 1);
                ((armor / 2) + max_armor_block) / 2
            }
            1..=3 => 1,
            _ => 0,
        };

        (defense_block + armor_block).max(0)
    }

    /// Apply elemental resistance where positive values reduce damage and
    /// negative values increase it.
    pub fn apply_resistance(base_damage: i32, resistance_percent: i8) -> i32 {
        if base_damage <= 0 {
            return base_damage;
        }

        let resistance = i32::from(resistance_percent).clamp(-100, 100);
        let multiplier = 100 - resistance;
        ((base_damage as f64) * (multiplier as f64 / 100.0)).round() as i32
    }

    /// Shield block chance derived from shielding skill.
    pub fn shield_block_chance(shield_skill: u16) -> u8 {
        if shield_skill == 0 {
            return 0;
        }

        ((u32::from(shield_skill) / 4).clamp(5, 35)) as u8
    }

    /// Roll whether a shield block should happen.
    pub fn roll_shield_block(seed: u64, shield_skill: u16) -> bool {
        let chance = Self::shield_block_chance(shield_skill);
        chance > 0 && Self::roll_percent(seed) < chance
    }

    /// Apply a configurable critical-hit multiplier when the chance roll succeeds.
    pub fn apply_critical_hit_with_multiplier(
        base_damage: i32,
        seed: u64,
        chance_percent: u8,
        multiplier_numerator: i32,
        multiplier_denominator: i32,
    ) -> (i32, bool) {
        if base_damage <= 0
            || chance_percent == 0
            || multiplier_numerator <= 0
            || multiplier_denominator <= 0
        {
            return (base_damage.max(0), false);
        }

        let is_critical = Self::roll_percent(seed) < chance_percent.min(100);
        if !is_critical {
            return (base_damage.max(0), false);
        }

        let scaled = (i64::from(base_damage.max(0)) * i64::from(multiplier_numerator))
            / i64::from(multiplier_denominator);
        (scaled.max(0).min(i64::from(i32::MAX)) as i32, true)
    }

    /// Apply the default 10% / 200% critical-hit rule.
    pub fn apply_critical_hit(base_damage: i32, seed: u64) -> (i32, bool) {
        Self::apply_critical_hit_with_multiplier(
            base_damage,
            seed,
            DEFAULT_CRITICAL_HIT_CHANCE_PERCENT,
            DEFAULT_CRITICAL_HIT_MULTIPLIER_NUMERATOR,
            DEFAULT_CRITICAL_HIT_MULTIPLIER_DENOMINATOR,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_combat_area_circle() {
        let area = CombatArea::circle(1);
        assert_eq!(area.matrix.len(), 3);
        assert!(area.matrix[1][1]);
        assert!(area.matrix[0][1]);
        assert!(area.matrix[1][0]);
    }

    #[test]
    fn test_damage_formula_physical() {
        let (min, max) = DamageFormula::physical_damage(100, 50, 100);
        assert!(min > 0);
        assert!(max > min);
    }

    #[test]
    fn test_calculate_defense_includes_armor_and_shielding() {
        let defense = DamageFormula::calculate_defense(12, 25, 80);
        assert!(defense >= 30);
    }

    #[test]
    fn test_apply_resistance_reduces_damage() {
        assert_eq!(DamageFormula::apply_resistance(100, 25), 75);
    }

    #[test]
    fn test_apply_negative_resistance_increases_damage() {
        assert_eq!(DamageFormula::apply_resistance(100, -20), 120);
    }

    #[test]
    fn test_roll_damage_is_deterministic() {
        let left = DamageFormula::roll_damage(10, 20, 12345);
        let right = DamageFormula::roll_damage(10, 20, 12345);
        assert_eq!(left, right);
        assert!((10..=20).contains(&left));
    }

    #[test]
    fn test_critical_hit_probability_is_close_to_ten_percent() {
        let mut criticals = 0usize;
        let rolls = 10_000usize;
        for seed in 0..rolls as u64 {
            let (_, critical) = DamageFormula::apply_critical_hit(100, seed);
            criticals += usize::from(critical);
        }

        assert!((900..=1100).contains(&criticals));
    }

    #[test]
    fn test_shield_block_chance_scales_with_skill() {
        assert_eq!(DamageFormula::shield_block_chance(0), 0);
        assert!(DamageFormula::shield_block_chance(40) < DamageFormula::shield_block_chance(100));
    }

    #[test]
    fn test_combat_damage_total() {
        let mut dmg = CombatDamage::new(CombatType::PhysicalDamage, -100);
        dmg.secondary_type = CombatType::FireDamage;
        dmg.secondary_value = -50;
        assert_eq!(dmg.total_damage(), -150);
    }

    #[test]
    fn test_combat_damage_new_defaults() {
        let dmg = CombatDamage::new(CombatType::FireDamage, -50);
        assert_eq!(dmg.primary_type, CombatType::FireDamage);
        assert_eq!(dmg.primary_value, -50);
        assert_eq!(dmg.secondary_type, CombatType::None);
        assert_eq!(dmg.secondary_value, 0);
        assert_eq!(dmg.origin, CombatOrigin::None);
        assert!(!dmg.critical);
        assert!(!dmg.affected_by_pvp);
    }

    #[test]
    fn test_combat_damage_total_single_type() {
        let dmg = CombatDamage::new(CombatType::PhysicalDamage, -200);
        assert_eq!(dmg.total_damage(), -200);
    }

    #[test]
    fn test_combat_damage_healing() {
        let dmg = CombatDamage::new(CombatType::Healing, 500);
        assert_eq!(dmg.total_damage(), 500);
    }

    #[test]
    fn test_combat_damage_zero() {
        let dmg = CombatDamage::new(CombatType::None, 0);
        assert_eq!(dmg.total_damage(), 0);
    }

    #[test]
    fn test_circle_radius_zero() {
        let area = CombatArea::circle(0);
        assert_eq!(area.matrix.len(), 1);
        assert_eq!(area.matrix[0].len(), 1);
        assert!(area.matrix[0][0]);
        assert_eq!(area.center_x, 0);
        assert_eq!(area.center_y, 0);
    }

    #[test]
    fn test_circle_radius_two() {
        let area = CombatArea::circle(2);
        assert_eq!(area.matrix.len(), 5);
        assert_eq!(area.center_x, 2);
        assert_eq!(area.center_y, 2);
        assert!(area.matrix[2][2]);
        assert!(area.matrix[0][2]);
        assert!(area.matrix[4][2]);
        assert!(area.matrix[2][0]);
        assert!(area.matrix[2][4]);
        assert!(!area.matrix[0][0]);
        assert!(!area.matrix[0][4]);
        assert!(!area.matrix[4][0]);
        assert!(!area.matrix[4][4]);
    }

    #[test]
    fn test_get_affected_positions_single() {
        let area = CombatArea::circle(0);
        let center = Position::new(100, 100, 7);
        let positions = area.get_affected_positions(center);
        assert_eq!(positions.len(), 1);
        assert_eq!(positions[0], center);
    }

    #[test]
    fn test_get_affected_positions_circle_1() {
        let area = CombatArea::circle(1);
        let center = Position::new(100, 100, 7);
        let positions = area.get_affected_positions(center);
        assert_eq!(positions.len(), 5);
        assert!(positions.contains(&center));
        assert!(positions.contains(&Position::new(100, 99, 7)));
        assert!(positions.contains(&Position::new(100, 101, 7)));
        assert!(positions.contains(&Position::new(99, 100, 7)));
        assert!(positions.contains(&Position::new(101, 100, 7)));
    }

    #[test]
    fn test_physical_damage_zero_level() {
        let (min, max) = DamageFormula::physical_damage(100, 50, 0);
        assert_eq!(min, 0);
        assert!(max > 0);
    }

    #[test]
    fn test_physical_damage_zero_attack() {
        let (min, max) = DamageFormula::physical_damage(100, 0, 100);
        assert_eq!(min, 20);
        assert_eq!(max, 20);
    }

    #[test]
    fn test_physical_damage_all_zero() {
        let (min, max) = DamageFormula::physical_damage(0, 0, 0);
        assert_eq!(min, 0);
        assert_eq!(max, 0);
    }

    #[test]
    fn test_magic_damage_basic() {
        let (min, max) = DamageFormula::magic_damage(50, 1.0, 0.0, 2.0, 0.0, 100);
        assert_eq!(min, 70);
        assert_eq!(max, 120);
    }

    #[test]
    fn test_magic_damage_with_constants() {
        let (min, max) = DamageFormula::magic_damage(10, 0.0, 10.0, 0.0, 50.0, 50);
        assert_eq!(min, 20);
        assert_eq!(max, 60);
    }

    #[test]
    fn test_magic_damage_zero_everything() {
        let (min, max) = DamageFormula::magic_damage(0, 0.0, 0.0, 0.0, 0.0, 0);
        assert_eq!(min, 0);
        assert_eq!(max, 0);
    }
}
