//! Imbuement system — item enhancement with temporary bonuses.
//!
//! Maps to C++ `src/creatures/players/imbuements/imbuements.hpp/cpp`.
//! Imbuements provide temporary skill/absorb/damage bonuses to items.
//! Each item has 0-3 imbuement slots. Active imbuements decay over time.

use crate::items::abilities::{COMBAT_COUNT, SKILL_COUNT};

/// Global imbuement registry (loaded from XML/Lua at startup).
pub static IMBUEMENTS: std::sync::OnceLock<Vec<Imbuement>> = std::sync::OnceLock::new();

/// Imbuement base category (e.g. "Vampirism", "Void", "Strike").
#[derive(Debug, Clone)]
pub struct ImbuementCategory {
    pub id: u16,
    pub name: String,
}

/// A single imbuement definition (static data loaded from XML/Lua).
/// C++ `class Imbuement`.
#[derive(Debug, Clone)]
pub struct Imbuement {
    pub id: u32,
    pub name: String,
    pub base_name: String,
    pub category_id: u16,
    pub premium: bool,
    pub sub_group: u16,

    /// Duration in seconds (default: 20h = 72000s).
    pub duration: u32,

    /// Protection charm chance (%).
    pub protection_percent: u8,

    /// Whether this imbuement is "aggressive" (combat-only).
    ///
    /// Maps to C++ `CategoryImbuement::agressive` (imbuements.cpp:73-77).
    /// Aggressive imbuements only decay while the holder has the InFight
    /// condition; non-aggressive ones decay regardless of combat state but
    /// still skip PZ. Default `true` for back-compat (matches the XML
    /// default `agressive="true"` and the majority of categories).
    pub aggressive: bool,

    // ── Bonuses ──
    /// Skill bonuses (same indices as Abilities.skills).
    ///
    /// For leech/critical effects, C++ writes BOTH `skills[skillId]=bonus`
    /// AND `skills[skillId-1]=chance` when `usenormalskill==3`
    /// (imbuements.cpp:248-260). The pair is preserved here as two adjacent
    /// indices: e.g. `SKILL_LIFE_LEECH_CHANCE=9` and `SKILL_LIFE_LEECH_AMOUNT=10`.
    /// Use [`Imbuement::set_leech_pair`] to populate both atomically.
    pub skills: [i32; SKILL_COUNT],
    /// Absorb percent per combat type.
    pub absorb_percent: [i16; COMBAT_COUNT],
    /// Extra element damage.
    pub element_damage: i32,
    /// Element type for the extra damage.
    pub element_type: u8,
    /// Speed bonus.
    pub speed: i32,
    /// Capacity bonus.
    pub capacity: i32,

    /// Required items for imbuing: Vec<(item_id, count)>.
    pub items: Vec<(u16, u16)>,
    /// Base price in gold.
    pub base_price: u64,
    /// Protection price in gold.
    pub protection_price: u64,
    /// Removal price in gold.
    pub removal_price: u64,
}

impl Default for Imbuement {
    fn default() -> Self {
        Self {
            id: 0,
            name: String::new(),
            base_name: String::new(),
            category_id: 0,
            premium: false,
            sub_group: 0,
            duration: 72000,
            protection_percent: 0,
            aggressive: true,
            skills: [0; SKILL_COUNT],
            absorb_percent: [0; COMBAT_COUNT],
            element_damage: 0,
            element_type: 0,
            speed: 0,
            capacity: 0,
            items: Vec::new(),
            base_price: 0,
            protection_price: 0,
            removal_price: 0,
        }
    }
}

impl Imbuement {
    /// Populate a `(chance, amount)` pair for leech/critical-hit effects
    /// using the C++ `usenormalskill==3` convention from
    /// `imbuements.cpp:252-260`:
    /// - `skills[amount_skill_id]   = bonus`
    /// - `skills[amount_skill_id-1] = chance` (clamped to 10000 like C++)
    ///
    /// `amount_skill_id` is the canonical AMOUNT slot, e.g.:
    /// - `SKILL_LIFE_LEECH_AMOUNT  = 10` (chance lives at index 9)
    /// - `SKILL_MANA_LEECH_AMOUNT  = 12` (chance lives at index 11)
    /// - `SKILL_CRITICAL_HIT_DAMAGE = 8`  (chance lives at index 7)
    ///
    /// Returns `false` if the indices are out of range (no-op).
    pub fn set_leech_pair(&mut self, amount_skill_id: u8, bonus: i32, chance: i32) -> bool {
        let amt_idx = amount_skill_id as usize;
        if amt_idx == 0 || amt_idx >= SKILL_COUNT {
            return false;
        }
        // Clamp chance the same way C++ does: std::min<uint32_t>(10000, chance).
        let clamped_chance = chance.clamp(0, 10000);
        self.skills[amt_idx] = bonus;
        self.skills[amt_idx - 1] = clamped_chance;
        true
    }
}

/// An active imbuement on a specific item slot.
#[derive(Debug, Clone)]
pub struct ActiveImbuement {
    pub imbuement_id: u32,
    pub slot: u8,
    /// Remaining duration in seconds.
    pub duration_remaining: u32,
}

impl ActiveImbuement {
    /// Tick the imbuement (called once per second). Returns true if expired.
    pub fn tick(&mut self, seconds: u32) -> bool {
        self.duration_remaining = self.duration_remaining.saturating_sub(seconds);
        self.duration_remaining == 0
    }
}

/// Get an imbuement by ID from the global registry.
pub fn get_imbuement(id: u32) -> Option<&'static Imbuement> {
    IMBUEMENTS.get()?.iter().find(|i| i.id == id)
}
