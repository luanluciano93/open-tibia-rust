//! Spells of the monsters: what the datapack says and what they cast.
//!
//! Maps to C++ `MonsterSpell` and `Monsters::deserializeSpell`
//! (`creatures/monsters/monsters.cpp`).

use crate::combat::area::CombatArea;
use crate::enums::combat::{CombatOrigin, CombatType, ConditionType as LegacyConditionType};
use crate::game::condition_system::{
    ms_to_ticks, Condition, ConditionType, Effect, SpeedFormula,
};

/// Spell as the scripts describe it (C++ `MonsterSpell`).
#[derive(Debug, Clone, PartialEq)]
pub struct SpellDefinition {
    pub name: String,
    pub script: String,
    pub chance: i64,
    pub range: i64,
    pub interval: i64,
    pub min: i32,
    pub max: i32,
    pub attack: i32,
    pub skill: i32,
    pub length: i32,
    pub spread: i32,
    pub radius: i32,
    pub condition: Option<ConditionType>,
    pub condition_min: i32,
    pub condition_max: i32,
    pub condition_start: i32,
    pub tick_interval: i32,
    pub speed_change: i32,
    pub duration: i32,
    pub need_target: bool,
    pub outfit_monster: String,
    pub outfit_item: u16,
    pub shoot: u16,
    pub effect: u16,
    pub kind: CombatType,
    pub cast_sound: u16,
    pub impact_sound: u16,
}

impl Default for SpellDefinition {
    fn default() -> Self {
        Self {
            name: String::new(),
            script: String::new(),
            chance: 100,
            range: 0,
            interval: 2000,
            min: 0,
            max: 0,
            attack: 0,
            skill: 0,
            length: 0,
            spread: 0,
            radius: 0,
            condition: None,
            condition_min: 0,
            condition_max: 0,
            condition_start: 0,
            tick_interval: 0,
            speed_change: 0,
            duration: 0,
            need_target: false,
            outfit_monster: String::new(),
            outfit_item: 0,
            shoot: 0,
            effect: 0,
            kind: CombatType::UndefinedDamage,
            cast_sound: 0,
            impact_sound: 0,
        }
    }
}

/// Condition a spell leaves on whoever it reaches.
#[derive(Debug, Clone, PartialEq)]
pub enum SpellCondition {
    Ready(Condition),
    /// Outfit of a monster, only known once every monster is loaded.
    MonsterOutfit { name: String, ticks: u32 },
}

/// C++ `spellBlock_t` with its `CombatSpell`.
#[derive(Debug, Clone)]
pub struct MonsterSpell {
    pub name: String,
    pub interval_ms: u32,
    pub chance: u8,
    pub min: i32,
    pub max: i32,
    /// 0 reaches any distance.
    pub range: u8,
    pub is_melee: bool,
    pub need_target: bool,
    pub need_direction: bool,
    pub kind: CombatType,
    pub origin: CombatOrigin,
    pub aggressive: bool,
    pub effect: u16,
    pub distance_effect: u16,
    pub cast_sound: u16,
    pub impact_sound: u16,
    pub blocked_by_armor: bool,
    pub blocked_by_shield: bool,
    /// Field left on each tile.
    pub item_id: u16,
    pub area: Option<CombatArea>,
    pub conditions: Vec<SpellCondition>,
}

/// Biggest hit of a monster with this skill (C++ `Weapons::getMaxMeleeDamage`).
fn max_melee_damage(skill: i32, attack: i32) -> i32 {
    let (skill, attack) = (f64::from(skill), f64::from(attack));
    (skill * (attack * 0.05) + attack * 0.5).ceil() as i32
}

impl SpellDefinition {
    /// `None` when the spell has no name or misses something it needs.
    pub fn build(&self) -> Option<MonsterSpell> {
        const MAX_RANGE: i64 = 16;
        const FIRE_FIELD: u16 = 2118;
        const POISON_FIELD: u16 = 105;
        const ENERGY_FIELD: u16 = 2122;
        if self.name.is_empty() {
            return None;
        }
        let mut spell = MonsterSpell {
            name: self.name.clone(),
            interval_ms: self.interval.clamp(1, u16::MAX.into()) as u32,
            chance: self.chance.clamp(0, 100) as u8,
            min: self.min.min(self.max),
            max: self.min.max(self.max),
            range: self.range.clamp(0, MAX_RANGE) as u8,
            is_melee: false,
            need_target: self.need_target,
            need_direction: self.length > 0,
            kind: CombatType::None,
            origin: CombatOrigin::Spell,
            aggressive: true,
            effect: self.effect,
            distance_effect: self.shoot,
            cast_sound: self.cast_sound,
            impact_sound: self.impact_sound,
            blocked_by_armor: false,
            blocked_by_shield: false,
            item_id: 0,
            area: None,
            conditions: Vec::new(),
        };
        if self.length > 0 {
            spell.area = Some(CombatArea::beam(self.length, self.spread.max(0)));
        }
        if self.radius > 0 {
            spell.area = Some(CombatArea::circle(self.radius));
        }
        match self.name.to_lowercase().as_str() {
            "melee" => {
                spell.is_melee = true;
                if self.attack > 0 && self.skill > 0 {
                    spell.min = -max_melee_damage(self.skill, self.attack);
                    spell.max = 0;
                }
                spell.range = 1;
                spell.kind = CombatType::PhysicalDamage;
                spell.blocked_by_armor = true;
                spell.blocked_by_shield = true;
                spell.origin = CombatOrigin::Melee;
            }
            "combat" => {
                spell.kind = self.kind;
                if self.kind == CombatType::PhysicalDamage {
                    spell.blocked_by_armor = true;
                    spell.origin = CombatOrigin::Ranged;
                }
                spell.aggressive = self.kind != CombatType::Healing;
            }
            "speed" => {
                // Nothing gets slower than standing still.
                let change = self.speed_change.max(-1000);
                spell.aggressive = change <= 0;
                let factor = 1.0 + change as f32 / 1000.0;
                let kind =
                    if change > 0 { ConditionType::Haste } else { ConditionType::Paralyze };
                spell.push_condition(self.lasting(kind).with_effect(Effect::Speed(SpeedFormula {
                    min_a: factor / 2.0,
                    min_b: 40.0,
                    max_a: factor,
                    max_b: 40.0,
                })));
            }
            "outfit" => {
                spell.aggressive = false;
                spell.conditions.push(self.outfit_condition()?);
            }
            "invisible" => {
                spell.aggressive = false;
                spell.push_condition(self.lasting(ConditionType::Invisible));
            }
            "drunk" => spell.push_condition(self.lasting(ConditionType::Drunk)),
            "fear" | "soulwars fear" => spell.push_condition(self.lasting(ConditionType::Feared)),
            "firefield" => spell.item_id = FIRE_FIELD,
            "poisonfield" => spell.item_id = POISON_FIELD,
            "energyfield" => spell.item_id = ENERGY_FIELD,
            _ => {}
        }
        if let Some(kind) = self.condition {
            spell.push_condition(self.damage_condition(kind));
        }
        Some(spell)
    }

    fn lasting(&self, kind: ConditionType) -> Condition {
        const USUAL_MS: i32 = 10_000;
        const FEAR_MS: i32 = 6_000;
        let ms = match self.duration {
            0 if kind == ConditionType::Feared => FEAR_MS,
            0 => USUAL_MS,
            ms => ms,
        };
        Condition::new(kind, ms_to_ticks(ms))
    }

    fn outfit_condition(&self) -> Option<SpellCondition> {
        let condition = self.lasting(ConditionType::Outfit);
        if !self.outfit_monster.is_empty() {
            return Some(SpellCondition::MonsterOutfit {
                name: self.outfit_monster.clone(),
                ticks: condition.ticks_remaining,
            });
        }
        if self.outfit_item == 0 {
            tracing::error!("monster spell: missing outfit monster or item in an outfit spell");
            return None;
        }
        let outfit = crate::utils::definitions::Outfit {
            look_type_ex: self.outfit_item,
            ..Default::default()
        };
        Some(SpellCondition::Ready(condition.with_effect(Effect::Outfit(outfit))))
    }

    /// C++ `Monsters::getDamageCondition`.
    fn damage_condition(&self, kind: ConditionType) -> Condition {
        const PARAM_DELAYED: u8 = 8;
        const PARAM_MIN: u8 = 14;
        const PARAM_MAX: u8 = 15;
        const PARAM_START: u8 = 16;
        const PARAM_INTERVAL: u8 = 17;
        let min = self.condition_min.saturating_abs();
        let max = match self.condition_max.saturating_abs() {
            0 => min,
            max => max,
        };
        let start = Some(self.condition_start.saturating_abs()).filter(|start| *start <= min);
        let interval = if self.tick_interval > 0 { self.tick_interval } else { 2000 };
        let mut condition = Condition::new(kind, 0);
        condition.set_param(PARAM_INTERVAL, interval);
        condition.set_param(PARAM_MIN, min);
        condition.set_param(PARAM_MAX, max);
        condition.set_param(PARAM_START, start.unwrap_or(0));
        condition.set_param(PARAM_DELAYED, 1);
        condition
    }

    /// Entry of the `attacks` or `defenses` of a monster (`readSpell` of the
    /// datapack library).
    pub fn from_table(entry: &mlua::Table) -> Self {
        const EFFECT_POFF: u16 = 3;
        let number = |table: &mlua::Table, key: &str| -> Option<i64> {
            table.raw_get::<Option<f64>>(key).ok().flatten().map(|value| value as i64)
        };
        let get = |key: &str| number(entry, key);
        let int = |key: &str| get(key).unwrap_or(0) as i32;
        let id = |key: &str| get(key).map(|value| value as u16);
        let text = |key: &str| entry.raw_get::<Option<String>>(key).ok().flatten();
        let mut spell = Self {
            name: text("name").unwrap_or_default(),
            script: text("script").unwrap_or_default(),
            chance: get("chance").unwrap_or(100),
            range: get("range").unwrap_or(0),
            interval: get("interval").unwrap_or(2000),
            attack: int("attack"),
            skill: int("skill"),
            length: int("length"),
            spread: int("spread"),
            radius: int("radius"),
            speed_change: int("speedChange"),
            duration: int("duration"),
            need_target: entry.raw_get::<Option<bool>>("target").ok().flatten().unwrap_or(false),
            outfit_monster: text("outfitMonster").unwrap_or_default(),
            outfit_item: id("outfitItem").unwrap_or(0),
            shoot: id("shootEffect").or_else(|| id("shooteffect")).unwrap_or(0),
            cast_sound: id("soundCast").unwrap_or(0),
            impact_sound: id("impactCast").unwrap_or(0),
            ..Self::default()
        };
        // Only melee ignores the chance.
        if spell.name == "melee" {
            spell.chance = 100;
        }
        match (spell.name.as_str(), get("type")) {
            ("combat", Some(kind)) => spell.kind = combat_type(kind),
            ("condition", Some(kind)) => spell.condition = condition_type(kind),
            _ => {}
        }
        if let (Some(min), Some(max)) = (get("minDamage"), get("maxDamage")) {
            let (min, max) = (min as i32, max as i32);
            let is_known = matches!(spell.name.as_str(), "melee" | "combat")
                || crate::game::spell_registry::find_spell_by_name(&spell.name).is_some();
            if is_known {
                (spell.min, spell.max) = (min, max);
            } else {
                (spell.condition_min, spell.condition_max) = (min, max);
                spell.condition_start = int("startDamage");
            }
        }
        if let Ok(Some(condition)) = entry.raw_get::<Option<mlua::Table>>("condition") {
            spell.condition = number(&condition, "type").and_then(condition_type);
            if let Some(duration) = number(&condition, "duration") {
                spell.duration = duration as i32;
            }
            spell.tick_interval = number(&condition, "interval").unwrap_or(0) as i32;
            let total = number(&condition, "totalDamage").unwrap_or(0) as i32;
            (spell.condition_min, spell.condition_max, spell.condition_start) = (total, total, 0);
        }
        // `effect = false` hides it on purpose.
        let effect: mlua::Value = entry.raw_get("effect").unwrap_or(mlua::Value::Nil);
        let is_area = spell.radius > 1 || get("length").is_some() || get("spread").is_some();
        spell.effect = match effect {
            mlua::Value::Nil if is_area && !spell.name.contains("field") => EFFECT_POFF,
            _ => id("effect").unwrap_or(0),
        };
        spell
    }
}

/// `CombatType_t` of the scripts.
pub fn combat_type(value: i64) -> CombatType {
    u8::try_from(value).ok().and_then(CombatType::from_u8).unwrap_or(CombatType::None)
}

/// `ConditionType_t` of the scripts.
pub fn condition_type(value: i64) -> Option<ConditionType> {
    let value = u8::try_from(value).ok()?;
    LegacyConditionType::from_u8(value).and_then(ConditionType::from_legacy)
}

/// Spells of an `attacks` or `defenses` table.
pub fn spells_of(table: Option<mlua::Table>) -> Vec<MonsterSpell> {
    table
        .into_iter()
        .flat_map(|table| table.sequence_values::<mlua::Table>().flatten().collect::<Vec<_>>())
        .filter_map(|entry| SpellDefinition::from_table(&entry).build())
        .collect()
}

impl MonsterSpell {
    fn push_condition(&mut self, condition: Condition) {
        self.conditions.push(SpellCondition::Ready(condition));
    }

    /// Whether it hurts from afar.
    pub fn is_ranged(&self) -> bool {
        self.aggressive && !self.is_melee && self.range != 1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(source: &str) -> MonsterSpell {
        let lua = mlua::Lua::new();
        let table: mlua::Table = lua.load(source).eval().unwrap();
        SpellDefinition::from_table(&table).build().unwrap()
    }

    #[test]
    fn melee_by_skill_uses_the_formula() {
        let spell = read("{name = 'melee', interval = 2000, chance = 5, attack = 60, skill = 80}");
        // 80 * 3 + 30
        assert_eq!((spell.min, spell.max, spell.range), (-270, 0, 1));
        assert!(spell.is_melee && spell.blocked_by_armor && spell.blocked_by_shield);
        assert_eq!((spell.chance, spell.origin), (100, CombatOrigin::Melee));
    }

    #[test]
    fn beam_turns_with_the_monster_and_smokes_without_effect() {
        let source = "{name = 'combat', type = 3, minDamage = -10, maxDamage = -90, length = 8}";
        let spell = read(source);
        assert!(spell.need_direction && spell.area.is_some() && !spell.need_target);
        assert_eq!((spell.min, spell.max, spell.effect), (-90, -10, 3));
        assert_eq!(spell.kind, CombatType::FireDamage);
        let hidden = "{name = 'combat', type = 3, length = 8, effect = false}";
        assert_eq!(read(hidden).effect, 0);
    }

    #[test]
    fn healing_and_haste_are_harmless() {
        assert!(!read("{name = 'combat', type = 7, minDamage = 50, maxDamage = 60}").aggressive);
        let haste = read("{name = 'speed', speedChange = 300, duration = 5000}");
        assert!(!haste.aggressive);
        let SpellCondition::Ready(condition) = &haste.conditions[0] else { panic!() };
        assert_eq!(condition.condition_type, ConditionType::Haste);
        assert_eq!(condition.ticks_remaining, 100);
        let slow = read("{name = 'speed', speedChange = -600}");
        assert!(slow.aggressive);
        let SpellCondition::Ready(condition) = &slow.conditions[0] else { panic!() };
        assert_eq!(condition.condition_type, ConditionType::Paralyze);
    }

    #[test]
    fn melee_poison_comes_from_the_condition_table() {
        let spell = read(
            "{name = 'melee', minDamage = 0, maxDamage = -20, \
             condition = {type = 1, totalDamage = 60, interval = 4000}}",
        );
        assert_eq!((spell.min, spell.max), (-20, 0));
        let SpellCondition::Ready(condition) = &spell.conditions[0] else { panic!() };
        assert_eq!(condition.condition_type, ConditionType::Poison);
        let Effect::Damage(damage) = &condition.effect else { panic!() };
        assert_eq!((damage.min, damage.max, damage.start), (60, 60, 0));
        assert_eq!((damage.interval, damage.delayed), (80, true));
    }

    #[test]
    fn fields_and_outfits() {
        assert_eq!(read("{name = 'firefield', radius = 2}").item_id, 2118);
        assert_eq!(read("{name = 'firefield', radius = 2}").effect, 0);
        let rat = read("{name = 'outfit', duration = 4000, outfitMonster = 'rat'}");
        let expected = SpellCondition::MonsterOutfit { name: "rat".into(), ticks: 80 };
        assert_eq!(rat.conditions, [expected]);
        assert!(SpellDefinition { name: "outfit".into(), ..Default::default() }.build().is_none());
    }
}
