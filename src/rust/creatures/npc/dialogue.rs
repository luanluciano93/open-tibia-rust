//! NPC dialogue system.
//!
//! Tracks active conversations, focus ownership, topic progression,
//! and timeout checks for NPC interactions.

use crate::utils::definitions::{CreatureId, Position};
use std::collections::HashMap;

pub const DIALOGUE_TIMEOUT_TICKS: u64 = 1_200;

/// Per-player conversation state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DialogueState {
    pub player_id: u32,
    pub npc_id: u32,
    pub current_topic: String,
    pub started_at: u64,
    pub last_interaction: u64,
    pub focus_distance: u8,
}

/// Central registry of active NPC dialogues.
#[derive(Debug, Clone, Default)]
pub struct DialogueManager {
    active: HashMap<u32, DialogueState>,
    npc_focus: HashMap<u32, u32>,
    current_tick: u64,
}

impl DialogueManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_current_tick(&mut self, current_tick: u64) {
        self.current_tick = current_tick;
    }

    pub fn start_dialogue(&mut self, player_id: u32, npc_id: u32) -> Result<(), &'static str> {
        if self.active.contains_key(&player_id) {
            return Err("player already in dialogue");
        }

        if let Some(focused_player) = self.npc_focus.get(&npc_id) {
            if *focused_player != player_id {
                return Err("npc already focused");
            }
        }

        let state = DialogueState {
            player_id,
            npc_id,
            current_topic: String::new(),
            started_at: self.current_tick,
            last_interaction: self.current_tick,
            focus_distance: 4,
        };

        self.active.insert(player_id, state);
        self.npc_focus.insert(npc_id, player_id);
        Ok(())
    }

    pub fn end_dialogue(&mut self, player_id: u32) -> Option<DialogueState> {
        let state = self.active.remove(&player_id)?;

        if self.npc_focus.get(&state.npc_id) == Some(&player_id) {
            self.npc_focus.remove(&state.npc_id);
        }

        Some(state)
    }

    pub fn get_npc_focus(&self, npc_id: u32) -> Option<u32> {
        self.npc_focus.get(&npc_id).copied()
    }

    pub fn is_in_dialogue(&self, player_id: u32) -> bool {
        self.active.contains_key(&player_id)
    }

    pub fn update_interaction(&mut self, player_id: u32) {
        if let Some(state) = self.active.get_mut(&player_id) {
            state.last_interaction = self.current_tick;
        }
    }

    pub fn set_topic(&mut self, player_id: u32, topic: impl Into<String>) {
        if let Some(state) = self.active.get_mut(&player_id) {
            state.current_topic = topic.into();
        }
    }

    pub fn get_state(&self, player_id: u32) -> Option<&DialogueState> {
        self.active.get(&player_id)
    }

    pub fn get_state_mut(&mut self, player_id: u32) -> Option<&mut DialogueState> {
        self.active.get_mut(&player_id)
    }

    pub fn check_timeouts(&self, current_tick: u64) -> Vec<(u32, u32)> {
        self.active
            .values()
            .filter(|state| {
                current_tick.saturating_sub(state.last_interaction) > DIALOGUE_TIMEOUT_TICKS
            })
            .map(|state| (state.player_id, state.npc_id))
            .collect()
    }

    /// Check whether the player is still close enough to keep the dialogue
    /// active.
    ///
    /// Distance metric: **Chebyshev (L∞)** — `Position::distance_to` returns
    /// `max(|dx|, |dy|, |dz|)` (see `utils::definitions`). Same-floor is
    /// enforced first via the explicit `z` check; the Chebyshev compare on
    /// `(x, y)` then determines the focus radius.
    ///
    /// `focus_distance` is in tiles (default 4 — matches C++ NPC interaction
    /// radius).
    pub fn check_distance(
        &self,
        player_id: CreatureId,
        player_pos: Position,
        npc_pos: Position,
    ) -> bool {
        let Some(state) = self.active.get(&player_id) else {
            return false;
        };

        player_pos.z == npc_pos.z && player_pos.distance_to(&npc_pos) <= state.focus_distance as i32
    }

    pub fn active_len(&self) -> usize {
        self.active.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_start_end_timeout_flow() {
        let mut manager = DialogueManager::new();
        manager.set_current_tick(10);

        manager
            .start_dialogue(1, 100)
            .expect("dialogue should start");
        assert!(manager.is_in_dialogue(1));
        assert_eq!(manager.get_npc_focus(100), Some(1));

        let expired = manager.check_timeouts(10 + DIALOGUE_TIMEOUT_TICKS + 1);
        assert_eq!(expired, vec![(1, 100)]);

        let ended = manager.end_dialogue(1).expect("dialogue should end");
        assert_eq!(ended.player_id, 1);
        assert!(!manager.is_in_dialogue(1));
        assert_eq!(manager.get_npc_focus(100), None);
    }

    #[test]
    fn test_focus_is_exclusive() {
        let mut manager = DialogueManager::new();
        manager.set_current_tick(1);

        manager
            .start_dialogue(1, 100)
            .expect("first dialogue should start");
        let err = manager
            .start_dialogue(2, 100)
            .expect_err("second player should not steal focus");
        assert_eq!(err, "npc already focused");
    }

    #[test]
    fn test_update_interaction_refreshes_timeout() {
        let mut manager = DialogueManager::new();
        manager.set_current_tick(25);
        manager
            .start_dialogue(7, 200)
            .expect("dialogue should start");

        manager.set_current_tick(100);
        manager.update_interaction(7);

        let expired = manager.check_timeouts(100 + DIALOGUE_TIMEOUT_TICKS - 1);
        assert!(expired.is_empty());
    }

    #[test]
    fn test_check_distance_uses_focus_distance() {
        let mut manager = DialogueManager::new();
        manager
            .start_dialogue(4, 44)
            .expect("dialogue should start");

        let near =
            manager.check_distance(4, Position::new(100, 104, 7), Position::new(100, 100, 7));
        let far = manager.check_distance(4, Position::new(100, 105, 7), Position::new(100, 100, 7));

        assert!(near);
        assert!(!far);
    }

    // ─── Fase 9n — additional coverage ───

    #[test]
    fn test_dialogue_timeout_constant() {
        assert_eq!(DIALOGUE_TIMEOUT_TICKS, 1_200);
    }

    #[test]
    fn test_new_default_state_empty() {
        let m = DialogueManager::new();
        assert_eq!(m.active_len(), 0);
        assert_eq!(m.get_npc_focus(1), None);
        assert!(!m.is_in_dialogue(1));
    }

    #[test]
    fn test_set_current_tick_persists() {
        let mut m = DialogueManager::new();
        m.set_current_tick(123);
        m.start_dialogue(1, 100).unwrap();
        let s = m.get_state(1).unwrap();
        assert_eq!(s.started_at, 123);
        assert_eq!(s.last_interaction, 123);
    }

    #[test]
    fn test_start_dialogue_initializes_state_fields() {
        let mut m = DialogueManager::new();
        m.set_current_tick(50);
        m.start_dialogue(7, 200).unwrap();
        let s = m.get_state(7).unwrap();
        assert_eq!(s.player_id, 7);
        assert_eq!(s.npc_id, 200);
        assert!(s.current_topic.is_empty());
        assert_eq!(s.started_at, 50);
        assert_eq!(s.focus_distance, 4);
    }

    #[test]
    fn test_double_start_same_player_errors() {
        let mut m = DialogueManager::new();
        m.start_dialogue(1, 100).unwrap();
        let err = m.start_dialogue(1, 200).expect_err("must reject");
        assert_eq!(err, "player already in dialogue");
    }

    #[test]
    fn test_npc_focus_released_on_end() {
        let mut m = DialogueManager::new();
        m.start_dialogue(1, 100).unwrap();
        assert_eq!(m.get_npc_focus(100), Some(1));
        m.end_dialogue(1);
        assert_eq!(m.get_npc_focus(100), None);
    }

    #[test]
    fn test_end_dialogue_returns_none_for_unknown() {
        let mut m = DialogueManager::new();
        assert!(m.end_dialogue(99).is_none());
    }

    #[test]
    fn test_end_dialogue_returns_state() {
        let mut m = DialogueManager::new();
        m.set_current_tick(7);
        m.start_dialogue(11, 22).unwrap();
        let s = m.end_dialogue(11).unwrap();
        assert_eq!(s.player_id, 11);
        assert_eq!(s.npc_id, 22);
        assert_eq!(s.started_at, 7);
    }

    #[test]
    fn test_set_topic_updates_state() {
        let mut m = DialogueManager::new();
        m.start_dialogue(1, 100).unwrap();
        m.set_topic(1, "greetings");
        assert_eq!(m.get_state(1).unwrap().current_topic, "greetings");
        m.set_topic(1, "trade");
        assert_eq!(m.get_state(1).unwrap().current_topic, "trade");
    }

    #[test]
    fn test_set_topic_no_op_for_unknown_player() {
        let mut m = DialogueManager::new();
        m.set_topic(999, "anything");
        assert!(m.get_state(999).is_none());
    }

    #[test]
    fn test_update_interaction_no_op_for_unknown_player() {
        let mut m = DialogueManager::new();
        m.update_interaction(999); // no panic
        assert!(m.get_state(999).is_none());
    }

    #[test]
    fn test_check_timeouts_collects_all_expired() {
        let mut m = DialogueManager::new();
        m.set_current_tick(0);
        m.start_dialogue(1, 100).unwrap();
        m.start_dialogue(2, 200).unwrap();
        m.start_dialogue(3, 300).unwrap();
        let now = DIALOGUE_TIMEOUT_TICKS + 5;
        let mut expired = m.check_timeouts(now);
        expired.sort();
        assert_eq!(expired.len(), 3);
        assert!(expired.contains(&(1, 100)));
        assert!(expired.contains(&(2, 200)));
        assert!(expired.contains(&(3, 300)));
    }

    #[test]
    fn test_check_timeouts_does_not_mutate() {
        let mut m = DialogueManager::new();
        m.start_dialogue(1, 100).unwrap();
        let _ = m.check_timeouts(DIALOGUE_TIMEOUT_TICKS + 100);
        // Still active — check_timeouts only reports.
        assert!(m.is_in_dialogue(1));
    }

    #[test]
    fn test_check_timeouts_boundary_exact_timeout() {
        // Spec uses strict > comparison.
        let mut m = DialogueManager::new();
        m.start_dialogue(1, 100).unwrap();
        let exact = DIALOGUE_TIMEOUT_TICKS;
        assert!(m.check_timeouts(exact).is_empty());
        assert!(!m.check_timeouts(exact + 1).is_empty());
    }

    #[test]
    fn test_check_distance_unknown_player_false() {
        let m = DialogueManager::new();
        let r = m.check_distance(99, Position::new(0, 0, 7), Position::new(0, 0, 7));
        assert!(!r);
    }

    #[test]
    fn test_check_distance_different_floor_false() {
        let mut m = DialogueManager::new();
        m.start_dialogue(1, 100).unwrap();
        let r = m.check_distance(1, Position::new(0, 0, 7), Position::new(0, 0, 8));
        assert!(!r);
    }

    #[test]
    fn test_check_distance_diagonal_within_radius() {
        let mut m = DialogueManager::new();
        m.start_dialogue(1, 100).unwrap();
        // focus_distance default = 4. Diagonal 3,3 (Chebyshev=3) is in range.
        let r = m.check_distance(1, Position::new(103, 103, 7), Position::new(100, 100, 7));
        assert!(r);
    }

    #[test]
    fn test_check_distance_with_modified_focus_distance() {
        let mut m = DialogueManager::new();
        m.start_dialogue(1, 100).unwrap();
        m.get_state_mut(1).unwrap().focus_distance = 10;
        let r = m.check_distance(1, Position::new(108, 100, 7), Position::new(100, 100, 7));
        assert!(r);
    }

    #[test]
    fn test_get_state_mut_allows_in_place_changes() {
        let mut m = DialogueManager::new();
        m.start_dialogue(1, 100).unwrap();
        m.get_state_mut(1).unwrap().focus_distance = 99;
        assert_eq!(m.get_state(1).unwrap().focus_distance, 99);
    }

    #[test]
    fn test_active_len_increments_decrements() {
        let mut m = DialogueManager::new();
        assert_eq!(m.active_len(), 0);
        m.start_dialogue(1, 100).unwrap();
        m.start_dialogue(2, 200).unwrap();
        m.start_dialogue(3, 300).unwrap();
        assert_eq!(m.active_len(), 3);
        m.end_dialogue(2);
        assert_eq!(m.active_len(), 2);
        m.end_dialogue(1);
        m.end_dialogue(3);
        assert_eq!(m.active_len(), 0);
    }

    #[test]
    fn test_focus_released_only_for_owning_player_via_end() {
        // If we try to end a dialogue for player2 while npc focus is on player1,
        // end_dialogue(player2) returns None and focus stays.
        let mut m = DialogueManager::new();
        m.start_dialogue(1, 100).unwrap();
        let r = m.end_dialogue(2);
        assert!(r.is_none());
        assert_eq!(m.get_npc_focus(100), Some(1));
    }

    #[test]
    fn test_npc_focus_unique_after_end_then_start_other() {
        let mut m = DialogueManager::new();
        m.start_dialogue(1, 100).unwrap();
        m.end_dialogue(1);
        // Same NPC can be focused by another player after first leaves.
        m.start_dialogue(2, 100).unwrap();
        assert_eq!(m.get_npc_focus(100), Some(2));
    }

    #[test]
    fn test_default_dialogue_state_partial_eq() {
        let s1 = DialogueState {
            player_id: 1,
            npc_id: 2,
            current_topic: String::new(),
            started_at: 10,
            last_interaction: 10,
            focus_distance: 4,
        };
        let s2 = s1.clone();
        assert_eq!(s1, s2);
    }

    #[test]
    fn test_dialogue_state_distinct_npc_id_separate_focus() {
        // Player can only have ONE active dialogue (keyed by player_id),
        // so attempting two NPCs with same player fails.
        let mut m = DialogueManager::new();
        m.start_dialogue(1, 100).unwrap();
        let err = m.start_dialogue(1, 200).expect_err("only one per player");
        assert_eq!(err, "player already in dialogue");
        // Player 2 can talk to NPC 200 freely.
        m.start_dialogue(2, 200).unwrap();
        assert_eq!(m.get_npc_focus(200), Some(2));
    }

    #[test]
    fn test_start_dialogue_idempotent_same_player_same_npc() {
        // Even repeating the same (player, npc) is rejected.
        let mut m = DialogueManager::new();
        m.start_dialogue(1, 100).unwrap();
        let err = m.start_dialogue(1, 100).expect_err("must reject duplicate");
        assert_eq!(err, "player already in dialogue");
    }

    #[test]
    fn test_default_constructor_via_default_trait() {
        let m: DialogueManager = Default::default();
        assert_eq!(m.active_len(), 0);
    }

    #[test]
    fn test_dialogue_clone_preserves_state() {
        let mut m = DialogueManager::new();
        m.start_dialogue(1, 100).unwrap();
        m.set_topic(1, "greet");
        let m2 = m.clone();
        assert_eq!(m2.get_state(1).unwrap().current_topic, "greet");
        assert_eq!(m2.get_npc_focus(100), Some(1));
    }

    #[test]
    fn test_check_distance_at_max_focus_radius() {
        let mut m = DialogueManager::new();
        m.start_dialogue(1, 100).unwrap();
        // focus_distance = 4 (default). Distance exactly 4 is in range.
        let r = m.check_distance(1, Position::new(104, 100, 7), Position::new(100, 100, 7));
        assert!(r);
        let r = m.check_distance(1, Position::new(105, 100, 7), Position::new(100, 100, 7));
        assert!(!r);
    }
}
