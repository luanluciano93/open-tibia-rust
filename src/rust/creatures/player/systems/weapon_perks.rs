//! What the active proficiency perks of the equipped weapon give the player.
//!
//! C++: `EquippedWeaponProficiencyBonuses` (`creatures/players/player.hpp`).
//! Rebuilt whenever the weapon, its level or its perks change; combat only
//! reads it. Chances and leech are in hundredths of a percent, like the skills.

use std::collections::HashMap;

/// Size of the tables indexed by `CombatType as usize`.
pub const ELEMENTS: usize = 14;

/// `WeaponProficiencyPerkAugmentType_t`: what an augment changes.
pub mod augment_kind {
    pub const BASE_DAMAGE: u8 = 2;
    pub const HEALING: u8 = 3;
    pub const COOLDOWN: u8 = 6;
    pub const LIFE_LEECH: u8 = 14;
    pub const MANA_LEECH: u8 = 15;
    pub const CRITICAL_EXTRA_DAMAGE: u8 = 16;
    pub const CRITICAL_HIT_CHANCE: u8 = 17;
}

/// Extra damage, cooldown and so on for one spell.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SpellAugment {
    pub spell_id: u16,
    /// One of [`augment_kind`].
    pub kind: u8,
    pub value: f32,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct EquippedPerks {
    pub attack: u8,
    pub defense: u8,
    pub weapon_shield_mod: u8,
    /// Bonus per index of `Player::skills`.
    pub skills: HashMap<usize, u8>,
    /// Bonus to the magic level itself (`SKILL_MAGLEVEL`).
    pub magic_level: u8,
    pub special_magic_level: [i32; ELEMENTS],
    pub spell_augments: Vec<SpellAugment>,
    /// Bestiary class the next field applies to; 0 is none.
    pub bestiary_race: u8,
    pub bestiary_race_damage: f32,
    pub boss_and_sinister_damage: f32,
    pub crit_chance: u16,
    pub crit_chance_auto_attack: u16,
    pub crit_chance_runes: u16,
    pub crit_chance_element: [i32; ELEMENTS],
    pub crit_damage: u16,
    pub crit_damage_auto_attack: u16,
    pub crit_damage_runes: u16,
    pub crit_damage_element: [i32; ELEMENTS],
    pub mana_leech: u16,
    pub life_leech: u16,
    pub mana_on_hit: u8,
    pub life_on_hit: u8,
    pub mana_on_kill: u8,
    pub life_on_kill: u8,
    /// Perfect shot: damage per distance.
    pub damage_at_range: HashMap<u8, u8>,
    pub ranged_hit_chance: f32,
    pub attack_range: u8,
    /// Share of a skill added to the hit; `MAGIC_LEVEL_SKILL` is the magic level.
    pub skill_as_auto_attack_damage: Vec<(usize, f32)>,
    pub skill_as_spell_damage: Vec<(usize, f32)>,
    pub skill_as_spell_healing: Vec<(usize, f32)>,
    /// Against targets above 95% of their health.
    pub alpha_strike: f32,
    /// Against targets below 30% of their health.
    pub omega_strike: f32,
    pub armor_penetration: f32,
    pub elemental_pierce: [f32; ELEMENTS],
}

/// Skill index standing for the magic level in the `skill_as_*` lists.
pub const MAGIC_LEVEL_SKILL: usize = usize::MAX;
