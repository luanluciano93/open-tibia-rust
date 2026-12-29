//! What a player has on the task board: the bounty hunt with its talisman and
//! creature lists, and the tasks of the week.
//! C++ `BountyTaskData` (`iobountytasks.cpp`) and `WeeklyTaskData`
//! (`ioweeklytasks.cpp`). The actions on the world are in `game/task_board.rs`.

use crate::creatures::monster::monster::MonsterType;
use crate::creatures::player::prey::MIN_BESTIARY;
use crate::creatures::player::player::Player;
use crate::enums::item::Slot;
use rand::seq::SliceRandom;
use rand::Rng;

pub const TALISMAN_DAMAGE: usize = 0;
pub const TALISMAN_LIFE_LEECH: usize = 1;
pub const TALISMAN_BESTIARY: usize = 3;
pub const TALISMAN_PATHS: usize = 4;
pub const BOUNTY_CREATURES: usize = 3;
pub const LIST_SLOTS: usize = 5;
pub const MAX_REROLLS: u8 = 10;
pub const LAST_DIFFICULTY: u8 = 3;
const ITEM_BOUNTY_TALISMAN: u16 = 51_978;

/// C++ `getMinLevelForDifficulty`.
pub fn min_level(difficulty: u8) -> u32 {
    [8, 30, 150, 300].get(usize::from(difficulty)).copied().unwrap_or(8)
}

/// C++ `getUnlockedDifficulty`.
pub fn unlocked_difficulty(level: u32) -> u8 {
    (1..=LAST_DIFFICULTY).rev().find(|&difficulty| level >= min_level(difficulty)).unwrap_or(0)
}

fn suits(difficulty: u8, stars: u8) -> bool {
    match difficulty {
        0 => stars <= 1,
        1 => stars <= 3,
        2 => (3..=4).contains(&stars),
        3 => stars >= 4,
        _ => false,
    }
}

fn kills_to_ask(difficulty: u8, rng: &mut impl Rng) -> u16 {
    rng.gen_range(match difficulty {
        1 => 100..=200,
        2 => 200..=300,
        3 => 300..=600,
        _ => 50..=100,
    })
}

/// Creatures a task can ask for that are not `taken`, in random order.
fn candidates<'a>(
    bestiary: &[&'a MonsterType],
    difficulty: u8,
    always: &[u16],
    taken: &[u16],
    rng: &mut impl Rng,
) -> Vec<&'a MonsterType> {
    if bestiary.len() < MIN_BESTIARY {
        return Vec::new();
    }
    let mut kinds: Vec<_> = bestiary
        .iter()
        .copied()
        .filter(|kind| {
            !taken.contains(&kind.race_id)
                && !kind.is_any_boss()
                && kind.experience > 0
                && kind.is_preyable
                && !kind.is_prey_exclusive
                && (suits(difficulty, kind.bestiary_stars) || always.contains(&kind.race_id))
        })
        .collect();
    kinds.shuffle(rng);
    kinds
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum BountyState {
    #[default]
    None,
    Selection,
    Active,
    Completed,
}

impl BountyState {
    pub fn from_u8(value: u8) -> Self {
        match value {
            1 => Self::Selection,
            2 => Self::Active,
            3 => Self::Completed,
            _ => Self::None,
        }
    }
}

/// A hunt on offer, or the chosen one.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BountyTask {
    pub race_id: u16,
    pub required_kills: u16,
    pub kills: u16,
    pub reward_exp: u32,
    pub reward_points: u8,
    /// Button of the client: 0 selects the task.
    pub claim: u8,
    /// 1 silver, 2 gold.
    pub grade: u8,
    pub difficulty: u8,
    pub index: u8,
}

/// Creatures wanted and avoided when the offers are drawn.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ListSlot {
    pub unlocked: bool,
    pub preferred: u16,
    pub unwanted: u16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BountyTasks {
    pub state: BountyState,
    pub difficulty: u8,
    pub offers: Vec<BountyTask>,
    pub active: BountyTask,
    pub talisman: [u8; TALISMAN_PATHS],
    pub lists: Vec<ListSlot>,
    pub points: u32,
    pub rerolls: u8,
    /// Next free reroll, in milliseconds.
    pub free_reroll_at: i64,
}

impl Default for BountyTasks {
    fn default() -> Self {
        Self {
            state: BountyState::None,
            difficulty: 0,
            offers: Vec::new(),
            active: BountyTask::default(),
            talisman: [0; TALISMAN_PATHS],
            lists: Vec::new(),
            points: 0,
            rerolls: 0,
            free_reroll_at: 0,
        }
    }
}

fn last_talisman_level(path: usize) -> u8 {
    if path == TALISMAN_BESTIARY { 180 } else { 166 }
}

/// Points for the next level of a talisman path, if there is one.
pub fn talisman_cost(path: usize, level: u8) -> Option<u16> {
    (level < last_talisman_level(path)).then(|| 5 + u16::from(level) * 12)
}

/// In hundredths of percent. C++ `getTalismanBonusHundredths`.
pub fn talisman_bonus(path: usize, level: u8) -> u16 {
    let level = u16::from(level);
    match (path, level) {
        (_, 0) => 0,
        (TALISMAN_BESTIARY, 1..=20) => level * 100,
        (TALISMAN_BESTIARY, _) => (2_000 + (level - 20) * 50).min(10_000),
        (_, 1..=26) => 250 + (level - 1) * 50,
        _ => (1_500 + (level - 26) * 25).min(5_000),
    }
}

impl BountyTasks {
    #[cfg(test)]
    pub fn hunting(race_id: u16) -> Self {
        let active = BountyTask { race_id, required_kills: 100, ..BountyTask::default() };
        Self { state: BountyState::Active, active, ..Self::default() }
    }

    /// Fills the offers up to three. C++ `fillMissingCreatures`.
    pub fn fill_offers(&mut self, bestiary: &[&MonsterType], rng: &mut impl Rng) {
        self.prepare_lists();
        let of_lists = |pick: fn(&ListSlot) -> u16| {
            self.lists.iter().filter(|slot| slot.unlocked).map(pick).filter(|&race| race != 0)
        };
        let preferred: Vec<u16> = of_lists(|slot| slot.preferred).collect();
        let mut taken: Vec<u16> = of_lists(|slot| slot.unwanted).collect();
        taken.extend(self.offers.iter().map(|offer| offer.race_id));
        let missing = BOUNTY_CREATURES.saturating_sub(self.offers.len());
        let difficulty = self.difficulty;
        for kind in candidates(bestiary, difficulty, &preferred, &taken, rng).into_iter().take(missing) {
            let (grade, times) = match rng.gen_range(1..=100) {
                1..=2 => (2, 4),
                3..=10 => (1, 2),
                _ => (0, 1),
            };
            let (experience, points) = match difficulty {
                1 => (rng.gen_range(70..=100u64), 7u8),
                2 => (rng.gen_range(150..=200), 16),
                3 => (rng.gen_range(300..=400), 27),
                _ => (rng.gen_range(30..=50), 3),
            };
            self.offers.push(BountyTask {
                race_id: kind.race_id,
                required_kills: kills_to_ask(difficulty, rng),
                reward_exp: kind
                    .experience
                    .saturating_mul(experience)
                    .saturating_mul(times)
                    .min(u64::from(u32::MAX)) as u32,
                reward_points: points * times as u8,
                grade,
                difficulty,
                index: self.offers.len() as u8,
                ..BountyTask::default()
            });
        }
    }

    /// The first list is free. C++ `IOBountyTasks::initializeListSlots`.
    pub fn prepare_lists(&mut self) {
        if self.lists.is_empty() {
            self.lists = vec![ListSlot::default(); LIST_SLOTS];
            self.lists[0].unlocked = true;
        }
    }

    /// C++ `generateCreatureList`.
    pub fn draw_offers(&mut self, bestiary: &[&MonsterType], rng: &mut impl Rng) {
        self.offers.clear();
        self.fill_offers(bestiary, rng);
        self.state =
            if self.offers.is_empty() { BountyState::None } else { BountyState::Selection };
    }

    pub fn is_hunting(&self, race_id: u16) -> bool {
        self.state == BountyState::Active && race_id != 0 && self.active.race_id == race_id
    }

    /// `None` when the kill does not count, `Some(true)` when it ends the hunt.
    pub fn count_kill(&mut self, race_id: u16, times: u16) -> Option<bool> {
        if !self.is_hunting(race_id) {
            return None;
        }
        self.active.kills = self.active.kills.saturating_add(times).min(self.active.required_kills);
        let done = self.active.kills >= self.active.required_kills;
        if done {
            self.state = BountyState::Completed;
        }
        Some(done)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WeeklyKillTask {
    pub race_id: u16,
    pub total: u16,
    pub kills: u16,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WeeklyDeliveryTask {
    pub index: u8,
    pub item_id: u16,
    pub unknown: [u8; 2],
    pub total: u32,
    pub collected: u32,
    pub delivered: u8,
}

/// Item and amount a delivery can ask for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeliveryItem {
    pub item_id: u16,
    pub count: u16,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WeeklyTasks {
    pub any_total: u16,
    pub any_kills: u16,
    pub kills: Vec<WeeklyKillTask>,
    pub deliveries: Vec<WeeklyDeliveryTask>,
    pub difficulty: u8,
    pub multiplier: u8,
    pub kill_exp: u32,
    pub delivery_exp: u32,
    pub kills_done: u8,
    pub deliveries_done: u8,
    /// 1 shows the end of the week and the choice of the next difficulty.
    pub finished: u8,
    pub reward_points: u32,
    pub reward_soul_seals: u32,
    pub expansion: bool,
    /// The week ended while the player was away.
    pub needs_reward: bool,
    /// When the client last heard how many of the wanted items the player
    /// carries, in milliseconds, and how many they were.
    pub deliveries_shown: (i64, u32),
}

/// What a kill finished in the week.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WeeklyKill {
    pub counted: bool,
    pub any_done: bool,
    pub creature_done: bool,
}

/// C++ `calculateRewardExp`.
pub fn weekly_experience(level: u32, difficulty: u8) -> u32 {
    let level = u64::from(level);
    let experience = match level {
        0..=82 => (25 * level * level + 100).saturating_sub(75 * level),
        83..=999 => (1994.008 * level as f64).round() as u64,
        _ => 2 * level * level - 6 * level + 8,
    };
    let most = match difficulty {
        1 => 800_000,
        2 => 3_000_000,
        3 => u64::from(u32::MAX),
        _ => 200_000,
    };
    experience.min(most) as u32
}

/// C++ `getHTPMultiplier`.
fn points_multiplier(done: u32) -> u32 {
    match done {
        0..=4 => 1,
        5..=8 => 2,
        9..=12 => 3,
        13..=16 => 5,
        _ => 8,
    }
}

impl WeeklyTasks {
    pub fn is_running(&self) -> bool {
        !self.kills.is_empty() && self.finished == 0
    }

    pub fn wants_kill_of(&self, race_id: u16) -> bool {
        self.kills.iter().any(|task| task.race_id == race_id && task.kills < task.total)
    }

    pub fn wanted_items(&self) -> impl Iterator<Item = u16> + '_ {
        self.deliveries.iter().filter(|task| task.delivered == 0).map(|task| task.item_id)
    }

    /// C++ `generateWeeklyTasks`.
    pub fn start(
        &mut self,
        difficulty: u8,
        level: u32,
        bestiary: &[&MonsterType],
        items: &[DeliveryItem],
        rng: &mut impl Rng,
    ) {
        let experience = weekly_experience(level, difficulty);
        *self = Self {
            any_total: (u16::from(difficulty.min(LAST_DIFFICULTY)) + 1) * 1000,
            difficulty,
            multiplier: difficulty.min(LAST_DIFFICULTY),
            kill_exp: experience,
            delivery_exp: experience,
            expansion: self.expansion,
            ..Self::default()
        };
        self.fill(bestiary, items, rng);
    }

    /// As many tasks as the player has room for. C++ `ensureWeeklyTaskCount`.
    pub fn fill(
        &mut self,
        bestiary: &[&MonsterType],
        items: &[DeliveryItem],
        rng: &mut impl Rng,
    ) {
        let (kills, deliveries) = if self.expansion { (8, 9) } else { (5, 6) };
        self.kills.truncate(kills);
        self.deliveries.truncate(deliveries);
        if self.kills.len() < kills {
            let taken: Vec<u16> = self.kills.iter().map(|task| task.race_id).collect();
            let missing = kills - self.kills.len();
            for kind in candidates(bestiary, self.difficulty, &[], &taken, rng).into_iter().take(missing) {
                self.kills.push(WeeklyKillTask {
                    race_id: kind.race_id,
                    total: kills_to_ask(self.difficulty, rng),
                    kills: 0,
                });
            }
        }
        if self.deliveries.len() < deliveries {
            let mut items: Vec<_> = items.to_vec();
            items.shuffle(rng);
            for item in items {
                if self.deliveries.len() == deliveries {
                    break;
                }
                if self.deliveries.iter().any(|task| task.item_id == item.item_id) {
                    continue;
                }
                self.deliveries.push(WeeklyDeliveryTask {
                    index: self.deliveries.len() as u8,
                    item_id: item.item_id,
                    total: u32::from(item.count),
                    ..WeeklyDeliveryTask::default()
                });
            }
        }
    }

    /// `any` tells whether the creature counts for the task of any creature.
    pub fn count_kill(&mut self, race_id: u16, any: bool) -> WeeklyKill {
        let mut kill = WeeklyKill::default();
        if any && self.any_kills < self.any_total {
            self.any_kills += 1;
            kill.counted = true;
            kill.any_done = self.any_kills >= self.any_total;
        }
        let task = self.kills.iter_mut().find(|t| t.race_id == race_id && t.kills < t.total);
        if let Some(task) = task {
            task.kills += 1;
            kill.counted = true;
            kill.creature_done = task.kills >= task.total;
        }
        self.kills_done =
            self.kills_done.saturating_add(u8::from(kill.any_done) + u8::from(kill.creature_done));
        self.update_reward();
        kill
    }

    pub fn tasks_done(&self) -> u32 {
        u32::from(self.kills_done) + u32::from(self.deliveries_done)
    }

    /// Hunting task points and soul seals earned so far.
    /// C++ `recalculateWeeklyRewardValues`.
    pub fn update_reward(&mut self) {
        let per_kill = [25, 50, 100, 110].get(usize::from(self.difficulty)).copied().unwrap_or(25);
        let points = u32::from(self.kills_done) * per_kill + u32::from(self.deliveries_done) * 75;
        self.reward_points = points * points_multiplier(self.tasks_done());
        self.reward_soul_seals = self.tasks_done();
    }

    /// C++ `recalculateWeeklyTaskRewards`.
    pub fn level_changed(&mut self, level: u32) {
        if !self.kills.is_empty() {
            self.kill_exp = weekly_experience(level, self.difficulty);
            self.delivery_exp = self.kill_exp;
        }
    }
}

impl Player {
    pub fn is_bounty_talisman_equipped(&self) -> bool {
        self.inventory
            .get(Slot::Ammo as usize)
            .and_then(Option::as_ref)
            .is_some_and(|item| item.type_id == ITEM_BOUNTY_TALISMAN)
    }

    /// In hundredths of percent. C++ `getBountyTalismanBonus`.
    pub fn bounty_talisman_bonus(&self, race_id: u16, path: usize) -> u16 {
        if self.bounty_tasks.is_hunting(race_id) && self.is_bounty_talisman_equipped() {
            talisman_bonus(path, self.bounty_tasks.talisman[path])
        } else {
            0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::items::item::Item;

    fn bestiary() -> Vec<MonsterType> {
        (1..=60)
            .map(|race_id| MonsterType {
                race_id,
                experience: 10,
                is_preyable: true,
                bestiary_stars: (race_id % 6) as u8,
                ..MonsterType::default()
            })
            .collect()
    }

    #[test]
    fn offers_follow_the_difficulty_and_the_lists() {
        let kinds = bestiary();
        let kinds: Vec<&MonsterType> = kinds.iter().collect();
        let mut rng = rand::thread_rng();
        for (difficulty, stars, kills) in [(0, 0..=1, 50..=100), (2, 3..=4, 200..=300), (3, 4..=5, 300..=600)] {
            let mut tasks = BountyTasks { difficulty, ..BountyTasks::default() };
            tasks.draw_offers(&kinds, &mut rng);
            assert_eq!((tasks.state, tasks.offers.len()), (BountyState::Selection, 3));
            for (index, offer) in tasks.offers.iter().enumerate() {
                assert!(stars.contains(&(offer.race_id % 6)) && kills.contains(&offer.required_kills));
                assert_eq!(usize::from(offer.index), index);
            }
        }
        let mut tasks = BountyTasks::default();
        tasks.prepare_lists();
        // Only two easy creatures are left, plus the wanted one.
        let few: Vec<&MonsterType> =
            kinds.iter().copied().filter(|kind| kind.race_id % 6 > 1 || kind.race_id <= 7).collect();
        tasks.lists[0] = ListSlot { unlocked: true, preferred: 5, unwanted: 7 };
        tasks.lists[1] = ListSlot { unlocked: false, preferred: 4, unwanted: 6 };
        tasks.draw_offers(&few, &mut rng);
        let mut races: Vec<u16> = tasks.offers.iter().map(|offer| offer.race_id).collect();
        races.sort_unstable();
        assert_eq!(races, [1, 5, 6], "7 is unwanted and the second list is locked");
        tasks.draw_offers(&kinds[..35], &mut rng);
        assert_eq!(tasks.state, BountyState::None);
    }

    #[test]
    fn a_hunt_ends_at_its_kills() {
        let mut tasks = BountyTasks::hunting(7);
        assert_eq!(tasks.count_kill(8, 1), None);
        assert_eq!(tasks.count_kill(7, 60), Some(false));
        assert_eq!(tasks.count_kill(7, 60), Some(true));
        assert_eq!((tasks.active.kills, tasks.state), (100, BountyState::Completed));
        assert_eq!(tasks.count_kill(7, 1), None);
    }

    #[test]
    fn the_talisman_grows_as_in_the_cpp() {
        for (level, bonus) in [(0, 0), (1, 250), (26, 1_500), (27, 1_525), (166, 5_000)] {
            assert_eq!(talisman_bonus(TALISMAN_DAMAGE, level), bonus, "{level}");
        }
        for (level, bonus) in [(1, 100), (20, 2_000), (21, 2_050), (180, 10_000)] {
            assert_eq!(talisman_bonus(TALISMAN_BESTIARY, level), bonus, "{level}");
        }
        assert_eq!((talisman_cost(0, 0), talisman_cost(0, 165)), (Some(5), Some(1_985)));
        assert_eq!((talisman_cost(0, 166), talisman_cost(TALISMAN_BESTIARY, 166)), (None, Some(1_997)));
    }

    #[test]
    fn the_talisman_works_worn_and_on_the_hunted_creature() {
        let mut player = Player::new(1, 1);
        player.bounty_tasks = BountyTasks::hunting(7);
        player.bounty_tasks.talisman[TALISMAN_DAMAGE] = 1;
        assert_eq!(player.bounty_talisman_bonus(7, TALISMAN_DAMAGE), 0);
        player.inventory[Slot::Ammo as usize] = Some(Item::from_type_with_id(1, ITEM_BOUNTY_TALISMAN, 1));
        assert_eq!(player.bounty_talisman_bonus(7, TALISMAN_DAMAGE), 250);
        assert_eq!(player.bounty_talisman_bonus(8, TALISMAN_DAMAGE), 0);
    }

    #[test]
    fn the_week_has_more_tasks_with_the_expansion() {
        let kinds = bestiary();
        let kinds: Vec<&MonsterType> = kinds.iter().collect();
        let items: Vec<_> = (1..=9).map(|item_id| DeliveryItem { item_id, count: 2 }).collect();
        let mut rng = rand::thread_rng();
        let mut week = WeeklyTasks { kills_done: 3, finished: 1, ..WeeklyTasks::default() };
        week.start(1, 100, &kinds, &items, &mut rng);
        assert_eq!((week.kills.len(), week.deliveries.len()), (5, 6));
        assert_eq!((week.any_total, week.kills_done, week.finished), (2_000, 0, 0));
        assert_eq!((week.kill_exp, week.multiplier), (199_401, 1));
        let first = week.kills.clone();
        week.expansion = true;
        week.fill(&kinds, &items, &mut rng);
        assert_eq!((week.kills.len(), week.deliveries.len()), (8, 9));
        assert_eq!(week.kills[..5], first[..], "the tasks under way stay");
        let mut delivered: Vec<u16> = week.wanted_items().collect();
        delivered.sort_unstable();
        delivered.dedup();
        assert_eq!(delivered.len(), 9);
    }

    #[test]
    fn a_kill_counts_for_the_creature_and_for_any() {
        let mut week = WeeklyTasks {
            any_total: 2,
            kills: vec![WeeklyKillTask { race_id: 7, total: 1, kills: 0 }],
            difficulty: 2,
            ..WeeklyTasks::default()
        };
        assert_eq!(week.count_kill(9, false), WeeklyKill::default());
        let kill = week.count_kill(7, true);
        assert!(kill.creature_done && !kill.any_done);
        assert_eq!((week.reward_points, week.reward_soul_seals), (100, 1));
        assert!(week.count_kill(7, true).any_done);
        assert_eq!(week.count_kill(7, true), WeeklyKill::default());
        week.deliveries_done = 3;
        week.update_reward();
        assert_eq!((week.reward_points, week.tasks_done()), ((200 + 225) * 2, 5));
    }

    #[test]
    fn the_experience_of_the_week_has_a_cap_by_difficulty() {
        for (level, difficulty, experience) in [
            (1, 0, 50),
            (8, 0, 1_100),
            (82, 0, 162_050),
            (300, 0, 200_000),
            (300, 2, 598_202),
            (1000, 3, 1_994_008),
        ] {
            assert_eq!(weekly_experience(level, difficulty), experience, "{level}/{difficulty}");
        }
        assert_eq!([7, 29, 30, 150, 300].map(unlocked_difficulty), [0, 0, 1, 2, 3]);
    }
}
