//! The three prey slots: which creature, which bonus and for how long.
//! C++ `PreySlot` and the prey half of `IOPrey`. What needs the world (money,
//! packets) is in `game/prey.rs`.

use rand::seq::SliceRandom;
use rand::Rng;

use crate::config::{get_boolean, get_integer};
use crate::creatures::monster::monster::MonsterType;
use crate::creatures::player::bestiary::race_index;
use crate::creatures::player::combat_state::now_ms;

const LIST_SIZE: usize = 9;
/// With fewer creatures there is no way to fill the lists without repeating.
pub(crate) const MIN_BESTIARY: usize = 36;
const MAX_GRADE: u8 = 10;
const SECOND_SLOT: usize = 1;
const THIRD_SLOT: usize = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum PreyBonusType {
    DamageBoost = 0,
    DamageReduction = 1,
    XpBonus = 2,
    ImprovedLoot = 3,
    None = 4,
}

impl PreyBonusType {
    const ALL: [Self; 4] =
        [Self::DamageBoost, Self::DamageReduction, Self::XpBonus, Self::ImprovedLoot];

    pub fn from_u8(value: u8) -> Self {
        Self::ALL.into_iter().find(|bonus| *bonus as u8 == value).unwrap_or(Self::None)
    }

    /// Percentage of the bonus with `grade` stars.
    fn percent(self, grade: u8) -> u16 {
        let grade = u16::from(grade);
        match self {
            Self::DamageBoost => 2 * grade + 5,
            Self::DamageReduction => 2 * grade + 10,
            _ => 3 * grade + 10,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum PreySlotState {
    Locked = 0,
    Inactive = 1,
    Active = 2,
    Selection = 3,
    SelectionChangeMonster = 4,
    /// Any creature of the bestiary, paid with cards.
    ListSelection = 5,
}

impl PreySlotState {
    pub fn from_u8(value: u8) -> Self {
        match value {
            1 => Self::Inactive,
            2 => Self::Active,
            3 => Self::Selection,
            4 => Self::SelectionChangeMonster,
            5 => Self::ListSelection,
            _ => Self::Locked,
        }
    }
}

/// What happens when the time of a slot ends.
pub mod option {
    pub const NONE: u8 = 0;
    pub const AUTOMATIC_REROLL: u8 = 1;
    pub const LOCKED: u8 = 2;
}

#[derive(Debug, Clone)]
pub struct PreySlot {
    pub index: u8,
    pub state: PreySlotState,
    pub monster_race: u16,
    pub option: u8,
    pub bonus_type: PreyBonusType,
    pub bonus_value: u16,
    pub bonus_grade: u8,
    pub seconds_left: u16,
    pub monster_list: Vec<u16>,
    /// When the next list is free, in milliseconds.
    pub free_reroll_ms: i64,
}

impl PreySlot {
    fn empty(index: u8) -> Self {
        Self {
            index,
            state: PreySlotState::Locked,
            monster_race: 0,
            option: option::NONE,
            bonus_type: PreyBonusType::None,
            bonus_value: 5,
            bonus_grade: 1,
            seconds_left: 0,
            monster_list: Vec::new(),
            free_reroll_ms: 0,
        }
    }

    /// The slot of a new character: it already comes with a bonus.
    fn fresh(index: u8) -> Self {
        let mut slot = Self::empty(index);
        slot.roll_bonus();
        slot.wait_for_free_list();
        slot
    }

    pub fn is_occupied(&self) -> bool {
        self.monster_race != 0 && self.seconds_left > 0
    }

    pub fn can_select(&self) -> bool {
        !matches!(self.state, PreySlotState::Locked | PreySlotState::Active)
    }

    pub fn wait_for_free_list(&mut self) {
        self.free_reroll_ms = now_ms() + get_integer("preyFreeRerollTime") * 1000;
    }

    pub fn list_is_free(&self) -> bool {
        self.free_reroll_ms <= now_ms()
    }

    pub fn free_reroll_seconds(&self) -> u32 {
        ((self.free_reroll_ms - now_ms()) / 1000).clamp(0, i64::from(u32::MAX)) as u32
    }

    /// Frees the slot. `keep_bonus` leaves type and stars for the next creature.
    pub fn erase(&mut self, keep_bonus: bool) {
        if !keep_bonus {
            self.bonus_type = PreyBonusType::None;
            self.bonus_value = 5;
            self.bonus_grade = 1;
        }
        self.state = PreySlotState::Selection;
        self.option = option::NONE;
        self.monster_race = 0;
        self.seconds_left = 0;
    }

    /// Another bonus with more stars, up to ten. With ten the type always changes.
    pub fn roll_bonus(&mut self) {
        let mut rng = rand::thread_rng();
        let old = (self.bonus_grade == MAX_GRADE).then_some(self.bonus_type);
        let types: Vec<_> =
            PreyBonusType::ALL.into_iter().filter(|bonus| Some(*bonus) != old).collect();
        self.bonus_type = *types.choose(&mut rng).expect("bonus types");
        self.bonus_grade = if self.bonus_grade >= MAX_GRADE - 1 {
            MAX_GRADE
        } else {
            rng.gen_range(self.bonus_grade + 1..=MAX_GRADE)
        };
        self.bonus_value = self.bonus_type.percent(self.bonus_grade);
    }

    pub fn restart_time(&mut self) {
        self.seconds_left = get_integer("preyBonusTime").clamp(0, i64::from(u16::MAX)) as u16;
    }

    pub fn hunt(&mut self, race_id: u16) {
        if self.bonus_type == PreyBonusType::None {
            self.roll_bonus();
        }
        self.state = PreySlotState::Active;
        self.monster_race = race_id;
        self.monster_list.retain(|&other| other != race_id);
        self.restart_time();
    }
}

#[derive(Debug, Clone)]
pub struct PlayerPrey {
    pub slots: [PreySlot; 3],
}

impl Default for PlayerPrey {
    fn default() -> Self {
        Self { slots: [0, 1, 2].map(PreySlot::empty) }
    }
}

impl PlayerPrey {
    /// The slots of a character that never had any (C++ `initializePrey`).
    pub fn start(&mut self, premium: bool, level: u32) {
        self.slots = [0, 1, 2].map(PreySlot::fresh);
        for index in 0..self.slots.len() {
            let locked = (index == THIRD_SLOT && !get_boolean("preyFreeThirdSlot"))
                || (index == SECOND_SLOT && !premium);
            self.slots[index].state = if !get_boolean("preySystemEnabled") {
                PreySlotState::Inactive
            } else if locked {
                PreySlotState::Locked
            } else {
                self.reload_list(index, level);
                PreySlotState::Selection
            };
        }
    }

    /// Slots read from the database: the second opens with premium, and
    /// creatures that no longer exist are left out.
    pub fn after_load(&mut self, premium: bool) {
        let second = &mut self.slots[SECOND_SLOT];
        if second.state == PreySlotState::Locked && premium {
            second.state = PreySlotState::Selection;
        }
        let known = race_index();
        if known.creatures.is_empty() {
            return;
        }
        for slot in &mut self.slots {
            slot.monster_list.retain(|&race| known.creature(race).is_some());
            if slot.state == PreySlotState::Active && known.creature(slot.monster_race).is_none() {
                slot.erase(true);
            }
        }
    }

    /// The third slot is bought in the store.
    pub fn unlock_third(&mut self, unlocked: bool, level: u32) {
        if unlocked {
            self.slots[THIRD_SLOT].erase(false);
            self.reload_list(THIRD_SLOT, level);
        } else {
            self.slots[THIRD_SLOT].state = PreySlotState::Locked;
        }
    }

    pub fn has_third(&self) -> bool {
        self.slots[THIRD_SLOT].state != PreySlotState::Locked
    }

    /// Draws nine creatures that are in no other slot.
    pub fn reload_list(&mut self, index: usize, level: u32) {
        let mut taken: Vec<u16> =
            self.slots.iter().flat_map(|slot| slot.monster_list.iter().copied()).collect();
        taken.extend(self.slots.iter().filter(|slot| slot.is_occupied()).map(|s| s.monster_race));
        self.slots[index].monster_list = if get_boolean("preySystemEnabled") {
            draw_list(&race_index().creatures, &taken, level)
        } else {
            Vec::new()
        };
    }

    pub fn hunting(&self, race_id: u16) -> Option<&PreySlot> {
        self.slots.iter().find(|slot| race_id != 0 && slot.monster_race == race_id)
    }

    fn bonus(&self, race_id: u16, bonus: PreyBonusType) -> u16 {
        self.hunting(race_id)
            .filter(|slot| slot.is_occupied() && slot.bonus_type == bonus)
            .map_or(0, |slot| slot.bonus_value)
    }

    pub fn damage_bonus(&self, race_id: u16) -> u16 {
        self.bonus(race_id, PreyBonusType::DamageBoost)
    }

    pub fn damage_reduction(&self, race_id: u16) -> u16 {
        self.bonus(race_id, PreyBonusType::DamageReduction)
    }

    pub fn experience_bonus(&self, race_id: u16) -> u16 {
        self.bonus(race_id, PreyBonusType::XpBonus)
    }

    pub fn loot_bonus(&self, race_id: u16) -> u16 {
        self.bonus(race_id, PreyBonusType::ImprovedLoot)
    }
}

/// How many creatures of 1 star or less, 2, 3 and 4 stars or more.
fn stages(level: u32) -> [u8; 4] {
    match level / 100 {
        0 => [3, 3, 2, 1],
        1 | 2 => [1, 3, 3, 2],
        3 | 4 => [1, 2, 3, 3],
        _ => [1, 1, 3, 4],
    }
}

fn draw_list(bestiary: &[&'static MonsterType], taken: &[u16], level: u32) -> Vec<u16> {
    if bestiary.len() < MIN_BESTIARY {
        return Vec::new();
    }
    let mut candidates: Vec<_> = bestiary
        .iter()
        .filter(|kind| {
            !taken.contains(&kind.race_id)
                && !kind.is_any_boss()
                && kind.experience > 0
                && kind.is_preyable
                && !kind.is_prey_exclusive
        })
        .collect();
    candidates.shuffle(&mut rand::thread_rng());
    let mut wanted = stages(level);
    let mut list = Vec::with_capacity(LIST_SIZE);
    let mut spare = Vec::new();
    for kind in candidates {
        let left = &mut wanted[usize::from(kind.bestiary_stars.clamp(1, 4)) - 1];
        if *left > 0 {
            *left -= 1;
            list.push(kind.race_id);
        } else {
            spare.push(kind.race_id);
        }
    }
    list.extend(spare.into_iter().take(LIST_SIZE.saturating_sub(list.len())));
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bestiary() -> Vec<&'static MonsterType> {
        let kinds: Vec<MonsterType> = (1..=60)
            .map(|race_id| MonsterType {
                race_id,
                experience: 10,
                is_preyable: true,
                bestiary_stars: (race_id % 6) as u8,
                ..MonsterType::default()
            })
            .collect();
        Box::leak(kinds.into_boxed_slice()).iter().collect()
    }

    #[test]
    fn a_list_has_nine_new_creatures_of_the_right_difficulty() {
        let bestiary = bestiary();
        let taken: Vec<u16> = (1..=20).collect();
        let list = draw_list(&bestiary, &taken, 50);
        let mut unique = list.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!((list.len(), unique.len()), (9, 9));
        assert!(list.iter().all(|race| !taken.contains(race)));
        let hard = list.iter().filter(|&&race| race % 6 >= 4).count();
        assert_eq!(hard, 1, "one with four stars or more below level 100");
        assert!(draw_list(&bestiary[..35], &[], 50).is_empty());
    }

    #[test]
    fn rolling_always_adds_stars_and_ends_changing_only_the_type() {
        let mut slot = PreySlot::empty(0);
        for _ in 0..9 {
            let before = slot.bonus_grade;
            slot.roll_bonus();
            assert!(slot.bonus_grade > before || before == MAX_GRADE);
            assert_eq!(slot.bonus_value, slot.bonus_type.percent(slot.bonus_grade));
        }
        assert_eq!(slot.bonus_grade, MAX_GRADE);
        let before = slot.bonus_type;
        slot.roll_bonus();
        assert_ne!(slot.bonus_type, before);
    }

    #[test]
    fn the_bonus_is_only_for_the_hunted_creature_while_there_is_time() {
        let mut prey = PlayerPrey::default();
        let slot = &mut prey.slots[0];
        slot.monster_list = vec![7, 8];
        slot.hunt(7);
        slot.bonus_type = PreyBonusType::XpBonus;
        slot.bonus_value = 40;
        slot.seconds_left = 60;
        assert_eq!(slot.monster_list, [8]);
        assert_eq!((prey.experience_bonus(7), prey.experience_bonus(8)), (40, 0));
        assert_eq!(prey.loot_bonus(7), 0);
        prey.slots[0].seconds_left = 0;
        assert_eq!(prey.experience_bonus(7), 0);
    }

    #[test]
    fn premium_opens_the_second_slot_and_the_store_the_third() {
        let mut prey = PlayerPrey::default();
        prey.after_load(false);
        assert_eq!(prey.slots[SECOND_SLOT].state, PreySlotState::Locked);
        prey.after_load(true);
        assert_eq!(prey.slots[SECOND_SLOT].state, PreySlotState::Selection);
        assert!(!prey.has_third());
        prey.unlock_third(true, 8);
        assert!(prey.has_third());
    }
}
