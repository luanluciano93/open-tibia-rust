//! Which monster is born at each place of the spawn files.
//!
//! C++ side: `spawnBlock_t::getMonsterType` and `SpawnMonster::startup`
//! (`creatures/monsters/spawns/spawn_monster.cpp`). A place with one kind only is
//! not here: its monster comes back as it was.

use std::collections::HashMap;

use rand::Rng;

use crate::creatures::monster::monster::get_monster_type;
use crate::io::spawns::{SpawnArea, SpawnEntry};
use crate::utils::definitions::Position;

/// A kind of monster and how likely it is.
type Kinds = Vec<(String, u32)>;

#[derive(Debug, Default)]
pub struct SpawnKinds(HashMap<Position, Kinds>);

fn is_boss(name: &str) -> bool {
    get_monster_type(name).is_some_and(|kind| kind.is_boss)
}

fn add(kinds: &mut Kinds, name: &str, weight: u32) {
    match kinds.iter_mut().find(|(other, _)| other.eq_ignore_ascii_case(name)) {
        Some((_, total)) => *total += weight,
        None => kinds.push((name.to_string(), weight)),
    }
}

fn pick(kinds: &Kinds) -> Option<&str> {
    let total: u32 = kinds.iter().map(|(_, weight)| weight).sum();
    let mut at = rand::thread_rng().gen_range(0..total.max(1));
    kinds
        .iter()
        .find(|(_, weight)| {
            let found = at < *weight;
            at = at.saturating_sub(*weight);
            found
        })
        .map(|(name, _)| name.as_str())
}

impl SpawnKinds {
    /// Read the areas, leaving one entry for each place. With `mixed`
    /// (`randomMonsterSpawn`) any place of an area takes any of its monsters,
    /// except the bosses.
    pub fn take_from(areas: &mut [SpawnArea], mixed: bool) -> Self {
        let mut places = HashMap::new();
        for area in areas {
            let mut own: HashMap<Position, Kinds> = HashMap::new();
            let mut first: Vec<SpawnEntry> = Vec::new();
            for entry in std::mem::take(&mut area.entries) {
                let kinds = own.entry(entry.position).or_default();
                if kinds.is_empty() {
                    first.push(entry.clone());
                } else if is_boss(&entry.name) || is_boss(&kinds[0].0) {
                    tracing::error!("{} shares its place {} with a boss", entry.name, entry.position);
                    continue;
                }
                add(kinds, &entry.name, entry.weight);
            }
            area.entries = first;
            if mixed {
                let mut all = Kinds::new();
                let common = own.values().flatten().filter(|(name, _)| !is_boss(name));
                common.for_each(|(name, weight)| add(&mut all, name, *weight));
                own.values_mut().filter(|kinds| !is_boss(&kinds[0].0)).for_each(|kinds| *kinds = all.clone());
            }
            places.extend(own.into_iter().filter(|(_, kinds)| kinds.len() > 1));
        }
        Self(places)
    }

    /// The monster to be born at a place where `name` was. It keeps the variant
    /// of the zone (`variant|name`) when there is one.
    pub fn choose(&self, position: Position, name: &str) -> String {
        let Some(chosen) = self.0.get(&position).and_then(pick) else { return name.to_string() };
        match name.rsplit_once('|') {
            Some((variant, _)) => {
                let varied = format!("{variant}|{chosen}");
                if get_monster_type(&varied).is_some() { varied } else { name.to_string() }
            }
            None => chosen.to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::monster::monster::add_monster_type;
    use crate::utils::definitions::Direction;

    fn entry(name: &str, x: u16, weight: u32) -> SpawnEntry {
        SpawnEntry { name: name.into(), position: Position::new(x, 1, 7), spawntime: 60, weight, direction: Direction::North }
    }

    fn area(entries: Vec<SpawnEntry>) -> Vec<SpawnArea> {
        vec![SpawnArea { center: Position::new(1, 1, 7), radius: 3, entries }]
    }

    #[test]
    fn monsters_of_one_place_take_turns() {
        let mut areas = area(vec![entry("Kinds Rat", 1, 1), entry("Kinds Bug", 1, 0), entry("Kinds Wasp", 2, 1)]);
        let kinds = SpawnKinds::take_from(&mut areas, false);
        assert_eq!(areas[0].entries.len(), 2, "one monster for each place");
        assert_eq!(kinds.0.len(), 1);
        assert_eq!(kinds.choose(Position::new(1, 1, 7), "Kinds Bug"), "Kinds Rat", "the other weighs 0");
        assert_eq!(kinds.choose(Position::new(2, 1, 7), "Kinds Wasp"), "Kinds Wasp");
    }

    #[test]
    fn mixed_areas_leave_the_bosses_alone() {
        add_monster_type("Kinds King", |kind| kind.is_boss = true);
        let entries = vec![entry("Kinds Rat", 1, 1), entry("Kinds Bug", 2, 3), entry("Kinds King", 3, 1)];
        let kinds = SpawnKinds::take_from(&mut area(entries), true);
        let expected = |x| {
            let mut kinds = kinds.0.get(&Position::new(x, 1, 7)).cloned().unwrap_or_default();
            kinds.sort();
            kinds
        };
        let both = vec![("Kinds Bug".to_string(), 3), ("Kinds Rat".to_string(), 1)];
        assert_eq!((expected(1), expected(2), expected(3)), (both.clone(), both, vec![]));
    }
}
