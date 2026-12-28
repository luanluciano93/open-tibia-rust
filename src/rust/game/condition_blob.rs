//! Conditions in the `players.conditions` column, in the format of Crystal.
//!
//! Each condition is a list of attributes, one byte of kind plus its value, up
//! to 254 (C++ `Condition::serialize`). Older versions of this server wrote
//! their own list, which starts with `RCON`; it is still read.

use crate::enums::combat::ConditionType as StoredType;
use crate::game::condition_system::{
    ms_to_ticks, Condition, ConditionType, DamageOverTime, Effect, Round, MS_PER_TICK,
};
use crate::items::abilities::COMBAT_COUNT;
use crate::utils::definitions::Outfit;

const TYPE: u8 = 1;
const ID: u8 = 2;
const TICKS: u8 = 3;
const HEALTH_TICKS: u8 = 4;
const HEALTH_GAIN: u8 = 5;
const MANA_TICKS: u8 = 6;
const MANA_GAIN: u8 = 7;
const DELAYED: u8 = 8;
const OWNER: u8 = 9;
const ROUND: u8 = 10;
const SPEED_DELTA: u8 = 11;
const MIN_A: u8 = 12;
const MIN_B: u8 = 13;
const MAX_A: u8 = 14;
const MAX_B: u8 = 15;
const LIGHT_COLOR: u8 = 16;
const LIGHT_LEVEL: u8 = 17;
const LIGHT_TICKS: u8 = 18;
const LIGHT_INTERVAL: u8 = 19;
const SOUL_TICKS: u8 = 20;
const SOUL_GAIN: u8 = 21;
const SKILL: u8 = 22;
const STAT: u8 = 23;
const BUFF: u8 = 24;
const OUTFIT: u8 = 25;
const PERIODIC: u8 = 26;
const IS_BUFF: u8 = 27;
const SUB_ID: u8 = 28;
const MANA_SHIELD: u8 = 29;
const ADD_SOUND: u8 = 30;
const TICK_SOUND: u8 = 31;
const ABSORBS: u8 = 32;
const INCREASES: u8 = 33;
const CHARM_CHANCE: u8 = 34;
const PERSISTENT: u8 = 35;
const END: u8 = 254;

/// `sizeof(Outfit_t)`; what comes after the mount colors is not used here.
const OUTFIT_SIZE: usize = 28;
const OLD_MAGIC: &[u8] = b"RCON";

struct Writer(Vec<u8>);

impl Writer {
    fn byte(&mut self, kind: u8, value: u8) {
        self.0.extend([kind, value]);
    }

    fn int(&mut self, kind: u8, value: i32) {
        self.0.push(kind);
        self.0.extend(value.to_le_bytes());
    }

    fn ticks(&mut self, kind: u8, ticks: u32) {
        self.int(kind, (ticks as i32).saturating_mul(MS_PER_TICK));
    }

    fn float(&mut self, kind: u8, value: f32) {
        self.0.push(kind);
        self.0.extend(value.to_le_bytes());
    }

    fn elements(&mut self, kind: u8, values: &[i32; COMBAT_COUNT]) {
        self.0.push(kind);
        for (index, value) in values.iter().enumerate() {
            self.0.push(index as u8);
            self.0.extend(value.to_le_bytes());
        }
    }
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (head, rest) = self.0.split_first_chunk::<N>()?;
        self.0 = rest;
        Some(*head)
    }

    fn byte(&mut self) -> Option<u8> {
        self.take::<1>().map(|[byte]| byte)
    }

    fn int(&mut self) -> Option<i32> {
        self.take().map(i32::from_le_bytes)
    }

    fn float(&mut self) -> Option<f32> {
        self.take().map(f32::from_le_bytes)
    }

    fn ticks(&mut self) -> Option<u32> {
        self.int().map(ms_to_ticks)
    }

    fn elements(&mut self, values: &mut [i32; COMBAT_COUNT]) -> Option<()> {
        for _ in 0..COMBAT_COUNT {
            let index = usize::from(self.byte()?);
            let value = self.int()?;
            *values.get_mut(index)? = value;
        }
        Some(())
    }
}

/// Conditions of a player that stay after logout.
pub fn serialize(conditions: &[Condition]) -> Vec<u8> {
    let mut out = Writer(Vec::new());
    for condition in conditions.iter().filter(|condition| condition.is_saved()) {
        write(&mut out, condition);
    }
    out.0
}

fn write(out: &mut Writer, condition: &Condition) {
    out.byte(TYPE, condition.condition_type.as_legacy() as u8);
    out.int(ID, i32::from(condition.condition_id));
    out.int(TICKS, condition.ticks_ms());
    out.byte(IS_BUFF, u8::from(condition.buff));
    out.int(SUB_ID, condition.sub_id as i32);
    out.0.extend([TICK_SOUND, 0, 0, ADD_SOUND, 0, 0]);
    out.byte(PERSISTENT, u8::from(condition.persistent));
    match &condition.effect {
        Effect::Damage(damage) => {
            out.byte(DELAYED, u8::from(damage.delayed));
            out.int(PERIODIC, damage.periodic);
            for round in &damage.rounds {
                out.0.push(ROUND);
                for value in [
                    round.left as i32 * MS_PER_TICK,
                    round.value,
                    round.interval as i32 * MS_PER_TICK,
                ] {
                    out.0.extend(value.to_le_bytes());
                }
            }
        }
        Effect::Speed(formula) => {
            out.int(SPEED_DELTA, condition.speed_delta);
            out.float(MIN_A, formula.min_a);
            out.float(MIN_B, formula.min_b);
            out.float(MAX_A, formula.max_a);
            out.float(MAX_B, formula.max_b);
        }
        Effect::Attributes(attributes) => {
            attributes.skills.iter().for_each(|value| out.int(SKILL, *value));
            attributes.stats.iter().for_each(|value| out.int(STAT, *value));
            attributes.buffs.iter().for_each(|value| out.int(BUFF, *value));
            out.elements(ABSORBS, &attributes.absorbs);
            out.elements(INCREASES, &attributes.increases);
            out.byte(CHARM_CHANCE, attributes.charm_chance as i8 as u8);
        }
        Effect::Outfit(outfit) => {
            out.0.push(OUTFIT);
            out.0.extend(outfit_bytes(outfit));
        }
        Effect::Light { level, color, elapsed, interval } => {
            out.int(LIGHT_COLOR, i32::from(*color));
            out.int(LIGHT_LEVEL, i32::from(*level));
            out.ticks(LIGHT_TICKS, *elapsed);
            out.ticks(LIGHT_INTERVAL, *interval);
        }
        Effect::Regeneration(regen) => {
            out.ticks(HEALTH_TICKS, regen.health_interval);
            out.int(HEALTH_GAIN, regen.health_gain);
            out.ticks(MANA_TICKS, regen.mana_interval);
            out.int(MANA_GAIN, regen.mana_gain);
        }
        Effect::Soul { gain, interval, .. } => {
            out.int(SOUL_GAIN, *gain);
            out.ticks(SOUL_TICKS, *interval);
        }
        Effect::ManaShield(capacity) => out.int(MANA_SHIELD, *capacity as i32),
        Effect::Fear { .. } | Effect::None => {}
    }
    out.0.push(END);
}

fn outfit_bytes(outfit: &Outfit) -> [u8; OUTFIT_SIZE] {
    let mut bytes = [0; OUTFIT_SIZE];
    bytes[0..2].copy_from_slice(&outfit.look_type.to_le_bytes());
    bytes[2..4].copy_from_slice(&outfit.look_type_ex.to_le_bytes());
    bytes[4..6].copy_from_slice(&outfit.look_mount.to_le_bytes());
    bytes[6..15].copy_from_slice(&[
        outfit.look_head,
        outfit.look_body,
        outfit.look_legs,
        outfit.look_feet,
        outfit.look_addons,
        outfit.look_mount_head,
        outfit.look_mount_body,
        outfit.look_mount_legs,
        outfit.look_mount_feet,
    ]);
    bytes
}

fn outfit_from(bytes: [u8; OUTFIT_SIZE]) -> Outfit {
    Outfit {
        look_type: u16::from_le_bytes([bytes[0], bytes[1]]),
        look_type_ex: u16::from_le_bytes([bytes[2], bytes[3]]),
        look_mount: u16::from_le_bytes([bytes[4], bytes[5]]),
        look_head: bytes[6],
        look_body: bytes[7],
        look_legs: bytes[8],
        look_feet: bytes[9],
        look_addons: bytes[10],
        look_mount_head: bytes[11],
        look_mount_body: bytes[12],
        look_mount_legs: bytes[13],
        look_mount_feet: bytes[14],
    }
}

/// Read the column. Whatever comes after something unknown is left out, as in C++.
pub fn deserialize(blob: &[u8]) -> Vec<Condition> {
    if let Some(old) = blob.strip_prefix(OLD_MAGIC) {
        return deserialize_old(old);
    }
    let mut input = Reader(blob);
    let mut conditions = Vec::new();
    while !input.0.is_empty() {
        let Some(condition) = read(&mut input) else {
            break;
        };
        conditions.push(condition);
    }
    conditions
}

fn read(input: &mut Reader) -> Option<Condition> {
    (input.byte()? == TYPE).then_some(())?;
    let kind = ConditionType::from_legacy(StoredType::from_u8(input.byte()?)?)?;
    let mut condition = Condition::new(kind, 0);
    (input.byte()? == ID).then_some(())?;
    condition.condition_id = input.int()? as i8;
    (input.byte()? == TICKS).then_some(())?;
    let ticks_ms = input.int()?;
    condition.set_ticks_ms(ticks_ms);
    if matches!(condition.effect, Effect::Damage(_)) {
        // The rounds bring the time of a damage condition.
        condition.ticks_remaining = 0;
    }
    let (mut skill, mut stat, mut buff) = (0, 0, 0);
    loop {
        let attribute = input.byte()?;
        match (&mut condition.effect, attribute) {
            (_, END) => return Some(condition),
            (_, IS_BUFF) => condition.buff = input.byte()? != 0,
            (_, SUB_ID) => condition.sub_id = input.int()? as u32,
            (_, TICK_SOUND | ADD_SOUND) => {
                input.take::<2>()?;
            }
            (_, PERSISTENT) => condition.persistent = input.byte()? != 0,
            (Effect::Damage(damage), DELAYED) => damage.delayed = input.byte()? != 0,
            (Effect::Damage(damage), PERIODIC) => {
                damage.periodic = input.int()?;
                if damage.periodic != 0 {
                    condition.set_ticks_ms(ticks_ms);
                }
            }
            (Effect::Damage(_), OWNER) => {
                input.int()?;
            }
            (Effect::Damage(damage), ROUND) => {
                let left = input.ticks()?;
                let value = input.int()?;
                let interval = input.ticks()?;
                damage.rounds.push_back(Round { value, interval, left });
                condition.ticks_remaining = condition.ticks_remaining.saturating_add(interval);
            }
            (Effect::Speed(_), SPEED_DELTA) => condition.speed_delta = input.int()?,
            (Effect::Speed(formula), MIN_A) => formula.min_a = input.float()?,
            (Effect::Speed(formula), MIN_B) => formula.min_b = input.float()?,
            (Effect::Speed(formula), MAX_A) => formula.max_a = input.float()?,
            (Effect::Speed(formula), MAX_B) => formula.max_b = input.float()?,
            (Effect::Attributes(bonus), SKILL) => {
                *bonus.skills.get_mut(skill)? = input.int()?;
                skill += 1;
            }
            (Effect::Attributes(bonus), STAT) => {
                *bonus.stats.get_mut(stat)? = input.int()?;
                stat += 1;
            }
            (Effect::Attributes(bonus), BUFF) => {
                *bonus.buffs.get_mut(buff)? = input.int()?;
                buff += 1;
            }
            (Effect::Attributes(bonus), ABSORBS) => input.elements(&mut bonus.absorbs)?,
            (Effect::Attributes(bonus), INCREASES) => input.elements(&mut bonus.increases)?,
            (Effect::Attributes(bonus), CHARM_CHANCE) => {
                bonus.charm_chance = i32::from(input.byte()? as i8);
            }
            (Effect::Outfit(outfit), OUTFIT) => *outfit = outfit_from(input.take()?),
            (Effect::Light { color, .. }, LIGHT_COLOR) => *color = input.int()? as u8,
            (Effect::Light { level, .. }, LIGHT_LEVEL) => *level = input.int()?.clamp(1, 255) as u8,
            (Effect::Light { elapsed, .. }, LIGHT_TICKS) => *elapsed = input.ticks()?,
            (Effect::Light { interval, .. }, LIGHT_INTERVAL) => *interval = input.ticks()?,
            (Effect::Regeneration(regen), HEALTH_TICKS) => regen.health_interval = input.ticks()?,
            (Effect::Regeneration(regen), HEALTH_GAIN) => regen.health_gain = input.int()?,
            (Effect::Regeneration(regen), MANA_TICKS) => regen.mana_interval = input.ticks()?,
            (Effect::Regeneration(regen), MANA_GAIN) => regen.mana_gain = input.int()?,
            (Effect::Soul { gain, .. }, SOUL_GAIN) => *gain = input.int()?,
            (Effect::Soul { interval, .. }, SOUL_TICKS) => *interval = input.ticks()?,
            (Effect::ManaShield(capacity), MANA_SHIELD) => *capacity = input.int()? as u32,
            _ => return None,
        }
    }
}

/// `RCON`, a count and 17 bytes per condition: type, time left, interval, value
/// per round and time to the next one, in server ticks.
fn deserialize_old(blob: &[u8]) -> Vec<Condition> {
    let mut input = Reader(blob);
    let count = input.take().map_or(0, u16::from_le_bytes);
    (0..count)
        .map_while(|_| {
            let kind = input.byte()?;
            let time = input.int()? as u32;
            let interval = (input.int()? as u32).max(1);
            let value = input.int()?;
            input.int()?;
            Some((ConditionType::from_legacy(StoredType::from_u8(kind)?), time, interval, value))
        })
        .filter_map(|(kind, time, interval, value)| {
            let mut condition = Condition::new(kind?, time);
            match &mut condition.effect {
                Effect::Damage(damage) => {
                    let rounds = (time / interval).min(1000);
                    let round = Round { value, interval, left: interval };
                    *damage = DamageOverTime {
                        rounds: (0..rounds).map(|_| round).collect(),
                        ..Default::default()
                    };
                    condition.ticks_remaining = rounds * interval;
                }
                Effect::Regeneration(regen) => {
                    (regen.health_gain, regen.health_interval) = (value, interval);
                }
                _ => {}
            }
            Some(condition)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_effect_survives_the_column() {
        let mut attributes = Condition::new(ConditionType::Attributes, 200).with_sub_id(7);
        attributes.buff = true;
        attributes.set_param(24, 5);
        attributes.set_param(30, 2);
        let mut speed = Condition::new(ConditionType::Haste, 100).with_speed_delta(80);
        speed.condition_id = 0;
        let mut regen = Condition::new(ConditionType::Regeneration, 60);
        regen.set_param(4, 20);
        regen.set_param(5, 3000);
        let mut light = Condition::new(ConditionType::Light, 400);
        light.set_param(10, 6);
        light.set_param(11, 215);
        let outfit = Outfit { look_type: 230, look_mount_feet: 9, ..Default::default() };
        let all = vec![
            Condition::damage(ConditionType::Poison, 3, 2000, -5),
            attributes,
            speed,
            regen,
            light,
            Condition::new(ConditionType::Outfit, 50).with_effect(Effect::Outfit(outfit)),
            Condition::new(ConditionType::ManaShield, 50).with_effect(Effect::ManaShield(300)),
            Condition::new(ConditionType::InFight, 1200),
        ];
        assert_eq!(deserialize(&serialize(&all)), all);
    }

    #[test]
    fn bytes_match_the_ones_crystal_writes() {
        let bytes = serialize(&[Condition::new(ConditionType::Drunk, 20).with_sub_id(3)]);
        let expected = [
            1, 12, // type
            2, 255, 255, 255, 255, // id
            3, 232, 3, 0, 0, // 1000 ms
            27, 0, // buff
            28, 3, 0, 0, 0, // sub id
            31, 0, 0, 30, 0, 0, // sounds
            35, 0, // persistent
            254,
        ];
        assert_eq!(bytes, expected);
    }

    #[test]
    fn conditions_of_items_and_permanent_ones_are_not_saved() {
        let ring = Condition::new(ConditionType::Haste, 100).with_condition_id(9);
        let forever = Condition::new(ConditionType::Regeneration, u32::MAX);
        let mut taint = Condition::new(ConditionType::Bakragore, u32::MAX);
        assert!(serialize(&[ring, forever, taint.clone()]).is_empty());
        taint.persistent = true;
        assert_eq!(deserialize(&serialize(&[taint.clone()])), vec![taint]);
    }

    #[test]
    fn the_old_column_is_still_read() {
        let mut blob = b"RCON".to_vec();
        blob.extend(1_u16.to_le_bytes());
        blob.push(2);
        for value in [120_i32, 40, -10, 0] {
            blob.extend(value.to_le_bytes());
        }
        let read = deserialize(&blob);
        assert_eq!(read.len(), 1);
        assert_eq!(read[0].condition_type, ConditionType::Fire);
        assert_eq!(read[0].ticks_remaining, 120);
        assert!(matches!(&read[0].effect, Effect::Damage(damage) if damage.rounds.len() == 3));
    }

    #[test]
    fn broken_bytes_do_not_panic() {
        let whole = serialize(&[Condition::damage(ConditionType::Energy, 2, 2000, -30)]);
        for length in 0..whole.len() {
            assert!(deserialize(&whole[..length]).is_empty());
        }
        assert!(deserialize(&[9, 9, 9]).is_empty());
    }
}
