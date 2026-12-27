//! Proficiencies — weapon specialization system.
//! Storage keys: 114000-114999

use std::collections::HashMap;

const BASE: i32 = 114_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum ProficiencyType {
    Sword = 0,
    Axe = 1,
    Club = 2,
    Distance = 3,
    Shielding = 4,
    Fist = 5,
}

pub fn get_xp(storage: &HashMap<i32, i32>, prof: ProficiencyType) -> u32 {
    storage
        .get(&(BASE + prof as i32))
        .copied()
        .unwrap_or(0)
        .max(0) as u32
}

pub fn add_xp(storage: &mut HashMap<i32, i32>, prof: ProficiencyType, xp: u32) {
    let current = get_xp(storage, prof);
    storage.insert(BASE + prof as i32, (current + xp) as i32);
}

/// Bonus multiplier: each 1000 xp = 1% bonus, max 10%.
pub fn bonus(storage: &HashMap<i32, i32>, prof: ProficiencyType) -> f32 {
    let level = get_xp(storage, prof);
    1.0 + ((level / 1000).min(10) as f32 / 100.0)
}

/// Map weapon type (from ItemType::weapon_type) to proficiency type.
pub fn from_weapon_type(weapon_type: u8) -> Option<ProficiencyType> {
    match weapon_type {
        1 => Some(ProficiencyType::Sword),
        2 => Some(ProficiencyType::Club),
        3 => Some(ProficiencyType::Axe),
        5 => Some(ProficiencyType::Distance),
        4 => Some(ProficiencyType::Shielding),
        9 => Some(ProficiencyType::Fist),
        _ => None,
    }
}

/// Add proficiency XP based on combat action.
/// Called after successful melee/distance hit.
/// C++ adds 1 XP per hit by default.
pub fn add_combat_xp(storage: &mut HashMap<i32, i32>, weapon_type: u8) {
    if let Some(prof) = from_weapon_type(weapon_type) {
        add_xp(storage, prof, 1);
    }
}

/// Get current proficiency level (xp / 1000).
pub fn level(storage: &HashMap<i32, i32>, prof: ProficiencyType) -> u32 {
    get_xp(storage, prof) / 1000
}
