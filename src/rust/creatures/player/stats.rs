//! What the equipment, the wheel, the weapon perks and loyalty add to the
//! numbers of a player, as the client shows them.
//!
//! C++: the getters of `Player` (`creatures/players/player.cpp`),
//! `PlayerWheel::calculateMitigation` and `calculateAbsorbValues`
//! (`protocolgame.cpp`).

use crate::creatures::player::wheel::{AmmoType, WheelMajor, WheelStat};
use crate::creatures::player::Player;
use crate::enums::combat::{CombatType, FightMode};
use crate::enums::item::ItemAttribute;
use crate::items::abilities::{Abilities, COMBAT_COUNT};
use crate::items::item::Item;
use crate::items::item_script::required_level;
use crate::items::item_type::{get_item_type, ItemType};

const WEAPON_MISSILE: u8 = 8;
const AMMO_BOLT: u8 = 1;
const AMMO_ARROW: u8 = 2;

/// Damage of a weapon as shown in the skill window.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ShownAttack {
    pub total: u16,
    pub element: Option<CombatType>,
    /// Share of the damage dealt as `converted_to`.
    pub converted: f64,
    pub converted_to: Option<CombatType>,
    /// What the details of the hit show; a wand has none.
    pub detail: Option<AttackDetail>,
}

/// Parts of a hit without a wand (C++ `sendCyclopediaCharacterOffenceStats`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct AttackDetail {
    /// Attack of the weapon, its element and the bow included.
    pub equipment: u16,
    /// Id the client knows the skill by.
    pub skill_id: u8,
    /// Added by the skill.
    pub from_skill: u16,
    /// Added by the fight mode; wraps below zero as in C++.
    pub from_mode: u16,
    /// Weapon type and ammunition of a hit from a distance.
    pub distance: bool,
    pub ammunition: u8,
}

fn item_value(item: &Item, attribute: ItemAttribute, default: i16) -> i32 {
    item.get_attribute_int(attribute).map_or(i32::from(default), |value| value as i32)
}

pub(crate) fn attack_of(item: &Item, item_type: &ItemType) -> i32 {
    item_value(item, ItemAttribute::Attack, item_type.attack)
}

fn defense_of(item: &Item, item_type: &ItemType) -> i32 {
    item_value(item, ItemAttribute::Defense, item_type.defense)
}

fn extra_defense_of(item: &Item, item_type: &ItemType) -> i32 {
    item_value(item, ItemAttribute::ExtraDefense, item_type.extra_defense)
}

/// Raises a level with the tries loyalty adds, a percentage of all those made.
fn loyalty_level(
    level: u32,
    tries: u64,
    total: u128,
    bonus: u16,
    required: impl Fn(u32) -> u64,
) -> u32 {
    let mut level = level;
    let mut needed = required(level + 1);
    if bonus == 0 || required(level) >= needed {
        return level;
    }
    let mut tries = u128::from(tries);
    let mut extra = (total + tries) * u128::from(bonus) / 100;
    while tries + extra >= u128::from(needed) {
        extra = extra.saturating_sub(u128::from(needed).saturating_sub(tries));
        level += 1;
        tries = 0;
        let next = required(level + 1);
        if needed >= next {
            break;
        }
        needed = next;
    }
    level
}

/// Part of the weapon's attack a skill turns into damage.
fn skill_factor(skill: i32) -> f64 {
    (f64::from(skill) + 4.0) / 28.0
}

/// Where the item of a hit is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WeaponPlace {
    pub slot: u8,
    /// Position inside the quiver.
    pub inside: Option<usize>,
}

impl Player {
    fn weapon_in(&self, slot: u8, with_ammunition: bool) -> Option<WeaponPlace> {
        let item = self.get_inventory_item(slot)?;
        let item_type = get_item_type(item.type_id)?;
        match item_type.weapon_type {
            0 | Self::WEAPON_SHIELD | Self::WEAPON_AMMO => None,
            Self::WEAPON_DISTANCE | WEAPON_MISSILE
                if with_ammunition && item_type.ammo_type != 0 =>
            {
                let quiver = self.get_inventory_item(Self::SLOT_RIGHT)?.container.as_ref()?;
                let inside = quiver.items.iter().position(|ammunition| {
                    get_item_type(ammunition.type_id).is_some_and(|it| {
                        it.ammo_type == item_type.ammo_type && self.level >= required_level(it)
                    })
                })?;
                Some(WeaponPlace { slot: Self::SLOT_RIGHT, inside: Some(inside) })
            }
            _ => Some(WeaponPlace { slot, inside: None }),
        }
    }

    pub fn item_in(&self, place: WeaponPlace) -> Option<&Item> {
        let item = self.get_inventory_item(place.slot)?;
        match place.inside {
            Some(index) => item.container.as_ref()?.items.get(index),
            None => Some(item),
        }
    }

    /// Weapon in the hands. C++ `getWeapon(true)`.
    pub fn held_weapon(&self) -> Option<&Item> {
        let place = self
            .weapon_in(Self::SLOT_LEFT, false)
            .or_else(|| self.weapon_in(Self::SLOT_RIGHT, false))?;
        self.item_in(place)
    }

    /// Item the next hit is made with: the ammunition of a bow, else the
    /// weapon in the hands. C++ `getWeapon()`.
    pub fn hitting_weapon(&self) -> Option<&Item> {
        self.item_in(self.hitting_place()?)
    }

    pub fn hitting_place(&self) -> Option<WeaponPlace> {
        self.weapon_in(Self::SLOT_LEFT, true).or_else(|| self.weapon_in(Self::SLOT_RIGHT, true))
    }

    /// Ammunition Ballistic Mastery looks at.
    pub fn wheel_ammunition(&self) -> AmmoType {
        let ammo = self
            .hitting_weapon()
            .and_then(|item| get_item_type(item.type_id))
            .map_or(0, |item_type| item_type.ammo_type);
        match ammo {
            AMMO_BOLT => AmmoType::Bolt,
            AMMO_ARROW => AmmoType::Arrow,
            _ => AmmoType::None,
        }
    }

    // ── Loyalty ─────────────────────────────────────────────────────────

    /// Skill level with the loyalty bonus. C++ `Player::getLoyaltySkill`.
    pub fn loyalty_skill(&self, index: usize) -> u16 {
        let Some(skill) = self.skills.get(index) else {
            return 0;
        };
        let Some(vocation) = crate::io::xml::get_vocation(self.vocation as u16) else {
            return skill.level;
        };
        if index > 6 {
            return skill.level;
        }
        let id = index as u8;
        let level = loyalty_level(
            u32::from(skill.level),
            skill.tries,
            vocation.get_total_skill_tries(id, skill.level),
            self.progress.loyalty_bonus,
            |level| vocation.get_req_skill_tries(id, level.min(u32::from(u16::MAX)) as u16),
        );
        level.min(u32::from(u16::MAX)) as u16
    }

    /// Magic level with the loyalty bonus. C++ `Player::getLoyaltyMagicLevel`.
    pub fn loyalty_magic_level(&self) -> u32 {
        let Some(vocation) = crate::io::xml::get_vocation(self.vocation as u16) else {
            return self.magic_level;
        };
        loyalty_level(
            self.magic_level,
            self.magic_level_tries,
            vocation.get_total_mana(self.magic_level),
            self.progress.loyalty_bonus,
            |level| vocation.get_req_mana(level),
        )
    }

    // ── Totals ──────────────────────────────────────────────────────────

    /// Equipment and conditions on a base stat (C++ `varStats`).
    pub(super) fn stat_bonus(&self, stat: usize) -> i32 {
        self.get_var_stat(stat) + self.total_abilities.stats.get(stat).copied().unwrap_or(0)
    }

    /// C++ `Player::getMagicLevel`.
    pub fn total_magic_level(&self) -> u32 {
        let own = self.loyalty_magic_level() as i32 + self.stat_bonus(Self::STAT_MAGIC_LEVEL);
        let total = own.max(0)
            + self.wheel.get_stat(WheelStat::Magic)
            + self.wheel.major_if("Positional Tactics", WheelMajor::Magic)
            + i32::from(self.weapon_perks.magic_level);
        total.max(0) as u32
    }

    /// Everything the player could carry, in hundredths of an ounce.
    /// C++ `Player::getCapacity`.
    pub fn total_capacity(&self) -> u32 {
        let bonus = self.get_effective_capacity().saturating_sub(self.capacity);
        self.max_capacity.saturating_add(bonus)
    }

    /// C++ `Player::calculateFlatDamageHealing`.
    pub fn flat_damage_healing(&self) -> u16 {
        let level = f64::from(self.level);
        let value = match self.level {
            0..500 => level * 0.2,
            500..=1100 => 100.0 + (level - 500.0) * 0.1667,
            1101..=1800 => 200.0 + (level - 1101.0) * 0.1429,
            1801..=2600 => 300.0 + (level - 1800.0) * 0.125,
            _ => 400.0 + (level - 2600.0) * 0.111,
        };
        value as u16
    }

    /// C++ `Player::attackTotal`.
    fn attack_total(&self, equipment: i32, skill: i32) -> u16 {
        let factor = match self.fight_mode {
            FightMode::Attack => f64::from(1.2f32 * equipment as f32),
            FightMode::Balanced => f64::from(equipment),
            FightMode::Defense => f64::from(0.6f32 * equipment as f32),
        };
        (f64::from(self.flat_damage_healing()) + factor.floor() * skill_factor(skill)) as u16
    }

    fn attack_detail(&self, equipment: i32, skill: i32, skill_id: u8) -> AttackDetail {
        let hit = f64::from(equipment) * skill_factor(skill);
        let raw = (f64::from(self.flat_damage_healing()) + hit) as u16;
        AttackDetail {
            equipment: equipment as u16,
            skill_id,
            from_skill: (hit - f64::from(equipment)) as i64 as u16,
            from_mode: self.attack_total(equipment, skill).wrapping_sub(raw),
            ..Default::default()
        }
    }

    /// Attack values of the skill window (C++ `AddPlayerSkills`).
    pub fn shown_attack(&self) -> ShownAttack {
        const FIST_ATTACK: i32 = 7;
        const FIST_ID: u8 = 11;
        const DISTANCE_ID: u8 = 7;
        let physical = Some(CombatType::PhysicalDamage);
        let Some((item, item_type)) =
            self.hitting_weapon().and_then(|item| Some((item, get_item_type(item.type_id)?)))
        else {
            return ShownAttack {
                total: self.attack_total(FIST_ATTACK, self.total_skill(0)),
                element: physical,
                detail: Some(self.attack_detail(FIST_ATTACK, self.total_skill(0), FIST_ID)),
                ..Default::default()
            };
        };
        if item_type.weapon_type == Self::WEAPON_WAND {
            return ShownAttack {
                total: u16::from(item_type.max_hit_chance),
                element: CombatType::from_u8(item_type.combat_type),
                ..Default::default()
            };
        }

        let bond = item_type
            .abilities
            .as_ref()
            .map(|abilities| (abilities.element_type, i32::from(abilities.element_damage).max(0)))
            .filter(|(element, _)| *element != CombatType::None);
        let own = attack_of(item, item_type).max(0);
        let mut attack = own + bond.map_or(0, |(_, damage)| damage);
        let (skill, skill_id) = match item_type.weapon_type {
            1 => (self.total_skill(2), 8),
            2 => (self.total_skill(1), 9),
            3 => (self.total_skill(3), 10),
            Self::WEAPON_AMMO => {
                attack += self
                    .held_weapon()
                    .and_then(|bow| Some(attack_of(bow, get_item_type(bow.type_id)?)))
                    .unwrap_or(0);
                (self.total_skill(4), DISTANCE_ID)
            }
            Self::WEAPON_DISTANCE | WEAPON_MISSILE => (self.total_skill(4), DISTANCE_ID),
            Self::WEAPON_FIST => (self.total_skill(0), FIST_ID),
            _ => (0, FIST_ID),
        };
        let mut detail = self.attack_detail(attack, skill, skill_id);
        if skill_id == DISTANCE_ID {
            detail.distance = true;
            detail.ammunition = item_type.ammo_type;
        } else {
            // C++ `getAttackSkill` leaves the element out.
            detail.from_skill = self.attack_detail(own, skill, skill_id).from_skill;
        }
        let (converted, converted_to) = match bond {
            Some((element, damage)) if own > 0 => {
                (f64::from(damage) / f64::from(attack), Some(element))
            }
            Some((element, _)) => (0.0, Some(element)),
            None => imbuement_damage(item).map_or((0.0, None), |(element, percent)| {
                (f64::from(percent) / 100.0, Some(element))
            }),
        };
        ShownAttack {
            total: self.attack_total(attack, skill),
            element: physical,
            converted,
            converted_to,
            detail: Some(detail),
        }
    }

    /// Chance to hit at each distance from 1 on, in percent.
    /// C++ `Player::getDamageAccuracy`.
    pub fn damage_accuracy(&self, ammunition: u8) -> Vec<f64> {
        let skill = self.total_skill(Self::SKILL_DISTANCE) as f32;
        let shot = [
            1.20 * (skill + 1.0),
            3.20 * skill,
            2.00 * skill,
            1.55 * skill,
            1.20 * (skill + 1.0),
            skill,
        ];
        let throw = [
            skill + 1.0,
            2.40 * (skill + 8.0),
            1.55 * (skill + 6.0),
            1.25 * (skill + 3.0),
            skill + 1.0,
            0.80 * (skill + 3.0),
            0.70 * (skill + 2.0),
        ];
        match ammunition {
            AMMO_BOLT | AMMO_ARROW => shot.map(|chance| f64::from(chance).min(90.0)).to_vec(),
            _ => throw.map(|chance| f64::from(chance).min(75.0)).to_vec(),
        }
    }

    /// Weapon in the hands, and defense of the best shield with whether it is a
    /// spellbook. C++ `Player::getShieldAndWeapon`.
    fn hands(&self) -> (Option<(&Item, &'static ItemType)>, Option<(i32, bool)>) {
        let mut weapon = None;
        let mut shield: Option<(i32, bool)> = None;
        for slot in [Self::SLOT_RIGHT, Self::SLOT_LEFT] {
            let Some((item, item_type)) = self
                .get_inventory_item(slot)
                .and_then(|item| Some((item, get_item_type(item.type_id)?)))
            else {
                continue;
            };
            let defense = defense_of(item, item_type);
            match item_type.weapon_type {
                0 => {}
                Self::WEAPON_SHIELD => {
                    if shield.is_none_or(|(best, _)| defense > best) {
                        shield = Some((defense, item_type.flags.spellbook));
                    }
                }
                _ => weapon = Some((item, item_type)),
            }
        }
        (weapon, shield)
    }

    /// Defense of what is in the hands. C++ `Player::getDefenseEquipment`.
    pub fn defense_equipment(&self) -> u16 {
        const NOTHING: i32 = 6;
        let (weapon, shield) = self.hands();
        let own = i32::from(self.weapon_perks.defense);
        let extra = weapon.map_or(0, |(item, item_type)| {
            extra_defense_of(item, item_type) + i32::from(self.weapon_perks.weapon_shield_mod)
        });
        let mut value =
            weapon.map_or(NOTHING, |(item, item_type)| defense_of(item, item_type) + own + extra);
        if let Some((defense, spellbook)) = shield {
            value = defense * if spellbook { 160 } else { 130 } / 100;
            if weapon.is_some() {
                value += own + extra;
            }
            if defense > 0 {
                value += self.wheel.major_if("Combat Mastery", WheelMajor::Defense);
            }
        }
        value as u16
    }

    /// C++ `Player::getDefense(true)`: the fight mode counts even at rest.
    pub fn shown_defense(&self) -> u16 {
        const BASE_DEFENSE: i32 = 7;
        let (weapon, shield) = self.hands();
        let perks = &self.weapon_perks;
        let mut skill = self.total_skill(0);
        let mut value = BASE_DEFENSE;
        let mut scale = 0.15;
        let mut extra = 0;
        if let Some((item, item_type)) = weapon {
            let defense = defense_of(item, item_type);
            extra = extra_defense_of(item, item_type) + i32::from(perks.weapon_shield_mod);
            value = defense + i32::from(perks.defense) + extra;
            skill = match item_type.weapon_type {
                1 => self.total_skill(2),
                2 => self.total_skill(1),
                3 => self.total_skill(3),
                Self::WEAPON_DISTANCE | WEAPON_MISSILE => self.total_skill(4),
                Self::WEAPON_FIST => self.total_skill(0),
                _ => 0,
            };
            if defense > 0 {
                scale = 0.146;
            }
        }
        if let Some((defense, spellbook)) = shield {
            value = defense * if spellbook { 160 } else { 130 } / 100 + extra;
            if defense > 0 {
                value += self.wheel.major_if("Combat Mastery", WheelMajor::Defense);
            }
            skill = self.total_skill(5);
            scale = 0.16;
        }
        if skill == 0 {
            return if self.fight_mode == FightMode::Defense { 2 } else { 1 };
        }

        let mode = match self.fight_mode {
            FightMode::Attack => 0.5,
            FightMode::Balanced => 0.75,
            FightMode::Defense => 1.0,
        };
        let vocation = crate::io::xml::get_vocation(self.vocation as u16)
            .map_or(1.0, |vocation| vocation.defense_multiplier);
        ((f64::from(skill) / 4.0 + 2.23) * f64::from(value) * mode * scale * vocation) as u16
    }

    /// C++ `Player::getMantraTotal`.
    pub fn mantra_total(&self) -> u16 {
        const SLOTS: [u8; 6] = [1, 2, 4, 7, 8, 9];
        SLOTS
            .into_iter()
            .filter_map(|slot| get_item_type(self.get_inventory_item(slot)?.type_id))
            .map(|item_type| item_type.mantra.max(0))
            .sum::<i32>() as u16
    }

    /// Share of the damage let through by the mitigation, in percent.
    /// C++ `PlayerWheel::calculateMitigation`.
    pub fn get_mitigation(&self) -> f64 {
        let (factor, primary, secondary) =
            crate::io::xml::get_vocation(self.vocation as u16).map_or((1.0, 1.0, 1.0), |vocation| {
                (
                    vocation.mitigation_factor,
                    vocation.mitigation_primary_shield,
                    vocation.mitigation_secondary_shield,
                )
            });
        let perks = &self.weapon_perks;
        let mut value = 0;
        let mut shield_factor = 1.0;
        let mut distance_factor = 1.0;

        if let Some((item, item_type)) = self
            .get_inventory_item(Self::SLOT_RIGHT)
            .and_then(|item| Some((item, get_item_type(item.type_id)?)))
        {
            if item_type.flags.spellbook || item.is_quiver() {
                distance_factor = secondary;
            } else {
                shield_factor = primary;
            }
            value = defense_of(item, item_type);
            if value > 0 {
                value += self.wheel.major_if("Combat Mastery", WheelMajor::Defense);
            }
        }
        if let Some((item, item_type)) = self
            .get_inventory_item(Self::SLOT_LEFT)
            .and_then(|item| Some((item, get_item_type(item.type_id)?)))
        {
            let extra = extra_defense_of(item, item_type) + i32::from(perks.weapon_shield_mod);
            if matches!(item_type.ammo_type, AMMO_BOLT | AMMO_ARROW) {
                distance_factor = secondary;
            } else if item_type.is_two_handed() {
                value = defense_of(item, item_type) + i32::from(perks.defense) + extra;
                shield_factor = secondary;
            } else {
                value += defense_of(item, item_type) + extra;
                shield_factor = primary;
            }
        }

        let skill = f64::from(self.total_skill(5));
        let base = (skill * factor + shield_factor * f64::from(value)) / 100.0 * distance_factor;
        let mitigation = (base * 100.0).ceil() / 100.0;
        mitigation + mitigation * self.wheel.get_mitigation_multiplier() / 100.0
    }

    /// Damage taken by element, in hundredths of a percent (10000 is all of it).
    /// C++ `calculateAbsorbValues`.
    pub fn damage_taken(&self) -> [i16; COMBAT_COUNT] {
        let multiply = crate::config::get_boolean("multiplyElementalProtection");
        let mut left = [10_000u16; COMBAT_COUNT];
        let mut added = [0i32; COMBAT_COUNT];
        let mut protect = |element: usize, percent: i32| {
            if multiply {
                left[element] = (f64::from(left[element]) * f64::from(100 - percent) / 100.0) as u16;
            } else {
                added[element] += percent;
            }
        };
        for slot in Self::FIRST_INVENTORY_SLOT..=10 {
            let Some(item) = self.get_inventory_item(slot) else {
                continue;
            };
            let Some(abilities) =
                get_item_type(item.type_id).and_then(|item_type| item_type.abilities.as_ref())
            else {
                continue;
            };
            for (element, percent) in abilities.absorb_percent.iter().enumerate() {
                protect(element, i32::from(*percent));
            }
            for (_, imbuement) in item.active_imbuements() {
                let mut own = crate::items::abilities::Abilities::default();
                crate::game::imbuement_system::apply_imbuement_to_abilities(imbuement, &mut own);
                for (element, percent) in own.absorb_percent.iter().enumerate() {
                    protect(element, i32::from(*percent));
                }
            }
        }

        let lowest = crate::config::get_integer("minElementalResistance").min(0) as i32;
        let vocation = crate::io::xml::get_vocation(self.vocation as u16);
        let wheel = crate::config::get_boolean("wheelSystemEnabled");
        std::array::from_fn(|element| {
            let mut taken = if multiply {
                i32::from(left[element])
            } else {
                10_000 - 100 * added[element].clamp(lowest, 100)
            };
            taken -= vocation.map_or(0, |vocation| i32::from(vocation.absorb_percent[element])) * 100;
            if wheel && element != CombatType::NeutralDamage as usize {
                taken -= self.wheel.get_resistance(element);
            }
            taken.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16
        })
    }

    /// Elements the player takes more or less of, as fractions kept away.
    pub fn absorbs(&self) -> Vec<(CombatType, f64)> {
        CombatType::ALL
            .into_iter()
            .zip(self.damage_taken())
            .filter(|(element, taken)| *taken != 10_000 && *element != CombatType::NeutralDamage)
            .map(|(element, taken)| (element, f64::from(10_000 - i32::from(taken)) / 10_000.0))
            .collect()
    }

    /// An ability of the worn items, added up.
    pub fn worn_sum(&self, value: impl Fn(&Abilities) -> i32) -> i32 {
        Self::WORN_SLOTS
            .into_iter()
            .filter_map(|slot| get_item_type(self.get_inventory_item(slot)?.type_id))
            .filter_map(|kind| kind.abilities.as_deref())
            .map(value)
            .sum()
    }

    /// Flat damage given back to physical hits.
    pub fn physical_reflection(&self) -> u16 {
        self.total_abilities.reflect_flat[CombatType::PhysicalDamage as usize]
            .clamp(0, i32::from(u16::MAX)) as u16
    }
}

/// Element and percentage of the first damage imbuement of a weapon.
pub(crate) fn imbuement_damage(item: &Item) -> Option<(CombatType, i32)> {
    use crate::game::imbuement_system::ImbuementEffect;
    item.active_imbuements().find_map(|(_, imbuement)| match imbuement.effect {
        ImbuementEffect::ElementalDamage { combat_type, amount } => Some((combat_type, amount)),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loyalty_carries_over_levels() {
        // Every level needs 100 tries: 500 made, 30 on the way to the next.
        let required = |level: u32| u64::from(level) * 100;
        assert_eq!(loyalty_level(10, 30, 500, 0, required), 10);
        // 50% of 5030 is 2515: 1070 to level 11, 1200 to 12, 245 short of 13.
        assert_eq!(loyalty_level(10, 30, 5000, 50, required), 12);
    }

    #[test]
    fn loyalty_stops_at_the_last_level() {
        assert_eq!(loyalty_level(10, 0, 1_000_000, 50, |_| 100), 10);
        assert_eq!(loyalty_level(10, 0, 1_000_000, 50, |level| u64::from(level.min(12)) * 10), 12);
    }

    #[test]
    fn flat_damage_grows_slower_by_bracket() {
        let mut player = Player::new(1, 1);
        for (level, flat) in [(8, 1), (499, 99), (500, 100), (1100, 200), (1800, 299), (2600, 400)] {
            player.level = level;
            assert_eq!(player.flat_damage_healing(), flat, "level {level}");
        }
    }

    #[test]
    fn fists_show_the_physical_damage_of_the_fight_mode() {
        let mut player = Player::new(1, 1);
        player.level = 100;
        player.skills[0].level = 24;
        player.fight_mode = FightMode::Attack;
        // 20 of the level plus floor(7 * 1.2) with skill 24.
        assert_eq!(player.shown_attack().total, 28);
        player.fight_mode = FightMode::Defense;
        assert_eq!(player.shown_attack().total, 24);
        assert_eq!(player.shown_attack().converted_to, None);
    }

    #[test]
    fn magic_level_adds_the_equipment_and_the_perks() {
        let mut player = Player::new(1, 1);
        player.magic_level = 10;
        player.total_abilities.stats[Player::STAT_MAGIC_LEVEL] = 3;
        player.weapon_perks.magic_level = 2;
        assert_eq!(player.total_magic_level(), 15);
        player.var_stats[Player::STAT_MAGIC_LEVEL] = -50;
        assert_eq!(player.total_magic_level(), 2);
    }
}
