//! Bonuses an attribute condition or a hex gives while it lasts.
//!
//! Maps to C++ `ConditionAttributes` (`creatures/combat/condition.cpp`). The
//! percentages turn into plain amounts when the condition starts, and the same
//! amounts leave when it ends.

use crate::creatures::creature::Creature;
use crate::creatures::player::Player;
use crate::enums::combat::CombatType;
use crate::items::abilities::COMBAT_COUNT;

const FIST: usize = 0;
const CLUB: usize = 1;
const SWORD: usize = 2;
const AXE: usize = 3;
const DISTANCE: usize = 4;
const SHIELD: usize = 5;
const FISHING: usize = 6;

/// Elements in the order of `CONDITION_PARAM_ABSORB_*` and `INCREASE_*`.
const PARAM_ELEMENTS: [CombatType; 10] = [
    CombatType::PhysicalDamage,
    CombatType::FireDamage,
    CombatType::EnergyDamage,
    CombatType::IceDamage,
    CombatType::EarthDamage,
    CombatType::DeathDamage,
    CombatType::HolyDamage,
    CombatType::LifeDrain,
    CombatType::ManaDrain,
    CombatType::DrownDamage,
];

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Attributes {
    pub skills: [i32; 13],
    pub skills_percent: [i32; 13],
    /// Maximum health, maximum mana, soul, magic level and capacity.
    pub stats: [i32; 5],
    pub stats_percent: [i32; 5],
    /// Damage dealt, damage received and healing received.
    pub buffs: [i32; 3],
    pub buffs_percent: [i32; 3],
    pub absorbs: [i32; COMBAT_COUNT],
    pub absorbs_percent: [i32; COMBAT_COUNT],
    pub increases: [i32; COMBAT_COUNT],
    pub increases_percent: [i32; COMBAT_COUNT],
    pub charm_chance: i32,
    pub disable_defense: bool,
}

/// `value` with the float rounding of C++: a percentage above or below 100.
fn beyond_hundred(value: i32, percent: i32) -> i32 {
    (value as f32 * ((percent - 100) as f32 / 100.0)) as i32
}

impl Attributes {
    /// C++ `ConditionAttributes::setParam`.
    pub fn set_param(&mut self, param: u8, value: i32) -> bool {
        let percent = value.max(0);
        match param {
            19 => [CLUB, AXE, SWORD].iter().for_each(|skill| self.skills[*skill] = value),
            20 => self.skills[FIST] = value,
            21 => self.skills[CLUB] = value,
            22 => self.skills[SWORD] = value,
            23 => self.skills[AXE] = value,
            24 => self.skills[DISTANCE] = value,
            25 => self.skills[SHIELD] = value,
            26 => self.skills[FISHING] = value,
            27 => self.stats[Player::STAT_MAX_HP] = value,
            28 => self.stats[Player::STAT_MAX_MANA] = value,
            30 => self.stats[Player::STAT_MAGIC_LEVEL] = value,
            31 => self.stats_percent[Player::STAT_MAX_HP] = percent,
            32 => self.stats_percent[Player::STAT_MAX_MANA] = percent,
            34 => self.stats_percent[Player::STAT_MAGIC_LEVEL] = percent,
            36 => [CLUB, AXE, SWORD].iter().for_each(|skill| self.skills_percent[*skill] = value),
            37 => self.skills_percent[FIST] = value,
            38 => self.skills_percent[CLUB] = value,
            39 => self.skills_percent[SWORD] = value,
            40 => self.skills_percent[AXE] = value,
            41 => self.skills_percent[DISTANCE] = value,
            42 => self.skills_percent[SHIELD] = value,
            43 => self.skills_percent[FISHING] = value,
            // Critical and leech skills follow the seven trainable ones.
            47..=52 => self.skills[usize::from(param) - 40] = value,
            53 => self.disable_defense = value != 0,
            54 => self.stats_percent[Player::STAT_CAPACITY] = percent,
            56 => self.buffs_percent[0] = percent,
            57 => self.buffs_percent[1] = percent,
            83 => self.buffs_percent[2] = percent,
            62..=71 => {
                self.absorbs_percent[PARAM_ELEMENTS[usize::from(param) - 62] as usize] = value;
            }
            72..=81 => {
                self.increases_percent[PARAM_ELEMENTS[usize::from(param) - 72] as usize] = value;
            }
            82 => self.charm_chance = i32::from(value as i8),
            _ => return false,
        }
        true
    }

    /// Turn the percentages into amounts for this creature and add them.
    pub fn apply(&mut self, creature: &mut Creature, player: Option<&mut Player>) {
        if self.disable_defense {
            creature.can_use_defense = false;
        }
        for (index, percent) in self.buffs_percent.iter().enumerate().filter(|(_, p)| **p != 0) {
            self.buffs[index] = beyond_hundred(creature.get_buff(index), *percent);
        }
        for index in 0..COMBAT_COUNT {
            let left = |current: i32, percent: i32| {
                ((100 - current) as f32 * percent as f32 / 100.0).round() as i32
            };
            if self.absorbs_percent[index] != 0 {
                self.absorbs[index] = left(creature.absorb_percent[index], self.absorbs_percent[index]);
            }
            if self.increases_percent[index] != 0 {
                self.increases[index] =
                    left(creature.increase_percent[index], self.increases_percent[index]);
            }
        }
        if let Some(player) = player.as_deref() {
            for (skill, percent) in self.skills_percent.iter().enumerate() {
                if *percent != 0 {
                    self.skills[skill] = beyond_hundred(player.skill_level(skill) as i32, *percent);
                }
            }
            for (stat, percent) in self.stats_percent.iter().enumerate() {
                if *percent == 0 {
                    continue;
                }
                self.stats[stat] = match stat {
                    Player::STAT_MAX_HP => beyond_hundred(creature.health_max, *percent),
                    Player::STAT_MAX_MANA => beyond_hundred(creature.mana_max, *percent),
                    Player::STAT_MAGIC_LEVEL => beyond_hundred(player.magic_level as i32, *percent),
                    Player::STAT_CAPACITY => {
                        (player.get_effective_capacity() as f32 * (*percent as f32 / 100.0)) as i32
                    }
                    _ => 0,
                };
            }
        }
        self.add(creature, player, 1);
    }

    /// Take away what [`Attributes::apply`] gave.
    pub fn revert(&self, creature: &mut Creature, player: Option<&mut Player>) {
        if self.disable_defense {
            creature.can_use_defense = true;
        }
        self.add(creature, player, -1);
    }

    fn add(&self, creature: &mut Creature, player: Option<&mut Player>, sign: i32) {
        for (index, amount) in self.buffs.iter().enumerate() {
            creature.set_buff(index, amount * sign);
        }
        for index in 0..COMBAT_COUNT {
            creature.absorb_percent[index] += self.absorbs[index] * sign;
            creature.increase_percent[index] += self.increases[index] * sign;
        }
        let charm = i32::from(creature.charm_chance_modifier) + self.charm_chance * sign;
        creature.charm_chance_modifier = charm.clamp(i8::MIN.into(), i8::MAX.into()) as i8;
        let Some(player) = player else {
            return;
        };
        for (skill, amount) in self.skills.iter().enumerate() {
            player.combat.var_skills[skill] += amount * sign;
        }
        for (stat, amount) in self.stats.iter().enumerate() {
            player.add_var_stat(stat, amount * sign);
        }
        let health = self.stats[Player::STAT_MAX_HP] * sign;
        let mana = self.stats[Player::STAT_MAX_MANA] * sign;
        if health != 0 {
            creature.health_max = (creature.health_max + health).max(1);
            creature.health = creature.health.min(creature.health_max);
            player.health_max = creature.health_max;
            player.health = creature.health;
        }
        if mana != 0 {
            creature.mana_max = (creature.mana_max + mana).max(0);
            creature.mana = creature.mana.min(creature.mana_max);
            player.mana_max = creature.mana_max;
            player.mana = creature.mana;
        }
    }

    /// Whether the skill window of the player changes.
    pub fn changes_skills(&self) -> bool {
        self.skills.iter().chain(&self.stats).any(|amount| *amount != 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::enums::creature::CreatureType;

    fn pair() -> (Creature, Player) {
        let mut creature = Creature::new(1, "Knight".into(), CreatureType::Player);
        (creature.health, creature.health_max) = (200, 200);
        let mut player = Player::new(1, 1);
        player.skills[SWORD].level = 80;
        player.magic_level = 10;
        (creature, player)
    }

    #[test]
    fn percentages_come_from_the_base_values_and_leave_as_they_came() {
        let (mut creature, mut player) = pair();
        let mut bonus = Attributes::default();
        assert!(bonus.set_param(36, 135)); // melee skills 135%
        assert!(bonus.set_param(31, 150)); // maximum health 150%
        assert!(bonus.set_param(57, 85)); // damage received 85%
        assert!(!bonus.set_param(9, 1));
        bonus.apply(&mut creature, Some(&mut player));
        assert_eq!(player.combat.var_skills[SWORD], 28);
        assert_eq!((creature.health_max, creature.health), (300, 200));
        assert_eq!(creature.get_buff(1), 85);

        creature.health = 290;
        // A skill gained in the meantime does not change what is taken back.
        player.skills[SWORD].level = 100;
        bonus.revert(&mut creature, Some(&mut player));
        assert_eq!(player.combat.var_skills[SWORD], 0);
        assert_eq!((creature.health_max, creature.health), (200, 200));
        assert_eq!(creature.get_buff(1), 100);
    }

    #[test]
    fn protection_takes_a_share_of_what_is_left() {
        let (mut creature, _) = pair();
        creature.absorb_percent[CombatType::FireDamage as usize] = 20;
        let mut bonus = Attributes::default();
        bonus.set_param(63, 50);
        bonus.apply(&mut creature, None);
        assert_eq!(creature.absorb_percent[CombatType::FireDamage as usize], 60);
        bonus.revert(&mut creature, None);
        assert_eq!(creature.absorb_percent[CombatType::FireDamage as usize], 20);
    }
}
