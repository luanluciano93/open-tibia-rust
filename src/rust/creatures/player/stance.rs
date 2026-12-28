//! Stances and monk virtues (protocol 15.25).
//!
//! 15.25 replaced the fight modes with stances: every promoted vocation line
//! picks one, and a sorcerer also has an elemental slot on top of it.
//! Maps to C++ `Player::setStance` / `setElementalStance` / `setVirtue`.

use crate::creatures::player::Player;
use crate::enums::combat::CombatType;
use crate::enums::creature::VocationType;

/// Base vocation ids (C++ `Vocation::getBaseId`).
pub const VOCATION_SORCERER: u8 = 1;
pub const VOCATION_DRUID: u8 = 2;
pub const VOCATION_PALADIN: u8 = 3;
pub const VOCATION_KNIGHT: u8 = 4;
pub const VOCATION_MONK: u8 = 5;

/// C++ `Stance_t`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum Stance {
    #[default]
    None = 0,
    Protector = 1,
    BloodRage = 2,
    DivineDefiance = 3,
    Sharpshooter = 4,
    ExposeWeakness = 5,
    SapStrength = 6,
    MasterOfFlames = 7,
    MasterOfThunder = 8,
    MasterOfDecay = 9,
    SharedConservation = 10,
    ElementalSynthesis = 11,
}

impl Stance {
    pub fn from_u8(value: u8) -> Option<Self> {
        Some(match value {
            0 => Self::None,
            1 => Self::Protector,
            2 => Self::BloodRage,
            3 => Self::DivineDefiance,
            4 => Self::Sharpshooter,
            5 => Self::ExposeWeakness,
            6 => Self::SapStrength,
            7 => Self::MasterOfFlames,
            8 => Self::MasterOfThunder,
            9 => Self::MasterOfDecay,
            10 => Self::SharedConservation,
            11 => Self::ElementalSynthesis,
            _ => return None,
        })
    }

    /// Spell the client highlights for this stance (C++ `getStanceSpellId`).
    pub fn spell_id(self) -> Option<u16> {
        Some(match self {
            Self::None => return None,
            Self::Protector => 132,
            Self::BloodRage => 133,
            Self::Sharpshooter => 313,
            Self::DivineDefiance => 314,
            Self::MasterOfFlames => 304,
            Self::MasterOfThunder => 305,
            Self::MasterOfDecay => 306,
            Self::SharedConservation => 309,
            Self::SapStrength => 311,
            Self::ExposeWeakness => 312,
            Self::ElementalSynthesis => 319,
        })
    }

    /// Element of the sorcerer's "Master of ..." stances.
    pub fn element(self) -> Option<CombatType> {
        match self {
            Self::MasterOfFlames => Some(CombatType::FireDamage),
            Self::MasterOfThunder => Some(CombatType::EnergyDamage),
            Self::MasterOfDecay => Some(CombatType::DeathDamage),
            _ => None,
        }
    }

    pub fn is_elemental(self) -> bool {
        self.element().is_some()
    }

    /// C++ `isStanceCompatibleWithVocation`.
    fn base_vocation(self) -> u8 {
        match self {
            Self::None => 0,
            Self::Protector | Self::BloodRage => VOCATION_KNIGHT,
            Self::DivineDefiance | Self::Sharpshooter => VOCATION_PALADIN,
            Self::SharedConservation | Self::ElementalSynthesis => VOCATION_DRUID,
            _ => VOCATION_SORCERER,
        }
    }
}

impl Player {
    /// C++ `getVocation()->getBaseId()`: 0 for no vocation.
    pub fn base_vocation(&self) -> u8 {
        match self.vocation {
            VocationType::None => 0,
            VocationType::Sorcerer | VocationType::MasterSorcerer => VOCATION_SORCERER,
            VocationType::Druid | VocationType::ElderDruid => VOCATION_DRUID,
            VocationType::Paladin | VocationType::RoyalPaladin => VOCATION_PALADIN,
            VocationType::Knight | VocationType::EliteKnight => VOCATION_KNIGHT,
            VocationType::Monk | VocationType::ExaltedMonk => VOCATION_MONK,
        }
    }

    /// C++ `hasRealShield`: a shield in either hand, spellbooks not included.
    pub fn has_real_shield(&self) -> bool {
        [Self::SLOT_LEFT, Self::SLOT_RIGHT].into_iter().any(|slot| {
            self.get_inventory_item(slot)
                .and_then(|item| crate::items::item_type::get_item_type(item.type_id))
                .is_some_and(|it| it.is_real_shield())
        })
    }

    pub fn wields_two_handed(&self) -> bool {
        self.get_inventory_item(Self::SLOT_LEFT)
            .and_then(|item| crate::items::item_type::get_item_type(item.type_id))
            .is_some_and(|it| it.is_weapon() && it.is_two_handed())
    }

    /// Select the main stance; selecting the active one turns it off.
    /// Returns whether anything changed.
    pub fn set_stance(&mut self, stance: Stance) -> bool {
        if stance.is_elemental() {
            return false;
        }
        if stance == self.stance {
            self.stance = Stance::None;
            return stance != Stance::None;
        }
        if stance != Stance::None && stance.base_vocation() != self.base_vocation() {
            return false;
        }
        self.stance = stance;
        true
    }

    /// Select the sorcerer's elemental stance, with the same toggle rule.
    pub fn set_elemental_stance(&mut self, stance: Stance) -> bool {
        if stance != Stance::None
            && (!stance.is_elemental() || self.base_vocation() != VOCATION_SORCERER)
        {
            return false;
        }
        // Any change drops a conversion that was waiting for the next spell.
        self.pending_element_conversion = None;
        if stance == self.elemental_stance {
            self.elemental_stance = Stance::None;
            return stance != Stance::None;
        }
        self.elemental_stance = stance;
        true
    }

    /// Monk virtue: 1 harmony, 2 justice, 3 sustain, anything else none.
    pub fn set_virtue(&mut self, virtue: u8) {
        self.virtue = if virtue <= 3 { virtue } else { 0 };
    }

    /// Complete set of highlighted spell ids: main stance, elemental, virtue.
    pub fn active_stance_spell_ids(&self) -> Vec<u16> {
        let virtue = match self.virtue {
            1 => Some(274),
            2 => Some(275),
            3 => Some(276),
            _ => None,
        };
        [self.stance.spell_id(), self.elemental_stance.spell_id(), virtue]
            .into_iter()
            .flatten()
            .collect()
    }

    /// Magic level bonus the stance gives to one damage type
    /// (tail of C++ `getSpecializedMagicLevel`).
    pub fn stance_magic_level_bonus(&self, combat_type: CombatType) -> i32 {
        match (self.stance, combat_type) {
            (Stance::DivineDefiance, CombatType::HolyDamage | CombatType::Healing) => {
                let distance = self.skills.get(4).map(|s| i32::from(s.level)).unwrap_or(0)
                    + self.get_equipment_skill_bonus(4);
                (f64::from(distance) * 0.075) as i32
            }
            (Stance::ElementalSynthesis, CombatType::IceDamage | CombatType::EarthDamage) => {
                (f64::from(self.magic_level) * 0.10) as i32
            }
            _ => 0,
        }
    }

    /// Elemental stance on an aggressive player spell (C++ `applyElementalStance`):
    /// turns this spell into the pending element, boosts fire under Master of
    /// Flames and arms the conversion of the next spell.
    ///
    /// The critical bonuses of Thunder and Decay wait for spell criticals.
    pub fn apply_elemental_stance(&mut self, combat_type: CombatType) -> (CombatType, f64) {
        let Some(element) = self.elemental_stance.element() else {
            return (combat_type, 1.0);
        };
        if matches!(
            combat_type,
            CombatType::Healing | CombatType::ManaDrain | CombatType::None
        ) {
            return (combat_type, 1.0);
        }

        let mut combat_type = combat_type;
        let mut converted = false;
        if let Some(pending) = self.pending_element_conversion {
            if pending != combat_type {
                combat_type = pending;
                self.pending_element_conversion = None;
                converted = true;
            }
        }

        let mut multiplier = 1.0;
        if self.elemental_stance == Stance::MasterOfFlames && combat_type == element {
            // "Lord of Destruction" reuses the old Drain Body perk stage.
            let stage = self.wheel.get_revelation_perk(
                crate::creatures::player::wheel::WheelRevelationPerk::DrainBody as usize,
            );
            multiplier = 1.04 + [0.0, 0.02, 0.03, 0.04][usize::from(stage.min(3))];
        }

        if !converted && combat_type == element {
            self.pending_element_conversion = Some(element);
        }
        (combat_type, multiplier)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn player(vocation: VocationType) -> Player {
        let mut player = Player::new(1, 1);
        player.vocation = vocation;
        player
    }

    #[test]
    fn stance_requires_the_right_vocation_and_toggles() {
        let mut knight = player(VocationType::EliteKnight);
        assert!(!knight.set_stance(Stance::None), "nothing to turn off");
        assert!(!knight.set_stance(Stance::Sharpshooter));
        assert!(knight.set_stance(Stance::Protector));
        assert_eq!(knight.active_stance_spell_ids(), vec![132]);
        assert!(knight.set_stance(Stance::BloodRage), "swaps directly");
        assert_eq!(knight.active_stance_spell_ids(), vec![133]);
        assert!(knight.set_stance(Stance::BloodRage), "same stance turns off");
        assert!(knight.active_stance_spell_ids().is_empty());
    }

    #[test]
    fn sorcerer_has_two_slots() {
        let mut sorcerer = player(VocationType::MasterSorcerer);
        assert!(!sorcerer.set_stance(Stance::MasterOfFlames), "wrong slot");
        assert!(sorcerer.set_stance(Stance::SapStrength));
        assert!(!sorcerer.set_elemental_stance(Stance::ExposeWeakness), "wrong slot");
        assert!(sorcerer.set_elemental_stance(Stance::MasterOfDecay));
        assert_eq!(sorcerer.active_stance_spell_ids(), vec![311, 306]);
        assert!(!player(VocationType::ElderDruid).set_elemental_stance(Stance::MasterOfDecay));
    }

    #[test]
    fn virtue_joins_the_highlighted_set() {
        let mut monk = player(VocationType::ExaltedMonk);
        monk.set_virtue(3);
        assert_eq!(monk.active_stance_spell_ids(), vec![276]);
        monk.set_virtue(9);
        assert!(monk.active_stance_spell_ids().is_empty());
    }

    #[test]
    fn elemental_stance_converts_only_the_next_other_element() {
        let mut sorcerer = player(VocationType::Sorcerer);
        assert!(sorcerer.set_elemental_stance(Stance::MasterOfFlames));
        // Nothing armed yet.
        let (kind, mult) = sorcerer.apply_elemental_stance(CombatType::EnergyDamage);
        assert_eq!((kind, mult), (CombatType::EnergyDamage, 1.0));
        // A native fire spell gets the bonus and arms the conversion.
        let (kind, mult) = sorcerer.apply_elemental_stance(CombatType::FireDamage);
        assert_eq!((kind, mult), (CombatType::FireDamage, 1.04));
        // Healing neither converts nor spends it.
        assert_eq!(
            sorcerer.apply_elemental_stance(CombatType::Healing).0,
            CombatType::Healing
        );
        let (kind, mult) = sorcerer.apply_elemental_stance(CombatType::EnergyDamage);
        assert_eq!((kind, mult), (CombatType::FireDamage, 1.04));
        // The converted spell must not arm another one.
        assert_eq!(
            sorcerer.apply_elemental_stance(CombatType::EnergyDamage).0,
            CombatType::EnergyDamage
        );
    }

    #[test]
    fn stance_magic_level_bonuses() {
        let mut druid = player(VocationType::Druid);
        druid.magic_level = 105;
        druid.set_stance(Stance::ElementalSynthesis);
        assert_eq!(druid.stance_magic_level_bonus(CombatType::IceDamage), 10);
        assert_eq!(druid.stance_magic_level_bonus(CombatType::FireDamage), 0);

        let mut paladin = player(VocationType::Paladin);
        paladin.skills[4].level = 120;
        paladin.set_stance(Stance::DivineDefiance);
        assert_eq!(paladin.stance_magic_level_bonus(CombatType::Healing), 9);
        assert_eq!(paladin.stance_magic_level_bonus(CombatType::DeathDamage), 0);
    }
}
