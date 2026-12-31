//! Conditions of the creatures: damage over time, speed, attribute bonuses,
//! regeneration, outfits, fear and the plain timers.
//!
//! Maps to C++ `creatures/combat/condition.cpp` and to the condition part of
//! `Creature` and `Player`. A creature holds at most one condition per type, id
//! and sub id; a second one with the same key updates the first when the rules
//! of its type allow it.

use crate::combat::uniform_random;
use crate::creatures::player::combat_state::now_ms;
use crate::enums::combat::{CombatType, ConditionType as LegacyConditionType};
use crate::game::combat_validation;
use crate::game::condition_attributes::Attributes;
use crate::game::daily_reward;
use crate::game::game::{GameWorld, WorldToPlayerMessage};
use crate::game::hit;
use crate::game::outfit;
use crate::game::steps::LateScript;
use crate::utils::definitions::{CreatureId, Direction, LightInfo, Outfit, Position};
use std::collections::VecDeque;

/// `ticks_remaining` of a condition that never ends (C++ `ticks == -1`).
pub const PERMANENT: u32 = u32::MAX;
pub const MS_PER_TICK: i32 = 50;
/// Shortest interval between two rounds of damage (C++ `EVENT_CREATURE_THINK_INTERVAL`).
const MIN_ROUND_MS: i32 = 1000;
const DEFAULT_ID: i8 = -1;
pub const COMBAT_ID: i8 = 0;
/// Speed below which nobody is slowed.
const MIN_SPEED: i32 = 40;
const FEAR_IMMUNITY_MS: i64 = 10_000;
const MAX_ICONS: u32 = 9;
const ICON_MANA_SHIELD: u32 = 4;
const ICON_SWORDS: u32 = 7;
const ICON_PARTY_BUFF: u32 = 12;
const ICON_RED_SWORDS: u32 = 13;
const ICON_PIGEON: u32 = 14;
const ICON_FIRST_TAINT: u32 = 21;
const ICON_NEW_MANA_SHIELD: u32 = 26;
const ICON_MONK_VIRTUE: u32 = 29;
const MESSAGE_FAILURE: u8 = 21;

/// Milliseconds as server ticks, rounded up.
pub fn ms_to_ticks(ms: i32) -> u32 {
    ms.max(0).div_euclid(MS_PER_TICK) as u32 + u32::from(ms.max(0) % MS_PER_TICK != 0)
}

/// Supported creature conditions — the C++ `ConditionType_t` values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ConditionType {
    Poison,
    Fire,
    Energy,
    Bleeding,
    Cursed,
    Drown,
    Freeze,
    Dazzled,
    InFight,
    Haste,
    Paralyze,
    Invisible,
    Regeneration,
    ManaShield,
    Outfit,
    Light,
    Drunk,
    Exhaust,
    Soul,
    Muted,
    ChannelMutedTicks,
    YellTicks,
    Attributes,
    ExhaustCombat,
    ExhaustHeal,
    Pacified,
    SpellCooldown,
    SpellGroupCooldown,
    Rooted,
    Feared,
    LesserHex,
    IntenseHex,
    GreaterHex,
    Bakragore,
    GoshnarTaint,
    Powerless,
    Agony,
}

impl ConditionType {
    pub fn from_legacy(value: LegacyConditionType) -> Option<Self> {
        match value {
            LegacyConditionType::Poison => Some(Self::Poison),
            LegacyConditionType::Fire => Some(Self::Fire),
            LegacyConditionType::Energy => Some(Self::Energy),
            LegacyConditionType::Bleeding => Some(Self::Bleeding),
            LegacyConditionType::Cursed => Some(Self::Cursed),
            LegacyConditionType::Drown => Some(Self::Drown),
            LegacyConditionType::Freezing => Some(Self::Freeze),
            LegacyConditionType::Dazzled => Some(Self::Dazzled),
            LegacyConditionType::InFight => Some(Self::InFight),
            LegacyConditionType::Haste => Some(Self::Haste),
            LegacyConditionType::Paralyze => Some(Self::Paralyze),
            LegacyConditionType::Invisible => Some(Self::Invisible),
            LegacyConditionType::Regeneration => Some(Self::Regeneration),
            LegacyConditionType::ManaShield => Some(Self::ManaShield),
            LegacyConditionType::Outfit => Some(Self::Outfit),
            LegacyConditionType::Light => Some(Self::Light),
            LegacyConditionType::Drunk => Some(Self::Drunk),
            LegacyConditionType::Exhaust => Some(Self::Exhaust),
            LegacyConditionType::Soul => Some(Self::Soul),
            LegacyConditionType::Muted => Some(Self::Muted),
            LegacyConditionType::ChannelMutedTicks => Some(Self::ChannelMutedTicks),
            LegacyConditionType::YellTicks => Some(Self::YellTicks),
            LegacyConditionType::Attributes => Some(Self::Attributes),
            LegacyConditionType::ExhaustCombat => Some(Self::ExhaustCombat),
            LegacyConditionType::ExhaustHeal => Some(Self::ExhaustHeal),
            LegacyConditionType::Pacified => Some(Self::Pacified),
            LegacyConditionType::SpellCooldown => Some(Self::SpellCooldown),
            LegacyConditionType::SpellGroupCooldown => Some(Self::SpellGroupCooldown),
            LegacyConditionType::Rooted => Some(Self::Rooted),
            LegacyConditionType::Feared => Some(Self::Feared),
            LegacyConditionType::LesserHex => Some(Self::LesserHex),
            LegacyConditionType::IntenseHex => Some(Self::IntenseHex),
            LegacyConditionType::GreaterHex => Some(Self::GreaterHex),
            LegacyConditionType::Bakragore => Some(Self::Bakragore),
            LegacyConditionType::GoshnarTaint => Some(Self::GoshnarTaint),
            LegacyConditionType::Powerless => Some(Self::Powerless),
            LegacyConditionType::Agony => Some(Self::Agony),
            LegacyConditionType::None => None,
        }
    }

    pub const fn as_legacy(self) -> LegacyConditionType {
        match self {
            Self::Poison => LegacyConditionType::Poison,
            Self::Fire => LegacyConditionType::Fire,
            Self::Energy => LegacyConditionType::Energy,
            Self::Bleeding => LegacyConditionType::Bleeding,
            Self::Cursed => LegacyConditionType::Cursed,
            Self::Drown => LegacyConditionType::Drown,
            Self::Freeze => LegacyConditionType::Freezing,
            Self::Dazzled => LegacyConditionType::Dazzled,
            Self::InFight => LegacyConditionType::InFight,
            Self::Haste => LegacyConditionType::Haste,
            Self::Paralyze => LegacyConditionType::Paralyze,
            Self::Invisible => LegacyConditionType::Invisible,
            Self::Regeneration => LegacyConditionType::Regeneration,
            Self::ManaShield => LegacyConditionType::ManaShield,
            Self::Outfit => LegacyConditionType::Outfit,
            Self::Light => LegacyConditionType::Light,
            Self::Drunk => LegacyConditionType::Drunk,
            Self::Exhaust => LegacyConditionType::Exhaust,
            Self::Soul => LegacyConditionType::Soul,
            Self::Muted => LegacyConditionType::Muted,
            Self::ChannelMutedTicks => LegacyConditionType::ChannelMutedTicks,
            Self::YellTicks => LegacyConditionType::YellTicks,
            Self::Attributes => LegacyConditionType::Attributes,
            Self::ExhaustCombat => LegacyConditionType::ExhaustCombat,
            Self::ExhaustHeal => LegacyConditionType::ExhaustHeal,
            Self::Pacified => LegacyConditionType::Pacified,
            Self::SpellCooldown => LegacyConditionType::SpellCooldown,
            Self::SpellGroupCooldown => LegacyConditionType::SpellGroupCooldown,
            Self::Rooted => LegacyConditionType::Rooted,
            Self::Feared => LegacyConditionType::Feared,
            Self::LesserHex => LegacyConditionType::LesserHex,
            Self::IntenseHex => LegacyConditionType::IntenseHex,
            Self::GreaterHex => LegacyConditionType::GreaterHex,
            Self::Bakragore => LegacyConditionType::Bakragore,
            Self::GoshnarTaint => LegacyConditionType::GoshnarTaint,
            Self::Powerless => LegacyConditionType::Powerless,
            Self::Agony => LegacyConditionType::Agony,
        }
    }

    /// Bit of the client icon (C++ `PlayerIcon`); taints, mana shield and party
    /// buffs depend on the condition, see [`Condition::icons`].
    const fn icon(self) -> Option<u32> {
        match self {
            Self::Poison => Some(0),
            Self::Fire => Some(1),
            Self::Energy => Some(2),
            Self::Drunk => Some(3),
            Self::Paralyze => Some(5),
            Self::Haste => Some(6),
            Self::InFight => Some(7),
            Self::Drown => Some(8),
            Self::Freeze => Some(9),
            Self::Dazzled => Some(10),
            Self::Cursed => Some(11),
            Self::Bleeding => Some(15),
            Self::LesserHex => Some(16),
            Self::IntenseHex => Some(17),
            Self::GreaterHex => Some(18),
            Self::Rooted => Some(19),
            Self::Feared => Some(20),
            Self::Agony => Some(27),
            Self::Powerless => Some(28),
            _ => None,
        }
    }

    /// Element of a damage condition (C++ `Combat::ConditionToDamageType`).
    pub const fn damage_type(self) -> Option<CombatType> {
        match self {
            Self::Fire => Some(CombatType::FireDamage),
            Self::Energy => Some(CombatType::EnergyDamage),
            Self::Bleeding => Some(CombatType::PhysicalDamage),
            Self::Drown => Some(CombatType::DrownDamage),
            Self::Poison => Some(CombatType::EarthDamage),
            Self::Agony => Some(CombatType::AgonyDamage),
            Self::Freeze => Some(CombatType::IceDamage),
            Self::Dazzled => Some(CombatType::HolyDamage),
            Self::Cursed => Some(CombatType::DeathDamage),
            _ => None,
        }
    }

    /// Whether this is a damage-over-time condition.
    pub const fn is_damage(self) -> bool {
        self.damage_type().is_some()
    }

    /// Conditions a player does not receive again before
    /// `minDelayBetweenConditions` (C++ `IsConditionSuppressible`).
    pub const fn is_delayed(self) -> bool {
        matches!(
            self,
            Self::Poison
                | Self::Fire
                | Self::Energy
                | Self::Bleeding
                | Self::Paralyze
                | Self::Drown
                | Self::Freeze
                | Self::Cursed
                | Self::Agony
        )
    }

    /// What the player reads when a combat puts the condition on them.
    const fn announcement(self) -> Option<&'static str> {
        match self {
            Self::Poison => Some("You are poisoned."),
            Self::Agony => Some("You are agonyed."),
            Self::Drown => Some("You are drowning."),
            Self::Paralyze => Some("You are paralyzed."),
            Self::Drunk => Some("You are drunk."),
            Self::LesserHex | Self::IntenseHex | Self::GreaterHex => Some("You are hexed."),
            Self::Rooted => Some("You are rooted."),
            Self::Feared => Some("You are feared."),
            Self::Cursed => Some("You are cursed."),
            Self::Freeze => Some("You are freezing."),
            Self::Dazzled => Some("You are dazzled."),
            Self::Bleeding => Some("You are bleeding."),
            _ => None,
        }
    }
}

/// One round of damage still to come. Damage is negative, healing positive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Round {
    pub value: i32,
    pub interval: u32,
    pub left: u32,
}

/// C++ `ConditionDamage`. Intervals are in server ticks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DamageOverTime {
    pub rounds: VecDeque<Round>,
    /// Same damage every `interval` for as long as the condition lasts.
    pub periodic: i32,
    pub elapsed: u32,
    pub interval: u32,
    /// Range of the total, and value of the first round, when there are no rounds.
    pub min: i32,
    pub max: i32,
    pub start: i32,
    /// The first round waits for its interval instead of hitting at once.
    pub delayed: bool,
    pub force_update: bool,
    /// Comes from a magic field.
    pub field: bool,
}

impl Default for DamageOverTime {
    fn default() -> Self {
        Self {
            rounds: VecDeque::new(),
            periodic: 0,
            elapsed: 0,
            interval: ms_to_ticks(2000),
            min: 0,
            max: 0,
            start: 0,
            delayed: false,
            force_update: false,
            field: false,
        }
    }
}

impl DamageOverTime {
    fn total(&self) -> i32 {
        if self.rounds.is_empty() {
            return self.min + (self.max - self.min) / 2;
        }
        self.rounds.iter().map(|round| round.value).sum::<i32>().abs()
    }

    fn push(&mut self, value: i32, interval: u32) {
        self.rounds.push_back(Round { value, interval, left: interval });
    }

    /// Values that go down from `start` to 1 and add up to about `amount`
    /// (C++ `generateDamageList`).
    pub fn spread(amount: i32, start: i32) -> Vec<i32> {
        let mut list = Vec::new();
        let mut sum = 0;
        for value in (1..=start).rev() {
            let target = ((start + 1 - value) * amount.abs() / start) as f32;
            loop {
                sum += value;
                list.push(value);
                let with_another = (1.0 - (sum + value) as f32 / target).abs();
                let as_it_is = (1.0 - sum as f32 / target).abs();
                if with_another >= as_it_is {
                    break;
                }
            }
        }
        list
    }

    /// Value of the first round, taken off the list.
    fn next(&mut self, permanent: bool) -> Option<i32> {
        if self.periodic != 0 {
            return Some(self.periodic);
        }
        let value = self.rounds.front()?.value;
        if !permanent {
            self.rounds.pop_front();
        }
        Some(value)
    }
}

/// C++ `ConditionSpeed` formula: `a * (base speed - 40) + b`, between the two.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SpeedFormula {
    pub min_a: f32,
    pub min_b: f32,
    pub max_a: f32,
    pub max_b: f32,
}

impl SpeedFormula {
    pub fn delta(&self, base_speed: i32, kind: ConditionType) -> i32 {
        let over = (base_speed - MIN_SPEED) as f32;
        let min = (self.min_a * over + self.min_b) as i32;
        let max = (self.max_a * over + self.max_b) as i32;
        let delta = uniform_random(min, max) - base_speed;
        if kind == ConditionType::Paralyze { delta.max(MIN_SPEED - base_speed) } else { delta }
    }
}

/// C++ `ConditionRegeneration`; intervals in server ticks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Regeneration {
    pub health_gain: i32,
    pub health_interval: u32,
    pub mana_gain: i32,
    pub mana_interval: u32,
    pub health_elapsed: u32,
    pub mana_elapsed: u32,
}

/// What a condition does besides lasting.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum Effect {
    #[default]
    None,
    Damage(DamageOverTime),
    Speed(SpeedFormula),
    Attributes(Box<Attributes>),
    Outfit(Outfit),
    Light { level: u8, color: u8, elapsed: u32, interval: u32 },
    Regeneration(Regeneration),
    Soul { gain: i32, interval: u32, elapsed: u32 },
    ManaShield(u32),
    /// Runs away from a position; the index is the direction being tried.
    Fear { from: Position, direction: Option<usize> },
}

impl Effect {
    fn of(kind: ConditionType) -> Self {
        match kind {
            ConditionType::Haste | ConditionType::Paralyze => Self::Speed(SpeedFormula::default()),
            ConditionType::Attributes
            | ConditionType::LesserHex
            | ConditionType::IntenseHex
            | ConditionType::GreaterHex => Self::Attributes(Box::default()),
            ConditionType::Outfit => Self::Outfit(Outfit::default()),
            ConditionType::Light => Self::Light { level: 0, color: 0, elapsed: 0, interval: 0 },
            ConditionType::Regeneration => Self::Regeneration(Regeneration {
                health_interval: ms_to_ticks(1000),
                mana_interval: ms_to_ticks(1000),
                ..Default::default()
            }),
            ConditionType::Soul => Self::Soul { gain: 0, interval: 0, elapsed: 0 },
            ConditionType::ManaShield => Self::ManaShield(0),
            ConditionType::Feared => Self::Fear { from: Position::default(), direction: None },
            _ if kind.is_damage() => Self::Damage(DamageOverTime::default()),
            _ => Self::None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Condition {
    pub condition_type: ConditionType,
    /// C++ `ConditionId_t`: -1 default, 0 combat, 1 and up an inventory slot.
    pub condition_id: i8,
    pub sub_id: u32,
    pub ticks_remaining: u32,
    /// Who dealt it; 0 is nobody.
    pub owner: CreatureId,
    pub buff: bool,
    /// Survives death and logout whatever its time says.
    pub persistent: bool,
    pub speed_delta: i32,
    pub drain_body: u8,
    pub effect: Effect,
}

/// Something a condition has to do in this tick.
#[derive(Debug, PartialEq)]
enum Due {
    Damage { value: i32, owner: CreatureId, field: bool },
    Regenerate { health: i32, mana: i32, buff: bool },
    Soul(i32),
    DimLight,
    Flee,
}

impl Condition {
    pub fn new(condition_type: ConditionType, ticks_remaining: u32) -> Self {
        Self {
            condition_type,
            condition_id: DEFAULT_ID,
            sub_id: 0,
            ticks_remaining,
            owner: 0,
            buff: false,
            persistent: false,
            speed_delta: 0,
            drain_body: 0,
            effect: Effect::of(condition_type),
        }
    }

    /// `rounds` hits of `value` (negative is damage), one every `interval_ms`.
    pub fn damage(kind: ConditionType, rounds: u32, interval_ms: i32, value: i32) -> Self {
        let mut condition = Self::new(kind, 0).with_condition_id(COMBAT_ID);
        condition.add_damage(rounds as i32, interval_ms, value);
        condition
    }

    pub fn with_sub_id(mut self, sub_id: u32) -> Self {
        self.sub_id = sub_id;
        self
    }

    pub fn with_condition_id(mut self, id: i8) -> Self {
        self.condition_id = id;
        self
    }

    pub fn with_speed_delta(mut self, speed_delta: i32) -> Self {
        self.speed_delta = speed_delta;
        self
    }

    pub fn with_effect(mut self, effect: Effect) -> Self {
        self.effect = effect;
        self
    }

    pub fn is_permanent(&self) -> bool {
        self.ticks_remaining == PERMANENT
    }

    /// Remaining time in milliseconds, -1 when it never ends.
    pub fn ticks_ms(&self) -> i32 {
        if self.is_permanent() {
            return -1;
        }
        i32::try_from(self.ticks_remaining).unwrap_or(i32::MAX).saturating_mul(MS_PER_TICK)
    }

    pub fn set_ticks_ms(&mut self, ms: i32) {
        self.ticks_remaining = if ms == -1 { PERMANENT } else { ms_to_ticks(ms) };
    }

    pub fn same_key(&self, other: &Self) -> bool {
        self.condition_type == other.condition_type
            && self.condition_id == other.condition_id
            && self.sub_id == other.sub_id
    }

    /// Whether death ends it (C++ `isRemovableOnDeath`).
    pub fn is_removable_on_death(&self) -> bool {
        !self.persistent
            && !self.is_permanent()
            && !matches!(
                self.condition_type,
                ConditionType::SpellCooldown
                    | ConditionType::SpellGroupCooldown
                    | ConditionType::Muted
                    | ConditionType::GoshnarTaint
            )
    }

    /// Whether it is saved with the player (C++ `isPersistent`).
    pub fn is_saved(&self) -> bool {
        self.persistent
            || !self.is_permanent()
                && self.ticks_remaining > 0
                && matches!(self.condition_id, DEFAULT_ID | COMBAT_ID)
    }

    /// C++ `Condition:addDamage`; -1 rounds is the same damage until the end.
    pub fn add_damage(&mut self, rounds: i32, interval_ms: i32, value: i32) -> bool {
        let interval = ms_to_ticks(interval_ms.max(MIN_ROUND_MS));
        let Effect::Damage(damage) = &mut self.effect else {
            return false;
        };
        if rounds == -1 {
            damage.periodic = value;
            damage.interval = interval;
            self.ticks_remaining = PERMANENT;
            return true;
        }
        if damage.periodic > 0 {
            return false;
        }
        for _ in 0..rounds.max(0) {
            damage.push(value, interval);
            if self.ticks_remaining != PERMANENT {
                self.ticks_remaining = self.ticks_remaining.saturating_add(interval);
            }
        }
        true
    }

    /// C++ `setParam`: a `CONDITION_PARAM_*` with a number.
    pub fn set_param(&mut self, param: u8, value: i32) -> bool {
        match param {
            1 => self.owner = value as u32,
            2 => self.set_ticks_ms(value),
            9 => {
                self.speed_delta = value;
                self.condition_type =
                    if value > 0 { ConditionType::Haste } else { ConditionType::Paralyze };
            }
            44 => self.buff = value != 0,
            45 => self.sub_id = value as u32,
            // Sounds of the condition.
            58 | 59 => {}
            61 => self.drain_body = value.clamp(0, 255) as u8,
            _ => return self.set_effect_param(param, value),
        }
        true
    }

    fn set_effect_param(&mut self, param: u8, value: i32) -> bool {
        match (&mut self.effect, param) {
            (Effect::Damage(damage), 8) => damage.delayed = value != 0,
            (Effect::Damage(damage), 14) => damage.min = value.abs(),
            (Effect::Damage(damage), 15) => damage.max = value.abs(),
            (Effect::Damage(damage), 16) => damage.start = value.abs(),
            (Effect::Damage(damage), 17) => damage.interval = ms_to_ticks(value.abs()).max(1),
            (Effect::Damage(damage), 18) => damage.force_update = value != 0,
            (Effect::Damage(damage), 35) => damage.periodic = value,
            (Effect::Damage(damage), 46) => damage.field = value != 0,
            (Effect::Regeneration(regen), 4) => regen.health_gain = value,
            (Effect::Regeneration(regen), 5) => regen.health_interval = ms_to_ticks(value),
            (Effect::Regeneration(regen), 6) => regen.mana_gain = value,
            (Effect::Regeneration(regen), 7) => regen.mana_interval = ms_to_ticks(value),
            (Effect::Light { level, .. }, 10) => *level = value.clamp(0, 255) as u8,
            (Effect::Light { color, .. }, 11) => *color = value.clamp(0, 255) as u8,
            (Effect::Soul { gain, .. }, 12) => *gain = value,
            (Effect::Soul { interval, .. }, 13) => *interval = ms_to_ticks(value),
            (Effect::ManaShield(capacity), 55) => *capacity = value.max(0) as u32,
            (Effect::Attributes(attributes), _) => return attributes.set_param(param, value),
            _ => return false,
        }
        true
    }

    /// Whether `new` replaces this condition (C++ `updateCondition`).
    fn accepts(&self, new: &Self) -> bool {
        if let (Effect::Damage(old), Effect::Damage(new_damage)) = (&self.effect, &new.effect) {
            return new_damage.force_update
                || !(self.is_permanent() && !new.is_permanent())
                    && new_damage.total() > old.total();
        }
        match self.effect {
            Effect::ManaShield(_) => true,
            Effect::Speed(_) => !(self.is_permanent() && new.ticks_remaining > 0 && !new.is_permanent()),
            _ => new.is_permanent() || self.ticks_remaining <= new.ticks_remaining,
        }
    }

    /// Fill in the rounds of damage that only have a range (C++ `init`).
    /// Returns whether there is something to deal.
    fn prepare(&mut self) -> bool {
        let Effect::Damage(damage) = &mut self.effect else {
            return true;
        };
        if damage.periodic != 0 || !damage.rounds.is_empty() {
            return true;
        }
        let amount = uniform_random(damage.min, damage.max);
        self.ticks_remaining = 0;
        if amount == 0 {
            return false;
        }
        if damage.start > damage.max {
            damage.start = damage.max;
        } else if damage.start == 0 {
            damage.start = (f64::from(amount) / 20.0).ceil().max(1.0) as i32;
        }
        let interval = damage.interval.max(ms_to_ticks(MIN_ROUND_MS));
        for value in DamageOverTime::spread(amount, damage.start) {
            damage.push(-value, interval);
            self.ticks_remaining += interval;
        }
        true
    }

    /// Icons of the client, as bits.
    pub fn icons(&self) -> u64 {
        let own = match (self.condition_type, &self.effect) {
            (ConditionType::ManaShield, Effect::ManaShield(capacity)) => {
                Some(if *capacity == 0 { ICON_MANA_SHIELD } else { ICON_NEW_MANA_SHIELD })
            }
            (ConditionType::GoshnarTaint, _) => {
                (1..=5).contains(&self.sub_id).then(|| ICON_FIRST_TAINT + self.sub_id - 1)
            }
            (kind, _) => kind.icon(),
        };
        own.map_or(0, |bit| 1 << bit) | if self.buff { 1 << ICON_PARTY_BUFF } else { 0 }
    }

    /// Advance one server tick. `on_field` says the creature stands on a magic
    /// field of the same element, which keeps the condition going.
    fn tick(&mut self, on_field: bool) -> Option<Due> {
        let permanent = self.is_permanent();
        let mut held = false;
        let due = match &mut self.effect {
            Effect::Damage(damage) if damage.periodic != 0 => {
                damage.elapsed += 1;
                (damage.elapsed >= damage.interval).then(|| {
                    damage.elapsed = 0;
                    Due::Damage { value: damage.periodic, owner: self.owner, field: damage.field }
                })
            }
            Effect::Damage(damage) => {
                let (owner, field) = (self.owner, damage.field);
                held = on_field && !damage.rounds.is_empty();
                damage.rounds.front_mut().and_then(|round| {
                    round.left = round.left.saturating_sub(1);
                    (round.left == 0).then(|| {
                        round.left = round.interval;
                        round.value
                    })
                }).map(|value| {
                    if !permanent && !on_field {
                        damage.rounds.pop_front();
                    }
                    Due::Damage { value, owner, field }
                })
            }
            Effect::Regeneration(regen) => {
                regen.health_elapsed = regen.health_elapsed.saturating_add(1);
                regen.mana_elapsed = regen.mana_elapsed.saturating_add(1);
                let ready = |elapsed: u32, interval: u32, gain: i32| {
                    if elapsed >= interval { gain } else { 0 }
                };
                let (health_interval, mana_interval) = if self.buff {
                    let rate = crate::config::get_float("rateSpellCooldown").max(0.01);
                    let faster = |interval: u32| (f64::from(interval) / rate) as u32;
                    (faster(regen.health_interval), faster(regen.mana_interval))
                } else {
                    (regen.health_interval, regen.mana_interval)
                };
                let health = ready(regen.health_elapsed, health_interval, regen.health_gain);
                let mana = ready(regen.mana_elapsed, mana_interval, regen.mana_gain);
                (health != 0 || mana != 0).then_some(Due::Regenerate { health, mana, buff: self.buff })
            }
            Effect::Soul { gain, interval, elapsed } => {
                *elapsed += 1;
                (*elapsed >= *interval).then(|| {
                    *elapsed = 0;
                    Due::Soul(*gain)
                })
            }
            Effect::Light { elapsed, interval, .. } => {
                *elapsed += 1;
                (*elapsed >= *interval).then(|| {
                    *elapsed = 0;
                    Due::DimLight
                })
            }
            Effect::Fear { .. } => {
                (self.ticks_remaining % ms_to_ticks(MIN_ROUND_MS) == 0).then_some(Due::Flee)
            }
            _ => None,
        };
        if !permanent && !held {
            self.ticks_remaining = self.ticks_remaining.saturating_sub(1);
        }
        due
    }
}

// ── Adding and removing ──────────────────────────────────────────────────────

/// Whether the player does not take conditions of this kind now.
fn is_suppressed(world: &GameWorld, id: CreatureId, kind: ConditionType) -> bool {
    let Some(player) = world.players.get(&id) else {
        return false;
    };
    let wait = crate::config::get_integer("minDelayBetweenConditions");
    let recent = kind.is_delayed()
        && player.combat.last_condition_ms.get(&kind).is_some_and(|last| now_ms() - last < wait);
    recent || player.total_abilities.is_condition_suppressed(kind.as_legacy() as u8)
}

/// Put a condition on a creature (C++ `Creature::addCondition`). Returns whether
/// it was taken, also when it only met one that already does more.
pub fn add(world: &mut GameWorld, id: CreatureId, mut condition: Condition) -> bool {
    let kind = condition.condition_type;
    if !world.creatures.contains_key(&id) || is_suppressed(world, id, kind) {
        return false;
    }
    // The cooldowns of a player are kept apart, by spell and by group.
    if world.players.contains_key(&id) {
        let ms = i32::try_from(condition.ticks_remaining).unwrap_or(i32::MAX).saturating_mul(MS_PER_TICK);
        match kind {
            ConditionType::SpellCooldown => {
                crate::game::spell_cast::start_spell_cooldown(world, id, condition.sub_id as u16, ms);
                return true;
            }
            ConditionType::SpellGroupCooldown => {
                crate::game::spell_cast::start_group_cooldown(world, id, condition.sub_id as u8, ms);
                return true;
            }
            _ => {}
        }
    }
    let deflected = world
        .players
        .get(&id)
        .is_some_and(|player| i32::from(player.deflect_chance(kind)) >= uniform_random(1, 100));

    let old = world.creatures[&id].conditions.iter().position(|active| active.same_key(&condition));
    if let Some(index) = old {
        let active = &world.creatures[&id].conditions[index];
        if deflected || !active.accepts(&condition) {
            return true;
        }
        let left = match &active.effect {
            Effect::Damage(damage) => damage.rounds.front().map(|round| round.left),
            _ => None,
        };
        if let Some(creature) = world.creatures.get_mut(&id) {
            let previous = creature.conditions.remove(index);
            undo(world, id, &previous);
        }
        if !condition.prepare() {
            refresh(world, id);
            return true;
        }
        if let (Effect::Damage(damage), Some(left)) = (&mut condition.effect, left) {
            if let Some(round) = damage.rounds.front_mut() {
                round.left = left;
            }
        }
        start(world, id, condition);
        refresh(world, id);
        return true;
    }

    if deflected || !condition.prepare() || condition.ticks_remaining == 0 {
        return false;
    }
    if !start(world, id, condition) {
        return false;
    }
    match kind {
        ConditionType::Paralyze => drop_where(world, id, |other| other.condition_type == ConditionType::Haste),
        ConditionType::Haste => drop_where(world, id, |other| other.condition_type == ConditionType::Paralyze),
        _ => false,
    };
    refresh(world, id);
    true
}

/// [`add`], telling the player what hit them (C++ `addCombatCondition`).
pub fn add_from_combat(world: &mut GameWorld, id: CreatureId, condition: Condition) -> bool {
    let kind = condition.condition_type;
    if !add(world, id, condition) {
        return false;
    }
    if let Some(player) = world.players.get_mut(&id) {
        if kind.is_delayed() {
            player.combat.last_condition_ms.insert(kind, now_ms());
        }
        if let Some(text) = kind.announcement() {
            let text = text.to_string();
            world.send_to_player(
                id,
                WorldToPlayerMessage::TextMessage { text, message_type: MESSAGE_FAILURE },
            );
        }
    }
    true
}

/// First effect of a condition; it joins the creature unless that fails.
fn start(world: &mut GameWorld, id: CreatureId, mut condition: Condition) -> bool {
    let kind = condition.condition_type;
    let permanent = condition.is_permanent();
    let owner = condition.owner;
    if condition.drain_body > 0 {
        if let Some(monster) = world.monsters.get_mut(&id) {
            monster.drain_body_debuff = condition.drain_body;
            monster.drain_body_expires_ms = u64::MAX;
        }
    }
    let Some(creature) = world.creatures.get_mut(&id) else {
        return false;
    };
    let mut first_hit = None;
    match &mut condition.effect {
        Effect::Damage(damage) if !damage.delayed => {
            first_hit = damage.next(permanent).map(|value| (value, damage.field));
        }
        Effect::Speed(formula) if condition.speed_delta == 0 => {
            condition.speed_delta = formula.delta(i32::from(creature.base_speed), kind);
        }
        Effect::Attributes(attributes) => attributes.apply(creature, world.players.get_mut(&id)),
        Effect::Outfit(outfit) => creature.outfit = *outfit,
        Effect::Light { level, color, elapsed, interval } => {
            *elapsed = 0;
            *interval = condition.ticks_remaining / u32::from((*level).max(1));
            creature.light = LightInfo { level: *level, color: *color };
        }
        Effect::ManaShield(capacity) => {
            creature.mana_shield = *capacity;
            creature.max_mana_shield = *capacity;
        }
        Effect::Fear { from, direction } => {
            *direction = flee_direction(creature.position, *from);
        }
        _ => {}
    }
    if let Some((value, field)) = first_hit {
        if !crate::lua::world_bridge::scripts_can_run() {
            // A script gave the condition: the events of the hit need the world.
            world.late_scripts.push(LateScript::ConditionHit { owner, id, kind, value, field });
        } else if !hit::condition_damage(world, owner, id, kind, value, field) {
            return false;
        }
        if world.creatures.get(&id).is_none_or(|creature| creature.health <= 0) {
            return false;
        }
    }
    let Some(creature) = world.creatures.get_mut(&id) else {
        return false;
    };
    let effect = condition.effect.clone();
    creature.conditions.push(condition);
    world.with_conditions.insert(id);
    if matches!(effect, Effect::Outfit(_)) {
        outfit::dismount_for_now(world, id);
    }
    show_change(world, id, kind, &effect, true);
    true
}

/// The end of a condition; it has already left the creature.
fn finish(world: &mut GameWorld, id: CreatureId, condition: &Condition) {
    undo(world, id, condition);
    show_change(world, id, condition.condition_type, &condition.effect, false);
    if matches!(condition.effect, Effect::Outfit(_)) {
        outfit::mount_again(world, id);
    }
    let over = world
        .creatures
        .get(&id)
        .is_some_and(|creature| !creature.has_active_condition(ConditionType::InFight));
    if condition.condition_type == ConditionType::InFight && over {
        combat_validation::leave_fight(world, id);
    }
}

/// Take back what a condition did.
fn undo(world: &mut GameWorld, id: CreatureId, condition: &Condition) {
    if condition.drain_body > 0 {
        if let Some(monster) = world.monsters.get_mut(&id) {
            monster.drain_body_debuff = 0;
        }
    }
    let default_outfit = world
        .players
        .get(&id)
        .map(|player| player.outfit)
        .or_else(|| {
            world.monster_outfit(&world.monsters.get(&id)?.type_name)
        });
    let Some(creature) = world.creatures.get_mut(&id) else {
        return;
    };
    match &condition.effect {
        Effect::Attributes(attributes) => attributes.revert(creature, world.players.get_mut(&id)),
        Effect::Outfit(_) => {
            if let Some(outfit) = default_outfit {
                creature.outfit = outfit;
            }
        }
        Effect::Light { .. } => creature.light = LightInfo::default(),
        Effect::ManaShield(_) => (creature.mana_shield, creature.max_mana_shield) = (0, 0),
        Effect::Fear { .. } => {
            if let Some(player) = world.players.get_mut(&id) {
                player.walk_queue.clear();
                player.combat.no_fear_until_ms = now_ms() + FEAR_IMMUNITY_MS;
            }
        }
        _ => {}
    }
}

/// Tell the players what changed in the looks or numbers of a creature.
fn show_change(world: &GameWorld, id: CreatureId, kind: ConditionType, effect: &Effect, started: bool) {
    let Some(creature) = world.creatures.get(&id) else {
        return;
    };
    let show = |message| world.broadcast_in_range(&creature.position, 9, 7, message);
    match effect {
        Effect::Outfit(_) => {
            show(WorldToPlayerMessage::CreatureOutfit { creature_id: id, outfit: creature.outfit });
        }
        Effect::Light { .. } => show_light(world, id),
        Effect::Attributes(attributes) => {
            if let Some(player) = world.players.get(&id).filter(|_| attributes.changes_skills()) {
                hit::send_stats(world, id);
                world.send_to_player(id, WorldToPlayerMessage::SkillsUpdate { player: Box::new(player.clone()) });
            }
        }
        Effect::ManaShield(_) | Effect::Regeneration(_) => hit::send_stats(world, id),
        _ if kind == ConditionType::Invisible => {
            let hidden = started || creature.has_active_condition(ConditionType::Invisible);
            let outfit = if hidden { Outfit::default() } else { creature.outfit };
            show(WorldToPlayerMessage::CreatureOutfit { creature_id: id, outfit });
        }
        _ => {}
    }
}

pub(crate) fn show_light(world: &GameWorld, id: CreatureId) {
    if let Some(creature) = world.creatures.get(&id) {
        let light = creature.shown_light();
        world.broadcast_in_range(
            &creature.position,
            9,
            7,
            WorldToPlayerMessage::CreatureLight {
                creature_id: id,
                level: light.level,
                color: light.color,
            },
        );
    }
}

/// Speed and icons after the conditions changed.
fn refresh(world: &mut GameWorld, id: CreatureId) {
    world.refresh_creature_speed(id);
    send_icons(world, id);
}

pub fn send_icons(world: &GameWorld, id: CreatureId) {
    if world.player_senders.contains_key(&id) {
        crate::game::daily_reward::send_resting(world, id);
        let (icons, bakragore) = client_icons(world, id);
        world.send_to_player(id, WorldToPlayerMessage::IconsUpdate { icons, bakragore });
    }
}

/// Icon bits of the player and the Bakragore icon (C++ `Player::sendIcons`).
pub fn client_icons(world: &GameWorld, id: CreatureId) -> (u64, u8) {
    let (Some(creature), Some(player)) = (world.creatures.get(&id), world.players.get(&id)) else {
        return (0, 0);
    };
    let mut icons = 0_u64;
    let mut bakragore = 0;
    for condition in &creature.conditions {
        let kind = condition.condition_type;
        if kind == ConditionType::Bakragore {
            bakragore = bakragore.max(condition.sub_id as u8);
        }
        let hidden = player.total_abilities.is_condition_suppressed(kind.as_legacy() as u8);
        if !hidden && icons.count_ones() < MAX_ICONS {
            icons |= condition.icons();
        }
    }
    let mut add = |bit: u32| {
        if icons.count_ones() < MAX_ICONS {
            icons |= 1 << bit;
        }
    };
    if player.total_abilities.mana_shield {
        add(ICON_MANA_SHIELD);
    }
    if player.combat.monk_aura != 0 {
        add(ICON_MONK_VIRTUE);
    }
    if player.pz_locked {
        add(ICON_RED_SWORDS);
    }
    if in_protection_zone(world, creature.position) {
        add(ICON_PIGEON);
        icons &= !(1 << ICON_SWORDS);
    }
    (icons, bakragore)
}

/// Remove the conditions that match; returns whether there was any.
fn drop_where(world: &mut GameWorld, id: CreatureId, matches: impl Fn(&Condition) -> bool) -> bool {
    let Some(creature) = world.creatures.get_mut(&id) else {
        return false;
    };
    if !creature.conditions.iter().any(&matches) {
        return false;
    }
    let (gone, kept) = std::mem::take(&mut creature.conditions).into_iter().partition(|c| matches(c));
    creature.conditions = kept;
    let gone: Vec<Condition> = gone;
    for condition in &gone {
        finish(world, id, condition);
    }
    true
}

/// Remove every condition that matches, with its effects.
pub fn remove_where(world: &mut GameWorld, id: CreatureId, matches: impl Fn(&Condition) -> bool) -> bool {
    let removed = drop_where(world, id, matches);
    if removed {
        refresh(world, id);
    }
    removed
}

// ── Running ──────────────────────────────────────────────────────────────────

/// Run the conditions of every creature for one server tick.
pub fn process_conditions(world: &mut GameWorld) {
    let creatures = &world.creatures;
    world.with_conditions.retain(|id| creatures.get(id).is_some_and(|creature| !creature.conditions.is_empty()));
    let ids: Vec<CreatureId> = world.with_conditions.iter().copied().collect();
    for id in ids {
        process_creature(world, id);
    }
}

fn process_creature(world: &mut GameWorld, id: CreatureId) {
    let Some(creature) = world.creatures.get(&id) else {
        return;
    };
    let field = creature
        .conditions
        .iter()
        .any(|condition| condition.condition_type.is_damage())
        .then(|| crate::game::magic_field::element_at(world, creature.position))
        .flatten();
    let mut due = Vec::new();
    let mut ended = Vec::new();
    if let Some(creature) = world.creatures.get_mut(&id) {
        creature.conditions.retain_mut(|condition| {
            let on_field = field.is_some() && condition.condition_type.damage_type() == field;
            if let Some(action) = condition.tick(on_field) {
                due.push((condition.condition_type, condition.condition_id, condition.sub_id, action));
            }
            if condition.ticks_remaining == 0 {
                ended.push(condition.clone());
            }
            condition.ticks_remaining > 0
        });
    }
    for (kind, condition_id, sub_id, action) in due {
        if world.creatures.get(&id).is_none_or(|creature| creature.health <= 0) {
            return;
        }
        match action {
            Due::Damage { value, owner, field } => {
                hit::condition_damage(world, owner, id, kind, value, field);
            }
            Due::Regenerate { health, mana, buff } => {
                let (healed, filled) = regenerate(world, id, health, mana, buff);
                let regen = world.creatures.get_mut(&id).and_then(|creature| {
                    creature.conditions.iter_mut().find_map(|condition| match &mut condition.effect {
                        Effect::Regeneration(regen)
                            if condition.condition_id == condition_id && condition.sub_id == sub_id =>
                        {
                            Some(regen)
                        }
                        _ => None,
                    })
                });
                if let Some(regen) = regen {
                    regen.health_elapsed = if healed { 0 } else { regen.health_elapsed };
                    regen.mana_elapsed = if filled { 0 } else { regen.mana_elapsed };
                }
            }
            Due::Soul(gain) => {
                let resting =
                    world.creatures.get(&id).is_some_and(|c| in_protection_zone(world, c.position));
                if let Some(player) = world.players.get_mut(&id).filter(|_| !resting) {
                    player.change_soul(gain);
                    hit::send_stats(world, id);
                }
            }
            Due::DimLight => {
                if let Some(creature) = world.creatures.get_mut(&id).filter(|c| c.light.level > 0) {
                    creature.light.level -= 1;
                    show_light(world, id);
                }
            }
            Due::Flee => flee(world, id),
        }
    }
    if ended.is_empty() || !world.creatures.contains_key(&id) {
        return;
    }
    for condition in &ended {
        finish(world, id, condition);
    }
    refresh(world, id);
}

pub(crate) fn in_protection_zone(world: &GameWorld, position: Position) -> bool {
    world.map.read().get_tile(&position).is_some_and(|tile| tile.is_protection_zone())
}

/// What food gives back follows the vocation (C++ `Player::updateRegeneration`).
pub fn update_regeneration(world: &mut GameWorld, id: CreatureId) {
    let food = world.players.get(&id).and_then(|player| player.food_regeneration());
    let (Some(food), Some(creature)) = (food, world.creatures.get_mut(&id)) else {
        return;
    };
    for condition in &mut creature.conditions {
        if condition.condition_id != DEFAULT_ID {
            continue;
        }
        if let Effect::Regeneration(regeneration) = &mut condition.effect {
            regeneration.health_gain = food.health_gain as i32;
            regeneration.health_interval = ms_to_ticks(food.health_interval as i32);
            regeneration.mana_gain = food.mana_gain as i32;
            regeneration.mana_interval = ms_to_ticks(food.mana_interval as i32);
        }
    }
}

/// Give health and mana. Inside a protection zone the daily reward streak
/// decides: from the 2nd and 3rd day on they come back, from the 5th and 6th
/// twice as fast. Returns which of the two were given.
fn regenerate(world: &mut GameWorld, id: CreatureId, health: i32, mana: i32, buff: bool) -> (bool, bool) {
    let Some(creature) = world.creatures.get(&id) else {
        return (false, false);
    };
    let hurt = health != 0 && creature.health < creature.health_max;
    let drained = mana != 0 && creature.mana < creature.mana_max;
    if !hurt && !drained {
        return (false, false);
    }
    let streak = in_protection_zone(world, creature.position).then(|| {
        world.players.get(&id).map_or(0, |player| daily_reward::streak_level(player) as i32)
    });
    let factor = |from: i32, twice: i32| match streak {
        Some(days) if days < from => 0,
        Some(days) if days >= twice => 2,
        _ => 1,
    };
    let (health_factor, mana_factor) = (factor(2, 5), factor(3, 6));
    let (healed, filled) = (hurt && health_factor > 0, drained && mana_factor > 0);
    if healed {
        let gained = hit::change_health(world, id, health * health_factor);
        hit::show_health(world, id);
        if buff && gained > 0 {
            hit::announce_regeneration(world, id, gained);
        }
    }
    if filled {
        hit::change_mana(world, id, mana * mana_factor);
        hit::send_stats(world, id);
    }
    (healed, filled)
}

// ── Drunkenness ──────────────────────────────────────────────────────────────

/// Direction a creature really walks: the drunk ones stumble (C++ `onWalk`).
pub fn drunken_step(world: &GameWorld, id: CreatureId, wanted: Direction) -> Direction {
    if is_suppressed(world, id, ConditionType::Drunk) {
        return wanted;
    }
    let Some(creature) = world.creatures.get(&id) else {
        return wanted;
    };
    let strongest = creature
        .conditions
        .iter()
        .filter(|condition| condition.condition_type == ConditionType::Drunk)
        .map(|condition| condition.sub_id as i32)
        .max();
    let Some(chance) = strongest.map(|strength| strength + 25) else {
        return wanted;
    };
    let roll = crate::combat::normal_random(1, 100);
    if roll > chance {
        return wanted;
    }
    world.broadcast_in_range(
        &creature.position,
        9,
        7,
        WorldToPlayerMessage::CreatureSay {
            creature_id: id,
            name: creature.name.clone(),
            level: 0,
            speak_type: crate::game::chat_constants::TALKTYPE_MONSTER_SAY,
            position: creature.position,
            text: "Hicks!".to_string(),
        },
    );
    stumble(roll, chance).unwrap_or(wanted)
}

/// One fifth of the chance for each side, and one for going straight ahead.
fn stumble(roll: i32, chance: i32) -> Option<Direction> {
    let fifth = chance / 5;
    [Direction::North, Direction::West, Direction::South, Direction::East]
        .into_iter()
        .zip(1..)
        .find_map(|(direction, part)| (roll <= fifth * part).then_some(direction))
}

// ── Fear ─────────────────────────────────────────────────────────────────────

const FLEE_DIRECTIONS: [Direction; 8] = [
    Direction::North,
    Direction::NorthEast,
    Direction::East,
    Direction::SouthEast,
    Direction::South,
    Direction::SouthWest,
    Direction::West,
    Direction::NorthWest,
];

/// First direction to try, away from `from` (C++ `getFleeDirection`). `None`
/// when both share the tile: any free direction will do.
fn flee_direction(position: Position, from: Position) -> Option<usize> {
    let x = i32::from(position.x) - i32::from(from.x);
    let y = i32::from(position.y) - i32::from(from.y);
    match (x, y) {
        (0, 0) => None,
        (1.., 0) => Some(2),
        (1.., i32::MIN..=-1) => Some(0),
        (0, 1..) => Some(4),
        (1.., 1..) => Some(2),
        (i32::MIN..=-1, 0) => Some(6),
        (i32::MIN..=-1, 1..) => Some(4),
        (0, i32::MIN..=-1) => Some(0),
        (i32::MIN..=-1, i32::MIN..=-1) => Some(6),
    }
}

/// Send a frightened player running, trying the longest way first.
fn flee(world: &mut GameWorld, id: CreatureId) {
    const LENGTHS: [i32; 4] = [15, 9, 3, 1];
    const WALK_AHEAD: usize = 2;
    let (Some(player), Some(creature)) = (world.players.get(&id), world.creatures.get(&id)) else {
        return;
    };
    if player.walk_queue.len() >= WALK_AHEAD {
        return;
    }
    let position = creature.position;
    let first = creature
        .conditions
        .iter()
        .find_map(|condition| match condition.effect {
            Effect::Fear { direction, .. } => direction,
            _ => None,
        })
        .unwrap_or_else(|| uniform_random(0, 7) as usize);
    let config = crate::world::pathfinding::PathConfig::default();
    let path = {
        let map = world.map.read();
        (0..FLEE_DIRECTIONS.len()).find_map(|turn| {
            let direction = FLEE_DIRECTIONS[(first + turn) % FLEE_DIRECTIONS.len()];
            LENGTHS.into_iter().find_map(|length| {
                let goal = (0..length).fold(position, |at, _| at + direction);
                let path = crate::world::pathfinding::find_path(position, goal, &map, &config)?;
                (!path.is_empty()).then_some(path)
            })
        })
    };
    if let (Some(path), Some(player)) = (path, world.players.get_mut(&id)) {
        player.walk_queue = path.into();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::creature::Creature;
    use crate::creatures::player::Player;
    use crate::enums::creature::CreatureType;

    const ID: CreatureId = 0x1000_0001;

    fn world() -> GameWorld {
        let mut world = GameWorld::default();
        let mut creature = Creature::new(ID, "Tester".into(), CreatureType::Player);
        (creature.health, creature.health_max) = (500, 500);
        world.creatures.insert(ID, creature);
        world.players.insert(ID, Player::new(1, 1));
        world
    }

    fn has(world: &GameWorld, kind: ConditionType) -> bool {
        world.creatures[&ID].conditions.iter().any(|condition| condition.condition_type == kind)
    }

    #[test]
    fn the_damage_list_goes_down_and_adds_up() {
        for (amount, start) in [(100, 5), (20, 1), (250, 13)] {
            let list = DamageOverTime::spread(amount, start);
            assert_eq!((list[0], list.last()), (start, Some(&1)));
            assert!(list.windows(2).all(|pair| pair[0] >= pair[1]));
            assert!((list.iter().sum::<i32>() - amount).abs() <= start, "{amount}: {list:?}");
        }
    }

    #[test]
    fn a_condition_hits_every_round_and_ends() {
        let mut world = world();
        assert!(add(&mut world, ID, Condition::damage(ConditionType::Fire, 3, 2000, -10)));
        for _ in 0..3 * ms_to_ticks(2000) + 1 {
            process_conditions(&mut world);
        }
        assert_eq!(world.creatures[&ID].health, 470);
        assert!(!has(&world, ConditionType::Fire));
    }

    #[test]
    fn only_a_stronger_condition_replaces_the_old_one() {
        let burn = |value| Condition::damage(ConditionType::Fire, 5, 2000, value);
        assert!(burn(-10).accepts(&burn(-20)));
        assert!(!burn(-20).accepts(&burn(-10)));
        let light = |ticks| Condition::new(ConditionType::InFight, ticks);
        assert!(light(10).accepts(&light(20)));
        assert!(!light(20).accepts(&light(10)));
    }

    #[test]
    fn haste_and_paralyze_do_not_go_together() {
        let mut world = world();
        let speed = |kind, value: f32| {
            let mut condition = Condition::new(kind, 200);
            let formula = SpeedFormula { min_a: 0.0, min_b: value, max_a: 0.0, max_b: value };
            condition.effect = Effect::Speed(formula);
            condition
        };
        assert!(add(&mut world, ID, speed(ConditionType::Haste, 400.0)));
        assert!(add(&mut world, ID, speed(ConditionType::Paralyze, 60.0)));
        assert!(has(&world, ConditionType::Paralyze) && !has(&world, ConditionType::Haste));
        assert!(add(&mut world, ID, speed(ConditionType::Haste, 400.0)));
        assert!(!has(&world, ConditionType::Paralyze));
    }

    #[test]
    fn an_invisible_creature_is_seen_again_when_it_ends() {
        let mut world = world();
        add(&mut world, ID, Condition::new(ConditionType::Invisible, 2));
        assert!(world.creatures[&ID].is_invisible());
        process_conditions(&mut world);
        process_conditions(&mut world);
        assert!(!world.creatures[&ID].is_invisible());
    }

    #[test]
    fn a_script_starts_and_clears_the_wait_of_a_spell() {
        let mut world = world();
        let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
        world.player_senders.insert(ID, sender);
        let mut wait = Condition::new(ConditionType::SpellCooldown, 40);
        wait.sub_id = 284;
        add(&mut world, ID, wait);
        assert_eq!(world.players[&ID].spell_cooldowns.get(&284), Some(&40));
        crate::game::spell_cast::clear_cooldowns(&mut world, ID);
        assert!(world.players[&ID].spell_cooldowns.is_empty());
        let shown = std::iter::from_fn(|| receiver.try_recv().ok()).filter_map(|message| match message {
            WorldToPlayerMessage::SpellCooldown { spell_id, time } => Some((spell_id, time)),
            _ => None,
        });
        assert_eq!(shown.collect::<Vec<_>>(), [(284, 2000), (284, 0)]);
    }
}
