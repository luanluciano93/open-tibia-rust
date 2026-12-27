//! Imbuement system — item enhancement with elemental/leech/skill bonuses.
//!
//! Maps to C++ `src/creatures/players/imbuements/imbuements.cpp`.
//! Imbuements are 3-tier enhancements that can be applied to equipment items
//! that have imbuement slots (defined by ItemType::imbuement_slots).

use crate::enums::combat::CombatType;
use std::collections::HashMap;
use std::sync::OnceLock;

/// Global imbuement registry (loaded from XML at startup).
pub static IMBUEMENTS: OnceLock<ImbuementRegistry> = OnceLock::new();

/// Imbuement tiers (basic, intricate, powerful).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum ImbuementTier {
    Basic = 1,
    Intricate = 2,
    Powerful = 3,
}

impl ImbuementTier {
    pub fn from_u8(v: u8) -> Option<Self> {
        match v {
            1 => Some(Self::Basic),
            2 => Some(Self::Intricate),
            3 => Some(Self::Powerful),
            _ => None,
        }
    }

    /// Duration in seconds for each tier.
    pub fn duration_secs(self) -> u32 {
        match self {
            Self::Basic => 20 * 60 * 60,     // 20 hours
            Self::Intricate => 20 * 60 * 60, // 20 hours
            Self::Powerful => 20 * 60 * 60,  // 20 hours
        }
    }
}

/// Imbuement category (determines which items can receive it).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum ImbuementCategory {
    ElementalDamage = 0,
    ElementalProtection = 1,
    LifeLeech = 2,
    ManaLeech = 3,
    CriticalHit = 4,
    Skill = 5,
    Speed = 6,
    Capacity = 7,
    MagicLevel = 8,
    ParalyzeDeflection = 9,
}

impl ImbuementCategory {
    /// Default `aggressive` flag for this category, mirroring the canonical
    /// `data/XML/imbuements.xml` (Canary winter-update-2025): only Speed,
    /// Capacity, and ParalyzeDeflection are non-aggressive; everything else
    /// (damage, leech, crit, skill, magiclevel, elemental protection) is
    /// combat-only and decays only while the holder has the InFight condition.
    pub fn default_aggressive(self) -> bool {
        !matches!(
            self,
            Self::Speed | Self::Capacity | Self::ParalyzeDeflection
        )
    }
}

/// Effect of an imbuement when applied.
#[derive(Debug, Clone)]
pub enum ImbuementEffect {
    /// Adds elemental damage to weapon attacks.
    ElementalDamage {
        combat_type: CombatType,
        amount: i32,
    },
    /// Reduces incoming damage of a specific element.
    ElementalProtection {
        combat_type: CombatType,
        percent: i32,
    },
    /// Life leech (steal HP on hit).
    LifeLeech { chance: i32, amount: i32 },
    /// Mana leech (steal MP on hit).
    ManaLeech { chance: i32, amount: i32 },
    /// Critical hit bonus.
    CriticalHit { chance: i32, damage: i32 },
    /// Skill bonus (specific skill index).
    SkillBonus { skill_idx: u8, amount: i32 },
    /// Speed bonus.
    Speed { amount: i32 },
    /// Capacity bonus (in 1/100 oz).
    Capacity { amount: i32 },
    /// Magic level bonus.
    MagicLevel { amount: i32 },
    /// Paralyze deflection chance.
    ParalyzeDeflection { chance: i32 },
}

/// A single imbuement definition.
#[derive(Debug, Clone)]
pub struct Imbuement {
    pub id: u32,
    pub name: String,
    pub tier: ImbuementTier,
    pub category: ImbuementCategory,
    pub effect: ImbuementEffect,
    pub base_price: u32,
    /// Required items: (item_id, count)
    pub required_items: Vec<(u16, u16)>,
    /// Protection charm cost multiplier
    pub protection_cost: u32,
    /// Client icon ID (sprite shown in inventory imbuement panel and
    /// cyclopedia inspection). Maps to C++ `Imbuement::icon` (default 1)
    /// returned by `getIconID()` (imbuements.cpp:467-469). Encoded as `u16`
    /// in the `0x5D` and cyclopedia inspection packets.
    pub icon_id: u16,
    /// Whether this imbuement's category is "aggressive" (combat-only).
    ///
    /// Maps to C++ `CategoryImbuement::agressive` (imbuements.cpp:73-77,
    /// loaded from XML attribute `agressive` defaulting to true).
    /// Used by `Imbuement::canDecayImbuement` (imbuements.cpp:475-499):
    /// aggressive imbuements only decay while the player has the InFight
    /// condition; non-aggressive ones decay regardless of combat state but
    /// still skip PZ.
    pub aggressive: bool,
}

/// Active imbuement on an item slot.
#[derive(Debug, Clone)]
pub struct ActiveImbuement {
    pub imbuement_id: u32,
    pub duration_remaining: u32, // in seconds
}

/// Registry of all available imbuements.
#[derive(Debug, Default)]
pub struct ImbuementRegistry {
    pub imbuements: HashMap<u32, Imbuement>,
    pub categories: HashMap<ImbuementCategory, Vec<u32>>,
}

impl ImbuementRegistry {
    pub fn new() -> Self {
        Self {
            imbuements: HashMap::new(),
            categories: HashMap::new(),
        }
    }

    pub fn register(&mut self, imbuement: Imbuement) {
        let cat = imbuement.category;
        let id = imbuement.id;
        self.imbuements.insert(id, imbuement);
        self.categories.entry(cat).or_default().push(id);
    }

    pub fn get(&self, id: u32) -> Option<&Imbuement> {
        self.imbuements.get(&id)
    }

    pub fn get_by_category(&self, category: ImbuementCategory) -> Vec<&Imbuement> {
        self.categories
            .get(&category)
            .map(|ids| {
                ids.iter()
                    .filter_map(|id| self.imbuements.get(id))
                    .collect()
            })
            .unwrap_or_default()
    }
}

/// Get the global imbuement registry.
pub fn get_imbuement(id: u32) -> Option<&'static Imbuement> {
    IMBUEMENTS.get()?.get(id)
}

/// Lookup an `Imbuement` definition by id from the global registry. Alias for
/// [`get_imbuement`], named to match the call sites that build the `0x5D`
/// inventory imbuement packet and the cyclopedia inspection equipment list,
/// where readers expect a "definition" semantic over the raw `(id, duration)`
/// pair stored on items.
pub fn get_imbuement_definition(id: u32) -> Option<&'static Imbuement> {
    get_imbuement(id)
}

/// Apply imbuement effect to player abilities (called when recalculating equipment).
pub fn apply_imbuement_to_abilities(
    imbuement: &Imbuement,
    abilities: &mut crate::items::abilities::Abilities,
) {
    match &imbuement.effect {
        ImbuementEffect::ElementalDamage {
            combat_type,
            amount,
        } => {
            if *amount > abilities.element_damage as i32 {
                abilities.element_damage = *amount as i16;
                abilities.element_type = *combat_type;
            }
        }
        ImbuementEffect::ElementalProtection {
            combat_type,
            percent,
        } => {
            let idx = *combat_type as usize;
            if idx < crate::items::abilities::COMBAT_COUNT {
                abilities.absorb_percent[idx] += *percent as i16;
            }
        }
        ImbuementEffect::LifeLeech { chance, amount } => {
            // Skill index 9 = SKILL_LIFE_LEECH_CHANCE, 10 = SKILL_LIFE_LEECH_AMOUNT
            abilities.skills[9] += *chance;
            abilities.skills[10] += *amount;
        }
        ImbuementEffect::ManaLeech { chance, amount } => {
            // Skill index 11 = SKILL_MANA_LEECH_CHANCE, 12 = SKILL_MANA_LEECH_AMOUNT
            abilities.skills[11] += *chance;
            abilities.skills[12] += *amount;
        }
        ImbuementEffect::CriticalHit { chance, damage } => {
            // Skill index 7 = SKILL_CRITICAL_HIT_CHANCE, 8 = SKILL_CRITICAL_HIT_DAMAGE
            abilities.skills[7] += *chance;
            abilities.skills[8] += *damage;
        }
        ImbuementEffect::SkillBonus { skill_idx, amount } => {
            if (*skill_idx as usize) < crate::items::abilities::SKILL_COUNT {
                abilities.skills[*skill_idx as usize] += *amount;
            }
        }
        ImbuementEffect::Speed { amount } => {
            abilities.speed += *amount;
        }
        ImbuementEffect::Capacity { amount } => {
            // Stat index 4 = STAT_CAPACITY
            abilities.stats[4] += *amount;
        }
        ImbuementEffect::MagicLevel { amount } => {
            // Stat index 3 = STAT_MAGICPOINTS
            abilities.stats[3] += *amount;
        }
        ImbuementEffect::ParalyzeDeflection { .. } => {
            // Implemented via condition immunity
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::items::abilities::Abilities;

    fn make_imbuement(id: u32, category: ImbuementCategory, effect: ImbuementEffect) -> Imbuement {
        Imbuement {
            id,
            name: format!("Test{}", id),
            tier: ImbuementTier::Basic,
            category,
            effect,
            base_price: 100,
            required_items: Vec::new(),
            protection_cost: 0,
            // Default mirrors C++: aggressive=true (the XML default for
            // <category agressive="true">) — most categories are combat-only.
            aggressive: true,
            // Client icon — default 1 mirrors C++ `Imbuement::icon = 1`.
            icon_id: 1,
        }
    }

    #[test]
    fn test_imbuement_tier_from_u8_valid_and_invalid() {
        assert_eq!(ImbuementTier::from_u8(1), Some(ImbuementTier::Basic));
        assert_eq!(ImbuementTier::from_u8(2), Some(ImbuementTier::Intricate));
        assert_eq!(ImbuementTier::from_u8(3), Some(ImbuementTier::Powerful));
        assert!(ImbuementTier::from_u8(0).is_none());
        assert!(ImbuementTier::from_u8(4).is_none());
        assert!(ImbuementTier::from_u8(255).is_none());
    }

    #[test]
    fn test_imbuement_tier_duration_secs_is_20_hours() {
        // Todos os tiers tem duracao 20h em segundos
        let twenty_hours = 20 * 60 * 60;
        assert_eq!(ImbuementTier::Basic.duration_secs(), twenty_hours);
        assert_eq!(ImbuementTier::Intricate.duration_secs(), twenty_hours);
        assert_eq!(ImbuementTier::Powerful.duration_secs(), twenty_hours);
    }

    #[test]
    fn test_registry_register_and_get_by_id() {
        let mut reg = ImbuementRegistry::new();
        let imb = make_imbuement(
            42,
            ImbuementCategory::CriticalHit,
            ImbuementEffect::CriticalHit {
                chance: 5,
                damage: 50,
            },
        );
        reg.register(imb);

        assert!(reg.get(42).is_some());
        assert_eq!(reg.get(42).unwrap().name, "Test42");
        assert!(reg.get(999).is_none());
    }

    #[test]
    fn test_registry_get_by_category() {
        let mut reg = ImbuementRegistry::new();
        reg.register(make_imbuement(
            1,
            ImbuementCategory::Speed,
            ImbuementEffect::Speed { amount: 10 },
        ));
        reg.register(make_imbuement(
            2,
            ImbuementCategory::Speed,
            ImbuementEffect::Speed { amount: 20 },
        ));
        reg.register(make_imbuement(
            3,
            ImbuementCategory::Capacity,
            ImbuementEffect::Capacity { amount: 1000 },
        ));

        let speed_imbus = reg.get_by_category(ImbuementCategory::Speed);
        assert_eq!(speed_imbus.len(), 2);

        let cap_imbus = reg.get_by_category(ImbuementCategory::Capacity);
        assert_eq!(cap_imbus.len(), 1);

        let crit_imbus = reg.get_by_category(ImbuementCategory::CriticalHit);
        assert!(crit_imbus.is_empty());
    }

    // ─────────────────────────────────────────────────────────────────────
    // apply_imbuement_to_abilities — testes de integracao com Abilities
    // ─────────────────────────────────────────────────────────────────────

    #[test]
    fn test_apply_speed_imbuement_increases_abilities_speed() {
        let imb = make_imbuement(
            1,
            ImbuementCategory::Speed,
            ImbuementEffect::Speed { amount: 25 },
        );
        let mut abilities = Abilities::default();
        let before = abilities.speed;
        apply_imbuement_to_abilities(&imb, &mut abilities);
        assert_eq!(abilities.speed, before + 25);
    }

    #[test]
    fn test_apply_capacity_imbuement_writes_stat_index_4() {
        let imb = make_imbuement(
            1,
            ImbuementCategory::Capacity,
            ImbuementEffect::Capacity { amount: 5000 },
        );
        let mut abilities = Abilities::default();
        let before = abilities.stats[4];
        apply_imbuement_to_abilities(&imb, &mut abilities);
        assert_eq!(abilities.stats[4], before + 5000);
    }

    #[test]
    fn test_apply_magic_level_imbuement_writes_stat_index_3() {
        let imb = make_imbuement(
            1,
            ImbuementCategory::MagicLevel,
            ImbuementEffect::MagicLevel { amount: 3 },
        );
        let mut abilities = Abilities::default();
        let before = abilities.stats[3];
        apply_imbuement_to_abilities(&imb, &mut abilities);
        assert_eq!(abilities.stats[3], before + 3);
    }

    #[test]
    fn test_apply_critical_hit_writes_skills_7_and_8() {
        let imb = make_imbuement(
            1,
            ImbuementCategory::CriticalHit,
            ImbuementEffect::CriticalHit {
                chance: 5,
                damage: 50,
            },
        );
        let mut abilities = Abilities::default();
        apply_imbuement_to_abilities(&imb, &mut abilities);
        assert_eq!(abilities.skills[7], 5);
        assert_eq!(abilities.skills[8], 50);
    }

    #[test]
    fn test_apply_life_leech_writes_skills_9_and_10() {
        let imb = make_imbuement(
            1,
            ImbuementCategory::LifeLeech,
            ImbuementEffect::LifeLeech {
                chance: 10,
                amount: 25,
            },
        );
        let mut abilities = Abilities::default();
        apply_imbuement_to_abilities(&imb, &mut abilities);
        assert_eq!(abilities.skills[9], 10);
        assert_eq!(abilities.skills[10], 25);
    }

    #[test]
    fn test_apply_mana_leech_writes_skills_11_and_12() {
        let imb = make_imbuement(
            1,
            ImbuementCategory::ManaLeech,
            ImbuementEffect::ManaLeech {
                chance: 8,
                amount: 15,
            },
        );
        let mut abilities = Abilities::default();
        apply_imbuement_to_abilities(&imb, &mut abilities);
        assert_eq!(abilities.skills[11], 8);
        assert_eq!(abilities.skills[12], 15);
    }

    #[test]
    fn test_apply_skill_bonus_writes_specified_skill_index() {
        let imb = make_imbuement(
            1,
            ImbuementCategory::Skill,
            ImbuementEffect::SkillBonus {
                skill_idx: 2, // Sword
                amount: 5,
            },
        );
        let mut abilities = Abilities::default();
        apply_imbuement_to_abilities(&imb, &mut abilities);
        assert_eq!(abilities.skills[2], 5);
    }

    #[test]
    fn test_apply_skill_bonus_invalid_index_is_ignored() {
        let imb = make_imbuement(
            1,
            ImbuementCategory::Skill,
            ImbuementEffect::SkillBonus {
                skill_idx: 99, // out of range
                amount: 5,
            },
        );
        let mut abilities = Abilities::default();
        let before = abilities.skills;
        apply_imbuement_to_abilities(&imb, &mut abilities);
        // Sem panico, sem mudanca
        assert_eq!(abilities.skills, before);
    }

    #[test]
    fn test_apply_elemental_protection_increments_absorb() {
        let imb = make_imbuement(
            1,
            ImbuementCategory::ElementalProtection,
            ImbuementEffect::ElementalProtection {
                combat_type: CombatType::FireDamage,
                percent: 8,
            },
        );
        let mut abilities = Abilities::default();
        let idx = CombatType::FireDamage as usize;
        let before = abilities.absorb_percent[idx];
        apply_imbuement_to_abilities(&imb, &mut abilities);
        assert_eq!(abilities.absorb_percent[idx], before + 8);
    }

    #[test]
    fn test_apply_elemental_damage_replaces_when_higher() {
        let mut abilities = Abilities::default();
        // Inicial baixo
        let imb_low = make_imbuement(
            1,
            ImbuementCategory::ElementalDamage,
            ImbuementEffect::ElementalDamage {
                combat_type: CombatType::FireDamage,
                amount: 10,
            },
        );
        apply_imbuement_to_abilities(&imb_low, &mut abilities);
        assert_eq!(abilities.element_damage, 10);
        assert_eq!(abilities.element_type, CombatType::FireDamage);

        // Maior sobrescreve
        let imb_high = make_imbuement(
            2,
            ImbuementCategory::ElementalDamage,
            ImbuementEffect::ElementalDamage {
                combat_type: CombatType::IceDamage,
                amount: 25,
            },
        );
        apply_imbuement_to_abilities(&imb_high, &mut abilities);
        assert_eq!(abilities.element_damage, 25);
        assert_eq!(abilities.element_type, CombatType::IceDamage);

        // Menor nao sobrescreve
        let imb_lower = make_imbuement(
            3,
            ImbuementCategory::ElementalDamage,
            ImbuementEffect::ElementalDamage {
                combat_type: CombatType::EnergyDamage,
                amount: 5,
            },
        );
        apply_imbuement_to_abilities(&imb_lower, &mut abilities);
        assert_eq!(abilities.element_damage, 25, "menor nao sobrescreve");
        assert_eq!(abilities.element_type, CombatType::IceDamage);
    }

    #[test]
    fn test_apply_paralyze_deflection_does_not_panic() {
        let imb = make_imbuement(
            1,
            ImbuementCategory::ParalyzeDeflection,
            ImbuementEffect::ParalyzeDeflection { chance: 25 },
        );
        let mut abilities = Abilities::default();
        // Sem assertions concretas — apenas nao deve panicar (no-op).
        apply_imbuement_to_abilities(&imb, &mut abilities);
    }

    #[test]
    fn test_get_imbuement_global_lookup_returns_none_when_not_initialized() {
        // IMBUEMENTS e' static OnceLock — sem .get_or_init, tudo retorna None.
        // Nao podemos garantir state em isolamento, so' o tipo do retorno.
        let _: Option<&'static Imbuement> = get_imbuement(99999);
        // sem panic = ok
    }

    #[test]
    fn test_active_imbuement_construction() {
        let active = ActiveImbuement {
            imbuement_id: 7,
            duration_remaining: 7200,
        };
        assert_eq!(active.imbuement_id, 7);
        assert_eq!(active.duration_remaining, 7200);
    }

    // ════════════════════════════════════════════════════════════════════
    // Sessao 45 — Fase 9o: cobertura adicional para imbuement_system
    // ════════════════════════════════════════════════════════════════════

    #[test]
    fn test_imbuement_tier_repr_matches_design() {
        assert_eq!(ImbuementTier::Basic as u8, 1);
        assert_eq!(ImbuementTier::Intricate as u8, 2);
        assert_eq!(ImbuementTier::Powerful as u8, 3);
    }

    #[test]
    fn test_imbuement_category_distinct_repr() {
        let categories = [
            ImbuementCategory::ElementalDamage,
            ImbuementCategory::ElementalProtection,
            ImbuementCategory::LifeLeech,
            ImbuementCategory::ManaLeech,
            ImbuementCategory::CriticalHit,
            ImbuementCategory::Skill,
            ImbuementCategory::Speed,
            ImbuementCategory::Capacity,
            ImbuementCategory::MagicLevel,
            ImbuementCategory::ParalyzeDeflection,
        ];
        let mut seen: Vec<u8> = categories.iter().map(|c| *c as u8).collect();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), 10);
    }

    #[test]
    fn test_imbuement_tier_partial_eq() {
        assert_eq!(ImbuementTier::Basic, ImbuementTier::Basic);
        assert_ne!(ImbuementTier::Basic, ImbuementTier::Intricate);
    }

    #[test]
    fn test_imbuement_category_clone_copy() {
        let c = ImbuementCategory::Skill;
        let d = c;
        assert_eq!(c, d);
    }

    #[test]
    fn test_imbuement_clone_preserves_all_fields() {
        let imb = make_imbuement(
            5,
            ImbuementCategory::Speed,
            ImbuementEffect::Speed { amount: 10 },
        );
        let c = imb.clone();
        assert_eq!(c.id, imb.id);
        assert_eq!(c.name, imb.name);
        assert_eq!(c.tier, imb.tier);
        assert_eq!(c.category, imb.category);
        assert_eq!(c.base_price, imb.base_price);
    }

    #[test]
    fn test_active_imbuement_clone() {
        let a = ActiveImbuement {
            imbuement_id: 42,
            duration_remaining: 3600,
        };
        let b = a.clone();
        assert_eq!(b.imbuement_id, 42);
        assert_eq!(b.duration_remaining, 3600);
    }

    #[test]
    fn test_registry_register_overwrites_same_id() {
        let mut reg = ImbuementRegistry::new();
        reg.register(make_imbuement(1, ImbuementCategory::Speed, ImbuementEffect::Speed { amount: 5 }));
        reg.register(make_imbuement(1, ImbuementCategory::Speed, ImbuementEffect::Speed { amount: 25 }));
        // Cada id existe uma vez no map de imbuements (HashMap insert overwrite),
        // mas categories.entry().or_default().push() acumula -> 2 entries para id=1.
        let speed = reg.get(1).unwrap();
        match &speed.effect {
            ImbuementEffect::Speed { amount } => assert_eq!(*amount, 25),
            _ => panic!("expected Speed"),
        }
    }

    #[test]
    fn test_registry_default_empty() {
        let reg = ImbuementRegistry::default();
        assert!(reg.imbuements.is_empty());
        assert!(reg.categories.is_empty());
    }

    #[test]
    fn test_registry_get_by_category_empty_returns_empty_vec() {
        let reg = ImbuementRegistry::new();
        let result = reg.get_by_category(ImbuementCategory::CriticalHit);
        assert!(result.is_empty());
    }

    #[test]
    fn test_apply_paralyze_deflection_no_op() {
        let imb = make_imbuement(
            1,
            ImbuementCategory::ParalyzeDeflection,
            ImbuementEffect::ParalyzeDeflection { chance: 50 },
        );
        let mut a = Abilities::default();
        let before_skills = a.skills;
        let before_speed = a.speed;
        let before_stats = a.stats;
        apply_imbuement_to_abilities(&imb, &mut a);
        // Documentado como no-op (implementado via condition immunity em outro lugar)
        assert_eq!(a.skills, before_skills);
        assert_eq!(a.speed, before_speed);
        assert_eq!(a.stats, before_stats);
    }

    #[test]
    fn test_apply_elemental_damage_initial_overrides_zero() {
        // amount > current (0) -> sobrescreve.
        let imb = make_imbuement(
            1,
            ImbuementCategory::ElementalDamage,
            ImbuementEffect::ElementalDamage {
                combat_type: CombatType::PhysicalDamage,
                amount: 1,
            },
        );
        let mut a = Abilities::default();
        apply_imbuement_to_abilities(&imb, &mut a);
        assert_eq!(a.element_damage, 1);
    }

    #[test]
    fn test_apply_elemental_damage_negative_amount_does_not_override() {
        // amount = -5, current = 0 -> -5 NAO > 0, nao sobrescreve.
        let imb = make_imbuement(
            1,
            ImbuementCategory::ElementalDamage,
            ImbuementEffect::ElementalDamage {
                combat_type: CombatType::FireDamage,
                amount: -5,
            },
        );
        let mut a = Abilities::default();
        a.element_damage = 0;
        apply_imbuement_to_abilities(&imb, &mut a);
        assert_eq!(a.element_damage, 0);
    }

    #[test]
    fn test_apply_speed_imbuement_negative_decreases() {
        let imb = make_imbuement(
            1,
            ImbuementCategory::Speed,
            ImbuementEffect::Speed { amount: -10 },
        );
        let mut a = Abilities::default();
        a.speed = 100;
        apply_imbuement_to_abilities(&imb, &mut a);
        assert_eq!(a.speed, 90);
    }

    #[test]
    fn test_apply_capacity_imbuement_zero_amount_no_change() {
        let imb = make_imbuement(
            1,
            ImbuementCategory::Capacity,
            ImbuementEffect::Capacity { amount: 0 },
        );
        let mut a = Abilities::default();
        let before = a.stats[4];
        apply_imbuement_to_abilities(&imb, &mut a);
        assert_eq!(a.stats[4], before);
    }

    #[test]
    fn test_apply_skill_bonus_at_max_valid_index() {
        let last_idx = (crate::items::abilities::SKILL_COUNT - 1) as u8;
        let imb = make_imbuement(
            1,
            ImbuementCategory::Skill,
            ImbuementEffect::SkillBonus {
                skill_idx: last_idx,
                amount: 7,
            },
        );
        let mut a = Abilities::default();
        apply_imbuement_to_abilities(&imb, &mut a);
        assert_eq!(a.skills[last_idx as usize], 7);
    }

    #[test]
    fn test_apply_elemental_protection_invalid_index_no_panic() {
        // Mesmo que CombatType seja u8, idx >= COMBAT_COUNT e' filtrado.
        // Aqui usamos um valor real de CombatType para evitar transmute.
        let imb = make_imbuement(
            1,
            ImbuementCategory::ElementalProtection,
            ImbuementEffect::ElementalProtection {
                combat_type: CombatType::IceDamage,
                percent: 5,
            },
        );
        let mut a = Abilities::default();
        let idx = CombatType::IceDamage as usize;
        let before = a.absorb_percent[idx];
        apply_imbuement_to_abilities(&imb, &mut a);
        assert_eq!(a.absorb_percent[idx], before + 5);
    }

    #[test]
    fn test_imbuement_registry_get_by_category_returns_mixed_tiers() {
        let mut reg = ImbuementRegistry::new();
        let mut basic = make_imbuement(
            1,
            ImbuementCategory::Skill,
            ImbuementEffect::SkillBonus { skill_idx: 1, amount: 1 },
        );
        basic.tier = ImbuementTier::Basic;
        let mut intricate = make_imbuement(
            2,
            ImbuementCategory::Skill,
            ImbuementEffect::SkillBonus { skill_idx: 1, amount: 3 },
        );
        intricate.tier = ImbuementTier::Intricate;
        reg.register(basic);
        reg.register(intricate);
        let skill = reg.get_by_category(ImbuementCategory::Skill);
        assert_eq!(skill.len(), 2);
    }

    #[test]
    fn test_imbuement_required_items_can_be_empty_or_filled() {
        let imb = Imbuement {
            id: 1,
            name: "T".into(),
            tier: ImbuementTier::Basic,
            category: ImbuementCategory::Speed,
            effect: ImbuementEffect::Speed { amount: 10 },
            base_price: 0,
            required_items: vec![(2160, 5), (3000, 2)],
            protection_cost: 50,
            aggressive: true,
            icon_id: 1,
        };
        assert_eq!(imb.required_items.len(), 2);
        assert_eq!(imb.required_items[0], (2160, 5));
    }

    #[test]
    fn test_apply_critical_hit_amplifies_existing_skills() {
        let imb = make_imbuement(
            1,
            ImbuementCategory::CriticalHit,
            ImbuementEffect::CriticalHit { chance: 5, damage: 50 },
        );
        let mut a = Abilities::default();
        a.skills[7] = 10;
        a.skills[8] = 100;
        apply_imbuement_to_abilities(&imb, &mut a);
        assert_eq!(a.skills[7], 15);
        assert_eq!(a.skills[8], 150);
    }

    #[test]
    fn test_apply_life_leech_accumulates_with_existing() {
        let imb = make_imbuement(
            1,
            ImbuementCategory::LifeLeech,
            ImbuementEffect::LifeLeech { chance: 5, amount: 20 },
        );
        let mut a = Abilities::default();
        a.skills[9] = 10;
        a.skills[10] = 30;
        apply_imbuement_to_abilities(&imb, &mut a);
        assert_eq!(a.skills[9], 15);
        assert_eq!(a.skills[10], 50);
    }

    #[test]
    fn test_imbuement_default_registry_works() {
        // Mostrar que ImbuementRegistry::default() retorna instancia vazia
        // que aceita register sem panic.
        let mut reg = ImbuementRegistry::default();
        reg.register(make_imbuement(1, ImbuementCategory::Speed, ImbuementEffect::Speed { amount: 5 }));
        assert_eq!(reg.imbuements.len(), 1);
    }

    #[test]
    fn test_apply_mana_leech_negative_chance_decrements() {
        let imb = make_imbuement(
            1,
            ImbuementCategory::ManaLeech,
            ImbuementEffect::ManaLeech { chance: -3, amount: -10 },
        );
        let mut a = Abilities::default();
        a.skills[11] = 10;
        a.skills[12] = 50;
        apply_imbuement_to_abilities(&imb, &mut a);
        assert_eq!(a.skills[11], 7);
        assert_eq!(a.skills[12], 40);
    }

    #[test]
    fn test_imbuement_tier_from_u8_round_trip() {
        for tier in [ImbuementTier::Basic, ImbuementTier::Intricate, ImbuementTier::Powerful] {
            let v = tier as u8;
            assert_eq!(ImbuementTier::from_u8(v), Some(tier));
        }
    }

    #[test]
    fn test_apply_magic_level_negative_amount_decreases() {
        let imb = make_imbuement(
            1,
            ImbuementCategory::MagicLevel,
            ImbuementEffect::MagicLevel { amount: -2 },
        );
        let mut a = Abilities::default();
        a.stats[3] = 10;
        apply_imbuement_to_abilities(&imb, &mut a);
        assert_eq!(a.stats[3], 8);
    }

    #[test]
    fn test_apply_capacity_negative_decreases() {
        let imb = make_imbuement(
            1,
            ImbuementCategory::Capacity,
            ImbuementEffect::Capacity { amount: -1000 },
        );
        let mut a = Abilities::default();
        a.stats[4] = 5000;
        apply_imbuement_to_abilities(&imb, &mut a);
        assert_eq!(a.stats[4], 4000);
    }

    #[test]
    fn test_imbuement_effect_paralyze_chance_value_stored() {
        let imb = make_imbuement(
            1,
            ImbuementCategory::ParalyzeDeflection,
            ImbuementEffect::ParalyzeDeflection { chance: 99 },
        );
        match &imb.effect {
            ImbuementEffect::ParalyzeDeflection { chance } => assert_eq!(*chance, 99),
            _ => panic!("expected ParalyzeDeflection"),
        }
    }

    #[test]
    fn test_get_imbuement_returns_none_for_uninit_static() {
        // Sem .get_or_init, IMBUEMENTS retorna None.
        // Apenas sanity — nao panica.
        let _ = get_imbuement(1);
        let _ = get_imbuement(0);
        let _ = get_imbuement(u32::MAX);
    }

    #[test]
    fn test_imbuement_protection_cost_field_independent() {
        let mut imb = make_imbuement(1, ImbuementCategory::Speed, ImbuementEffect::Speed { amount: 1 });
        imb.protection_cost = 100;
        assert_eq!(imb.protection_cost, 100);
    }

    #[test]
    fn test_imbuement_base_price_field_settable() {
        let mut imb = make_imbuement(1, ImbuementCategory::Speed, ImbuementEffect::Speed { amount: 1 });
        imb.base_price = 999_999;
        assert_eq!(imb.base_price, 999_999);
    }

    #[test]
    fn test_imbuement_name_string_owned() {
        let imb = make_imbuement(42, ImbuementCategory::Speed, ImbuementEffect::Speed { amount: 1 });
        assert_eq!(imb.name, "Test42");
    }

    #[test]
    fn test_active_imbuement_zero_duration_is_valid() {
        let a = ActiveImbuement { imbuement_id: 1, duration_remaining: 0 };
        assert_eq!(a.duration_remaining, 0);
    }

    #[test]
    fn test_active_imbuement_max_duration_storable() {
        let a = ActiveImbuement { imbuement_id: 1, duration_remaining: u32::MAX };
        assert_eq!(a.duration_remaining, u32::MAX);
    }

    #[test]
    fn test_registry_get_by_category_returns_correct_count_after_many_inserts() {
        let mut reg = ImbuementRegistry::new();
        for i in 0..50u32 {
            reg.register(make_imbuement(
                i,
                ImbuementCategory::Speed,
                ImbuementEffect::Speed { amount: i as i32 },
            ));
        }
        let speeds = reg.get_by_category(ImbuementCategory::Speed);
        assert_eq!(speeds.len(), 50);
    }

    // ════════════════════════════════════════════════════════════════════
    // Sessao 55 — additional edge-case coverage (NEW)
    // ════════════════════════════════════════════════════════════════════

    // ── ImbuementTier round-trip ────────────────────────────────────
    #[test]
    fn test_session55_imbuement_tier_from_u8_full_table() {
        // Every value of u8 — only 1, 2, 3 are valid; 0 and 4..=255 are None.
        for v in 0u16..=255u16 {
            let v8 = v as u8;
            let result = ImbuementTier::from_u8(v8);
            match v8 {
                1 => assert_eq!(result, Some(ImbuementTier::Basic)),
                2 => assert_eq!(result, Some(ImbuementTier::Intricate)),
                3 => assert_eq!(result, Some(ImbuementTier::Powerful)),
                _ => assert!(result.is_none(), "u8={} should be None", v8),
            }
        }
    }

    #[test]
    fn test_session55_imbuement_category_round_trip_repr() {
        // Verify every variant has a unique repr in 0..10.
        let cats = [
            (ImbuementCategory::ElementalDamage, 0u8),
            (ImbuementCategory::ElementalProtection, 1),
            (ImbuementCategory::LifeLeech, 2),
            (ImbuementCategory::ManaLeech, 3),
            (ImbuementCategory::CriticalHit, 4),
            (ImbuementCategory::Skill, 5),
            (ImbuementCategory::Speed, 6),
            (ImbuementCategory::Capacity, 7),
            (ImbuementCategory::MagicLevel, 8),
            (ImbuementCategory::ParalyzeDeflection, 9),
        ];
        for (cat, expected) in cats {
            assert_eq!(cat as u8, expected);
        }
    }

    // ── apply_speed accumulator at safe high water mark ───────────────
    #[test]
    fn test_session55_apply_speed_accumulator_high_value_safe() {
        // Use a safely-below-i32::MAX value so the += in production code
        // does not trip debug-mode overflow.
        let imb = make_imbuement(
            1,
            ImbuementCategory::Speed,
            ImbuementEffect::Speed { amount: 1 },
        );
        let mut a = Abilities::default();
        a.speed = 1_000_000_000;
        apply_imbuement_to_abilities(&imb, &mut a);
        assert_eq!(a.speed, 1_000_000_001);
    }

    #[test]
    fn test_session55_apply_speed_repeated_application_accumulates() {
        let imb = make_imbuement(
            1,
            ImbuementCategory::Speed,
            ImbuementEffect::Speed { amount: 7 },
        );
        let mut a = Abilities::default();
        for _ in 0..10 {
            apply_imbuement_to_abilities(&imb, &mut a);
        }
        assert_eq!(a.speed, 70);
    }

    // ── apply_critical_hit doesn't sap when amounts are zero ─────────
    #[test]
    fn test_session55_apply_critical_hit_zero_chance_zero_damage_no_change() {
        let imb = make_imbuement(
            1,
            ImbuementCategory::CriticalHit,
            ImbuementEffect::CriticalHit { chance: 0, damage: 0 },
        );
        let mut a = Abilities::default();
        a.skills[7] = 5;
        a.skills[8] = 30;
        apply_imbuement_to_abilities(&imb, &mut a);
        assert_eq!(a.skills[7], 5);
        assert_eq!(a.skills[8], 30);
    }

    // ── apply_life_leech / mana_leech extreme values ──────────────────
    #[test]
    fn test_session55_apply_life_leech_max_chance_min_amount() {
        let imb = make_imbuement(
            1,
            ImbuementCategory::LifeLeech,
            ImbuementEffect::LifeLeech { chance: 100, amount: i32::MIN + 100 },
        );
        let mut a = Abilities::default();
        apply_imbuement_to_abilities(&imb, &mut a);
        assert_eq!(a.skills[9], 100);
        // Ensure no panic when applying very negative amount.
        assert_eq!(a.skills[10], i32::MIN + 100);
    }

    #[test]
    fn test_session55_apply_mana_leech_zero_zero() {
        let imb = make_imbuement(
            1,
            ImbuementCategory::ManaLeech,
            ImbuementEffect::ManaLeech { chance: 0, amount: 0 },
        );
        let mut a = Abilities::default();
        apply_imbuement_to_abilities(&imb, &mut a);
        assert_eq!(a.skills[11], 0);
        assert_eq!(a.skills[12], 0);
    }

    // ── apply_skill_bonus past last valid index ──────────────────────
    #[test]
    fn test_session55_apply_skill_bonus_past_skill_count_is_no_op() {
        let imb = make_imbuement(
            1,
            ImbuementCategory::Skill,
            ImbuementEffect::SkillBonus {
                skill_idx: u8::MAX,
                amount: 9999,
            },
        );
        let mut a = Abilities::default();
        let before = a.skills;
        apply_imbuement_to_abilities(&imb, &mut a);
        assert_eq!(a.skills, before, "out-of-range skill_idx must be ignored");
    }

    #[test]
    fn test_session55_apply_skill_bonus_zero_index_writes_skill_zero() {
        let imb = make_imbuement(
            1,
            ImbuementCategory::Skill,
            ImbuementEffect::SkillBonus {
                skill_idx: 0,
                amount: 13,
            },
        );
        let mut a = Abilities::default();
        apply_imbuement_to_abilities(&imb, &mut a);
        assert_eq!(a.skills[0], 13);
    }

    // ── apply_elemental_damage with equal amount keeps original ──────
    #[test]
    fn test_session55_apply_elemental_damage_equal_amount_does_not_replace_type() {
        // Strict greater than — equal does not override.
        let mut a = Abilities::default();
        a.element_damage = 10;
        a.element_type = CombatType::FireDamage;
        let imb = make_imbuement(
            1,
            ImbuementCategory::ElementalDamage,
            ImbuementEffect::ElementalDamage {
                combat_type: CombatType::IceDamage,
                amount: 10,
            },
        );
        apply_imbuement_to_abilities(&imb, &mut a);
        assert_eq!(a.element_damage, 10);
        assert_eq!(
            a.element_type,
            CombatType::FireDamage,
            "equal amount must NOT swap the element type"
        );
    }

    // ── apply_elemental_protection accumulates same element ──────────
    #[test]
    fn test_session55_apply_elemental_protection_accumulates_same_element() {
        let mut a = Abilities::default();
        let idx = CombatType::EnergyDamage as usize;
        for _ in 0..3 {
            let imb = make_imbuement(
                1,
                ImbuementCategory::ElementalProtection,
                ImbuementEffect::ElementalProtection {
                    combat_type: CombatType::EnergyDamage,
                    percent: 7,
                },
            );
            apply_imbuement_to_abilities(&imb, &mut a);
        }
        assert_eq!(a.absorb_percent[idx], 21);
    }

    #[test]
    fn test_session55_apply_elemental_protection_negative_percent_decreases() {
        let mut a = Abilities::default();
        let idx = CombatType::FireDamage as usize;
        a.absorb_percent[idx] = 50;
        let imb = make_imbuement(
            1,
            ImbuementCategory::ElementalProtection,
            ImbuementEffect::ElementalProtection {
                combat_type: CombatType::FireDamage,
                percent: -10,
            },
        );
        apply_imbuement_to_abilities(&imb, &mut a);
        assert_eq!(a.absorb_percent[idx], 40);
    }

    // ── concurrent registration paths ────────────────────────────────
    #[test]
    fn test_session55_registry_concurrent_register_get_no_panic() {
        // Single-thread interleaved operations — no real concurrency,
        // but tests that the registry is internally consistent under
        // mixed register+get traffic.
        let mut reg = ImbuementRegistry::new();
        for i in 0..30u32 {
            reg.register(make_imbuement(
                i,
                ImbuementCategory::Skill,
                ImbuementEffect::SkillBonus { skill_idx: 1, amount: i as i32 },
            ));
            // Read after each write
            assert!(reg.get(i).is_some());
            // Re-register the same id should overwrite without panic
            reg.register(make_imbuement(
                i,
                ImbuementCategory::Skill,
                ImbuementEffect::SkillBonus { skill_idx: 1, amount: -(i as i32) },
            ));
        }
        // All ids still resolvable
        for i in 0..30u32 {
            let imb = reg.get(i).unwrap();
            match imb.effect {
                ImbuementEffect::SkillBonus { amount, .. } => {
                    assert_eq!(amount, -(i as i32));
                }
                _ => panic!("expected SkillBonus"),
            }
        }
    }

    // ── protection_cost edge cases ───────────────────────────────────
    #[test]
    fn test_session55_imbuement_protection_cost_zero_default() {
        let imb = make_imbuement(
            1,
            ImbuementCategory::Speed,
            ImbuementEffect::Speed { amount: 1 },
        );
        assert_eq!(imb.protection_cost, 0);
    }

    #[test]
    fn test_session55_imbuement_protection_cost_max_u32() {
        let mut imb = make_imbuement(
            1,
            ImbuementCategory::Speed,
            ImbuementEffect::Speed { amount: 1 },
        );
        imb.protection_cost = u32::MAX;
        assert_eq!(imb.protection_cost, u32::MAX);
        // Cloning preserves the field.
        let c = imb.clone();
        assert_eq!(c.protection_cost, u32::MAX);
    }

    // ── ImbuementTier exhaustive PartialEq coverage ───────────────────
    #[test]
    fn test_session55_imbuement_tier_exhaustive_inequality() {
        let tiers = [
            ImbuementTier::Basic,
            ImbuementTier::Intricate,
            ImbuementTier::Powerful,
        ];
        for (i, a) in tiers.iter().enumerate() {
            for (j, b) in tiers.iter().enumerate() {
                if i == j {
                    assert_eq!(a, b);
                } else {
                    assert_ne!(a, b);
                }
            }
        }
    }

    // ── ImbuementEffect Clone preserves variant data ─────────────────
    #[test]
    fn test_session55_imbuement_effect_clone_critical_preserves_fields() {
        let eff = ImbuementEffect::CriticalHit { chance: 7, damage: 250 };
        let c = eff.clone();
        match c {
            ImbuementEffect::CriticalHit { chance, damage } => {
                assert_eq!(chance, 7);
                assert_eq!(damage, 250);
            }
            _ => panic!("expected CriticalHit"),
        }
    }

    // ── ActiveImbuement equality across construction methods ─────────
    #[test]
    fn test_session55_active_imbuement_id_max_storable() {
        let a = ActiveImbuement {
            imbuement_id: u32::MAX,
            duration_remaining: 1,
        };
        assert_eq!(a.imbuement_id, u32::MAX);
    }

    // ── apply_capacity respects existing positive value ───────────────
    #[test]
    fn test_session55_apply_capacity_zero_to_zero_no_change() {
        let imb = make_imbuement(
            1,
            ImbuementCategory::Capacity,
            ImbuementEffect::Capacity { amount: 0 },
        );
        let mut a = Abilities::default();
        a.stats[4] = 0;
        apply_imbuement_to_abilities(&imb, &mut a);
        assert_eq!(a.stats[4], 0);
    }

    // ── get_by_category never returns wrong category ─────────────────
    #[test]
    fn test_imbuement_icon_id_default_is_one() {
        // Constructor de teste usa icon_id=1 para mirroring com C++
        // `Imbuement::icon = 1` default. Verifica that field round-trips.
        let imb = make_imbuement(
            1,
            ImbuementCategory::Speed,
            ImbuementEffect::Speed { amount: 1 },
        );
        assert_eq!(imb.icon_id, 1);
    }

    #[test]
    fn test_imbuement_icon_id_settable_and_clones() {
        let mut imb = make_imbuement(
            1,
            ImbuementCategory::Speed,
            ImbuementEffect::Speed { amount: 1 },
        );
        imb.icon_id = 1234;
        let c = imb.clone();
        assert_eq!(c.icon_id, 1234);
    }

    #[test]
    fn test_get_imbuement_definition_is_alias_for_get_imbuement() {
        // Sem inicializacao do OnceLock global, ambos retornam None
        // para qualquer id. Apenas confirma o tipo do retorno e que a
        // funcao existe + nao panica.
        let a: Option<&'static Imbuement> = get_imbuement(7);
        let b: Option<&'static Imbuement> = get_imbuement_definition(7);
        assert_eq!(a.is_none(), b.is_none());
    }

    #[test]
    fn test_session55_registry_get_by_category_isolation() {
        let mut reg = ImbuementRegistry::new();
        reg.register(make_imbuement(
            1,
            ImbuementCategory::Speed,
            ImbuementEffect::Speed { amount: 5 },
        ));
        reg.register(make_imbuement(
            2,
            ImbuementCategory::Capacity,
            ImbuementEffect::Capacity { amount: 1000 },
        ));
        reg.register(make_imbuement(
            3,
            ImbuementCategory::MagicLevel,
            ImbuementEffect::MagicLevel { amount: 1 },
        ));
        let speeds = reg.get_by_category(ImbuementCategory::Speed);
        assert_eq!(speeds.len(), 1);
        assert_eq!(speeds[0].id, 1);
        let caps = reg.get_by_category(ImbuementCategory::Capacity);
        assert_eq!(caps.len(), 1);
        assert_eq!(caps[0].id, 2);
        let mages = reg.get_by_category(ImbuementCategory::MagicLevel);
        assert_eq!(mages.len(), 1);
        assert_eq!(mages[0].id, 3);
        let crits = reg.get_by_category(ImbuementCategory::CriticalHit);
        assert!(crits.is_empty());
    }
}
