//! Fight state of a player that is not saved, plus the totals combat reads.
//!
//! C++: members of `Player` (`creatures/players/player.hpp`) such as
//! `bloodHitCount`, `attackedSet`, `unjustifiedKills` and `getSkillLevel`.

use std::collections::{HashMap, HashSet};

use crate::creatures::player::stance::Stance;
use crate::creatures::player::systems::weapon_perks::ELEMENTS;
use crate::creatures::player::wheel::{
    WheelAvatarSkill, WheelMajor, WheelStat,
};
use crate::creatures::player::Player;
use crate::game::condition_system::ConditionType;
use crate::enums::combat::CombatType;
use crate::items::item_script::Augment;
use crate::items::item_type::get_item_type;

/// Skill indexes above the seven trainable ones (C++ `skills_t`).
pub const SKILL_CRIT_CHANCE: usize = 7;
pub const SKILL_CRIT_DAMAGE: usize = 8;
pub const SKILL_LIFE_LEECH_CHANCE: usize = 9;
pub const SKILL_LIFE_LEECH: usize = 10;
pub const SKILL_MANA_LEECH_CHANCE: usize = 11;
pub const SKILL_MANA_LEECH: usize = 12;

/// `PlayerFlags_t` bits combat asks about.
pub const FLAG_CANNOT_USE_COMBAT: u64 = 1 << 0;
pub const FLAG_CANNOT_ATTACK_PLAYER: u64 = 1 << 1;
pub const FLAG_CANNOT_ATTACK_MONSTER: u64 = 1 << 2;
pub const FLAG_CANNOT_BE_ATTACKED: u64 = 1 << 3;
pub const FLAG_CAN_SENSE_INVISIBILITY: u64 = 1 << 7;
pub const FLAG_IGNORED_BY_MONSTERS: u64 = 1 << 8;
pub const FLAG_NOT_GAIN_IN_FIGHT: u64 = 1 << 9;
pub const FLAG_INFINITE_MANA: u64 = 1 << 10;
pub const FLAG_INFINITE_HARMONY: u64 = 1 << 11;
pub const FLAG_INFINITE_SOUL: u64 = 1 << 12;
pub const FLAG_NO_EXHAUSTION: u64 = 1 << 13;
pub const FLAG_CANNOT_USE_SPELLS: u64 = 1 << 14;
pub const FLAG_CAN_ALWAYS_LOGIN: u64 = 1 << 16;
pub const FLAG_CAN_BROADCAST: u64 = 1 << 17;
pub const FLAG_CAN_TALK_RED_PRIVATE: u64 = 1 << 23;
pub const FLAG_INFINITE_CAPACITY: u64 = 1 << 21;
pub const FLAG_NOT_GAIN_MANA: u64 = 1 << 27;
pub const FLAG_NOT_GAIN_SKILL: u64 = 1 << 29;
pub const FLAG_SET_MAX_SPEED: u64 = 1 << 30;
pub const FLAG_IGNORE_PROTECTION_ZONE: u64 = 1 << 34;
pub const FLAG_IGNORE_SPELL_CHECK: u64 = 1 << 35;
pub const FLAG_IGNORE_WEAPON_CHECK: u64 = 1 << 36;
pub const FLAG_CANNOT_BE_MUTED: u64 = 1 << 37;
pub const FLAG_ALWAYS_PREMIUM: u64 = 1 << 38;
pub const FLAG_CAN_MAP_CLICK_TELEPORT: u64 = 1 << 39;
pub const FLAG_IS_GAME_TESTER: u64 = 1 << 41;
pub const FLAG_HAS_FULL_LIGHT: u64 = 1 << 43;
pub const FLAG_NOT_GAIN_UNJUSTIFIED: u64 = 1 << 45;

/// Hits a skill keeps advancing for without drawing blood.
const SKILL_HITS: u8 = 30;

/// How a hit was stopped (C++ `BlockType_t`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Block {
    #[default]
    None,
    Defense,
    Armor,
    Immunity,
}

/// Murder that was not justified (row of `player_kills`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnjustifiedKill {
    /// Database id of the victim.
    pub target: u32,
    /// Unix time in seconds.
    pub time: i64,
    pub unavenged: bool,
}

#[derive(Debug, Clone, Default)]
pub struct CombatState {
    pub standing: Option<crate::game::player_moves::Standing>,
    pub walkthrough: crate::game::player_moves::Push,
    pub shield_blocks: u8,
    pub blood_hits: u8,
    /// Whether the last hit counts for the weapon skill.
    pub trains_skill: bool,
    pub last_block: Block,
    /// Database ids of the players attacked during this fight.
    pub attacked: HashSet<u32>,
    pub kills: Vec<UnjustifiedKill>,
    /// Conditions the Cleanse charm removed, with the end of the immunity (ms).
    pub cleansed: HashMap<ConditionType, i64>,
    pub last_hazard_critical_ms: i64,
    /// When a combat last put each kind of condition on the player.
    pub last_condition_ms: HashMap<ConditionType, i64>,
    /// Last aggressive spell or attack (C++ `lastAggressiveAction`).
    pub last_aggressive_ms: i64,
    /// End of the avatar the legs started.
    pub avatar_until_ms: Option<i64>,
    pub no_fear_until_ms: i64,
    /// Skill bonus of the active conditions (C++ `varSkills`).
    pub var_skills: [i32; 13],
    /// Special magic level of the active conditions, by element.
    pub var_special_magic: [i32; 14],
    /// Monk harmony points, 0 to 5.
    pub harmony: u8,
    pub serene: bool,
    /// Vocations whose monk aura reaches this player, bit by base vocation.
    pub monk_aura: u8,
    pub monk_aura_until_ms: i64,
    /// A spell keeps the monk serene until then.
    pub serene_until_ms: i64,
    /// Sanctuary: factor of the harmony that was spent, and its end (ms).
    pub sanctuary: f32,
    pub sanctuary_until_ms: i64,
    /// Source, condition and chance of not taking it (`addDeflectCondition`).
    pub deflects: Vec<(String, ConditionType, u8)>,
    /// Faction given by a script instead of the one of the players.
    pub faction: Option<u8>,
}

impl CombatState {
    /// C++ `Player::onAttackedCreatureBlockHit`.
    pub fn on_hit(&mut self, block: Block) {
        self.last_block = block;
        self.trains_skill = match block {
            Block::None => {
                self.blood_hits = SKILL_HITS;
                self.shield_blocks = SKILL_HITS;
                true
            }
            Block::Defense | Block::Armor if self.blood_hits > 0 => {
                self.blood_hits -= 1;
                true
            }
            _ => false,
        };
    }
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as i64)
}

impl Player {
    /// Slots C++ `getEquippedItems` looks at: all but the ammunition.
    pub const WORN_SLOTS: [u8; 9] = [1, 2, 3, 4, 5, 6, 7, 8, 9];
    pub(crate) const SKILL_DISTANCE: usize = 4;

    /// Chance of not taking a condition (C++ `getDeflectConditionChance`).
    pub fn deflect_chance(&self, kind: ConditionType) -> u8 {
        let worn = if kind == ConditionType::Paralyze { self.total_abilities.deflect_paralyze } else { 0 };
        let given = self.combat.deflects.iter().filter(|(_, deflected, _)| *deflected == kind);
        given.map(|(_, _, chance)| *chance).fold(worn, u8::max)
    }

    pub fn has_flag(&self, flag: u64) -> bool {
        self.group_flags & flag != 0
    }

    /// C++ `PlayerWheel::checkAvatarSkill` with the timers read from the wheel.
    pub fn avatar_skill(&self, skill: WheelAvatarSkill) -> i32 {
        self.wheel.avatar_skill(skill, now_ms())
    }

    /// Skill with every bonus on it (C++ `Player::getSkillLevel`).
    pub fn total_skill(&self, index: usize) -> i32 {
        let base = self.skills.get(index).map_or(0, |skill| i32::from(skill.level));
        let mut level = (i32::from(self.loyalty_skill(index))
            + self.get_equipment_skill_bonus(index)
            + self.combat.var_skills.get(index).copied().unwrap_or(0))
        .max(0);

        let perks = &self.weapon_perks;
        match index {
            1..=3 => {
                level += self.wheel.get_stat(WheelStat::Melee)
                    + self.wheel.major_if("Battle Instinct", WheelMajor::Melee);
            }
            4 => {
                level += self.wheel.get_stat(WheelStat::Distance)
                    + self.wheel.major_if("Positional Tactics", WheelMajor::Distance);
            }
            5 => level += self.wheel.major_if("Battle Instinct", WheelMajor::Shield),
            0 => {
                level += self.wheel.get_stat(WheelStat::Fist);
                // Virtue of Justice.
                if self.virtue == 2 {
                    let share = if self.combat.serene { 0.30 } else { 0.15 };
                    level += (f64::from(base) * share) as i32;
                }
            }
            SKILL_LIFE_LEECH => {
                level += self.wheel.get_stat(WheelStat::LifeLeech) + i32::from(perks.life_leech);
            }
            SKILL_MANA_LEECH => {
                level += self.wheel.get_stat(WheelStat::ManaLeech) + i32::from(perks.mana_leech);
            }
            SKILL_CRIT_DAMAGE => {
                level += 1000
                    + self.wheel.get_stat(WheelStat::CriticalDamage)
                    + self.wheel.major_if("Combat Mastery", WheelMajor::CriticalDmg2)
                    + self.wheel.major_if("Ballistic Mastery", WheelMajor::CriticalDmg)
                    + self.avatar_skill(WheelAvatarSkill::CriticalDamage)
                    + i32::from(perks.crit_damage);
            }
            SKILL_CRIT_CHANCE => {
                level = level.min(100 * crate::config::get_integer("criticalChance") as i32)
                    + 500
                    + i32::from(perks.crit_chance)
                    + self.avatar_skill(WheelAvatarSkill::CriticalChance);
            }
            _ => {}
        }
        level + perks.skills.get(&index).copied().map_or(0, i32::from)
    }

    /// Magic level the player only has for one element
    /// (C++ `getSpecializedMagicLevel`).
    pub fn element_magic_level(&self, element: CombatType) -> i32 {
        let index = element as usize;
        if index >= ELEMENTS {
            return 0;
        }
        let worn: i32 = Self::WORN_SLOTS
            .into_iter()
            .filter_map(|slot| get_item_type(self.get_inventory_item(slot)?.type_id))
            .filter_map(|kind| kind.abilities.as_deref())
            .map(|abilities| abilities.specialized_magic_level[index].max(0))
            .sum();
        let stance = match (self.stance, element) {
            (Stance::DivineDefiance, CombatType::HolyDamage | CombatType::Healing) => {
                (f64::from(self.total_skill(Self::SKILL_DISTANCE)) * 0.075) as i32
            }
            (Stance::ElementalSynthesis, CombatType::IceDamage | CombatType::EarthDamage) => {
                (f64::from(self.total_magic_level()) * 0.10) as i32
            }
            _ => 0,
        };
        worn + stance
            + self.combat.var_special_magic[index]
            + self.wheel.get_specialized_magic(index)
            + self.weapon_perks.special_magic_level[index]
    }

    /// Augments of the worn items for a spell.
    pub fn worn_augments<'a>(&'a self, spell: &'a str) -> impl Iterator<Item = &'static Augment> + 'a {
        Self::WORN_SLOTS
            .into_iter()
            .filter_map(|slot| get_item_type(self.get_inventory_item(slot)?.type_id))
            .flat_map(|kind| &kind.augments)
            .filter(move |augment| augment.spell.eq_ignore_ascii_case(spell))
    }

    /// Skill the held weapon hits with; wands have none.
    pub fn weapon_skill_total(&self) -> i32 {
        match self.get_weapon_type() {
            Self::WEAPON_WAND => 0,
            _ => self.total_skill(self.get_weapon_skill_index()),
        }
    }

    /// Tier chance of a worn item, raised by the amplification of the boots.
    fn amplified(&self, chance: f64) -> f64 {
        const FEET: u8 = 8;
        let boots = self.get_inventory_item(FEET).filter(|item| item.tier > 0);
        chance * (1.0 + boots.map_or(0.0, |item| item.get_amplification_chance()) / 100.0)
    }

    /// Chance to dodge in hundredths of a percent (C++ `getDodgeChance`).
    pub fn get_dodge_chance(&self) -> i32 {
        const ARMOR: u8 = 4;
        let Some(armor) = self.get_inventory_item(ARMOR).filter(|item| item.tier > 0) else {
            return 0;
        };
        (self.amplified(armor.get_dodge_chance()) * 100.0) as i32
            + self.wheel.get_stat(WheelStat::Dodge)
    }

    /// Onslaught chance of the weapon in the left hand, in percent.
    pub fn fatal_chance(&self) -> f64 {
        self.get_inventory_item(Self::SLOT_LEFT)
            .filter(|item| item.tier > 0)
            .map_or(0.0, |item| self.amplified(item.get_fatal_chance()))
    }

    /// Damage added at exactly `range` tiles (C++ `getPerfectShotDamage`).
    pub fn perfect_shot_damage(&self, range: u8) -> i32 {
        let worn: i32 = (Self::FIRST_INVENTORY_SLOT..=10)
            .filter_map(|slot| self.get_inventory_item(slot))
            .filter_map(|item| get_item_type(item.type_id)?.abilities.as_ref())
            .filter(|abilities| {
                abilities.perfect_shot_range != 0 && abilities.perfect_shot_range == range
            })
            .map(|abilities| abilities.perfect_shot_damage)
            .sum();
        let perk = self.weapon_perks.damage_at_range.get(&range).copied();
        worn + perk.map_or(0, i32::from)
    }

    /// Armor of the seven slots that have one, with the vocation multiplier.
    pub fn total_armor(&self) -> i32 {
        const SLOTS: [u8; 7] = [1, 2, 4, 7, 8, 9, 10];
        let armor: i32 = SLOTS
            .into_iter()
            .filter_map(|slot| get_item_type(self.get_inventory_item(slot)?.type_id))
            .map(|item_type| i32::from(item_type.armor))
            .sum();
        let multiplier = crate::io::xml::get_vocation(self.vocation as u16)
            .map_or(1.0, |vocation| vocation.armor_multiplier);
        armor * multiplier as i32
    }

    /// C++ `Player::getDefense`. Attacking within the attack speed lowers it.
    pub fn total_defense(&self, current_tick: u64) -> i32 {
        const BASE_DEFENSE: i32 = 7;
        let mut value = BASE_DEFENSE;
        let mut skill = self.total_skill(0);
        let mut scale = 0.15;

        let (weapon, shield) = self.weapon_and_shield();
        let weapon_type = weapon.and_then(|item| get_item_type(item.type_id));
        let shield_type = shield.and_then(|item| get_item_type(item.type_id));
        let extra = weapon_type.map_or(0, |it| {
            i32::from(it.extra_defense) + i32::from(self.weapon_perks.weapon_shield_mod)
        });
        if let Some(it) = weapon_type {
            value = i32::from(it.defense) + i32::from(self.weapon_perks.defense) + extra;
            skill = self.weapon_skill_total();
            if it.defense > 0 {
                scale = 0.146;
            }
        }
        if let Some(it) = shield_type {
            let factor = if it.flags.spellbook { 1.6 } else { 1.3 };
            value = (f64::from(it.defense) * factor) as i32 + extra;
            if it.defense > 0 {
                value += self.wheel.major_if("Combat Mastery", WheelMajor::Defense);
            }
            skill = self.total_skill(5);
            scale = 0.16;
        }
        if skill == 0 {
            return 1;
        }

        let factor = f64::from(self.defense_factor(current_tick));
        let vocation = crate::io::xml::get_vocation(self.vocation as u16)
            .map_or(1.0, |vocation| vocation.defense_multiplier);
        (((f64::from(skill) / 4.0 + 2.23) * f64::from(value) * factor * scale) * vocation) as i32
    }

    /// Items C++ `getShieldAndWeapon` picks from the two hands.
    fn weapon_and_shield(
        &self,
    ) -> (Option<&crate::items::item::Item>, Option<&crate::items::item::Item>) {
        let mut weapon = None;
        let mut shield = None;
        for slot in [Self::SLOT_RIGHT, Self::SLOT_LEFT] {
            let Some(item) = self.get_inventory_item(slot) else {
                continue;
            };
            let Some(it) = get_item_type(item.type_id) else {
                continue;
            };
            match it.weapon_type {
                0 => {}
                Self::WEAPON_SHIELD => {
                    let better = shield
                        .and_then(|other: &crate::items::item::Item| get_item_type(other.type_id))
                        .is_none_or(|other| it.defense > other.defense);
                    if better {
                        shield = Some(item);
                    }
                }
                _ => weapon = Some(item),
            }
        }
        (weapon, shield)
    }

    /// Skill without bonuses.
    pub fn skill_level(&self, index: usize) -> u32 {
        self.skills.get(index).map_or(0, |skill| u32::from(skill.level))
    }

    /// Attacked `other` during this fight (C++ `hasAttacked`).
    pub fn has_attacked(&self, other: &Player) -> bool {
        !self.has_flag(FLAG_NOT_GAIN_IN_FIGHT) && self.combat.attacked.contains(&other.id)
    }

    pub fn add_attacked(&mut self, other_id: u32) {
        if !self.has_flag(FLAG_NOT_GAIN_IN_FIGHT) && other_id != self.id {
            self.combat.attacked.insert(other_id);
        }
    }

    fn orange_skull_seconds() -> i64 {
        crate::config::get_integer("orangeSkullDuration") * 24 * 60 * 60
    }

    /// Murdered `other` recently and was not killed for it yet.
    pub fn has_killed(&self, other_id: u32) -> bool {
        let oldest = now_ms() / 1000 - Self::orange_skull_seconds();
        self.combat
            .kills
            .iter()
            .any(|kill| kill.target == other_id && kill.unavenged && kill.time > oldest)
    }

    pub fn has_unavenged_kill(&self) -> bool {
        let oldest = now_ms() / 1000 - Self::orange_skull_seconds();
        self.combat.kills.iter().any(|kill| kill.unavenged && kill.time > oldest)
    }

    /// Unjustified kills of the last 4 hours, 7 days and 30 days.
    pub fn kill_counts(&self) -> (i64, i64, i64) {
        (
            self.kills_within(4 * 3600),
            self.kills_within(7 * 86_400),
            self.kills_within(30 * 86_400),
        )
    }

    /// Unjustified kills of the last seconds.
    pub fn kills_within(&self, seconds: i64) -> i64 {
        let now = now_ms() / 1000;
        self.combat.kills.iter().filter(|kill| now - kill.time <= seconds).count() as i64
    }

    /// Factor of Sanctuary while it lasts.
    pub fn sanctuary_factor(&self) -> f32 {
        if self.combat.sanctuary_until_ms >= now_ms() {
            self.combat.sanctuary
        } else {
            1.0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skill_stops_training_after_thirty_hits_without_blood() {
        let mut state = CombatState::default();
        state.on_hit(Block::None);
        for _ in 0..30 {
            state.on_hit(Block::Armor);
            assert!(state.trains_skill);
        }
        state.on_hit(Block::Defense);
        assert!(!state.trains_skill);
        state.on_hit(Block::Immunity);
        assert!(!state.trains_skill);
        state.on_hit(Block::None);
        assert!(state.trains_skill);
    }

    #[test]
    fn everyone_has_the_base_critical() {
        let player = Player::new(1, 1);
        assert_eq!(player.total_skill(SKILL_CRIT_CHANCE), 500);
        assert_eq!(player.total_skill(SKILL_CRIT_DAMAGE), 1000);
    }

    #[test]
    fn kills_count_by_age() {
        let mut player = Player::new(1, 1);
        let now = now_ms() / 1000;
        for age in [0, 5 * 3600, 8 * 86_400, 40 * 86_400] {
            player.combat.kills.push(UnjustifiedKill { target: 9, time: now - age, unavenged: true });
        }
        assert_eq!(player.kill_counts(), (1, 2, 3));
        assert!(player.has_killed(9));
        assert!(!player.has_killed(8));
    }
}
