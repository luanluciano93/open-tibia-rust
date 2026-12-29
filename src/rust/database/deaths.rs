//! Pages of the deaths a player had and caused (`player_deaths`).

use sqlx::{MySqlPool, Row};

use crate::server::protocol::protocolgame::character_pages::{RecentDeath, RecentKill};

/// `a rat.` or `an orc.`, whatever article the name came with
/// (C++ `formatWithArticle`).
fn with_article(name: &str) -> String {
    let starts = |article: &str| {
        name.len() > article.len()
            && name.get(..article.len()).is_some_and(|start| start.eq_ignore_ascii_case(article))
    };
    let bare = ["a ", "an "].into_iter().find(|article| starts(article));
    let bare = bare.map_or(name, |article| &name[article.len()..]);
    let vowel = bare.starts_with(|first: char| "aeiou".contains(first.to_ascii_lowercase()));
    format!("{} {bare}.", if vowel { "an" } else { "a" })
}

fn cause(level: u32, killed_by: &str, most_damage_by: &str) -> String {
    let mut cause = format!("Died at Level {level}");
    if !killed_by.is_empty() {
        cause += &format!(" by {}", with_article(killed_by));
    }
    if !most_damage_by.is_empty() {
        cause += if killed_by.is_empty() { " " } else { " and " };
        cause += &with_article(most_damage_by);
    }
    cause
}

fn offset(page: u16, per_page: u16) -> u32 {
    u32::from(page.max(1) - 1) * u32::from(per_page)
}

fn page_count(entries: i64, per_page: u16) -> u16 {
    (entries.max(0) as u64).div_ceil(per_page.max(1).into()).min(u16::MAX.into()) as u16
}

/// Deaths of the last 30 days, and the pages all deaths would take.
pub async fn recent_deaths(
    pool: &MySqlPool,
    guid: u32,
    page: u16,
    per_page: u16,
) -> sqlx::Result<(u16, Vec<RecentDeath>)> {
    let rows = sqlx::query(
        "SELECT CAST(`time` AS SIGNED) AS `time`, `level`, `killed_by`, `mostdamage_by`, \
         (SELECT COUNT(*) FROM `player_deaths` WHERE `player_id` = ?) AS `entries` \
         FROM `player_deaths` WHERE `player_id` = ? \
         AND `time` >= UNIX_TIMESTAMP(DATE_SUB(NOW(), INTERVAL 30 DAY)) \
         ORDER BY `time` DESC LIMIT ?, ?",
    )
    .bind(guid)
    .bind(guid)
    .bind(offset(page, per_page))
    .bind(u32::from(per_page))
    .fetch_all(pool)
    .await?;
    let Some(first) = rows.first() else { return Ok((0, Vec::new())) };
    let pages = page_count(first.try_get("entries")?, per_page);
    let deaths = rows.iter().map(|row| {
        let level: i32 = row.try_get("level")?;
        let (killer, helper): (String, String) =
            (row.try_get("killed_by")?, row.try_get("mostdamage_by")?);
        Ok(RecentDeath {
            time: row.try_get::<i64, _>("time")? as u32,
            cause: cause(level.max(0) as u32, &killer, &helper),
        })
    });
    Ok((pages, deaths.collect::<sqlx::Result<_>>()?))
}

/// Players killed in the last 70 days, and the pages all kills would take.
pub async fn recent_kills(
    pool: &MySqlPool,
    name: &str,
    page: u16,
    per_page: u16,
) -> sqlx::Result<(u16, Vec<RecentKill>)> {
    let rows = sqlx::query(
        "SELECT CAST(`d`.`time` AS SIGNED) AS `time`, `d`.`killed_by`, `d`.`unjustified`, \
         `d`.`mostdamage_unjustified`, `p`.`name`, \
         (SELECT COUNT(*) FROM `player_deaths` WHERE (`killed_by` = ? AND `is_player` = 1) \
         OR (`mostdamage_by` = ? AND `mostdamage_is_player` = 1)) AS `entries` \
         FROM `player_deaths` AS `d` INNER JOIN `players` AS `p` ON `d`.`player_id` = `p`.`id` \
         WHERE ((`d`.`killed_by` = ? AND `d`.`is_player` = 1) \
         OR (`d`.`mostdamage_by` = ? AND `d`.`mostdamage_is_player` = 1)) \
         AND `d`.`time` >= UNIX_TIMESTAMP(DATE_SUB(NOW(), INTERVAL 70 DAY)) \
         ORDER BY `d`.`time` DESC LIMIT ?, ?",
    )
    .bind(name)
    .bind(name)
    .bind(name)
    .bind(name)
    .bind(offset(page, per_page))
    .bind(u32::from(per_page))
    .fetch_all(pool)
    .await?;
    let Some(first) = rows.first() else { return Ok((0, Vec::new())) };
    let pages = page_count(first.try_get("entries")?, per_page);
    let kills = rows.iter().map(|row| {
        let last_hit = row.try_get::<String, _>("killed_by")? == name;
        let column = if last_hit { "unjustified" } else { "mostdamage_unjustified" };
        Ok(RecentKill {
            time: row.try_get::<i64, _>("time")? as u32,
            description: format!("Killed {}.", row.try_get::<String, _>("name")?),
            unjustified: row.try_get::<i8, _>(column)? != 0,
        })
    });
    Ok((pages, kills.collect::<sqlx::Result<_>>()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_death_names_who_did_it() {
        assert_eq!(cause(8, "", ""), "Died at Level 8");
        assert_eq!(cause(8, "a rat", ""), "Died at Level 8 by a rat.");
        assert_eq!(cause(20, "orc", "An elf"), "Died at Level 20 by an orc. and an elf.");
        assert_eq!(cause(20, "", "Demon"), "Died at Level 20 a Demon.");
    }

    #[test]
    fn a_started_page_counts() {
        assert_eq!((page_count(0, 10), page_count(1, 10), page_count(21, 10)), (0, 1, 3));
        assert_eq!((offset(0, 10), offset(3, 10)), (0, 20));
    }
}
