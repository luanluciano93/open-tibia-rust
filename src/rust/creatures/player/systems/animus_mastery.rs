//! Animus Mastery — creature mastery from bestiary completion.
//! Maps to C++ `src/creatures/players/animus_mastery/` (119 lines).
//! Storage keys: 113000-113999

use std::collections::HashMap;

const BASE: i32 = 113_000;
const POINTS_KEY: i32 = 113_999;

/// Animus Mastery state.
#[derive(Debug, Clone, Default)]
pub struct AnimusMastery {
    pub total_points: u32,
    pub unlocked_masteries: Vec<u16>,
}

impl AnimusMastery {
    pub fn new() -> Self { Self::default() }

    /// Load from player storage.
    pub fn load_from_storage(&mut self, storage: &HashMap<i32, i32>) {
        self.total_points = storage.get(&POINTS_KEY).copied().unwrap_or(0).max(0) as u32;
        self.unlocked_masteries.clear();
        for (&key, &val) in storage.iter() {
            if key >= BASE && key < POINTS_KEY && val > 0 {
                self.unlocked_masteries.push((key - BASE) as u16);
            }
        }
    }

    /// Save to player storage.
    pub fn save_to_storage(&self, storage: &mut HashMap<i32, i32>) {
        storage.insert(POINTS_KEY, self.total_points as i32);
        for &mastery_id in &self.unlocked_masteries {
            storage.insert(BASE + mastery_id as i32, 1);
        }
    }

    /// Add mastery points from bestiary completion.
    pub fn add_points(&mut self, points: u32) {
        self.total_points += points;
    }

    /// Unlock a specific mastery.
    pub fn unlock(&mut self, mastery_id: u16) -> bool {
        if !self.unlocked_masteries.contains(&mastery_id) {
            self.unlocked_masteries.push(mastery_id);
            true
        } else {
            false
        }
    }

    /// Check if a mastery is unlocked.
    pub fn has_mastery(&self, mastery_id: u16) -> bool {
        self.unlocked_masteries.contains(&mastery_id)
    }
}

// Legacy helpers
pub fn get_points(storage: &HashMap<i32, i32>) -> u32 {
    storage.get(&POINTS_KEY).copied().unwrap_or(0).max(0) as u32
}
pub fn add_points(storage: &mut HashMap<i32, i32>, points: u32) {
    let current = get_points(storage);
    storage.insert(POINTS_KEY, (current + points) as i32);
}
pub fn has_mastery(storage: &HashMap<i32, i32>, mastery_id: u16) -> bool {
    storage.get(&(BASE + mastery_id as i32)).map(|&v| v > 0).unwrap_or(false)
}
pub fn unlock(storage: &mut HashMap<i32, i32>, mastery_id: u16) {
    storage.insert(BASE + mastery_id as i32, 1);
}
