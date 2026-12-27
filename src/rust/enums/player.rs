//! Player-related enums.

/// Player blessings. Values match C++ Blessings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Blessing {
    TwistOfFate = 1,
    TheWisdomOfSolitude = 2,
    TheSparkOfThePhoenix = 3,
    TheFireOfTheSuns = 4,
    TheSpiritualShielding = 5,
    TheEmbraceOfTibia = 6,
    HearthOfTheMountain = 7,
    BloodOfTheMountain = 8,
}

/// Player status icons. Values match C++ PlayerIcon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum PlayerIcon {
    Poison = 0,
    Burn = 1,
    Energy = 2,
    Drunk = 3,
    ManaShield = 4,
    Paralyze = 5,
    Haste = 6,
    Swords = 7,
    Drowning = 8,
    Freezing = 9,
    Dazzled = 10,
    Cursed = 11,
    PartyBuff = 12,
    RedSwords = 13,
    Pigeon = 14,
    Bleeding = 15,
    LesserHex = 16,
    IntenseHex = 17,
    GreaterHex = 18,
    Rooted = 19,
    Feared = 20,
    GoshnarTaint1 = 21,
    GoshnarTaint2 = 22,
    GoshnarTaint3 = 23,
    GoshnarTaint4 = 24,
    GoshnarTaint5 = 25,
    NewManaShield = 26,
    Agony = 27,
    Powerless = 28,
}

impl PlayerIcon {
    /// Convert a u8 to a `PlayerIcon`, returning `None` if the value is
    /// outside the known range (0..=28). Mirrors the safe converter pattern
    /// used by `enums::combat::ConditionType::from_u8`.
    pub fn from_u8(value: u8) -> Option<Self> {
        match value {
            0 => Some(Self::Poison),
            1 => Some(Self::Burn),
            2 => Some(Self::Energy),
            3 => Some(Self::Drunk),
            4 => Some(Self::ManaShield),
            5 => Some(Self::Paralyze),
            6 => Some(Self::Haste),
            7 => Some(Self::Swords),
            8 => Some(Self::Drowning),
            9 => Some(Self::Freezing),
            10 => Some(Self::Dazzled),
            11 => Some(Self::Cursed),
            12 => Some(Self::PartyBuff),
            13 => Some(Self::RedSwords),
            14 => Some(Self::Pigeon),
            15 => Some(Self::Bleeding),
            16 => Some(Self::LesserHex),
            17 => Some(Self::IntenseHex),
            18 => Some(Self::GreaterHex),
            19 => Some(Self::Rooted),
            20 => Some(Self::Feared),
            21 => Some(Self::GoshnarTaint1),
            22 => Some(Self::GoshnarTaint2),
            23 => Some(Self::GoshnarTaint3),
            24 => Some(Self::GoshnarTaint4),
            25 => Some(Self::GoshnarTaint5),
            26 => Some(Self::NewManaShield),
            27 => Some(Self::Agony),
            28 => Some(Self::Powerless),
            _ => None,
        }
    }
}

/// Cyclopedia badge types. Values match C++ CyclopediaBadge_t.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum CyclopediaBadge {
    AccountAge = 1,
    Loyalty = 2,
    AccountAllLevel = 3,
    AccountAllVocations = 4,
    TournamentParticipation = 5,
    TournamentPoints = 6,
}

/// Cyclopedia title types. Values match C++ CyclopediaTitle_t.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum CyclopediaTitle {
    Nothing = 0,
    Gold = 1,
    Mounts = 2,
    Outfits = 3,
    Level = 4,
    Highscores = 5,
    Bestiary = 6,
    Bosstiary = 7,
    DailyReward = 8,
    Task = 9,
    Map = 10,
    Others = 11,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blessing_full_range_1_to_8() {
        assert_eq!(Blessing::TwistOfFate as u8, 1);
        assert_eq!(Blessing::TheWisdomOfSolitude as u8, 2);
        assert_eq!(Blessing::TheSparkOfThePhoenix as u8, 3);
        assert_eq!(Blessing::TheFireOfTheSuns as u8, 4);
        assert_eq!(Blessing::TheSpiritualShielding as u8, 5);
        assert_eq!(Blessing::TheEmbraceOfTibia as u8, 6);
        assert_eq!(Blessing::HearthOfTheMountain as u8, 7);
        assert_eq!(Blessing::BloodOfTheMountain as u8, 8);
    }

    #[test]
    fn player_icon_full_range_0_to_28() {
        // Round-trip estrutural por casting (sem from_u8 disponivel)
        assert_eq!(PlayerIcon::Poison as u8, 0);
        assert_eq!(PlayerIcon::ManaShield as u8, 4);
        assert_eq!(PlayerIcon::Bleeding as u8, 15);
        assert_eq!(PlayerIcon::Feared as u8, 20);
        assert_eq!(PlayerIcon::GoshnarTaint5 as u8, 25);
        assert_eq!(PlayerIcon::Powerless as u8, 28);
    }

    #[test]
    fn player_icon_from_u8_round_trip_all_variants() {
        let variants = [
            PlayerIcon::Poison,
            PlayerIcon::Burn,
            PlayerIcon::Energy,
            PlayerIcon::Drunk,
            PlayerIcon::ManaShield,
            PlayerIcon::Paralyze,
            PlayerIcon::Haste,
            PlayerIcon::Swords,
            PlayerIcon::Drowning,
            PlayerIcon::Freezing,
            PlayerIcon::Dazzled,
            PlayerIcon::Cursed,
            PlayerIcon::PartyBuff,
            PlayerIcon::RedSwords,
            PlayerIcon::Pigeon,
            PlayerIcon::Bleeding,
            PlayerIcon::LesserHex,
            PlayerIcon::IntenseHex,
            PlayerIcon::GreaterHex,
            PlayerIcon::Rooted,
            PlayerIcon::Feared,
            PlayerIcon::GoshnarTaint1,
            PlayerIcon::GoshnarTaint2,
            PlayerIcon::GoshnarTaint3,
            PlayerIcon::GoshnarTaint4,
            PlayerIcon::GoshnarTaint5,
            PlayerIcon::NewManaShield,
            PlayerIcon::Agony,
            PlayerIcon::Powerless,
        ];
        assert_eq!(variants.len(), 29);
        for v in variants.iter().copied() {
            let byte = v as u8;
            assert_eq!(PlayerIcon::from_u8(byte), Some(v));
        }
    }

    #[test]
    fn player_icon_from_u8_invalid_returns_none() {
        // 29..=255 are invalid
        assert_eq!(PlayerIcon::from_u8(29), None);
        assert_eq!(PlayerIcon::from_u8(100), None);
        assert_eq!(PlayerIcon::from_u8(255), None);
    }

    #[test]
    fn cyclopedia_badge_full_range() {
        assert_eq!(CyclopediaBadge::AccountAge as u8, 1);
        assert_eq!(CyclopediaBadge::Loyalty as u8, 2);
        assert_eq!(CyclopediaBadge::TournamentPoints as u8, 6);
    }

    #[test]
    fn cyclopedia_title_full_range() {
        assert_eq!(CyclopediaTitle::Nothing as u8, 0);
        assert_eq!(CyclopediaTitle::Bestiary as u8, 6);
        assert_eq!(CyclopediaTitle::Bosstiary as u8, 7);
        assert_eq!(CyclopediaTitle::Others as u8, 11);
    }

    #[test]
    fn debug_format_safe_for_player_enums() {
        let _ = format!("{:?}", Blessing::BloodOfTheMountain);
        let _ = format!("{:?}", PlayerIcon::NewManaShield);
        let _ = format!("{:?}", CyclopediaBadge::Loyalty);
        let _ = format!("{:?}", CyclopediaTitle::DailyReward);
    }

    #[test]
    fn copy_clone_eq_for_player_enums() {
        let a = Blessing::TheFireOfTheSuns;
        let b = a;
        assert_eq!(a, b);
        assert_eq!(a.clone(), b);
        assert_ne!(Blessing::TwistOfFate, Blessing::BloodOfTheMountain);
    }
}
