//! Badge system — cosmetic icons on player profile.
//! Storage keys: 110000-110999

use std::collections::HashMap;

const BASE: i32 = 110_000;

pub fn has(storage: &HashMap<i32, i32>, badge_id: u16) -> bool {
    storage
        .get(&(BASE + badge_id as i32))
        .map(|&v| v > 0)
        .unwrap_or(false)
}

pub fn add(storage: &mut HashMap<i32, i32>, badge_id: u16) {
    storage.insert(BASE + badge_id as i32, 1);
}

pub fn remove(storage: &mut HashMap<i32, i32>, badge_id: u16) {
    storage.remove(&(BASE + badge_id as i32));
}

pub fn get_all(storage: &HashMap<i32, i32>) -> Vec<u16> {
    storage
        .iter()
        .filter(|(&k, &v)| k >= BASE && k < BASE + 1000 && v > 0)
        .map(|(&k, _)| (k - BASE) as u16)
        .collect()
}
