//! Prey system state and helpers.
//!
//! This keeps the slot state machine close to Canary's prey logic while
//! staying compatible with the existing Rust handlers and packet builders.

use crate::creatures::monster::monster::{MonsterType, MONSTER_TYPES};
use std::time::{SystemTime, UNIX_EPOCH};

const PREY_BONUS_TIME_SECS: u32 = 7_200;
const PREY_FREE_REROLL_TIME_SECS: u64 = 72_000;
const PREY_LIST_SIZE: usize = 9;

/// Prey bonus type.
///
/// The discriminants intentionally match Canary's client encoding:
/// damage = 0, defense = 1, experience = 2, loot = 3, none = 4.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum PreyBonusType {
    DamageBoost = 0,
    DamageReduction = 1,
    XpBonus = 2,
    ImprovedLoot = 3,
    None = 4,
}

/// Prey slot state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum PreySlotState {
    Locked = 0,
    Inactive = 1,
    Active = 2,
    Selection = 3,
    SelectionChangeMonster = 4,
}

/// A single prey slot.
#[derive(Debug, Clone)]
pub struct PreySlot {
    pub index: u8,
    pub state: PreySlotState,
    pub monster_race: u16,
    pub option: u8,
    pub bonus_type: PreyBonusType,
    pub bonus_value: u16,
    pub bonus_grade: u8,
    pub ticks_remaining: u32,
    pub monster_list: Vec<u16>,
    pub free_reroll_time: u64,
}

impl Default for PreySlot {
    fn default() -> Self {
        Self {
            index: 0,
            state: PreySlotState::Locked,
            monster_race: 0,
            option: 0,
            bonus_type: PreyBonusType::None,
            bonus_value: 0,
            bonus_grade: 1,
            ticks_remaining: 0,
            monster_list: Vec::new(),
            // C++ initializes freeRerollTimeStamp = 0, meaning the first
            // roll is always free (0 <= OTSYS_TIME()).
            free_reroll_time: 0,
        }
    }
}

/// Player prey data (3 slots).
#[derive(Debug, Clone)]
pub struct PlayerPrey {
    pub slots: [PreySlot; 3],
    pub bonus_reroll_count: u8,
}

impl Default for PlayerPrey {
    fn default() -> Self {
        Self {
            slots: [
                PreySlot {
                    index: 0,
                    state: PreySlotState::Inactive,
                    ..Default::default()
                },
                PreySlot {
                    index: 1,
                    state: PreySlotState::Locked,
                    ..Default::default()
                },
                PreySlot {
                    index: 2,
                    state: PreySlotState::Locked,
                    ..Default::default()
                },
            ],
            bonus_reroll_count: 0,
        }
    }
}

impl PlayerPrey {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn slot(&self, slot: u8) -> Option<&PreySlot> {
        self.slots.get(slot as usize)
    }

    pub fn slot_mut(&mut self, slot: u8) -> Option<&mut PreySlot> {
        self.slots.get_mut(slot as usize)
    }

    pub fn occupied_races(&self, exclude_slot: Option<u8>) -> Vec<u16> {
        let mut races: Vec<u16> = self
            .slots
            .iter()
            .filter(|slot| Some(slot.index) != exclude_slot)
            .filter(|slot| slot.is_occupied())
            .map(|slot| slot.monster_race)
            .filter(|&race_id| race_id != 0)
            .collect();
        races.sort_unstable();
        races.dedup();
        races
    }

    pub fn get_slot_by_monster(&self, race_id: u16) -> Option<&PreySlot> {
        self.slots
            .iter()
            .find(|slot| slot.state == PreySlotState::Active && slot.monster_race == race_id)
    }

    pub fn unlock_for_premium(&mut self, is_premium: bool) {
        if self.slots[0].state == PreySlotState::Locked {
            self.slots[0].state = PreySlotState::Inactive;
        }
        if is_premium {
            for slot in &mut self.slots[1..] {
                if slot.state == PreySlotState::Locked {
                    slot.state = PreySlotState::Inactive;
                }
            }
        }
    }

    pub fn prepare_selection_lists(&mut self, player_level: u32) {
        for slot_index in 0..self.slots.len() {
            let occupied = self.occupied_races(Some(slot_index as u8));
            let slot = &mut self.slots[slot_index];
            if matches!(
                slot.state,
                PreySlotState::Inactive
                    | PreySlotState::Selection
                    | PreySlotState::SelectionChangeMonster
            ) && slot.monster_list.is_empty()
            {
                slot.reload_monster_list(&occupied, player_level);
            }
        }
    }

    pub fn get_damage_bonus(&self, monster_race: u16) -> f64 {
        self.slots
            .iter()
            .filter(|slot| {
                slot.applies_to_race(monster_race) && slot.bonus_type == PreyBonusType::DamageBoost
            })
            .map(PreySlot::effective_bonus_percent)
            .sum()
    }

    pub fn get_damage_reduction(&self, monster_race: u16) -> f64 {
        self.slots
            .iter()
            .filter(|slot| {
                slot.applies_to_race(monster_race)
                    && slot.bonus_type == PreyBonusType::DamageReduction
            })
            .map(PreySlot::effective_bonus_percent)
            .sum()
    }

    pub fn get_xp_bonus(&self, monster_race: u16) -> f64 {
        self.slots
            .iter()
            .filter(|slot| {
                slot.applies_to_race(monster_race) && slot.bonus_type == PreyBonusType::XpBonus
            })
            .map(PreySlot::effective_bonus_percent)
            .sum()
    }

    pub fn get_loot_bonus(&self, monster_race: u16) -> f64 {
        self.slots
            .iter()
            .filter(|slot| {
                slot.applies_to_race(monster_race) && slot.bonus_type == PreyBonusType::ImprovedLoot
            })
            .map(PreySlot::effective_bonus_percent)
            .sum()
    }

    pub fn tick_all(&mut self) -> Vec<u8> {
        let mut expired = Vec::new();
        for slot in &mut self.slots {
            if slot.tick() {
                expired.push(slot.index);
            }
        }
        expired
    }
}

impl PreySlot {
    /// Canary `PreySlot::canSelect`.
    pub fn can_select(&self) -> bool {
        matches!(
            self.state,
            PreySlotState::Inactive
                | PreySlotState::Selection
                | PreySlotState::SelectionChangeMonster
        )
    }

    /// Canary `IOPrey::reloadBonusValue`.
    pub fn effective_bonus_percent(&self) -> f64 {
        if self.bonus_type == PreyBonusType::None {
            return 0.0;
        }

        let grade = if self.bonus_grade == 0 {
            1.0
        } else {
            self.bonus_grade as f64
        };

        match self.bonus_type {
            PreyBonusType::DamageBoost => grade * 2.0 + 5.0,
            PreyBonusType::DamageReduction => grade * 2.0 + 10.0,
            PreyBonusType::XpBonus | PreyBonusType::ImprovedLoot => grade * 3.0 + 10.0,
            PreyBonusType::None => 0.0,
        }
    }

    pub fn set_monster_list(&mut self, monsters: Vec<u16>) {
        let mut unique = monsters;
        unique.sort_unstable();
        unique.dedup();
        if unique.len() > PREY_LIST_SIZE {
            unique.truncate(PREY_LIST_SIZE);
        }
        self.monster_list = unique;
        if !self.monster_list.is_empty()
            && matches!(
                self.state,
                PreySlotState::Inactive | PreySlotState::Selection
            )
        {
            self.state = PreySlotState::Selection;
        }
    }

    /// Canary considers a prey slot occupied only when it has a creature and
    /// active time left.
    pub fn is_occupied(&self) -> bool {
        self.monster_race != 0 && self.ticks_remaining > 0
    }

    pub fn erase_bonus(&mut self) {
        self.erase_bonus_with(false);
    }

    pub fn erase_bonus_with(&mut self, maintain_bonus: bool) {
        if !maintain_bonus {
            self.bonus_type = PreyBonusType::None;
            self.bonus_value = 0;
            self.bonus_grade = 1;
        }
        self.state = if self.monster_list.is_empty() {
            PreySlotState::Inactive
        } else {
            PreySlotState::Selection
        };
        self.option = 0;
        self.monster_race = 0;
        self.ticks_remaining = 0;
    }

    pub fn applies_to_race(&self, race_id: u16) -> bool {
        self.state == PreySlotState::Active && self.monster_race == race_id && self.is_occupied()
    }

    pub fn reload_bonus_type(&mut self) {
        const ORDER: [PreyBonusType; 4] = [
            PreyBonusType::DamageBoost,
            PreyBonusType::DamageReduction,
            PreyBonusType::XpBonus,
            PreyBonusType::ImprovedLoot,
        ];

        let seed = usize::from(self.index)
            + usize::from(self.bonus_grade)
            + usize::from(self.monster_race % ORDER.len() as u16);
        let mut next = ORDER[seed % ORDER.len()];

        if self.bonus_grade >= 10
            && self.bonus_type != PreyBonusType::None
            && next == self.bonus_type
        {
            next = ORDER[(seed + 1) % ORDER.len()];
        }

        self.bonus_type = next;
    }

    pub fn reload_bonus_value(&mut self) {
        self.bonus_grade = match self.bonus_grade {
            0 => 2,
            1..=9 => self.bonus_grade + 1,
            _ => 10,
        };
        self.bonus_value = self.effective_bonus_percent().round() as u16;
    }

    pub fn ensure_bonus(&mut self) {
        if self.bonus_type == PreyBonusType::None {
            self.reload_bonus_type();
        }
        if self.bonus_grade == 0 {
            self.bonus_grade = 1;
        }
        if self.bonus_value == 0 {
            self.bonus_value = self.effective_bonus_percent().round() as u16;
        }
    }

    pub fn reroll_bonus(&mut self) {
        self.reload_bonus_value();
        self.reload_bonus_type();
        self.bonus_value = self.effective_bonus_percent().round() as u16;
        if self.is_occupied() {
            self.ticks_remaining = PREY_BONUS_TIME_SECS;
        }
    }

    pub fn activate_monster(&mut self, race_id: u16) -> bool {
        if !self.can_select() {
            return false;
        }
        if self.state == PreySlotState::Selection && !self.monster_list.contains(&race_id) {
            return false;
        }

        self.ensure_bonus();
        self.state = PreySlotState::Active;
        self.monster_race = race_id;
        self.ticks_remaining = PREY_BONUS_TIME_SECS;
        self.monster_list.retain(|&candidate| candidate != race_id);
        true
    }

    pub fn set_option_locked(&mut self, locked: bool) {
        self.option = if locked { 2 } else { 0 };
    }

    pub fn set_option_automatic_reroll(&mut self, enabled: bool) {
        self.option = if enabled { 1 } else { 0 };
    }

    pub fn tick(&mut self) -> bool {
        if self.state != PreySlotState::Active || self.ticks_remaining == 0 {
            return false;
        }

        self.ticks_remaining = self.ticks_remaining.saturating_sub(1);
        if self.ticks_remaining > 0 {
            return false;
        }

        self.erase_bonus_with(self.option == 2);
        true
    }

    pub fn free_reroll_seconds(&self) -> u32 {
        // C++ formula: max(0, (freeRerollTimeStamp - OTSYS_TIME()) / 1000)
        // Returns seconds remaining until the free reroll is available again.
        // If freeRerollTimeStamp <= now, the free reroll is available (returns 0).
        let now = current_unix_seconds();
        if self.free_reroll_time > now {
            self.free_reroll_time
                .saturating_sub(now)
                .min(u32::MAX as u64) as u32
        } else {
            0
        }
    }

    pub fn reset_free_reroll(&mut self) {
        self.free_reroll_time = current_unix_seconds().saturating_add(PREY_FREE_REROLL_TIME_SECS);
    }

    pub fn reload_monster_list(&mut self, blacklist: &[u16], player_level: u32) {
        self.set_monster_list(build_monster_list(blacklist, player_level, self.index));
    }
}

fn build_monster_list(blacklist: &[u16], player_level: u32, slot_index: u8) -> Vec<u16> {
    let Some(registry) = MONSTER_TYPES.get() else {
        return Vec::new();
    };

    let mut stage_buckets: [Vec<u16>; 4] = [Vec::new(), Vec::new(), Vec::new(), Vec::new()];
    for monster in registry.values() {
        if !is_valid_prey_candidate(monster, blacklist) {
            continue;
        }

        let bucket = match monster.bestiary_stars {
            0 | 1 => 0,
            2 => 1,
            3 => 2,
            _ => 3,
        };
        stage_buckets[bucket].push(monster.race_id);
    }

    for bucket in &mut stage_buckets {
        bucket.sort_unstable();
        bucket.dedup();
        rotate_bucket(bucket, usize::from(slot_index));
    }

    let mut result = Vec::with_capacity(PREY_LIST_SIZE);
    let desired = stage_distribution(player_level);
    for (bucket_index, &needed) in desired.iter().enumerate() {
        for race_id in stage_buckets[bucket_index]
            .iter()
            .copied()
            .take(needed as usize)
        {
            if !result.contains(&race_id) {
                result.push(race_id);
            }
        }
    }

    if result.len() < PREY_LIST_SIZE {
        for bucket in &stage_buckets {
            for race_id in bucket {
                if result.len() >= PREY_LIST_SIZE {
                    break;
                }
                if !result.contains(race_id) {
                    result.push(*race_id);
                }
            }
            if result.len() >= PREY_LIST_SIZE {
                break;
            }
        }
    }

    result
}

fn is_valid_prey_candidate(monster: &MonsterType, blacklist: &[u16]) -> bool {
    monster.race_id != 0
        && monster.experience > 0
        && !monster.is_any_boss()
        && !blacklist.contains(&monster.race_id)
}

fn stage_distribution(level: u32) -> [u8; 4] {
    match level / 100 {
        0 => [3, 3, 2, 1],
        1 | 2 => [1, 3, 3, 2],
        3 | 4 => [1, 2, 3, 3],
        _ => [1, 1, 3, 4],
    }
}

fn rotate_bucket(values: &mut [u16], amount: usize) {
    let len = values.len();
    if len > 0 {
        values.rotate_left(amount % len);
    }
}

fn current_unix_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

// ════════════════════════════════════════════════════════════════════════
// Unit tests — sessao 35d
// ════════════════════════════════════════════════════════════════════════
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_default_player_prey_states() {
        let p = PlayerPrey::default();
        assert_eq!(p.slots[0].state, PreySlotState::Inactive);
        assert_eq!(p.slots[1].state, PreySlotState::Locked);
        assert_eq!(p.slots[2].state, PreySlotState::Locked);
        assert_eq!(p.bonus_reroll_count, 0);
    }

    #[test]
    fn test_unlock_for_premium_unlocks_all_slots() {
        let mut p = PlayerPrey::default();
        p.unlock_for_premium(true);
        assert_eq!(p.slots[0].state, PreySlotState::Inactive);
        assert_eq!(p.slots[1].state, PreySlotState::Inactive);
        assert_eq!(p.slots[2].state, PreySlotState::Inactive);
    }

    #[test]
    fn test_unlock_for_premium_free_only_slot0() {
        let mut p = PlayerPrey::default();
        p.unlock_for_premium(false);
        assert_eq!(p.slots[0].state, PreySlotState::Inactive);
        assert_eq!(p.slots[1].state, PreySlotState::Locked);
        assert_eq!(p.slots[2].state, PreySlotState::Locked);
    }

    #[test]
    fn test_can_select_states() {
        let mut s = PreySlot::default();
        s.state = PreySlotState::Inactive;
        assert!(s.can_select());
        s.state = PreySlotState::Selection;
        assert!(s.can_select());
        s.state = PreySlotState::SelectionChangeMonster;
        assert!(s.can_select());
        s.state = PreySlotState::Active;
        assert!(!s.can_select());
        s.state = PreySlotState::Locked;
        assert!(!s.can_select());
    }

    #[test]
    fn test_effective_bonus_percent_grades() {
        let mut s = PreySlot::default();
        s.bonus_type = PreyBonusType::DamageBoost;
        s.bonus_grade = 1;
        // grade*2 + 5 = 7
        assert!((s.effective_bonus_percent() - 7.0).abs() < 1e-6);
        s.bonus_grade = 5;
        // grade*2 + 5 = 15
        assert!((s.effective_bonus_percent() - 15.0).abs() < 1e-6);
        // ImprovedLoot: grade*3 + 10 (grade=1 → 13)
        s.bonus_type = PreyBonusType::ImprovedLoot;
        s.bonus_grade = 1;
        assert!((s.effective_bonus_percent() - 13.0).abs() < 1e-6);
        // None → 0
        s.bonus_type = PreyBonusType::None;
        assert_eq!(s.effective_bonus_percent(), 0.0);
    }

    #[test]
    fn test_set_monster_list_dedups_and_truncates() {
        let mut s = PreySlot::default();
        s.state = PreySlotState::Inactive;
        let monsters = vec![3u16, 1, 2, 1, 4, 5, 6, 7, 8, 9, 10, 11];
        s.set_monster_list(monsters);
        // dedup + truncate to PREY_LIST_SIZE (9)
        assert!(s.monster_list.len() <= 9);
        // Sorted, no dup
        for w in s.monster_list.windows(2) {
            assert!(w[0] < w[1]);
        }
        // State should advance to Selection
        assert_eq!(s.state, PreySlotState::Selection);
    }

    #[test]
    fn test_is_occupied_requires_race_and_ticks() {
        let mut s = PreySlot::default();
        assert!(!s.is_occupied());
        s.monster_race = 100;
        assert!(!s.is_occupied());
        s.ticks_remaining = 1;
        assert!(s.is_occupied());
    }

    #[test]
    fn test_erase_bonus_clears_state_and_values() {
        let mut s = PreySlot::default();
        s.bonus_type = PreyBonusType::DamageBoost;
        s.bonus_value = 25;
        s.bonus_grade = 5;
        s.monster_race = 200;
        s.ticks_remaining = 100;
        s.erase_bonus();
        assert_eq!(s.bonus_type, PreyBonusType::None);
        assert_eq!(s.bonus_value, 0);
        assert_eq!(s.bonus_grade, 1);
        assert_eq!(s.monster_race, 0);
        assert_eq!(s.ticks_remaining, 0);
    }

    #[test]
    fn test_erase_bonus_with_maintain_keeps_bonus() {
        let mut s = PreySlot::default();
        s.bonus_type = PreyBonusType::DamageBoost;
        s.bonus_value = 25;
        s.erase_bonus_with(true);
        assert_eq!(s.bonus_type, PreyBonusType::DamageBoost);
        assert_eq!(s.bonus_value, 25);
    }

    #[test]
    fn test_activate_monster_requires_selectable_state() {
        let mut s = PreySlot::default();
        s.state = PreySlotState::Locked;
        assert!(!s.activate_monster(100));
    }

    #[test]
    fn test_activate_monster_in_selection_must_be_in_list() {
        let mut s = PreySlot::default();
        s.state = PreySlotState::Selection;
        s.monster_list = vec![10, 20, 30];
        // Not in list
        assert!(!s.activate_monster(99));
        // In list → ok
        assert!(s.activate_monster(20));
        assert_eq!(s.state, PreySlotState::Active);
        assert_eq!(s.monster_race, 20);
        assert_eq!(s.ticks_remaining, 7200);
        // Activated monster removed from list
        assert!(!s.monster_list.contains(&20));
    }

    #[test]
    fn test_set_option_locked_and_auto_reroll() {
        let mut s = PreySlot::default();
        s.set_option_locked(true);
        assert_eq!(s.option, 2);
        s.set_option_locked(false);
        assert_eq!(s.option, 0);
        s.set_option_automatic_reroll(true);
        assert_eq!(s.option, 1);
    }

    #[test]
    fn test_tick_inactive_slot_no_change() {
        let mut s = PreySlot::default();
        s.state = PreySlotState::Inactive;
        s.ticks_remaining = 0;
        assert!(!s.tick());
    }

    #[test]
    fn test_tick_active_decrements_until_expiry() {
        let mut s = PreySlot::default();
        s.state = PreySlotState::Active;
        s.monster_race = 100;
        s.ticks_remaining = 2;
        assert!(!s.tick()); // 2 -> 1
        assert_eq!(s.ticks_remaining, 1);
        assert!(s.tick()); // 1 -> 0, expired
        assert_eq!(s.state, PreySlotState::Inactive);
    }

    #[test]
    fn test_tick_active_locked_keeps_bonus_on_expiry() {
        let mut s = PreySlot::default();
        s.state = PreySlotState::Active;
        s.monster_race = 100;
        s.ticks_remaining = 1;
        s.option = 2; // locked
        s.bonus_type = PreyBonusType::XpBonus;
        s.bonus_value = 30;
        let _ = s.tick();
        assert_eq!(s.bonus_type, PreyBonusType::XpBonus);
        assert_eq!(s.bonus_value, 30);
    }

    #[test]
    fn test_free_reroll_seconds_zero_when_due() {
        let mut s = PreySlot::default();
        s.free_reroll_time = 0;
        assert_eq!(s.free_reroll_seconds(), 0);
    }

    #[test]
    fn test_free_reroll_seconds_positive_when_future() {
        let mut s = PreySlot::default();
        s.free_reroll_time = current_unix_seconds() + 3600;
        let secs = s.free_reroll_seconds();
        assert!(secs > 0);
        assert!(secs <= 3600);
    }

    #[test]
    fn test_reload_bonus_value_caps_at_10() {
        let mut s = PreySlot::default();
        s.bonus_grade = 9;
        s.reload_bonus_value();
        assert_eq!(s.bonus_grade, 10);
        s.reload_bonus_value();
        assert_eq!(s.bonus_grade, 10);
    }

    #[test]
    fn test_ensure_bonus_sets_defaults() {
        let mut s = PreySlot::default();
        s.bonus_grade = 0;
        s.bonus_value = 0;
        s.ensure_bonus();
        assert!(s.bonus_grade >= 1);
        assert_ne!(s.bonus_type, PreyBonusType::None);
        assert!(s.bonus_value > 0);
    }

    #[test]
    fn test_player_prey_get_damage_bonus_none_when_no_active_match() {
        let p = PlayerPrey::default();
        // No slot active → returns 0
        assert_eq!(p.get_damage_bonus(100), 0.0);
        assert_eq!(p.get_xp_bonus(100), 0.0);
        assert_eq!(p.get_loot_bonus(100), 0.0);
        assert_eq!(p.get_damage_reduction(100), 0.0);
    }

    #[test]
    fn test_player_prey_get_damage_bonus_for_active_slot() {
        let mut p = PlayerPrey::default();
        p.slots[0].state = PreySlotState::Active;
        p.slots[0].monster_race = 100;
        p.slots[0].ticks_remaining = 1000;
        p.slots[0].bonus_type = PreyBonusType::DamageBoost;
        p.slots[0].bonus_grade = 3;
        // grade*2+5 = 11
        assert!((p.get_damage_bonus(100) - 11.0).abs() < 1e-6);
        // Different race → 0
        assert_eq!(p.get_damage_bonus(999), 0.0);
    }

    #[test]
    fn test_occupied_races_filters_zero_and_dedups() {
        let mut p = PlayerPrey::default();
        p.slots[0].monster_race = 0;
        p.slots[0].ticks_remaining = 100;
        p.slots[1].monster_race = 50;
        p.slots[1].ticks_remaining = 100;
        p.slots[2].monster_race = 50;
        p.slots[2].ticks_remaining = 100;
        let races = p.occupied_races(None);
        assert_eq!(races, vec![50]);
    }

    #[test]
    fn test_get_slot_by_monster_returns_active_match() {
        let mut p = PlayerPrey::default();
        p.slots[1].state = PreySlotState::Active;
        p.slots[1].monster_race = 77;
        let slot = p.get_slot_by_monster(77);
        assert!(slot.is_some());
        assert!(p.get_slot_by_monster(99).is_none());
    }

    #[test]
    fn test_tick_all_collects_expired_slots() {
        let mut p = PlayerPrey::default();
        p.slots[0].state = PreySlotState::Active;
        p.slots[0].monster_race = 1;
        p.slots[0].ticks_remaining = 1;
        let expired = p.tick_all();
        assert_eq!(expired, vec![0]);
    }

    // ════════════════════════════════════════════════════════════════════════
    // Fase 9m — testes adicionais
    // ════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_prey_bonus_type_repr_u8() {
        assert_eq!(PreyBonusType::DamageBoost as u8, 0);
        assert_eq!(PreyBonusType::DamageReduction as u8, 1);
        assert_eq!(PreyBonusType::XpBonus as u8, 2);
        assert_eq!(PreyBonusType::ImprovedLoot as u8, 3);
        assert_eq!(PreyBonusType::None as u8, 4);
    }

    #[test]
    fn test_prey_slot_state_repr_u8() {
        assert_eq!(PreySlotState::Locked as u8, 0);
        assert_eq!(PreySlotState::Inactive as u8, 1);
        assert_eq!(PreySlotState::Active as u8, 2);
        assert_eq!(PreySlotState::Selection as u8, 3);
        assert_eq!(PreySlotState::SelectionChangeMonster as u8, 4);
    }

    #[test]
    fn test_prey_slot_default_index_zero() {
        let s = PreySlot::default();
        assert_eq!(s.index, 0);
    }

    #[test]
    fn test_prey_slot_default_bonus_type_none() {
        let s = PreySlot::default();
        assert_eq!(s.bonus_type, PreyBonusType::None);
    }

    #[test]
    fn test_prey_slot_default_state_locked() {
        let s = PreySlot::default();
        assert_eq!(s.state, PreySlotState::Locked);
    }

    #[test]
    fn test_prey_slot_default_free_reroll_zero() {
        // Per Canary: first reroll always free.
        let s = PreySlot::default();
        assert_eq!(s.free_reroll_time, 0);
        // free_reroll_seconds returns 0 when due.
        assert_eq!(s.free_reroll_seconds(), 0);
    }

    #[test]
    fn test_player_prey_new_equals_default() {
        let n = PlayerPrey::new();
        let d = PlayerPrey::default();
        assert_eq!(n.slots[0].state, d.slots[0].state);
        assert_eq!(n.slots[1].state, d.slots[1].state);
        assert_eq!(n.slots[2].state, d.slots[2].state);
    }

    #[test]
    fn test_player_prey_slot_returns_some_for_valid_index() {
        let p = PlayerPrey::default();
        assert!(p.slot(0).is_some());
        assert!(p.slot(1).is_some());
        assert!(p.slot(2).is_some());
        assert!(p.slot(3).is_none());
    }

    #[test]
    fn test_player_prey_slot_mut_returns_some() {
        let mut p = PlayerPrey::default();
        assert!(p.slot_mut(0).is_some());
        assert!(p.slot_mut(99).is_none());
    }

    #[test]
    fn test_effective_bonus_percent_damage_reduction_grade_zero_uses_one() {
        let mut s = PreySlot::default();
        s.bonus_type = PreyBonusType::DamageReduction;
        s.bonus_grade = 0;
        // grade=0 treated as 1.0 → 1*2 + 10 = 12
        assert!((s.effective_bonus_percent() - 12.0).abs() < 1e-6);
    }

    #[test]
    fn test_effective_bonus_percent_xp_bonus() {
        let mut s = PreySlot::default();
        s.bonus_type = PreyBonusType::XpBonus;
        s.bonus_grade = 1;
        // 1*3 + 10 = 13
        assert!((s.effective_bonus_percent() - 13.0).abs() < 1e-6);
    }

    #[test]
    fn test_effective_bonus_percent_high_grade() {
        let mut s = PreySlot::default();
        s.bonus_type = PreyBonusType::DamageBoost;
        s.bonus_grade = 10;
        // 10*2 + 5 = 25
        assert!((s.effective_bonus_percent() - 25.0).abs() < 1e-6);
    }

    #[test]
    fn test_set_monster_list_empty_input_clears() {
        let mut s = PreySlot::default();
        s.state = PreySlotState::Selection;
        s.monster_list = vec![1, 2, 3];
        s.set_monster_list(vec![]);
        assert!(s.monster_list.is_empty());
    }

    #[test]
    fn test_set_monster_list_truncates_at_9() {
        let mut s = PreySlot::default();
        s.state = PreySlotState::Inactive;
        // 12 distinct monsters — truncated to 9.
        s.set_monster_list((1..=12u16).collect());
        assert_eq!(s.monster_list.len(), 9);
    }

    #[test]
    fn test_can_select_inactive_state() {
        let mut s = PreySlot::default();
        s.state = PreySlotState::Inactive;
        assert!(s.can_select());
    }

    #[test]
    fn test_is_occupied_false_when_active_no_ticks() {
        let mut s = PreySlot::default();
        s.state = PreySlotState::Active;
        s.monster_race = 100;
        s.ticks_remaining = 0;
        assert!(!s.is_occupied());
    }

    #[test]
    fn test_erase_bonus_to_inactive_when_no_list() {
        let mut s = PreySlot::default();
        s.bonus_type = PreyBonusType::DamageBoost;
        s.state = PreySlotState::Active;
        s.erase_bonus();
        // No monster_list → state goes to Inactive.
        assert_eq!(s.state, PreySlotState::Inactive);
    }

    #[test]
    fn test_erase_bonus_to_selection_when_has_list() {
        let mut s = PreySlot::default();
        s.bonus_type = PreyBonusType::DamageBoost;
        s.monster_list = vec![1, 2, 3];
        s.state = PreySlotState::Active;
        s.erase_bonus();
        // List present → state goes to Selection.
        assert_eq!(s.state, PreySlotState::Selection);
    }

    #[test]
    fn test_erase_bonus_with_maintain_keeps_bonus_type() {
        let mut s = PreySlot::default();
        s.bonus_type = PreyBonusType::XpBonus;
        s.bonus_grade = 5;
        s.bonus_value = 25;
        s.erase_bonus_with(true);
        assert_eq!(s.bonus_type, PreyBonusType::XpBonus);
        assert_eq!(s.bonus_grade, 5);
        assert_eq!(s.bonus_value, 25);
    }

    #[test]
    fn test_applies_to_race_only_active_state() {
        let mut s = PreySlot::default();
        s.state = PreySlotState::Selection;
        s.monster_race = 100;
        s.ticks_remaining = 100;
        // State != Active → false.
        assert!(!s.applies_to_race(100));

        s.state = PreySlotState::Active;
        assert!(s.applies_to_race(100));
        // Different race → false.
        assert!(!s.applies_to_race(200));
    }

    #[test]
    fn test_reload_bonus_value_grade_zero_jumps_to_2() {
        let mut s = PreySlot::default();
        s.bonus_grade = 0;
        s.bonus_type = PreyBonusType::DamageBoost;
        s.reload_bonus_value();
        assert_eq!(s.bonus_grade, 2);
    }

    #[test]
    fn test_reload_bonus_value_grade_5_increments() {
        let mut s = PreySlot::default();
        s.bonus_grade = 5;
        s.bonus_type = PreyBonusType::DamageBoost;
        s.reload_bonus_value();
        assert_eq!(s.bonus_grade, 6);
    }

    #[test]
    fn test_set_option_locked() {
        let mut s = PreySlot::default();
        s.set_option_locked(true);
        assert_eq!(s.option, 2);
        s.set_option_locked(false);
        assert_eq!(s.option, 0);
    }

    #[test]
    fn test_set_option_automatic_reroll() {
        let mut s = PreySlot::default();
        s.set_option_automatic_reroll(true);
        assert_eq!(s.option, 1);
        s.set_option_automatic_reroll(false);
        assert_eq!(s.option, 0);
    }

    #[test]
    fn test_tick_decrements_only_when_active_with_ticks() {
        let mut s = PreySlot::default();
        s.state = PreySlotState::Active;
        s.ticks_remaining = 10;
        let expired = s.tick();
        assert!(!expired);
        assert_eq!(s.ticks_remaining, 9);
    }

    #[test]
    fn test_tick_returns_true_on_expiry() {
        let mut s = PreySlot::default();
        s.state = PreySlotState::Active;
        s.ticks_remaining = 1;
        s.monster_race = 100;
        let expired = s.tick();
        assert!(expired);
        assert_eq!(s.ticks_remaining, 0);
    }

    #[test]
    fn test_tick_does_nothing_for_inactive_zero() {
        let mut s = PreySlot::default();
        s.state = PreySlotState::Locked;
        s.ticks_remaining = 0;
        assert!(!s.tick());
    }

    #[test]
    fn test_tick_active_with_zero_ticks_no_change() {
        let mut s = PreySlot::default();
        s.state = PreySlotState::Active;
        s.ticks_remaining = 0;
        let expired = s.tick();
        assert!(!expired);
    }

    #[test]
    fn test_activate_monster_locks_in_selection() {
        let mut s = PreySlot::default();
        s.state = PreySlotState::Selection;
        s.monster_list = vec![100, 200, 300];
        let r = s.activate_monster(200);
        assert!(r);
        assert_eq!(s.state, PreySlotState::Active);
        assert_eq!(s.monster_race, 200);
        // Activated race removed from list.
        assert!(!s.monster_list.contains(&200));
    }

    #[test]
    fn test_activate_monster_in_change_monster_state_works() {
        let mut s = PreySlot::default();
        s.state = PreySlotState::SelectionChangeMonster;
        s.monster_list = vec![1, 2, 3];
        // SelectionChangeMonster does NOT enforce list membership.
        let r = s.activate_monster(99);
        assert!(r);
        assert_eq!(s.state, PreySlotState::Active);
    }

    #[test]
    fn test_get_damage_bonus_sums_only_active_matching() {
        let mut p = PlayerPrey::default();
        p.slots[0].state = PreySlotState::Active;
        p.slots[0].monster_race = 100;
        p.slots[0].ticks_remaining = 10;
        p.slots[0].bonus_type = PreyBonusType::DamageBoost;
        p.slots[0].bonus_grade = 1;

        // Slot 1: not active, must be ignored.
        p.slots[1].monster_race = 100;
        p.slots[1].bonus_type = PreyBonusType::DamageBoost;

        let bonus = p.get_damage_bonus(100);
        // 1*2 + 5 = 7.
        assert!((bonus - 7.0).abs() < 1e-6);
    }

    #[test]
    fn test_get_damage_reduction_zero_when_no_match() {
        let p = PlayerPrey::default();
        assert_eq!(p.get_damage_reduction(100), 0.0);
    }

    #[test]
    fn test_get_xp_bonus_zero_when_inactive() {
        let p = PlayerPrey::default();
        assert_eq!(p.get_xp_bonus(100), 0.0);
    }

    #[test]
    fn test_get_loot_bonus_active_match() {
        let mut p = PlayerPrey::default();
        p.slots[0].state = PreySlotState::Active;
        p.slots[0].monster_race = 50;
        p.slots[0].ticks_remaining = 10;
        p.slots[0].bonus_type = PreyBonusType::ImprovedLoot;
        p.slots[0].bonus_grade = 1;
        // 1*3 + 10 = 13.
        assert!((p.get_loot_bonus(50) - 13.0).abs() < 1e-6);
    }

    #[test]
    fn test_get_slot_by_monster_no_match_returns_none() {
        let p = PlayerPrey::default();
        assert!(p.get_slot_by_monster(123).is_none());
    }

    #[test]
    fn test_occupied_races_excludes_unoccupied() {
        let mut p = PlayerPrey::default();
        p.slots[0].monster_race = 100;
        p.slots[0].ticks_remaining = 10;
        // Slot 1 race set but no ticks → not occupied.
        p.slots[1].monster_race = 200;
        p.slots[1].ticks_remaining = 0;
        let races = p.occupied_races(None);
        assert!(races.contains(&100));
        assert!(!races.contains(&200));
    }

    #[test]
    fn test_occupied_races_exclude_filter() {
        let mut p = PlayerPrey::default();
        p.slots[0].monster_race = 100;
        p.slots[0].ticks_remaining = 10;
        p.slots[1].monster_race = 200;
        p.slots[1].ticks_remaining = 10;
        // Exclude slot 0.
        let races = p.occupied_races(Some(0));
        assert!(!races.contains(&100));
        assert!(races.contains(&200));
    }

    #[test]
    fn test_tick_all_no_active_returns_empty() {
        let mut p = PlayerPrey::default();
        let expired = p.tick_all();
        assert!(expired.is_empty());
    }

    #[test]
    fn test_tick_all_collects_multiple_expirations() {
        let mut p = PlayerPrey::default();
        for i in 0..3 {
            p.slots[i].state = PreySlotState::Active;
            p.slots[i].monster_race = (i as u16 + 1) * 100;
            p.slots[i].ticks_remaining = 1;
        }
        let expired = p.tick_all();
        assert_eq!(expired.len(), 3);
    }

    #[test]
    fn test_player_prey_clone_independent() {
        let mut p = PlayerPrey::default();
        p.bonus_reroll_count = 5;
        let mut cloned = p.clone();
        cloned.bonus_reroll_count = 99;
        assert_eq!(p.bonus_reroll_count, 5);
        assert_eq!(cloned.bonus_reroll_count, 99);
    }

    #[test]
    fn test_reset_free_reroll_sets_future_time() {
        let mut s = PreySlot::default();
        let pre_seconds = s.free_reroll_seconds();
        assert_eq!(pre_seconds, 0);
        s.reset_free_reroll();
        // After reset, seconds remaining > 0 (set to current + 72000).
        let post = s.free_reroll_seconds();
        assert!(post > 0);
        // Should be near 72000 (allow generous slack for test timing).
        assert!(post <= PREY_FREE_REROLL_TIME_SECS as u32);
        assert!(post > (PREY_FREE_REROLL_TIME_SECS as u32 - 100));
    }

    #[test]
    fn test_ensure_bonus_when_partially_set() {
        let mut s = PreySlot::default();
        s.bonus_type = PreyBonusType::DamageBoost;
        s.bonus_grade = 0;
        s.bonus_value = 0;
        s.ensure_bonus();
        // grade jumped from 0 to 1, value computed.
        assert_eq!(s.bonus_grade, 1);
        assert!(s.bonus_value > 0);
    }

    #[test]
    fn test_reroll_bonus_does_not_remove_active_state() {
        let mut s = PreySlot::default();
        s.state = PreySlotState::Active;
        s.bonus_grade = 1;
        s.monster_race = 100;
        s.ticks_remaining = 1000;
        s.reroll_bonus();
        // Still active.
        assert_eq!(s.state, PreySlotState::Active);
    }

    #[test]
    fn test_reroll_bonus_resets_ticks_when_occupied() {
        let mut s = PreySlot::default();
        s.state = PreySlotState::Active;
        s.bonus_grade = 1;
        s.monster_race = 100;
        s.ticks_remaining = 100;
        s.reroll_bonus();
        // ticks reset to PREY_BONUS_TIME_SECS.
        assert_eq!(s.ticks_remaining, PREY_BONUS_TIME_SECS);
    }

    #[test]
    fn test_reroll_bonus_no_ticks_when_unoccupied() {
        let mut s = PreySlot::default();
        s.state = PreySlotState::Selection;
        s.bonus_grade = 1;
        // unoccupied (no race, no ticks).
        s.reroll_bonus();
        // Still no ticks (race=0 means not occupied).
        assert_eq!(s.ticks_remaining, 0);
    }

    #[test]
    fn test_set_monster_list_state_does_not_advance_inactive_when_empty() {
        let mut s = PreySlot::default();
        s.state = PreySlotState::Inactive;
        s.set_monster_list(vec![]);
        // Empty list — state unchanged.
        assert_eq!(s.state, PreySlotState::Inactive);
    }

    #[test]
    fn test_prey_slot_clone_independent() {
        let mut a = PreySlot::default();
        a.monster_list = vec![1, 2, 3];
        let mut b = a.clone();
        b.monster_list.push(99);
        assert_eq!(a.monster_list.len(), 3);
        assert_eq!(b.monster_list.len(), 4);
    }

    #[test]
    fn test_prey_constants_match_canary() {
        // Ensure docs match constants.
        assert_eq!(PREY_BONUS_TIME_SECS, 7_200);
        assert_eq!(PREY_FREE_REROLL_TIME_SECS, 72_000);
        assert_eq!(PREY_LIST_SIZE, 9);
    }

    #[test]
    fn test_get_damage_bonus_zero_when_no_active_slot() {
        let p = PlayerPrey::default();
        assert_eq!(p.get_damage_bonus(100), 0.0);
    }

    #[test]
    fn test_player_prey_get_loot_bonus_no_active_zero() {
        let p = PlayerPrey::default();
        assert_eq!(p.get_loot_bonus(100), 0.0);
    }

    #[test]
    fn test_prey_bonus_type_partial_eq() {
        assert_eq!(PreyBonusType::None, PreyBonusType::None);
        assert_ne!(PreyBonusType::DamageBoost, PreyBonusType::ImprovedLoot);
    }

    #[test]
    fn test_prey_slot_state_partial_eq() {
        assert_eq!(PreySlotState::Active, PreySlotState::Active);
        assert_ne!(PreySlotState::Locked, PreySlotState::Inactive);
    }
}
