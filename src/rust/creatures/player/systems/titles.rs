//! Titles of the cyclopedia, unlocked by what the player did. Kept in the KV
//! store as `player.<guid>.titles`. C++ `PlayerTitle`.

use crate::creatures::monster::monster::BossRarity::{self, Archfoe, Bane, Nemesis};
use crate::creatures::player::bestiary::{boss_level, race_index};
use crate::creatures::player::player::Player;
use crate::enums::creature::PlayerSex;
use crate::game::kv_store::{self, KvScope, KvValue};

/// What unlocks a title.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TitleRule {
    /// Money in the bank.
    Gold(u64),
    Mounts(usize),
    Outfits(usize),
    Level(u32),
    /// First of a highscore category.
    TopOf(u8),
    /// Every entry of a class of the bestiary, or of all of them.
    Bestiary(Option<u8>),
    /// That many bosses of a rarity, or all of them.
    Bosses(Option<BossRarity>, Option<usize>),
    LoginStreak(u32),
    TaskPoints(u32),
    MapPercent(u32),
    GuildLeader,
    /// Both addons of the outfit, by its look type of each sex.
    FullOutfit([u16; 2]),
    Kills(u16, u32),
    CharmPoints(u32),
    BossPoints(u64),
    /// Given by scripts only.
    ByHand,
}
use TitleRule::*;

#[derive(Debug, Clone, Copy)]
pub struct TitleDef {
    pub id: u8,
    pub name: &'static str,
    /// Empty when it is the same.
    pub female_name: &'static str,
    pub description: &'static str,
    /// Stays after the player no longer fulfils it.
    pub permanent: bool,
    rule: TitleRule,
}

impl TitleDef {
    pub fn name_for(&self, sex: PlayerSex) -> &'static str {
        if sex == PlayerSex::Female && !self.female_name.is_empty() {
            self.female_name
        } else {
            self.name
        }
    }
}

const fn title(
    id: u8,
    name: &'static str,
    female_name: &'static str,
    description: &'static str,
    permanent: bool,
    rule: TitleRule,
) -> TitleDef {
    TitleDef { id, name, female_name, description, permanent, rule }
}

/// C++ `Game::m_titles`, by id.
#[rustfmt::skip]
pub const TITLES: &[TitleDef] = &[
    title(1, "Gold Hoarder", "", "Earned at least 1,000,000 gold.", false, Gold(1_000_000)),
    title(2, "Platinum Hoarder", "", "Earned at least 10,000,000 gold.", false, Gold(10_000_000)),
    title(3, "Crystal Hoarder", "", "Earned at least 100,000,000 gold.", false, Gold(100_000_000)),
    title(4, "Beaststrider (Grade 1)", "", "Unlocked 10 or more Mounts.", true, Mounts(10)),
    title(5, "Beaststrider (Grade 2)", "", "Unlocked 20 or more Mounts.", true, Mounts(20)),
    title(6, "Beaststrider (Grade 3)", "", "Unlocked 30 or more Mounts.", true, Mounts(30)),
    title(7, "Beaststrider (Grade 4)", "", "Unlocked 40 or more Mounts.", true, Mounts(40)),
    title(8, "Beaststrider (Grade 5)", "", "Unlocked 50 or more Mounts.", true, Mounts(50)),
    title(9, "Tibia's Topmodel (Grade 1)", "", "Unlocked 10 or more Outfits.", true, Outfits(10)),
    title(10, "Tibia's Topmodel (Grade 2)", "", "Unlocked 20 or more Outfits.", true, Outfits(20)),
    title(11, "Tibia's Topmodel (Grade 3)", "", "Unlocked 30 or more Outfits.", true, Outfits(30)),
    title(12, "Tibia's Topmodel (Grade 4)", "", "Unlocked 40 or more Outfits.", true, Outfits(40)),
    title(13, "Tibia's Topmodel (Grade 5)", "", "Unlocked 50 or more Outfits.", true, Outfits(50)),
    title(14, "Trolltrasher", "", "Reached level 50.", false, Level(50)),
    title(15, "Cyclopscamper", "", "Reached level 100.", false, Level(100)),
    title(16, "Dragondouser", "", "Reached level 200.", false, Level(200)),
    title(17, "Demondoom", "", "Reached level 300.", false, Level(300)),
    title(18, "Drakenbane", "", "Reached level 400.", false, Level(400)),
    title(19, "Silencer", "", "Reached level 500.", false, Level(500)),
    title(20, "Exalted", "", "Reached level 1000.", false, Level(1000)),
    title(21, "Apex Predator", "", "Highest Level on character's world.", false, TopOf(0)),
    title(22, "Big Boss", "", "Highest score of accumulated boss points on character's world.", false, TopOf(14)),
    title(23, "Jack of all Taints", "", "Highest score for killing Goshnar and his aspects on character's world.", false, ByHand),
    title(24, "Legend of Fishing", "", "Highest fishing level on character's world.", false, TopOf(7)),
    title(25, "Legend of Magic", "", "Highest magic level on character's world.", false, TopOf(8)),
    title(26, "Legend of Marksmanship", "", "Highest distance level on character's world.", false, TopOf(5)),
    title(27, "Legend of the Axe", "", "Highest axe level on character's world.", false, TopOf(4)),
    title(28, "Legend of the Club", "", "Highest club level on character's world.", false, TopOf(2)),
    title(29, "Legend of the Fist", "", "Highest fist level on character's world.", false, TopOf(1)),
    title(30, "Legend of the Shield", "", "Highest shielding level on character's world.", false, TopOf(6)),
    title(31, "Legend of the Sword", "", "Highest sword level on character's world.", false, TopOf(3)),
    title(32, "Prince Charming", "Princess Charming", "Highest score of accumulated charm points on character's world.", false, TopOf(11)),
    title(33, "Reigning Drome Champion", "", "Finished most recent Tibiadrome rota ranked in the top 5.", false, ByHand),
    title(34, "Bipedantic", "", "Unlocked All Humanoid Bestiary entries.", false, Bestiary(Some(12))),
    title(35, "Blood Moon Hunter", "Blood Moon Huntress", "Unlocked All Lycanthrope Bestiary entries.", false, Bestiary(Some(13))),
    title(36, "Coldblooded", "", "Unlocked All Amphibic Bestiary entries.", false, Bestiary(Some(1))),
    title(37, "Death from Below", "", "Unlocked all Bird Bestiary entries.", false, Bestiary(Some(3))),
    title(38, "Demonator", "", "Unlocked all Demon Bestiary entries.", false, Bestiary(Some(5))),
    title(39, "Dragonslayer", "", "Unlocked all Dragon Bestiary entries.", false, Bestiary(Some(6))),
    title(40, "Elementalist", "", "Unlocked all Elemental Bestiary entries.", false, Bestiary(Some(7))),
    title(41, "Exterminator", "", "Unlocked all Vermin Bestiary entries.", false, Bestiary(Some(20))),
    title(42, "Fey Swatter", "", "Unlocked all Fey Bestiary entries.", false, Bestiary(Some(9))),
    title(43, "Ghosthunter", "Ghosthuntress", "Unlocked all Undead Bestiary entries.", false, Bestiary(Some(19))),
    title(44, "Handyman", "Handywoman", "Unlocked all Construct Bestiary entries.", false, Bestiary(Some(4))),
    title(45, "Huntsman", "Huntress", "Unlocked all Mammal Bestiary entries.", false, Bestiary(Some(15))),
    title(46, "Interdimensional Destroyer", "", "Unlocked all Extra Dimensional Bestiary entries.", false, Bestiary(Some(8))),
    title(47, "Manhunter", "Manhuntress", "Unlocked all Human Bestiary entries.", false, Bestiary(Some(11))),
    title(48, "Master of Illusion", "Mistress of Illusion", "Unlocked all Magical Bestiary entries.", false, Bestiary(Some(14))),
    title(49, "Ooze Blues", "", "Unlocked all Slime Bestiary entries.", false, Bestiary(Some(18))),
    title(50, "Sea Bane", "", "Unlocked all Aquatic Bestiary entries.", false, Bestiary(Some(2))),
    title(51, "Snake Charmer", "", "Unlocked all Reptile Bestiary entries.", false, Bestiary(Some(17))),
    title(52, "Tumbler", "", "Unlocked all Giant Bestiary entries.", false, Bestiary(Some(10))),
    title(53, "Weedkiller", "", "Unlocked all Plant Bestiary entries.", false, Bestiary(Some(16))),
    title(54, "Ink Eraser", "", "Unlocked all Inkborn Bestiary entries.", false, Bestiary(Some(21))),
    title(55, "Executioner", "", "Unlocked all Bestiary entries.", false, Bestiary(None)),
    title(56, "Boss Annihilator", "", "Unlocked all Nemesis bosses.", false, Bosses(Some(Nemesis), None)),
    title(57, "Boss Destroyer", "", "Unlocked 10 or more Archfoe bosses.", true, Bosses(Some(Archfoe), Some(10))),
    title(58, "Boss Devastator", "", "Unlocked 10 or more Nemesis bosses.", true, Bosses(Some(Nemesis), Some(10))),
    title(59, "Boss Eraser", "", "Unlocked all Archfoe bosses.", false, Bosses(Some(Archfoe), None)),
    title(60, "Boss Executioner", "", "Unlocked all bosses.", false, Bosses(None, None)),
    title(61, "Boss Hunter", "", "Unlocked 10 or more Bane bosses.", true, Bosses(Some(Bane), Some(10))),
    title(62, "Boss Obliterator", "", "Unlocked 40 or more Nemesis bosses.", true, Bosses(Some(Nemesis), Some(40))),
    title(63, "Boss Slayer", "", "Unlocked all Bane bosses.", false, Bosses(Some(Bane), None)),
    title(64, "Boss Smiter", "", "Unlocked 40 or more Archfoe bosses.", true, Bosses(Some(Archfoe), Some(40))),
    title(65, "Boss Veteran", "", "Unlocked 40 or more Bane bosses.", true, Bosses(Some(Bane), Some(40))),
    title(66, "Creature of Habit (Grade 1)", "", "Reward Streak of at least 7 days of consecutive logins.", true, LoginStreak(7)),
    title(67, "Creature of Habit (Grade 2)", "", "Reward Streak of at least 30 days of consecutive logins.", true, LoginStreak(30)),
    title(68, "Creature of Habit (Grade 3)", "", "Reward Streak of at least 90 days of consecutive logins.", true, LoginStreak(90)),
    title(69, "Creature of Habit (Grade 4)", "", "Reward Streak of at least 180 days of consecutive logins.", true, LoginStreak(180)),
    title(70, "Creature of Habit (Grade 5)", "", "Reward Streak of at least 365 days of consecutive logins.", true, LoginStreak(365)),
    title(71, "Aspiring Huntsman", "Aspiring Huntswoman", "Invested 160,000 tasks points.", true, TaskPoints(160_000)),
    title(72, "Competent Beastslayer", "", "Invested 320,000 tasks points.", true, TaskPoints(320_000)),
    title(73, "Feared Bountyhunter", "", "Invested 430,000 tasks points.", true, TaskPoints(430_000)),
    title(74, "Dedicated Entrepreneur", "", "Explored 50% of all the map areas.", false, MapPercent(50)),
    title(75, "Globetrotter", "", "Explored all map areas.", false, MapPercent(100)),
    title(76, "Guild Leader", "", "Leading a Guild.", false, GuildLeader),
    title(77, "Proconsul of Iksupan", "", "Only a true devotee to the cause of the ancient Iks and their lost legacy may step up to the rank of proconsul.", true, ByHand),
    title(78, "Admirer of the Crown", "", "Adjust your crown and handle it.", true, FullOutfit([1457, 1456])),
    title(79, "Big Spender", "", "Unlocked the full Golden Outfit.", true, FullOutfit([1211, 1210])),
    title(80, "Challenger of the Iks", "", "Challenged Ahau, guardian of Iksupan, in traditional Iks warrior attire.", true, Kills(2346, 1)),
    title(81, "Royal Bounacean Advisor", "", "Called to the court of Bounac by Kesar the Younger himself.", true, FullOutfit([1437, 1436])),
    title(82, "Aeternal", "", "Awarded exclusively to stalwart heroes keeping the faith under all circumstances.", true, ByHand),
    title(83, "Robinson Crusoe", "", "Some discoveries are reserved to only the most experienced adventurers. Until the next frontier opens on the horizon.", true, ByHand),
    title(84, "Chompmeister", "", "Awarded only to true connoisseurs undertaking even the most exotic culinary escapades.", true, ByHand),
    title(85, "Bringer of Rain", "", "Forging through battle after battle like a true gladiator.", true, ByHand),
    title(86, "Beastly", "", "Reached 2000 charm points. Quite beastly!", true, CharmPoints(2000)),
    title(87, "Midnight Hunter", "", "When the hunter becomes the hunted, perseverance decides the game.", true, Kills(698, 25)),
    title(88, "Ratinator", "", "Killing some snarky cave rats is helpful, killing over ten thousand of them is a statement.", true, Kills(56, 10_000)),
    title(89, "Doomsday Nemesis", "", "Awarded for great help in the battle against Gaz'haragoth.", true, Kills(1003, 1)),
    title(90, "Hero of Bounac", "", "You prevailed during the battle of Bounac and broke the siege that held Bounac's people in its firm grasp.", true, ByHand),
    title(91, "King of Demon", "Queen of Demon", "Defeat Morshabaal 5 times.", true, Kills(2118, 5)),
    title(92, "Planegazer", "", "Followed the trail of the Planestrider to the end.", true, ByHand),
    title(93, "Time Traveller", "", "Anywhere in time or space.", true, ByHand),
    title(94, "Truly Boss", "", "Reach 15,000 boss points.", true, BossPoints(15_000)),
    title(95, "Pensive Wanderer", "", "You have honoured the Merudri by visiting all of their shrines and completing the ancient Three-Fold Path.", true, ByHand),
];

pub fn title_by_id(id: u8) -> Option<&'static TitleDef> {
    TITLES.iter().find(|title| title.id == id)
}

/// Every one of a kind, when there is any.
fn all(mut done: impl Iterator<Item = bool>) -> bool {
    done.next().is_some_and(|first| first && done.all(|done| done))
}

impl TitleRule {
    fn fulfilled(self, player: &Player) -> bool {
        let kv_number = |scope: &str, key: &str| {
            let value = player_scope(player).scoped(scope).get(key);
            value.and_then(|value| value.as_f64()).unwrap_or(0.0)
        };
        match self {
            Gold(amount) => player.balance >= amount,
            Mounts(amount) => crate::lua::refs::owned_mounts(player) >= amount,
            Outfits(amount) => crate::lua::refs::owned_outfits(player) >= amount,
            Level(level) => player.level >= level,
            TopOf(category) => player.progress.top_of.contains(&category),
            Bestiary(class) => {
                let creatures = race_index().creatures.iter();
                let wanted = creatures.filter(|creature| {
                    class.map_or(true, |class| creature.bestiary_race == class)
                });
                all(wanted.map(|creature| player.completed_race(creature)))
            }
            Bosses(rarity, amount) => {
                let bosses = race_index().bosses.iter().filter_map(|boss| {
                    let of = boss.unlocks.boss.filter(|of| rarity.map_or(true, |rarity| rarity == *of))?;
                    Some(boss_level(of, player.bestiary_kills(boss.race_id)) > 0)
                });
                match amount {
                    Some(amount) => bosses.filter(|unlocked| *unlocked).count() >= amount,
                    None => all(bosses),
                }
            }
            LoginStreak(days) => kv_number("daily-reward", "streak") >= f64::from(days),
            TaskPoints(points) => {
                player.task_points >= u64::from(points)
            }
            MapPercent(percent) => kv_number("discovery", "map-percent") >= f64::from(percent),
            GuildLeader => player.guild_rank == Some(crate::game::guild_system::RANK_LEADER),
            FullOutfit(looks) => looks
                .iter()
                .any(|look| crate::lua::refs::can_player_wear_outfit(player, *look, 3)),
            Kills(race_id, amount) => player.bestiary_kills(race_id) >= amount,
            CharmPoints(points) => player.bestiary.charm_points >= points,
            BossPoints(points) => player.boss_points >= points,
            ByHand => false,
        }
    }
}

fn player_scope(player: &Player) -> KvScope {
    kv_store::scoped("player").scoped(&player.id.to_string())
}

fn title_scope(player: &Player) -> KvScope {
    player_scope(player).scoped("titles")
}

/// Titles and badges as the older versions kept them, in storages.
const OLD_TITLES: i32 = 111_000;
const OLD_CURRENT: i32 = 111_999;

impl Player {
    pub fn has_title(&self, id: u8) -> bool {
        self.progress.titles.contains(&id)
    }

    /// False when there is no such title or the player has it already.
    pub fn add_title(&mut self, id: u8) -> bool {
        let Some(title) = title_by_id(id).filter(|_| !self.has_title(id)) else {
            return false;
        };
        let now = KvValue::Int(kv_store::now_seconds() as i64);
        title_scope(self).scoped("unlocked").set(title.name, now);
        self.progress.titles.push(id);
        true
    }

    /// Chooses the title shown; one the player does not have shows none.
    pub fn set_current_title(&mut self, id: u8) {
        let id = if self.has_title(id) { id } else { 0 };
        title_scope(self).set("current-title", KvValue::Int(i64::from(id)));
        self.progress.current_title = id;
    }

    /// Empty without a title.
    pub fn current_title_name(&self) -> &'static str {
        title_by_id(self.progress.current_title).map_or("", |title| title.name_for(self.sex))
    }

    /// Reads the titles saved, moving the ones of older versions.
    pub fn load_titles(&mut self) {
        let scope = title_scope(self);
        self.progress.titles = scope
            .scoped("unlocked")
            .keys()
            .iter()
            .filter_map(|name| TITLES.iter().find(|title| title.name == name.as_str()))
            .map(|title| title.id)
            .collect();
        let current = scope.get("current-title").and_then(|value| value.as_f64());
        self.progress.current_title = current.unwrap_or(0.0) as u8;

        // Title 54 did not exist, so the ones after it had one less.
        let moved = |old: i32| u8::try_from(if old < 54 { old } else { old + 1 }).unwrap_or(0);
        for old in 1..=93 {
            if self.storage.remove(&(OLD_TITLES + old)).is_some_and(|value| value > 0) {
                self.add_title(moved(old));
            }
        }
        if let Some(old) = self.storage.remove(&OLD_CURRENT).filter(|old| *old > 0) {
            self.set_current_title(moved(old));
        }
    }

    /// Unlocks what the player reached and takes back what does not last.
    /// C++ `PlayerTitle::checkAndUpdateNewTitles`.
    pub fn check_new_titles(&mut self) {
        for title in TITLES {
            if title.rule.fulfilled(self) {
                self.add_title(title.id);
            } else if !title.permanent && self.has_title(title.id) {
                title_scope(self).scoped("unlocked").remove(title.name);
                self.progress.titles.retain(|id| *id != title.id);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn player(guid: u32) -> Player {
        kv_store::init();
        let mut player = Player::new(guid, 1);
        player.id = guid;
        player
    }

    #[test]
    fn titles_come_and_go_with_what_unlocks_them() {
        let mut player = player(990_001);
        player.level = 250;
        player.balance = 1_000_000;
        player.progress.top_of = vec![11];
        player.sex = PlayerSex::Female;
        player.add_bestiary_kills(2118, 5);
        player.check_new_titles();
        assert_eq!(player.progress.titles, [1, 14, 15, 16, 32, 91]);
        player.set_current_title(91);
        assert_eq!(player.current_title_name(), "Queen of Demon");

        let mut again = self::player(990_001);
        again.load_titles();
        again.progress.titles.sort_unstable();
        assert_eq!(again.progress.titles, [1, 14, 15, 16, 32, 91]);
        assert_eq!(again.progress.current_title, 91);

        again.level = 150;
        again.check_new_titles();
        // The ones of the highscore, bank and level go; the kill stays.
        assert_eq!(again.progress.titles, [14, 15, 91]);
        again.set_current_title(1);
        assert_eq!(again.current_title_name(), "");
    }

    #[test]
    fn old_storages_move_with_their_new_id() {
        let mut player = player(990_002);
        for (key, value) in [(111_014, 1), (111_090, 1), (OLD_CURRENT, 90)] {
            player.storage.insert(key, value);
        }
        player.load_titles();
        assert_eq!(player.progress.titles, [14, 91]);
        assert_eq!(player.current_title_name(), "King of Demon");
        assert!(player.storage.is_empty());
    }
}
