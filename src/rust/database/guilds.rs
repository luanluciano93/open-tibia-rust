//! Guild management in the database (C++ `IOGuild`).
//!
//! Every change is one transaction: a failure in the middle leaves nothing behind.

use crate::config::world_id;
use anyhow::Result;
use sqlx::{MySql, MySqlPool, Transaction};

pub const LEVEL_MEMBER: u32 = 1;
pub const LEVEL_VICE: u32 = 2;
pub const LEVEL_LEADER: u32 = 3;

type Tx<'a> = Transaction<'a, MySql>;

async fn player_id(tx: &mut Tx<'_>, name: &str) -> Result<Option<i32>> {
    Ok(sqlx::query_scalar("SELECT `id` FROM `players` WHERE `name` = ?").bind(name).fetch_optional(&mut **tx).await?)
}

async fn guild_of(tx: &mut Tx<'_>, player: i32) -> Result<Option<i32>> {
    Ok(sqlx::query_scalar("SELECT `guild_id` FROM `guild_membership` WHERE `player_id` = ?")
        .bind(player)
        .fetch_optional(&mut **tx)
        .await?)
}

async fn rank_of_level(tx: &mut Tx<'_>, guild_id: u32, level: u32) -> Result<Option<i32>> {
    Ok(sqlx::query_scalar("SELECT `id` FROM `guild_ranks` WHERE `guild_id` = ? AND `level` = ? ORDER BY `id` LIMIT 1")
        .bind(guild_id)
        .bind(level)
        .fetch_optional(&mut **tx)
        .await?)
}

/// Level of the rank a member holds in this guild.
async fn member_level(tx: &mut Tx<'_>, guild_id: u32, player: i32) -> Result<Option<i32>> {
    Ok(sqlx::query_scalar(
        "SELECT r.`level` FROM `guild_membership` m JOIN `guild_ranks` r ON r.`id` = m.`rank_id`
         WHERE m.`player_id` = ? AND m.`guild_id` = ?",
    )
    .bind(player)
    .bind(guild_id)
    .fetch_optional(&mut **tx)
    .await?)
}

async fn set_rank(tx: &mut Tx<'_>, guild_id: u32, player: i32, rank: i32) -> Result<()> {
    sqlx::query("UPDATE `guild_membership` SET `rank_id` = ? WHERE `player_id` = ? AND `guild_id` = ?")
        .bind(rank)
        .bind(player)
        .bind(guild_id)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

async fn add_member(tx: &mut Tx<'_>, guild_id: u32, player: i32, rank: i32) -> Result<()> {
    sqlx::query("INSERT INTO `guild_membership` (`player_id`, `guild_id`, `rank_id`, `nick`) VALUES (?, ?, ?, '')")
        .bind(player)
        .bind(guild_id)
        .bind(rank)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

pub async fn disband(pool: &MySqlPool, guild_id: u32) -> Result<()> {
    let mut tx = pool.begin().await?;
    for query in [
        "DELETE FROM `guild_membership` WHERE `guild_id` = ?",
        "DELETE FROM `guild_ranks` WHERE `guild_id` = ?",
        "DELETE FROM `guild_invites` WHERE `guild_id` = ?",
        "DELETE FROM `guilds` WHERE `id` = ?",
    ] {
        sqlx::query(query).bind(guild_id).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}

pub async fn invite(pool: &MySqlPool, guild_id: u32, name: &str) -> Result<bool> {
    let mut tx = pool.begin().await?;
    let Some(player) = player_id(&mut tx, name).await? else { return Ok(false) };
    if guild_of(&mut tx, player).await?.is_some() {
        return Ok(false);
    }
    let added = sqlx::query("INSERT IGNORE INTO `guild_invites` (`player_id`, `guild_id`, `date`) VALUES (?, ?, UNIX_TIMESTAMP())")
        .bind(player)
        .bind(guild_id)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    tx.commit().await?;
    Ok(added > 0)
}

pub async fn remove_member(pool: &MySqlPool, guild_id: u32, name: &str) -> Result<bool> {
    let mut tx = pool.begin().await?;
    let Some(player) = player_id(&mut tx, name).await? else { return Ok(false) };
    sqlx::query("DELETE FROM `guild_membership` WHERE `player_id` = ? AND `guild_id` = ?")
        .bind(player)
        .bind(guild_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(true)
}

/// Leadership only changes hands with `pass_leadership`.
pub async fn promote(pool: &MySqlPool, guild_id: u32, name: &str) -> Result<bool> {
    change_level(pool, guild_id, name, 1).await
}

pub async fn demote(pool: &MySqlPool, guild_id: u32, name: &str) -> Result<bool> {
    change_level(pool, guild_id, name, -1).await
}

async fn change_level(pool: &MySqlPool, guild_id: u32, name: &str, step: i32) -> Result<bool> {
    let mut tx = pool.begin().await?;
    let Some(player) = player_id(&mut tx, name).await? else { return Ok(false) };
    let Some(level) = member_level(&mut tx, guild_id, player).await? else { return Ok(false) };
    let wanted = level.saturating_add(step);
    if wanted < LEVEL_MEMBER as i32 || (step > 0 && wanted >= LEVEL_LEADER as i32) {
        return Ok(false);
    }
    let Some(rank) = rank_of_level(&mut tx, guild_id, wanted as u32).await? else { return Ok(false) };
    set_rank(&mut tx, guild_id, player, rank).await?;
    tx.commit().await?;
    Ok(true)
}

pub async fn pass_leadership(pool: &MySqlPool, guild_id: u32, name: &str) -> Result<bool> {
    let mut tx = pool.begin().await?;
    let Some(player) = player_id(&mut tx, name).await? else { return Ok(false) };
    if member_level(&mut tx, guild_id, player).await?.is_none() {
        return Ok(false);
    }
    let Some(leader_rank) = rank_of_level(&mut tx, guild_id, LEVEL_LEADER).await? else { return Ok(false) };
    let Some(vice_rank) = rank_of_level(&mut tx, guild_id, LEVEL_VICE).await? else { return Ok(false) };
    let leader: Option<i32> =
        sqlx::query_scalar("SELECT `player_id` FROM `guild_membership` WHERE `guild_id` = ? AND `rank_id` = ? LIMIT 1")
            .bind(guild_id)
            .bind(leader_rank)
            .fetch_optional(&mut *tx)
            .await?;
    let Some(leader) = leader else { return Ok(false) };
    set_rank(&mut tx, guild_id, leader, vice_rank).await?;
    set_rank(&mut tx, guild_id, player, leader_rank).await?;
    sqlx::query("UPDATE `guilds` SET `ownerid` = ? WHERE `id` = ?")
        .bind(player)
        .bind(guild_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(true)
}

pub async fn set_nick(pool: &MySqlPool, guild_id: u32, name: &str, nick: &str) -> Result<()> {
    sqlx::query(
        "UPDATE `guild_membership` SET `nick` = ?
         WHERE `player_id` = (SELECT `id` FROM `players` WHERE `name` = ?) AND `guild_id` = ?",
    )
    .bind(nick)
    .bind(name)
    .bind(guild_id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn set_rank_name(pool: &MySqlPool, guild_id: u32, level: u32, rank_name: &str) -> Result<()> {
    sqlx::query("UPDATE `guild_ranks` SET `name` = ? WHERE `guild_id` = ? AND `level` = ?")
        .bind(rank_name)
        .bind(guild_id)
        .bind(level)
        .execute(pool)
        .await?;
    Ok(())
}

/// `None` when the name is taken, or the leader does not exist or has a guild.
pub async fn create(pool: &MySqlPool, name: &str, leader: &str) -> Result<Option<u32>> {
    let mut tx = pool.begin().await?;
    let taken: Option<i32> =
        sqlx::query_scalar("SELECT `id` FROM `guilds` WHERE `name` = ?").bind(name).fetch_optional(&mut *tx).await?;
    if taken.is_some() {
        return Ok(None);
    }
    let Some(player) = player_id(&mut tx, leader).await? else { return Ok(None) };
    if guild_of(&mut tx, player).await?.is_some() {
        return Ok(None);
    }
    let guild_id = sqlx::query(
        "INSERT INTO `guilds` (`name`, `ownerid`, `creationdata`, `balance`, `motd`, `world_id`)
         VALUES (?, ?, UNIX_TIMESTAMP(), 0, '', ?)",
    )
    .bind(name)
    .bind(player)
    .bind(world_id())
    .execute(&mut *tx)
    .await?
    .last_insert_id() as u32;
    // The trigger of the schema already creates the three ranks; databases of
    // other origins may not have it.
    for (rank_name, level) in [("Leader", LEVEL_LEADER), ("Vice-Leader", LEVEL_VICE), ("Member", LEVEL_MEMBER)] {
        if rank_of_level(&mut tx, guild_id, level).await?.is_none() {
            sqlx::query("INSERT INTO `guild_ranks` (`guild_id`, `name`, `level`) VALUES (?, ?, ?)")
                .bind(guild_id)
                .bind(rank_name)
                .bind(level)
                .execute(&mut *tx)
                .await?;
        }
    }
    let Some(rank) = rank_of_level(&mut tx, guild_id, LEVEL_LEADER).await? else { return Ok(None) };
    add_member(&mut tx, guild_id, player, rank).await?;
    tx.commit().await?;
    Ok(Some(guild_id))
}

/// Consumes the invitation. Returns the guild joined.
pub async fn join(pool: &MySqlPool, name: &str, player_name: &str) -> Result<Option<u32>> {
    let mut tx = pool.begin().await?;
    let guild: Option<i32> = sqlx::query_scalar("SELECT `id` FROM `guilds` WHERE `name` = ? AND `world_id` = ?")
        .bind(name)
        .bind(world_id())
        .fetch_optional(&mut *tx)
        .await?;
    let Some(guild_id) = guild.map(|id| id as u32) else { return Ok(None) };
    let Some(player) = player_id(&mut tx, player_name).await? else { return Ok(None) };
    if guild_of(&mut tx, player).await?.is_some() {
        return Ok(None);
    }
    let Some(rank) = rank_of_level(&mut tx, guild_id, LEVEL_MEMBER).await? else { return Ok(None) };
    let invites = sqlx::query("DELETE FROM `guild_invites` WHERE `player_id` = ? AND `guild_id` = ?")
        .bind(player)
        .bind(guild_id)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    if invites == 0 {
        return Ok(None);
    }
    add_member(&mut tx, guild_id, player, rank).await?;
    tx.commit().await?;
    Ok(Some(guild_id))
}
