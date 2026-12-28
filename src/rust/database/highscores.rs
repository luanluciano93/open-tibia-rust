//! Highscores. C++ `Game::generateHighscoreQueryForEntries` and
//! `generateHighscoreQueryForOurRank`.

use sqlx::{MySqlPool, Row};

const FIRST_STAFF_GROUP: u8 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Place {
    Page(u16),
    /// The page with this player, by database id.
    Of(u32),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct HighscoreQuery {
    pub category: u8,
    /// Empty for all.
    pub vocations: Vec<u16>,
    /// Empty for all.
    pub world: String,
    pub place: Place,
    pub per_page: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HighscoreEntry {
    pub rank: u32,
    pub player_id: u32,
    pub name: String,
    pub vocation: u16,
    pub world: String,
    pub level: u32,
    pub points: u64,
}

#[derive(Debug, Clone, Default)]
pub struct HighscorePage {
    pub page: u16,
    pub pages: u16,
    pub entries: Vec<HighscoreEntry>,
    pub worlds: Vec<String>,
}

/// Points and the table they come from, besides `players`.
fn points_of(category: u8) -> (&'static str, &'static str) {
    match category {
        1 => ("p.`skill_fist`", ""),
        2 => ("p.`skill_club`", ""),
        3 => ("p.`skill_sword`", ""),
        4 => ("p.`skill_axe`", ""),
        5 => ("p.`skill_dist`", ""),
        6 => ("p.`skill_shielding`", ""),
        7 => ("p.`skill_fishing`", ""),
        8 => ("p.`maglevel`", ""),
        9 => ("p.`loyalty_points`", ""),
        14 => ("p.`boss_points`", ""),
        15 => (
            "COALESCE(t.`bounty_points`, 0)",
            "LEFT JOIN `player_bounty_tasks` t ON t.`player_id` = p.`id`",
        ),
        16 => (
            "(COALESCE(t.`completed_kill_tasks`, 0) + COALESCE(t.`completed_delivery_tasks`, 0))",
            "LEFT JOIN `player_weekly_tasks` t ON t.`player_id` = p.`id`",
        ),
        _ => ("p.`experience`", ""),
    }
}

impl HighscoreQuery {
    fn board(&self) -> String {
        let (points, table) = points_of(self.category);
        let vocations: Vec<String> = self.vocations.iter().map(u16::to_string).collect();
        let vocations = match vocations.is_empty() {
            true => String::new(),
            false => format!("AND p.`vocation` IN ({})", vocations.join(", ")),
        };
        let world = if self.world.is_empty() { "" } else { "AND w.`name` = ?" };
        format!(
            "WITH board AS (SELECT p.`id`, p.`name`, p.`level`, p.`vocation`, w.`name` AS world, \
             CAST({points} AS SIGNED) AS points, \
             CAST(DENSE_RANK() OVER (ORDER BY {points} DESC) AS SIGNED) AS place, \
             CAST(ROW_NUMBER() OVER (ORDER BY {points} DESC, p.`id`) AS SIGNED) AS line, \
             CAST(COUNT(*) OVER () AS SIGNED) AS total \
             FROM `players` p JOIN `worlds` w ON w.`id` = p.`world_id` {table} \
             WHERE p.`group_id` < {FIRST_STAFF_GROUP} {vocations} {world})"
        )
    }

    /// `None` when there is nobody to show.
    pub async fn run(&self, pool: &MySqlPool) -> Result<Option<HighscorePage>, sqlx::Error> {
        let board = self.board();
        let per_page = i64::from(self.per_page.max(1));
        let page = match self.place {
            Place::Page(page) => i64::from(page.max(1)),
            Place::Of(player_id) => {
                let sql = format!("{board} SELECT line FROM board WHERE id = ?");
                let mut query = sqlx::query_scalar::<_, i64>(&sql);
                if !self.world.is_empty() {
                    query = query.bind(&self.world);
                }
                let line = query.bind(player_id).fetch_optional(pool).await?;
                line.map_or(1, |line| (line - 1) / per_page + 1)
            }
        };
        let sql = format!("{board} SELECT * FROM board WHERE line > ? AND line <= ? ORDER BY line");
        let mut query = sqlx::query(&sql);
        if !self.world.is_empty() {
            query = query.bind(&self.world);
        }
        let rows = query.bind((page - 1) * per_page).bind(page * per_page).fetch_all(pool).await?;
        let Some(first) = rows.first() else { return Ok(None) };
        let total: i64 = first.try_get("total")?;
        let entries = rows
            .iter()
            .map(|row| {
                Ok(HighscoreEntry {
                    rank: row.try_get::<i64, _>("place")? as u32,
                    player_id: row.try_get::<i32, _>("id")? as u32,
                    name: row.try_get("name")?,
                    vocation: row.try_get::<i32, _>("vocation")? as u16,
                    world: row.try_get("world")?,
                    level: row.try_get::<i32, _>("level")? as u32,
                    points: u64::try_from(row.try_get::<i64, _>("points")?).unwrap_or(0),
                })
            })
            .collect::<Result<_, sqlx::Error>>()?;
        let worlds = sqlx::query_scalar("SELECT `name` FROM `worlds` ORDER BY `id`").fetch_all(pool).await?;
        Ok(Some(HighscorePage {
            page: page as u16,
            pages: u16::try_from((total + per_page - 1) / per_page).unwrap_or(u16::MAX),
            entries,
            worlds,
        }))
    }
}
