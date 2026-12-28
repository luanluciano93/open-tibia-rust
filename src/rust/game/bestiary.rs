//! Bestiary, monster tracker and charm runes: what the client asks for and what
//! a kill does. C++ `IOBestiary` and the bestiary part of `ProtocolGame`.

use crate::creatures::monster::monster::MonsterType;
use crate::creatures::player::bestiary::{charm_def, kill_status, race_index, CharmDef, CHARM_COUNT};
use crate::creatures::player::player::Player;
use crate::creatures::player::systems::task_board::TALISMAN_BESTIARY;
use crate::enums::combat::CombatType;
use crate::game::echo_warden;
use crate::game::game::GameWorld;
use crate::game::kv_store;
use crate::network::output::OutputMessage;
use crate::server::protocol::protocolgame::send;
use crate::utils::definitions::CreatureId;
use rand::Rng;

const MESSAGE_STATUS: u8 = 30;
/// First and last `BestiaryType_t`.
const RACE_CLASSES: std::ops::RangeInclusive<u8> = 1..=21;
const CONCOCTION_BESTIARY_BETTERMENT: u16 = 36_728;

/// 0 (common) to 4 (very rare). C++ `IOBestiary::calculateDifficult`, which
/// divides whole numbers.
fn loot_difficulty(chance: u32) -> u8 {
    match chance / 1000 {
        0 => 4,
        1..=4 => 2,
        5..=24 => 1,
        _ => 0,
    }
}

/// Damage a monster takes of each kind, in percent, in the order of the client.
fn shown_elements(monster: &MonsterType) -> Vec<(u8, u16)> {
    [
        CombatType::PhysicalDamage,
        CombatType::FireDamage,
        CombatType::EarthDamage,
        CombatType::EnergyDamage,
        CombatType::IceDamage,
        CombatType::HolyDamage,
        CombatType::DeathDamage,
        CombatType::Healing,
    ]
    .iter()
    .zip(0u8..)
    .map(|(kind, id)| {
        let absorbed = monster.elements.get(kind).copied().unwrap_or(0);
        (id, (100 - absorbed as i32) as i16 as u16)
    })
    .collect()
}

/// Gold for taking one charm from its creature.
fn removal_cost(player: &Player) -> u64 {
    expansion_discount(player, u64::from(player.level) * 100)
}

/// Gold for giving every charm back.
fn reset_cost(player: &Player) -> u64 {
    let level = u64::from(player.level);
    expansion_discount(player, 100_000 + if level > 100 { level * 11_000 } else { 0 })
}

fn expansion_discount(player: &Player, cost: u64) -> u64 {
    if player.bestiary.charm_expansion {
        cost * 75 / 100
    } else {
        cost
    }
}

fn charm_slots(player: &Player) -> usize {
    match (player.is_premium(), player.bestiary.charm_expansion) {
        (true, true) => usize::from(CHARM_COUNT),
        (true, false) => 6,
        (false, _) => 2,
    }
}

/// Races a charm can go to: the second stage of the entry done, unless they
/// hold a charm of each kind already.
fn charm_races(player: &Player) -> Vec<send::CharmRace> {
    let mut races = Vec::new();
    for monster in &race_index().creatures {
        let kills = player.bestiary_kills(monster.race_id);
        if kills < u32::from(monster.unlocks.second) {
            continue;
        }
        let assigned = match player.bestiary.charms_for_race(monster.race_id) {
            (Some(_), Some(_)) => continue,
            (_, Some(_)) => Some(send::AssignedCharm::Minor),
            (Some(_), _) => Some(send::AssignedCharm::Major),
            _ => None,
        };
        races.push(send::CharmRace {
            race_id: monster.race_id,
            only_minor: !player.completed_race(monster),
            assigned,
        });
    }
    races
}

fn write_charm_balances(msg: &mut OutputMessage, player: &Player) {
    let charms = &player.bestiary;
    send::send_charm_resources_balance(
        msg,
        charms.charm_points,
        charms.minor_echoes,
        charms.max_charm_points,
        charms.max_minor_echoes,
    );
}

fn write_charms(msg: &mut OutputMessage, player: &Player) {
    let bestiary = &player.bestiary;
    let removal = removal_cost(player).min(u64::from(u32::MAX)) as u32;
    let charms: Vec<_> = (0..CHARM_COUNT)
        .map(|id| {
            if !bestiary.is_charm_unlocked(id) {
                return (id, 0, false, 0, 0);
            }
            let race_id = bestiary.active_charms.get(&id).copied().unwrap_or(0);
            (id, bestiary.get_charm_tier(id), race_id != 0, race_id, removal)
        })
        .collect();
    let slots = if player.is_premium() && bestiary.charm_expansion {
        0xFF
    } else {
        charm_slots(player).saturating_sub(bestiary.active_charms.len()) as u8
    };
    send::send_bestiary_charms(msg, reset_cost(player), &charms, slots, &charm_races(player));
    write_charm_balances(msg, player);
}

/// Why a charm rune request was refused; nothing was charged.
#[derive(Debug, PartialEq, Eq)]
enum CharmRefusal {
    Say(String),
    Ignore,
}

fn refuse(text: &str) -> Result<(), CharmRefusal> {
    Err(CharmRefusal::Say(text.to_string()))
}

/// Buys the next tier. Major charms cost charm points and give minor echoes,
/// which pay for the minor ones.
fn upgrade_charm(player: &mut Player, charm: &CharmDef) -> Result<(), CharmRefusal> {
    let bestiary = &mut player.bestiary;
    let tier = bestiary.get_charm_tier(charm.id);
    let Some(&cost) = charm.points_per_tier.get(usize::from(tier)) else {
        return refuse("Charm at max level.");
    };
    if charm.major {
        if bestiary.charm_points < u32::from(cost) {
            return refuse("You don't have enough charm points to unlock this rune.");
        }
        let step = i64::from(tier);
        bestiary.change_charm_points(-i64::from(cost));
        bestiary.change_minor_echoes(25 * step * step + 25 * step + 50);
    } else {
        if bestiary.minor_echoes < u32::from(cost) {
            return refuse("You don't have enough minor charm echoes to unlock this rune.");
        }
        bestiary.change_minor_echoes(-i64::from(cost));
    }
    bestiary.set_charm_tier(charm.id, tier + 1);
    Ok(())
}

/// Puts a charm on a creature. `Ok` is what to tell a player who could have
/// more slots.
fn assign_charm(
    player: &mut Player,
    charm: &CharmDef,
    race_id: u16,
) -> Result<Option<&'static str>, CharmRefusal> {
    if player.bestiary.active_charms.len() >= charm_slots(player) {
        refuse("You don't have any charm slots available.")?;
    }
    // C++ trusts the client on these two; its window offers neither.
    let monster = race_index().creature(race_id).ok_or(CharmRefusal::Ignore)?;
    if !player.bestiary.is_charm_unlocked(charm.id) {
        return Err(CharmRefusal::Ignore);
    }
    if charm.major && !player.completed_race(monster) {
        return Err(CharmRefusal::Ignore);
    }
    let taken = match player.bestiary.charms_for_race(race_id) {
        (Some(_), _) if charm.major => Some("Major"),
        (_, Some(_)) if !charm.major => Some("Minor"),
        _ => None,
    };
    if let Some(kind) = taken {
        refuse(&format!("You already have this monster set on another {kind} Charm!"))?;
    }
    player.bestiary.active_charms.insert(charm.id, race_id);
    Ok(if !player.is_premium() {
        Some("Creature has been set! You are a Free player, so you benefit from up to 2 runes! Premium players benefit from 6 and Charm Expansion allow you to set creatures to all runes at once!.")
    } else if !player.bestiary.charm_expansion {
        Some("Creature has been set! You are a Premium player, so you benefit from up to 6 runes! Charm Expansion allow you to set creatures to all runes at once!")
    } else {
        None
    })
}

impl GameWorld {
    fn send_fyi_box(&self, player_id: CreatureId, text: &str) {
        let mut msg = OutputMessage::new();
        send::send_fyi_box(&mut msg, text);
        self.send_raw(player_id, &msg);
    }

    /// 0xE1: how many creatures of each class there are and the player knows.
    pub(crate) fn handle_bestiary_send_races(&self, player_id: CreatureId) {
        let Some(player) = self.players.get(&player_id) else {
            return;
        };
        let classes: Vec<(&str, u16, u16)> = RACE_CLASSES
            .map(|class| {
                let mut entry = ("", 0, 0);
                let creatures = race_index().creatures.iter();
                for monster in creatures.filter(|monster| monster.bestiary_race == class) {
                    entry.0 = monster.bestiary_class.as_str();
                    entry.1 += 1;
                    entry.2 += u16::from(player.bestiary_kills(monster.race_id) > 0);
                }
                entry
            })
            .collect();
        let mut msg = OutputMessage::new();
        send::send_bestiary_races(&mut msg, &classes);
        write_charms(&mut msg, player);
        self.send_raw(player_id, &msg);
    }

    /// 0xE2: the creatures of a class, or the ones of a search by race id.
    pub(crate) fn handle_bestiary_send_creatures(&self, player_id: CreatureId, data: &[u8]) {
        let Some(player) = self.players.get(&player_id) else {
            return;
        };
        let Some((&search, rest)) = data.split_first() else {
            return;
        };
        let Some((size, rest)) = rest.split_first_chunk::<2>() else {
            return;
        };
        let size = usize::from(u16::from_le_bytes(*size));
        let races = race_index();
        let mut class = String::new();
        let monsters: Vec<&MonsterType> = if search == 1 {
            let Some(ids) = rest.get(..size * 2).filter(|_| size <= races.creatures.len()) else {
                return;
            };
            let mut ids: Vec<u16> =
                ids.chunks_exact(2).map(|id| u16::from_le_bytes([id[0], id[1]])).collect();
            ids.sort_unstable();
            ids.dedup();
            ids.into_iter()
                .filter(|&race_id| player.bestiary_kills(race_id) > 0)
                .filter_map(|race_id| races.creature(race_id))
                .collect()
        } else {
            let Some(name) = rest.get(..size) else {
                return;
            };
            class = String::from_utf8_lossy(name).into_owned();
            let all = races.creatures.iter().copied();
            all.filter(|monster| monster.bestiary_class == class).collect()
        };
        if search != 1 && monsters.is_empty() {
            return;
        }

        let mastery = &player.progress.animus;
        let entries: Vec<_> = monsters
            .into_iter()
            .map(|monster| {
                let kills = player.bestiary_kills(monster.race_id);
                send::BestiaryOverviewEntry {
                    race_id: monster.race_id,
                    leader_killed: echo_warden::has_killed_warden(player, &monster.name),
                    progress: if kills > 0 { kill_status(monster, kills) } else { 0 },
                    occurrence: monster.bestiary_occurrence,
                    animus_bonus: mastery.shown_bonus(&monster.name),
                }
            })
            .collect();
        let mut msg = OutputMessage::new();
        send::send_bestiary_overview(&mut msg, &class, &entries, mastery.points());
        self.send_raw(player_id, &msg);
    }

    /// 0xE3: one entry, with as much as its kills unlocked.
    pub(crate) fn handle_bestiary_send_monster_data(&self, player_id: CreatureId, race_id: u16) {
        let Some(player) = self.players.get(&player_id) else {
            return;
        };
        let Some(monster) = race_index().creature(race_id) else {
            return;
        };
        let kills = player.bestiary_kills(race_id);
        let level = kill_status(monster, kills);

        // A hidden drop goes out as id 0 and, unlike the others, without name.
        let show_all = crate::config::get_boolean("showLootsInBestiary");
        let loot: Vec<_> = monster
            .loot
            .iter()
            .filter(|drop| drop.item_id != 0)
            .map(|drop| {
                let difficulty = loot_difficulty(drop.chance);
                let shown = show_all
                    || match level {
                        2 => difficulty < 2,
                        3 => difficulty < 3,
                        level => level >= 4,
                    };
                send::BestiaryLootEntryData {
                    item_id: if shown { drop.item_id } else { 0 },
                    difficulty,
                    special_event: false,
                    name: shown.then(|| crate::game::item_system::item_name(drop.item_id)),
                    has_stack: drop.count_max > 0,
                }
            })
            .collect();
        let core = send::BestiaryMonsterCoreStats {
            charm_points: monster.bestiary_charm_points,
            attack_mode: match (monster.is_hostile, monster.target_distance) {
                (false, _) => 2,
                (true, 0) => 0,
                (true, _) => 1,
            },
            health_max: monster.health_max.max(0) as u32,
            experience: monster.experience.min(u64::from(u32::MAX)) as u32,
            speed: monster.speed,
            armor: monster.armor as u16,
            mitigation: f64::from(monster.mitigation),
        };
        let details = send::BestiaryMonsterAdvancedStats {
            elements: shown_elements(monster),
            locations: vec![monster.bestiary_locations.clone()],
        };
        let mastery = &player.progress.animus;
        let bonus = mastery.shown_bonus(&monster.name);
        let mastered = mastery.has(&monster.name);
        let mut msg = OutputMessage::new();
        send::send_bestiary_monster_data(
            &mut msg,
            race_id,
            &monster.bestiary_class,
            level,
            bonus,
            if mastered { mastery.points() } else { 0 },
            kills,
            (monster.unlocks.first, monster.unlocks.second, monster.unlocks.to_kill),
            echo_warden::earned_charm_points(player, &monster.name, monster.bestiary_stars),
            monster.bestiary_stars,
            monster.bestiary_occurrence,
            &loot,
            Some(&core),
            Some(&details),
        );
        self.send_raw(player_id, &msg);
    }

    /// 0xE4. C++ `IOBestiary::sendBuyCharmRune`.
    pub(crate) fn handle_buy_charm_rune(
        &mut self,
        player_id: CreatureId,
        action: u8,
        charm_id: u8,
        race_id: u16,
    ) {
        let charm = charm_def(charm_id);
        let Some(player) = self.players.get_mut(&player_id) else {
            return;
        };
        let mut paid = false;
        let result = match (action, charm) {
            (0, Some(charm)) => upgrade_charm(player, charm).map(|()| None),
            (1, Some(charm)) => assign_charm(player, charm, race_id),
            (2, Some(charm)) => {
                paid = player.pay_with_bank(removal_cost(player));
                if paid {
                    player.bestiary.active_charms.remove(&charm.id);
                    Ok(None)
                } else {
                    refuse("You don't have enough gold.").map(|()| None)
                }
            }
            (3, _) => {
                paid = player.pay_with_bank(reset_cost(player));
                if paid {
                    let promoted = kv_store::get(&format!("player.{}.promoted", player.id));
                    player.bestiary.reset_charms(promoted.is_some());
                    Ok(None)
                } else {
                    refuse("You don't have enough gold.").map(|()| None)
                }
            }
            (_, None) => return,
            _ => Ok(None),
        };
        match result {
            Err(CharmRefusal::Ignore) => return,
            Err(CharmRefusal::Say(text)) => return self.send_fyi_box(player_id, &text),
            Ok(Some(text)) => self.send_fyi_box(player_id, text),
            Ok(None) => {}
        }
        if paid {
            self.send_resource_balances(player_id);
        }
        self.send_bestiary_charms(player_id);
    }

    pub(crate) fn send_bestiary_charms(&self, player_id: CreatureId) {
        if let Some(player) = self.players.get(&player_id) {
            let mut msg = OutputMessage::new();
            write_charms(&mut msg, player);
            self.send_raw(player_id, &msg);
        }
    }

    fn send_charm_balances(&self, player_id: CreatureId) {
        if let Some(player) = self.players.get(&player_id) {
            let mut msg = OutputMessage::new();
            write_charm_balances(&mut msg, player);
            self.send_raw(player_id, &msg);
        }
    }

    /// What is given also counts for the total; a negative amount only takes.
    pub fn add_charm_points(&mut self, player_id: CreatureId, amount: i64) {
        if let Some(player) = self.players.get_mut(&player_id) {
            player.bestiary.change_charm_points(amount);
            self.send_charm_balances(player_id);
        }
    }

    pub fn add_minor_charm_echoes(&mut self, player_id: CreatureId, amount: i64) {
        if let Some(player) = self.players.get_mut(&player_id) {
            player.bestiary.change_minor_echoes(amount);
            self.send_charm_balances(player_id);
        }
    }

    /// 0x2A: follow a creature on the tracker, or stop.
    pub(crate) fn handle_monster_tracker(&mut self, player_id: CreatureId, race_id: u16, on: bool) {
        let races = race_index();
        let is_boss = races.boss(race_id).is_some();
        let Some(player) = self.players.get_mut(&player_id) else {
            return;
        };
        if is_boss && player.bestiary_kills(race_id) == 0
            || !is_boss && races.creature(race_id).is_none()
        {
            return;
        }
        let tracker = if is_boss {
            &mut player.bestiary.boss_tracker
        } else {
            &mut player.bestiary.tracker
        };
        match (on, tracker.iter().position(|&tracked| tracked == race_id)) {
            // The packet counts them in one byte.
            (true, None) if tracker.len() < usize::from(u8::MAX) => tracker.push(race_id),
            (false, Some(index)) => {
                tracker.remove(index);
            }
            _ => return,
        }
        if is_boss {
            self.send_bosstiary(player_id);
        } else {
            let mut msg = OutputMessage::new();
            send::send_bestiary_entry_changed(&mut msg, race_id);
            self.send_raw(player_id, &msg);
        }
        self.send_monster_tracker(player_id, is_boss);
    }

    /// 0xB9. C++ `ProtocolGame::refreshCyclopediaMonsterTracker`.
    pub(crate) fn send_monster_tracker(&self, player_id: CreatureId, is_boss: bool) {
        use crate::creatures::player::bestiary::boss_levels;
        let Some(player) = self.players.get(&player_id) else {
            return;
        };
        let (races, bestiary) = (race_index(), &player.bestiary);
        let tracker = if is_boss { &bestiary.boss_tracker } else { &bestiary.tracker };
        let shown: Vec<_> = tracker
            .iter()
            .filter_map(|&race_id| {
                let kills = player.bestiary_kills(race_id);
                let stages = if is_boss {
                    boss_levels(races.boss(race_id)?.unlocks.boss?).map(|(kills, _)| kills as u16)
                } else {
                    let unlocks = &races.creature(race_id)?.unlocks;
                    [unlocks.first, unlocks.second, unlocks.to_kill]
                };
                let complete = kills >= u32::from(stages[2]);
                Some((race_id, kills, stages[0], stages[1], stages[2], complete))
            })
            .collect();
        let mut msg = OutputMessage::new();
        send::send_refresh_monster_tracker(&mut msg, is_boss, &shown);
        self.send_raw(player_id, &msg);
    }

    /// Counts kills of a creature and tells what they unlocked.
    /// C++ `IOBestiary::addBestiaryKill`.
    pub fn add_bestiary_kill(&mut self, player_id: CreatureId, monster: &MonsterType, amount: u32) {
        let race_id = monster.race_id;
        let Some(player) = self.players.get_mut(&player_id) else {
            return;
        };
        if race_id == 0 || amount == 0 {
            return;
        }
        let before = player.bestiary_kills(race_id);
        let kills = player.add_bestiary_kills(race_id, amount);
        let tracked = player.bestiary.tracker.contains(&race_id);

        let mut news = Vec::new();
        if before == 0 {
            news.push((format!("You discovered the creature '{}'.", monster.name), 1));
        }
        let unlocked = kill_status(monster, before) != kill_status(monster, kills);
        if unlocked {
            news.push((format!("You unlocked details for the creature '{}'", monster.name), 0));
        }
        for (text, progress) in news {
            self.send_text_message(player_id, MESSAGE_STATUS, &text);
            let mut msg = OutputMessage::new();
            send::send_bestiary_entry_changed(&mut msg, race_id);
            send::send_screenshot_banner_progress_race(&mut msg, race_id, progress, false);
            self.send_raw(player_id, &msg);
        }
        if unlocked && kills >= u32::from(monster.unlocks.to_kill) {
            self.add_charm_points(player_id, i64::from(monster.bestiary_charm_points));
        }
        if tracked {
            self.send_monster_tracker(player_id, false);
        }
    }

    /// A kill in the hunt, with what multiplies it. C++ `Player::addBestiaryKill`.
    pub(crate) fn count_bestiary_kill(&mut self, player_id: CreatureId, monster: &MonsterType) {
        let Some(player) = self.players.get(&player_id) else {
            return;
        };
        let mut kills = crate::config::get_unsigned("bestiaryKillMultiplier").min(1_000_000) as u32;
        if event_flag("double-bestiary") {
            kills *= 2;
        }
        if player.progress.concoction_active(CONCOCTION_BESTIARY_BETTERMENT) {
            kills *= 2;
        }
        // In hundredths of percent.
        let chance = player.bounty_talisman_bonus(monster.race_id, TALISMAN_BESTIARY);
        if chance > 0 && rand::thread_rng().gen_range(1..=10_000) <= chance {
            kills *= 2;
        }
        self.add_bestiary_kill(player_id, monster, kills);
    }
}

/// Events the scheduler turns on in the KV store.
pub(super) fn event_flag(name: &str) -> bool {
    let value = kv_store::scoped("eventscheduler").get(name);
    value.is_some_and(|value| value == kv_store::KvValue::Bool(true))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn player(premium: bool) -> Player {
        let mut player = Player::new(1, 1);
        player.level = 200;
        if premium {
            player.premium_ends = i64::MAX;
        }
        player
    }

    #[test]
    fn loot_difficulty_truncates_as_cpp() {
        for (chance, difficulty) in [(0, 4), (999, 4), (1000, 2), (4999, 2), (5000, 1), (25_000, 0)] {
            assert_eq!(loot_difficulty(chance), difficulty, "{chance}");
        }
    }

    #[test]
    fn major_charms_cost_points_and_give_echoes() {
        let mut player = player(false);
        let wound = charm_def(0).expect("wound");
        assert_eq!(
            upgrade_charm(&mut player, wound),
            refuse("You don't have enough charm points to unlock this rune.")
        );
        player.bestiary.change_charm_points(1800);
        for (points, echoes) in [(1560, 50), (1200, 150), (0, 350)] {
            assert_eq!(upgrade_charm(&mut player, wound), Ok(()));
            assert_eq!((player.bestiary.charm_points, player.bestiary.minor_echoes), (points, echoes));
        }
        assert_eq!(upgrade_charm(&mut player, wound), refuse("Charm at max level."));
        assert_eq!(player.bestiary.max_charm_points, 1800);
    }

    #[test]
    fn minor_charms_cost_echoes() {
        let mut player = player(false);
        let gut = charm_def(14).expect("gut");
        player.bestiary.change_charm_points(5000);
        assert!(upgrade_charm(&mut player, gut).is_err());
        player.bestiary.change_minor_echoes(i64::from(gut.points_per_tier[0]));
        assert_eq!(upgrade_charm(&mut player, gut), Ok(()));
        assert_eq!((player.bestiary.minor_echoes, player.bestiary.charm_points), (0, 5000));
    }

    #[test]
    fn the_expansion_is_a_quarter_cheaper() {
        let mut player = player(false);
        assert_eq!((removal_cost(&player), reset_cost(&player)), (20_000, 2_300_000));
        player.bestiary.charm_expansion = true;
        assert_eq!((removal_cost(&player), reset_cost(&player)), (15_000, 1_725_000));
        player.level = 100;
        assert_eq!(reset_cost(&player), 75_000);
        assert_eq!(charm_slots(&player), 2);
    }
}
