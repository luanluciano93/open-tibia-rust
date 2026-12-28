//! Gem atelier of the Wheel of Destiny: the gems of the player, the grades of
//! their modifiers and what each action costs. C++ `PlayerWheel` (gem part).
//!
//! Gems and grades are kept in the KV store, under the same keys as in C++:
//! `player.<id>.wheel-of-destiny.gems`.

use super::carried::{ITEM_GREATER_FRAGMENT, ITEM_LESSER_FRAGMENT};
use super::wheel::*;
use super::wheel_points::kv_scope;
use super::Player;
use crate::game::kv_store::{KvScope, KvValue};
use rand::Rng;
use std::collections::HashMap;

/// `STORAGEVALUE_GIFT_OF_LIFE_COOLDOWN_WOD`
const STORAGE_GIFT_OF_LIFE_COOLDOWN: i32 = 43200;

const AFFINITY_NAMES: [&str; 4] = ["Green", "Red", "Blue", "Purple"];
const MAX_GRADE: u8 = 3;
/// The index travels as u16 and the client gets a list of all of them.
const MAX_REVEALED_GEMS: usize = 0xFFFF;

/// Basic modifiers in the order of the window. The ids have gaps.
pub const BASIC_MODIFIERS: [u8; 46] = [
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25,
    26, 27, 28, 29, 30, 31, 33, 34, 35, 36, 37, 38, 39, 40, 41, 44, 45, 46, 47, 48,
];
/// What the first modifier of a gem can be.
const FIRST_MODIFIERS: [u8; 20] = [
    3, 5, 6, 4, 30, 31, 37, 48, 38, 41, 39, 40, 33, 34, 35, 36, 44, 45, 46, 47,
];
/// What the second one can be, besides not repeating the first.
const SECOND_MODIFIERS: [u8; 30] = [
    3, 5, 6, 4, 0, 1, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26,
    27, 28, 29, 30,
];

/// Supreme modifiers of a vocation, the general ones first.
pub fn supreme_modifiers(vocation_id: u8) -> Vec<u8> {
    let (general, own): (&[u8], std::ops::RangeInclusive<u8>) = match vocation_base(vocation_id) {
        VOCATION_KNIGHT => (&[0, 1, 2, 3, 5], 6..=23),
        VOCATION_PALADIN => (&[0, 1, 2, 3, 5], 24..=41),
        VOCATION_SORCERER => (&[0, 1, 2, 3, 4, 5], 42..=58),
        VOCATION_DRUID => (&[0, 1, 2, 3, 4, 5], 59..=75),
        VOCATION_MONK => (&[0, 1, 2, 3, 5], 76..=93),
        _ => return Vec::new(),
    };
    general.iter().copied().chain(own).collect()
}

/// Fragments that raise a grade. The value is the one of the 0xE7 packet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WheelFragment {
    Greater = 0,
    Lesser = 1,
}

impl WheelFragment {
    pub fn from_u8(value: u8) -> Option<Self> {
        match value {
            0 => Some(Self::Greater),
            1 => Some(Self::Lesser),
            _ => None,
        }
    }

    pub fn item_id(self) -> u16 {
        match self {
            Self::Greater => ITEM_GREATER_FRAGMENT,
            Self::Lesser => ITEM_LESSER_FRAGMENT,
        }
    }

    /// Gold and fragments to reach a grade.
    fn grade_cost(self, grade: u8) -> Option<(u64, u32)> {
        Some(match (self, grade) {
            (Self::Lesser, 1) => (2_000_000, 5),
            (Self::Lesser, 2) => (5_000_000, 15),
            (Self::Lesser, 3) => (30_000_000, 30),
            (Self::Greater, 1) => (5_000_000, 5),
            (Self::Greater, 2) => (12_000_000, 15),
            (Self::Greater, 3) => (75_000_000, 30),
            _ => return None,
        })
    }
}

fn cost(keys: [&str; 3], quality: u8) -> Option<u64> {
    keys.get(usize::from(quality)).map(|key| crate::config::get_unsigned(key))
}

fn reveal_cost(quality: u8) -> Option<u64> {
    cost(
        [
            "wheelAtelierRevealLesserCost",
            "wheelAtelierRevealRegularCost",
            "wheelAtelierRevealGreaterCost",
        ],
        quality,
    )
}

fn rotate_cost(quality: u8) -> Option<u64> {
    cost(
        [
            "wheelAtelierRotateLesserCost",
            "wheelAtelierRotateRegularCost",
            "wheelAtelierRotateGreaterCost",
        ],
        quality,
    )
}

/// Where a gem goes when its domain is switched. C++
/// `convertWheelGemAffinityToDomain`.
fn next_affinity(affinity: u8) -> u8 {
    match affinity {
        0 => 1,
        1 => 3,
        3 => 2,
        _ => 0,
    }
}

/// C++ `KV::generateUUID`: the time and a counter, so the order of the ids is
/// the order the gems were revealed.
fn new_gem_id() -> String {
    static LAST: std::sync::Mutex<(u128, u64)> = std::sync::Mutex::new((0, 0));
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let mut last = LAST.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    *last = if last.0 == now { (now, last.1 + 1) } else { (now, 0) };
    format!("{:020}-{:012}", now, last.1)
}

fn new_gem(quality: u8, affinity: u8, supremes: &[u8], rng: &mut impl Rng) -> WheelGem {
    let basic_modifier1 = FIRST_MODIFIERS[rng.gen_range(0..FIRST_MODIFIERS.len())];
    let mut basic_modifier2 = 0;
    if quality >= WheelGemQuality::Regular as u8 {
        basic_modifier2 = basic_modifier1;
        while basic_modifier2 == basic_modifier1 {
            basic_modifier2 = SECOND_MODIFIERS[rng.gen_range(0..SECOND_MODIFIERS.len())];
        }
    }
    let supreme_modifier = if quality >= WheelGemQuality::Greater as u8 && !supremes.is_empty() {
        supremes[rng.gen_range(0..supremes.len())]
    } else {
        0
    };
    WheelGem {
        uuid: new_gem_id(),
        locked: false,
        affinity,
        quality,
        basic_modifier1,
        basic_modifier2,
        supreme_modifier,
    }
}

fn gem_to_kv(gem: &WheelGem) -> KvValue {
    let number = |value: u8| KvValue::Int(i64::from(value));
    KvValue::Map(HashMap::from([
        ("uuid".to_string(), KvValue::String(gem.uuid.clone())),
        ("locked".to_string(), KvValue::Bool(gem.locked)),
        ("affinity".to_string(), number(gem.affinity)),
        ("quality".to_string(), number(gem.quality)),
        ("basicModifier1".to_string(), number(gem.basic_modifier1)),
        ("basicModifier2".to_string(), number(gem.basic_modifier2)),
        ("supremeModifier".to_string(), number(gem.supreme_modifier)),
    ]))
}

fn gem_from_kv(uuid: &str, value: &KvValue) -> Option<WheelGem> {
    let KvValue::Map(map) = value else { return None };
    let number = |key: &str| {
        let value = map.get(key).and_then(KvValue::as_f64).unwrap_or(0.0);
        (0.0..=255.0).contains(&value).then_some(value as u8)
    };
    let gem = WheelGem {
        uuid: uuid.to_string(),
        locked: map.get("locked") == Some(&KvValue::Bool(true)),
        affinity: number("affinity")?,
        quality: number("quality")?,
        basic_modifier1: number("basicModifier1")?,
        basic_modifier2: number("basicModifier2")?,
        supreme_modifier: number("supremeModifier")?,
    };
    (!uuid.is_empty() && gem.affinity <= 3 && gem.quality <= 2).then_some(gem)
}

/// Only what changed goes to the database.
fn set_if_changed(scope: &KvScope, key: &str, value: KvValue) {
    if scope.get(key).as_ref() != Some(&value) {
        scope.set(key, value);
    }
}

impl PlayerWheel {
    fn count_max_grades(&mut self, supremes: &[u8]) {
        let basic = BASIC_MODIFIERS.iter().map(|&id| self.basic_grades[usize::from(id)]);
        let supreme = supremes.iter().map(|&id| self.supreme_grades[usize::from(id)]);
        self.mods_max_grade = basic.chain(supreme).filter(|&grade| grade == MAX_GRADE).count() as u16;
    }

    /// Position of a gem in the list the client shows.
    pub fn gem_index(&self, uuid: &str) -> u16 {
        self.revealed_gems
            .iter()
            .position(|gem| gem.uuid == uuid)
            .map_or(0xFF, |index| index as u16)
    }

    /// Put a gem in its domain. The index comes from the client.
    pub fn activate_gem(&mut self, affinity: u8, index: u16) {
        let gem = self
            .revealed_gems
            .get(usize::from(index))
            .filter(|gem| gem.affinity == affinity)
            .cloned();
        if let (Some(gem), Some(slot)) = (gem, self.active_gems.get_mut(usize::from(affinity))) {
            *slot = Some(gem);
        }
    }
}

impl Player {
    fn gems_scope(&self) -> KvScope {
        kv_scope(self.id).scoped("wheel-of-destiny").scoped("gems")
    }

    /// Item id of the gem of a quality for the vocation of the player.
    pub fn wheel_gem_id(&self, quality: u8) -> Option<u16> {
        crate::io::xml::get_vocation(self.vocation as u16)?.wheel_gem_id(quality)
    }

    /// Read gems and grades and work out the bonuses. Call after the slot points
    /// were loaded.
    pub fn load_wheel_gems(&mut self) {
        let scope = self.gems_scope();
        let revealed = scope.scoped("revealed");
        self.wheel.revealed_gems = revealed
            .keys()
            .iter()
            .filter_map(|uuid| gem_from_kv(uuid, &revealed.get(uuid)?))
            .take(MAX_REVEALED_GEMS)
            .collect();
        self.wheel.revealed_gems.sort_by(|a, b| a.uuid.cmp(&b.uuid));

        let active = scope.scoped("active");
        for (affinity, name) in AFFINITY_NAMES.iter().enumerate() {
            let uuid = active.get(name);
            self.wheel.active_gems[affinity] = self
                .wheel
                .revealed_gems
                .iter()
                .find(|gem| uuid.as_ref() == Some(&KvValue::String(gem.uuid.clone())))
                .cloned();
        }

        // The grades of the old blob stay until the KV store has its own.
        let grade = |fragment: &str, id: u8| {
            let value = scope.scoped(fragment).scoped(&id.to_string()).get("grade")?.as_f64()?;
            Some(value.clamp(0.0, f64::from(MAX_GRADE)) as u8)
        };
        for id in BASIC_MODIFIERS {
            if let Some(grade) = grade("Lesser", id) {
                self.wheel.basic_grades[usize::from(id)] = grade;
            }
        }
        let supremes = supreme_modifiers(self.vocation as u8);
        for &id in &supremes {
            if let Some(grade) = grade("Greater", id) {
                self.wheel.supreme_grades[usize::from(id)] = grade;
            }
        }
        for grade in self.wheel.basic_grades.iter_mut().chain(&mut self.wheel.supreme_grades) {
            *grade = (*grade).min(MAX_GRADE);
        }
        self.wheel.count_max_grades(&supremes);
        self.wheel.gift_of_life_cooldown = self
            .get_storage(STORAGE_GIFT_OF_LIFE_COOLDOWN)
            .max(0)
            .into();
        self.wheel.loaded = true;
        self.reload_wheel();
    }

    /// Work out the bonuses again, or take them all away when the player cannot
    /// use the wheel.
    pub fn reload_wheel(&mut self) {
        if self.can_open_wheel() {
            self.wheel.recalculate(self.vocation as u8);
        } else {
            self.wheel.clear_bonuses();
        }
    }

    /// Write gems and grades back. Does nothing when they were never read: that
    /// would delete the ones of the player.
    pub fn save_wheel_gems(&self) {
        if !self.wheel.loaded {
            return;
        }
        let scope = self.gems_scope();
        let revealed = scope.scoped("revealed");
        for uuid in revealed.keys() {
            if !self.wheel.revealed_gems.iter().any(|gem| gem.uuid == uuid) {
                revealed.remove(&uuid);
            }
        }
        for gem in &self.wheel.revealed_gems {
            set_if_changed(&revealed, &gem.uuid, gem_to_kv(gem));
        }
        let active = scope.scoped("active");
        for (name, gem) in AFFINITY_NAMES.iter().zip(&self.wheel.active_gems) {
            match gem {
                Some(gem) => set_if_changed(&active, name, KvValue::String(gem.uuid.clone())),
                None if active.get(name).is_some() => {
                    active.remove(name);
                }
                None => {}
            }
        }
        let save_grade = |fragment: &str, id: u8, grade: u8| {
            if grade > 0 {
                let modifier = scope.scoped(fragment).scoped(&id.to_string());
                set_if_changed(&modifier, "grade", KvValue::Int(i64::from(grade)));
            }
        };
        for id in BASIC_MODIFIERS {
            save_grade("Lesser", id, self.wheel.basic_grades[usize::from(id)]);
        }
        for id in supreme_modifiers(self.vocation as u8) {
            save_grade("Greater", id, self.wheel.supreme_grades[usize::from(id)]);
        }
    }

    pub fn store_gift_of_life_cooldown(&mut self) {
        let left = self.wheel.gift_of_life_cooldown.clamp(0, i64::from(i32::MAX)) as i32;
        if left > 0 || self.get_storage(STORAGE_GIFT_OF_LIFE_COOLDOWN) > 0 {
            self.set_storage(STORAGE_GIFT_OF_LIFE_COOLDOWN, left);
        }
    }

    /// A lesser and a regular gem of each domain, once per character. C++ only
    /// shows them after the next login.
    pub fn add_initial_wheel_gems(&mut self) {
        let scope = self.gems_scope();
        if !self.wheel.loaded || scope.get("initialGems").is_some() {
            return;
        }
        let rng = &mut rand::thread_rng();
        for affinity in 0..4 {
            for quality in [WheelGemQuality::Lesser, WheelGemQuality::Regular] {
                self.wheel.revealed_gems.push(new_gem(quality as u8, affinity, &[], rng));
            }
        }
        // Written now: a crash before the save must not lose them.
        self.save_wheel_gems();
        scope.set("initialGems", KvValue::Bool(true));
    }

    /// Open a gem of the backpack. Returns its place in the list.
    pub fn reveal_wheel_gem(&mut self, quality: u8) -> Option<u16> {
        let item_id = self.wheel_gem_id(quality)?;
        let cost = reveal_cost(quality)?;
        if self.wheel.revealed_gems.len() >= MAX_REVEALED_GEMS
            || self.carried_item_count(item_id) < 1
            || !self.pay_with_bank(cost)
        {
            return None;
        }
        self.remove_carried_items(item_id, 1);
        let supremes = supreme_modifiers(self.vocation as u8);
        let rng = &mut rand::thread_rng();
        let affinity = rng.gen_range(0..4);
        let gem = new_gem(quality, affinity, &supremes, rng);
        let uuid = gem.uuid.clone();
        self.wheel.revealed_gems.push(gem);
        self.wheel.revealed_gems.sort_by(|a, b| a.uuid.cmp(&b.uuid));
        Some(self.wheel.gem_index(&uuid))
    }

    /// Break a gem into fragments. `Ok(false)` when there is no such gem or it is
    /// locked, `Err` when there is no room for the fragments.
    pub fn destroy_wheel_gem(&mut self, index: u16) -> Result<bool, ()> {
        let index = usize::from(index);
        let Some(gem) = self.wheel.revealed_gems.get(index).filter(|gem| !gem.locked) else {
            return Ok(false);
        };
        let rng = &mut rand::thread_rng();
        let (fragment, count) = match gem.quality {
            0 => (WheelFragment::Lesser, rng.gen_range(1..=5)),
            1 => (WheelFragment::Lesser, rng.gen_range(2..=10)),
            _ => (WheelFragment::Greater, rng.gen_range(1..=5)),
        };
        if !self.add_carried_items(fragment.item_id(), count) {
            return Err(());
        }
        self.wheel.revealed_gems.remove(index);
        Ok(true)
    }

    pub fn switch_wheel_gem_domain(&mut self, index: u16) -> bool {
        let index = usize::from(index);
        let Some(gem) = self.wheel.revealed_gems.get(index).filter(|gem| !gem.locked) else {
            return false;
        };
        let affinity = next_affinity(gem.affinity);
        let Some(cost) = rotate_cost(gem.quality) else { return false };
        if !self.pay_with_bank(cost) {
            return false;
        }
        self.wheel.revealed_gems[index].affinity = affinity;
        true
    }

    pub fn toggle_wheel_gem_lock(&mut self, index: u16) -> bool {
        let Some(gem) = self.wheel.revealed_gems.get_mut(usize::from(index)) else {
            return false;
        };
        gem.locked = !gem.locked;
        true
    }

    /// Raise the grade of a modifier, for every gem that has it.
    pub fn improve_wheel_modifier(&mut self, fragment: WheelFragment, position: u8) -> bool {
        let supremes = supreme_modifiers(self.vocation as u8);
        let known = match fragment {
            WheelFragment::Lesser => BASIC_MODIFIERS.contains(&position),
            WheelFragment::Greater => supremes.contains(&position),
        };
        if !known {
            return false;
        }
        let position = usize::from(position);
        let grade = 1 + match fragment {
            WheelFragment::Lesser => self.wheel.basic_grades[position],
            WheelFragment::Greater => self.wheel.supreme_grades[position],
        };
        let Some((gold, count)) = fragment.grade_cost(grade) else { return false };
        let item_id = fragment.item_id();
        let carried = self.carried_item_count(item_id);
        if carried.saturating_add(self.get_stash_item_count(item_id)) < count
            || !self.pay_with_bank(gold)
        {
            return false;
        }
        self.remove_carried_items(item_id, carried.min(count));
        if carried < count {
            self.withdraw_item(item_id, count - carried);
        }
        match fragment {
            WheelFragment::Lesser => self.wheel.basic_grades[position] = grade,
            WheelFragment::Greater => self.wheel.supreme_grades[position] = grade,
        }
        self.wheel.count_max_grades(&supremes);
        self.reload_wheel();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::enums::creature::VocationType;
    use crate::game::kv_store;
    use crate::items::container::Container;
    use crate::items::item::Item;

    fn player(id: u32) -> Player {
        let mut player = Player::new(id, 1);
        player.id = id;
        player.vocation = VocationType::EliteKnight;
        player.wheel.loaded = true;
        let mut backpack = Item::new(2854, 1);
        backpack.container = Some(Box::new(Container::new(2854, 20)));
        player.inventory[3] = Some(backpack);
        player
    }

    #[test]
    fn a_vocation_has_23_supreme_modifiers() {
        for vocation in [1, 2, 3, 4, 5, 6, 7, 8, 9, 10] {
            assert_eq!(supreme_modifiers(vocation).len(), 23);
        }
        assert!(supreme_modifiers(0).is_empty());
    }

    #[test]
    fn modifiers_follow_the_quality() {
        let rng = &mut rand::thread_rng();
        for _ in 0..200 {
            let gem = new_gem(2, 0, &supreme_modifiers(4), rng);
            assert_ne!(gem.basic_modifier1, gem.basic_modifier2);
            assert!(supreme_modifiers(4).contains(&gem.supreme_modifier));
            assert!(WheelGemBasicModifier::from_u8(gem.basic_modifier1).is_some());
            assert!(WheelGemBasicModifier::from_u8(gem.basic_modifier2).is_some());
        }
    }

    #[test]
    fn switching_goes_around_the_four_domains() {
        let mut affinity = 0;
        let mut seen = vec![];
        for _ in 0..4 {
            seen.push(affinity);
            affinity = next_affinity(affinity);
        }
        assert_eq!(affinity, 0);
        seen.sort_unstable();
        assert_eq!(seen, [0, 1, 2, 3]);
    }

    #[test]
    fn gems_and_grades_survive_a_relog() {
        let _guard = kv_store::GLOBAL_KV_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        kv_store::init();
        let mut before = player(910_001);
        before.add_initial_wheel_gems();
        assert_eq!(before.wheel.revealed_gems.len(), 8);
        before.add_initial_wheel_gems();
        assert_eq!(before.wheel.revealed_gems.len(), 8);
        let index = before.wheel.revealed_gems.iter().position(|gem| gem.affinity == 2).unwrap();
        before.wheel.activate_gem(2, index as u16);
        // A gem only fits its own domain.
        before.wheel.activate_gem(1, index as u16);
        assert!(before.wheel.active_gems[1].is_none());
        before.toggle_wheel_gem_lock(0);
        assert_eq!(before.destroy_wheel_gem(0), Ok(false));
        assert_eq!(before.destroy_wheel_gem(1), Ok(true));
        assert!(before.carried_item_count(ITEM_LESSER_FRAGMENT) >= 1);
        before.wheel.basic_grades[3] = 3;
        before.wheel.supreme_grades[6] = 2;
        before.save_wheel_gems();

        let mut after = player(910_001);
        after.load_wheel_gems();
        assert_eq!(after.wheel.revealed_gems.len(), 7);
        assert!(after.wheel.revealed_gems[0].locked);
        assert_eq!(
            after.wheel.active_gems[2].as_ref().map(|gem| &gem.uuid),
            before.wheel.active_gems[2].as_ref().map(|gem| &gem.uuid),
        );
        assert_eq!((after.wheel.basic_grades[3], after.wheel.supreme_grades[6]), (3, 2));
        assert_eq!(after.wheel.mods_max_grade, 1);
    }

    #[test]
    fn nothing_is_written_before_loading() {
        let _guard = kv_store::GLOBAL_KV_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        kv_store::init();
        let mut owner = player(910_002);
        owner.add_initial_wheel_gems();
        let mut unloaded = player(910_002);
        unloaded.wheel.loaded = false;
        unloaded.save_wheel_gems();
        owner.load_wheel_gems();
        assert_eq!(owner.wheel.revealed_gems.len(), 8);
    }

    #[test]
    fn a_grade_costs_gold_and_fragments_of_the_stash_too() {
        let mut player = player(910_003);
        assert!(player.add_carried_items(ITEM_LESSER_FRAGMENT, 3));
        player.balance = 2_000_000;
        assert!(!player.improve_wheel_modifier(WheelFragment::Lesser, 3));
        player.add_item_on_stash(ITEM_LESSER_FRAGMENT, 4);
        assert!(player.improve_wheel_modifier(WheelFragment::Lesser, 3));
        assert_eq!(player.wheel.basic_grades[3], 1);
        assert_eq!(player.balance, 0);
        assert_eq!(player.carried_item_count(ITEM_LESSER_FRAGMENT), 0);
        assert_eq!(player.get_stash_item_count(ITEM_LESSER_FRAGMENT), 2);
        // Ids of the client that do not exist, and modifiers of other vocations.
        assert!(!player.improve_wheel_modifier(WheelFragment::Lesser, 32));
        assert!(!player.improve_wheel_modifier(WheelFragment::Greater, 24));
        assert!(!player.improve_wheel_modifier(WheelFragment::Greater, 255));
    }
}
