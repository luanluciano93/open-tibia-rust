//! Bosstiary: kills of bosses, the two slots, the boosted boss of the day and
//! the cooldown list. C++ `IOBosstiary` and its part of `ProtocolGame`.

use crate::creatures::monster::monster::{BossRarity, MonsterType};
use crate::creatures::player::bestiary::{
    boss_level, boss_levels, boss_loot_bonus, boss_points_for, boss_remove_price, race_index,
};
use crate::creatures::player::player::{ActionDelay, Player};
use crate::game::bestiary::event_flag;
use crate::game::game::GameWorld;
use crate::game::kv_store;
use crate::items::item::Item;
use crate::network::output::OutputMessage;
use crate::server::protocol::protocolgame::send::{self, BosstiarySlotDetail};
use crate::utils::definitions::CreatureId;
use rand::Rng;
use sqlx::MySqlPool;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU16, Ordering};

const MESSAGE_GAME_HIGHLIGHT: u8 = 20;
const STORAGE_PODIUM: i32 = 30_020;
const ITEM_PODIUM_OF_VIGOUR: u16 = 38_707;
const SLOT_TWO_POINTS: u32 = 1500;
const MASTERY_BONUS: u16 = 25;

static BOOSTED_BOSS: AtomicU16 = AtomicU16::new(0);
static BOOSTED_CREATURE: AtomicU16 = AtomicU16::new(0);

/// Race of the boss of the day, 0 without one.
pub fn boosted_boss_id() -> u16 {
    BOOSTED_BOSS.load(Ordering::Relaxed)
}

/// Look type, head, body, legs, feet, addons, item looked like, health and speed.
type SpawnData = (u16, u8, u8, u8, u8, u8, u16, i32, u16);

/// Loads the boss of the day, or draws another archfoe when the day changed.
/// The row keeps the day of the month, as in C++.
pub async fn load_boosted_boss(
    pool: &MySqlPool,
    looks: &HashMap<String, SpawnData>,
) -> Result<(), sqlx::Error> {
    let day: i64 = sqlx::query_scalar("SELECT CAST(DAY(CURDATE()) AS SIGNED)")
        .fetch_one(pool)
        .await?;
    let row: Option<(String, String)> =
        sqlx::query_as("SELECT `date`, `raceid` FROM `boosted_boss` LIMIT 1")
            .fetch_optional(pool)
            .await?;
    let (date, old_race) = row.unwrap_or_default();
    let old_race: u16 = old_race.parse().unwrap_or(0);
    if date == day.to_string() && race_index().boss(old_race).is_some() {
        BOOSTED_BOSS.store(old_race, Ordering::Relaxed);
        return Ok(());
    }
    let archfoes: Vec<_> = race_index()
        .bosses
        .iter()
        .filter(|boss| boss.unlocks.boss == Some(BossRarity::Archfoe) && boss.race_id != old_race)
        .collect();
    if archfoes.is_empty() {
        tracing::warn!("Failed to boost a boss. There is no boss registered with the Archfoe Rarity.");
        return Ok(());
    }
    let boss = archfoes[rand::thread_rng().gen_range(0..archfoes.len())];
    let look = looks.get(&boss.name.to_lowercase()).copied().unwrap_or_default();
    sqlx::query(
        "UPDATE `boosted_boss` SET `date` = ?, `boostname` = ?, `raceid` = ?, `looktype` = ?, \
         `lookhead` = ?, `lookbody` = ?, `looklegs` = ?, `lookfeet` = ?, `lookaddons` = ?, \
         `looktypeEx` = ?, `lookmount` = 0",
    )
    .bind(day.to_string())
    .bind(&boss.name)
    .bind(boss.race_id.to_string())
    .bind(look.0)
    .bind(look.1)
    .bind(look.2)
    .bind(look.3)
    .bind(look.4)
    .bind(look.5)
    .bind(look.6)
    .execute(pool)
    .await?;
    // The boss of the day already has its own slot.
    for column in ["bossIdSlotOne", "bossIdSlotTwo"] {
        sqlx::query(&format!("UPDATE `player_bosstiary` SET `{column}` = 0 WHERE `{column}` = ?"))
            .bind(i32::from(boss.race_id))
            .execute(pool)
            .await?;
    }
    BOOSTED_BOSS.store(boss.race_id, Ordering::Relaxed);
    tracing::info!("Boosted boss: {}", boss.name);
    Ok(())
}

/// Name of the creature of the day, empty without one.
pub fn boosted_creature() -> String {
    race_index().creature(BOOSTED_CREATURE.load(Ordering::Relaxed)).map_or_else(String::new, |kind| kind.name.clone())
}

/// Loads the creature of the day, or draws another when the day changed
/// (C++ `Game::loadBoostedCreature`).
pub async fn load_boosted_creature(pool: &MySqlPool) -> Result<(), sqlx::Error> {
    let day: i64 = sqlx::query_scalar("SELECT CAST(DAY(CURDATE()) AS SIGNED)").fetch_one(pool).await?;
    let select = "SELECT `date`, `raceid` FROM `boosted_creature` LIMIT 1";
    let row: Option<(String, String)> = sqlx::query_as(select).fetch_optional(pool).await?;
    if row.is_none() {
        let insert = "INSERT INTO `boosted_creature` (`boostname`, `date`, `raceid`) VALUES ('default', 0, 0)";
        sqlx::query(insert).execute(pool).await?;
    }
    let (date, old_race) = row.unwrap_or_default();
    let old_race: u16 = old_race.parse().unwrap_or(0);
    if date == day.to_string() && race_index().creature(old_race).is_some() {
        BOOSTED_CREATURE.store(old_race, Ordering::Relaxed);
        return Ok(());
    }
    let candidates: Vec<_> = race_index()
        .creatures
        .iter()
        .filter(|kind| kind.race_id != old_race && !kind.is_boss && kind.experience > 0 && kind.is_forge_creature)
        .collect();
    if candidates.is_empty() {
        tracing::warn!("It was not possible to generate a new boosted creature.");
        return Ok(());
    }
    let last = candidates.len() as i32 - 1;
    let kind = candidates[crate::combat::random::normal_random(0, last) as usize];
    let look = &kind.outfit;
    sqlx::query(
        "UPDATE `boosted_creature` SET `date` = ?, `boostname` = ?, `raceid` = ?, `looktype` = ?, \
         `lookhead` = ?, `lookbody` = ?, `looklegs` = ?, `lookfeet` = ?, `lookaddons` = ?, `lookmount` = ?",
    )
    .bind(day.to_string())
    .bind(&kind.name)
    .bind(kind.race_id.to_string())
    .bind(look.look_type)
    .bind(look.look_head)
    .bind(look.look_body)
    .bind(look.look_legs)
    .bind(look.look_feet)
    .bind(look.look_addons)
    .bind(look.look_mount)
    .execute(pool)
    .await?;
    BOOSTED_CREATURE.store(kind.race_id, Ordering::Relaxed);
    tracing::info!("Boosted creature: {}", kind.name);
    Ok(())
}

/// Level 0 to 3 of a boss for the player.
pub fn player_boss_level(player: &Player, race_id: u16) -> u8 {
    race_index()
        .boss(race_id)
        .and_then(|boss| boss.unlocks.boss)
        .map_or(0, |rarity| boss_level(rarity, player.bestiary_kills(race_id)))
}

/// What the slots window shows.
#[derive(Debug, Default, PartialEq)]
struct SlotsWindow {
    points: u32,
    bonus: u16,
    slot_one: Option<(u32, Option<BosstiarySlotDetail>)>,
    slot_two: Option<(u32, Option<BosstiarySlotDetail>)>,
    /// None when the config turns the slot of the day off.
    today: Option<(u32, Option<BosstiarySlotDetail>)>,
    available: Vec<(u32, u8)>,
}

fn slots_window(player: &Player, boosted: u16) -> SlotsWindow {
    let points = player.boss_points.min(u64::from(u32::MAX)) as u32;
    let bonus = boss_loot_bonus(points);
    let price = boss_remove_price(player.bestiary.boss_remove_times);
    let chosen = |boss_id: u32| {
        let boss = race_index().boss(u16::try_from(boss_id).ok()?)?;
        let rarity = boss.unlocks.boss?;
        let kills = player.bestiary_kills(boss.race_id);
        let mastery = if boss_level(rarity, kills) == 3 { MASTERY_BONUS } else { 0 };
        let inactive = u8::from(boss.race_id == boosted);
        Some((rarity as u8, kills, bonus + mastery, 0, inactive, price))
    };
    // A boss that left the datapack counts as an empty slot.
    let slot = |index: usize| {
        let boss_id = player.bestiary.boss_slots[index];
        let detail = chosen(boss_id);
        (if detail.is_some() { boss_id } else { 0 }, detail)
    };

    let unlocked: Vec<_> = race_index()
        .bosses
        .iter()
        .filter(|boss| boss.race_id != boosted)
        .filter(|boss| player_boss_level(player, boss.race_id) >= 1)
        .collect();
    let today = crate::config::get_boolean("boostedBossSlot").then(|| {
        let number = |key| crate::config::get_unsigned(key);
        let detail = race_index().boss(boosted).and_then(|boss| {
            let kill_bonus = number("bosstiaryKillMultiplier") + number("boostedBossKillBonus");
            Some((
                boss.unlocks.boss? as u8,
                player.bestiary_kills(boosted),
                number("boostedBossLootBonus") as u16,
                kill_bonus as u8,
                0,
                0,
            ))
        });
        (u32::from(boosted), detail)
    });
    SlotsWindow {
        points,
        bonus,
        slot_one: (!unlocked.is_empty()).then(|| slot(0)),
        slot_two: (points >= SLOT_TWO_POINTS).then(|| slot(1)),
        today,
        available: unlocked
            .iter()
            .filter(|boss| !player.bestiary.boss_slots.contains(&u32::from(boss.race_id)))
            .filter_map(|boss| Some((u32::from(boss.race_id), boss.unlocks.boss? as u8)))
            .collect(),
    }
}

/// 0x62.
fn write_slots_window(msg: &mut OutputMessage, window: &SlotsWindow) {
    msg.write_u8(0x62);
    msg.write_u32(window.points);
    msg.write_u32(boss_points_for(window.bonus + 1));
    msg.write_u16(window.bonus);
    msg.write_u16(window.bonus + 1);
    for (slot, locked_value) in [(&window.slot_one, 0), (&window.slot_two, SLOT_TWO_POINTS)] {
        write_slot(msg, slot, locked_value);
    }
    write_slot(msg, &window.today, u32::from(boosted_boss_id()));
    msg.write_u8(u8::from(!window.available.is_empty()));
    if !window.available.is_empty() {
        msg.write_u16(window.available.len() as u16);
        for &(boss_id, rarity) in &window.available {
            msg.write_u32(boss_id);
            msg.write_u8(rarity);
        }
    }
}

fn write_slot(
    msg: &mut OutputMessage,
    slot: &Option<(u32, Option<BosstiarySlotDetail>)>,
    locked_value: u32,
) {
    let Some((boss_id, detail)) = slot else {
        msg.write_u8(0);
        msg.write_u32(locked_value);
        return;
    };
    msg.write_u8(1);
    msg.write_u32(*boss_id);
    if let Some(detail) = detail {
        send::write_bosstiary_slot(msg, *detail);
    }
}

impl GameWorld {
    /// 0xAE: every boss with its kills.
    pub(crate) fn send_bosstiary(&self, player_id: CreatureId) {
        let Some(player) = self.players.get(&player_id) else {
            return;
        };
        let bosses: Vec<_> = race_index()
            .bosses
            .iter()
            .filter_map(|boss| Some((boss.race_id, boss.unlocks.boss? as u8)))
            .collect();
        let mut msg = OutputMessage::new();
        send::send_bosstiary_data_packet(&mut msg);
        msg.write_u8(0x73);
        msg.write_u16(bosses.len() as u16);
        for (race_id, rarity) in bosses {
            msg.write_u32(u32::from(race_id));
            msg.write_u8(rarity);
            msg.write_u32(player.bestiary_kills(race_id));
            msg.write_u8(0);
            msg.write_u8(u8::from(player.bestiary.boss_tracker.contains(&race_id)));
        }
        self.send_raw(player_id, &msg);
    }

    /// 0xAF.
    pub(crate) fn send_bosstiary_slots(&self, player_id: CreatureId) {
        let Some(player) = self.players.get(&player_id) else {
            return;
        };
        let mut msg = OutputMessage::new();
        send::send_bosstiary_data_packet(&mut msg);
        write_slots_window(&mut msg, &slots_window(player, boosted_boss_id()));
        self.send_raw(player_id, &msg);
        self.send_resource_balances(player_id);
    }

    /// 0xB0. C++ `Game::playerBosstiarySlot`.
    pub(crate) fn handle_bosstiary_slot(&mut self, player_id: CreatureId, slot: u8, boss_id: u32) {
        if !self.can_do_action(player_id, ActionDelay::Ui) {
            return;
        }
        let Some(player) = self.players.get_mut(&player_id) else {
            return;
        };
        let index = usize::from(slot != 1);
        if boss_id != 0 {
            // C++ takes whatever the client sends; here the window only comes back as it was.
            let known = u16::try_from(boss_id)
                .is_ok_and(|race_id| player_boss_level(player, race_id) >= 1);
            let points = if index == 1 { u64::from(SLOT_TWO_POINTS) } else { 0 };
            if !known || player.bestiary.boss_slots.contains(&boss_id) || player.boss_points < points {
                return self.send_bosstiary_slots(player_id);
            }
        } else if player.bestiary.boss_slots[index] != u32::from(boosted_boss_id()) {
            let price = boss_remove_price(player.bestiary.boss_remove_times);
            // C++ empties the slot for free when the gold is missing.
            if !player.pay_with_bank(u64::from(price)) {
                return self.send_bosstiary_slots(player_id);
            }
            let times = &mut player.bestiary.boss_remove_times;
            *times = times.saturating_add(1);
        }
        player.bestiary.boss_slots[index] = boss_id;
        self.start_action_delay(player_id, ActionDelay::Ui);
        self.send_bosstiary_slots(player_id);
    }

    /// 0xBD: when each boss can be fought again.
    pub(crate) fn send_bosstiary_cooldowns(&self, player_id: CreatureId) {
        let Some(player) = self.players.get(&player_id) else {
            return;
        };
        let store = kv_store::scoped("player").scoped(&player.id.to_string()).scoped("boss.cooldown");
        let cooldowns: Vec<_> = race_index()
            .bosses
            .iter()
            .filter_map(|boss| {
                let until = store.get(&boss.race_id.to_string())?.as_f64()?;
                Some((u32::from(boss.race_id), until.max(0.0) as u64))
            })
            .collect();
        let mut msg = OutputMessage::new();
        send::send_bosstiary_cooldown_timer(&mut msg, &cooldowns);
        self.send_raw(player_id, &msg);
    }

    /// Counts kills of a boss; each new level gives boss points.
    /// C++ `IOBosstiary::addBosstiaryKill`.
    pub fn add_bosstiary_kill(&mut self, player_id: CreatureId, boss: &MonsterType, amount: u32) {
        let (race_id, Some(rarity)) = (boss.race_id, boss.unlocks.boss) else {
            return;
        };
        let Some(player) = self.players.get_mut(&player_id) else {
            return;
        };
        if race_id == 0 || amount == 0 {
            return;
        }
        let old_level = boss_level(rarity, player.bestiary_kills(race_id));
        let new_level = boss_level(rarity, player.add_bestiary_kills(race_id, amount));
        // C++ only pays the last level when a kill jumps over some.
        if old_level != new_level {
            let (_, points) = boss_levels(rarity)[usize::from(new_level) - 1];
            player.boss_points += u64::from(points);
        }
        let podium = new_level == 2
            && old_level != 2
            && player.get_storage(STORAGE_PODIUM) != 1
            && player.ensure_store_inbox().is_some_and(|inbox| {
                inbox.items.push(Item::from_type(ITEM_PODIUM_OF_VIGOUR, 1));
                true
            });
        if podium {
            player.set_storage(STORAGE_PODIUM, 1);
        }

        self.send_monster_tracker(player_id, true);
        if old_level != new_level {
            let mut msg = OutputMessage::new();
            send::send_bosstiary_entry_changed(&mut msg, u32::from(race_id));
            send::send_screenshot_banner_progress_race(&mut msg, race_id, new_level, true);
            self.send_raw(player_id, &msg);
        }
        if podium {
            self.send_text_message(
                player_id,
                MESSAGE_GAME_HIGHLIGHT,
                "Congratulations! You have reached the Expertise level for your first boss. \
                 As a reward, a free Podium of Vigour has been sent to your Store inbox. \
                 You can place this podium in any house you own with this character. \
                 Use it to display bosses for which you have reached at least the Expertise level.",
            );
        }
    }

    /// A kill in the hunt, with what multiplies it. C++ `Player::addBosstiaryKill`.
    pub(crate) fn count_bosstiary_kill(&mut self, player_id: CreatureId, boss: &MonsterType) {
        let number = |key| crate::config::get_unsigned(key).min(1_000) as u32;
        let mut kills = number("bosstiaryKillMultiplier");
        if event_flag("double-bosstiary") {
            kills *= 2;
        }
        if boss.race_id != 0 && boosted_boss_id() == boss.race_id {
            kills *= number("boostedBossKillBonus");
        }
        self.add_bosstiary_kill(player_id, boss, kills);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locked_slots_show_what_they_need() {
        let mut msg = OutputMessage::new();
        write_slots_window(&mut msg, &SlotsWindow { bonus: 25, ..Default::default() });
        let mut expected = vec![0x62];
        expected.extend_from_slice(&0u32.to_le_bytes());
        expected.extend_from_slice(&10u32.to_le_bytes());
        expected.extend_from_slice(&25u16.to_le_bytes());
        expected.extend_from_slice(&26u16.to_le_bytes());
        expected.extend_from_slice(&[0, 0, 0, 0, 0]);
        expected.extend_from_slice(&[0, 0xDC, 0x05, 0, 0]);
        expected.extend_from_slice(&[0, 0, 0, 0, 0]);
        expected.push(0);
        assert_eq!(msg.as_bytes(), expected);
    }

    #[test]
    fn a_chosen_boss_carries_its_details() {
        let mut msg = OutputMessage::new();
        let detail = (1, 60, 50, 0, 0, 100_000);
        write_slot(&mut msg, &Some((900, Some(detail))), 0);
        let mut expected = vec![1];
        expected.extend_from_slice(&900u32.to_le_bytes());
        expected.push(1);
        expected.extend_from_slice(&60u32.to_le_bytes());
        expected.extend_from_slice(&50u16.to_le_bytes());
        expected.extend_from_slice(&[0, 1]);
        expected.extend_from_slice(&100_000u32.to_le_bytes());
        expected.push(0);
        assert_eq!(msg.as_bytes(), expected);
    }
}
