//! Weapon proficiency trees: the perks of each weapon, which of them the
//! player chose and what they add up to.
//!
//! C++: `Proficiencies::loadFromJson` and the `Player::*WeaponProficiency*`
//! functions. The replaced slots are in `proficiency_shape.rs`.

use std::collections::HashMap;
use std::path::Path;
use std::sync::OnceLock;

use rand::Rng;
use serde::Deserialize;

use super::proficiency_shape::{decode_shape_index, ShapePerk, ShapedSlot};
use super::weapon_perks::{EquippedPerks, SpellAugment, MAGIC_LEVEL_SKILL};
use crate::creatures::monster::monster::{BossRarity, MonsterType};
use crate::creatures::player::Player;
use crate::enums::combat::CombatType;

/// One perk of a tree. The names are those of `proficiencies.json`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
struct Perk {
    #[serde(rename = "Type")]
    kind: u16,
    value: f32,
    skill_id: i8,
    element_id: i32,
    damage_type: i32,
    range: u8,
    augment_type: u8,
    spell_id: u16,
    bestiary_id: u8,
    missile_id: u16,
    multiplier: f32,
    probability: f32,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct TreeLevel {
    perks: Vec<Perk>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Tree {
    proficiency_id: u16,
    levels: Vec<TreeLevel>,
}

static TREES: OnceLock<HashMap<u16, Tree>> = OnceLock::new();

/// Reads `json/proficiencies.json`. Returns the number of trees.
pub fn load_proficiencies(path: &Path) -> anyhow::Result<usize> {
    let trees: Vec<Tree> = serde_json::from_slice(&std::fs::read(path)?)?;
    let count = trees.len();
    let _ = TREES.set(trees.into_iter().map(|tree| (tree.proficiency_id, tree)).collect());
    Ok(count)
}

/// Whether hits with this item train a tree.
fn has_proficiency(item_id: u16) -> bool {
    crate::io::appearances::get_appearance_flags(item_id)
        .is_some_and(|flags| flags.proficiency_id != 0)
}

fn tree_of(item_id: u16) -> Option<&'static Tree> {
    let id = crate::io::appearances::get_appearance_flags(item_id)?.proficiency_id;
    TREES.get()?.get(&id)
}

/// `WeaponProficiencyPerkDamageType_t`.
fn element(damage_type: i32) -> Option<CombatType> {
    Some(match damage_type {
        1 => CombatType::PhysicalDamage,
        8 => CombatType::FireDamage,
        16 => CombatType::EarthDamage,
        32 => CombatType::EnergyDamage,
        64 => CombatType::IceDamage,
        128 => CombatType::HolyDamage,
        256 => CombatType::DeathDamage,
        1_048_576 => CombatType::Healing,
        _ => return None,
    })
}

/// `WeaponProficiencyPerkSkills_t` to the index in `Player::skills`.
fn skill_index(skill_id: i8) -> Option<usize> {
    Some(match skill_id {
        1 => MAGIC_LEVEL_SKILL,
        6 => 5,
        7 => 4,
        8 => 2,
        9 => 1,
        10 => 3,
        11 => 0,
        13 => 6,
        _ => return None,
    })
}

/// Percentages of the tree in the hundredths of a percent of the skills.
fn hundredths(value: f32) -> u16 {
    (value * 10_000.0) as u16
}

fn add_share(list: &mut Vec<(usize, f32)>, skill: usize, value: f32) {
    match list.iter_mut().find(|(known, _)| *known == skill) {
        Some((_, share)) => *share = (*share + value).max(0.0),
        None => list.push((skill, value.max(0.0))),
    }
}

impl EquippedPerks {
    fn add_tree_perk(&mut self, perk: &Perk) {
        const AUGMENT: u16 = 5;
        if perk.value < 0.0 && perk.kind != AUGMENT {
            return;
        }
        let damage_type = if perk.damage_type != 0 { perk.damage_type } else { perk.element_id };
        // Physical is not an element for the magic level and critical perks.
        let any_element = element(damage_type).map(|element| element as usize);
        let magic_element = any_element.filter(|&element| element > 0);
        let skill = skill_index(perk.skill_id);
        let value = perk.value;
        let flat = value as u8;
        let sum = |total: u8| total.wrapping_add(flat);
        match perk.kind {
            0 => self.attack = sum(self.attack),
            1 => self.defense = sum(self.defense),
            2 => self.weapon_shield_mod = sum(self.weapon_shield_mod),
            3 => match skill {
                Some(MAGIC_LEVEL_SKILL) => self.magic_level = sum(self.magic_level),
                Some(skill) => {
                    let bonus = self.skills.entry(skill).or_default();
                    *bonus = bonus.wrapping_add(flat);
                }
                None => {}
            },
            4 => {
                if let Some(element) = magic_element {
                    self.special_magic_level[element] += value as i32;
                }
            }
            AUGMENT => {
                if perk.augment_type != 0 && perk.spell_id > 0 {
                    self.spell_augments.push(SpellAugment {
                        spell_id: perk.spell_id,
                        kind: perk.augment_type,
                        value,
                    });
                }
            }
            6 => {
                if perk.bestiary_id > 0 {
                    self.bestiary_race_damage += value;
                    self.bestiary_race = perk.bestiary_id;
                }
            }
            7 => self.boss_and_sinister_damage += value,
            8 => self.crit_chance += hundredths(value),
            9 => {
                if let Some(element) = magic_element {
                    self.crit_chance_element[element] += i32::from(hundredths(value));
                }
            }
            12 => self.crit_damage += hundredths(value),
            13 => {
                if let Some(element) = magic_element {
                    self.crit_damage_element[element] += i32::from(hundredths(value));
                }
            }
            16 => self.mana_leech += hundredths(value),
            17 => self.life_leech += hundredths(value),
            18 => self.mana_on_hit = sum(self.mana_on_hit),
            22 => {
                if perk.range > 0 {
                    let damage = self.damage_at_range.entry(perk.range).or_default();
                    *damage = damage.wrapping_add(flat);
                }
            }
            23 => self.ranged_hit_chance += value,
            24 => self.attack_range = sum(self.attack_range),
            25 => {
                if let Some(skill) = skill {
                    add_share(&mut self.skill_as_auto_attack_damage, skill, value);
                }
            }
            26 => {
                if let Some(skill) = skill {
                    add_share(&mut self.skill_as_spell_damage, skill, value);
                }
            }
            27 => {
                if let Some(skill) = skill {
                    add_share(&mut self.skill_as_spell_healing, skill, value);
                }
            }
            31 => {
                if let Some(element) = any_element {
                    self.elemental_pierce[element] += value;
                }
            }
            kind => self.add_common(kind, value),
        }
    }

    /// Kinds the trees and the shaped slots share.
    fn add_common(&mut self, kind: u16, value: f32) {
        let flat = value as u8;
        match kind {
            10 => self.crit_chance_runes += hundredths(value),
            11 => self.crit_chance_auto_attack += hundredths(value),
            14 => self.crit_damage_runes += hundredths(value),
            15 => self.crit_damage_auto_attack += hundredths(value),
            19 => self.life_on_hit = self.life_on_hit.wrapping_add(flat),
            20 => self.mana_on_kill = self.mana_on_kill.wrapping_add(flat),
            21 => self.life_on_kill = self.life_on_kill.wrapping_add(flat),
            28 => self.alpha_strike += value,
            29 => self.omega_strike += value,
            30 => self.armor_penetration += value,
            _ => {}
        }
    }

    /// `best_skill` is the highest combat skill of the player.
    fn add_shaped_slot(&mut self, slot: &ShapedSlot, best_skill: usize) {
        let Some(entry) = decode_shape_index(slot.perk) else {
            return;
        };
        let value = entry.value_at_rank(slot.rank);
        match entry.perk {
            ShapePerk::SpellAugment { kind, spell_id, .. } => {
                self.spell_augments.push(SpellAugment { spell_id, kind, value });
            }
            ShapePerk::BestiaryDamage { class } => {
                self.bestiary_race_damage += value;
                self.bestiary_race = class;
            }
            ShapePerk::Other(33) => {
                add_share(&mut self.skill_as_auto_attack_damage, best_skill, value);
            }
            ShapePerk::Other(34) => add_share(&mut self.skill_as_spell_damage, best_skill, value),
            ShapePerk::Other(35) => add_share(&mut self.skill_as_spell_healing, best_skill, value),
            ShapePerk::Other(kind) => self.add_common(u16::from(kind), value),
        }
    }
}

/// Shot of the "homing missile" perk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HomingMissile {
    pub damage: i32,
    pub combat_type: CombatType,
    /// Distance effect from the player to the target.
    pub missile: u16,
    /// Effect on the target.
    pub effect: u16,
}

impl HomingMissile {
    fn of(perk: &Perk, level: u32) -> Option<Self> {
        const EFFECT_DRAW_BLOOD: u16 = 1;
        let combat_type =
            element(if perk.damage_type != 0 { perk.damage_type } else { perk.element_id })?;
        let effect = match combat_type {
            CombatType::PhysicalDamage => EFFECT_DRAW_BLOOD,
            CombatType::IceDamage => 176,
            CombatType::FireDamage => 177,
            CombatType::EarthDamage => 178,
            CombatType::EnergyDamage => 179,
            CombatType::DeathDamage => 180,
            CombatType::HolyDamage => 181,
            _ => return None,
        };
        let damage = (perk.multiplier * level as f32) as i32;
        (damage > 0).then_some(Self { damage, combat_type, missile: perk.missile_id, effect })
    }
}

/// Experience one kill is worth, before the rate.
fn kill_experience(
    stars: u8,
    is_boss: bool,
    rarity: Option<BossRarity>,
    forge: u8,
    soulpit_boss: bool,
) -> u32 {
    const INFLUENCED: u8 = 1;
    const FIENDISH: u8 = 2;
    if soulpit_boss {
        return 1500;
    }
    if is_boss {
        return match rarity {
            Some(BossRarity::Bane) => 500,
            Some(BossRarity::Archfoe) => 5000,
            Some(BossRarity::Nemesis) => 15_000,
            None => 0,
        };
    }
    const BY_STARS: [u32; 6] = [1, 30, 70, 100, 165, 240];
    let base = BY_STARS.get(usize::from(stars)).copied().unwrap_or(0);
    match forge {
        INFLUENCED => (f64::from(base) * 1.1) as u32,
        FIENDISH => (f64::from(base) * 2.5) as u32,
        _ => base,
    }
}

impl Player {
    /// Weapon type in the hands whose tree applies, 0 for none.
    pub fn proficiency_weapon(&self) -> u16 {
        self.held_weapon().map(|item| item.type_id).filter(|&id| has_proficiency(id)).unwrap_or(0)
    }

    /// Rebuilds `weapon_perks` for the weapon in the hands.
    pub fn refresh_weapon_perks(&mut self) {
        self.weapon_perks = Default::default();
        let item_id = self.proficiency_weapon();
        let Some(tree) = tree_of(item_id) else {
            return;
        };
        self.sanitize_shaped_slots(item_id);
        let Some(entry) = self.weapon_proficiencies.get(&item_id) else {
            return;
        };

        let mut perks = EquippedPerks::default();
        for &(level, position) in &entry.active_perks {
            let perk = usize::from(level)
                .checked_sub(1)
                .and_then(|level| tree.levels.get(level))
                .and_then(|level| level.perks.get(usize::from(position).checked_sub(1)?));
            if let Some(perk) = perk {
                perks.add_tree_perk(perk);
            }
        }
        let shaped = entry.shaped.clone();
        self.weapon_perks = perks;
        // The skills already count what the tree gives them.
        let best = self.best_combat_skill();
        for slot in &shaped {
            self.weapon_perks.add_shaped_slot(slot, best);
        }
    }

    fn best_combat_skill(&self) -> usize {
        let skills = [0, 1, 2, 3, 4].map(|skill| (skill, self.total_skill(skill)));
        let magic = (MAGIC_LEVEL_SKILL, self.total_magic_level() as i32);
        let mut best = (0, 0);
        for (skill, level) in skills.into_iter().chain([magic]) {
            if level > best.1 {
                best = (skill, level);
            }
        }
        best.0
    }

    /// Replaces the chosen perks of a weapon. `perks` are the 0-based levels
    /// and positions of the client; one bad entry refuses them all.
    /// C++ `Player::setWeaponProficiencyActivePerks`.
    pub fn set_active_perks(&mut self, item_id: u16, perks: &[(u8, u8)]) -> bool {
        let Some(tree) = tree_of(item_id) else {
            return false;
        };
        let Some(entry) = self.weapon_proficiencies.get_mut(&item_id) else {
            return false;
        };
        let mut active: Vec<(u8, u8)> = Vec::with_capacity(perks.len().min(tree.levels.len()));
        for &(level, position) in perks {
            let known = tree
                .levels
                .get(usize::from(level))
                .is_some_and(|level| usize::from(position) < level.perks.len());
            if !known || active.iter().any(|&(taken, _)| taken == level + 1) {
                return false;
            }
            active.push((level + 1, position + 1));
        }
        entry.active_perks = active;
        self.refresh_weapon_perks();
        true
    }

    /// Adds to the experience of the weapon in the hands. Returns its item id
    /// and the value for the 0x5C packet. C++ `sendWeaponProficiencyExperience`.
    pub fn add_weapon_proficiency_experience(&mut self, amount: u32) -> Option<(u16, u32)> {
        let item_id = self.proficiency_weapon();
        if item_id == 0 {
            return None;
        }
        if amount == 0 && !self.weapon_proficiencies.contains_key(&item_id) {
            return Some((item_id, 0));
        }
        let entry = self.weapon_proficiencies.entry(item_id).or_default();
        entry.experience = entry.experience.saturating_add(amount);
        Some((item_id, entry.experience))
    }

    /// Experience a kill gives the weapon, with `rateWeaponProficiency`.
    pub fn proficiency_for_kill(monster: &MonsterType, forge: u8, soulpit_boss: bool) -> u32 {
        let rate = crate::config::get_float("rateWeaponProficiency").max(0.0);
        let base = kill_experience(
            monster.bestiary_stars,
            monster.is_any_boss(),
            monster.unlocks.boss,
            forge,
            soulpit_boss,
        );
        (f64::from(base) * rate).round() as u32
    }

    /// Rolls the "homing missile" perks of the weapon in the hands: at most one
    /// shot for each hit. C++ `tryProcWeaponProficiencyHomingMissile`.
    pub fn roll_homing_missile(&self) -> Option<HomingMissile> {
        const HOMING_MISSILE: u16 = 32;
        let item_id = self.held_weapon()?.type_id;
        let entry = self.weapon_proficiencies.get(&item_id)?;
        let tree = tree_of(item_id)?;
        for (level, perks) in tree.levels.iter().enumerate() {
            for (position, perk) in perks.perks.iter().enumerate() {
                let slot = (level as u8 + 1, position as u8 + 1);
                if perk.kind != HOMING_MISSILE
                    || !entry.active_perks.contains(&slot)
                    || perk.probability <= 0.0
                    || !rand::thread_rng().gen_bool(f64::from(perk.probability).min(1.0))
                {
                    continue;
                }
                if let Some(missile) = HomingMissile::of(perk, self.level) {
                    return Some(missile);
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trees() -> &'static HashMap<u16, Tree> {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/json/proficiencies.json");
        let _ = load_proficiencies(&path);
        TREES.get().unwrap()
    }

    #[test]
    fn the_datapack_trees_load() {
        let trees = trees();
        assert!(trees.len() > 400);
        assert!(trees.values().all(|tree| tree.levels.iter().all(|level| !level.perks.is_empty())));
        let missile = trees
            .values()
            .flat_map(|tree| &tree.levels)
            .flat_map(|level| &level.perks)
            .find(|perk| perk.kind == 32 && perk.element_id == 16)
            .unwrap();
        let shot = HomingMissile::of(missile, 100).unwrap();
        assert_eq!((shot.combat_type, shot.effect), (CombatType::EarthDamage, 178));
        assert_eq!(shot.damage, (missile.multiplier * 100.0) as i32);
    }

    #[test]
    fn tree_perks_add_up() {
        let mut total = EquippedPerks::default();
        let perk = |kind, value| Perk { kind, value, ..Default::default() };
        total.add_tree_perk(&perk(0, 3.0));
        total.add_tree_perk(&perk(0, 2.0));
        total.add_tree_perk(&perk(8, 0.05));
        total.add_tree_perk(&perk(1, -4.0));
        total.add_tree_perk(&Perk { skill_id: 1, ..perk(3, 2.0) });
        total.add_tree_perk(&Perk { skill_id: 8, ..perk(3, 1.0) });
        total.add_tree_perk(&Perk { skill_id: 7, ..perk(25, 0.1) });
        // A negative augment (cooldown) counts, unlike the other kinds.
        total.add_tree_perk(&Perk { augment_type: 6, spell_id: 80, ..perk(5, -2.0) });
        // Physical gives no magic level, but it can pierce.
        total.add_tree_perk(&Perk { damage_type: 1, ..perk(4, 2.0) });
        total.add_tree_perk(&Perk { element_id: 1, ..perk(31, 0.02) });
        assert_eq!((total.attack, total.defense, total.crit_chance), (5, 0, 500));
        assert_eq!((total.magic_level, total.skills[&2]), (2, 1));
        assert_eq!(total.skill_as_auto_attack_damage, vec![(4, 0.1)]);
        assert_eq!(total.spell_augments[0].value, -2.0);
        assert_eq!(total.special_magic_level, [0; 14]);
        assert_eq!(total.elemental_pierce[0], 0.02);
    }

    #[test]
    fn shaped_slots_use_the_highest_skill() {
        let mut player = Player::new(1, 1);
        player.magic_level = 90;
        player.skills[4].level = 80;
        assert_eq!(player.best_combat_skill(), MAGIC_LEVEL_SKILL);
        player.skills[4].level = 90;
        assert_eq!(player.best_combat_skill(), 4);

        let mut total = EquippedPerks::default();
        let slot = |perk, rank| ShapedSlot { level: 1, position: 1, perk, rank };
        total.add_shaped_slot(&slot(292, 10), 4);
        total.add_shaped_slot(&slot(251, 0), 4);
        total.add_shaped_slot(&slot(285, 3), 4);
        assert_eq!(total.skill_as_spell_damage, vec![(4, 0.01 + 0.007 * 10.0)]);
        assert!(total.skill_as_spell_healing.is_empty());
        assert_eq!((total.bestiary_race, total.life_on_hit), (1, 5));
    }

    #[test]
    fn a_kill_is_worth_its_stars_or_its_rarity() {
        assert_eq!(kill_experience(0, false, None, 0, false), 1);
        assert_eq!(kill_experience(5, false, None, 0, false), 240);
        assert_eq!(kill_experience(4, false, None, 1, false), 181);
        assert_eq!(kill_experience(4, false, None, 2, false), 412);
        assert_eq!(kill_experience(5, true, Some(BossRarity::Archfoe), 2, false), 5000);
        assert_eq!(kill_experience(0, true, None, 0, false), 0);
        assert_eq!(kill_experience(3, true, None, 0, true), 1500);
    }
}
