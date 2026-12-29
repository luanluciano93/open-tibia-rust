//! `player_bounty_tasks` and `player_weekly_tasks`, with the lists in the
//! layout of the C++ (`savePlayerBountyTasks` and `savePlayerWeeklyTasks`).

use crate::creatures::player::systems::task_board::{
    BountyState, BountyTask, BountyTasks, ListSlot, WeeklyDeliveryTask, WeeklyKillTask,
    WeeklyTasks, LAST_DIFFICULTY,
};
use sqlx::mysql::MySqlRow;
use sqlx::{MySqlPool, Row};

const LAST_RESET_KEY: &str = "weekly_tasks_last_reset_timestamp";
const LIST_BYTES: usize = 5;
const OFFER_BYTES: usize = 14;
const KILL_BYTES: usize = 6;
const DELIVERY_BYTES: usize = 14;

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

fn lists_blob(lists: &[ListSlot]) -> Vec<u8> {
    let mut blob = Vec::with_capacity(lists.len() * LIST_BYTES);
    for slot in lists {
        blob.push(u8::from(slot.unlocked));
        blob.extend(slot.preferred.to_le_bytes());
        blob.extend(slot.unwanted.to_le_bytes());
    }
    blob
}

fn read_lists(blob: &[u8]) -> Vec<ListSlot> {
    let slot = |bytes: &[u8]| ListSlot {
        unlocked: bytes[0] == 1,
        preferred: u16_at(bytes, 1),
        unwanted: u16_at(bytes, 3),
    };
    blob.chunks_exact(LIST_BYTES).map(slot).collect()
}

fn offers_blob(offers: &[BountyTask]) -> Vec<u8> {
    let mut blob = Vec::with_capacity(offers.len() * OFFER_BYTES);
    for offer in offers {
        blob.extend(offer.race_id.to_le_bytes());
        blob.extend(offer.required_kills.to_le_bytes());
        blob.extend(offer.reward_exp.to_le_bytes());
        blob.push(offer.reward_points);
        blob.extend(offer.kills.to_le_bytes());
        blob.extend([offer.claim, offer.grade, offer.index]);
    }
    blob
}

fn read_offers(blob: &[u8], difficulty: u8) -> Vec<BountyTask> {
    let offer = |bytes: &[u8]| BountyTask {
        race_id: u16_at(bytes, 0),
        required_kills: u16_at(bytes, 2),
        reward_exp: u32_at(bytes, 4),
        reward_points: bytes[8],
        kills: u16_at(bytes, 9),
        claim: bytes[11],
        grade: bytes[12],
        index: bytes[13],
        difficulty,
    };
    blob.chunks_exact(OFFER_BYTES).map(offer).collect()
}

fn kills_blob(tasks: &[WeeklyKillTask]) -> Vec<u8> {
    tasks.iter().flat_map(|task| [task.race_id, task.total, task.kills]).flat_map(u16::to_le_bytes).collect()
}

fn read_kills(blob: &[u8]) -> Vec<WeeklyKillTask> {
    let task = |bytes: &[u8]| WeeklyKillTask {
        race_id: u16_at(bytes, 0),
        total: u16_at(bytes, 2),
        kills: u16_at(bytes, 4),
    };
    blob.chunks_exact(KILL_BYTES).map(task).collect()
}

fn deliveries_blob(tasks: &[WeeklyDeliveryTask]) -> Vec<u8> {
    let mut blob = Vec::with_capacity(tasks.len() * DELIVERY_BYTES);
    for task in tasks {
        blob.push(task.index);
        blob.extend(task.item_id.to_le_bytes());
        blob.extend(task.unknown);
        blob.extend(task.total.to_le_bytes());
        blob.extend(task.collected.to_le_bytes());
        blob.push(task.delivered);
    }
    blob
}

fn read_deliveries(blob: &[u8]) -> Vec<WeeklyDeliveryTask> {
    let task = |bytes: &[u8]| WeeklyDeliveryTask {
        index: bytes[0],
        item_id: u16_at(bytes, 1),
        unknown: [bytes[3], bytes[4]],
        total: u32_at(bytes, 5),
        collected: u32_at(bytes, 9),
        delivered: bytes[13],
    };
    blob.chunks_exact(DELIVERY_BYTES).map(task).collect()
}

/// The `tinyint` columns are signed, and the talisman goes past 127: the byte
/// goes as it is, so that nothing is lost.
fn byte(row: &MySqlRow, column: &str) -> Result<u8, sqlx::Error> {
    Ok(row.try_get::<i8, _>(column)? as u8)
}

fn number<T: TryFrom<i32> + Default>(row: &MySqlRow, column: &str) -> Result<T, sqlx::Error> {
    Ok(T::try_from(row.try_get::<i32, _>(column)?).unwrap_or_default())
}

fn blob(row: &MySqlRow, column: &str) -> Result<Vec<u8>, sqlx::Error> {
    Ok(row.try_get::<Option<Vec<u8>>, _>(column)?.unwrap_or_default())
}

fn signed(value: u32) -> i32 {
    i32::try_from(value).unwrap_or(i32::MAX)
}

pub async fn load_bounty(pool: &MySqlPool, player_id: u32) -> Result<BountyTasks, sqlx::Error> {
    let row = sqlx::query("SELECT * FROM `player_bounty_tasks` WHERE `player_id` = ?")
        .bind(player_id)
        .fetch_optional(pool)
        .await?;
    let Some(row) = row else {
        // The lists come when the player opens the board.
        return Ok(BountyTasks { lists: Vec::new(), ..BountyTasks::default() });
    };
    let difficulty = byte(&row, "difficulty")?.min(LAST_DIFFICULTY);
    let mut tasks = BountyTasks {
        state: BountyState::from_u8(byte(&row, "state")?),
        difficulty,
        offers: read_offers(&blob(&row, "current_creatures_list")?, difficulty),
        active: BountyTask {
            race_id: number(&row, "active_raceid")?,
            kills: number(&row, "active_kills")?,
            required_kills: number(&row, "active_required_kills")?,
            reward_exp: number(&row, "active_reward_exp")?,
            reward_points: byte(&row, "active_reward_points")?,
            grade: byte(&row, "active_task_grade")?,
            difficulty: byte(&row, "active_task_difficulty")?,
            ..BountyTask::default()
        },
        talisman: [
            byte(&row, "talisman_damage_level")?,
            byte(&row, "talisman_lifeleech_level")?,
            byte(&row, "talisman_loot_level")?,
            byte(&row, "talisman_bestiary_level")?,
        ],
        points: number(&row, "bounty_points")?,
        rerolls: byte(&row, "reroll_tokens")?,
        free_reroll_at: row.try_get("free_reroll")?,
        ..BountyTasks::default()
    };
    let lists = read_lists(&blob(&row, "preferred_lists")?);
    if !lists.is_empty() {
        tasks.lists = lists;
    }
    if tasks.state == BountyState::Selection && tasks.offers.is_empty() {
        tasks.state = BountyState::None;
    }
    Ok(tasks)
}

pub async fn load_weekly(pool: &MySqlPool, player_id: u32) -> Result<WeeklyTasks, sqlx::Error> {
    let row = sqlx::query("SELECT * FROM `player_weekly_tasks` WHERE `player_id` = ?")
        .bind(player_id)
        .fetch_optional(pool)
        .await?;
    let Some(row) = row else { return Ok(WeeklyTasks::default()) };
    let difficulty = byte(&row, "difficulty")?;
    Ok(WeeklyTasks {
        any_total: number(&row, "any_creature_total_kills")?,
        any_kills: number(&row, "any_creature_current_kills")?,
        kills: read_kills(&blob(&row, "kill_tasks")?),
        deliveries: read_deliveries(&blob(&row, "delivery_tasks")?),
        difficulty,
        multiplier: difficulty.min(LAST_DIFFICULTY),
        kill_exp: number(&row, "kill_task_reward_exp")?,
        delivery_exp: number(&row, "delivery_task_reward_exp")?,
        kills_done: byte(&row, "completed_kill_tasks")?,
        deliveries_done: byte(&row, "completed_delivery_tasks")?,
        finished: byte(&row, "weekly_progress_finished")?,
        reward_points: number(&row, "reward_hunting_points")?,
        reward_soul_seals: number(&row, "reward_soulseals")?,
        expansion: byte(&row, "has_expansion")? != 0,
        needs_reward: byte(&row, "needs_reward")? != 0,
        ..WeeklyTasks::default()
    })
}

/// The caller commits.
pub async fn save_bounty(
    tx: &mut sqlx::MySqlConnection,
    player_id: u32,
    tasks: &BountyTasks,
) -> Result<(), sqlx::Error> {
    let active = &tasks.active;
    let mut query = sqlx::query(
        "REPLACE INTO `player_bounty_tasks` (`player_id`, `state`, `difficulty`, `bounty_points`, \
         `reroll_tokens`, `free_reroll`, `active_raceid`, `active_kills`, `active_required_kills`, \
         `active_reward_exp`, `active_reward_points`, `active_task_grade`, `active_task_difficulty`, \
         `talisman_damage_level`, `talisman_lifeleech_level`, `talisman_loot_level`, \
         `talisman_bestiary_level`, `preferred_lists`, `current_creatures_list`) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(player_id)
    .bind(tasks.state as i8)
    .bind(tasks.difficulty as i8)
    .bind(signed(tasks.points))
    .bind(tasks.rerolls as i8)
    .bind(tasks.free_reroll_at)
    .bind(active.race_id)
    .bind(active.kills)
    .bind(active.required_kills)
    .bind(signed(active.reward_exp))
    .bind(active.reward_points as i8)
    .bind(active.grade as i8)
    .bind(active.difficulty as i8);
    for level in tasks.talisman {
        query = query.bind(level as i8);
    }
    query.bind(lists_blob(&tasks.lists)).bind(offers_blob(&tasks.offers)).execute(tx).await?;
    Ok(())
}

/// The caller commits.
pub async fn save_weekly(
    tx: &mut sqlx::MySqlConnection,
    player_id: u32,
    tasks: &WeeklyTasks,
    soul_seals: u32,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "REPLACE INTO `player_weekly_tasks` (`player_id`, `has_expansion`, `difficulty`, \
         `any_creature_total_kills`, `any_creature_current_kills`, `completed_kill_tasks`, \
         `completed_delivery_tasks`, `kill_task_reward_exp`, `delivery_task_reward_exp`, \
         `reward_hunting_points`, `reward_soulseals`, `soulseals_points`, `needs_reward`, \
         `weekly_progress_finished`, `kill_tasks`, `delivery_tasks`) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(player_id)
    .bind(tasks.expansion)
    .bind(tasks.difficulty as i8)
    .bind(tasks.any_total)
    .bind(tasks.any_kills)
    .bind(tasks.kills_done as i8)
    .bind(tasks.deliveries_done as i8)
    .bind(signed(tasks.kill_exp))
    .bind(signed(tasks.delivery_exp))
    .bind(signed(tasks.reward_points))
    .bind(signed(tasks.reward_soul_seals))
    .bind(signed(soul_seals))
    .bind(tasks.needs_reward)
    .bind(tasks.finished as i8)
    .bind(kills_blob(&tasks.kills))
    .bind(deliveries_blob(&tasks.deliveries))
    .execute(tx)
    .await?;
    Ok(())
}

/// Marks who had tasks in the week that ended at `ended_at`, once. `false` when
/// it was done already. C++ `markAllPlayersForRewardDistribution`.
pub async fn close_week(pool: &MySqlPool, ended_at: u32) -> Result<bool, sqlx::Error> {
    let done = sqlx::query("SELECT `value` FROM `server_config` WHERE `config` = ?")
        .bind(LAST_RESET_KEY)
        .fetch_optional(pool)
        .await?
        .map(|row| row.try_get::<String, _>("value"))
        .transpose()?
        .and_then(|value| value.parse::<u32>().ok());
    if done.is_some_and(|done| done >= ended_at) {
        return Ok(false);
    }
    let mut tx = pool.begin().await?;
    sqlx::query("UPDATE `player_weekly_tasks` SET `needs_reward` = 1 WHERE LENGTH(`kill_tasks`) > 0")
        .execute(&mut *tx)
        .await?;
    sqlx::query("REPLACE INTO `server_config` (`config`, `value`) VALUES (?, ?)")
        .bind(LAST_RESET_KEY)
        .bind(ended_at.to_string())
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lists_keep_the_layout_of_the_cpp() {
        let lists = [ListSlot { unlocked: true, preferred: 0x0102, unwanted: 0x0304 }];
        assert_eq!(lists_blob(&lists), [1, 2, 1, 4, 3]);
        assert_eq!(read_lists(&lists_blob(&lists)), lists);

        let offers = [BountyTask {
            race_id: 1,
            required_kills: 2,
            kills: 3,
            reward_exp: 4,
            reward_points: 5,
            claim: 6,
            grade: 7,
            index: 8,
            difficulty: 2,
        }];
        assert_eq!(offers_blob(&offers), [1, 0, 2, 0, 4, 0, 0, 0, 5, 3, 0, 6, 7, 8]);
        assert_eq!(read_offers(&offers_blob(&offers), 2), offers);

        let kills = [WeeklyKillTask { race_id: 1, total: 2, kills: 3 }];
        assert_eq!(kills_blob(&kills), [1, 0, 2, 0, 3, 0]);
        assert_eq!(read_kills(&kills_blob(&kills)), kills);

        let deliveries = [WeeklyDeliveryTask {
            index: 1,
            item_id: 2,
            unknown: [3, 4],
            total: 5,
            collected: 6,
            delivered: 1,
        }];
        assert_eq!(deliveries_blob(&deliveries), [1, 2, 0, 3, 4, 5, 0, 0, 0, 6, 0, 0, 0, 1]);
        assert_eq!(read_deliveries(&deliveries_blob(&deliveries)), deliveries);
    }
}
