//! Badges of the account, shown in the cyclopedia and in the friend list.
//! Kept in the KV store as `player.<guid>.badges`. C++ `PlayerBadge`.

use crate::creatures::player::player::Player;
use crate::enums::creature::VocationType;
use crate::game::kv_store::{self, KvScope, KvValue};

/// What unlocks a badge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BadgeRule {
    /// Years, counted in loyalty points as in C++.
    AccountAge(u32),
    Loyalty(u32),
    /// Levels of all characters together.
    AllLevels(u32),
    /// That level with a character of each vocation.
    AllVocations(u32),
    /// Tournaments are not played here.
    Tournaments(u32),
    TournamentPoints(u32),
}
use BadgeRule::*;

#[derive(Debug, Clone, Copy)]
pub struct BadgeDef {
    pub id: u8,
    pub name: &'static str,
    rule: BadgeRule,
}

impl BadgeDef {
    pub fn description(&self) -> String {
        match self.rule {
            AccountAge(amount) => format!("Reach {amount} year(s) of account loyalty."),
            Loyalty(amount) => format!("Earn {amount} loyalty points."),
            AllLevels(amount) => {
                format!("Reach a combined level of {amount} with the characters on your account.")
            }
            AllVocations(amount) => {
                format!("Reach level {amount} with a character of each vocation on your account.")
            }
            Tournaments(amount) => format!("Participate in {amount} tournament(s)."),
            TournamentPoints(amount) => format!("Earn {amount} tournament points."),
        }
    }
}

const fn badge(id: u8, name: &'static str, rule: BadgeRule) -> BadgeDef {
    BadgeDef { id, name, rule }
}

/// C++ `Game::m_badges`, by id.
pub const BADGES: &[BadgeDef] = &[
    badge(1, "Fledegeling Hero", AccountAge(1)),
    badge(2, "Veteran Hero", AccountAge(5)),
    badge(3, "Senior Hero", AccountAge(10)),
    badge(4, "Ancient Hero", AccountAge(15)),
    badge(5, "Exalted Hero", AccountAge(20)),
    badge(6, "Tibia Loyalist (Grade 1)", Loyalty(100)),
    badge(7, "Tibia Loyalist (Grade 2)", Loyalty(1000)),
    badge(8, "Tibia Loyalist (Grade 3)", Loyalty(5000)),
    badge(9, "Global Player (Grade 1)", AllLevels(500)),
    badge(10, "Global Player (Grade 2)", AllLevels(1000)),
    badge(11, "Global Player (Grade 3)", AllLevels(2000)),
    badge(12, "Master Class (Grade 1)", AllVocations(100)),
    badge(13, "Master Class (Grade 2)", AllVocations(250)),
    badge(14, "Master Class (Grade 3)", AllVocations(500)),
    badge(15, "Freshman of the Tournament", Tournaments(1)),
    badge(16, "Regular of the Tournament", Tournaments(5)),
    badge(17, "Hero of the Tournament", Tournaments(10)),
    badge(18, "Tournament Competitor", TournamentPoints(1000)),
    badge(19, "Tournament Challenger", TournamentPoints(2500)),
    badge(20, "Tournament Master", TournamentPoints(5000)),
    badge(21, "Tournament Champion", TournamentPoints(10_000)),
];

fn unlocked_scope(player: &Player) -> KvScope {
    kv_store::scoped("player")
        .scoped(&player.id.to_string())
        .scoped("badges")
        .scoped("unlocked")
}

const OLD_BADGES: i32 = 110_000;

impl Player {
    pub fn has_badge(&self, id: u8) -> bool {
        self.progress.badges.contains(&id)
    }

    /// False when there is no such badge or the player has it already.
    pub fn add_badge(&mut self, id: u8) -> bool {
        let badge = BADGES.iter().find(|badge| badge.id == id);
        let Some(badge) = badge.filter(|_| !self.has_badge(id)) else {
            return false;
        };
        let now = KvValue::Int(kv_store::now_seconds() as i64);
        unlocked_scope(self).set(badge.name, now);
        self.progress.badges.push(id);
        true
    }

    /// Reads the badges saved, moves the ones older versions kept in storages
    /// and adds the new ones. C++ `PlayerBadge::checkAndUpdateNewBadges`.
    pub fn load_badges(&mut self) {
        let names = unlocked_scope(self).keys();
        let saved = BADGES.iter().filter(|badge| names.iter().any(|name| name == badge.name));
        self.progress.badges = saved.map(|badge| badge.id).collect();
        for badge in BADGES {
            let old = self.storage.remove(&(OLD_BADGES + i32::from(badge.id)));
            if old.is_some_and(|value| value > 0) || self.fulfils(badge.rule) {
                self.add_badge(badge.id);
            }
        }
    }

    fn fulfils(&self, rule: BadgeRule) -> bool {
        let characters = &self.progress.account_characters;
        match rule {
            AccountAge(years) => self.progress.loyalty_points / 365 >= years,
            Loyalty(points) => self.progress.loyalty_points >= points,
            AllLevels(amount) => {
                characters.iter().map(|(level, _)| u64::from(*level)).sum::<u64>()
                    >= u64::from(amount)
            }
            AllVocations(amount) => (1..=5).all(|base| {
                characters
                    .iter()
                    .any(|(level, vocation)| *level >= amount && base_vocation(*vocation) == base)
            }),
            Tournaments(_) | TournamentPoints(_) => false,
        }
    }
}

/// 1 to 5 for the five vocations, promoted or not.
fn base_vocation(vocation: u16) -> u16 {
    use VocationType::{ExaltedMonk, Monk};
    match vocation {
        1..=4 => vocation,
        5..=8 => vocation - 4,
        _ if vocation == Monk as u16 || vocation == ExaltedMonk as u16 => 5,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn badges_of_the_account() {
        kv_store::init();
        let mut player = Player::new(990_003, 1);
        player.id = 990_003;
        player.progress.loyalty_points = 1000;
        player.progress.account_characters = vec![(120, 5), (100, 2), (300, 7), (100, 4), (99, 9)];
        player.storage.insert(OLD_BADGES + 18, 1);
        player.load_badges();
        assert_eq!(player.progress.badges, [1, 6, 7, 9, 18]);

        player.progress.account_characters.push((100, 10));
        player.load_badges();
        assert!(player.has_badge(12) && !player.has_badge(13) && player.has_badge(18));
        assert!(!player.add_badge(12) && !player.add_badge(200));
    }
}
