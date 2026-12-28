//! Points of the Wheel of Destiny: how many a character has, which slots they
//! may go to and what happens to them when levels are lost.
//!
//! C++ side: `PlayerWheel::canPlayerSelectPointOnSlot`,
//! `saveSlotPointsOnPressSaveButton` and `reclaimExcessPoints`.

use super::player::Player;
use super::wheel::{PlayerWheel, WHEEL_MIN_LEVEL, WHEEL_SLOT_COUNT};
use crate::game::kv_store::{self, KvValue};

const MONK_QUEST_POINTS: u16 = 10;
/// Highest grade of a gem modifier, worth one wheel point.
const MAX_GRADE: u8 = 3;

/// Promotion scrolls: item id, KV name and points.
const PROMOTION_SCROLLS: [(u16, &str, u8); 5] = [
    (43946, "abridged", 3),
    (43947, "basic", 5),
    (43948, "revised", 9),
    (43949, "extended", 13),
    (43950, "advanced", 20),
];

/// Ring of a slot, from the centre outwards (C++ `getSlotPrioritaryOrder`).
fn ring(slot: u8) -> usize {
    match slot {
        15 | 16 | 21 | 22 => 0,
        9 | 10 | 14 | 17 | 20 | 23 | 27 | 28 => 1,
        3 | 4 | 8 | 11 | 13 | 18 | 19 | 24 | 26 | 29 | 33 | 34 => 2,
        2 | 5 | 7 | 12 | 25 | 30 | 32 | 35 => 3,
        _ => 4,
    }
}

/// Points that fill a slot.
pub fn slot_max_points(slot: u8) -> u16 {
    [50, 75, 100, 150, 200][ring(slot)]
}

/// Total points a character needs before using a slot of each ring.
const RING_REQUIREMENT: [u16; 5] = [0, 50, 125, 225, 375];

/// One of these slots has to be full before `slot` takes points.
fn slot_neighbours(slot: u8) -> &'static [u8] {
    match slot {
        1 => &[2, 7],
        2 => &[3, 8, 7],
        3 => &[4, 9, 8],
        4 => &[10, 3, 11, 5],
        5 => &[4, 11, 12],
        6 => &[5, 12],
        7 => &[8, 13, 2],
        8 => &[3, 9, 14, 13],
        9 => &[15, 10, 14, 8, 3],
        10 => &[16, 9, 4, 11, 17],
        11 => &[10, 17, 18, 4],
        12 => &[11, 18, 5],
        13 => &[8, 14, 19, 7],
        14 => &[15, 20, 8, 13, 9],
        17 => &[16, 23, 18, 11, 10],
        18 => &[17, 24, 11, 12],
        19 => &[20, 13, 26, 25],
        20 => &[21, 14, 27, 26, 19],
        23 => &[22, 17, 28, 29, 24],
        24 => &[23, 18, 29, 30],
        25 => &[26, 19, 32],
        26 => &[20, 27, 33, 19],
        27 => &[21, 28, 20, 26, 33],
        28 => &[22, 27, 23, 29, 34],
        29 => &[23, 28, 34, 24],
        30 => &[29, 24, 35],
        31 => &[25, 32],
        32 => &[26, 33, 25],
        33 => &[27, 34, 26, 32],
        34 => &[28, 33, 29, 35],
        35 => &[29, 34, 30],
        36 => &[30, 35],
        _ => &[],
    }
}

fn slots() -> impl Iterator<Item = u8> {
    1..WHEEL_SLOT_COUNT as u8
}

impl PlayerWheel {
    /// Points earned by level alone.
    pub fn level_points(&self, level: u32) -> u16 {
        level
            .saturating_sub(WHEEL_MIN_LEVEL)
            .saturating_mul(u32::from(self.points_per_level))
            .min(u32::from(u16::MAX)) as u16
    }

    /// Points from scrolls, the monk quest and the hunting task shop.
    pub fn extra_points(&self, level: u32) -> u16 {
        if level <= WHEEL_MIN_LEVEL {
            return 0;
        }
        let scrolls: u16 = self.unlocked_scrolls().map(|(_, points)| u16::from(points)).sum();
        let quest = if self.monk_quest { MONK_QUEST_POINTS } else { 0 };
        (scrolls + quest).saturating_add(self.extra_points_hunting)
    }

    pub fn get_wheel_points(&self, level: u32) -> u16 {
        self.level_points(level).saturating_add(self.extra_points(level))
    }

    /// Points that can be placed, with one more for each modifier at the top grade.
    fn available_points(&self, level: u32) -> u16 {
        let points = self.get_wheel_points(level);
        if points == 0 {
            return 0;
        }
        let graded = self
            .basic_grades
            .iter()
            .chain(&self.supreme_grades)
            .filter(|&&grade| grade == MAX_GRADE)
            .count();
        points.saturating_add(graded as u16)
    }

    pub fn total_spent_points(&self) -> u16 {
        self.slot_points
            .iter()
            .fold(0, |total, &points| total.saturating_add(points))
    }

    pub fn get_unused_points(&self, level: u32) -> u16 {
        self.available_points(level)
            .saturating_sub(self.total_spent_points())
    }

    pub fn set_slot_points(&mut self, slot: u8, points: u16) {
        if (1..WHEEL_SLOT_COUNT).contains(&usize::from(slot)) {
            self.slot_points[usize::from(slot)] = points;
        }
    }

    pub fn get_slot_points(&self, slot: u8) -> u16 {
        self.slot_points.get(usize::from(slot)).copied().unwrap_or(0)
    }

    /// Unlocked promotion scrolls: item id and points.
    pub fn unlocked_scrolls(&self) -> impl Iterator<Item = (u16, u8)> + '_ {
        PROMOTION_SCROLLS
            .iter()
            .filter(|(id, _, _)| self.scrolls.contains(id))
            .map(|&(id, _, points)| (id, points))
    }

    fn can_select_slot(&self, slot: u8, level: u32) -> bool {
        let neighbours = slot_neighbours(slot);
        self.get_wheel_points(level) >= RING_REQUIREMENT[ring(slot)]
            && (neighbours.is_empty()
                || neighbours
                    .iter()
                    .any(|&near| self.get_slot_points(near) == slot_max_points(near)))
    }

    /// Replace the points of every slot with the 36 values of the client.
    ///
    /// Returns `false` when some value was refused: the slot keeps no points
    /// if they do not fit in what is left, and the old ones if it is out of
    /// reach. Nothing changes when a value is above the size of its slot.
    pub fn place_points(&mut self, wanted: &[u16; WHEEL_SLOT_COUNT - 1], level: u32) -> bool {
        if slots().any(|slot| wanted[usize::from(slot) - 1] > slot_max_points(slot)) {
            return false;
        }
        let mut pending: Vec<u8> = slots().collect();
        pending.sort_by_key(|&slot| ring(slot));
        // A slot may depend on another one of the same ring, so what failed is
        // tried again until nothing more fits.
        loop {
            let before = pending.len();
            pending.retain(|&slot| {
                let points = wanted[usize::from(slot) - 1];
                if points > 0 && !self.can_select_slot(slot, level) {
                    return true;
                }
                self.set_slot_points(slot, 0);
                if points > self.get_unused_points(level) {
                    return true;
                }
                self.set_slot_points(slot, points);
                false
            });
            if pending.is_empty() {
                return true;
            }
            if pending.len() == before {
                break;
            }
        }
        self.drop_unreachable(level);
        false
    }

    fn drop_unreachable(&mut self, level: u32) -> bool {
        let mut changed = false;
        for slot in slots() {
            if self.get_slot_points(slot) > 0 && !self.can_select_slot(slot, level) {
                self.set_slot_points(slot, 0);
                changed = true;
            }
        }
        changed
    }

    /// Take back the points that `level` no longer pays for, from the outer
    /// ring inwards. Returns `true` when a slot changed.
    pub fn reclaim_excess_points(&mut self, level: u32, can_open: bool) -> bool {
        if !can_open {
            let changed = self.total_spent_points() > 0;
            self.slot_points = [0; WHEEL_SLOT_COUNT];
            return changed;
        }
        let mut changed = self.drop_unreachable(level);
        let mut excess = self
            .total_spent_points()
            .saturating_sub(self.available_points(level));
        while excess > 0 {
            let Some(slot) = slots()
                .filter(|&slot| self.get_slot_points(slot) > 0)
                .max_by_key(|&slot| {
                    let points = self.get_slot_points(slot);
                    let partial = points < slot_max_points(slot);
                    // The first slot wins a tie.
                    (ring(slot), partial, points, std::cmp::Reverse(slot))
                })
            else {
                break;
            };
            let points = self.get_slot_points(slot);
            let removed = excess.min(points);
            self.set_slot_points(slot, points - removed);
            excess -= removed;
            changed = true;
        }
        self.drop_unreachable(level) || changed
    }
}

fn kv_scope(player_id: u32) -> kv_store::KvScope {
    kv_store::scoped("player").scoped(&player_id.to_string())
}

impl Player {
    pub fn can_open_wheel(&self) -> bool {
        self.base_vocation() != 0
            && self.level > WHEEL_MIN_LEVEL
            && self.is_premium()
            && self.is_promoted()
    }

    /// Read from the KV store what gives extra wheel points.
    pub fn load_wheel_extra_points(&mut self) {
        let scope = kv_scope(self.id);
        let wheel = scope.scoped("wheel-of-destiny");
        let scrolls = wheel.scoped("scrolls");
        self.wheel.scrolls = PROMOTION_SCROLLS
            .iter()
            .filter(|(_, name, _)| scrolls.get(name) == Some(KvValue::Bool(true)))
            .map(|&(id, _, _)| id)
            .collect();
        self.wheel.extra_points_hunting = wheel
            .get("hunting-task-shop-extra-points")
            .and_then(|value| value.as_f64())
            .unwrap_or(0.0)
            .clamp(0.0, f64::from(u16::MAX)) as u16;
        self.refresh_monk_quest();
    }

    /// The quest scripts write these keys while the player is online.
    pub fn refresh_monk_quest(&mut self) {
        let quest = kv_scope(self.id)
            .scoped("quests")
            .scoped("the_way_of_the_monk_quest");
        self.wheel.monk_quest = quest.get("boolPointsWheel") == Some(KvValue::Bool(true))
            || quest
                .get("questline")
                .and_then(|value| value.as_f64())
                .is_some_and(|stage| stage >= 4.0);
    }

    /// Use a promotion scroll. `false` when the name is unknown or it was used.
    pub fn unlock_wheel_scroll(&mut self, name: &str) -> bool {
        let Some(&(id, _, _)) = PROMOTION_SCROLLS.iter().find(|(_, known, _)| *known == name)
        else {
            return false;
        };
        if self.wheel.scrolls.contains(&id) {
            return false;
        }
        self.wheel.scrolls.push(id);
        kv_scope(self.id)
            .scoped("wheel-of-destiny")
            .scoped("scrolls")
            .set(name, KvValue::Bool(true));
        true
    }

    /// Call after a level loss.
    pub fn reclaim_wheel_points(&mut self) {
        let can_open = self.can_open_wheel();
        if self.wheel.reclaim_excess_points(self.level, can_open) {
            self.wheel.recalculate(self.vocation as u8);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wanted(points: &[(u8, u16)]) -> [u16; WHEEL_SLOT_COUNT - 1] {
        let mut all = [0; WHEEL_SLOT_COUNT - 1];
        for &(slot, value) in points {
            all[usize::from(slot) - 1] = value;
        }
        all
    }

    #[test]
    fn points_count_from_level_51() {
        let mut wheel = PlayerWheel::default();
        wheel.extra_points_hunting = 7;
        wheel.scrolls = vec![43946, 43950];
        wheel.monk_quest = true;
        assert_eq!(wheel.get_wheel_points(0), 0);
        assert_eq!(wheel.get_wheel_points(50), 0);
        assert_eq!(wheel.level_points(51), 1);
        assert_eq!(wheel.get_wheel_points(51), 1 + 23 + 10 + 7);
    }

    #[test]
    fn neighbours_are_mutual() {
        for slot in slots() {
            for &near in slot_neighbours(slot) {
                // The centre has no requirement, and the outer ring opens nothing.
                if ring(near) == 0 || ring(slot) == 4 {
                    continue;
                }
                assert!(ring(near).abs_diff(ring(slot)) <= 1, "{slot} {near}");
            }
        }
    }

    #[test]
    fn a_slot_opens_next_to_a_full_one() {
        let mut wheel = PlayerWheel::default();
        assert!(wheel.place_points(&wanted(&[(15, 50), (9, 30)]), 130));
        assert_eq!(wheel.get_slot_points(9), 30);
        assert_eq!(wheel.get_unused_points(130), 0);

        let mut wheel = PlayerWheel::default();
        assert!(!wheel.place_points(&wanted(&[(15, 49), (9, 30)]), 130));
        assert_eq!(wheel.get_slot_points(15), 49);
        assert_eq!(wheel.get_slot_points(9), 0);
    }

    #[test]
    fn a_slot_may_open_another_of_the_same_ring() {
        // 9 is only reachable through 10, which comes later.
        let mut wheel = PlayerWheel::default();
        assert!(wheel.place_points(&wanted(&[(16, 50), (10, 75), (9, 20)]), 200));
        assert_eq!(wheel.total_spent_points(), 145);
    }

    #[test]
    fn forged_values_are_refused() {
        let mut wheel = PlayerWheel::default();
        assert!(!wheel.place_points(&wanted(&[(15, 51)]), 500));
        assert_eq!(wheel.total_spent_points(), 0);
        // Level 60 has 10 points.
        assert!(!wheel.place_points(&wanted(&[(15, 50)]), 60));
        assert_eq!(wheel.total_spent_points(), 0);
        // The outer ring needs 375 points even with a full neighbour.
        assert!(!wheel.place_points(&wanted(&[(15, 50), (9, 75), (3, 100), (2, 50), (1, 1)]), 400));
        assert_eq!(wheel.get_slot_points(1), 0);
    }

    #[test]
    fn removing_the_support_drops_what_depended_on_it() {
        let mut wheel = PlayerWheel::default();
        assert!(wheel.place_points(&wanted(&[(15, 50), (9, 75), (3, 100)]), 300));
        assert!(!wheel.place_points(&wanted(&[(3, 100)]), 300));
        assert_eq!(wheel.total_spent_points(), 0);
    }

    #[test]
    fn level_loss_takes_the_outer_points_first() {
        let mut wheel = PlayerWheel::default();
        assert!(wheel.place_points(&wanted(&[(15, 50), (9, 75), (14, 25)]), 200));
        assert!(!wheel.reclaim_excess_points(200, true));
        // Two levels less: the partial slot of the same ring pays.
        assert!(wheel.reclaim_excess_points(198, true));
        assert_eq!(wheel.get_slot_points(14), 23);
        assert_eq!(wheel.get_slot_points(9), 75);
        assert_eq!(wheel.get_unused_points(198), 0);
        // The ring is closed below 50 points, and then the centre is trimmed.
        assert!(wheel.reclaim_excess_points(80, true));
        assert_eq!(wheel.get_slot_points(9), 0);
        assert_eq!(wheel.get_slot_points(15), 30);
        // No wheel at all.
        assert!(wheel.reclaim_excess_points(80, false));
        assert_eq!(wheel.total_spent_points(), 0);
        assert!(!wheel.reclaim_excess_points(80, false));
    }
}
