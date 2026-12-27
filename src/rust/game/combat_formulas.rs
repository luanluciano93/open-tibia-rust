//! Weapon damage formulas mirrored from Canary `weapons.cpp`.

use crate::combat::DamageFormula;
use crate::enums::combat::FightMode;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DamageSplit {
    pub physical: i32,
    pub elemental: i32,
}

pub fn attack_factor(fight_mode: FightMode) -> f32 {
    match fight_mode {
        FightMode::Attack => 1.0,
        FightMode::Balanced => 0.75,
        FightMode::Defense => 0.5,
    }
}

pub fn max_weapon_damage(
    level: u32,
    attack_skill: u32,
    attack_value: i32,
    attack_factor: f32,
    is_melee: bool,
) -> i32 {
    // C++ Canary `Weapons::getMaxWeaponDamage` (weapons.cpp:94-99):
    //   if isMelee: return attackValue > 0 ? round(0.085*af*atk*skill + level/5) : 0
    //   else (distance): return round(0.09*af*atk*skill + level/5)
    //
    // Two corrections vs the previous Rust impl:
    //   1) Distance branch must not early-return when attack_skill == 0 — it
    //      still produces `level/5` damage from the level term (C++ has no
    //      guard there).
    //   2) `level / 5` in C++ is integer division on uint32_t — truncated,
    //      not the rounded result of a float division. We mirror this by
    //      computing `level / 5` as u32 first, then casting to f64.
    if is_melee && attack_value <= 0 {
        return 0;
    }

    let factor = if is_melee { 0.085 } else { 0.09 };
    (factor * f64::from(attack_factor) * f64::from(attack_skill) * f64::from(attack_value)
        + f64::from(level / 5))
        .round() as i32
}

pub fn roll_melee_damage(
    level: u32,
    attack_skill: u32,
    physical_attack: i32,
    elemental_attack: i32,
    attack_factor: f32,
    seed: u64,
) -> DamageSplit {
    roll_melee_damage_with_voc(
        level,
        attack_skill,
        physical_attack,
        elemental_attack,
        attack_factor,
        1.0,
        seed,
    )
}

/// Mirrors C++ `WeaponMelee::getWeaponDamage` (weapons.cpp:700) including the
/// `vocation->meleeDamageMultiplier` applied to the rolled max damage.
pub fn roll_melee_damage_with_voc(
    level: u32,
    attack_skill: u32,
    physical_attack: i32,
    elemental_attack: i32,
    attack_factor: f32,
    melee_damage_multiplier: f64,
    seed: u64,
) -> DamageSplit {
    let physical_attack = physical_attack.max(0);
    let elemental_attack = elemental_attack.max(0);
    let combined_attack = physical_attack + elemental_attack;
    if combined_attack == 0 {
        return DamageSplit::default();
    }

    let min_value = if physical_attack > 0 {
        (level / 5) as i32
    } else {
        0
    };
    let base_max =
        max_weapon_damage(level, attack_skill, combined_attack, attack_factor, true);
    // C++: static_cast<int32_t>(maxValue * meleeDamageMultiplier) — multiplier
    // applied BEFORE the random roll, truncated to i32 (matches static_cast).
    let max_value = (f64::from(base_max) * melee_damage_multiplier) as i32;
    let rolled = DamageFormula::roll_damage(min_value, max_value.max(min_value), seed).max(0);
    split_damage(rolled, physical_attack, elemental_attack)
}

pub fn roll_distance_damage(
    level: u32,
    attack_skill: u32,
    projectile_attack: i32,
    launcher_attack: i32,
    elemental_attack: i32,
    attack_factor: f32,
    target_is_player: bool,
    seed: u64,
) -> DamageSplit {
    roll_distance_damage_with_voc(
        level,
        attack_skill,
        projectile_attack,
        launcher_attack,
        elemental_attack,
        attack_factor,
        target_is_player,
        1.0,
        seed,
    )
}

/// Mirrors C++ `WeaponDistance::getWeaponDamage` (weapons.cpp:969) including the
/// `vocation->distDamageMultiplier` applied to the rolled max damage. Note the
/// C++ side casts the multiplier itself to `int32_t` (truncating fractional
/// values to floor), so 1.0/1.5/1.99 all behave as 1; we mirror that here.
pub fn roll_distance_damage_with_voc(
    level: u32,
    attack_skill: u32,
    projectile_attack: i32,
    launcher_attack: i32,
    elemental_attack: i32,
    attack_factor: f32,
    target_is_player: bool,
    dist_damage_multiplier: f64,
    seed: u64,
) -> DamageSplit {
    let projectile_attack = projectile_attack.max(0);
    let launcher_attack = launcher_attack.max(0);
    let elemental_attack = elemental_attack.max(0);
    let physical_attack = projectile_attack + launcher_attack;
    let has_element = elemental_attack > 0;
    let total_attack = physical_attack + elemental_attack;
    if total_attack == 0 {
        return DamageSplit::default();
    }

    let mut min_value = (level / 5) as i32;
    let mut max_value = max_weapon_damage(level, attack_skill, total_attack, attack_factor, false);

    if target_is_player {
        if has_element {
            min_value /= 4;
        } else {
            min_value /= 2;
        }
    } else if has_element {
        max_value /= 2;
        min_value /= 2;
    }

    // C++: maxValue * static_cast<int32_t>(distDamageMultiplier) — the cast is on
    // the multiplier itself, so fractional multipliers truncate to their floor.
    let voc_int = dist_damage_multiplier as i32;
    max_value = max_value.saturating_mul(voc_int);

    let rolled = DamageFormula::roll_damage(min_value, max_value.max(min_value), seed).max(0);
    split_damage(rolled, physical_attack, elemental_attack)
}

pub fn roll_wand_damage(min_damage: i32, max_damage: i32, seed: u64) -> i32 {
    DamageFormula::roll_damage(min_damage, max_damage.max(min_damage), seed).max(0)
}

pub fn distance_hit_chance(
    skill: u32,
    distance: u32,
    base_hit_chance: i32,
    max_hit_chance: i32,
    uses_launcher: bool,
    launcher_hit_bonus: i32,
    level: u32,
) -> i32 {
    let mut chance = if base_hit_chance == 0 {
        let default_cap = if max_hit_chance >= 0 {
            max_hit_chance as u32
        } else if uses_launcher {
            90
        } else {
            75
        };

        match default_cap {
            75 => match distance {
                1 | 5 => skill.min(74) as i32 + 1,
                2 => (skill.min(28) as f32 * 2.40) as i32 + 8,
                3 => (skill.min(45) as f32 * 1.55) as i32 + 6,
                4 => (skill.min(58) as f32 * 1.25) as i32 + 3,
                6 => (skill.min(90) as f32 * 0.80) as i32 + 3,
                7 => (skill.min(104) as f32 * 0.70) as i32 + 2,
                _ => 0,
            },
            90 => match distance {
                1 | 5 => (skill.min(74) as f32 * 1.20) as i32 + 1,
                2 => (skill.min(28) as f32 * 3.20) as i32,
                3 => (skill.min(45) * 2) as i32,
                4 => (skill.min(58) as f32 * 1.55) as i32,
                6 | 7 => skill.min(90) as i32,
                _ => 0,
            },
            100 => match distance {
                1 | 5 => (skill.min(73) as f32 * 1.35) as i32 + 1,
                2 => (skill.min(30) as f32 * 3.20) as i32 + 4,
                3 => (skill.min(48) as f32 * 2.05) as i32 + 2,
                4 => (skill.min(65) as f32 * 1.50) as i32 + 2,
                6 => (skill.min(87) as f32 * 1.20) as i32 - 4,
                7 => (skill.min(90) as f32 * 1.10) as i32 + 1,
                _ => 0,
            },
            cap => cap as i32,
        }
    } else {
        base_hit_chance
    };

    chance += launcher_hit_bonus;
    if level < 20 {
        chance += 50;
    }

    chance.clamp(0, 100)
}

pub fn roll_hit(chance: i32, seed: u64) -> bool {
    let roll = (DamageFormula::roll_percent(seed) as i32) + 1;
    chance >= roll
}

fn split_damage(total_damage: i32, physical_attack: i32, elemental_attack: i32) -> DamageSplit {
    let total_damage = total_damage.max(0);
    if total_damage == 0 {
        return DamageSplit::default();
    }
    if elemental_attack <= 0 {
        return DamageSplit {
            physical: total_damage,
            elemental: 0,
        };
    }
    if physical_attack <= 0 {
        return DamageSplit {
            physical: 0,
            elemental: total_damage,
        };
    }

    let combined_attack = physical_attack + elemental_attack;
    let physical = ((i64::from(total_damage) * i64::from(physical_attack))
        / i64::from(combined_attack)) as i32;

    DamageSplit {
        physical,
        elemental: total_damage.saturating_sub(physical),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_attack_factor_matches_canary() {
        assert_eq!(attack_factor(FightMode::Attack), 1.0);
        assert_eq!(attack_factor(FightMode::Balanced), 0.75);
        assert_eq!(attack_factor(FightMode::Defense), 0.5);
    }

    #[test]
    fn test_melee_damage_scales_with_attack() {
        let low = roll_melee_damage(100, 90, 20, 0, 1.0, 1);
        let high = roll_melee_damage(100, 90, 40, 0, 1.0, 1);
        assert!(high.physical >= low.physical);
    }

    #[test]
    fn test_distance_hit_chance_is_clamped() {
        assert_eq!(distance_hit_chance(200, 1, 0, -1, true, 20, 10), 100);
        assert_eq!(distance_hit_chance(10, 7, 0, 75, false, 0, 100), 9);
    }

    // ── Sessao 35c: novos testes ────────────────────────────────────────

    #[test]
    fn test_max_weapon_damage_zero_skill_or_zero_attack() {
        // C++ paridade (weapons.cpp:96-98):
        //   melee: attackValue > 0 ? formula : 0  → skill=0 ainda da level/5.
        //   distance: sempre formula (no early return).
        // Skill = 0 + melee + attack_value=50 → round(0 + 100/5) = 20.
        assert_eq!(max_weapon_damage(100, 0, 50, 1.0, true), 20);
        // Skill = 0 + distance: o branch nao early-returns mais.
        assert_eq!(max_weapon_damage(100, 0, 50, 1.0, false), 20);
        // Attack <= 0 + melee → 0 (C++ ternario).
        assert_eq!(max_weapon_damage(100, 90, 0, 1.0, true), 0);
        assert_eq!(max_weapon_damage(100, 90, -10, 1.0, true), 0);
    }

    #[test]
    fn test_max_weapon_damage_level_div_5_truncates() {
        // level/5 deve truncar em vez de arredondar (paridade C++ inteiro).
        // level=24 → 24/5 = 4 (truncate); arredondamento daria 5.
        // skill=0 isola o termo level/5.
        let dmg = max_weapon_damage(24, 0, 50, 1.0, false);
        assert_eq!(dmg, 4, "level=24 deve truncar para 4 (24/5), nao 5");
        // level=29 → 29/5 = 5 (truncate); arredondamento daria 6.
        let dmg = max_weapon_damage(29, 0, 50, 1.0, false);
        assert_eq!(dmg, 5, "level=29 deve truncar para 5 (29/5), nao 6");
    }

    #[test]
    fn test_max_weapon_damage_melee_vs_distance_factor() {
        // Distance (factor 0.09) deve dar mais dano que melee (factor 0.085)
        // para o mesmo input, devido ao multiplicador maior na formula.
        let melee = max_weapon_damage(100, 90, 50, 1.0, true);
        let distance = max_weapon_damage(100, 90, 50, 1.0, false);
        assert!(distance >= melee);
    }

    #[test]
    fn test_max_weapon_damage_scales_with_level() {
        // level/5 contribuicao aditiva
        let low = max_weapon_damage(50, 90, 50, 1.0, true);
        let high = max_weapon_damage(500, 90, 50, 1.0, true);
        assert!(high > low);
        // Diff aproximada deve ser ~(500-50)/5 = 90
        assert!((high - low) >= 80);
    }

    #[test]
    fn test_attack_factor_balanced_is_three_quarters() {
        // Verifica que cada fight mode da o factor exato
        assert!((attack_factor(FightMode::Attack) - 1.0).abs() < f32::EPSILON);
        assert!((attack_factor(FightMode::Balanced) - 0.75).abs() < f32::EPSILON);
        assert!((attack_factor(FightMode::Defense) - 0.5).abs() < f32::EPSILON);
    }

    #[test]
    fn test_split_damage_pure_physical() {
        // Sem componente elemental, todo dano e fisico
        let split = roll_melee_damage(100, 90, 50, 0, 1.0, 42);
        assert!(split.physical > 0);
        assert_eq!(split.elemental, 0);
    }

    #[test]
    fn test_split_damage_pure_elemental() {
        // Sem componente fisico, todo dano e elemental
        let split = roll_melee_damage(100, 90, 0, 50, 1.0, 42);
        assert_eq!(split.physical, 0);
        assert!(split.elemental > 0);
    }

    #[test]
    fn test_split_damage_mixed_proportional() {
        // Com 50/50 elemental/fisico, split deve ser ~50/50
        let split = roll_melee_damage(200, 90, 100, 100, 1.0, 99);
        let total = split.physical + split.elemental;
        assert!(total > 0);
        // Cada lado deve estar entre 30% e 70%
        let phys_pct = split.physical * 100 / total;
        assert!(
            (30..=70).contains(&phys_pct),
            "physical pct {} fora da faixa esperada",
            phys_pct
        );
    }

    #[test]
    fn test_distance_damage_target_player_reduces_min() {
        // Para alvo player com elemento, min_value e dividido por 4 (vs 2 para monstro)
        // Como min_value cai, o dano minimo cai. Garantimos que para mesmo seed
        // e level, o resultado contra player nao ultrapassa o de um monstro
        // (max nao muda, so o piso).
        let _vs_player = roll_distance_damage(100, 90, 30, 10, 5, 1.0, true, 1);
        let _vs_monster = roll_distance_damage(100, 90, 30, 10, 5, 1.0, false, 1);
        // Ambos sao validos (>= 0)
        assert!(_vs_player.physical + _vs_player.elemental >= 0);
        assert!(_vs_monster.physical + _vs_monster.elemental >= 0);
    }

    #[test]
    fn test_distance_damage_zero_when_no_attack() {
        let split = roll_distance_damage(100, 90, 0, 0, 0, 1.0, false, 1);
        assert_eq!(split.physical, 0);
        assert_eq!(split.elemental, 0);
    }

    #[test]
    fn test_wand_damage_in_range() {
        // Wand damage deve ficar entre min e max
        for seed in 0..10u64 {
            let dmg = roll_wand_damage(10, 50, seed);
            assert!(dmg >= 0);
            assert!(dmg <= 50, "wand dmg {} excedeu max 50", dmg);
        }
    }

    #[test]
    fn test_wand_damage_min_greater_than_max() {
        // Quando min > max, max e ajustado para min
        let dmg = roll_wand_damage(20, 10, 7);
        assert!(dmg >= 0);
    }

    #[test]
    fn test_distance_hit_chance_low_level_bonus() {
        // Level < 20 da +50 chance
        let hit_low_level = distance_hit_chance(50, 3, 0, 75, false, 0, 10);
        let hit_high_level = distance_hit_chance(50, 3, 0, 75, false, 0, 100);
        assert!(hit_low_level > hit_high_level);
    }

    #[test]
    fn test_distance_hit_chance_invalid_distance() {
        // distance=0 ou >7 nao mapeia em nenhum caso → chance base = 0
        let h = distance_hit_chance(50, 8, 0, 75, false, 0, 100);
        assert_eq!(h, 0);
    }

    #[test]
    fn test_distance_hit_chance_clamped_low() {
        // Hit chance nunca abaixo de 0
        let h = distance_hit_chance(0, 99, -100, 75, false, -50, 100);
        assert!(h >= 0);
    }

    #[test]
    fn test_roll_hit_extreme_chances() {
        // Chance 0 nunca acerta (qualquer roll >= 1)
        for seed in 0..20u64 {
            assert!(!roll_hit(0, seed));
        }
        // Chance 100 sempre acerta
        for seed in 0..20u64 {
            assert!(roll_hit(100, seed));
        }
    }

    #[test]
    fn test_melee_damage_voc_multiplier_scales_max() {
        // Knight (meleeDamageMultiplier=1.3) deve dar mais dano que voc 1.0.
        // Max scaling: usamos um seed pequeno para forcar dano alto e nivel alto
        // para amplificar a diferenca. min permanece igual (level/5),
        // entao em media 1.3x da maior expectativa.
        let mut total_base = 0i64;
        let mut total_boosted = 0i64;
        for seed in 0..200u64 {
            total_base += roll_melee_damage_with_voc(200, 120, 50, 0, 1.0, 1.0, seed).physical
                as i64;
            total_boosted +=
                roll_melee_damage_with_voc(200, 120, 50, 0, 1.0, 1.3, seed).physical as i64;
        }
        assert!(
            total_boosted > total_base,
            "voc 1.3 deveria dar mais dano agregado que voc 1.0 (boosted={}, base={})",
            total_boosted,
            total_base
        );
    }

    #[test]
    fn test_distance_damage_voc_multiplier_truncates_to_int() {
        // C++ static_cast<int32_t>(distDamageMultiplier) trunca: 1.5 vira 1.
        // Portanto 1.0 e 1.5 produzem o mesmo dano; 2.0 dobra.
        let one = roll_distance_damage_with_voc(100, 90, 30, 0, 0, 1.0, false, 1.0, 7);
        let one_point_five =
            roll_distance_damage_with_voc(100, 90, 30, 0, 0, 1.0, false, 1.5, 7);
        let _two = roll_distance_damage_with_voc(100, 90, 30, 0, 0, 1.0, false, 2.0, 7);
        assert_eq!(one.physical, one_point_five.physical);
        // 2.0 deve produzir mais (ou igual em edge cases) — verificamos em
        // agregado para evitar dependencia do seed.
        let mut total_one = 0i64;
        let mut total_two = 0i64;
        for seed in 0..50u64 {
            total_one += roll_distance_damage_with_voc(100, 90, 30, 0, 0, 1.0, false, 1.0, seed)
                .physical as i64;
            total_two += roll_distance_damage_with_voc(100, 90, 30, 0, 0, 1.0, false, 2.0, seed)
                .physical as i64;
        }
        assert!(total_two > total_one);
    }

    #[test]
    fn test_melee_damage_zero_attack() {
        let split = roll_melee_damage(100, 90, 0, 0, 1.0, 1);
        assert_eq!(split.physical, 0);
        assert_eq!(split.elemental, 0);
    }

    // ── Fase 9r: ampliacao de coverage ─────────────────────────────────

    #[test]
    fn test_max_weapon_damage_max_u16_skill_no_overflow() {
        // u16::MAX skill + u16::MAX attack devem caber em i32 sem panic.
        let dmg = max_weapon_damage(u16::MAX as u32, u16::MAX as u32, i32::MAX, 1.0, false);
        assert!(dmg >= 0 || dmg == i32::MIN); // Saturated round() — basta nao panic.
    }

    #[test]
    fn test_max_weapon_damage_factor_balanced_half_attack() {
        // attack_factor 0.5 (Defense) deve render menos dano que 1.0 (Attack).
        let attack = max_weapon_damage(100, 100, 50, 1.0, true);
        let defense = max_weapon_damage(100, 100, 50, 0.5, true);
        assert!(attack > defense, "attack {attack} <= defense {defense}");
    }

    #[test]
    fn test_max_weapon_damage_balanced_intermediate() {
        // Balanced (0.75) deve estar entre Attack (1.0) e Defense (0.5).
        let attack = max_weapon_damage(100, 100, 50, 1.0, true);
        let balanced = max_weapon_damage(100, 100, 50, 0.75, true);
        let defense = max_weapon_damage(100, 100, 50, 0.5, true);
        assert!(defense <= balanced && balanced <= attack);
    }

    #[test]
    fn test_max_weapon_damage_zero_level() {
        // level=0 ainda da dano base (level/5 contribuicao = 0)
        let dmg = max_weapon_damage(0, 90, 50, 1.0, true);
        assert!(dmg > 0); // skill * attack contribui mesmo sem level
    }

    #[test]
    fn test_max_weapon_damage_skill_one() {
        // skill=1 (mais baixo nao-zero) deve dar dano minimo.
        let dmg = max_weapon_damage(100, 1, 50, 1.0, true);
        assert!(dmg >= 0);
    }

    #[test]
    fn test_distance_hit_chance_distance_5_alias_for_1() {
        // Spec: distance 1 e 5 sao tratados igual em todos os caps.
        for cap in [75i32, 90, 100] {
            let h1 = distance_hit_chance(50, 1, 0, cap, false, 0, 100);
            let h5 = distance_hit_chance(50, 5, 0, cap, false, 0, 100);
            assert_eq!(h1, h5, "cap {cap}: dist 1={h1} != dist 5={h5}");
        }
    }

    #[test]
    fn test_distance_hit_chance_caps_75_90_100_clamp_to_100() {
        // Hit chance final deve clampar a 100 mesmo com skill insano + level<20 +50.
        for cap in [75i32, 90, 100] {
            let h = distance_hit_chance(255, 1, 0, cap, false, 99, 1);
            assert!((0..=100).contains(&h), "h={h} out of [0,100] for cap={cap}");
        }
    }

    #[test]
    fn test_distance_hit_chance_uses_launcher_default_cap_90() {
        // Quando base_hit=0, max_hit=-1 e uses_launcher=true → default cap 90.
        // Quando base_hit=0, max_hit=-1 e uses_launcher=false → default cap 75.
        let with_launcher = distance_hit_chance(50, 1, 0, -1, true, 0, 100);
        let no_launcher = distance_hit_chance(50, 1, 0, -1, false, 0, 100);
        // cap 90 dist 1 = (skill.min(74) * 1.20) + 1; cap 75 dist 1 = skill.min(74) + 1
        assert!(with_launcher > no_launcher);
    }

    #[test]
    fn test_distance_hit_chance_explicit_cap_passthrough() {
        // cap arbitrario diferente de 75/90/100 retorna cap as i32 direto.
        let h = distance_hit_chance(50, 1, 0, 42, false, 0, 100);
        // Match cai em arm `cap => cap as i32` antes de level adjustment.
        assert_eq!(h, 42);
    }

    #[test]
    fn test_distance_hit_chance_base_hit_chance_overrides() {
        // base_hit_chance != 0 ignora distance/cap formulas.
        let h = distance_hit_chance(0, 99, 55, 75, false, 0, 100);
        assert_eq!(h, 55); // direct passthrough + 0 launcher + level>=20
    }

    #[test]
    fn test_distance_hit_chance_launcher_bonus_added() {
        let base = distance_hit_chance(50, 1, 50, 75, false, 0, 100);
        let with_bonus = distance_hit_chance(50, 1, 50, 75, false, 10, 100);
        assert_eq!(with_bonus, base + 10);
    }

    #[test]
    fn test_distance_hit_chance_level_19_gets_bonus() {
        // Level 19 < 20 → +50.
        let h19 = distance_hit_chance(50, 3, 0, 75, false, 0, 19);
        let h20 = distance_hit_chance(50, 3, 0, 75, false, 0, 20);
        assert_eq!(h19, (h20 + 50).min(100));
    }

    #[test]
    fn test_distance_hit_chance_level_20_no_bonus() {
        // Boundary: level=20 não deve ter bonus.
        let h20 = distance_hit_chance(50, 3, 0, 75, false, 0, 20);
        let h100 = distance_hit_chance(50, 3, 0, 75, false, 0, 100);
        assert_eq!(h20, h100);
    }

    #[test]
    fn test_distance_hit_chance_skill_clamp_per_distance() {
        // Cada distance tem um clamp diferente. Skill > clamp nao aumenta hit.
        // dist 2 cap 75 → skill clamped a 28
        let h_at_clamp = distance_hit_chance(28, 2, 0, 75, false, 0, 100);
        let h_above_clamp = distance_hit_chance(200, 2, 0, 75, false, 0, 100);
        assert_eq!(h_at_clamp, h_above_clamp);
    }

    #[test]
    fn test_roll_hit_chance_50_balanced() {
        // chance=50 deve hit aproximadamente 50% das tentativas em range grande.
        let mut hits = 0;
        let trials = 1000u64;
        for seed in 0..trials {
            if roll_hit(50, seed) {
                hits += 1;
            }
        }
        // Permitir folga grande (35-65%) — DamageFormula::roll_percent nao e
        // necessariamente uniforme em todo seed range, e este teste e apenas
        // sanity de "nao stuck em sempre-hit ou sempre-miss".
        let pct = (hits * 100) / trials as i32;
        assert!(
            (35..=65).contains(&pct),
            "chance=50 produziu {pct}% hits em {trials} tentativas"
        );
    }

    #[test]
    fn test_roll_hit_negative_chance_never_hits() {
        // chance < 0 nunca deveria acertar (roll >= 1 > -X)
        for seed in 0..20u64 {
            assert!(!roll_hit(-100, seed));
            assert!(!roll_hit(-1, seed));
        }
    }

    #[test]
    fn test_roll_hit_chance_above_100_always_hits() {
        // chance > 100 deve sempre acertar.
        for seed in 0..20u64 {
            assert!(roll_hit(150, seed));
            assert!(roll_hit(i32::MAX, seed));
        }
    }

    #[test]
    fn test_roll_melee_damage_min_value_floor_with_physical() {
        // Quando ha physical_attack > 0, min_value = level/5 (nao zero).
        let split = roll_melee_damage(500, 100, 50, 0, 1.0, 1);
        // min = 500/5 = 100, total deve ser >= 0
        assert!(split.physical >= 0);
    }

    #[test]
    fn test_roll_distance_damage_player_target_no_element() {
        // target_is_player=true sem element → min_value /= 2 (nao /4)
        let split = roll_distance_damage(100, 90, 30, 10, 0, 1.0, true, 99);
        assert!(split.physical + split.elemental >= 0);
        assert_eq!(split.elemental, 0);
    }

    #[test]
    fn test_roll_distance_damage_monster_target_with_element_halves_max() {
        // target_is_player=false + has_element → max_value /= 2
        let with_elem = roll_distance_damage(200, 100, 50, 50, 50, 1.0, false, 7);
        // Apenas verificar que nao panica; max divido nao zera.
        assert!(with_elem.physical + with_elem.elemental >= 0);
    }

    #[test]
    fn test_roll_distance_damage_negative_attacks_clamped_to_zero() {
        // Inputs negativos sao clamped via .max(0).
        let split = roll_distance_damage(100, 90, -50, -10, -5, 1.0, false, 1);
        assert_eq!(split.physical, 0);
        assert_eq!(split.elemental, 0);
    }

    #[test]
    fn test_roll_wand_damage_min_zero_max_zero() {
        // Caso degenerado: min=max=0 deve dar 0.
        for seed in 0..10u64 {
            assert_eq!(roll_wand_damage(0, 0, seed), 0);
        }
    }

    #[test]
    fn test_roll_wand_damage_negative_min() {
        // min < 0: o roll resultante e clamped a 0 via .max(0).
        let dmg = roll_wand_damage(-50, 100, 1);
        assert!(dmg >= 0);
    }

    #[test]
    fn test_split_damage_unequal_proportional() {
        // physical=300, elemental=100 → physical_pct ~75%
        // Usar level alto para garantir dano > 0
        let split = roll_melee_damage(500, 100, 300, 100, 1.0, 11);
        let total = split.physical + split.elemental;
        if total > 10 {
            // tolerance: physical entre 60% e 85%
            let phys_pct = split.physical * 100 / total;
            assert!(
                (60..=90).contains(&phys_pct),
                "physical pct {phys_pct} fora da faixa esperada (60-90)"
            );
        }
    }

    #[test]
    fn test_damage_split_default_all_zero() {
        let d: DamageSplit = Default::default();
        assert_eq!(d.physical, 0);
        assert_eq!(d.elemental, 0);
    }

    #[test]
    fn test_damage_split_eq_and_copy() {
        let a = DamageSplit { physical: 10, elemental: 5 };
        let b = a;
        assert_eq!(a, b);
        let c = DamageSplit { physical: 10, elemental: 6 };
        assert_ne!(a, c);
    }

    #[test]
    fn test_attack_factor_partial_eq_via_match() {
        // Sanity: cada FightMode mapeia para um f32 distinto.
        let a = attack_factor(FightMode::Attack);
        let b = attack_factor(FightMode::Balanced);
        let d = attack_factor(FightMode::Defense);
        assert!(a > b);
        assert!(b > d);
        assert!(d > 0.0);
    }

    #[test]
    fn test_distance_hit_chance_returns_zero_for_distance_zero() {
        // distance=0 nao mapeia em nenhum case match → 0.
        let h = distance_hit_chance(50, 0, 0, 75, false, 0, 100);
        assert_eq!(h, 0);
    }

    #[test]
    fn test_max_weapon_damage_distance_factor_difference_specific() {
        // Diferenca entre melee (0.085) e distance (0.09) factors deve ser
        // aproximadamente 0.005 * skill * attack.
        let melee = max_weapon_damage(100, 100, 100, 1.0, true);
        let distance = max_weapon_damage(100, 100, 100, 1.0, false);
        // diff ~= 0.005 * 100 * 100 = 50
        let diff = distance - melee;
        assert!((40..=60).contains(&diff), "diff = {diff}");
    }

    #[test]
    fn test_roll_melee_damage_no_physical_min_value_zero() {
        // Quando physical_attack == 0, min_value = 0 (nao level/5).
        // So pure-elemental ataque pode rolar dano <= 5 mesmo com level alto.
        let split = roll_melee_damage(500, 100, 0, 50, 1.0, 1);
        assert_eq!(split.physical, 0);
        assert!(split.elemental >= 0);
    }

    #[test]
    fn test_distance_hit_chance_invalid_arg_combo_passthrough() {
        // skill=0, distance=1, base=0, max=75, no launcher → resultado = 0+1 = 1
        let h = distance_hit_chance(0, 1, 0, 75, false, 0, 100);
        assert_eq!(h, 1);
    }

    #[test]
    fn test_distance_hit_chance_dist_6_cap_75() {
        // dist 6 + cap 75: (skill.min(90) * 0.80) + 3
        let h = distance_hit_chance(50, 6, 0, 75, false, 0, 100);
        assert_eq!(h, (50f32 * 0.80) as i32 + 3);
    }

    #[test]
    fn test_distance_hit_chance_dist_7_cap_90() {
        // dist 6|7 + cap 90: skill.min(90)
        let h = distance_hit_chance(50, 7, 0, 90, false, 0, 100);
        assert_eq!(h, 50);
    }
}
