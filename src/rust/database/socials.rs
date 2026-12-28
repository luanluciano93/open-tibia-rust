//! Friends, invitations and blocks between accounts (`account_socials`).
//!
//! C++ side: `server/network/protocol/protocolgame_socials.cpp`. One row holds
//! both directions of a pair of accounts, the smaller id first.

use anyhow::Result;
use sqlx::mysql::MySqlRow;
use sqlx::{MySqlExecutor, MySqlPool, Row};

const MAX_ENTRIES: i64 = 100;

const CHARACTER_COLUMNS: &str = "p.id, p.account_id, p.name, w.name AS world_name, p.vocation, \
    p.level, p.lastlogin, p.looktype, p.lookhead, p.lookbody, p.looklegs, p.lookfeet, p.lookaddons";

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SocialCharacter {
    pub id: u32,
    pub account: u32,
    pub name: String,
    pub world: String,
    pub vocation: u8,
    pub level: u16,
    pub last_login: u32,
    /// Look type, head, body, legs, feet and addons.
    pub outfit: (u16, [u8; 5]),
}

/// What one side of the pair decided.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Side {
    /// Group the side put the friend in, 0 when they are not friends.
    pub group: u8,
    pub blocked: bool,
    pub block_date: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Relation {
    low_account: u32,
    high_account: u32,
    pub inviter: u32,
    pub inviter_character: u32,
    pub invite_date: u32,
    low: Side,
    high: Side,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SocialEntry {
    /// The highest character of the other account.
    pub character: SocialCharacter,
    pub relation: Relation,
    pub inviter_name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Invite { character: u32 },
    Accept { group: u8 },
    Decline,
    Cancel,
    Block,
    Unblock,
    SetGroup { group: u8 },
}

impl Relation {
    pub fn new(first: u32, second: u32) -> Self {
        Self {
            low_account: first.min(second),
            high_account: first.max(second),
            ..Self::default()
        }
    }

    pub fn side(&self, account: u32) -> &Side {
        if account == self.low_account { &self.low } else { &self.high }
    }

    fn side_mut(&mut self, account: u32) -> &mut Side {
        if account == self.low_account { &mut self.low } else { &mut self.high }
    }

    pub fn friends(&self) -> bool {
        self.low.group != 0 && self.high.group != 0
    }

    pub fn is_empty(&self) -> bool {
        self.inviter == 0 && !self.friends() && !self.low.blocked && !self.high.blocked
    }

    fn clear_invitation(&mut self) {
        (self.inviter, self.inviter_character, self.invite_date) = (0, 0, 0);
    }

    fn end_friendship(&mut self) {
        (self.low.group, self.high.group) = (0, 0);
    }

    /// Applies a change asked by `account`. `None` when the rules refuse it.
    /// `has_room` is whether each of the two lists still takes an entry.
    fn apply(
        &mut self,
        change: Change,
        account: u32,
        has_room: (bool, bool),
        now: u32,
    ) -> Option<()> {
        let other = if account == self.low_account { self.high_account } else { self.low_account };
        let allowed = match change {
            Change::Invite { .. } => self.is_empty() && has_room.0 && has_room.1,
            Change::Accept { group } => {
                self.inviter == other
                    && (1..=3).contains(&group)
                    && !self.low.blocked
                    && !self.high.blocked
            }
            Change::Decline => self.inviter == other,
            Change::Cancel => self.inviter == account,
            Change::Block => {
                self.inviter != 0
                    || self.friends()
                    || self.side(account).blocked
                    || has_room.0
            }
            Change::Unblock => self.side(account).blocked,
            Change::SetGroup { group } => self.friends() && group <= 3,
        };
        if !allowed {
            return None;
        }
        match change {
            Change::Invite { character } => {
                (self.inviter, self.inviter_character, self.invite_date) = (account, character, now);
            }
            Change::Accept { group } => {
                self.clear_invitation();
                self.side_mut(account).group = group;
                self.side_mut(other).group = 2;
            }
            Change::Decline | Change::Cancel => self.clear_invitation(),
            Change::Block => {
                let side = self.side_mut(account);
                if !side.blocked {
                    (side.blocked, side.block_date) = (true, now);
                }
                self.clear_invitation();
                self.end_friendship();
            }
            Change::Unblock => {
                let side = self.side_mut(account);
                (side.blocked, side.block_date) = (false, 0);
            }
            Change::SetGroup { group: 0 } => self.end_friendship(),
            Change::SetGroup { group } => self.side_mut(account).group = group,
        }
        Some(())
    }

    fn read(row: &MySqlRow) -> Result<Self> {
        let side = |group, blocked, date| -> Result<Side> {
            Ok(Side {
                group: row.try_get(group)?,
                blocked: row.try_get::<u8, _>(blocked)? != 0,
                block_date: row.try_get(date)?,
            })
        };
        Ok(Self {
            low_account: row.try_get("low_account")?,
            high_account: row.try_get("high_account")?,
            inviter: row.try_get("inviter")?,
            inviter_character: row.try_get("inviter_character")?,
            invite_date: row.try_get("invite_date")?,
            low: side("low_group", "low_blocked", "low_block_date")?,
            high: side("high_group", "high_blocked", "high_block_date")?,
        })
    }
}

fn read_character(row: &MySqlRow) -> Result<SocialCharacter> {
    let number = |column: &str| -> i64 {
        row.try_get::<i64, _>(column)
            .or_else(|_| row.try_get::<u64, _>(column).map(|value| value as i64))
            .unwrap_or_default()
    };
    Ok(SocialCharacter {
        id: number("id") as u32,
        account: number("account_id") as u32,
        name: row.try_get("name")?,
        world: row.try_get::<Option<String>, _>("world_name")?.unwrap_or_default(),
        vocation: number("vocation") as u8,
        level: number("level").clamp(0, i64::from(u16::MAX)) as u16,
        last_login: number("lastlogin") as u32,
        outfit: (
            number("looktype") as u16,
            ["lookhead", "lookbody", "looklegs", "lookfeet", "lookaddons"]
                .map(|column| number(column) as u8),
        ),
    })
}

pub async fn find_character(pool: &MySqlPool, name: &str) -> Result<Option<SocialCharacter>> {
    if name.is_empty() || name.len() > 32 {
        return Ok(None);
    }
    sqlx::query(&format!(
        "SELECT {CHARACTER_COLUMNS} FROM players p LEFT JOIN worlds w ON w.id = p.world_id
         WHERE p.name = ? AND p.deletion = 0 LIMIT 1"
    ))
    .bind(name)
    .fetch_optional(pool)
    .await?
    .as_ref()
    .map(read_character)
    .transpose()
}

/// Characters of an account, the highest level first.
pub async fn account_characters(
    pool: &MySqlPool,
    account: u32,
    limit: u32,
) -> Result<Vec<SocialCharacter>> {
    sqlx::query(&format!(
        "SELECT {CHARACTER_COLUMNS} FROM players p LEFT JOIN worlds w ON w.id = p.world_id
         WHERE p.account_id = ? AND p.deletion = 0 ORDER BY p.level DESC, p.id LIMIT ?"
    ))
    .bind(account)
    .bind(limit)
    .fetch_all(pool)
    .await?
    .iter()
    .map(read_character)
    .collect()
}

pub async fn relation<'c>(
    executor: impl MySqlExecutor<'c>,
    first: u32,
    second: u32,
) -> Result<Relation> {
    let empty = Relation::new(first, second);
    let row = sqlx::query("SELECT * FROM account_socials WHERE low_account = ? AND high_account = ?")
        .bind(empty.low_account)
        .bind(empty.high_account)
        .fetch_optional(executor)
        .await?;
    row.as_ref().map_or(Ok(empty), Relation::read)
}

/// Everything the account sees in its friends, invitations and blocks.
pub async fn entries(pool: &MySqlPool, account: u32) -> Result<Vec<SocialEntry>> {
    sqlx::query(&format!(
        "SELECT {CHARACTER_COLUMNS}, s.*, COALESCE(sender.name, '') AS inviter_name
         FROM account_socials s
         JOIN players p ON p.id = (
             SELECT c.id FROM players c
             WHERE c.account_id = IF(s.low_account = ?, s.high_account, s.low_account)
               AND c.deletion = 0 ORDER BY c.level DESC, c.id LIMIT 1)
         LEFT JOIN worlds w ON w.id = p.world_id
         LEFT JOIN players sender ON sender.id = s.inviter_character AND sender.account_id = s.inviter
         WHERE (s.low_account = ? AND (s.inviter <> 0 OR s.low_group <> 0 OR s.low_blocked = 1))
            OR (s.high_account = ? AND (s.inviter <> 0 OR s.high_group <> 0 OR s.high_blocked = 1))
         ORDER BY p.name LIMIT ?"
    ))
    .bind(account)
    .bind(account)
    .bind(account)
    .bind(MAX_ENTRIES)
    .fetch_all(pool)
    .await?
    .iter()
    .map(|row| {
        Ok(SocialEntry {
            character: read_character(row)?,
            relation: Relation::read(row)?,
            inviter_name: row.try_get("inviter_name")?,
        })
    })
    .collect()
}

async fn has_room<'c>(executor: impl MySqlExecutor<'c>, account: u32) -> Result<bool> {
    let total: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM account_socials
         WHERE (low_account = ? AND (inviter <> 0 OR low_group <> 0 OR low_blocked = 1))
            OR (high_account = ? AND (inviter <> 0 OR high_group <> 0 OR high_blocked = 1))",
    )
    .bind(account)
    .bind(account)
    .fetch_one(executor)
    .await?;
    Ok(total < MAX_ENTRIES)
}

/// `false` when the rules refuse the change or the other account does not exist.
pub async fn change(
    pool: &MySqlPool,
    change: Change,
    account: u32,
    other: u32,
    now: u32,
) -> Result<bool> {
    if other == 0 || other == account {
        return Ok(false);
    }
    let mut transaction = pool.begin().await?;
    // Holds every change to either account, also from another world.
    let accounts = sqlx::query("SELECT id FROM accounts WHERE id IN (?, ?) ORDER BY id FOR UPDATE")
        .bind(account)
        .bind(other)
        .fetch_all(&mut *transaction)
        .await?;
    if accounts.len() != 2 {
        return Ok(false);
    }

    let mut relation = relation(&mut *transaction, account, other).await?;
    let room = (
        has_room(&mut *transaction, account).await?,
        has_room(&mut *transaction, other).await?,
    );
    if relation.apply(change, account, room, now).is_none() {
        return Ok(false);
    }

    if relation.is_empty() {
        sqlx::query("DELETE FROM account_socials WHERE low_account = ? AND high_account = ?")
            .bind(relation.low_account)
            .bind(relation.high_account)
            .execute(&mut *transaction)
            .await?;
    } else {
        sqlx::query(
            "REPLACE INTO account_socials (low_account, high_account, inviter, inviter_character,
                 invite_date, low_block_date, high_block_date, low_group, high_group,
                 low_blocked, high_blocked)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(relation.low_account)
        .bind(relation.high_account)
        .bind(relation.inviter)
        .bind(relation.inviter_character)
        .bind(relation.invite_date)
        .bind(relation.low.block_date)
        .bind(relation.high.block_date)
        .bind(relation.low.group)
        .bind(relation.high.group)
        .bind(relation.low.blocked)
        .bind(relation.high.blocked)
        .execute(&mut *transaction)
        .await?;
    }
    transaction.commit().await?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOM: (bool, bool) = (true, true);

    fn step(relation: &mut Relation, change: Change, account: u32) -> bool {
        relation.apply(change, account, ROOM, 1000).is_some()
    }

    #[test]
    fn an_invitation_becomes_a_friendship() {
        let mut relation = Relation::new(9, 4);
        assert!(step(&mut relation, Change::Invite { character: 70 }, 9));
        assert!(!step(&mut relation, Change::Invite { character: 71 }, 4), "already invited");
        assert!(!step(&mut relation, Change::Accept { group: 1 }, 9), "own invitation");
        assert!(!step(&mut relation, Change::Accept { group: 0 }, 4));
        assert!(step(&mut relation, Change::Accept { group: 3 }, 4));
        assert!(relation.friends() && relation.inviter == 0);
        assert_eq!((relation.side(4).group, relation.side(9).group), (3, 2));
        assert!(!step(&mut relation, Change::SetGroup { group: 4 }, 9));
        assert!(step(&mut relation, Change::SetGroup { group: 1 }, 9));
        assert_eq!(relation.side(9).group, 1);
        assert!(step(&mut relation, Change::SetGroup { group: 0 }, 9));
        assert!(relation.is_empty());
    }

    #[test]
    fn only_the_right_side_closes_an_invitation() {
        let mut relation = Relation::new(4, 9);
        step(&mut relation, Change::Invite { character: 70 }, 4);
        assert!(!step(&mut relation, Change::Decline, 4));
        assert!(!step(&mut relation, Change::Cancel, 9));
        assert!(step(&mut relation.clone(), Change::Decline, 9));
        assert!(step(&mut relation, Change::Cancel, 4));
        assert!(relation.is_empty());
    }

    #[test]
    fn a_block_ends_everything_and_is_personal() {
        let mut relation = Relation::new(4, 9);
        step(&mut relation, Change::Invite { character: 70 }, 4);
        assert!(step(&mut relation, Change::Block, 9));
        assert_eq!((relation.inviter, relation.side(9).block_date), (0, 1000));
        assert!(!relation.side(4).blocked);
        assert!(!step(&mut relation, Change::Invite { character: 70 }, 4));
        assert!(!step(&mut relation, Change::Unblock, 4));
        assert!(step(&mut relation, Change::Unblock, 9));
        assert!(relation.is_empty());
    }

    #[test]
    fn a_full_list_takes_nobody_new() {
        let mut relation = Relation::new(4, 9);
        assert!(relation.apply(Change::Invite { character: 1 }, 4, (true, false), 0).is_none());
        assert!(relation.apply(Change::Block, 4, (false, true), 0).is_none());
        assert!(relation.apply(Change::Block, 4, (true, false), 0).is_some());
    }
}
