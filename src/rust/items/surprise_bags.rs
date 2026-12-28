//! Extra monster drops of data/items/bags.xml (`dropSurpriseBagsFromMonsters`).
//! C++ `Items::setItemBag` and `Items::rollSurpriseBagLoot`.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::OnceLock;

use anyhow::Context;
use quick_xml::events::Event;
use quick_xml::Reader;
use rand::Rng;

use crate::creatures::monster::monster::MonsterType;

#[derive(Debug, Clone, Default, PartialEq)]
struct Bag {
    chance: f64,
    min: u16,
    max: u16,
    class: String,
    race_id: u32,
    boss_only: bool,
}

static BAGS: OnceLock<BTreeMap<u16, Bag>> = OnceLock::new();

/// Load the file; returns how many items may drop.
pub fn load(path: &Path) -> anyhow::Result<usize> {
    let text = std::fs::read_to_string(path)
        .with_context(|| format!("Failed to read {}", path.display()))?;
    let bags = parse(&text)?;
    let count = bags.len();
    let _ = BAGS.set(bags);
    Ok(count)
}

/// One entry per item: as in C++, the last one of an item wins.
fn parse(text: &str) -> anyhow::Result<BTreeMap<u16, Bag>> {
    let mut reader = Reader::from_str(text);
    let mut bags = BTreeMap::new();
    loop {
        let element = match reader.read_event()? {
            Event::Eof => break,
            Event::Empty(element) | Event::Start(element) => element,
            _ => continue,
        };
        if element.name().as_ref() != b"bag" {
            continue;
        }
        let text = |name: &str| {
            let attribute = element.try_get_attribute(name).ok().flatten()?;
            attribute.unescape_value().ok().map(|value| value.into_owned())
        };
        let amount = |name| text(name).and_then(|v| v.parse::<u16>().ok()).unwrap_or(1).max(1);
        let Some(item_id) = text("itemid").and_then(|id| id.parse::<u16>().ok()) else {
            tracing::warn!("bags.xml: a bag has no item id");
            continue;
        };
        let min = amount("minAmount");
        bags.insert(
            item_id,
            Bag {
                chance: text("chance").and_then(|v| v.parse().ok()).unwrap_or(0.0),
                min,
                max: amount("maxAmount").max(min),
                class: text("class").unwrap_or_default().to_lowercase(),
                race_id: text("raceId").and_then(|v| v.parse().ok()).unwrap_or(0),
                boss_only: text("bossOnly").is_some_and(|v| matches!(v.as_str(), "true" | "1")),
            },
        );
    }
    Ok(bags)
}

fn applies(bag: &Bag, is_boss: bool, race_id: u32, class: &str) -> bool {
    bag.chance > 0.0
        && bag.boss_only == is_boss
        && (bag.race_id == 0 || bag.race_id == race_id)
        && (bag.class.is_empty() || bag.class == class.to_lowercase())
}

/// C++ `normal_random`: a bell curve in the middle of the range.
pub fn normal_random(min: u32, max: u32) -> u32 {
    if max <= min {
        return min;
    }
    let mut rng = rand::thread_rng();
    let value = loop {
        // Box-Muller, mean 0.5 and deviation 0.25.
        let (u, v): (f64, f64) = (1.0 - rng.gen::<f64>(), rng.gen());
        let normal = (-2.0 * u.ln()).sqrt() * (std::f64::consts::TAU * v).cos();
        let value = 0.5 + normal * 0.25;
        if (0.0..=1.0).contains(&value) {
            break value;
        }
    };
    min + (value * f64::from(max - min)).round() as u32
}

/// Items and amounts a monster drops on top of its loot.
pub fn roll(kind: &MonsterType) -> Vec<(u16, u16)> {
    if !crate::config::get_boolean("dropSurpriseBagsFromMonsters") {
        return Vec::new();
    }
    let is_boss = kind.is_boss || kind.is_bosstiary;
    let race_id = u32::from(kind.race_id);
    BAGS.get()
        .into_iter()
        .flatten()
        .filter(|(_, bag)| applies(bag, is_boss, race_id, &kind.bestiary_class))
        .filter(|(_, bag)| f64::from(normal_random(0, 100)) <= bag.chance)
        .map(|(&item_id, bag)| (item_id, normal_random(bag.min.into(), bag.max.into()) as u16))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bag_drops_only_from_its_monsters() {
        let bags = parse(
            r#"<bags>
                <bag itemid="1" name="a" chance="5"/>
                <bag itemid="2" name="b" chance="15" class="Dragon"/>
                <bag itemid="3" name="c" chance="100" raceId="7"/>
                <bag itemid="3" name="c" chance="100" bossOnly="true"/>
                <bag itemid="4" name="d" chance="100" maxAmount="100"/>
            </bags>"#,
        )
        .unwrap();
        let drops = |is_boss, race, class| -> Vec<u16> {
            let matching = bags.iter().filter(|(_, bag)| applies(bag, is_boss, race, class));
            matching.map(|(&id, _)| id).collect()
        };
        assert_eq!(drops(false, 7, "Undead"), [1, 4]);
        assert_eq!(drops(false, 0, "dragon"), [1, 2, 4]);
        assert_eq!(drops(true, 0, ""), [3]);
        assert_eq!((bags[&4].min, bags[&4].max), (1, 100));
        assert!((0..200).all(|_| (3..=9).contains(&normal_random(3, 9))));
    }
}
