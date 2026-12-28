//! Animus mastery: the creatures whose soul core the player beat in the
//! soulpit, which give more experience. C++ `AnimusMastery`.

use crate::creatures::monster::monster::MONSTER_TYPES;
use crate::network::output::OutputMessage;

/// Monster names in lower case, in the order they were mastered.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AnimusMastery {
    monsters: Vec<String>,
}

impl AnimusMastery {
    /// Column `players.animus_mastery`: each name with its length before it.
    pub fn from_blob(mut blob: &[u8]) -> Self {
        let mut mastery = Self::default();
        while let Some((size, rest)) = blob.split_first_chunk::<2>() {
            let size = usize::from(u16::from_le_bytes(*size));
            let Some(name) = rest.get(..size) else {
                break;
            };
            mastery.add(&String::from_utf8_lossy(name));
            blob = &rest[size..];
        }
        mastery
    }

    pub fn to_blob(&self) -> Vec<u8> {
        let mut blob = Vec::new();
        for name in &self.monsters {
            blob.extend_from_slice(&(name.len() as u16).to_le_bytes());
            blob.extend_from_slice(name.as_bytes());
        }
        blob
    }

    pub fn has(&self, monster: &str) -> bool {
        let name = monster.to_lowercase();
        self.monsters.contains(&name)
    }

    pub fn add(&mut self, monster: &str) {
        let name = monster.to_lowercase();
        if !name.is_empty() && name.len() <= usize::from(u16::MAX) && !self.monsters.contains(&name) {
            self.monsters.push(name);
        }
    }

    pub fn remove(&mut self, monster: &str) {
        let name = monster.to_lowercase();
        self.monsters.retain(|known| *known != name);
    }

    pub fn points(&self) -> u16 {
        self.monsters.len().min(usize::from(u16::MAX)) as u16
    }

    /// What multiplies the experience of a mastered monster.
    pub fn experience_multiplier(&self) -> f64 {
        use crate::config::{get_float, get_unsigned};
        let step = get_unsigned("animusMasteryMonstersToIncreaseXpMultiplier").max(1);
        let steps = (u64::from(self.points()) / step) as f64;
        let bonus = get_float("animusMasteryMonsterXpMultiplier")
            + steps * get_float("animusMasteryMonstersXpMultiplier");
        (1.0 + bonus / 100.0).min(get_float("animusMasteryMaxMonsterXpMultiplier"))
    }

    /// The experience of a kill and what the message says after it, empty for
    /// a creature not mastered. C++ part of `Player::addExperience`.
    pub fn raise_experience(&self, monster: &str, experience: u64) -> (u64, String) {
        if !self.has(monster) {
            return (experience, String::new());
        }
        let multiplier = self.experience_multiplier();
        let raised = (experience as f64 * multiplier) as u64;
        (raised, format!(" (animus mastery bonus {:.1}%)", (multiplier - 1.0) * 100.0))
    }

    /// The bonus as the bestiary shows it, in tenths of percent.
    pub fn shown_bonus(&self, monster: &str) -> u16 {
        if self.has(monster) {
            ((self.experience_multiplier() - 1.0) * 1000.0).round() as u16
        } else {
            0
        }
    }
}

/// 0xBA: races with their soul core mastered.
pub fn write_soul_seals(msg: &mut OutputMessage, mastery: &AnimusMastery) {
    let races: Vec<u16> = MONSTER_TYPES.get().map_or_else(Vec::new, |types| {
        let monsters = mastery.monsters.iter().filter_map(|name| types.get(name));
        monsters.map(|monster| monster.race_id).filter(|&race_id| race_id != 0).collect()
    });
    msg.write_u8(0xBA);
    msg.write_u16(races.len() as u16);
    for race_id in races {
        msg.write_u16(race_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_have_no_case_and_survive_the_database() {
        let mut mastery = AnimusMastery::default();
        for name in ["Demon", "dragon Lord", "DEMON"] {
            mastery.add(name);
        }
        assert_eq!(mastery.points(), 2);
        let blob = mastery.to_blob();
        assert_eq!(&blob[..7], b"\x05\0demon");
        assert_eq!(AnimusMastery::from_blob(&blob), mastery);
        assert_eq!(AnimusMastery::from_blob(&blob[..10]).points(), 1);
        mastery.remove("deMon");
        assert!(!mastery.has("demon") && mastery.has("Dragon Lord"));
    }
}
