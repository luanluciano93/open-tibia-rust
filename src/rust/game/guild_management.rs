//! Guild management from the scripts (`Game.createGuild`, `Game.promotePlayer`...).
//!
//! C++ side: `Game::*Guild*`, on top of `IOGuild`. The database decides; the guild
//! in memory is then read again, and the players online follow it.

use crate::database::{guilds, queries};
use crate::game::game::GameWorld;
use crate::utils::definitions::CreatureId;
use anyhow::Result;
use sqlx::MySqlPool;
use std::future::Future;
use tracing::error;

/// Runs a change and logs what failed. `None` without a database.
fn run<T, F>(what: &str, change: impl FnOnce(&'static MySqlPool) -> F) -> Option<T>
where
    F: Future<Output = Result<T>>,
{
    let (pool, handle) = GameWorld::db_context()?;
    handle.block_on(change(pool)).inspect_err(|e| error!("Guild: failed to {what}: {e:?}")).ok()
}

/// Reads a guild again after a change.
fn refresh(world: &mut GameWorld, guild_id: u32) {
    let Some(Some(mut guild)) = run("read the guild", |pool| queries::load_guild_state(pool, guild_id)) else { return };
    if let Some(old) = world.guild_system.get(guild_id) {
        // The balance in memory is ahead of the one in the database.
        guild.bank_balance = old.bank_balance;
        guild.members_online = old.members_online.clone();
    }
    world.guild_system.guilds.insert(guild_id, guild);
    sync_online_members(world, guild_id);
}

/// Rank and nick of the players online, as the guild in memory has them.
fn sync_online_members(world: &mut GameWorld, guild_id: u32) {
    let Some(guild) = world.guild_system.get(guild_id) else { return };
    let known: Vec<_> = guild
        .members
        .iter()
        .map(|member| (member.player_id, guild.get_rank_by_id(member.rank_id).map(|r| r.level), member.nick.clone()))
        .collect();
    for (player_id, level, nick) in known {
        let Some(player) = world.players.get_mut(&player_id).filter(|p| p.guild_id == Some(guild_id)) else { continue };
        if level.is_some() {
            player.guild_rank = level;
        }
        player.guild_nick = nick;
    }
}

/// `Player::setGuild(nullptr)`.
fn clear_guild(world: &mut GameWorld, player_id: CreatureId, guild_id: u32) {
    let Some(player) = world.players.get_mut(&player_id).filter(|p| p.guild_id == Some(guild_id)) else { return };
    player.guild_id = None;
    player.guild_rank = None;
    player.guild_nick.clear();
    if let Some(creature) = world.creatures.get_mut(&player_id) {
        creature.guild_id = None;
        creature.guild_emblem = 0;
    }
    if let Some(guild) = world.guild_system.get_mut(guild_id) {
        guild.set_member_offline(player_id);
    }
    if let Some(channel) = world.channels.get_mut(&crate::game::chat_constants::CHANNEL_GUILD) {
        channel.remove(&player_id);
    }
}

fn online_player(world: &GameWorld, name: &str) -> Option<CreatureId> {
    world.players.keys().copied().find(|id| world.creatures.get(id).is_some_and(|c| c.name.eq_ignore_ascii_case(name)))
}

pub fn set_motd(world: &mut GameWorld, guild_id: u32, motd: &str) {
    if guild_id != 0 && run("save the message", |pool| queries::update_guild_motd(pool, guild_id, motd)).is_some() {
        world.guild_system.set_motd(guild_id, motd.to_string());
    }
}

/// Unlike C++, where they keep a guild that no longer exists until they log out,
/// the members online leave it at once.
pub fn disband(world: &mut GameWorld, guild_id: u32) {
    if guild_id == 0 || run("disband", |pool| guilds::disband(pool, guild_id)).is_none() {
        return;
    }
    let members: Vec<_> =
        world.players.iter().filter(|(_, p)| p.guild_id == Some(guild_id)).map(|(id, _)| *id).collect();
    for player_id in members {
        clear_guild(world, player_id, guild_id);
    }
    world.guild_system.disband_guild(guild_id);
}

pub fn invite(guild_id: u32, name: &str) {
    if guild_id != 0 && !name.is_empty() {
        run("invite", |pool| guilds::invite(pool, guild_id, name));
    }
}

pub fn remove_player(world: &mut GameWorld, guild_id: u32, name: &str) -> bool {
    if guild_id == 0
        || name.is_empty()
        || run("remove a member", |pool| guilds::remove_member(pool, guild_id, name)) != Some(true)
    {
        return false;
    }
    if let Some(player_id) = online_player(world, name) {
        clear_guild(world, player_id, guild_id);
    }
    refresh(world, guild_id);
    true
}

pub fn promote(world: &mut GameWorld, guild_id: u32, name: &str) -> bool {
    if guild_id == 0 || name.is_empty() {
        return false;
    }
    let changed = run("promote", |pool| guilds::promote(pool, guild_id, name)) == Some(true);
    if changed {
        refresh(world, guild_id);
    }
    changed
}

pub fn demote(world: &mut GameWorld, guild_id: u32, name: &str) -> bool {
    if guild_id == 0 || name.is_empty() {
        return false;
    }
    let changed = run("demote", |pool| guilds::demote(pool, guild_id, name)) == Some(true);
    if changed {
        refresh(world, guild_id);
    }
    changed
}

pub fn pass_leadership(world: &mut GameWorld, guild_id: u32, name: &str) -> bool {
    if guild_id == 0 || name.is_empty() {
        return false;
    }
    let changed = run("pass the leadership", |pool| guilds::pass_leadership(pool, guild_id, name)) == Some(true);
    if changed {
        refresh(world, guild_id);
    }
    changed
}

pub fn set_nick(world: &mut GameWorld, guild_id: u32, name: &str, nick: &str) {
    if guild_id != 0
        && !name.is_empty()
        && run("set the nick", |pool| guilds::set_nick(pool, guild_id, name, nick)).is_some()
    {
        refresh(world, guild_id);
    }
}

pub fn set_rank_name(world: &mut GameWorld, guild_id: u32, level: u32, name: &str) {
    if guild_id != 0
        && !name.is_empty()
        && run("rename a rank", |pool| guilds::set_rank_name(pool, guild_id, level, name)).is_some()
    {
        refresh(world, guild_id);
    }
}

/// As in C++, the leader only enters the new guild at the next login.
pub fn create(world: &mut GameWorld, name: &str, leader: &str) -> u32 {
    if name.is_empty() || leader.is_empty() {
        return 0;
    }
    let Some(Some(guild_id)) = run("create", |pool| guilds::create(pool, name, leader)) else { return 0 };
    refresh(world, guild_id);
    guild_id
}

/// As in C++, the player only enters the guild at the next login.
pub fn join(world: &mut GameWorld, name: &str, player: &str) -> bool {
    if name.is_empty() || player.is_empty() {
        return false;
    }
    let Some(Some(guild_id)) = run("join", |pool| guilds::join(pool, name, player)) else { return false };
    refresh(world, guild_id);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::guild_system::{Guild, GuildMember, GuildRank};

    fn world_with_member(rank_id: u32) -> GameWorld {
        let mut world = GameWorld::new(tokio::sync::mpsc::unbounded_channel().1);
        let mut player = crate::creatures::player::player::Player::new(1, 1);
        player.guild_id = Some(7);
        player.guild_rank = Some(1);
        world.players.insert(1, player);
        let guild = Guild {
            id: 7,
            name: "Test".into(),
            owner_id: 2,
            motd: String::new(),
            ranks: vec![
                GuildRank { id: 41, name: "Vice".into(), level: 2 },
                GuildRank { id: 42, name: "Member".into(), level: 1 },
            ],
            members: vec![GuildMember { player_id: 1, name: "Ana".into(), rank_id, nick: "x".into() }],
            bank_balance: 0,
            members_online: vec![1],
            active_wars: Vec::new(),
            member_count_total: 1,
        };
        world.guild_system.guilds.insert(7, guild);
        world
    }

    #[test]
    fn players_online_follow_the_guild() {
        let mut world = world_with_member(41);
        sync_online_members(&mut world, 7);
        assert_eq!((world.players[&1].guild_rank, world.players[&1].guild_nick.as_str()), (Some(2), "x"));

        clear_guild(&mut world, 1, 7);
        assert_eq!((world.players[&1].guild_id, world.players[&1].guild_rank), (None, None));
        assert!(world.guild_system.get_online_members(7).is_empty());
    }
}
