//! Wheel of Destiny system.
//!
//! Maps to C++ `src/creatures/players/components/wheel/player_wheel.hpp`.
//! Implements the slot/gem/spell/stat bonus system.
//! Point allocation is vocation-specific; bonuses affect combat, mitigation, skills.

use crate::items::abilities::COMBAT_COUNT;

/// Number of wheel slots (1-36).
pub const WHEEL_SLOT_COUNT: usize = 37; // index 0 unused, 1-36 used

/// Sentinel byte marking start of gem-grades extension inside the wheel
/// blob. Outside valid slot range (1..36), so legacy loaders skip it.
pub(crate) const WHEEL_GRADES_SENTINEL: u8 = 0xFE;
/// Version byte for the gem-grades extension layout. Bumped on format
/// change. Loaders ignore extensions with unknown versions.
pub(crate) const WHEEL_GRADES_VERSION: u8 = 1;
/// Wheel stat count (C++ WheelStat_t).
pub const WHEEL_STAT_COUNT: usize = 16;
/// Major stat count (C++ WheelMajor_t).
pub const WHEEL_MAJOR_COUNT: usize = 11;
/// Conviction perk count (C++ WheelConvictionPerk_t).
pub const WHEEL_CONVICTION_COUNT: usize = 9;
/// Revelation perk count (C++ WheelRelevationPerk_t).
pub const WHEEL_REVELATION_COUNT: usize = 16;
/// OnThink timer count.
pub const WHEEL_ONTHINK_COUNT: usize = 12;
/// Min level to get wheel points.
pub const WHEEL_MIN_LEVEL: u32 = 50;

/// Wheel slot positions (C++ WheelSlots_t). Index 0 unused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum WheelSlotId {
    GreenTop200 = 1,
    GreenTop150 = 2,
    GreenTop100 = 3,
    RedTop100 = 4,
    RedTop150 = 5,
    RedTop200 = 6,
    GreenMid150 = 7,
    GreenMid100 = 8,
    GreenMid75 = 9,
    RedMid75 = 10,
    RedMid100 = 11,
    RedMid150 = 12,
    GreenBot100 = 13,
    GreenBot75 = 14,
    Green50 = 15,
    Red50 = 16,
    RedBot75 = 17,
    RedBot100 = 18,
    BlueTop100 = 19,
    BlueTop75 = 20,
    Blue50 = 21,
    Purple50 = 22,
    PurpleTop75 = 23,
    PurpleTop100 = 24,
    BlueMid150 = 25,
    BlueMid100 = 26,
    BlueBot75 = 27,
    PurpleBot75 = 28,
    PurpleMid100 = 29,
    PurpleTop150 = 30,
    Blue200 = 31,
    BlueBot150 = 32,
    BlueBot100 = 33,
    PurpleBot100 = 34,
    PurpleBot150 = 35,
    Purple200 = 36,
}

/// Wheel stat types (C++ WheelStat_t).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum WheelStat {
    Health = 0,
    Mana = 1,
    Capacity = 2,
    Mitigation = 3,
    Melee = 4,
    Distance = 5,
    Magic = 6,
    LifeLeech = 7,
    ManaLeech = 8,
    Healing = 9,
    Damage = 10,
    LifeLeechChance = 11,
    ManaLeechChance = 12,
    Dodge = 13,
    CriticalDamage = 14,
    Fist = 15,
}

/// Spell bonus from Wheel of Destiny (C++ WheelSpells::Bonus).
#[derive(Debug, Clone, Default)]
pub struct WheelSpellBonus {
    // Increases
    pub damage: i32,
    pub heal: i32,
    pub critical_damage: i32,
    pub critical_chance: i32,
    pub damage_reduction: i32,
    pub area: bool,
    pub additional_target: i32,
    pub duration: i32,
    // Decreases
    pub cooldown: i32,
    pub mana_cost: i32,
    pub secondary_group_cooldown: i32,
    // Leech
    pub life_leech: i32,
    pub mana_leech: i32,
}

/// Wheel gem affinity (C++ WheelGemAffinity_t).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum WheelGemAffinity {
    Green = 0,
    Red = 1,
    Blue = 2,
    Purple = 3,
}

/// Wheel gem quality (C++ WheelGemQuality_t).
/// `Lesser` enables only `basic_modifier1`. `Regular` enables both basic
/// modifiers (with vessel resonance >= 2). `Greater` enables the supreme
/// modifier (with vessel resonance >= 3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum WheelGemQuality {
    Lesser = 0,
    Regular = 1,
    Greater = 2,
}

/// Wheel improve gem grade (C++ WheelImproveGemGrade_t). Stored per
/// modifier ID in `PlayerWheel::basic_grades`/`supreme_grades`. Grade
/// determines the multiplier applied to the modifier value:
/// Grade1=1.0, Grade2=1.1, Grade3=1.2, Grade4=1.5.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum WheelImproveGemGrade {
    Grade1 = 0,
    Grade2 = 1,
    Grade3 = 2,
    Grade4 = 3,
}

/// Convert a raw grade byte (0..=3) to a multiplier matching C++
/// `WheelModifierContext::addStrategies` switch. Grade indices are
/// 0-based (Grade1=0).
#[inline]
pub fn gem_grade_multiplier(grade: u8) -> f64 {
    match grade {
        1 => 1.1,
        2 => 1.2,
        3 => 1.5,
        _ => 1.0,
    }
}

/// Wheel gem (C++ PlayerWheelGem).
#[derive(Debug, Clone)]
pub struct WheelGem {
    pub uuid: String,
    pub locked: bool,
    pub affinity: u8, // Green=0, Red=1, Blue=2, Purple=3
    pub quality: u8,  // Lesser=0, Regular=1, Greater=2
    pub basic_modifier1: u8,
    pub basic_modifier2: u8,
    pub supreme_modifier: u8,
}

/// Number of slots in `basic_grades` (mirrors C++ `m_basicGrades` size).
/// Sized to accommodate the largest WheelGemBasicModifier_t enum value (47)
/// plus padding (49 slots).
pub const WHEEL_BASIC_GRADES_LEN: usize = 49;
/// Number of slots in `supreme_grades` (mirrors C++ `m_supremeGrades` size).
pub const WHEEL_SUPREME_GRADES_LEN: usize = 95;

/// Basic gem modifier — C++ `WheelGemBasicModifier_t`. 47 valid variants.
/// Discriminants match the C++ enum byte-for-byte (some gaps after id 31:
/// id 32 is reserved/invalid; ids 33..=47 follow). Stored on disk as `u8`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum WheelGemBasicModifier {
    GeneralPhysicalResistance = 0,
    GeneralHolyResistance = 1,
    GeneralDeathResistance = 2,
    GeneralFireResistance = 3,
    GeneralEarthResistance = 4,
    GeneralIceResistance = 5,
    GeneralEnergyResistance = 6,

    GeneralHolyResistanceDeathWeakness = 7,
    GeneralDeathResistanceHolyWeakness = 8,
    GeneralFireResistanceEarthResistance = 9,
    GeneralFireResistanceIceResistance = 10,
    GeneralFireResistanceEnergyResistance = 11,
    GeneralEarthResistanceIceResistance = 12,
    GeneralEarthResistanceEnergyResistance = 13,
    GeneralIceResistanceEnergyResistance = 14,

    GeneralFireResistanceEarthWeakness = 15,
    GeneralFireResistanceIceWeakness = 16,
    GeneralFireResistanceEnergyWeakness = 17,
    GeneralEarthResistanceFireWeakness = 18,
    GeneralEarthResistanceIceWeakness = 19,
    GeneralEarthResistanceEnergyWeakness = 20,
    GeneralIceResistanceEarthWeakness = 21,
    GeneralIceResistanceFireWeakness = 22,
    GeneralIceResistanceEnergyWeakness = 23,
    GeneralEnergyResistanceEarthWeakness = 24,
    GeneralEnergyResistanceIceWeakness = 25,
    GeneralEnergyResistanceFireWeakness = 26,
    GeneralManaDrainResistance = 27,
    GeneralLifeDrainResistance = 28,
    GeneralManaDrainResistanceLifeDrainResistance = 29,
    GeneralMitigationMultiplier = 30,

    VocationHealth = 31,
    // 32: invalid (reserved gap in C++).
    VocationManaFireResistance = 33,
    VocationManaEnergyResistance = 34,
    VocationManaEarthResistance = 35,
    VocationManaIceResistance = 36,
    VocationMana = 37,
    VocationHealthFireResistance = 38,
    VocationHealthEnergyResistance = 39,
    VocationHealthEarthResistance = 40,
    VocationHealthIceResistance = 41,
    VocationMixed = 42,
    VocationMixed2 = 43,
    VocationCapacityFireResistance = 44,
    VocationCapacityEnergyResistance = 45,
    VocationCapacityEarthResistance = 46,
    VocationCapacityIceResistance = 47,
    VocationCapacity = 48,
}

impl WheelGemBasicModifier {
    /// Decode a raw byte to a basic modifier. Returns `None` for the
    /// reserved `32` slot or any out-of-range value.
    pub fn from_u8(v: u8) -> Option<Self> {
        Some(match v {
            0 => Self::GeneralPhysicalResistance,
            1 => Self::GeneralHolyResistance,
            2 => Self::GeneralDeathResistance,
            3 => Self::GeneralFireResistance,
            4 => Self::GeneralEarthResistance,
            5 => Self::GeneralIceResistance,
            6 => Self::GeneralEnergyResistance,
            7 => Self::GeneralHolyResistanceDeathWeakness,
            8 => Self::GeneralDeathResistanceHolyWeakness,
            9 => Self::GeneralFireResistanceEarthResistance,
            10 => Self::GeneralFireResistanceIceResistance,
            11 => Self::GeneralFireResistanceEnergyResistance,
            12 => Self::GeneralEarthResistanceIceResistance,
            13 => Self::GeneralEarthResistanceEnergyResistance,
            14 => Self::GeneralIceResistanceEnergyResistance,
            15 => Self::GeneralFireResistanceEarthWeakness,
            16 => Self::GeneralFireResistanceIceWeakness,
            17 => Self::GeneralFireResistanceEnergyWeakness,
            18 => Self::GeneralEarthResistanceFireWeakness,
            19 => Self::GeneralEarthResistanceIceWeakness,
            20 => Self::GeneralEarthResistanceEnergyWeakness,
            21 => Self::GeneralIceResistanceEarthWeakness,
            22 => Self::GeneralIceResistanceFireWeakness,
            23 => Self::GeneralIceResistanceEnergyWeakness,
            24 => Self::GeneralEnergyResistanceEarthWeakness,
            25 => Self::GeneralEnergyResistanceIceWeakness,
            26 => Self::GeneralEnergyResistanceFireWeakness,
            27 => Self::GeneralManaDrainResistance,
            28 => Self::GeneralLifeDrainResistance,
            29 => Self::GeneralManaDrainResistanceLifeDrainResistance,
            30 => Self::GeneralMitigationMultiplier,
            31 => Self::VocationHealth,
            33 => Self::VocationManaFireResistance,
            34 => Self::VocationManaEnergyResistance,
            35 => Self::VocationManaEarthResistance,
            36 => Self::VocationManaIceResistance,
            37 => Self::VocationMana,
            38 => Self::VocationHealthFireResistance,
            39 => Self::VocationHealthEnergyResistance,
            40 => Self::VocationHealthEarthResistance,
            41 => Self::VocationHealthIceResistance,
            42 => Self::VocationMixed,
            43 => Self::VocationMixed2,
            44 => Self::VocationCapacityFireResistance,
            45 => Self::VocationCapacityEnergyResistance,
            46 => Self::VocationCapacityEarthResistance,
            47 => Self::VocationCapacityIceResistance,
            48 => Self::VocationCapacity,
            _ => return None,
        })
    }
}

/// Supreme gem modifier — C++ `WheelGemSupremeModifier_t`. ~95 variants.
/// Discriminants match C++ enum byte-for-byte (sequential 0..=94).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum WheelGemSupremeModifier {
    GeneralDodge = 0,
    GeneralCriticalDamage = 1,
    GeneralLifeLeech = 2,
    GeneralManaLeech = 3,
    SorcererDruidUltimateHealing = 4,
    GeneralRevelationMasteryGiftOfLife = 5,

    KnightAvatarOfSteelCooldown = 6,
    KnightExecutionersThrowCooldown = 7,
    KnightExecutionersThrowDamageIncrease = 8,
    KnightExecutionersThrowCriticalExtraDamage = 9,
    KnightFierceBerserkDamageIncrease = 10,
    KnightFierceBerserkCriticalExtraDamage = 11,
    KnightBerserkDamageIncrease = 12,
    KnightBerserkCriticalExtraDamage = 13,
    KnightFrontSweepDamageIncrease = 14,
    KnightFrontSweepCriticalExtraDamage = 15,
    KnightGroundshakerDamageIncrease = 16,
    KnightGroundshakerCriticalExtraDamage = 17,
    KnightAnnihilationDamageIncrease = 18,
    KnightAnnihilationCriticalExtraDamage = 19,
    KnightFairWoundCleansingHealingIncrease = 20,
    KnightRevelationMasteryAvatarOfSteel = 21,
    KnightRevelationMasteryExecutionersThrow = 22,
    KnightRevelationMasteryCombatMastery = 23,

    PaladinAvatarOfLightCooldown = 24,
    PaladinDivineDazzleCooldown = 25,
    PaladinDivineGrenadeDamageIncrease = 26,
    PaladinDivineGrenadeCriticalExtraDamage = 27,
    PaladinDivineCalderaDamageIncrease = 28,
    PaladinDivineCalderaCriticalExtraDamage = 29,
    PaladinDivineMissileDamageIncrease = 30,
    PaladinDivineMissileCriticalExtraDamage = 31,
    PaladinEtherealSpearDamageIncrease = 32,
    PaladinEtherealSpearCriticalExtraDamage = 33,
    PaladinStrongEtherealSpearDamageIncrease = 34,
    PaladinStrongEtherealSpearCriticalExtraDamage = 35,
    PaladinDivineEmpowermentCooldown = 36,
    PaladinDivineGrenadeCooldown = 37,
    PaladinSalvationHealingIncrease = 38,
    PaladinRevelationMasteryAvatarOfLight = 39,
    PaladinRevelationMasteryDivineGrenade = 40,
    PaladinRevelationMasteryDivineEmpowerment = 41,

    SorcererAvatarOfStormCooldown = 42,
    SorcererEnergyWaveCooldown = 43,
    SorcererGreatDeathBeamDamageIncrease = 44,
    SorcererGreatDeathBeamCriticalExtraDamage = 45,
    SorcererHellsCoreDamageIncrease = 46,
    SorcererHellsCoreCriticalExtraDamage = 47,
    SorcererEnergyWaveDamageIncrease = 48,
    SorcererEnergyWaveCriticalExtraDamage = 49,
    SorcererGreatFireWaveDamageIncrease = 50,
    SorcererGreatFireWaveCriticalExtraDamage = 51,
    SorcererRageOfTheSkiesDamageIncrease = 52,
    SorcererRageOfTheSkiesCriticalExtraDamage = 53,
    SorcererGreatEnergyBeamDamageIncrease = 54,
    SorcererGreatEnergyBeamCriticalExtraDamage = 55,
    SorcererRevelationMasteryAvatarOfStorm = 56,
    SorcererRevelationMasteryBeamMastery = 57,
    SorcererRevelationMasteryDrainBody = 58,

    DruidAvatarOfNatureCooldown = 59,
    DruidNaturesEmbraceCooldown = 60,
    DruidTerraBurstDamageIncrease = 61,
    DruidTerraBurstCriticalExtraDamage = 62,
    DruidIceBurstDamageIncrease = 63,
    DruidIceBurstCriticalExtraDamage = 64,
    DruidEternalWinterDamageIncrease = 65,
    DruidEternalWinterCriticalExtraDamage = 66,
    DruidTerraWaveDamageIncrease = 67,
    DruidTerraWaveCriticalExtraDamage = 68,
    DruidStrongIceWaveDamageIncrease = 69,
    DruidStrongIceWaveCriticalExtraDamage = 70,
    DruidHealFriendHealingIncrease = 71,
    DruidMassHealingHealingIncrease = 72,
    DruidRevelationMasteryAvatarOfNature = 73,
    DruidRevelationMasteryBlessingOfTheGrove = 74,
    DruidRevelationMasteryTwinBursts = 75,

    MonkAvatarOfBalanceCooldown = 76,
    MonkSpiritMendHealingIncreased = 77,
    MonkSpiritualOutburstDamageIncrease = 78,
    MonkSpiritualOutburstCriticalExtraDamage = 79,
    MonkForcefulUppercutDamageIncrease = 80,
    MonkForcefulUppercutCriticalExtraDamage = 81,
    MonkFlurryOfBlowsDamageIncrease = 82,
    MonkFlurryOfBlowsCriticalExtraDamage = 83,
    MonkGreaterFlurryOfBlowsDamageIncrease = 84,
    MonkGreaterFlurryOfBlowsCriticalExtraDamage = 85,
    MonkSweepingTakedownDamageIncrease = 86,
    MonkSweepingTakedownCriticalExtraDamage = 87,
    MonkFocusSerenityCooldown = 88,
    MonkFocusHarmonyCooldown = 89,
    MonkMassSpiritMendHealingIncrease = 90,
    MonkRevelationMasteryAvatarOfBalance = 91,
    MonkRevelationMasterySpiritualBurst = 92,
    MonkRevelationMasteryAscetic = 93,
}

impl WheelGemSupremeModifier {
    /// Decode a raw byte to a supreme modifier (None if out of range).
    pub fn from_u8(v: u8) -> Option<Self> {
        if v <= 93 {
            // SAFETY substitute: explicit match (no transmute) for clarity
            // and to satisfy the project's no-`unsafe` rule. We list each
            // arm to remain robust if the enum layout changes later.
            Some(match v {
                0 => Self::GeneralDodge,
                1 => Self::GeneralCriticalDamage,
                2 => Self::GeneralLifeLeech,
                3 => Self::GeneralManaLeech,
                4 => Self::SorcererDruidUltimateHealing,
                5 => Self::GeneralRevelationMasteryGiftOfLife,
                6 => Self::KnightAvatarOfSteelCooldown,
                7 => Self::KnightExecutionersThrowCooldown,
                8 => Self::KnightExecutionersThrowDamageIncrease,
                9 => Self::KnightExecutionersThrowCriticalExtraDamage,
                10 => Self::KnightFierceBerserkDamageIncrease,
                11 => Self::KnightFierceBerserkCriticalExtraDamage,
                12 => Self::KnightBerserkDamageIncrease,
                13 => Self::KnightBerserkCriticalExtraDamage,
                14 => Self::KnightFrontSweepDamageIncrease,
                15 => Self::KnightFrontSweepCriticalExtraDamage,
                16 => Self::KnightGroundshakerDamageIncrease,
                17 => Self::KnightGroundshakerCriticalExtraDamage,
                18 => Self::KnightAnnihilationDamageIncrease,
                19 => Self::KnightAnnihilationCriticalExtraDamage,
                20 => Self::KnightFairWoundCleansingHealingIncrease,
                21 => Self::KnightRevelationMasteryAvatarOfSteel,
                22 => Self::KnightRevelationMasteryExecutionersThrow,
                23 => Self::KnightRevelationMasteryCombatMastery,
                24 => Self::PaladinAvatarOfLightCooldown,
                25 => Self::PaladinDivineDazzleCooldown,
                26 => Self::PaladinDivineGrenadeDamageIncrease,
                27 => Self::PaladinDivineGrenadeCriticalExtraDamage,
                28 => Self::PaladinDivineCalderaDamageIncrease,
                29 => Self::PaladinDivineCalderaCriticalExtraDamage,
                30 => Self::PaladinDivineMissileDamageIncrease,
                31 => Self::PaladinDivineMissileCriticalExtraDamage,
                32 => Self::PaladinEtherealSpearDamageIncrease,
                33 => Self::PaladinEtherealSpearCriticalExtraDamage,
                34 => Self::PaladinStrongEtherealSpearDamageIncrease,
                35 => Self::PaladinStrongEtherealSpearCriticalExtraDamage,
                36 => Self::PaladinDivineEmpowermentCooldown,
                37 => Self::PaladinDivineGrenadeCooldown,
                38 => Self::PaladinSalvationHealingIncrease,
                39 => Self::PaladinRevelationMasteryAvatarOfLight,
                40 => Self::PaladinRevelationMasteryDivineGrenade,
                41 => Self::PaladinRevelationMasteryDivineEmpowerment,
                42 => Self::SorcererAvatarOfStormCooldown,
                43 => Self::SorcererEnergyWaveCooldown,
                44 => Self::SorcererGreatDeathBeamDamageIncrease,
                45 => Self::SorcererGreatDeathBeamCriticalExtraDamage,
                46 => Self::SorcererHellsCoreDamageIncrease,
                47 => Self::SorcererHellsCoreCriticalExtraDamage,
                48 => Self::SorcererEnergyWaveDamageIncrease,
                49 => Self::SorcererEnergyWaveCriticalExtraDamage,
                50 => Self::SorcererGreatFireWaveDamageIncrease,
                51 => Self::SorcererGreatFireWaveCriticalExtraDamage,
                52 => Self::SorcererRageOfTheSkiesDamageIncrease,
                53 => Self::SorcererRageOfTheSkiesCriticalExtraDamage,
                54 => Self::SorcererGreatEnergyBeamDamageIncrease,
                55 => Self::SorcererGreatEnergyBeamCriticalExtraDamage,
                56 => Self::SorcererRevelationMasteryAvatarOfStorm,
                57 => Self::SorcererRevelationMasteryBeamMastery,
                58 => Self::SorcererRevelationMasteryDrainBody,
                59 => Self::DruidAvatarOfNatureCooldown,
                60 => Self::DruidNaturesEmbraceCooldown,
                61 => Self::DruidTerraBurstDamageIncrease,
                62 => Self::DruidTerraBurstCriticalExtraDamage,
                63 => Self::DruidIceBurstDamageIncrease,
                64 => Self::DruidIceBurstCriticalExtraDamage,
                65 => Self::DruidEternalWinterDamageIncrease,
                66 => Self::DruidEternalWinterCriticalExtraDamage,
                67 => Self::DruidTerraWaveDamageIncrease,
                68 => Self::DruidTerraWaveCriticalExtraDamage,
                69 => Self::DruidStrongIceWaveDamageIncrease,
                70 => Self::DruidStrongIceWaveCriticalExtraDamage,
                71 => Self::DruidHealFriendHealingIncrease,
                72 => Self::DruidMassHealingHealingIncrease,
                73 => Self::DruidRevelationMasteryAvatarOfNature,
                74 => Self::DruidRevelationMasteryBlessingOfTheGrove,
                75 => Self::DruidRevelationMasteryTwinBursts,
                76 => Self::MonkAvatarOfBalanceCooldown,
                77 => Self::MonkSpiritMendHealingIncreased,
                78 => Self::MonkSpiritualOutburstDamageIncrease,
                79 => Self::MonkSpiritualOutburstCriticalExtraDamage,
                80 => Self::MonkForcefulUppercutDamageIncrease,
                81 => Self::MonkForcefulUppercutCriticalExtraDamage,
                82 => Self::MonkFlurryOfBlowsDamageIncrease,
                83 => Self::MonkFlurryOfBlowsCriticalExtraDamage,
                84 => Self::MonkGreaterFlurryOfBlowsDamageIncrease,
                85 => Self::MonkGreaterFlurryOfBlowsCriticalExtraDamage,
                86 => Self::MonkSweepingTakedownDamageIncrease,
                87 => Self::MonkSweepingTakedownCriticalExtraDamage,
                88 => Self::MonkFocusSerenityCooldown,
                89 => Self::MonkFocusHarmonyCooldown,
                90 => Self::MonkMassSpiritMendHealingIncrease,
                91 => Self::MonkRevelationMasteryAvatarOfBalance,
                92 => Self::MonkRevelationMasterySpiritualBurst,
                93 => Self::MonkRevelationMasteryAscetic,
                _ => return None,
            })
        } else {
            None
        }
    }
}

/// Vocation IDs (matches C++ `Vocation_t`). Used by gem stat lookups.
/// 1=Sorcerer, 2=Druid, 3=Paladin, 4=Knight, 5..=8=promoted variants of
/// the four basics, 9=Monk, 10=Exalted Monk.
pub const VOCATION_SORCERER: u8 = 1;
pub const VOCATION_DRUID: u8 = 2;
pub const VOCATION_PALADIN: u8 = 3;
pub const VOCATION_KNIGHT: u8 = 4;
pub const VOCATION_MONK: u8 = 9;

/// Reduce a vocation id (including promoted forms) to its base id used
/// by `WheelGemUtils` lookup tables. C++ uses `getPlayerVocationEnum()`
/// which already returns the base; here we collapse 5..=8 → 1..=4 and
/// 10 → 9.
#[inline]
pub fn vocation_base(vocation_id: u8) -> u8 {
    match vocation_id {
        5 => VOCATION_SORCERER,
        6 => VOCATION_DRUID,
        7 => VOCATION_PALADIN,
        8 => VOCATION_KNIGHT,
        10 => VOCATION_MONK,
        v => v,
    }
}

/// Vocation-specific gem stat lookups. C++ `WheelGemUtils`.
pub struct WheelGemUtils;

impl WheelGemUtils {
    /// Health value granted by a basic modifier per vocation (C++
    /// `WheelGemUtils::getHealthValue`).
    pub fn get_health_value(vocation_id: u8, modifier: WheelGemBasicModifier) -> i32 {
        let voc = vocation_base(vocation_id);
        use WheelGemBasicModifier as M;
        // C++ table: VocationHealth gives 300 K / 200 P / 100 S / 100 D / 200 M;
        // single-resistance combos give half; Mixed/Mixed2 same as half.
        let (knight, paladin, sorcerer, druid, monk) = match modifier {
            M::VocationHealth => (300, 200, 100, 100, 200),
            M::VocationHealthFireResistance
            | M::VocationHealthEnergyResistance
            | M::VocationHealthEarthResistance
            | M::VocationHealthIceResistance
            | M::VocationMixed
            | M::VocationMixed2 => (150, 100, 50, 50, 100),
            _ => return 0,
        };
        match voc {
            VOCATION_KNIGHT => knight,
            VOCATION_PALADIN => paladin,
            VOCATION_SORCERER => sorcerer,
            VOCATION_DRUID => druid,
            VOCATION_MONK => monk,
            _ => 0,
        }
    }

    /// Mana value granted by a basic modifier per vocation (C++
    /// `WheelGemUtils::getManaValue`).
    pub fn get_mana_value(vocation_id: u8, modifier: WheelGemBasicModifier) -> i32 {
        let voc = vocation_base(vocation_id);
        use WheelGemBasicModifier as M;
        let (knight, paladin, sorcerer, druid, monk) = match modifier {
            M::VocationManaFireResistance
            | M::VocationManaEnergyResistance
            | M::VocationManaEarthResistance
            | M::VocationManaIceResistance => (50, 150, 300, 300, 100),
            M::VocationMana => (100, 300, 600, 600, 200),
            M::VocationMixed => (50, 100, 150, 150, 100),
            // C++ has Vocation_Capacity in the mana map without Monk; preserved.
            M::VocationCapacity => (50, 150, 300, 300, 0),
            _ => return 0,
        };
        match voc {
            VOCATION_KNIGHT => knight,
            VOCATION_PALADIN => paladin,
            VOCATION_SORCERER => sorcerer,
            VOCATION_DRUID => druid,
            VOCATION_MONK => monk,
            _ => 0,
        }
    }

    /// Capacity value granted by a basic modifier per vocation (C++
    /// `WheelGemUtils::getCapacityValue`).
    pub fn get_capacity_value(vocation_id: u8, modifier: WheelGemBasicModifier) -> i32 {
        let voc = vocation_base(vocation_id);
        use WheelGemBasicModifier as M;
        let (knight, paladin, sorcerer, druid, monk) = match modifier {
            M::VocationCapacityFireResistance
            | M::VocationCapacityEnergyResistance
            | M::VocationCapacityEarthResistance
            | M::VocationCapacityIceResistance => (250, 200, 100, 100, 250),
            M::VocationCapacity => (500, 400, 200, 200, 500),
            M::VocationMixed => (125, 0, 0, 0, 0),
            M::VocationMixed2 => (250, 200, 100, 100, 0),
            _ => return 0,
        };
        match voc {
            VOCATION_KNIGHT => knight,
            VOCATION_PALADIN => paladin,
            VOCATION_SORCERER => sorcerer,
            VOCATION_DRUID => druid,
            VOCATION_MONK => monk,
            _ => 0,
        }
    }
}

/// Player wheel of destiny — runtime data.
/// Combines slot points, gem system, and computed bonuses.
#[derive(Debug, Clone)]
pub struct PlayerWheel {
    // ── Slot points (loaded from DB) ──
    /// Points per slot (index 1-36). Index 0 unused.
    pub slot_points: [u16; WHEEL_SLOT_COUNT],
    /// Extra points from promotion scrolls.
    pub extra_points: u16,
    /// Extra points from hunting task shop.
    pub extra_points_hunting: u16,
    /// Points per level (default 1).
    pub points_per_level: u16,

    // ── Accumulated stats (computed from slots + gems) ──
    /// Stats bonuses: [Health, Mana, Capacity, Mitigation, Melee, Distance, Magic,
    ///   LifeLeech, ManaLeech, Healing, Damage, LifeLeechChance, ManaLeechChance,
    ///   Dodge, CriticalDamage, Fist]
    pub stats: [i32; WHEEL_STAT_COUNT],
    /// Major conditional stats (activated by nearby monsters, perks).
    pub major_stats: [i32; WHEEL_MAJOR_COUNT],
    /// Element resistance bonuses (per combat type).
    pub resistance: [i32; COMBAT_COUNT],
    /// Specialized magic level bonus (per combat type).
    pub specialized_magic: [i32; COMBAT_COUNT],

    // ── Conviction perks (binary) ──
    pub conviction_perks: [bool; WHEEL_CONVICTION_COUNT],

    // ── Revelation perks (stage 0-3) ──
    pub revelation_perks: [u8; WHEEL_REVELATION_COUNT],

    // ── OnThink timers ──
    pub on_think_timers: [i64; WHEEL_ONTHINK_COUNT],

    // ── Spell bonuses (accumulated per spell name) ──
    pub spell_bonuses: std::collections::HashMap<String, WheelSpellBonus>,

    // ── Gems ──
    /// Active gems (one per affinity, 4 max).
    pub active_gems: [Option<WheelGem>; 4],
    /// Revealed gems available for use.
    pub revealed_gems: Vec<WheelGem>,

    // ── Bonus revelation points per affinity ──
    pub bonus_revelation_points: [u16; 4],
    /// Unlocked vessel resonances per affinity (how many modifier slots active).
    /// Indexed by `WheelGemAffinity`. Values 0..=3:
    /// - 0: no slot active
    /// - 1: basic_modifier1 only (any quality)
    /// - 2: basic_modifier1 + basic_modifier2 (quality >= Regular for mod2)
    /// - 3: both basics + supreme_modifier (quality >= Greater for supreme)
    pub vessel_resonances: [u8; 4],

    // ── Per-modifier upgrade grades (C++ m_basicGrades / m_supremeGrades) ──
    /// Grade per basic modifier id (0..=48). Each entry is 0..=3 (Grade1..Grade4).
    /// Multiplier: 0→1.0, 1→1.1, 2→1.2, 3→1.5. See `gem_grade_multiplier`.
    pub basic_grades: [u8; WHEEL_BASIC_GRADES_LEN],
    /// Grade per supreme modifier id (0..=93). Same encoding.
    pub supreme_grades: [u8; WHEEL_SUPREME_GRADES_LEN],

    // ── Gift of Life cooldown ──
    pub gift_of_life_cooldown: i64,

    // ── Mitigation multiplier from gems ──
    pub mitigation_multiplier: f64,

    // ── Momentum bonus ──
    pub momentum: f64,

    /// Nearby creatures count (updated on think).
    pub creatures_nearby: i32,

    /// Raw binary data from client SaveWheel packet (persisted to DB).
    pub raw_data: Vec<u8>,
}

impl Default for PlayerWheel {
    fn default() -> Self {
        Self {
            slot_points: [0; WHEEL_SLOT_COUNT],
            extra_points: 0,
            extra_points_hunting: 0,
            points_per_level: 1,
            stats: [0; WHEEL_STAT_COUNT],
            major_stats: [0; WHEEL_MAJOR_COUNT],
            resistance: [0; COMBAT_COUNT],
            specialized_magic: [0; COMBAT_COUNT],
            conviction_perks: [false; WHEEL_CONVICTION_COUNT],
            revelation_perks: [0; WHEEL_REVELATION_COUNT],
            on_think_timers: [0; WHEEL_ONTHINK_COUNT],
            spell_bonuses: std::collections::HashMap::new(),
            active_gems: [None, None, None, None],
            revealed_gems: Vec::new(),
            bonus_revelation_points: [0; 4],
            vessel_resonances: [0; 4],
            basic_grades: [0; WHEEL_BASIC_GRADES_LEN],
            supreme_grades: [0; WHEEL_SUPREME_GRADES_LEN],
            gift_of_life_cooldown: 0,
            mitigation_multiplier: 0.0,
            momentum: 0.0,
            creatures_nearby: 0,
            raw_data: Vec::new(),
        }
    }
}

impl PlayerWheel {
    /// Get total wheel points for a player level.
    /// C++: max(0, (level - 50)) * pointsPerLevel + extraPoints
    pub fn get_wheel_points(&self, level: u32) -> u16 {
        if level <= WHEEL_MIN_LEVEL {
            return 0;
        }
        let base = ((level - WHEEL_MIN_LEVEL) as u16) * self.points_per_level;
        base + self.extra_points + self.extra_points_hunting
    }

    /// Get total spent points across all slots.
    pub fn total_spent_points(&self) -> u16 {
        self.slot_points.iter().sum()
    }

    /// Get unused (available to spend) points.
    pub fn get_unused_points(&self, level: u32) -> u16 {
        let total = self.get_wheel_points(level);
        total.saturating_sub(self.total_spent_points())
    }

    /// Check if player can spend this many points.
    pub fn can_spend(&self, level: u32, amount: u16) -> bool {
        self.get_unused_points(level) >= amount
    }

    /// Set points for a specific slot.
    pub fn set_slot_points(&mut self, slot: u8, points: u16) {
        if (1..WHEEL_SLOT_COUNT).contains(&(slot as usize)) {
            self.slot_points[slot as usize] = points;
        }
    }

    /// Get points for a specific slot.
    pub fn get_slot_points(&self, slot: u8) -> u16 {
        self.slot_points.get(slot as usize).copied().unwrap_or(0)
    }

    /// Validate if points can be allocated to a slot.
    /// Maps to C++ PlayerWheel::canPlayerSelectPointOnSlot().
    /// Rules:
    /// 1. Slot must be valid (1-36)
    /// 2. Player must have unspent points
    /// 3. Slot max capacity check (inner slots=50, mid=75-150, outer=100-200)
    /// 4. Dependency slots must have minimum points
    pub fn validate_slot_allocation(
        &self,
        slot: u8,
        points_to_add: u16,
        level: u32,
    ) -> Result<(), &'static str> {
        if !(1..WHEEL_SLOT_COUNT as u8).contains(&slot) {
            return Err("Invalid slot");
        }
        if !self.can_spend(level, points_to_add) {
            return Err("Not enough points");
        }

        let current = self.get_slot_points(slot);
        let max = slot_max_points(slot);
        if current + points_to_add > max {
            return Err("Slot is full");
        }

        // Check dependency: inner slots require outer slots to have minimum points
        let deps = slot_dependencies(slot);
        for (dep_slot, min_required) in deps {
            if self.get_slot_points(dep_slot) < min_required {
                return Err("Dependency slot needs more points");
            }
        }

        Ok(())
    }

    /// Allocate points to a slot (after validation).
    pub fn allocate_points(&mut self, slot: u8, amount: u16, level: u32) -> bool {
        if self.validate_slot_allocation(slot, amount, level).is_err() {
            return false;
        }
        self.slot_points[slot as usize] += amount;
        true
    }

    /// Reset all slot points (for respec).
    pub fn reset_all_points(&mut self) {
        for i in 0..WHEEL_SLOT_COUNT {
            self.slot_points[i] = 0;
        }
        self.reset_bonus_data();
    }

    /// Recalculate all stat bonuses from slot_points, revelation perks, and gems.
    /// C++ PlayerWheel::prepareStageSystem.
    pub fn recalculate(&mut self, vocation_id: u8) {
        self.reset_bonus_data();
        // Phase 1: Apply slot point bonuses
        for slot_idx in 1..WHEEL_SLOT_COUNT {
            let pts = self.slot_points[slot_idx];
            if pts == 0 { continue; }
            self.apply_slot_bonus(slot_idx as u8, pts, vocation_id);
        }
        // Phase 2: Apply revelation perks (spell modifications)
        self.apply_revelation_perks(vocation_id);
        // Phase 3: Apply gem bonuses (stats + mitigation multiplier)
        // C++ PlayerWheel::processActiveGems.
        self.process_active_gems(vocation_id);
    }

    fn apply_slot_bonus(&mut self, slot: u8, points: u16, vocation_id: u8) {
        let pts = points as i32;
        // C++ wheel slot mapping (simplified):
        // Quadrant 1 (green): health + melee (knight/paladin)
        // Quadrant 2 (red): mana + magic (sorcerer/druid)
        // Quadrant 3 (blue): capacity + distance
        // Quadrant 4 (purple): mitigation + healing
        match slot {
            // Green quadrant: slots 1-9
            1..=9 => {
                self.add_stat(WheelStat::Health, pts * 3);
                if vocation_id == 4 || vocation_id == 8 { // Knight/Elite Knight
                    self.add_stat(WheelStat::Melee, pts / 10);
                }
            }
            // Red quadrant: slots 10-18
            10..=18 => {
                self.add_stat(WheelStat::Mana, pts * 3);
                if vocation_id == 1 || vocation_id == 5 { // Sorcerer/Master Sorcerer
                    self.add_stat(WheelStat::Magic, pts / 10);
                }
                if vocation_id == 2 || vocation_id == 6 { // Druid/Elder Druid
                    self.add_stat(WheelStat::Healing, pts / 10);
                }
            }
            // Blue quadrant: slots 19-27
            19..=27 => {
                self.add_stat(WheelStat::Capacity, pts * 5);
                if vocation_id == 3 || vocation_id == 7 { // Paladin/Royal Paladin
                    self.add_stat(WheelStat::Distance, pts / 10);
                }
            }
            // Purple quadrant: slots 28-36
            28..=36 => {
                self.add_stat(WheelStat::Mitigation, pts / 20);
                self.add_stat(WheelStat::Healing, pts / 15);
            }
            _ => {}
        }
    }

    // ═══════════════════════════════════════════════════════════════
    // Stat getters
    // ═══════════════════════════════════════════════════════════════

    /// Get a wheel stat bonus.
    pub fn get_stat(&self, stat: WheelStat) -> i32 {
        self.stats.get(stat as usize).copied().unwrap_or(0)
    }

    /// Set a wheel stat bonus.
    pub fn set_stat(&mut self, stat: WheelStat, value: i32) {
        if let Some(slot) = self.stats.get_mut(stat as usize) {
            *slot = value;
        }
    }

    /// Add to a wheel stat bonus.
    pub fn add_stat(&mut self, stat: WheelStat, value: i32) {
        if let Some(slot) = self.stats.get_mut(stat as usize) {
            *slot += value;
        }
    }

    /// Get a major conditional stat.
    pub fn get_major_stat(&self, idx: usize) -> i32 {
        self.major_stats.get(idx).copied().unwrap_or(0)
    }

    /// Set a major conditional stat.
    pub fn set_major_stat(&mut self, idx: usize, value: i32) {
        if let Some(slot) = self.major_stats.get_mut(idx) {
            *slot = value;
        }
    }

    /// Get element resistance from wheel.
    pub fn get_resistance(&self, combat_idx: usize) -> i32 {
        self.resistance.get(combat_idx).copied().unwrap_or(0)
    }

    // ═══════════════════════════════════════════════════════════════
    // Spell bonus system
    // ═══════════════════════════════════════════════════════════════

    /// Get spell bonus for a specific spell and boost type.
    /// C++ PlayerWheel::getSpellBonus
    pub fn get_spell_bonus(&self, spell_name: &str, boost: WheelSpellBoostType) -> i32 {
        let Some(bonus) = self.spell_bonuses.get(spell_name) else {
            return 0;
        };
        match boost {
            WheelSpellBoostType::Cooldown => bonus.cooldown,
            WheelSpellBoostType::ManaCost => bonus.mana_cost,
            WheelSpellBoostType::SecondaryGroupCooldown => bonus.secondary_group_cooldown,
            WheelSpellBoostType::CriticalChance => bonus.critical_chance,
            WheelSpellBoostType::CriticalDamage => bonus.critical_damage,
            WheelSpellBoostType::Damage => bonus.damage,
            WheelSpellBoostType::DamageReduction => bonus.damage_reduction,
            WheelSpellBoostType::Heal => bonus.heal,
            WheelSpellBoostType::LifeLeech => bonus.life_leech,
            WheelSpellBoostType::ManaLeech => bonus.mana_leech,
        }
    }

    /// Add a spell bonus.
    pub fn add_spell_bonus(&mut self, spell_name: &str, bonus: WheelSpellBonus) {
        let entry = self
            .spell_bonuses
            .entry(spell_name.to_lowercase())
            .or_default();
        entry.damage += bonus.damage;
        entry.heal += bonus.heal;
        entry.critical_damage += bonus.critical_damage;
        entry.critical_chance += bonus.critical_chance;
        entry.damage_reduction += bonus.damage_reduction;
        entry.cooldown += bonus.cooldown;
        entry.mana_cost += bonus.mana_cost;
        entry.secondary_group_cooldown += bonus.secondary_group_cooldown;
        entry.life_leech += bonus.life_leech;
        entry.mana_leech += bonus.mana_leech;
        entry.area |= bonus.area;
        entry.additional_target += bonus.additional_target;
        entry.duration += bonus.duration;
    }

    // ═══════════════════════════════════════════════════════════════
    // Mitigation calculation
    // ═══════════════════════════════════════════════════════════════

    /// Calculate mitigation using the full C++ formula.
    /// Uses shield skill, defense value, vocation factors, and wheel bonuses.
    pub fn calculate_mitigation(
        &self,
        shield_skill: u16,
        defense_value: u16,
        fight_mode: u8,
        vocation_mitigation_factor: f64,
        vocation_primary_shield: f64,
        vocation_secondary_shield: f64,
        has_shield: bool,
        has_two_hand: bool,
        has_distance_weapon: bool,
        has_quiver: bool,
    ) -> f64 {
        let fight_factor = match fight_mode {
            1 => 0.8, // attack
            2 => 1.0, // balanced
            3 => 1.2, // defense
            _ => 1.0,
        };

        let shield_factor = if has_shield {
            vocation_primary_shield
        } else if has_two_hand {
            vocation_secondary_shield
        } else {
            1.0
        };

        // C++ checks: if hasDistanceWeapon && !hasQuiver → 2.0 (penalty), else 1.0
        let distance_factor = if has_distance_weapon && !has_quiver {
            2.0
        } else {
            1.0
        };

        let base_mitigation = ((shield_skill as f64 * vocation_mitigation_factor
            + shield_factor * defense_value as f64)
            / 100.0)
            * fight_factor
            * distance_factor;

        // Round to 2 decimal places (C++ ceil * 100 / 100)
        let rounded = (base_mitigation * 100.0).ceil() / 100.0;

        // Apply wheel mitigation multiplier from gems
        let with_wheel = rounded + (rounded * self.mitigation_multiplier / 100.0);

        with_wheel
    }

    /// Adjust damage based on wheel resistance and avatar skill.
    /// C++ PlayerWheel::adjustDamageBasedOnResistanceAndSkill
    ///
    /// `active_avatar` and `avatar_active` let callers feed in the player's
    /// current avatar spell state — when provided, the damage reduction %
    /// from `check_avatar_skill` is also applied (after resistance).
    pub fn adjust_damage(&self, damage: &mut i32, combat_type_idx: usize) {
        let resist = self.get_resistance(combat_type_idx);
        if resist > 0 {
            *damage -= (*damage as f64 * resist as f64 / 10000.0).ceil() as i32;
        }
    }

    /// Same as `adjust_damage` plus avatar damage reduction.
    /// Separate fn to keep the zero-arg call path hot & small.
    pub fn adjust_damage_with_avatar(
        &self,
        damage: &mut i32,
        combat_type_idx: usize,
        active_avatar: Option<WheelRevelationPerk>,
        spell_timer_active: bool,
        forge_timer_active: bool,
    ) {
        self.adjust_damage(damage, combat_type_idx);
        let reduction_pct = self.check_avatar_skill(
            WheelAvatarSkill::DamageReduction,
            active_avatar,
            spell_timer_active,
            forge_timer_active,
        );
        if reduction_pct > 0 {
            *damage -= (*damage as f64 * reduction_pct as f64 / 100.0).ceil() as i32;
        }
    }

    // ═══════════════════════════════════════════════════════════════
    // Gift of Life
    // ═══════════════════════════════════════════════════════════════

    /// Get Gift of Life heal percentage based on stage.
    pub fn get_gift_of_life_value(&self) -> u32 {
        match self.revelation_perks[0] {
            // GIFT_OF_LIFE = index 0
            1 => 20,
            2 => 25,
            3 => 30,
            _ => 0,
        }
    }

    /// Get Gift of Life cooldown in ms based on stage.
    pub fn get_gift_of_life_cooldown_ms(&self) -> i64 {
        match self.revelation_perks[0] {
            1 => 30 * 60 * 1000, // 30 min
            2 => 20 * 60 * 1000, // 20 min
            3 => 10 * 60 * 1000, // 10 min
            _ => 0,
        }
    }

    /// Check if Gift of Life is available (not on cooldown and has stage).
    pub fn has_gift_of_life(&self, current_time: i64) -> bool {
        self.revelation_perks[0] > 0 && current_time >= self.gift_of_life_cooldown
    }

    /// Trigger Gift of Life. Returns heal amount (% of max health).
    pub fn trigger_gift_of_life(&mut self, max_health: i32, current_time: i64) -> i32 {
        let heal_pct = self.get_gift_of_life_value();
        if heal_pct == 0 {
            return 0;
        }
        self.gift_of_life_cooldown = current_time + self.get_gift_of_life_cooldown_ms();
        (max_health as f64 * heal_pct as f64 / 100.0) as i32
    }

    // ═══════════════════════════════════════════════════════════════
    // Conviction perks
    // ═══════════════════════════════════════════════════════════════

    /// Check if a conviction perk is active.
    pub fn has_conviction_perk(&self, perk: usize) -> bool {
        self.conviction_perks.get(perk).copied().unwrap_or(false)
    }

    /// Set a conviction perk.
    pub fn set_conviction_perk(&mut self, perk: usize, active: bool) {
        if let Some(slot) = self.conviction_perks.get_mut(perk) {
            *slot = active;
        }
    }

    // ═══════════════════════════════════════════════════════════════
    // Reset
    // ═══════════════════════════════════════════════════════════════

    // ═══════════════════════════════════════════════════════════════
    // IO: Serialization / Deserialization (C++ IOWheel)
    // ═══════════════════════════════════════════════════════════════

    /// Serialize slot points to a byte vector for DB storage.
    /// Format: [slot_id: u8, points: u16] pairs packed sequentially.
    /// After slots, an optional gem-grades extension may follow with sentinel
    /// `0xFE` as the slot byte: `[0xFE, version u8, basic_count u8,
    /// (idx u8, grade u8) * basic_count, supreme_count u8,
    /// (idx u8, grade u8) * supreme_count]`. Sentinel value is outside the
    /// valid slot range (1..36) so legacy loaders ignore it gracefully.
    /// Maps to C++ PlayerWheel::saveDBPlayerSlotPointsOnLogout()
    /// + PlayerWheel::saveKVModGrades() (gem grades go to KV in C++; we
    /// pack them in the same blob since our KV is process-global).
    pub fn save_slot_points(&self) -> Vec<u8> {
        let mut data = Vec::with_capacity((WHEEL_SLOT_COUNT - 1) * 3);
        for slot in 1..WHEEL_SLOT_COUNT {
            data.push(slot as u8);
            data.extend_from_slice(&self.slot_points[slot].to_le_bytes());
        }
        // Append gem-grades extension only if any grade is non-zero (keeps
        // round-trip empty for default wheels).
        let basic_nonzero: Vec<(u8, u8)> = self
            .basic_grades
            .iter()
            .enumerate()
            .filter_map(|(i, &g)| if g > 0 { Some((i as u8, g)) } else { None })
            .collect();
        let supreme_nonzero: Vec<(u8, u8)> = self
            .supreme_grades
            .iter()
            .enumerate()
            .filter_map(|(i, &g)| if g > 0 { Some((i as u8, g)) } else { None })
            .collect();
        if !basic_nonzero.is_empty() || !supreme_nonzero.is_empty() {
            data.push(WHEEL_GRADES_SENTINEL);
            data.push(WHEEL_GRADES_VERSION);
            // basic
            data.push(basic_nonzero.len().min(255) as u8);
            for (idx, grade) in basic_nonzero.iter().take(255) {
                data.push(*idx);
                data.push(*grade);
            }
            // supreme
            data.push(supreme_nonzero.len().min(255) as u8);
            for (idx, grade) in supreme_nonzero.iter().take(255) {
                data.push(*idx);
                data.push(*grade);
            }
        }
        data
    }

    /// Deserialize slot points from a byte vector (loaded from DB).
    /// Also parses optional gem-grades extension (see save_slot_points).
    /// Maps to C++ PlayerWheel::loadDBPlayerSlotPointsOnLogin()
    /// + PlayerWheel::loadKVModGrades().
    pub fn load_slot_points(&mut self, data: &[u8]) {
        let mut i = 0;
        while i < data.len() {
            // Detect grades extension sentinel: requires 3 bytes minimum
            // (sentinel + version + basic_count).
            if data[i] == WHEEL_GRADES_SENTINEL {
                self.load_grades_extension(&data[i..]);
                return;
            }
            // Need 3 bytes for a (slot, points) entry.
            if i + 2 >= data.len() {
                break;
            }
            let slot = data[i] as usize;
            let points = u16::from_le_bytes([data[i + 1], data[i + 2]]);
            if slot < WHEEL_SLOT_COUNT {
                self.slot_points[slot] = points;
            }
            i += 3;
        }
    }

    /// Parse the gem-grades extension blob. `data[0]` must be
    /// `WHEEL_GRADES_SENTINEL`. Returns silently on truncated/invalid data.
    fn load_grades_extension(&mut self, data: &[u8]) {
        // Layout: [sentinel, version, basic_count, (idx, grade)*basic_count,
        //          supreme_count, (idx, grade)*supreme_count]
        if data.len() < 3 || data[0] != WHEEL_GRADES_SENTINEL {
            return;
        }
        let version = data[1];
        if version != WHEEL_GRADES_VERSION {
            return;
        }
        let basic_count = data[2] as usize;
        let basic_end = 3 + basic_count * 2;
        if basic_end > data.len() {
            return;
        }
        for k in 0..basic_count {
            let idx = data[3 + k * 2] as usize;
            let grade = data[3 + k * 2 + 1];
            if idx < WHEEL_BASIC_GRADES_LEN {
                self.basic_grades[idx] = grade;
            }
        }
        if basic_end >= data.len() {
            return;
        }
        let supreme_count = data[basic_end] as usize;
        let supreme_start = basic_end + 1;
        let supreme_end = supreme_start + supreme_count * 2;
        if supreme_end > data.len() {
            return;
        }
        for k in 0..supreme_count {
            let idx = data[supreme_start + k * 2] as usize;
            let grade = data[supreme_start + k * 2 + 1];
            if idx < WHEEL_SUPREME_GRADES_LEN {
                self.supreme_grades[idx] = grade;
            }
        }
    }

    // ═══════════════════════════════════════════════════════════════
    // Reset
    // ═══════════════════════════════════════════════════════════════

    /// Reset all computed bonus data (called before recalculation).
    pub fn reset_bonus_data(&mut self) {
        self.stats = [0; WHEEL_STAT_COUNT];
        self.major_stats = [0; WHEEL_MAJOR_COUNT];
        self.resistance = [0; COMBAT_COUNT];
        self.specialized_magic = [0; COMBAT_COUNT];
        self.conviction_perks = [false; WHEEL_CONVICTION_COUNT];
        self.revelation_perks = [0; WHEEL_REVELATION_COUNT];
        self.spell_bonuses.clear();
        self.mitigation_multiplier = 0.0;
        self.momentum = 0.0;
    }

    // ═══════════════════════════════════════════════════════════════
    // onThink — periodic tick (C++ PlayerWheel::onThink)
    // ═══════════════════════════════════════════════════════════════

    /// Periodic wheel think tick. Called from player onThink.
    /// C++ PlayerWheel::onThink(force).
    /// Decrements on_think_timers, triggers gift of life check, etc.
    pub fn on_think(&mut self, interval_ms: u32) {
        // Decrement all on_think timers
        for timer in &mut self.on_think_timers {
            if *timer > 0 {
                *timer = timer.saturating_sub(interval_ms as i64);
            }
        }
        // Gift of life cooldown decrement
        if self.gift_of_life_cooldown > 0 {
            self.gift_of_life_cooldown -= interval_ms as i64;
            if self.gift_of_life_cooldown < 0 {
                self.gift_of_life_cooldown = 0;
            }
        }
    }

    /// Set an on_think timer value.
    pub fn set_on_think_timer(&mut self, idx: usize, value: i64) {
        if let Some(timer) = self.on_think_timers.get_mut(idx) {
            *timer = value;
        }
    }

    /// Get an on_think timer value.
    pub fn get_on_think_timer(&self, idx: usize) -> i64 {
        self.on_think_timers.get(idx).copied().unwrap_or(0)
    }

    /// Set revelation perk stage.
    pub fn set_revelation_perk(&mut self, idx: usize, stage: u8) {
        if let Some(perk) = self.revelation_perks.get_mut(idx) {
            *perk = stage;
        }
    }

    /// Get revelation perk stage.
    pub fn get_revelation_perk(&self, idx: usize) -> u8 {
        self.revelation_perks.get(idx).copied().unwrap_or(0)
    }

    /// Add resistance for a combat type.
    pub fn add_resistance(&mut self, combat_idx: usize, value: i32) {
        if let Some(r) = self.resistance.get_mut(combat_idx) {
            *r += value;
        }
    }

    /// Set specialized magic for a combat type.
    pub fn set_specialized_magic(&mut self, combat_idx: usize, value: i32) {
        if let Some(m) = self.specialized_magic.get_mut(combat_idx) {
            *m = value;
        }
    }

    /// Get specialized magic for a combat type.
    pub fn get_specialized_magic(&self, combat_idx: usize) -> i32 {
        self.specialized_magic.get(combat_idx).copied().unwrap_or(0)
    }

    /// Get mitigation multiplier.
    pub fn get_mitigation_multiplier(&self) -> f64 {
        self.mitigation_multiplier
    }

    // ═══════════════════════════════════════════════════════════════
    // Combat modifier checks (C++ PlayerWheel::check*)
    //
    // These methods compute dynamic wheel modifiers used during
    // combat dispatch. Unlike the C++ originals, they receive their
    // dependencies (nearby creature count, weapon ammo, target health
    // percent, etc.) as arguments instead of touching game globals,
    // so callers in `game/combat_system.rs` and the Lua bindings must
    // gather those values once and pass them in.
    // ═══════════════════════════════════════════════════════════════

    /// Battle Instinct — bonus melee + shield when 5+ monsters adjacent.
    /// C++ `PlayerWheel::checkBattleInstinct`. Returns `true` if any
    /// major stat changed (caller should then re-send stats to client).
    ///
    /// Must be called with the number of monsters within 1-sqm radius.
    pub fn check_battle_instinct(&mut self, adjacent_monsters: u16, now_ms: i64) -> bool {
        self.set_on_think_timer(WheelOnThink::BattleInstinct as usize, now_ms + 2000);
        self.creatures_nearby = 0;
        let mut update_client = false;
        if adjacent_monsters >= 5 {
            self.creatures_nearby = adjacent_monsters as i32;
            let nearby_bonus = (adjacent_monsters - 4) as i32;
            let melee = 1 * nearby_bonus;
            let shield = 6 * nearby_bonus;
            if self.get_major_stat(WheelMajor::Melee as usize) != melee
                || self.get_major_stat(WheelMajor::Shield as usize) != shield
            {
                self.set_major_stat(WheelMajor::Melee as usize, melee);
                self.set_major_stat(WheelMajor::Shield as usize, shield);
                update_client = true;
            }
        } else if self.get_major_stat(WheelMajor::Melee as usize) != 0
            || self.get_major_stat(WheelMajor::Shield as usize) != 0
        {
            self.set_major_stat(WheelMajor::Melee as usize, 0);
            self.set_major_stat(WheelMajor::Shield as usize, 0);
            update_client = true;
        }
        update_client
    }

    /// Positional Tactics — distance skill when alone, holy/healing magic
    /// when monsters nearby. C++ `PlayerWheel::checkPositionalTactics`.
    ///
    /// `adjacent_monsters` is the 1-sqm radius monster count.
    pub fn check_positional_tactics(&mut self, adjacent_monsters: u16, now_ms: i64) -> bool {
        self.set_on_think_timer(WheelOnThink::PositionalTactics as usize, now_ms + 2000);
        self.creatures_nearby = 0;
        let mut update_client = false;
        const HOLY_MAGIC: i32 = 3;
        const HEALING_MAGIC: i32 = 3;
        const DISTANCE: i32 = 3;

        // Combat indices (see enums/combat.rs)
        const COMBAT_HEALING: usize = 7;
        const COMBAT_HOLY: usize = 10;

        if adjacent_monsters == 0 {
            self.creatures_nearby = 0;
            if self.get_major_stat(WheelMajor::Distance as usize) != DISTANCE {
                self.set_major_stat(WheelMajor::Distance as usize, DISTANCE);
                update_client = true;
            }
            if self.get_specialized_magic(COMBAT_HOLY) != 0 {
                self.set_specialized_magic(COMBAT_HOLY, 0);
                update_client = true;
            }
            if self.get_specialized_magic(COMBAT_HEALING) != 0 {
                self.set_specialized_magic(COMBAT_HEALING, 0);
                update_client = true;
            }
        } else {
            if self.get_major_stat(WheelMajor::Distance as usize) != 0 {
                self.set_major_stat(WheelMajor::Distance as usize, 0);
                update_client = true;
            }
            if self.get_specialized_magic(COMBAT_HOLY) != HOLY_MAGIC {
                self.set_specialized_magic(COMBAT_HOLY, HOLY_MAGIC);
                update_client = true;
            }
            if self.get_specialized_magic(COMBAT_HEALING) != HEALING_MAGIC {
                self.set_specialized_magic(COMBAT_HEALING, HEALING_MAGIC);
                update_client = true;
            }
        }
        update_client
    }

    /// Ballistic Mastery — bolts give crit damage, arrows give physical/holy
    /// bonus. C++ `PlayerWheel::checkBallisticMastery`.
    pub fn check_ballistic_mastery(&mut self, ammo: AmmoType, now_ms: i64) -> bool {
        self.set_on_think_timer(WheelOnThink::BallisticMastery as usize, now_ms + 2000);
        let mut update_client = false;
        const NEW_CRITICAL: i32 = 1000;
        const NEW_HOLY_BONUS: i32 = 2;
        const NEW_PHYSICAL_BONUS: i32 = 2;

        match ammo {
            AmmoType::Bolt => {
                if self.get_major_stat(WheelMajor::CriticalDmg as usize) != NEW_CRITICAL {
                    self.set_major_stat(WheelMajor::CriticalDmg as usize, NEW_CRITICAL);
                    update_client = true;
                }
                if self.get_major_stat(WheelMajor::PhysicalDmg as usize) != 0
                    || self.get_major_stat(WheelMajor::HolyDmg as usize) != 0
                {
                    self.set_major_stat(WheelMajor::PhysicalDmg as usize, 0);
                    self.set_major_stat(WheelMajor::HolyDmg as usize, 0);
                    update_client = true;
                }
            }
            AmmoType::Arrow => {
                if self.get_major_stat(WheelMajor::CriticalDmg as usize) != 0 {
                    self.set_major_stat(WheelMajor::CriticalDmg as usize, 0);
                    update_client = true;
                }
                if self.get_major_stat(WheelMajor::PhysicalDmg as usize) != NEW_PHYSICAL_BONUS
                    || self.get_major_stat(WheelMajor::HolyDmg as usize) != NEW_HOLY_BONUS
                {
                    self.set_major_stat(WheelMajor::PhysicalDmg as usize, NEW_PHYSICAL_BONUS);
                    self.set_major_stat(WheelMajor::HolyDmg as usize, NEW_HOLY_BONUS);
                    update_client = true;
                }
            }
            AmmoType::None => {
                if self.get_major_stat(WheelMajor::CriticalDmg as usize) != 0 {
                    self.set_major_stat(WheelMajor::CriticalDmg as usize, 0);
                    update_client = true;
                }
                if self.get_major_stat(WheelMajor::PhysicalDmg as usize) != 0
                    || self.get_major_stat(WheelMajor::HolyDmg as usize) != 0
                {
                    self.set_major_stat(WheelMajor::PhysicalDmg as usize, 0);
                    self.set_major_stat(WheelMajor::HolyDmg as usize, 0);
                    update_client = true;
                }
            }
        }
        update_client
    }

    /// Combat Mastery — two-hand weapons get crit; one-hand gets shielding.
    /// C++ `PlayerWheel::checkCombatMastery`.
    pub fn check_combat_mastery(&mut self, is_two_hand: bool, now_ms: i64) -> bool {
        self.set_on_think_timer(WheelOnThink::CombatMastery as usize, now_ms + 2000);
        let mut update_client = false;
        let stage = self.get_revelation_perk(WheelRevelationPerk::CombatMastery as usize);

        if is_two_hand {
            let critical = match stage {
                3 => 1200,
                2 => 800,
                1 => 400,
                _ => 0,
            };
            if self.get_major_stat(WheelMajor::CriticalDmg2 as usize) != critical {
                self.set_major_stat(WheelMajor::CriticalDmg2 as usize, critical);
                update_client = true;
            }
            if self.get_major_stat(WheelMajor::Defense as usize) != 0 {
                self.set_major_stat(WheelMajor::Defense as usize, 0);
                update_client = true;
            }
        } else {
            if self.get_major_stat(WheelMajor::CriticalDmg2 as usize) != 0 {
                self.set_major_stat(WheelMajor::CriticalDmg2 as usize, 0);
                update_client = true;
            }
            if self.get_major_stat(WheelMajor::Defense as usize) == 0 {
                let shield = match stage {
                    3 => 30,
                    2 => 20,
                    1 => 10,
                    _ => 0,
                };
                self.set_major_stat(WheelMajor::Defense as usize, shield);
                update_client = true;
            }
        }
        update_client
    }

    /// Divine Empowerment — damage bonus while standing on own empowerment tile.
    /// C++ `PlayerWheel::checkDivineEmpowerment`.
    ///
    /// Caller must pass `is_on_own_empowerment` (true if the player's tile
    /// has an `ITEM_DIVINE_EMPOWERMENT` owned by the player).
    pub fn check_divine_empowerment(&mut self, is_on_own_empowerment: bool, now_ms: i64) -> bool {
        self.set_on_think_timer(WheelOnThink::DivineEmpowerment as usize, now_ms + 1000);
        let mut damage_bonus = 0;
        if is_on_own_empowerment {
            let stage = self.get_revelation_perk(WheelRevelationPerk::DivineEmpowerment as usize);
            damage_bonus = match stage {
                3 => 12,
                2 => 10,
                1 => 8,
                _ => 0,
            };
        }
        if damage_bonus != self.get_major_stat(WheelMajor::Damage as usize) {
            self.set_major_stat(WheelMajor::Damage as usize, damage_bonus);
            return true;
        }
        false
    }

    /// Divine Grenade — extra damage vs target. C++ `PlayerWheel::checkDivineGrenade`.
    pub fn check_divine_grenade(&self, target_is_self: bool) -> i32 {
        if target_is_self {
            return 0;
        }
        let stage = self.get_revelation_perk(WheelRevelationPerk::DivineGrenade as usize);
        match stage {
            3 => 100,
            2 => 60,
            1 => 30,
            _ => 0,
        }
    }

    /// Gift of Life value (% of max HP healed). C++ `getGiftOfLifeValue`.
    /// The actual triggering is done by `trigger_gift_of_life`.
    pub fn check_gift_of_life(&self) -> u32 {
        self.get_gift_of_life_value()
    }

    /// Blessing of the Grove — bonus healing on low-HP targets.
    /// C++ `PlayerWheel::checkBlessingGroveHealingByTarget`.
    /// Caller passes `target_health_percent` (0..=100).
    pub fn check_blessing_grove_healing(&self, target_is_self: bool, target_health_percent: i32) -> i32 {
        if target_is_self {
            return 0;
        }
        let stage = self.get_revelation_perk(WheelRevelationPerk::BlessingOfTheGrove as usize);
        if target_health_percent <= 30 {
            return match stage {
                3 => 24,
                2 => 18,
                1 => 12,
                _ => 0,
            };
        }
        if target_health_percent <= 60 {
            return match stage {
                3 => 12,
                2 => 9,
                1 => 6,
                _ => 0,
            };
        }
        0
    }

    /// Twin Burst — bonus damage against healthy targets (>60% HP).
    /// C++ `PlayerWheel::checkTwinBurstByTarget`.
    pub fn check_twin_burst(&self, target_is_self: bool, target_health_percent: i32) -> i32 {
        if target_is_self {
            return 0;
        }
        let stage = self.get_revelation_perk(WheelRevelationPerk::TwinBurst as usize);
        if target_health_percent > 60 {
            return match stage {
                3 => 60,
                2 => 40,
                1 => 20,
                _ => 0,
            };
        }
        0
    }

    /// Executioner's Throw — massive damage to low-HP targets (<=30%).
    /// C++ `PlayerWheel::checkExecutionersThrow`.
    pub fn check_executioners_throw(&self, target_is_self: bool, target_health_percent: i32) -> i32 {
        if target_is_self {
            return 0;
        }
        let stage = self.get_revelation_perk(WheelRevelationPerk::ExecutionersThrow as usize);
        if target_health_percent <= 30 {
            return match stage {
                3 => 150,
                2 => 125,
                1 => 100,
                _ => 0,
            };
        }
        0
    }

    /// Beam Mastery — flat damage boost on `great death beam`.
    /// C++ `PlayerWheel::checkBeamMasteryDamage`.
    pub fn check_beam_mastery_damage(&self) -> i32 {
        let stage = self.get_revelation_perk(WheelRevelationPerk::BeamMastery as usize);
        match stage {
            3 => 14,
            2 => 12,
            1 => 10,
            _ => 0,
        }
    }

    /// Drain Body — leech bonus against debuffed monsters.
    /// C++ `PlayerWheel::checkDrainBodyLeech`.
    ///
    /// `drain_body_debuff` is the debuff stage stored on the target monster
    /// (0 = no debuff). `buff_damage_received` / `buff_damage_dealt` are
    /// the target's creature buffs (BUFF_DAMAGERECEIVED / BUFF_DAMAGEDEALT).
    /// `target_is_monster` must be true for the effect to apply.
    pub fn check_drain_body_leech(
        &self,
        target_is_monster: bool,
        drain_body_debuff: u8,
        buff_damage_received: i32,
        buff_damage_dealt: i32,
        skill: LeechSkill,
    ) -> i32 {
        if !target_is_monster || drain_body_debuff == 0 {
            return 0;
        }
        let stage = drain_body_debuff;
        if buff_damage_received > 100 && skill == LeechSkill::ManaLeechAmount {
            return match stage {
                3 => 400,
                2 => 300,
                1 => 200,
                _ => 0,
            };
        }
        if buff_damage_dealt < 100 && skill == LeechSkill::LifeLeechAmount {
            return match stage {
                3 => 500,
                2 => 400,
                1 => 300,
                _ => 0,
            };
        }
        0
    }

    /// Battle Healing — passive heal on attack based on shielding skill.
    /// C++ `PlayerWheel::checkBattleHealingAmount`.
    ///
    /// `shield_skill` is the player's SKILL_SHIELD level; `health_percent`
    /// is the caster's own HP % (0..=100).
    pub fn check_battle_healing_amount(&self, shield_skill: u16, health_percent: u8) -> i32 {
        let mut amount = shield_skill as f64 * 0.2;
        if health_percent <= 30 {
            amount *= 3.0;
        } else if health_percent <= 60 {
            amount *= 2.0;
        }
        amount as i32
    }

    /// Avatar skill bonus (damage reduction / crit chance / crit damage)
    /// while an avatar spell is active. C++ `PlayerWheel::checkAvatarSkill`.
    ///
    /// `active_avatar` is the currently active avatar revelation (if any),
    /// `spell_timer_active` is true while `AVATAR_SPELL` timer hasn't expired,
    /// and `forge_timer_active` is true while `AVATAR_FORGE` timer hasn't
    /// expired (the latter always yields stage 3 per C++).
    pub fn check_avatar_skill(
        &self,
        skill: WheelAvatarSkill,
        active_avatar: Option<WheelRevelationPerk>,
        spell_timer_active: bool,
        forge_timer_active: bool,
    ) -> i32 {
        if skill == WheelAvatarSkill::None || (!spell_timer_active && !forge_timer_active) {
            return 0;
        }
        let stage = if spell_timer_active {
            match active_avatar {
                Some(p @ (WheelRevelationPerk::AvatarOfLight
                | WheelRevelationPerk::AvatarOfSteel
                | WheelRevelationPerk::AvatarOfNature
                | WheelRevelationPerk::AvatarOfStorm
                | WheelRevelationPerk::AvatarOfBalance)) => self.get_revelation_perk(p as usize),
                _ => return 0,
            }
        } else {
            3
        };

        match skill {
            WheelAvatarSkill::DamageReduction => match stage {
                3 => 15,
                2 => 10,
                1 => 5,
                _ => 0,
            },
            WheelAvatarSkill::CriticalChance => 10000,
            WheelAvatarSkill::CriticalDamage => match stage {
                3 => 1500,
                2 => 1000,
                1 => 500,
                _ => 0,
            },
            WheelAvatarSkill::None => 0,
        }
    }

    /// Focus Mastery — one-shot +35% damage when the conviction perk fires.
    /// C++ `PlayerWheel::checkFocusMasteryDamage`. Consumes the active
    /// on-think timer if the perk is ready.
    ///
    /// `now_ms` is the current `OTSYS_TIME()` equivalent.
    pub fn check_focus_mastery_damage(&mut self, now_ms: i64) -> i32 {
        let idx = WheelConvictionPerk::FocusMastery as usize;
        if self.has_conviction_perk(idx)
            && self.get_on_think_timer(WheelOnThink::FocusMastery as usize) >= now_ms
        {
            self.set_on_think_timer(WheelOnThink::FocusMastery as usize, 0);
            return 35;
        }
        0
    }

    /// Element Sensitive Reduction — physical/holy bonus from Ballistic Mastery
    /// only applies when the perk is active. C++
    /// `PlayerWheel::checkElementSensitiveReduction`.
    ///
    /// Returns the percent bonus for the given damage type (0 if none).
    pub fn check_element_sensitive_reduction(&self, combat_type_idx: usize) -> i32 {
        // Only applied while Ballistic Mastery conviction is active.
        if !self.has_conviction_perk(WheelConvictionPerk::BallisticMastery as usize) {
            return 0;
        }
        // COMBAT_PHYSICALDAMAGE = 0, COMBAT_HOLYDAMAGE = 10
        match combat_type_idx {
            0 => self.get_major_stat(WheelMajor::PhysicalDmg as usize),
            10 => self.get_major_stat(WheelMajor::HolyDmg as usize),
            _ => 0,
        }
    }

    // ═══════════════════════════════════════════════════════════════
    // Bash / Fierce Berserk / Intense Healing bonus accessors
    // (mirror C++ getSpellBonus with canonical spell names)
    // ═══════════════════════════════════════════════════════════════

    /// Convenience: get spell bonus by `WheelSpellBoostType` for the named
    /// knight spell "bash" (a common lookup during melee dispatch).
    pub fn get_bash_bonus(&self, boost: WheelSpellBoostType) -> i32 {
        self.get_spell_bonus("bash", boost)
    }

    /// Convenience: get spell bonus for "fierce berserk".
    pub fn get_fierce_berserk_bonus(&self, boost: WheelSpellBoostType) -> i32 {
        self.get_spell_bonus("fierce berserk", boost)
    }

    /// Convenience: get spell bonus for "intense healing".
    pub fn get_intense_healing_bonus(&self, boost: WheelSpellBoostType) -> i32 {
        self.get_spell_bonus("intense healing", boost)
    }

    /// Apply revelation perks to spell bonuses.
    /// Maps C++ WheelRelevationPerk_t stages → spell modifications.
    /// Indices match the enum values declared on `WheelRevelationPerk` and
    /// the C++ `WheelRelevationPerk_t` (winter-update-2025
    /// `wheel_definitions.hpp`, lines 82-101):
    ///   0=GiftOfLife, 1=CombatMastery, 2=BlessingOfTheGrove, 3=DrainBody,
    ///   4=BeamMastery, 5=DivineEmpowerment, 6=TwinBurst,
    ///   7=ExecutionersThrow, 8=AvatarOfLight, 9=AvatarOfNature,
    ///   10=AvatarOfSteel, 11=AvatarOfStorm, 12=AvatarOfBalance,
    ///   13=DivineGrenade, 14=SpiritualOutburst, 15=Ascetic.
    pub fn apply_revelation_perks(&mut self, vocation_id: u8) {
        let perks: [u8; WHEEL_REVELATION_COUNT] = self.revelation_perks;

        // Stage bonus values: stage 1→4, stage 2→9, stage 3→20
        let stage_bonus = |stage: u8| -> i32 {
            match stage { 1 => 4, 2 => 9, 3 => 20, _ => 0 }
        };

        // Index 0: Gift of Life — handled separately (trigger_gift_of_life)

        // ── Knight (voc 4/8) ──
        if vocation_id == 4 || vocation_id == 8 {
            // 1: Combat Mastery — melee damage bonus
            if perks[1] > 0 {
                let bonus = stage_bonus(perks[1]);
                self.add_stat(WheelStat::Damage, bonus);
                self.add_stat(WheelStat::Melee, bonus / 2);
            }
            // 7: Executioner's Throw — ranged knight spell
            if perks[7] > 0 {
                let s = perks[7] as i32;
                self.add_spell_bonus("executioner's throw", WheelSpellBonus {
                    damage: s * 8, cooldown: -(s * 1000), critical_chance: s * 3,
                    ..Default::default()
                });
            }
            // 10: Avatar of Steel — defense avatar
            if perks[10] > 0 {
                let s = perks[10] as i32;
                self.add_spell_bonus("avatar of steel", WheelSpellBonus {
                    damage_reduction: s * 10, duration: s * 3000,
                    ..Default::default()
                });
                self.add_stat(WheelStat::Mitigation, s * 3);
            }
            // Knight extra spell perks
            if perks[1] > 0 { self.add_spell_bonus("exori gran", WheelSpellBonus { damage: perks[1] as i32 * 5, ..Default::default() }); }
            if perks[1] > 0 { self.add_spell_bonus("exori min", WheelSpellBonus { damage: perks[1] as i32 * 3, ..Default::default() }); }
            if perks[1] > 0 { self.add_spell_bonus("exori", WheelSpellBonus { damage: perks[1] as i32 * 4, cooldown: -(perks[1] as i32 * 200), ..Default::default() }); }
            if perks[7] > 0 { self.add_spell_bonus("exori mas", WheelSpellBonus { damage: perks[7] as i32 * 3, ..Default::default() }); }
            if perks[10] > 0 { self.add_spell_bonus("utito tempo", WheelSpellBonus { duration: perks[10] as i32 * 2000, ..Default::default() }); }
        }

        // ── Paladin (voc 3/7) ──
        if vocation_id == 3 || vocation_id == 7 {
            // 5: Divine Empowerment — holy area
            if perks[5] > 0 {
                let s = perks[5] as i32;
                self.add_spell_bonus("divine empowerment", WheelSpellBonus {
                    damage: s * 8, duration: s * 2000, ..Default::default()
                });
                self.add_stat(WheelStat::Healing, s * 2);
            }
            // 8: Avatar of Light — holy avatar
            if perks[8] > 0 {
                let s = perks[8] as i32;
                self.add_spell_bonus("avatar of light", WheelSpellBonus {
                    damage: s * 6, duration: s * 3000, ..Default::default()
                });
                self.add_stat(WheelStat::Distance, s * 2);
            }
            // 13: Divine Grenade — holy projectile (C++
            // `WheelRelevationPerk_t::DIVINE_GRENADE = 13`).
            if perks[13] > 0 {
                let s = perks[13] as i32;
                self.add_spell_bonus("divine grenade", WheelSpellBonus {
                    damage: s * 10, cooldown: -(s * 1000), critical_chance: s * 3,
                    ..Default::default()
                });
            }
            // Paladin extra spell perks
            if perks[5] > 0 { self.add_spell_bonus("exori san", WheelSpellBonus { damage: perks[5] as i32 * 5, ..Default::default() }); }
            if perks[5] > 0 { self.add_spell_bonus("exori con", WheelSpellBonus { damage: perks[5] as i32 * 5, ..Default::default() }); }
            if perks[13] > 0 { self.add_spell_bonus("exevo mas san", WheelSpellBonus { damage: perks[13] as i32 * 3, ..Default::default() }); }
            if perks[8] > 0 { self.add_spell_bonus("exura san", WheelSpellBonus { heal: perks[8] as i32 * 4, ..Default::default() }); }
        }

        // ── Sorcerer (voc 1/5) ──
        if vocation_id == 1 || vocation_id == 5 {
            // 3: Drain Body — mana drain
            if perks[3] > 0 {
                let s = perks[3] as i32;
                self.add_spell_bonus("drain body", WheelSpellBonus {
                    mana_leech: s * 5, life_leech: s * 3, ..Default::default()
                });
                self.add_stat(WheelStat::ManaLeech, s * 2);
            }
            // 4: Beam Mastery — great death beam
            if perks[4] > 0 {
                let s = perks[4] as i32;
                self.add_spell_bonus("great death beam", WheelSpellBonus {
                    damage: s * 10, cooldown: -(s * 1000), critical_damage: s * 5,
                    ..Default::default()
                });
            }
            // 11: Avatar of Storm — energy avatar
            if perks[11] > 0 {
                let s = perks[11] as i32;
                self.add_spell_bonus("avatar of storm", WheelSpellBonus {
                    damage: s * 8, duration: s * 3000, ..Default::default()
                });
                self.add_stat(WheelStat::Magic, s * 2);
            }
            // Sorcerer extra spell perks
            if perks[4] > 0 { self.add_spell_bonus("exori vis", WheelSpellBonus { damage: perks[4] as i32 * 5, ..Default::default() }); }
            if perks[4] > 0 { self.add_spell_bonus("exori gran vis", WheelSpellBonus { damage: perks[4] as i32 * 5, cooldown: -(perks[4] as i32 * 300), ..Default::default() }); }
            if perks[11] > 0 { self.add_spell_bonus("exori mort", WheelSpellBonus { damage: perks[11] as i32 * 4, ..Default::default() }); }
            if perks[3] > 0 { self.add_spell_bonus("exori flam", WheelSpellBonus { damage: perks[3] as i32 * 4, ..Default::default() }); }
            if perks[3] > 0 { self.add_spell_bonus("exevo gran mas vis", WheelSpellBonus { damage: perks[3] as i32 * 3, ..Default::default() }); }
        }

        // ── Druid (voc 2/6) ──
        if vocation_id == 2 || vocation_id == 6 {
            // 2: Blessing of the Grove — nature healing
            if perks[2] > 0 {
                let s = perks[2] as i32;
                self.add_stat(WheelStat::Healing, s * 5);
                self.add_stat(WheelStat::LifeLeech, s * 2);
            }
            // 6: Twin Burst — terra + ice
            if perks[6] > 0 {
                let s = perks[6] as i32;
                self.add_spell_bonus("terra burst", WheelSpellBonus {
                    damage: s * 8, cooldown: -(s * 1000), ..Default::default()
                });
                self.add_spell_bonus("ice burst", WheelSpellBonus {
                    damage: s * 8, cooldown: -(s * 1000), ..Default::default()
                });
            }
            // 9: Avatar of Nature — nature avatar
            if perks[9] > 0 {
                let s = perks[9] as i32;
                self.add_spell_bonus("avatar of nature", WheelSpellBonus {
                    heal: s * 8, duration: s * 3000, ..Default::default()
                });
                self.add_stat(WheelStat::Healing, s * 3);
            }
            // Druid extra spell perks
            if perks[2] > 0 { self.add_spell_bonus("exura gran", WheelSpellBonus { heal: perks[2] as i32 * 5, ..Default::default() }); }
            if perks[2] > 0 { self.add_spell_bonus("exura vita", WheelSpellBonus { heal: perks[2] as i32 * 5, mana_cost: -(perks[2] as i32 * 5), ..Default::default() }); }
            if perks[6] > 0 { self.add_spell_bonus("exori tera", WheelSpellBonus { damage: perks[6] as i32 * 4, ..Default::default() }); }
            if perks[6] > 0 { self.add_spell_bonus("exori frigo", WheelSpellBonus { damage: perks[6] as i32 * 4, ..Default::default() }); }
            if perks[9] > 0 { self.add_spell_bonus("exura sio", WheelSpellBonus { heal: perks[9] as i32 * 4, ..Default::default() }); }
            if perks[9] > 0 { self.add_spell_bonus("exevo gran mas tera", WheelSpellBonus { damage: perks[9] as i32 * 3, ..Default::default() }); }
        }
    }

    /// Legacy gem bonus path (Sessao <58 placeholder mapping).
    ///
    /// Kept for back-compat with any external Lua/test caller. New code
    /// should call [`PlayerWheel::process_active_gems`] which mirrors the
    /// C++ `PlayerWheel::processActiveGems` exactly: enforces vessel
    /// resonance gating, supports all 47 basic + 94 supreme modifier ids,
    /// and applies the proper grade multipliers (1.0/1.1/1.2/1.5).
    #[deprecated(note = "Use process_active_gems(vocation_id) — applies the full C++ modifier table")]
    pub fn apply_gem_bonuses(&mut self) {
        // Default to vocation 0 (no per-vocation health/mana/cap entries
        // will fire). Callers that want correct semantics must use
        // `process_active_gems(vocation_id)` instead.
        self.process_active_gems(0);
    }

    /// Apply gem modifiers, vessel-resonance gated (C++ `PlayerWheel::processActiveGems`).
    ///
    /// For each `active_gems[i]` (where i = affinity 0..=3):
    /// - If `vessel_resonances[i] >= 1`: apply `basic_modifier1` (any quality)
    /// - If `vessel_resonances[i] >= 2 && quality >= Regular`: apply `basic_modifier2`
    /// - If `vessel_resonances[i] >= 3 && quality >= Greater`: apply `supreme_modifier`
    ///
    /// The grade for each modifier is read from `basic_grades[mod_id]` /
    /// `supreme_grades[mod_id]` and converted via `gem_grade_multiplier`.
    pub fn process_active_gems(&mut self, vocation_id: u8) {
        let gems: Vec<(u8, u8, u8, u8, u8)> = self
            .active_gems
            .iter()
            .filter_map(|g| g.as_ref())
            .filter(|g| !g.uuid.is_empty())
            .map(|g| {
                (
                    g.affinity,
                    g.quality,
                    g.basic_modifier1,
                    g.basic_modifier2,
                    g.supreme_modifier,
                )
            })
            .collect();

        for (affinity, quality, mod1, mod2, supreme) in gems {
            let count = self
                .vessel_resonances
                .get(affinity as usize)
                .copied()
                .unwrap_or(0);

            if count >= 1 {
                if let Some(m) = WheelGemBasicModifier::from_u8(mod1) {
                    let grade = self.basic_grades.get(mod1 as usize).copied().unwrap_or(0);
                    self.apply_basic_modifier(m, grade, vocation_id);
                }
            }
            if count >= 2 && quality >= WheelGemQuality::Regular as u8 {
                if let Some(m) = WheelGemBasicModifier::from_u8(mod2) {
                    let grade = self.basic_grades.get(mod2 as usize).copied().unwrap_or(0);
                    self.apply_basic_modifier(m, grade, vocation_id);
                }
            }
            if count >= 3 && quality >= WheelGemQuality::Greater as u8 {
                if let Some(m) = WheelGemSupremeModifier::from_u8(supreme) {
                    let grade = self
                        .supreme_grades
                        .get(supreme as usize)
                        .copied()
                        .unwrap_or(0);
                    self.apply_supreme_modifier(m, grade, vocation_id);
                }
            }
        }
    }

    /// Apply a single basic modifier (resistance / stat). C++
    /// `WheelModifierContext::addStrategies(WheelGemBasicModifier_t, grade)`.
    fn apply_basic_modifier(
        &mut self,
        modifier: WheelGemBasicModifier,
        grade: u8,
        vocation_id: u8,
    ) {
        use WheelGemBasicModifier as M;
        let mult = gem_grade_multiplier(grade);
        // Helper for resistance value scaled by grade. C++ builds an i32
        // via implicit float→int truncation (e.g. `100 * gradeMultiplier`).
        let scaled = |base: i32| -> i32 { (base as f64 * mult) as i32 };
        // Combat indices match enums/combat.rs::CombatType discriminants.
        const PHYS: usize = 0; // PhysicalDamage
        const ENERGY: usize = 1;
        const EARTH: usize = 2;
        const FIRE: usize = 3;
        const LIFE_DRAIN: usize = 5;
        const MANA_DRAIN: usize = 6;
        const ICE: usize = 9;
        const HOLY: usize = 10;
        const DEATH: usize = 11;

        match modifier {
            // ── Single-element resistance ──
            M::GeneralPhysicalResistance => self.add_resistance(PHYS, scaled(100)),
            M::GeneralHolyResistance => self.add_resistance(HOLY, scaled(100)),
            M::GeneralDeathResistance => self.add_resistance(DEATH, scaled(100)),
            M::GeneralFireResistance => self.add_resistance(FIRE, scaled(200)),
            M::GeneralEarthResistance => self.add_resistance(EARTH, scaled(200)),
            M::GeneralIceResistance => self.add_resistance(ICE, scaled(200)),
            M::GeneralEnergyResistance => self.add_resistance(ENERGY, scaled(200)),

            // ── Holy/Death weakness pairs ──
            M::GeneralHolyResistanceDeathWeakness => {
                self.add_resistance(HOLY, scaled(150));
                self.add_resistance(DEATH, -100);
            }
            M::GeneralDeathResistanceHolyWeakness => {
                self.add_resistance(DEATH, scaled(150));
                self.add_resistance(HOLY, -100);
            }

            // ── Dual-resistance combos ──
            M::GeneralFireResistanceEarthResistance => {
                self.add_resistance(FIRE, scaled(100));
                self.add_resistance(EARTH, scaled(100));
            }
            M::GeneralFireResistanceIceResistance => {
                self.add_resistance(FIRE, scaled(100));
                self.add_resistance(ICE, scaled(100));
            }
            M::GeneralFireResistanceEnergyResistance => {
                self.add_resistance(FIRE, scaled(100));
                self.add_resistance(ENERGY, scaled(100));
            }
            M::GeneralEarthResistanceIceResistance => {
                self.add_resistance(EARTH, scaled(100));
                self.add_resistance(ICE, scaled(100));
            }
            M::GeneralEarthResistanceEnergyResistance => {
                self.add_resistance(EARTH, scaled(100));
                self.add_resistance(ENERGY, scaled(100));
            }
            M::GeneralIceResistanceEnergyResistance => {
                self.add_resistance(ICE, scaled(100));
                self.add_resistance(ENERGY, scaled(100));
            }

            // ── Single-element strong resistance + weakness pairs ──
            M::GeneralFireResistanceEarthWeakness => {
                self.add_resistance(FIRE, scaled(300));
                self.add_resistance(EARTH, -200);
            }
            M::GeneralFireResistanceIceWeakness => {
                self.add_resistance(FIRE, scaled(300));
                self.add_resistance(ICE, -200);
            }
            M::GeneralFireResistanceEnergyWeakness => {
                self.add_resistance(FIRE, scaled(300));
                self.add_resistance(ENERGY, -200);
            }
            M::GeneralEarthResistanceFireWeakness => {
                self.add_resistance(EARTH, scaled(300));
                self.add_resistance(FIRE, -200);
            }
            M::GeneralEarthResistanceIceWeakness => {
                self.add_resistance(EARTH, scaled(300));
                self.add_resistance(ICE, -200);
            }
            M::GeneralEarthResistanceEnergyWeakness => {
                self.add_resistance(EARTH, scaled(300));
                self.add_resistance(ENERGY, -200);
            }
            M::GeneralIceResistanceEarthWeakness => {
                self.add_resistance(ICE, scaled(300));
                self.add_resistance(EARTH, -200);
            }
            M::GeneralIceResistanceFireWeakness => {
                self.add_resistance(ICE, scaled(300));
                self.add_resistance(FIRE, -200);
            }
            M::GeneralIceResistanceEnergyWeakness => {
                self.add_resistance(ICE, scaled(300));
                self.add_resistance(ENERGY, -200);
            }
            M::GeneralEnergyResistanceEarthWeakness => {
                self.add_resistance(ENERGY, scaled(300));
                self.add_resistance(EARTH, -200);
            }
            M::GeneralEnergyResistanceIceWeakness => {
                self.add_resistance(ENERGY, scaled(300));
                self.add_resistance(ICE, -200);
            }
            M::GeneralEnergyResistanceFireWeakness => {
                self.add_resistance(ENERGY, scaled(300));
                self.add_resistance(FIRE, -200);
            }

            // ── Drain resistances ──
            M::GeneralManaDrainResistance => self.add_resistance(MANA_DRAIN, scaled(300)),
            M::GeneralLifeDrainResistance => self.add_resistance(LIFE_DRAIN, scaled(300)),
            M::GeneralManaDrainResistanceLifeDrainResistance => {
                self.add_resistance(MANA_DRAIN, scaled(150));
                self.add_resistance(LIFE_DRAIN, scaled(150));
            }

            // ── Mitigation ──
            // C++ adds `500 * gradeMultiplier` to WheelStat_t::MITIGATION
            // (an integer skill-style stat), not the float multiplier.
            M::GeneralMitigationMultiplier => {
                self.add_stat(WheelStat::Mitigation, scaled(500));
            }

            // ── Vocation-specific health ──
            M::VocationHealth => {
                let base = WheelGemUtils::get_health_value(vocation_id, modifier);
                self.add_stat(WheelStat::Health, scaled(base));
            }

            // ── Mana + secondary resistance ──
            M::VocationManaFireResistance => {
                let base = WheelGemUtils::get_mana_value(vocation_id, modifier);
                self.add_stat(WheelStat::Mana, scaled(base));
                self.add_resistance(FIRE, scaled(100));
            }
            M::VocationManaEnergyResistance => {
                let base = WheelGemUtils::get_mana_value(vocation_id, modifier);
                self.add_stat(WheelStat::Mana, scaled(base));
                self.add_resistance(ENERGY, scaled(100));
            }
            M::VocationManaEarthResistance => {
                let base = WheelGemUtils::get_mana_value(vocation_id, modifier);
                self.add_stat(WheelStat::Mana, scaled(base));
                self.add_resistance(EARTH, scaled(100));
            }
            M::VocationManaIceResistance => {
                let base = WheelGemUtils::get_mana_value(vocation_id, modifier);
                self.add_stat(WheelStat::Mana, scaled(base));
                self.add_resistance(ICE, scaled(100));
            }
            M::VocationMana => {
                let base = WheelGemUtils::get_mana_value(vocation_id, modifier);
                self.add_stat(WheelStat::Mana, scaled(base));
            }

            // ── Health + secondary resistance ──
            M::VocationHealthFireResistance => {
                let base = WheelGemUtils::get_health_value(vocation_id, modifier);
                self.add_stat(WheelStat::Health, scaled(base));
                self.add_resistance(FIRE, scaled(100));
            }
            M::VocationHealthEnergyResistance => {
                let base = WheelGemUtils::get_health_value(vocation_id, modifier);
                self.add_stat(WheelStat::Health, scaled(base));
                self.add_resistance(ENERGY, scaled(100));
            }
            M::VocationHealthEarthResistance => {
                let base = WheelGemUtils::get_health_value(vocation_id, modifier);
                self.add_stat(WheelStat::Health, scaled(base));
                self.add_resistance(EARTH, scaled(100));
            }
            M::VocationHealthIceResistance => {
                let base = WheelGemUtils::get_health_value(vocation_id, modifier);
                self.add_stat(WheelStat::Health, scaled(base));
                self.add_resistance(ICE, scaled(100));
            }

            // ── Mixed: HP + mana + capacity ──
            M::VocationMixed => {
                let h = WheelGemUtils::get_health_value(vocation_id, modifier);
                let m = WheelGemUtils::get_mana_value(vocation_id, modifier);
                let c = WheelGemUtils::get_capacity_value(vocation_id, modifier);
                self.add_stat(WheelStat::Health, scaled(h));
                self.add_stat(WheelStat::Mana, scaled(m));
                self.add_stat(WheelStat::Capacity, scaled(c));
            }
            // C++ Mixed2 is referenced only by health + capacity tables; the
            // strategy emits a `Vocation_Mixed2` case using the same shape
            // as `Vocation_Mixed` minus mana. Defensive: emit health+cap.
            M::VocationMixed2 => {
                let h = WheelGemUtils::get_health_value(vocation_id, modifier);
                let c = WheelGemUtils::get_capacity_value(vocation_id, modifier);
                self.add_stat(WheelStat::Health, scaled(h));
                self.add_stat(WheelStat::Capacity, scaled(c));
            }

            // ── Capacity + secondary resistance ──
            M::VocationCapacityFireResistance => {
                let base = WheelGemUtils::get_capacity_value(vocation_id, modifier);
                self.add_stat(WheelStat::Capacity, scaled(base));
                self.add_resistance(FIRE, scaled(100));
            }
            M::VocationCapacityEnergyResistance => {
                let base = WheelGemUtils::get_capacity_value(vocation_id, modifier);
                self.add_stat(WheelStat::Capacity, scaled(base));
                self.add_resistance(ENERGY, scaled(100));
            }
            M::VocationCapacityEarthResistance => {
                let base = WheelGemUtils::get_capacity_value(vocation_id, modifier);
                self.add_stat(WheelStat::Capacity, scaled(base));
                self.add_resistance(EARTH, scaled(100));
            }
            M::VocationCapacityIceResistance => {
                let base = WheelGemUtils::get_capacity_value(vocation_id, modifier);
                self.add_stat(WheelStat::Capacity, scaled(base));
                self.add_resistance(ICE, scaled(100));
            }
            M::VocationCapacity => {
                let base = WheelGemUtils::get_capacity_value(vocation_id, modifier);
                self.add_stat(WheelStat::Capacity, scaled(base));
            }
        }
    }

    /// Apply a single supreme modifier (revelation bonus / spell perk).
    /// C++ `WheelModifierContext::addStrategies(WheelGemSupremeModifier_t, grade)`.
    fn apply_supreme_modifier(
        &mut self,
        modifier: WheelGemSupremeModifier,
        grade: u8,
        _vocation_id: u8,
    ) {
        use WheelGemSupremeModifier as S;
        let mult = gem_grade_multiplier(grade);
        // Stat scaler for integer base * grade multiplier.
        let scaled = |base: i32| -> i32 { (base as f64 * mult) as i32 };
        // Float-base scaler for `bonus` fields where C++ uses `5 * gradeMultiplier`.
        let scaledf = |base: f64| -> i32 { (base * mult) as i32 };
        // Cooldown reduction is in milliseconds. Grade-flat momentum bonus
        // matches C++ `momentum += grade < 3 ? 0.33 * grade : 1`.
        let momentum_bonus = |g: u8| -> f64 {
            if g < 3 { 0.33 * g as f64 } else { 1.0 }
        };
        // Pre-built helpers for spell bonuses below.
        let damage_bonus = |dmg: i32| WheelSpellBonus { damage: dmg, ..Default::default() };
        let crit_bonus = |c: i32| WheelSpellBonus { critical_damage: c, ..Default::default() };
        let heal_bonus = |h: i32| WheelSpellBonus { heal: h, ..Default::default() };
        let cd_bonus = |cd_ms: i32| WheelSpellBonus { cooldown: -cd_ms, ..Default::default() };

        match modifier {
            // ── General supremes ──
            S::GeneralDodge => self.add_stat(WheelStat::Dodge, scaled(28)),
            S::GeneralLifeLeech => self.add_stat(WheelStat::LifeLeech, scaled(200)),
            S::GeneralManaLeech => self.add_stat(WheelStat::ManaLeech, scaled(80)),
            S::GeneralCriticalDamage => self.add_stat(WheelStat::CriticalDamage, scaled(200)),
            S::GeneralRevelationMasteryGiftOfLife => {
                let v = scaled(150);
                self.bonus_revelation_points[WheelGemAffinity::Green as usize] =
                    self.bonus_revelation_points[WheelGemAffinity::Green as usize]
                        .saturating_add(v as u16);
            }
            S::SorcererDruidUltimateHealing => {
                self.add_spell_bonus("ultimate healing", heal_bonus(scaledf(5.0)))
            }

            // ── Knight revelation masteries ──
            S::KnightRevelationMasteryExecutionersThrow
            | S::PaladinRevelationMasteryDivineGrenade
            | S::DruidRevelationMasteryBlessingOfTheGrove
            | S::SorcererRevelationMasteryBeamMastery
            | S::MonkRevelationMasterySpiritualBurst => {
                let v = scaled(150);
                self.bonus_revelation_points[WheelGemAffinity::Red as usize] =
                    self.bonus_revelation_points[WheelGemAffinity::Red as usize]
                        .saturating_add(v as u16);
            }
            S::KnightRevelationMasteryAvatarOfSteel
            | S::PaladinRevelationMasteryAvatarOfLight
            | S::DruidRevelationMasteryAvatarOfNature
            | S::SorcererRevelationMasteryAvatarOfStorm
            | S::MonkRevelationMasteryAvatarOfBalance => {
                let v = scaled(150);
                self.bonus_revelation_points[WheelGemAffinity::Purple as usize] =
                    self.bonus_revelation_points[WheelGemAffinity::Purple as usize]
                        .saturating_add(v as u16);
            }
            S::KnightRevelationMasteryCombatMastery
            | S::PaladinRevelationMasteryDivineEmpowerment
            | S::DruidRevelationMasteryTwinBursts
            | S::SorcererRevelationMasteryDrainBody
            | S::MonkRevelationMasteryAscetic => {
                let v = scaled(150);
                self.bonus_revelation_points[WheelGemAffinity::Blue as usize] =
                    self.bonus_revelation_points[WheelGemAffinity::Blue as usize]
                        .saturating_add(v as u16);
            }

            // ── Knight cooldowns + momentum ──
            S::KnightAvatarOfSteelCooldown => {
                self.add_spell_bonus("avatar of steel", cd_bonus(900 * 1000));
                self.momentum += momentum_bonus(grade);
            }
            S::KnightExecutionersThrowCooldown => {
                self.add_spell_bonus("executioner's throw", cd_bonus(2 * 1000));
                self.momentum += momentum_bonus(grade);
            }
            S::KnightExecutionersThrowDamageIncrease => {
                self.add_spell_bonus("executioner's throw", damage_bonus(scaledf(6.0)))
            }
            S::KnightExecutionersThrowCriticalExtraDamage => {
                self.add_spell_bonus("executioner's throw", crit_bonus(scaledf(12.0)))
            }
            S::KnightFierceBerserkDamageIncrease => {
                self.add_spell_bonus("fierce berserk", damage_bonus(scaledf(5.0)))
            }
            S::KnightFierceBerserkCriticalExtraDamage => {
                self.add_spell_bonus("fierce berserk", crit_bonus(scaledf(8.0)))
            }
            S::KnightBerserkDamageIncrease => {
                self.add_spell_bonus("berserk", damage_bonus(scaledf(5.0)))
            }
            S::KnightBerserkCriticalExtraDamage => {
                self.add_spell_bonus("berserk", crit_bonus(scaledf(12.0)))
            }
            S::KnightFrontSweepDamageIncrease => {
                self.add_spell_bonus("front sweep", damage_bonus(scaledf(8.0)))
            }
            S::KnightFrontSweepCriticalExtraDamage => {
                self.add_spell_bonus("front sweep", crit_bonus(scaledf(12.0)))
            }
            S::KnightGroundshakerDamageIncrease => {
                // C++ uses `std::round(6.5 * gradeMultiplier)`.
                let v = (6.5 * mult).round() as i32;
                self.add_spell_bonus("groundshaker", damage_bonus(v))
            }
            S::KnightGroundshakerCriticalExtraDamage => {
                self.add_spell_bonus("groundshaker", crit_bonus(scaledf(12.0)))
            }
            S::KnightAnnihilationDamageIncrease => {
                self.add_spell_bonus("annihilation", damage_bonus(scaledf(12.0)))
            }
            S::KnightAnnihilationCriticalExtraDamage => {
                self.add_spell_bonus("annihilation", crit_bonus(scaledf(15.0)))
            }
            S::KnightFairWoundCleansingHealingIncrease => {
                self.add_spell_bonus("fair wound cleansing", heal_bonus(scaledf(10.0)))
            }

            // ── Paladin ──
            S::PaladinAvatarOfLightCooldown => {
                self.add_spell_bonus("avatar of light", cd_bonus(900 * 1000));
                self.momentum += momentum_bonus(grade);
            }
            S::PaladinDivineDazzleCooldown => {
                self.add_spell_bonus("divine dazzle", cd_bonus(4 * 1000));
                self.momentum += momentum_bonus(grade);
            }
            S::PaladinDivineGrenadeDamageIncrease => {
                self.add_spell_bonus("divine grenade", damage_bonus(scaledf(6.0)))
            }
            S::PaladinDivineGrenadeCriticalExtraDamage => {
                self.add_spell_bonus("divine grenade", crit_bonus(scaledf(12.0)))
            }
            S::PaladinDivineCalderaDamageIncrease => {
                self.add_spell_bonus("divine caldera", damage_bonus(scaledf(5.0)))
            }
            S::PaladinDivineCalderaCriticalExtraDamage => {
                self.add_spell_bonus("divine caldera", crit_bonus(scaledf(12.0)))
            }
            S::PaladinDivineMissileDamageIncrease => {
                self.add_spell_bonus("divine missile", damage_bonus(scaledf(8.0)))
            }
            S::PaladinDivineMissileCriticalExtraDamage => {
                self.add_spell_bonus("divine missile", crit_bonus(scaledf(12.0)))
            }
            S::PaladinEtherealSpearDamageIncrease => {
                self.add_spell_bonus("ethereal spear", damage_bonus(scaledf(10.0)))
            }
            S::PaladinEtherealSpearCriticalExtraDamage => {
                self.add_spell_bonus("ethereal spear", crit_bonus(scaledf(15.0)))
            }
            S::PaladinStrongEtherealSpearDamageIncrease => {
                self.add_spell_bonus("strong ethereal spear", damage_bonus(scaledf(8.0)))
            }
            S::PaladinStrongEtherealSpearCriticalExtraDamage => {
                self.add_spell_bonus("strong ethereal spear", crit_bonus(scaledf(12.0)))
            }
            S::PaladinDivineEmpowermentCooldown => {
                self.add_spell_bonus("divine empowerment", cd_bonus(6 * 1000));
                self.momentum += momentum_bonus(grade);
            }
            S::PaladinDivineGrenadeCooldown => {
                self.add_spell_bonus("divine grenade", cd_bonus(2 * 1000));
                self.momentum += momentum_bonus(grade);
            }
            S::PaladinSalvationHealingIncrease => {
                self.add_spell_bonus("salvation", heal_bonus(scaledf(6.0)))
            }

            // ── Sorcerer ──
            S::SorcererAvatarOfStormCooldown => {
                self.add_spell_bonus("avatar of storm", cd_bonus(900 * 1000));
                self.momentum += momentum_bonus(grade);
            }
            S::SorcererEnergyWaveCooldown => {
                self.add_spell_bonus("energy wave", cd_bonus(1000));
                self.momentum += momentum_bonus(grade);
            }
            S::SorcererGreatDeathBeamDamageIncrease => {
                self.add_spell_bonus("great death beam", damage_bonus(scaledf(10.0)))
            }
            S::SorcererGreatDeathBeamCriticalExtraDamage => {
                self.add_spell_bonus("great death beam", crit_bonus(scaledf(15.0)))
            }
            S::SorcererHellsCoreDamageIncrease => {
                self.add_spell_bonus("hell's core", damage_bonus(scaledf(8.0)))
            }
            S::SorcererHellsCoreCriticalExtraDamage => {
                self.add_spell_bonus("hell's core", crit_bonus(scaledf(12.0)))
            }
            S::SorcererEnergyWaveDamageIncrease => {
                self.add_spell_bonus("energy wave", damage_bonus(scaledf(5.0)))
            }
            S::SorcererEnergyWaveCriticalExtraDamage => {
                self.add_spell_bonus("energy wave", crit_bonus(scaledf(12.0)))
            }
            S::SorcererGreatFireWaveDamageIncrease => {
                self.add_spell_bonus("great fire wave", damage_bonus(scaledf(5.0)))
            }
            S::SorcererGreatFireWaveCriticalExtraDamage => {
                self.add_spell_bonus("great fire wave", crit_bonus(scaledf(8.0)))
            }
            S::SorcererRageOfTheSkiesDamageIncrease => {
                self.add_spell_bonus("rage of the skies", damage_bonus(scaledf(8.0)))
            }
            S::SorcererRageOfTheSkiesCriticalExtraDamage => {
                self.add_spell_bonus("rage of the skies", crit_bonus(scaledf(12.0)))
            }
            S::SorcererGreatEnergyBeamDamageIncrease => {
                self.add_spell_bonus("great energy beam", damage_bonus(scaledf(10.0)))
            }
            S::SorcererGreatEnergyBeamCriticalExtraDamage => {
                self.add_spell_bonus("great energy beam", crit_bonus(scaledf(15.0)))
            }

            // ── Druid ──
            S::DruidAvatarOfNatureCooldown => {
                self.add_spell_bonus("avatar of nature", cd_bonus(900 * 1000));
                self.momentum += momentum_bonus(grade);
            }
            S::DruidNaturesEmbraceCooldown => {
                self.add_spell_bonus("nature's embrace", cd_bonus(5 * 1000));
                self.momentum += momentum_bonus(grade);
            }
            S::DruidTerraBurstDamageIncrease => {
                self.add_spell_bonus("terra burst", damage_bonus(scaledf(7.0)))
            }
            S::DruidTerraBurstCriticalExtraDamage => {
                self.add_spell_bonus("terra burst", crit_bonus(scaledf(12.0)))
            }
            S::DruidIceBurstDamageIncrease => {
                self.add_spell_bonus("ice burst", damage_bonus(scaledf(7.0)))
            }
            S::DruidIceBurstCriticalExtraDamage => {
                self.add_spell_bonus("ice burst", crit_bonus(scaledf(12.0)))
            }
            S::DruidEternalWinterDamageIncrease => {
                self.add_spell_bonus("eternal winter", damage_bonus(scaledf(8.0)))
            }
            S::DruidEternalWinterCriticalExtraDamage => {
                self.add_spell_bonus("eternal winter", crit_bonus(scaledf(12.0)))
            }
            S::DruidTerraWaveDamageIncrease => {
                self.add_spell_bonus("terra wave", damage_bonus(scaledf(5.0)))
            }
            S::DruidTerraWaveCriticalExtraDamage => {
                self.add_spell_bonus("terra wave", crit_bonus(scaledf(12.0)))
            }
            S::DruidStrongIceWaveDamageIncrease => {
                self.add_spell_bonus("strong ice wave", damage_bonus(scaledf(8.0)))
            }
            S::DruidStrongIceWaveCriticalExtraDamage => {
                self.add_spell_bonus("strong ice wave", crit_bonus(scaledf(15.0)))
            }
            S::DruidHealFriendHealingIncrease => {
                self.add_spell_bonus("heal friend", heal_bonus(scaledf(5.0)))
            }
            S::DruidMassHealingHealingIncrease => {
                self.add_spell_bonus("mass healing", heal_bonus(scaledf(5.0)))
            }

            // ── Monk ──
            S::MonkAvatarOfBalanceCooldown => {
                self.add_spell_bonus("avatar of balance", cd_bonus(900 * 1000));
                self.momentum += momentum_bonus(grade);
            }
            S::MonkSpiritMendHealingIncreased => {
                self.add_spell_bonus("spirit mend", heal_bonus(scaledf(6.0)))
            }
            S::MonkSpiritualOutburstDamageIncrease => {
                self.add_spell_bonus("spiritual outburst", damage_bonus(scaledf(5.0)))
            }
            S::MonkSpiritualOutburstCriticalExtraDamage => {
                self.add_spell_bonus("spiritual outburst", crit_bonus(scaledf(8.0)))
            }
            S::MonkForcefulUppercutDamageIncrease => {
                self.add_spell_bonus("forceful uppercut", damage_bonus(scaledf(10.0)))
            }
            S::MonkForcefulUppercutCriticalExtraDamage => {
                self.add_spell_bonus("forceful uppercut", crit_bonus(scaledf(8.0)))
            }
            S::MonkFlurryOfBlowsDamageIncrease => {
                self.add_spell_bonus("flurry of blows", damage_bonus(scaledf(6.5)))
            }
            S::MonkFlurryOfBlowsCriticalExtraDamage => {
                self.add_spell_bonus("flurry of blows", crit_bonus(scaledf(8.0)))
            }
            S::MonkGreaterFlurryOfBlowsDamageIncrease => {
                self.add_spell_bonus("greater flurry of blows", damage_bonus(scaledf(5.0)))
            }
            S::MonkGreaterFlurryOfBlowsCriticalExtraDamage => {
                self.add_spell_bonus("greater flurry of blows", crit_bonus(scaledf(8.0)))
            }
            S::MonkSweepingTakedownDamageIncrease => {
                self.add_spell_bonus("sweeping takedown", damage_bonus(scaledf(5.0)))
            }
            S::MonkSweepingTakedownCriticalExtraDamage => {
                self.add_spell_bonus("sweeping takedown", crit_bonus(scaledf(8.0)))
            }
            S::MonkFocusSerenityCooldown => {
                self.add_spell_bonus("focus serenity", cd_bonus(300 * 1000));
                self.momentum += momentum_bonus(grade);
            }
            S::MonkFocusHarmonyCooldown => {
                self.add_spell_bonus("focus harmony", cd_bonus(30 * 1000));
                self.momentum += momentum_bonus(grade);
            }
            S::MonkMassSpiritMendHealingIncrease => {
                self.add_spell_bonus("mass spirit mend", heal_bonus(scaledf(5.0)))
            }
        }
    }
}

/// Spell boost types (C++ WheelSpellBoost_t).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WheelSpellBoostType {
    Cooldown,
    ManaCost,
    SecondaryGroupCooldown,
    CriticalChance,
    CriticalDamage,
    Damage,
    DamageReduction,
    Heal,
    LifeLeech,
    ManaLeech,
}

/// Conditional major stats (C++ WheelMajor_t).
/// These are re-computed on-think based on nearby creatures, weapon, stance, etc.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum WheelMajor {
    Melee = 0,
    Distance = 1,
    Shield = 2,
    Magic = 3,
    HolyResistance = 4,
    CriticalDmg = 5,
    PhysicalDmg = 6,
    HolyDmg = 7,
    CriticalDmg2 = 8,
    Defense = 9,
    Damage = 10,
}

/// Conviction perks (C++ WheelConvictionPerk_t).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum WheelConvictionPerk {
    BattleInstinct = 0,
    BattleHealing = 1,
    PositionalTactics = 2,
    BallisticMastery = 3,
    HealingLink = 4,
    RunicMastery = 5,
    FocusMastery = 6,
    Sanctuary = 7,
    GuidingPresence = 8,
}

/// On-think timers (C++ WheelOnThink_t).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum WheelOnThink {
    BattleInstinct = 0,
    PositionalTactics = 1,
    BallisticMastery = 2,
    CombatMastery = 3,
    FocusMastery = 4,
    GiftOfLife = 5,
    DivineEmpowerment = 6,
    AvatarSpell = 7,
    AvatarForge = 8,
}

/// Avatar skills queried during combat (C++ WheelAvatarSkill_t).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum WheelAvatarSkill {
    None = 0,
    DamageReduction = 1,
    CriticalChance = 2,
    CriticalDamage = 3,
}

/// Revelation perks (C++ WheelRelevationPerk_t). Index-safe enum.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum WheelRevelationPerk {
    GiftOfLife = 0,
    CombatMastery = 1,
    BlessingOfTheGrove = 2,
    DrainBody = 3,
    BeamMastery = 4,
    DivineEmpowerment = 5,
    TwinBurst = 6,
    ExecutionersThrow = 7,
    AvatarOfLight = 8,
    AvatarOfNature = 9,
    AvatarOfSteel = 10,
    AvatarOfStorm = 11,
    AvatarOfBalance = 12,
    DivineGrenade = 13,
    SpiritualOutburst = 14,
    Ascetic = 15,
}

/// Leech skill passed to `check_drain_body_leech`. Mirrors C++ `skills_t`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeechSkill {
    LifeLeechAmount,
    ManaLeechAmount,
}

/// Ammo type for ballistic mastery. Mirrors C++ Ammo_t enum.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AmmoType {
    None,
    Arrow,
    Bolt,
}

// ═══════════════════════════════════════════════════════════════
// Slot configuration — max points and dependencies
// Maps to C++ canPlayerSelectPointOnSlot() validation logic
// ═══════════════════════════════════════════════════════════════

/// Max points that can be allocated to a slot.
/// C++: outer ring (200), second ring (150), third ring (100), inner ring (75), center (50).
fn slot_max_points(slot: u8) -> u16 {
    match slot {
        // Outer ring: 200 points max
        1 | 6 | 31 | 36 => 200,
        // Second ring: 150 points max
        2 | 5 | 7 | 12 | 25 | 30 | 32 | 35 => 150,
        // Third ring: 100 points max
        3 | 4 | 8 | 11 | 13 | 18 | 19 | 24 | 26 | 29 | 33 | 34 => 100,
        // Inner ring: 75 points max
        9 | 10 | 14 | 17 | 20 | 23 | 27 | 28 => 75,
        // Center: 50 points max
        15 | 16 | 21 | 22 => 50,
        _ => 0,
    }
}

/// Dependencies: list of (required_slot, min_points) that must be met before allocating.
/// Simplified model: inner slots depend on adjacent outer slots.
/// C++ has a full dependency graph; this is the essential structure.
fn slot_dependencies(slot: u8) -> Vec<(u8, u16)> {
    match slot {
        // Center slots depend on adjacent inner slots having some points
        15 => vec![(14, 1), (9, 1)],
        16 => vec![(10, 1), (17, 1)],
        21 => vec![(20, 1), (27, 1)],
        22 => vec![(23, 1), (28, 1)],
        // Inner slots depend on mid ring
        9 => vec![(8, 1)],
        10 => vec![(11, 1)],
        14 => vec![(13, 1)],
        17 => vec![(18, 1)],
        20 => vec![(19, 1)],
        23 => vec![(24, 1)],
        27 => vec![(26, 1)],
        28 => vec![(29, 1)],
        // Mid ring depends on outer ring
        8 => vec![(7, 1)],
        11 => vec![(12, 1)],
        13 => vec![(7, 1)],
        18 => vec![(12, 1)],
        19 => vec![(25, 1)],
        24 => vec![(30, 1)],
        26 => vec![(25, 1)],
        29 => vec![(30, 1)],
        // Second ring depends on outer
        7 => vec![(1, 1)],
        12 => vec![(6, 1)],
        25 => vec![(31, 1)],
        30 => vec![(36, 1)],
        // Outer ring (200 slots) and third ring: no dependencies
        _ => vec![],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_wheel_points() {
        let wheel = PlayerWheel::default();
        assert_eq!(wheel.get_wheel_points(50), 0);
        assert_eq!(wheel.get_wheel_points(51), 1);
        assert_eq!(wheel.get_wheel_points(100), 50);
        assert_eq!(wheel.get_wheel_points(500), 450);
    }

    #[test]
    fn test_unused_points() {
        let mut wheel = PlayerWheel::default();
        wheel.set_slot_points(1, 50);
        wheel.set_slot_points(6, 30);
        assert_eq!(wheel.total_spent_points(), 80);
        assert_eq!(wheel.get_unused_points(200), 150 - 80);
    }

    #[test]
    fn test_spell_bonus() {
        let mut wheel = PlayerWheel::default();
        wheel.add_spell_bonus(
            "exori gran",
            WheelSpellBonus {
                damage: 15,
                cooldown: -500,
                ..Default::default()
            },
        );
        assert_eq!(
            wheel.get_spell_bonus("exori gran", WheelSpellBoostType::Damage),
            15
        );
        assert_eq!(
            wheel.get_spell_bonus("exori gran", WheelSpellBoostType::Cooldown),
            -500
        );
        assert_eq!(
            wheel.get_spell_bonus("other spell", WheelSpellBoostType::Damage),
            0
        );
    }

    #[test]
    fn test_gift_of_life() {
        let mut wheel = PlayerWheel::default();
        wheel.revelation_perks[0] = 2; // stage 2
        assert!(wheel.has_gift_of_life(0));
        let heal = wheel.trigger_gift_of_life(1000, 0);
        assert_eq!(heal, 250); // 25% of 1000
        assert!(!wheel.has_gift_of_life(0)); // on cooldown
        assert!(wheel.has_gift_of_life(20 * 60 * 1000)); // after 20 min
    }

    #[test]
    fn test_mitigation() {
        let wheel = PlayerWheel::default();
        let mit = wheel.calculate_mitigation(100, 50, 2, 1.0, 1.0, 0.5, true, false, false, false);
        assert!(mit > 0.0);
    }

    #[test]
    fn test_check_battle_instinct() {
        let mut wheel = PlayerWheel::default();
        // <5 adjacent → no bonus
        assert!(!wheel.check_battle_instinct(3, 0));
        assert_eq!(wheel.get_major_stat(WheelMajor::Melee as usize), 0);
        // 7 adjacent → 3 bonus units (7-4)
        assert!(wheel.check_battle_instinct(7, 0));
        assert_eq!(wheel.get_major_stat(WheelMajor::Melee as usize), 3);
        assert_eq!(wheel.get_major_stat(WheelMajor::Shield as usize), 18);
        // Drop back to 0 → reset
        assert!(wheel.check_battle_instinct(0, 0));
        assert_eq!(wheel.get_major_stat(WheelMajor::Melee as usize), 0);
    }

    #[test]
    fn test_check_positional_tactics_alone() {
        let mut wheel = PlayerWheel::default();
        // Alone → distance +3
        assert!(wheel.check_positional_tactics(0, 0));
        assert_eq!(wheel.get_major_stat(WheelMajor::Distance as usize), 3);
        assert_eq!(wheel.get_specialized_magic(10), 0); // holy
        assert_eq!(wheel.get_specialized_magic(7), 0); // healing
        // Monster nearby → holy/heal +3, distance 0
        assert!(wheel.check_positional_tactics(1, 0));
        assert_eq!(wheel.get_major_stat(WheelMajor::Distance as usize), 0);
        assert_eq!(wheel.get_specialized_magic(10), 3);
        assert_eq!(wheel.get_specialized_magic(7), 3);
    }

    #[test]
    fn test_check_ballistic_mastery() {
        let mut wheel = PlayerWheel::default();
        assert!(wheel.check_ballistic_mastery(AmmoType::Bolt, 0));
        assert_eq!(wheel.get_major_stat(WheelMajor::CriticalDmg as usize), 1000);
        assert_eq!(wheel.get_major_stat(WheelMajor::PhysicalDmg as usize), 0);

        assert!(wheel.check_ballistic_mastery(AmmoType::Arrow, 0));
        assert_eq!(wheel.get_major_stat(WheelMajor::CriticalDmg as usize), 0);
        assert_eq!(wheel.get_major_stat(WheelMajor::PhysicalDmg as usize), 2);
        assert_eq!(wheel.get_major_stat(WheelMajor::HolyDmg as usize), 2);

        assert!(wheel.check_ballistic_mastery(AmmoType::None, 0));
        assert_eq!(wheel.get_major_stat(WheelMajor::PhysicalDmg as usize), 0);
    }

    #[test]
    fn test_check_combat_mastery() {
        let mut wheel = PlayerWheel::default();
        wheel.set_revelation_perk(WheelRevelationPerk::CombatMastery as usize, 3);
        // Two-hand → crit dmg 1200
        assert!(wheel.check_combat_mastery(true, 0));
        assert_eq!(wheel.get_major_stat(WheelMajor::CriticalDmg2 as usize), 1200);
        // One-hand → defense 30, crit 0
        assert!(wheel.check_combat_mastery(false, 0));
        assert_eq!(wheel.get_major_stat(WheelMajor::CriticalDmg2 as usize), 0);
        assert_eq!(wheel.get_major_stat(WheelMajor::Defense as usize), 30);
    }

    #[test]
    fn test_check_executioners_throw() {
        let mut wheel = PlayerWheel::default();
        wheel.set_revelation_perk(WheelRevelationPerk::ExecutionersThrow as usize, 2);
        // Healthy target → 0
        assert_eq!(wheel.check_executioners_throw(false, 50), 0);
        // Low HP → 125
        assert_eq!(wheel.check_executioners_throw(false, 25), 125);
        // Self → 0
        assert_eq!(wheel.check_executioners_throw(true, 10), 0);
    }

    #[test]
    fn test_check_blessing_grove_tiers() {
        let mut wheel = PlayerWheel::default();
        wheel.set_revelation_perk(WheelRevelationPerk::BlessingOfTheGrove as usize, 3);
        assert_eq!(wheel.check_blessing_grove_healing(false, 25), 24);
        assert_eq!(wheel.check_blessing_grove_healing(false, 55), 12);
        assert_eq!(wheel.check_blessing_grove_healing(false, 80), 0);
    }

    #[test]
    fn test_check_twin_burst_healthy_only() {
        let mut wheel = PlayerWheel::default();
        wheel.set_revelation_perk(WheelRevelationPerk::TwinBurst as usize, 3);
        assert_eq!(wheel.check_twin_burst(false, 70), 60);
        assert_eq!(wheel.check_twin_burst(false, 50), 0);
    }

    #[test]
    fn test_check_beam_mastery() {
        let mut wheel = PlayerWheel::default();
        assert_eq!(wheel.check_beam_mastery_damage(), 0);
        wheel.set_revelation_perk(WheelRevelationPerk::BeamMastery as usize, 2);
        assert_eq!(wheel.check_beam_mastery_damage(), 12);
    }

    #[test]
    fn test_check_drain_body_leech() {
        let wheel = PlayerWheel::default();
        // No debuff → 0
        assert_eq!(
            wheel.check_drain_body_leech(true, 0, 200, 50, LeechSkill::LifeLeechAmount),
            0
        );
        // Mana leech path: debuff=2, damage_received>100
        assert_eq!(
            wheel.check_drain_body_leech(true, 2, 150, 50, LeechSkill::ManaLeechAmount),
            300
        );
        // Life leech path: debuff=3, damage_dealt<100
        assert_eq!(
            wheel.check_drain_body_leech(true, 3, 50, 50, LeechSkill::LifeLeechAmount),
            500
        );
        // Non-monster target → 0
        assert_eq!(
            wheel.check_drain_body_leech(false, 3, 50, 50, LeechSkill::LifeLeechAmount),
            0
        );
    }

    #[test]
    fn test_check_battle_healing_amount_tiers() {
        let wheel = PlayerWheel::default();
        // shielding 100, 80% HP → 20
        assert_eq!(wheel.check_battle_healing_amount(100, 80), 20);
        // shielding 100, 50% HP → 40 (x2)
        assert_eq!(wheel.check_battle_healing_amount(100, 50), 40);
        // shielding 100, 20% HP → 60 (x3)
        assert_eq!(wheel.check_battle_healing_amount(100, 20), 60);
    }

    #[test]
    fn test_check_avatar_skill() {
        let mut wheel = PlayerWheel::default();
        wheel.set_revelation_perk(WheelRevelationPerk::AvatarOfSteel as usize, 3);

        // No timers → 0
        assert_eq!(
            wheel.check_avatar_skill(
                WheelAvatarSkill::DamageReduction,
                Some(WheelRevelationPerk::AvatarOfSteel),
                false,
                false,
            ),
            0
        );
        // Spell active, stage 3 → 15
        assert_eq!(
            wheel.check_avatar_skill(
                WheelAvatarSkill::DamageReduction,
                Some(WheelRevelationPerk::AvatarOfSteel),
                true,
                false,
            ),
            15
        );
        // Forge active → always stage 3
        assert_eq!(
            wheel.check_avatar_skill(
                WheelAvatarSkill::CriticalDamage,
                None,
                false,
                true,
            ),
            1500
        );
    }

    #[test]
    fn test_check_focus_mastery_consumes_timer() {
        let mut wheel = PlayerWheel::default();
        wheel.set_conviction_perk(WheelConvictionPerk::FocusMastery as usize, true);
        wheel.set_on_think_timer(WheelOnThink::FocusMastery as usize, 10_000);
        // Timer >= now → fires, returns 35
        assert_eq!(wheel.check_focus_mastery_damage(5_000), 35);
        // Second call → timer was reset, returns 0
        assert_eq!(wheel.check_focus_mastery_damage(5_000), 0);
    }

    #[test]
    fn test_check_element_sensitive_reduction_requires_perk() {
        let mut wheel = PlayerWheel::default();
        wheel.set_major_stat(WheelMajor::PhysicalDmg as usize, 2);
        // Without Ballistic Mastery conviction, returns 0
        assert_eq!(wheel.check_element_sensitive_reduction(0), 0);
        wheel.set_conviction_perk(WheelConvictionPerk::BallisticMastery as usize, true);
        assert_eq!(wheel.check_element_sensitive_reduction(0), 2);
    }

    // ═══════════════════════════════════════════════════════════════
    // Gem system tests (sessao 58 W1-W5 fix)
    // ═══════════════════════════════════════════════════════════════

    /// Build a single gem with the requested affinity / quality / modifiers.
    fn make_gem(
        affinity: WheelGemAffinity,
        quality: WheelGemQuality,
        mod1: WheelGemBasicModifier,
        mod2: Option<WheelGemBasicModifier>,
        supreme: Option<WheelGemSupremeModifier>,
    ) -> WheelGem {
        WheelGem {
            uuid: "test".to_string(),
            locked: false,
            affinity: affinity as u8,
            quality: quality as u8,
            basic_modifier1: mod1 as u8,
            basic_modifier2: mod2.map(|m| m as u8).unwrap_or(0),
            supreme_modifier: supreme.map(|s| s as u8).unwrap_or(0),
        }
    }

    #[test]
    fn test_gem_grade_multiplier_correct_values() {
        // W1: was 1×/2×/3× (wrong). C++ uses 1.0/1.1/1.2/1.5.
        assert_eq!(gem_grade_multiplier(0), 1.0);
        assert_eq!(gem_grade_multiplier(1), 1.1);
        assert_eq!(gem_grade_multiplier(2), 1.2);
        assert_eq!(gem_grade_multiplier(3), 1.5);
        // Out-of-range falls back to 1.0 (C++ default branch).
        assert_eq!(gem_grade_multiplier(99), 1.0);
    }

    #[test]
    fn test_gem_basic_modifier_decode_skips_reserved() {
        // 32 is reserved/invalid in the C++ enum.
        assert!(WheelGemBasicModifier::from_u8(32).is_none());
        assert!(WheelGemBasicModifier::from_u8(49).is_none());
        // Spot-check a few valid values.
        assert_eq!(
            WheelGemBasicModifier::from_u8(0),
            Some(WheelGemBasicModifier::GeneralPhysicalResistance)
        );
        assert_eq!(
            WheelGemBasicModifier::from_u8(33),
            Some(WheelGemBasicModifier::VocationManaFireResistance)
        );
        assert_eq!(
            WheelGemBasicModifier::from_u8(48),
            Some(WheelGemBasicModifier::VocationCapacity)
        );
    }

    #[test]
    fn test_gem_supreme_modifier_decode() {
        // Spot-check edges.
        assert_eq!(
            WheelGemSupremeModifier::from_u8(0),
            Some(WheelGemSupremeModifier::GeneralDodge)
        );
        assert_eq!(
            WheelGemSupremeModifier::from_u8(93),
            Some(WheelGemSupremeModifier::MonkRevelationMasteryAscetic)
        );
        assert!(WheelGemSupremeModifier::from_u8(94).is_none());
    }

    #[test]
    fn test_process_active_gems_vessel_gating_count_zero() {
        // W2: vessel resonance 0 → no modifiers fire even with valid gem.
        let mut wheel = PlayerWheel::default();
        wheel.vessel_resonances = [0; 4];
        wheel.active_gems[0] = Some(make_gem(
            WheelGemAffinity::Green,
            WheelGemQuality::Greater,
            WheelGemBasicModifier::GeneralPhysicalResistance,
            Some(WheelGemBasicModifier::GeneralFireResistance),
            Some(WheelGemSupremeModifier::GeneralDodge),
        ));
        wheel.process_active_gems(VOCATION_KNIGHT);
        assert_eq!(wheel.get_resistance(0), 0); // Physical
        assert_eq!(wheel.get_resistance(3), 0); // Fire
        assert_eq!(wheel.get_stat(WheelStat::Dodge), 0);
    }

    #[test]
    fn test_process_active_gems_count_one_only_mod1_fires() {
        // W2: count=1 → only mod1, regardless of quality.
        let mut wheel = PlayerWheel::default();
        wheel.vessel_resonances = [1, 0, 0, 0];
        wheel.active_gems[0] = Some(make_gem(
            WheelGemAffinity::Green,
            WheelGemQuality::Greater,
            WheelGemBasicModifier::GeneralPhysicalResistance, // base 100
            Some(WheelGemBasicModifier::GeneralFireResistance), // would be 200
            Some(WheelGemSupremeModifier::GeneralDodge),
        ));
        wheel.process_active_gems(VOCATION_KNIGHT);
        assert_eq!(wheel.get_resistance(0), 100); // mod1 fires
        assert_eq!(wheel.get_resistance(3), 0); // mod2 gated
        assert_eq!(wheel.get_stat(WheelStat::Dodge), 0); // supreme gated
    }

    #[test]
    fn test_process_active_gems_count_two_quality_lesser_skips_mod2() {
        // W2: count=2 + quality=Lesser → mod2 still gated by quality.
        let mut wheel = PlayerWheel::default();
        wheel.vessel_resonances = [2, 0, 0, 0];
        wheel.active_gems[0] = Some(make_gem(
            WheelGemAffinity::Green,
            WheelGemQuality::Lesser,
            WheelGemBasicModifier::GeneralPhysicalResistance,
            Some(WheelGemBasicModifier::GeneralFireResistance),
            None,
        ));
        wheel.process_active_gems(VOCATION_KNIGHT);
        assert_eq!(wheel.get_resistance(0), 100);
        assert_eq!(wheel.get_resistance(3), 0); // gated
    }

    #[test]
    fn test_process_active_gems_count_two_quality_regular_fires_both() {
        let mut wheel = PlayerWheel::default();
        wheel.vessel_resonances = [2, 0, 0, 0];
        wheel.active_gems[0] = Some(make_gem(
            WheelGemAffinity::Green,
            WheelGemQuality::Regular,
            WheelGemBasicModifier::GeneralPhysicalResistance,
            Some(WheelGemBasicModifier::GeneralFireResistance),
            None,
        ));
        wheel.process_active_gems(VOCATION_KNIGHT);
        assert_eq!(wheel.get_resistance(0), 100);
        assert_eq!(wheel.get_resistance(3), 200);
    }

    #[test]
    fn test_process_active_gems_supreme_requires_count_three_and_greater() {
        // W2: supreme gating requires both vessel >= 3 AND quality >= Greater.
        let mut wheel = PlayerWheel::default();
        wheel.vessel_resonances = [3, 0, 0, 0];
        // Regular quality blocks supreme.
        wheel.active_gems[0] = Some(make_gem(
            WheelGemAffinity::Green,
            WheelGemQuality::Regular,
            WheelGemBasicModifier::GeneralPhysicalResistance,
            Some(WheelGemBasicModifier::GeneralFireResistance),
            Some(WheelGemSupremeModifier::GeneralDodge),
        ));
        wheel.process_active_gems(VOCATION_KNIGHT);
        assert_eq!(wheel.get_stat(WheelStat::Dodge), 0);

        // Greater quality + count 3 → supreme fires.
        wheel.reset_bonus_data();
        wheel.active_gems[0] = Some(make_gem(
            WheelGemAffinity::Green,
            WheelGemQuality::Greater,
            WheelGemBasicModifier::GeneralPhysicalResistance,
            Some(WheelGemBasicModifier::GeneralFireResistance),
            Some(WheelGemSupremeModifier::GeneralDodge),
        ));
        wheel.process_active_gems(VOCATION_KNIGHT);
        assert_eq!(wheel.get_stat(WheelStat::Dodge), 28); // 28 * 1.0 (grade 0)
    }

    #[test]
    fn test_basic_modifier_resistance_grade_scaling() {
        // W1: confirm grade 1/2/3 produce 1.1/1.2/1.5 multipliers, not 2/3/4.
        let mut wheel = PlayerWheel::default();
        wheel.vessel_resonances = [1, 0, 0, 0];
        wheel.basic_grades[WheelGemBasicModifier::GeneralFireResistance as usize] = 3;
        wheel.active_gems[0] = Some(make_gem(
            WheelGemAffinity::Green,
            WheelGemQuality::Lesser,
            WheelGemBasicModifier::GeneralFireResistance, // 200 base
            None,
            None,
        ));
        wheel.process_active_gems(VOCATION_KNIGHT);
        // 200 * 1.5 = 300
        assert_eq!(wheel.get_resistance(3), 300);
    }

    #[test]
    fn test_basic_modifier_holy_with_death_weakness() {
        // Confirm dual-effect (resistance + weakness) emits both calls,
        // and the weakness is NOT scaled by grade (per C++).
        let mut wheel = PlayerWheel::default();
        wheel.vessel_resonances = [1, 0, 0, 0];
        wheel.basic_grades[WheelGemBasicModifier::GeneralHolyResistanceDeathWeakness as usize] = 1;
        wheel.active_gems[0] = Some(make_gem(
            WheelGemAffinity::Green,
            WheelGemQuality::Lesser,
            WheelGemBasicModifier::GeneralHolyResistanceDeathWeakness,
            None,
            None,
        ));
        wheel.process_active_gems(VOCATION_KNIGHT);
        // Holy: 150 * 1.1 = 165
        assert_eq!(wheel.get_resistance(10), 165);
        // Death: -100 (no grade scaling)
        assert_eq!(wheel.get_resistance(11), -100);
    }

    #[test]
    fn test_basic_modifier_mitigation_uses_stat_not_multiplier() {
        // W5: mitigation_multiplier semantics. C++ adds 500 * grade to the
        // MITIGATION stat, not a percent multiplier.
        let mut wheel = PlayerWheel::default();
        wheel.vessel_resonances = [1, 0, 0, 0];
        wheel.active_gems[0] = Some(make_gem(
            WheelGemAffinity::Green,
            WheelGemQuality::Lesser,
            WheelGemBasicModifier::GeneralMitigationMultiplier,
            None,
            None,
        ));
        wheel.process_active_gems(VOCATION_KNIGHT);
        assert_eq!(wheel.get_stat(WheelStat::Mitigation), 500);
        // mitigation_multiplier (the float field) is untouched by gems now.
        assert_eq!(wheel.mitigation_multiplier, 0.0);
    }

    #[test]
    fn test_vocation_health_per_vocation_lookup() {
        // W3: per-vocation tables previously placeholder.
        for (voc, expected) in [
            (VOCATION_KNIGHT, 300),
            (VOCATION_PALADIN, 200),
            (VOCATION_SORCERER, 100),
            (VOCATION_DRUID, 100),
            (VOCATION_MONK, 200),
            // Promoted forms collapse to base.
            (8, 300), // Elite Knight
            (5, 100), // Master Sorcerer
        ] {
            let mut wheel = PlayerWheel::default();
            wheel.vessel_resonances = [1, 0, 0, 0];
            wheel.active_gems[0] = Some(make_gem(
                WheelGemAffinity::Green,
                WheelGemQuality::Lesser,
                WheelGemBasicModifier::VocationHealth,
                None,
                None,
            ));
            wheel.process_active_gems(voc);
            assert_eq!(
                wheel.get_stat(WheelStat::Health),
                expected,
                "vocation {voc} should grant {expected} HP"
            );
        }
    }

    #[test]
    fn test_vocation_mana_with_resistance_combo() {
        // W3: VocationManaFireResistance for Sorcerer → 300 mana + 100 fire res.
        let mut wheel = PlayerWheel::default();
        wheel.vessel_resonances = [1, 0, 0, 0];
        wheel.active_gems[0] = Some(make_gem(
            WheelGemAffinity::Green,
            WheelGemQuality::Lesser,
            WheelGemBasicModifier::VocationManaFireResistance,
            None,
            None,
        ));
        wheel.process_active_gems(VOCATION_SORCERER);
        assert_eq!(wheel.get_stat(WheelStat::Mana), 300);
        assert_eq!(wheel.get_resistance(3), 100);
    }

    #[test]
    fn test_supreme_modifier_general_dodge_grade_scaling() {
        // W4: supreme handlers no longer placeholder.
        let mut wheel = PlayerWheel::default();
        wheel.vessel_resonances = [3, 0, 0, 0];
        wheel.supreme_grades[WheelGemSupremeModifier::GeneralDodge as usize] = 3;
        wheel.active_gems[0] = Some(make_gem(
            WheelGemAffinity::Green,
            WheelGemQuality::Greater,
            WheelGemBasicModifier::GeneralPhysicalResistance,
            Some(WheelGemBasicModifier::GeneralPhysicalResistance),
            Some(WheelGemSupremeModifier::GeneralDodge),
        ));
        wheel.process_active_gems(VOCATION_KNIGHT);
        // 28 * 1.5 = 42
        assert_eq!(wheel.get_stat(WheelStat::Dodge), 42);
    }

    #[test]
    fn test_supreme_modifier_knight_executioners_throw_damage() {
        let mut wheel = PlayerWheel::default();
        wheel.vessel_resonances = [3, 0, 0, 0];
        wheel.supreme_grades
            [WheelGemSupremeModifier::KnightExecutionersThrowDamageIncrease as usize] = 1;
        wheel.active_gems[0] = Some(make_gem(
            WheelGemAffinity::Green,
            WheelGemQuality::Greater,
            WheelGemBasicModifier::GeneralPhysicalResistance,
            Some(WheelGemBasicModifier::GeneralPhysicalResistance),
            Some(WheelGemSupremeModifier::KnightExecutionersThrowDamageIncrease),
        ));
        wheel.process_active_gems(VOCATION_KNIGHT);
        // 6 * 1.1 = 6.6 → 6 (truncated by integer cast)
        assert_eq!(
            wheel.get_spell_bonus("executioner's throw", WheelSpellBoostType::Damage),
            6
        );
    }

    #[test]
    fn test_supreme_modifier_paladin_divine_grenade_critical() {
        let mut wheel = PlayerWheel::default();
        wheel.vessel_resonances = [3, 0, 0, 0];
        wheel.active_gems[0] = Some(make_gem(
            WheelGemAffinity::Green,
            WheelGemQuality::Greater,
            WheelGemBasicModifier::GeneralPhysicalResistance,
            Some(WheelGemBasicModifier::GeneralPhysicalResistance),
            Some(WheelGemSupremeModifier::PaladinDivineGrenadeCriticalExtraDamage),
        ));
        wheel.process_active_gems(VOCATION_PALADIN);
        // 12 * 1.0 = 12
        assert_eq!(
            wheel.get_spell_bonus("divine grenade", WheelSpellBoostType::CriticalDamage),
            12
        );
    }

    #[test]
    fn test_supreme_modifier_sorcerer_great_death_beam() {
        let mut wheel = PlayerWheel::default();
        wheel.vessel_resonances = [3, 0, 0, 0];
        wheel.active_gems[0] = Some(make_gem(
            WheelGemAffinity::Green,
            WheelGemQuality::Greater,
            WheelGemBasicModifier::GeneralPhysicalResistance,
            Some(WheelGemBasicModifier::GeneralPhysicalResistance),
            Some(WheelGemSupremeModifier::SorcererGreatDeathBeamDamageIncrease),
        ));
        wheel.process_active_gems(VOCATION_SORCERER);
        assert_eq!(
            wheel.get_spell_bonus("great death beam", WheelSpellBoostType::Damage),
            10
        );
    }

    #[test]
    fn test_supreme_modifier_druid_terra_burst_damage() {
        let mut wheel = PlayerWheel::default();
        wheel.vessel_resonances = [3, 0, 0, 0];
        wheel.active_gems[0] = Some(make_gem(
            WheelGemAffinity::Green,
            WheelGemQuality::Greater,
            WheelGemBasicModifier::GeneralPhysicalResistance,
            Some(WheelGemBasicModifier::GeneralPhysicalResistance),
            Some(WheelGemSupremeModifier::DruidTerraBurstDamageIncrease),
        ));
        wheel.process_active_gems(VOCATION_DRUID);
        assert_eq!(
            wheel.get_spell_bonus("terra burst", WheelSpellBoostType::Damage),
            7
        );
    }

    #[test]
    fn test_supreme_modifier_monk_flurry_of_blows_damage_uses_round() {
        // 6.5 base — confirm the float arithmetic is preserved (no integer
        // truncation surprise at grade 0).
        let mut wheel = PlayerWheel::default();
        wheel.vessel_resonances = [3, 0, 0, 0];
        wheel.active_gems[0] = Some(make_gem(
            WheelGemAffinity::Green,
            WheelGemQuality::Greater,
            WheelGemBasicModifier::GeneralPhysicalResistance,
            Some(WheelGemBasicModifier::GeneralPhysicalResistance),
            Some(WheelGemSupremeModifier::MonkFlurryOfBlowsDamageIncrease),
        ));
        wheel.process_active_gems(VOCATION_MONK);
        // 6.5 * 1.0 = 6.5 → 6 (truncated). C++ uses integer cast too.
        assert_eq!(
            wheel.get_spell_bonus("flurry of blows", WheelSpellBoostType::Damage),
            6
        );
    }

    #[test]
    fn test_supreme_modifier_cooldown_adds_momentum() {
        // W4: cooldown supremes also add momentum bonus.
        let mut wheel = PlayerWheel::default();
        wheel.vessel_resonances = [3, 0, 0, 0];
        wheel.supreme_grades[WheelGemSupremeModifier::KnightAvatarOfSteelCooldown as usize] = 2;
        wheel.active_gems[0] = Some(make_gem(
            WheelGemAffinity::Green,
            WheelGemQuality::Greater,
            WheelGemBasicModifier::GeneralPhysicalResistance,
            Some(WheelGemBasicModifier::GeneralPhysicalResistance),
            Some(WheelGemSupremeModifier::KnightAvatarOfSteelCooldown),
        ));
        wheel.process_active_gems(VOCATION_KNIGHT);
        assert_eq!(
            wheel.get_spell_bonus("avatar of steel", WheelSpellBoostType::Cooldown),
            -900_000
        );
        // Momentum: grade=2 < 3 → 0.33 * 2 = 0.66
        assert!((wheel.momentum - 0.66).abs() < 1e-6);
    }

    #[test]
    fn test_supreme_modifier_revelation_mastery_adds_bonus_points() {
        // W4: RevelationMastery_GiftOfLife adds to bonus_revelation_points[Green].
        let mut wheel = PlayerWheel::default();
        wheel.vessel_resonances = [3, 0, 0, 0];
        wheel.active_gems[0] = Some(make_gem(
            WheelGemAffinity::Green,
            WheelGemQuality::Greater,
            WheelGemBasicModifier::GeneralPhysicalResistance,
            Some(WheelGemBasicModifier::GeneralPhysicalResistance),
            Some(WheelGemSupremeModifier::GeneralRevelationMasteryGiftOfLife),
        ));
        wheel.process_active_gems(VOCATION_KNIGHT);
        assert_eq!(wheel.bonus_revelation_points[WheelGemAffinity::Green as usize], 150);
    }

    #[test]
    fn test_process_active_gems_skips_empty_uuid() {
        // C++ logs an error and skips gems with empty uuid.
        let mut wheel = PlayerWheel::default();
        wheel.vessel_resonances = [3, 0, 0, 0];
        wheel.active_gems[0] = Some(WheelGem {
            uuid: String::new(),
            locked: false,
            affinity: 0,
            quality: WheelGemQuality::Greater as u8,
            basic_modifier1: WheelGemBasicModifier::GeneralFireResistance as u8,
            basic_modifier2: 0,
            supreme_modifier: 0,
        });
        wheel.process_active_gems(VOCATION_KNIGHT);
        assert_eq!(wheel.get_resistance(3), 0);
    }

    // ─────────────────────────────────────────────────────────────────
    // Slot points + gem grades blob persistence
    // ─────────────────────────────────────────────────────────────────

    #[test]
    fn test_save_load_slot_points_roundtrip_no_grades() {
        let mut wheel = PlayerWheel::default();
        wheel.slot_points[1] = 100;
        wheel.slot_points[12] = 250;
        wheel.slot_points[36] = 500;
        let blob = wheel.save_slot_points();
        // No grades set → no extension appended; blob is exactly 36*3 bytes.
        assert_eq!(blob.len(), (WHEEL_SLOT_COUNT - 1) * 3);
        assert!(!blob.contains(&WHEEL_GRADES_SENTINEL));

        let mut loaded = PlayerWheel::default();
        loaded.load_slot_points(&blob);
        assert_eq!(loaded.slot_points[1], 100);
        assert_eq!(loaded.slot_points[12], 250);
        assert_eq!(loaded.slot_points[36], 500);
        assert_eq!(loaded.basic_grades, wheel.basic_grades);
        assert_eq!(loaded.supreme_grades, wheel.supreme_grades);
    }

    #[test]
    fn test_save_load_grades_roundtrip() {
        let mut wheel = PlayerWheel::default();
        wheel.slot_points[1] = 50;
        wheel.basic_grades[0] = 1;
        wheel.basic_grades[5] = 3;
        wheel.basic_grades[WHEEL_BASIC_GRADES_LEN - 1] = 2;
        wheel.supreme_grades[0] = 1;
        wheel.supreme_grades[42] = 3;
        wheel.supreme_grades[WHEEL_SUPREME_GRADES_LEN - 1] = 2;

        let blob = wheel.save_slot_points();
        // Extension present.
        assert!(blob.contains(&WHEEL_GRADES_SENTINEL));

        let mut loaded = PlayerWheel::default();
        loaded.load_slot_points(&blob);
        assert_eq!(loaded.slot_points[1], 50);
        assert_eq!(loaded.basic_grades[0], 1);
        assert_eq!(loaded.basic_grades[5], 3);
        assert_eq!(loaded.basic_grades[WHEEL_BASIC_GRADES_LEN - 1], 2);
        assert_eq!(loaded.supreme_grades[0], 1);
        assert_eq!(loaded.supreme_grades[42], 3);
        assert_eq!(loaded.supreme_grades[WHEEL_SUPREME_GRADES_LEN - 1], 2);
        // Untouched grades remain zero.
        assert_eq!(loaded.basic_grades[1], 0);
        assert_eq!(loaded.supreme_grades[1], 0);
    }

    #[test]
    fn test_load_legacy_blob_without_extension() {
        // Build a legacy-style blob (no sentinel); loader must handle it.
        let mut blob = Vec::new();
        for slot in 1..WHEEL_SLOT_COUNT {
            blob.push(slot as u8);
            blob.extend_from_slice(&((slot as u16) * 10).to_le_bytes());
        }
        let mut loaded = PlayerWheel::default();
        loaded.load_slot_points(&blob);
        for slot in 1..WHEEL_SLOT_COUNT {
            assert_eq!(loaded.slot_points[slot], (slot as u16) * 10);
        }
        // No grades present → all zero.
        assert!(loaded.basic_grades.iter().all(|&g| g == 0));
        assert!(loaded.supreme_grades.iter().all(|&g| g == 0));
    }

    #[test]
    fn test_save_load_grades_max_values() {
        let mut wheel = PlayerWheel::default();
        // u8::MAX grade values (out-of-spec but must not panic).
        wheel.basic_grades[3] = u8::MAX;
        wheel.supreme_grades[7] = u8::MAX;
        let blob = wheel.save_slot_points();
        let mut loaded = PlayerWheel::default();
        loaded.load_slot_points(&blob);
        assert_eq!(loaded.basic_grades[3], u8::MAX);
        assert_eq!(loaded.supreme_grades[7], u8::MAX);
    }

    #[test]
    fn test_load_grades_extension_truncated_safely() {
        // Build a blob with a truncated extension — loader must not panic.
        let mut blob = Vec::new();
        for slot in 1..WHEEL_SLOT_COUNT {
            blob.push(slot as u8);
            blob.extend_from_slice(&0u16.to_le_bytes());
        }
        // Extension claims 5 basic entries but provides only 1.
        blob.push(WHEEL_GRADES_SENTINEL);
        blob.push(WHEEL_GRADES_VERSION);
        blob.push(5);
        blob.push(0);
        blob.push(1);
        let mut loaded = PlayerWheel::default();
        loaded.load_slot_points(&blob);
        // Truncated → bail out without applying anything.
        assert_eq!(loaded.basic_grades[0], 0);
    }

    #[test]
    fn test_load_grades_unknown_version_ignored() {
        let mut blob = Vec::new();
        for slot in 1..WHEEL_SLOT_COUNT {
            blob.push(slot as u8);
            blob.extend_from_slice(&0u16.to_le_bytes());
        }
        // Future version → ignored.
        blob.push(WHEEL_GRADES_SENTINEL);
        blob.push(99);
        blob.push(1);
        blob.push(0);
        blob.push(3);
        let mut loaded = PlayerWheel::default();
        loaded.load_slot_points(&blob);
        assert_eq!(loaded.basic_grades[0], 0);
    }

    #[test]
    fn test_save_grades_only_nonzero_packed() {
        // Only non-zero grades are packed (compactness).
        let mut wheel = PlayerWheel::default();
        wheel.basic_grades[10] = 2;
        let blob = wheel.save_slot_points();
        // Find sentinel.
        let sentinel_pos = blob
            .iter()
            .position(|&b| b == WHEEL_GRADES_SENTINEL)
            .expect("sentinel present");
        // Layout from sentinel: [0xFE, ver, basic_count, idx, grade,
        // supreme_count]
        assert_eq!(blob[sentinel_pos + 1], WHEEL_GRADES_VERSION);
        assert_eq!(blob[sentinel_pos + 2], 1, "exactly one basic entry");
        assert_eq!(blob[sentinel_pos + 3], 10);
        assert_eq!(blob[sentinel_pos + 4], 2);
        assert_eq!(blob[sentinel_pos + 5], 0, "zero supreme entries");
    }
}
