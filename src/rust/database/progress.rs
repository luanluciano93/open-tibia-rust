//! What a player progressed outside the `players` row: charms, bosstiary,
//! animus mastery, soul seals and the account age behind loyalty.

use crate::creatures::player::bestiary::{BosstiaryRow, CharmsRow};
use crate::creatures::player::combat_state::UnjustifiedKill;
use crate::creatures::player::player::Player;
use crate::creatures::player::systems::animus_mastery::AnimusMastery;
use crate::creatures::player::systems::task_board::{BountyTasks, WeeklyTasks};
use crate::database::task_board;
use crate::config::get_boolean;
use sqlx::{MySqlPool, Row};

/// Premium and age of the account, in days.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AccountDays {
    pub age: u32,
    pub premium_left: u32,
    pub premium_purchased: u32,
}

#[derive(Debug, Clone, Default)]
pub struct ProgressRow {
    pub charms: Option<CharmsRow>,
    pub bosstiary: Option<BosstiaryRow>,
    pub animus_mastery: Vec<u8>,
    pub soul_seals: u32,
    pub account: AccountDays,
    pub loyalty_points: u32,
    /// Level and vocation of the characters of the account.
    pub characters: Vec<(u32, u16)>,
    /// Highscore categories the player leads.
    pub top_of: Vec<u8>,
    pub kills: Vec<UnjustifiedKill>,
    /// `None` with the system off, which leaves the row alone.
    pub bounty: Option<BountyTasks>,
    pub weekly: Option<WeeklyTasks>,
}

impl ProgressRow {
    /// What the player has to save now.
    pub fn of(player: &Player) -> Self {
        Self {
            charms: Some(player.bestiary.charms_row()),
            bosstiary: Some(player.bestiary.bosstiary_row()),
            animus_mastery: player.progress.animus.to_blob(),
            soul_seals: player.soulseal_points.min(i32::MAX as u64) as u32,
            loyalty_points: player.progress.loyalty_points,
            kills: player.combat.kills.clone(),
            bounty: get_boolean("bountyTasksEnabled").then(|| player.bounty_tasks.clone()),
            weekly: get_boolean("weeklyTasksEnabled").then(|| player.weekly_tasks.clone()),
            ..Self::default()
        }
    }

    /// Fills a player whose storages are loaded already.
    pub fn apply(&self, player: &mut Player) {
        if let Some(row) = &self.charms {
            player.bestiary.load_charms_row(row);
        }
        if let Some(row) = &self.bosstiary {
            player.bestiary.load_bosstiary_row(row);
        }
        player.progress.animus = AnimusMastery::from_blob(&self.animus_mastery);
        player.soulseal_points = u64::from(self.soul_seals);
        player.bounty_tasks = self.bounty.clone().unwrap_or_default();
        player.weekly_tasks = self.weekly.clone().unwrap_or_default();
        player.progress.loyalty_points = loyalty_points(self.account);
        player.progress.account_characters = self.characters.clone();
        player.progress.top_of = self.top_of.clone();
        let lasting = crate::config::get_integer("timeToDecreaseFrags");
        let now = crate::creatures::player::combat_state::now_ms() / 1000;
        player.combat.kills =
            self.kills.iter().filter(|kill| now - kill.time <= lasting).copied().collect();
        player.progress.loaded = true;
        player.migrate_bestiary_storages();
    }
}

/// C++ `IOLoginDataLoad::loadPlayerFirst`.
fn loyalty_points(days: AccountDays) -> u32 {
    let rate = |key| crate::config::get_unsigned(key).min(u64::from(u32::MAX)) as u32;
    let points = |days: u32, key| days.saturating_mul(rate(key));
    // An account can hold premium it did not buy; that is not spent either.
    let purchased = days.premium_purchased.max(days.premium_left);
    points(days.age, "loyaltyPointsPerCreationDay")
        .saturating_add(points(purchased - days.premium_left, "loyaltyPointsPerPremiumDaySpent"))
        .saturating_add(points(purchased, "loyaltyPointsPerPremiumDayPurchased"))
}

pub async fn load(pool: &MySqlPool, player_id: u32) -> Result<ProgressRow, sqlx::Error> {
    let charms = sqlx::query("SELECT * FROM `player_charms` WHERE `player_id` = ? LIMIT 1")
        .bind(player_id)
        .fetch_optional(pool)
        .await?
        .map(|row| {
            Ok::<_, sqlx::Error>(CharmsRow {
                charm_points: row.try_get("charm_points")?,
                minor_charm_echoes: row.try_get("minor_charm_echoes")?,
                max_charm_points: row.try_get("max_charm_points")?,
                max_minor_charm_echoes: row.try_get("max_minor_charm_echoes")?,
                charm_expansion: row.try_get("charm_expansion")?,
                used_runes: row.try_get("UsedRunesBit")?,
                unlocked_runes: row.try_get("UnlockedRunesBit")?,
                charms: row.try_get::<Option<Vec<u8>>, _>("charms")?.unwrap_or_default(),
                tracker: row.try_get::<Option<Vec<u8>>, _>("tracker_list")?.unwrap_or_default(),
            })
        })
        .transpose()?;
    let bosstiary = sqlx::query("SELECT * FROM `player_bosstiary` WHERE `player_id` = ? LIMIT 1")
        .bind(player_id)
        .fetch_optional(pool)
        .await?
        .map(|row| {
            Ok::<_, sqlx::Error>(BosstiaryRow {
                slots: [row.try_get("bossIdSlotOne")?, row.try_get("bossIdSlotTwo")?],
                remove_times: row.try_get("removeTimes")?,
                tracker: row.try_get("tracker")?,
            })
        })
        .transpose()?;
    let row = sqlx::query(
        "SELECT p.`animus_mastery`, CAST(COALESCE(w.`soulseals_points`, 0) AS SIGNED) AS seals, \
         CAST(IF(a.`creation` = 0, 0, \
             GREATEST(0, UNIX_TIMESTAMP() - a.`creation`) DIV 86400) AS SIGNED) AS age, \
         CAST(GREATEST(0, CAST(a.`lastday` AS SIGNED) - UNIX_TIMESTAMP()) DIV 86400 AS SIGNED) \
             AS premium_left, \
         CAST(a.`premdays_purchased` AS SIGNED) AS premium_purchased \
         FROM `players` p JOIN `accounts` a ON a.`id` = p.`account_id` \
         LEFT JOIN `player_weekly_tasks` w ON w.`player_id` = p.`id` WHERE p.`id` = ?",
    )
    .bind(player_id)
    .fetch_one(pool)
    .await?;
    let count = |column: &str| -> Result<u32, sqlx::Error> {
        Ok(row.try_get::<i64, _>(column)?.clamp(0, i64::from(u32::MAX)) as u32)
    };
    let characters = sqlx::query(
        "SELECT other.`level`, other.`vocation` FROM `players` me \
         JOIN `players` other ON other.`account_id` = me.`account_id` WHERE me.`id` = ?",
    )
    .bind(player_id)
    .fetch_all(pool)
    .await?
    .iter()
    .map(|row| {
        let (level, vocation) = (row.try_get::<i32, _>(0)?, row.try_get::<i32, _>(1)?);
        Ok((level.max(0) as u32, u16::try_from(vocation).unwrap_or(0)))
    })
    .collect::<Result<Vec<_>, sqlx::Error>>()?;
    let kills = sqlx::query(
        "SELECT `target`, CAST(`time` AS SIGNED) AS time, `unavenged` FROM `player_kills` \
         WHERE `player_id` = ?",
    )
    .bind(player_id)
    .fetch_all(pool)
    .await?
    .iter()
    .map(|row| {
        Ok(UnjustifiedKill {
            target: row.try_get::<i32, _>("target")? as u32,
            time: row.try_get("time")?,
            unavenged: row.try_get("unavenged")?,
        })
    })
    .collect::<Result<Vec<_>, sqlx::Error>>()?;
    let bounty = match get_boolean("bountyTasksEnabled") {
        true => Some(task_board::load_bounty(pool, player_id).await?),
        false => None,
    };
    let weekly = match get_boolean("weeklyTasksEnabled") {
        true => Some(task_board::load_weekly(pool, player_id).await?),
        false => None,
    };
    Ok(ProgressRow {
        bounty,
        weekly,
        kills,
        charms,
        bosstiary,
        animus_mastery: row.try_get::<Option<Vec<u8>>, _>("animus_mastery")?.unwrap_or_default(),
        soul_seals: count("seals")?,
        account: AccountDays {
            age: count("age")?,
            premium_left: count("premium_left")?,
            premium_purchased: count("premium_purchased")?,
        },
        loyalty_points: 0,
        characters,
        top_of: highscores_led(pool, player_id).await?,
    })
}

/// Categories whose first place, without the staff, is the player.
/// C++ `PlayerTitle::checkHighscore`.
async fn highscores_led(pool: &MySqlPool, player_id: u32) -> Result<Vec<u8>, sqlx::Error> {
    const CHARMS: u8 = 11;
    const COLUMNS: [(u8, &str); 10] = [
        (0, "experience"),
        (1, "skill_fist"),
        (2, "skill_club"),
        (3, "skill_sword"),
        (4, "skill_axe"),
        (5, "skill_dist"),
        (6, "skill_shielding"),
        (7, "skill_fishing"),
        (8, "maglevel"),
        (14, "boss_points"),
    ];
    let mut queries: Vec<String> = COLUMNS
        .iter()
        .map(|(category, column)| {
            format!(
                "(SELECT {category} AS category, `id` FROM `players` \
                 WHERE `group_id` < 4 AND `{column}` > 10 ORDER BY `{column}` DESC LIMIT 1)"
            )
        })
        .collect();
    queries.push(format!(
        "(SELECT {CHARMS} AS category, c.`player_id` AS id FROM `player_charms` c \
         JOIN `players` p ON p.`id` = c.`player_id` \
         WHERE p.`group_id` < 4 ORDER BY c.`charm_points` DESC LIMIT 1)"
    ));
    let query = format!(
        "SELECT CAST(category AS SIGNED) AS category FROM ({}) AS leaders WHERE id = ?",
        queries.join(" UNION ALL ")
    );
    let rows = sqlx::query(&query).bind(player_id).fetch_all(pool).await?;
    rows.iter().map(|row| Ok(row.try_get::<i64, _>("category")? as u8)).collect()
}

/// The caller commits.
pub async fn save(tx: &mut sqlx::MySqlConnection, player_id: u32, row: &ProgressRow) -> Result<(), sqlx::Error> {
    if let Some(charms) = &row.charms {
        // The table has no key to update by.
        sqlx::query("DELETE FROM `player_charms` WHERE `player_id` = ?")
            .bind(player_id)
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "INSERT INTO `player_charms` (`player_id`, `charm_points`, `minor_charm_echoes`, \
             `max_charm_points`, `max_minor_charm_echoes`, `charm_expansion`, `UsedRunesBit`, \
             `UnlockedRunesBit`, `charms`, `tracker_list`) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(player_id)
        .bind(charms.charm_points)
        .bind(charms.minor_charm_echoes)
        .bind(charms.max_charm_points)
        .bind(charms.max_minor_charm_echoes)
        .bind(charms.charm_expansion)
        .bind(charms.used_runes)
        .bind(charms.unlocked_runes)
        .bind(&charms.charms)
        .bind(&charms.tracker)
        .execute(&mut *tx)
        .await?;
    }
    if let Some(bosses) = &row.bosstiary {
        sqlx::query("DELETE FROM `player_bosstiary` WHERE `player_id` = ?")
            .bind(player_id)
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "INSERT INTO `player_bosstiary` (`player_id`, `bossIdSlotOne`, `bossIdSlotTwo`, \
             `removeTimes`, `tracker`) VALUES (?, ?, ?, ?, ?)",
        )
        .bind(player_id)
        .bind(bosses.slots[0])
        .bind(bosses.slots[1])
        .bind(bosses.remove_times)
        .bind(&bosses.tracker)
        .execute(&mut *tx)
        .await?;
    }
    sqlx::query("UPDATE `players` SET `animus_mastery` = ?, `loyalty_points` = ? WHERE `id` = ?")
        .bind(&row.animus_mastery)
        .bind(row.loyalty_points)
        .bind(player_id)
        .execute(&mut *tx)
        .await?;
    if let Some(bounty) = &row.bounty {
        task_board::save_bounty(&mut *tx, player_id, bounty).await?;
    }
    if let Some(weekly) = &row.weekly {
        task_board::save_weekly(&mut *tx, player_id, weekly, row.soul_seals).await?;
    } else {
        sqlx::query(
            "INSERT INTO `player_weekly_tasks` (`player_id`, `soulseals_points`) VALUES (?, ?) \
             ON DUPLICATE KEY UPDATE `soulseals_points` = VALUES(`soulseals_points`)",
        )
        .bind(player_id)
        .bind(row.soul_seals)
        .execute(&mut *tx)
        .await?;
    }
    sqlx::query("DELETE FROM `player_kills` WHERE `player_id` = ?")
        .bind(player_id)
        .execute(&mut *tx)
        .await?;
    for kill in &row.kills {
        sqlx::query(
            "INSERT INTO `player_kills` (`player_id`, `target`, `time`, `unavenged`) \
             VALUES (?, ?, ?, ?)",
        )
        .bind(player_id)
        .bind(kill.target)
        .bind(kill.time)
        .bind(kill.unavenged)
        .execute(&mut *tx)
        .await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `PROGRESS_TEST_DB=mysql://.../per_teste cargo test progress_round_trip -- --ignored`
    /// with a database that has `schema.sql`.
    #[tokio::test]
    #[ignore = "needs a MariaDB with the schema"]
    async fn progress_round_trip() {
        let url = std::env::var("PROGRESS_TEST_DB").expect("PROGRESS_TEST_DB");
        let pool = MySqlPool::connect(&url).await.expect("connect");
        let account = sqlx::query(
            "INSERT INTO `accounts` (`name`, `email`, `password`, `creation`, `premdays_purchased`, `lastday`) \
             VALUES (?, ?, '', UNIX_TIMESTAMP() - 864010, 30, UNIX_TIMESTAMP() + 432010)",
        )
        .bind(format!("p{}", std::process::id()))
        .bind(format!("p{}@test", std::process::id()))
        .execute(&pool)
        .await
        .expect("account")
        .last_insert_id();
        let id = sqlx::query("INSERT INTO `players` (`name`, `account_id`, `conditions`, `level`, `vocation`, `maglevel`) \
             VALUES (?, ?, '', 120, 5, 32000)")
            .bind(format!("Per {account}"))
            .bind(account)
            .execute(&pool)
            .await
            .expect("player")
            .last_insert_id() as u32;

        let empty = load(&pool, id).await.expect("load");
        assert!(empty.charms.is_none() && empty.bosstiary.is_none());
        assert_eq!(empty.account, AccountDays { age: 10, premium_left: 5, premium_purchased: 30 });
        assert_eq!(empty.characters, [(120, 5)]);
        assert_eq!(empty.top_of, [8]);

        let mut player = Player::new(1, 1);
        empty.apply(&mut player);
        player.bestiary.change_charm_points(700);
        player.bestiary.set_charm_tier(24, 2);
        player.bestiary.active_charms.insert(24, 500);
        player.bestiary.boss_slots = [1, 2];
        player.bestiary.boss_tracker = vec![3];
        player.progress.animus.add("Demon");
        player.soulseal_points = 42;
        player.combat.kills =
            vec![UnjustifiedKill { target: 77, time: 1_700_000_000, unavenged: true }];
        use crate::creatures::player::systems::task_board::*;
        player.bounty_tasks = BountyTasks {
            talisman: [1, 0, 0, 200],
            points: 31,
            rerolls: 200,
            free_reroll_at: 1_700_000_000_000,
            offers: vec![BountyTask { race_id: 3, required_kills: 60, ..BountyTask::default() }],
            ..BountyTasks::hunting(7)
        };
        player.weekly_tasks = WeeklyTasks {
            any_total: 2_000,
            kills: vec![WeeklyKillTask { race_id: 7, total: 100, kills: 4 }],
            deliveries: vec![WeeklyDeliveryTask { item_id: 3115, total: 5, ..WeeklyDeliveryTask::default() }],
            difficulty: 2,
            multiplier: 2,
            kill_exp: 900,
            needs_reward: true,
            expansion: true,
            ..WeeklyTasks::default()
        };
        for _ in 0..2 {
            let mut tx = pool.begin().await.expect("begin");
            save(&mut tx, id, &ProgressRow::of(&player)).await.expect("save");
            tx.commit().await.expect("commit");
        }
        let loaded = load(&pool, id).await.expect("reload");
        let saved = ProgressRow::of(&player);
        assert_eq!((&loaded.charms, &loaded.bosstiary), (&saved.charms, &saved.bosstiary));
        assert_eq!((loaded.animus_mastery, loaded.soul_seals), (saved.animus_mastery, 42));
        assert_eq!(loaded.kills, saved.kills);
        assert_eq!((&loaded.bounty, &loaded.weekly), (&saved.bounty, &saved.weekly));
        assert!(loaded.bounty.is_some() && loaded.weekly.is_some());
        assert!(task_board::close_week(&pool, u32::MAX).await.expect("close"));
        assert!(!task_board::close_week(&pool, u32::MAX).await.expect("close"), "once a week");
        sqlx::query("DELETE FROM `server_config` WHERE `value` = ?")
            .bind(u32::MAX.to_string())
            .execute(&pool)
            .await
            .expect("clean");
        sqlx::query("DELETE FROM `accounts` WHERE `id` = ?")
            .bind(account)
            .execute(&pool)
            .await
            .expect("clean");
    }
}
