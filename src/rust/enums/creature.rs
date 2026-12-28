//! Creature-related enums.

/// Creature type. Values match C++ CreatureType_t.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum CreatureType {
    Player = 0,
    Monster = 1,
    Npc = 2,
    SummonPlayer = 3,
    SummonOthers = 4,
    Hidden = 5,
}

/// Skull type. Values match C++ Skulls_t.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Skull {
    #[default]
    None = 0,
    Yellow = 1,
    Green = 2,
    White = 3,
    Red = 4,
    Black = 5,
    Orange = 6,
}

impl Skull {
    /// `SKULL_*`; an unknown number is no skull.
    pub fn from_u8(value: u8) -> Self {
        match value {
            1 => Self::Yellow,
            2 => Self::Green,
            3 => Self::White,
            4 => Self::Red,
            5 => Self::Black,
            6 => Self::Orange,
            _ => Self::None,
        }
    }
}

/// Party shield icon. Values match C++ PartyShields_t.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum PartyShield {
    None = 0,
    WhiteYellow = 1,
    WhiteBlue = 2,
    Blue = 3,
    Yellow = 4,
    BlueSharedExp = 5,
    YellowSharedExp = 6,
    BlueNoSharedExpBlink = 7,
    YellowNoSharedExpBlink = 8,
    BlueNoSharedExp = 9,
    YellowNoSharedExp = 10,
    Gray = 11,
}

/// Race type (blood/body type). Values match C++ RaceType_t.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum RaceType {
    #[default]
    None = 0,
    Venom = 1,
    Blood = 2,
    Undead = 3,
    Fire = 4,
    Energy = 5,
    Ink = 6,
    Chocolate = 7,
    Candy = 8,
}

/// Skill type. Values match C++ skills_t.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(i8)]
pub enum Skill {
    None = -1,
    Fist = 0,
    Club = 1,
    Sword = 2,
    Axe = 3,
    Distance = 4,
    Shield = 5,
    Fishing = 6,
    CriticalHitChance = 7,
    CriticalHitDamage = 8,
    LifeLeechChance = 9,
    LifeLeechAmount = 10,
    ManaLeechChance = 11,
    ManaLeechAmount = 12,
    MagicLevel = 13,
    Level = 14,
}

/// Skill value types. Values match C++ SkillsId_t.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum SkillValueType {
    Level = 0,
    Tries = 1,
    Percent = 2,
}

/// Stats. Values match C++ stats_t.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Stat {
    MaxHitPoints = 0,
    MaxManaPoints = 1,
    SoulPoints = 2,
    MagicPoints = 3,
    Capacity = 4,
}

/// Buff types. Values match C++ buffs_t.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Buff {
    DamageDealt = 0,
    DamageReceived = 1,
    HealingReceived = 2,
}

/// Bestiary race categories. Values match C++ BestiaryType_t.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum BestiaryRace {
    None = 0,
    Amphibic = 1,
    Aquatic = 2,
    Bird = 3,
    Construct = 4,
    Demon = 5,
    Dragon = 6,
    Elemental = 7,
    ExtraDimensional = 8,
    Fey = 9,
    Giant = 10,
    Human = 11,
    Humanoid = 12,
    Lycanthrope = 13,
    Magical = 14,
    Mammal = 15,
    Plant = 16,
    Reptile = 17,
    Slime = 18,
    Undead = 19,
    Vermin = 20,
}

/// Trade state. Values match C++ TradeState_t.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum TradeState {
    None = 0,
    Initiated = 1,
    Accept = 2,
    Acknowledge = 3,
    Transfer = 4,
}

/// Vocation type. Values match C++ Vocation_t.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u16)]
pub enum VocationType {
    None = 0,
    Sorcerer = 1,
    Druid = 2,
    Paladin = 3,
    Knight = 4,
    MasterSorcerer = 5,
    ElderDruid = 6,
    RoyalPaladin = 7,
    EliteKnight = 8,
    Monk = 9,
    ExaltedMonk = 10,
}

impl VocationType {
    pub fn name(self) -> &'static str {
        match self {
            Self::Sorcerer => "Sorcerer",
            Self::Druid => "Druid",
            Self::Paladin => "Paladin",
            Self::Knight => "Knight",
            Self::MasterSorcerer => "Master Sorcerer",
            Self::ElderDruid => "Elder Druid",
            Self::RoyalPaladin => "Royal Paladin",
            Self::EliteKnight => "Elite Knight",
            Self::Monk => "Monk",
            Self::ExaltedMonk => "Exalted Monk",
            Self::None => "None",
        }
    }

    pub fn from_u16(v: u16) -> Self {
        match v {
            1 => Self::Sorcerer,
            2 => Self::Druid,
            3 => Self::Paladin,
            4 => Self::Knight,
            5 => Self::MasterSorcerer,
            6 => Self::ElderDruid,
            7 => Self::RoyalPaladin,
            8 => Self::EliteKnight,
            9 => Self::Monk,
            10 => Self::ExaltedMonk,
            _ => Self::None,
        }
    }
}

/// Player sex. Values match C++ PlayerSex_t.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum PlayerSex {
    Female = 0,
    Male = 1,
}

/// Player pronoun. Values match C++ PlayerPronoun_t.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum PlayerPronoun {
    Unset = 0,
    They = 1,
    She = 2,
    He = 3,
    Ze = 4,
    Name = 5,
}

impl PlayerPronoun {
    pub fn from_u8(value: u8) -> Self {
        match value {
            1 => Self::They,
            2 => Self::She,
            3 => Self::He,
            4 => Self::Ze,
            5 => Self::Name,
            _ => Self::Unset,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creature_type_repr_values() {
        assert_eq!(CreatureType::Player as u8, 0);
        assert_eq!(CreatureType::Monster as u8, 1);
        assert_eq!(CreatureType::Npc as u8, 2);
        assert_eq!(CreatureType::SummonPlayer as u8, 3);
        assert_eq!(CreatureType::SummonOthers as u8, 4);
        assert_eq!(CreatureType::Hidden as u8, 5);
    }

    #[test]
    fn skull_repr_values_match_cpp() {
        assert_eq!(Skull::None as u8, 0);
        assert_eq!(Skull::Yellow as u8, 1);
        assert_eq!(Skull::Green as u8, 2);
        assert_eq!(Skull::White as u8, 3);
        assert_eq!(Skull::Red as u8, 4);
        assert_eq!(Skull::Black as u8, 5);
        assert_eq!(Skull::Orange as u8, 6);
    }

    #[test]
    fn party_shield_full_range() {
        // None=0 ate Gray=11
        assert_eq!(PartyShield::None as u8, 0);
        assert_eq!(PartyShield::Gray as u8, 11);
    }

    #[test]
    fn race_type_values() {
        assert_eq!(RaceType::None as u8, 0);
        assert_eq!(RaceType::Venom as u8, 1);
        assert_eq!(RaceType::Blood as u8, 2);
        assert_eq!(RaceType::Undead as u8, 3);
        assert_eq!(RaceType::Candy as u8, 8);
    }

    #[test]
    fn skill_signed_values() {
        assert_eq!(Skill::None as i8, -1);
        assert_eq!(Skill::Fist as i8, 0);
        assert_eq!(Skill::Distance as i8, 4);
        assert_eq!(Skill::MagicLevel as i8, 13);
        assert_eq!(Skill::Level as i8, 14);
    }

    #[test]
    fn vocation_type_from_u16_round_trip() {
        for v in 1u16..=10 {
            let parsed = VocationType::from_u16(v);
            assert_eq!(parsed as u16, v);
        }
        assert_eq!(VocationType::from_u16(0), VocationType::None);
        assert_eq!(VocationType::from_u16(99), VocationType::None);
        assert_eq!(VocationType::from_u16(u16::MAX), VocationType::None);
    }

    #[test]
    fn vocation_type_known_repr() {
        assert_eq!(VocationType::Sorcerer as u16, 1);
        assert_eq!(VocationType::Druid as u16, 2);
        assert_eq!(VocationType::Paladin as u16, 3);
        assert_eq!(VocationType::Knight as u16, 4);
        assert_eq!(VocationType::ExaltedMonk as u16, 10);
    }

    #[test]
    fn player_sex_values() {
        assert_eq!(PlayerSex::Female as u8, 0);
        assert_eq!(PlayerSex::Male as u8, 1);
    }

    #[test]
    fn player_pronoun_values() {
        assert_eq!(PlayerPronoun::Unset as u8, 0);
        assert_eq!(PlayerPronoun::They as u8, 1);
        assert_eq!(PlayerPronoun::Name as u8, 5);
    }

    #[test]
    fn skill_value_type_and_stat_and_buff() {
        assert_eq!(SkillValueType::Level as u8, 0);
        assert_eq!(SkillValueType::Tries as u8, 1);
        assert_eq!(SkillValueType::Percent as u8, 2);
        assert_eq!(Stat::MaxHitPoints as u8, 0);
        assert_eq!(Stat::Capacity as u8, 4);
        assert_eq!(Buff::DamageDealt as u8, 0);
        assert_eq!(Buff::HealingReceived as u8, 2);
    }

    #[test]
    fn bestiary_race_full_range() {
        assert_eq!(BestiaryRace::None as u8, 0);
        assert_eq!(BestiaryRace::Vermin as u8, 20);
    }

    #[test]
    fn trade_state_values() {
        assert_eq!(TradeState::None as u8, 0);
        assert_eq!(TradeState::Transfer as u8, 4);
    }

    #[test]
    fn copy_clone_eq_is_consistent() {
        let v = VocationType::Knight;
        let c = v;
        assert_eq!(v, c);
        assert_eq!(v.clone(), v);
        assert_ne!(VocationType::Knight, VocationType::Sorcerer);
    }

    #[test]
    fn debug_format_safe_on_all() {
        let _ = format!("{:?}", CreatureType::Player);
        let _ = format!("{:?}", Skull::Black);
        let _ = format!("{:?}", PartyShield::Gray);
        let _ = format!("{:?}", VocationType::ExaltedMonk);
        let _ = format!("{:?}", Skill::None);
    }
}
