//! Attached effects — wings, auras, visual effects on creatures.
//! Maps to C++ `src/creatures/players/components/player_attached_effects.cpp`.
//!
//! Storage keys:
//! - 112000: current active effect ID
//! - 112001: current wing ID
//! - 112002: wing toggle cooldown timestamp

use std::collections::HashMap;

const KEY_EFFECT: i32 = 112_000;
const KEY_WING: i32 = 112_001;
const _KEY_WING_COOLDOWN: i32 = 112_002;
const WING_TOGGLE_COOLDOWN_MS: u64 = 3000; // 3 seconds anti-spam

/// Player attached effects state.
#[derive(Debug, Clone, Default)]
pub struct PlayerAttachedEffects {
    pub current_effect: u16,
    pub current_wing: u16,
    pub unlocked_wings: Vec<u16>,
    pub last_wing_toggle: u64,
}

impl PlayerAttachedEffects {
    pub fn new() -> Self {
        Self::default()
    }

    /// Load from player storage.
    pub fn load_from_storage(&mut self, storage: &HashMap<i32, i32>) {
        self.current_effect = storage.get(&KEY_EFFECT).copied().unwrap_or(0) as u16;
        self.current_wing = storage.get(&KEY_WING).copied().unwrap_or(0) as u16;
    }

    /// Save to player storage.
    pub fn save_to_storage(&self, storage: &mut HashMap<i32, i32>) {
        if self.current_effect > 0 {
            storage.insert(KEY_EFFECT, self.current_effect as i32);
        } else {
            storage.remove(&KEY_EFFECT);
        }
        if self.current_wing > 0 {
            storage.insert(KEY_WING, self.current_wing as i32);
        } else {
            storage.remove(&KEY_WING);
        }
    }

    /// Toggle wing on/off with cooldown check.
    pub fn toggle_wing(&mut self, wing_id: u16, current_time_ms: u64) -> bool {
        if current_time_ms < self.last_wing_toggle + WING_TOGGLE_COOLDOWN_MS {
            return false; // cooldown not expired
        }
        self.last_wing_toggle = current_time_ms;
        if self.current_wing == wing_id {
            self.current_wing = 0; // toggle off
        } else {
            self.current_wing = wing_id; // toggle on
        }
        true
    }

    /// Set current visual effect.
    pub fn set_effect(&mut self, effect_id: u16) {
        self.current_effect = effect_id;
    }

    /// Clear all effects.
    pub fn clear(&mut self) {
        self.current_effect = 0;
        self.current_wing = 0;
    }

    /// Check if player has any wing active.
    pub fn is_winged(&self) -> bool {
        self.current_wing > 0
    }

    /// Get the lookWing value for outfit serialization.
    pub fn get_look_wing(&self) -> u16 {
        self.current_wing
    }
}

// Legacy storage helpers (backwards compat)
pub fn set(storage: &mut HashMap<i32, i32>, effect_id: u16) {
    storage.insert(KEY_EFFECT, effect_id as i32);
}

pub fn get(storage: &HashMap<i32, i32>) -> u16 {
    storage.get(&KEY_EFFECT).copied().unwrap_or(0) as u16
}

pub fn clear(storage: &mut HashMap<i32, i32>) {
    storage.remove(&KEY_EFFECT);
}
