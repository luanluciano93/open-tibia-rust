//! Combat-related enums.

/// Combat damage types. Values match C++ CombatType_t.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[repr(u8)]
pub enum CombatType {
    PhysicalDamage = 0,
    EnergyDamage = 1,
    EarthDamage = 2,
    FireDamage = 3,
    UndefinedDamage = 4,
    LifeDrain = 5,
    ManaDrain = 6,
    Healing = 7,
    DrownDamage = 8,
    IceDamage = 9,
    HolyDamage = 10,
    DeathDamage = 11,
    AgonyDamage = 12,
    NeutralDamage = 13,
    #[default]
    None = 255,
}

impl CombatType {
    /// Every damage type, by its index.
    pub const ALL: [Self; 14] = [
        Self::PhysicalDamage,
        Self::EnergyDamage,
        Self::EarthDamage,
        Self::FireDamage,
        Self::UndefinedDamage,
        Self::LifeDrain,
        Self::ManaDrain,
        Self::Healing,
        Self::DrownDamage,
        Self::IceDamage,
        Self::HolyDamage,
        Self::DeathDamage,
        Self::AgonyDamage,
        Self::NeutralDamage,
    ];

    /// Safe conversion from `u8` (Lua bindings, datapack input). Returns `None`
    /// for invalid discriminants — callers should fallback to `CombatType::None`.
    /// Use instead of `mem::transmute` to avoid UB on out-of-range bytes.
    pub fn from_u8(value: u8) -> Option<Self> {
        match value {
            0 => Some(Self::PhysicalDamage),
            1 => Some(Self::EnergyDamage),
            2 => Some(Self::EarthDamage),
            3 => Some(Self::FireDamage),
            4 => Some(Self::UndefinedDamage),
            5 => Some(Self::LifeDrain),
            6 => Some(Self::ManaDrain),
            7 => Some(Self::Healing),
            8 => Some(Self::DrownDamage),
            9 => Some(Self::IceDamage),
            10 => Some(Self::HolyDamage),
            11 => Some(Self::DeathDamage),
            12 => Some(Self::AgonyDamage),
            13 => Some(Self::NeutralDamage),
            255 => Some(Self::None),
            _ => None,
        }
    }
}

/// Combat formula types. Values match C++ formulaType_t.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum CombatFormula {
    Undefined = 0,
    LevelMagic = 1,
    Skill = 2,
    Damage = 3,
}

/// Combat parameters. Values match C++ CombatParam_t.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum CombatParam {
    Type = 0,
    Effect = 1,
    DistanceEffect = 2,
    BlockShield = 3,
    BlockArmor = 4,
    TargetCasterOrTopmost = 5,
    CreateItem = 6,
    Aggressive = 7,
    Dispel = 8,
    UseCharges = 9,
    CastSound = 10,
    ImpactSound = 11,
    ChainEffect = 12,
}

/// Combat origin. Values match C++ CombatOrigin.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum CombatOrigin {
    #[default]
    None = 0,
    Condition = 1,
    Spell = 2,
    Melee = 3,
    Ranged = 4,
}

impl CombatOrigin {
    pub fn from_u8(value: u8) -> Option<Self> {
        let all = [Self::None, Self::Condition, Self::Spell, Self::Melee, Self::Ranged];
        all.get(usize::from(value)).copied()
    }
}

/// Block type. Values match C++ BlockType_t.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum BlockType {
    None = 0,
    Defense = 1,
    Armor = 2,
    Immunity = 3,
    Dodge = 4,
}

/// Condition types. Values match C++ ConditionType_t.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum ConditionType {
    None = 0,
    Poison = 1,
    Fire = 2,
    Energy = 3,
    Bleeding = 4,
    Haste = 5,
    Paralyze = 6,
    Outfit = 7,
    Invisible = 8,
    Light = 9,
    ManaShield = 10,
    InFight = 11,
    Drunk = 12,
    Exhaust = 13,
    Regeneration = 14,
    Soul = 15,
    Drown = 16,
    Muted = 17,
    ChannelMutedTicks = 18,
    YellTicks = 19,
    Attributes = 20,
    Freezing = 21,
    Dazzled = 22,
    Cursed = 23,
    ExhaustCombat = 24,
    ExhaustHeal = 25,
    Pacified = 26,
    SpellCooldown = 27,
    SpellGroupCooldown = 28,
    Rooted = 29,
    Feared = 30,
    LesserHex = 31,
    IntenseHex = 32,
    GreaterHex = 33,
    Bakragore = 34,
    GoshnarTaint = 35,
    Powerless = 36,
    Agony = 37,
}

impl ConditionType {
    pub fn from_u8(value: u8) -> Option<Self> {
        match value {
            0 => Some(Self::None),
            1 => Some(Self::Poison),
            2 => Some(Self::Fire),
            3 => Some(Self::Energy),
            4 => Some(Self::Bleeding),
            5 => Some(Self::Haste),
            6 => Some(Self::Paralyze),
            7 => Some(Self::Outfit),
            8 => Some(Self::Invisible),
            9 => Some(Self::Light),
            10 => Some(Self::ManaShield),
            11 => Some(Self::InFight),
            12 => Some(Self::Drunk),
            13 => Some(Self::Exhaust),
            14 => Some(Self::Regeneration),
            15 => Some(Self::Soul),
            16 => Some(Self::Drown),
            17 => Some(Self::Muted),
            18 => Some(Self::ChannelMutedTicks),
            19 => Some(Self::YellTicks),
            20 => Some(Self::Attributes),
            21 => Some(Self::Freezing),
            22 => Some(Self::Dazzled),
            23 => Some(Self::Cursed),
            24 => Some(Self::ExhaustCombat),
            25 => Some(Self::ExhaustHeal),
            26 => Some(Self::Pacified),
            27 => Some(Self::SpellCooldown),
            28 => Some(Self::SpellGroupCooldown),
            29 => Some(Self::Rooted),
            30 => Some(Self::Feared),
            31 => Some(Self::LesserHex),
            32 => Some(Self::IntenseHex),
            33 => Some(Self::GreaterHex),
            34 => Some(Self::Bakragore),
            35 => Some(Self::GoshnarTaint),
            36 => Some(Self::Powerless),
            37 => Some(Self::Agony),
            _ => None,
        }
    }
}

/// Condition ID. Values match C++ ConditionId_t.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i8)]
pub enum ConditionId {
    Default = -1,
    Combat = 0,
    Head = 1,
    Necklace = 2,
    Backpack = 3,
    Armor = 4,
    Right = 5,
    Left = 6,
    Legs = 7,
    Feet = 8,
    Ring = 9,
    Ammo = 10,
}

/// Spell types. Values match C++ SpellType_t.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum SpellType {
    Undefined = 0,
    Instant = 1,
    Rune = 2,
}

/// Fight mode. Values match C++ FightMode_t.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum FightMode {
    Attack = 1,
    Balanced = 2,
    Defense = 3,
}

/// PvP mode. Values match C++ PvpMode_t.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum PvpMode {
    Dove = 0,
    WhiteHand = 1,
    YellowHand = 2,
    RedFist = 3,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn condition_type_from_u8_round_trip_all_variants() {
        // Roundtrip exhaustivo: 0..=37 sao validos
        let variants = [
            ConditionType::None,
            ConditionType::Poison,
            ConditionType::Fire,
            ConditionType::Energy,
            ConditionType::Bleeding,
            ConditionType::Haste,
            ConditionType::Paralyze,
            ConditionType::Outfit,
            ConditionType::Invisible,
            ConditionType::Light,
            ConditionType::ManaShield,
            ConditionType::InFight,
            ConditionType::Drunk,
            ConditionType::Exhaust,
            ConditionType::Regeneration,
            ConditionType::Soul,
            ConditionType::Drown,
            ConditionType::Muted,
            ConditionType::ChannelMutedTicks,
            ConditionType::YellTicks,
            ConditionType::Attributes,
            ConditionType::Freezing,
            ConditionType::Dazzled,
            ConditionType::Cursed,
            ConditionType::ExhaustCombat,
            ConditionType::ExhaustHeal,
            ConditionType::Pacified,
            ConditionType::SpellCooldown,
            ConditionType::SpellGroupCooldown,
            ConditionType::Rooted,
            ConditionType::Feared,
            ConditionType::LesserHex,
            ConditionType::IntenseHex,
            ConditionType::GreaterHex,
            ConditionType::Bakragore,
            ConditionType::GoshnarTaint,
            ConditionType::Powerless,
            ConditionType::Agony,
        ];
        for v in variants.iter().copied() {
            let byte = v as u8;
            assert_eq!(ConditionType::from_u8(byte), Some(v));
        }
    }

    #[test]
    fn condition_type_from_u8_invalid_returns_none() {
        // 38..=255 sao invalidos
        assert_eq!(ConditionType::from_u8(38), None);
        assert_eq!(ConditionType::from_u8(100), None);
        assert_eq!(ConditionType::from_u8(255), None);
    }

    #[test]
    fn combat_type_from_u8_round_trip_known_variants() {
        let variants = [
            CombatType::PhysicalDamage,
            CombatType::EnergyDamage,
            CombatType::EarthDamage,
            CombatType::FireDamage,
            CombatType::UndefinedDamage,
            CombatType::LifeDrain,
            CombatType::ManaDrain,
            CombatType::Healing,
            CombatType::DrownDamage,
            CombatType::IceDamage,
            CombatType::HolyDamage,
            CombatType::DeathDamage,
            CombatType::AgonyDamage,
            CombatType::NeutralDamage,
            CombatType::None,
        ];
        for v in variants.iter().copied() {
            assert_eq!(CombatType::from_u8(v as u8), Some(v));
        }
    }

    #[test]
    fn combat_type_from_u8_invalid_returns_none() {
        assert_eq!(CombatType::from_u8(14), None);
        assert_eq!(CombatType::from_u8(100), None);
        assert_eq!(CombatType::from_u8(254), None);
    }

    #[test]
    fn combat_type_repr_values_match_cpp() {
        assert_eq!(CombatType::PhysicalDamage as u8, 0);
        assert_eq!(CombatType::EnergyDamage as u8, 1);
        assert_eq!(CombatType::EarthDamage as u8, 2);
        assert_eq!(CombatType::FireDamage as u8, 3);
        assert_eq!(CombatType::Healing as u8, 7);
        assert_eq!(CombatType::DeathDamage as u8, 11);
        assert_eq!(CombatType::None as u8, 255);
    }

    #[test]
    fn combat_type_clone_copy_eq_consistency() {
        let a = CombatType::FireDamage;
        let b = a;
        let c = a.clone();
        assert_eq!(a, b);
        assert_eq!(a, c);
        assert_ne!(a, CombatType::IceDamage);
    }

    #[test]
    fn combat_formula_repr_values() {
        assert_eq!(CombatFormula::Undefined as u8, 0);
        assert_eq!(CombatFormula::LevelMagic as u8, 1);
        assert_eq!(CombatFormula::Skill as u8, 2);
        assert_eq!(CombatFormula::Damage as u8, 3);
    }

    #[test]
    fn combat_origin_repr_values() {
        assert_eq!(CombatOrigin::None as u8, 0);
        assert_eq!(CombatOrigin::Condition as u8, 1);
        assert_eq!(CombatOrigin::Spell as u8, 2);
        assert_eq!(CombatOrigin::Melee as u8, 3);
        assert_eq!(CombatOrigin::Ranged as u8, 4);
    }

    #[test]
    fn block_type_repr_values() {
        assert_eq!(BlockType::None as u8, 0);
        assert_eq!(BlockType::Defense as u8, 1);
        assert_eq!(BlockType::Armor as u8, 2);
        assert_eq!(BlockType::Immunity as u8, 3);
        assert_eq!(BlockType::Dodge as u8, 4);
    }

    #[test]
    fn fight_mode_repr_values() {
        assert_eq!(FightMode::Attack as u8, 1);
        assert_eq!(FightMode::Balanced as u8, 2);
        assert_eq!(FightMode::Defense as u8, 3);
    }

    #[test]
    fn pvp_mode_repr_values() {
        assert_eq!(PvpMode::Dove as u8, 0);
        assert_eq!(PvpMode::WhiteHand as u8, 1);
        assert_eq!(PvpMode::YellowHand as u8, 2);
        assert_eq!(PvpMode::RedFist as u8, 3);
    }

    #[test]
    fn condition_id_signed_values() {
        assert_eq!(ConditionId::Default as i8, -1);
        assert_eq!(ConditionId::Combat as i8, 0);
        assert_eq!(ConditionId::Ammo as i8, 10);
    }

    #[test]
    fn debug_format_does_not_panic() {
        let _ = format!("{:?}", CombatType::FireDamage);
        let _ = format!("{:?}", ConditionType::Poison);
        let _ = format!("{:?}", FightMode::Attack);
        let _ = format!("{:?}", PvpMode::RedFist);
        let _ = format!("{:?}", BlockType::Immunity);
    }
}
