//! Account wide progress of a player: loyalty, titles and badges.

use crate::creatures::player::systems::animus_mastery::AnimusMastery;
use std::collections::HashMap;

/// Values the login fills and the client only shows.
#[derive(Debug, Clone, Default)]
pub struct PlayerProgress {
    /// Came from the database; what did not must not be saved over it.
    pub loaded: bool,
    pub loyalty_points: u32,
    /// Percentage added to the tries behind every skill.
    pub loyalty_bonus: u16,
    pub loyalty_title: String,
    /// Ids of the titles and badges unlocked, and the title shown.
    pub titles: Vec<u8>,
    pub current_title: u8,
    pub badges: Vec<u8>,
    /// Level and vocation of each character of the account, at login.
    pub account_characters: Vec<(u32, u16)>,
    /// Highscore categories where the player was first, at login.
    pub top_of: Vec<u8>,
    pub animus: AnimusMastery,
    /// Seconds left of each active concoction, by item.
    pub concoctions: HashMap<u16, u16>,
    /// The skills changed: the client gets them once in the next second.
    pub skills_dirty: bool,
}

impl PlayerProgress {
    /// Lua `Player:updateConcoction`; no time left ends it.
    pub fn update_concoction(&mut self, item_id: u16, seconds: u16) {
        if seconds == 0 {
            self.concoctions.remove(&item_id);
        } else {
            self.concoctions.insert(item_id, seconds);
        }
    }

    pub fn concoction_active(&self, item_id: u16) -> bool {
        self.concoctions.contains_key(&item_id)
    }
}
