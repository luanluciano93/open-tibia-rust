//! Banned accounts and addresses, and locked names. C++ `IOBan`.

use anyhow::Result;
use sqlx::{MySqlPool, Row};

/// A ban that still holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ban {
    pub reason: String,
    /// Unix time, 0 when it never ends.
    pub expires_at: i64,
    pub banned_by: String,
}

impl Ban {
    /// What the client shows: `whose` is the account or the address.
    pub fn message(&self, whose: &str) -> String {
        let how_long = if self.expires_at > 0 {
            format!("has been banned until {}", crate::items::description::date_text(self.expires_at))
        } else {
            "has been permanently banned".to_string()
        };
        let reason = if self.reason.is_empty() { "(none)" } else { &self.reason };
        format!("Your {whose} {how_long} by {}.\n\nReason specified:\n{reason}", self.banned_by)
    }

    fn is_over(&self) -> bool {
        self.expires_at != 0 && now() > self.expires_at
    }
}

fn now() -> i64 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    since.map_or(0, |since| since.as_secs() as i64)
}

/// The row of `table` whose `key` is `value`, over or not.
async fn find(pool: &MySqlPool, table: &str, key: &str, value: u32) -> Result<Option<Ban>> {
    let sql = format!(
        "SELECT reason, expires_at, COALESCE((SELECT name FROM players WHERE id = banned_by), '') AS name \
         FROM {table} WHERE {key} = ?"
    );
    let row = sqlx::query(&sql).bind(value).fetch_optional(pool).await?;
    row.map(|row| {
        Ok(Ban {
            reason: row.try_get("reason")?,
            expires_at: row.try_get("expires_at")?,
            banned_by: row.try_get("name")?,
        })
    })
    .transpose()
}

/// A ban that is over goes to the history of the account.
pub async fn of_account(pool: &MySqlPool, account_id: u32) -> Result<Option<Ban>> {
    let Some(ban) = find(pool, "account_bans", "account_id", account_id).await? else {
        return Ok(None);
    };
    if !ban.is_over() {
        return Ok(Some(ban));
    }
    let mut transaction = pool.begin().await?;
    sqlx::query(
        "INSERT INTO account_ban_history (account_id, reason, banned_at, expired_at, banned_by) \
         SELECT account_id, reason, banned_at, expires_at, banned_by FROM account_bans WHERE account_id = ?",
    )
    .bind(account_id)
    .execute(&mut *transaction)
    .await?;
    sqlx::query("DELETE FROM account_bans WHERE account_id = ?")
        .bind(account_id)
        .execute(&mut *transaction)
        .await?;
    transaction.commit().await?;
    Ok(None)
}

pub async fn of_ip(pool: &MySqlPool, ip: u32) -> Result<Option<Ban>> {
    if ip == 0 {
        return Ok(None);
    }
    let Some(ban) = find(pool, "ip_bans", "ip", ip).await? else { return Ok(None) };
    if !ban.is_over() {
        return Ok(Some(ban));
    }
    sqlx::query("DELETE FROM ip_bans WHERE ip = ?").bind(ip).execute(pool).await?;
    Ok(None)
}

pub async fn is_name_locked(pool: &MySqlPool, player_id: u32) -> Result<bool> {
    let row = sqlx::query("SELECT 1 FROM player_namelocks WHERE player_id = ?")
        .bind(player_id)
        .fetch_optional(pool)
        .await?;
    Ok(row.is_some())
}

/// Whether the group of the player has `CannotBeBanned`.
pub async fn is_exempt(pool: &MySqlPool, player_id: u32) -> Result<bool> {
    const CANNOT_BE_BANNED: u64 = 1 << 19;
    let group: i32 =
        sqlx::query_scalar("SELECT group_id FROM players WHERE id = ?").bind(player_id).fetch_one(pool).await?;
    let group = u8::try_from(group).ok().and_then(crate::creatures::player::groups::group);
    Ok(group.is_some_and(|group| group.flags & CANNOT_BE_BANNED != 0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_message_says_until_when_by_whom_and_why() {
        let mut ban = Ban { reason: String::new(), expires_at: 0, banned_by: "Ana".into() };
        assert_eq!(
            ban.message("account"),
            "Your account has been permanently banned by Ana.\n\nReason specified:\n(none)"
        );
        (ban.reason, ban.expires_at) = ("Bot".into(), 86_400);
        let text = ban.message("IP");
        assert!(text.starts_with("Your IP has been banned until 1970-01-02"), "{text}");
        assert!(text.ends_with("by Ana.\n\nReason specified:\nBot"), "{text}");
    }
}
