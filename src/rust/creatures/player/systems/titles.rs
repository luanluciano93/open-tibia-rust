//! Title system — display titles on character.
//! Storage keys: 111000-111999

use std::collections::HashMap;

const BASE: i32 = 111_000;
const ACTIVE_KEY: i32 = 111_999;

pub fn has(storage: &HashMap<i32, i32>, title_id: u16) -> bool {
    storage
        .get(&(BASE + title_id as i32))
        .map(|&v| v > 0)
        .unwrap_or(false)
}

pub fn add(storage: &mut HashMap<i32, i32>, title_id: u16) {
    storage.insert(BASE + title_id as i32, 1);
}

pub fn set_active(storage: &mut HashMap<i32, i32>, title_id: u16) {
    storage.insert(ACTIVE_KEY, title_id as i32);
}

pub fn get_active(storage: &HashMap<i32, i32>) -> u16 {
    storage.get(&ACTIVE_KEY).copied().unwrap_or(0) as u16
}

pub fn get_all(storage: &HashMap<i32, i32>) -> Vec<u16> {
    storage
        .iter()
        .filter(|(&k, &v)| k >= BASE && k < ACTIVE_KEY && v > 0)
        .map(|(&k, _)| (k - BASE) as u16)
        .collect()
}
