//! C++ `Game::setGameState`: who may enter, and closing the server. Also what the
//! operating system asks of a running server, and the record of players online.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering};

use mlua::prelude::*;
use tokio::sync::Notify;

use crate::creatures::player::groups::group;
use crate::game::game::GameWorld;
use crate::lua::event_dispatch::{dispatch_global_event, dispatch_global_event_with};
use crate::lua::world_bridge::with_world_mut;
use crate::server::protocol::status::{self, OnlinePlayer, Snapshot};
use crate::utils::definitions::CreatureId;

const NORMAL: u8 = 2;
const CLOSED: u8 = 3;
const SHUTDOWN: u8 = 4;
const CLOSING: u8 = 5;
const MAINTAIN: u8 = 6;
/// Flag of the groups.
const CAN_ALWAYS_LOGIN: u64 = 1 << 16;

/// The world only takes connections once it is loaded.
static STATE: AtomicU8 = AtomicU8::new(NORMAL);
static SHUTDOWN_REQUESTED: Notify = Notify::const_new();
/// `SIGUSR1` and `SIGHUP`, answered by the tick loop.
static SAVE_REQUESTED: AtomicBool = AtomicBool::new(false);
static RELOAD_REQUESTED: AtomicBool = AtomicBool::new(false);
static PLAYERS_RECORD: AtomicU32 = AtomicU32::new(0);

pub fn current() -> u8 {
    STATE.load(Ordering::Relaxed)
}

/// With `toggleMaintainMode` the server starts with the door closed.
pub fn open() {
    if crate::config::get_boolean("toggleMaintainMode") {
        STATE.store(CLOSED, Ordering::Relaxed);
        tracing::warn!("Started in maintain mode: only the staff may enter");
    }
}

/// Returns when the server has to close: Ctrl+C, `SIGTERM` (what `docker stop` and
/// systemd send) or a script.
pub async fn closed() {
    tokio::select! {
        result = tokio::signal::ctrl_c() => {
            if let Err(e) = result {
                tracing::error!("Ctrl+C is not handled: {e}");
                shutdown_requested().await;
            }
        }
        () = terminated() => {}
        () = shutdown_requested() => {}
    }
}

#[cfg(unix)]
async fn terminated() {
    use tokio::signal::unix::{signal, SignalKind};
    match signal(SignalKind::terminate()) {
        Ok(mut signal) => {
            signal.recv().await;
        }
        Err(e) => {
            tracing::error!("SIGTERM is not handled: {e}");
            std::future::pending::<()>().await;
        }
    }
}

#[cfg(not(unix))]
async fn terminated() {
    std::future::pending::<()>().await;
}

/// `SIGUSR1` saves the game and `SIGHUP` reloads what can be.
#[cfg(unix)]
pub async fn listen_to_requests() {
    use tokio::signal::unix::{signal, SignalKind};
    let signals = (signal(SignalKind::user_defined1()), signal(SignalKind::hangup()));
    let (Ok(mut save), Ok(mut reload)) = signals else {
        tracing::error!("SIGUSR1 and SIGHUP are not handled");
        return;
    };
    loop {
        tokio::select! {
            Some(()) = save.recv() => SAVE_REQUESTED.store(true, Ordering::Relaxed),
            Some(()) = reload.recv() => RELOAD_REQUESTED.store(true, Ordering::Relaxed),
            else => return,
        }
    }
}

#[cfg(not(unix))]
pub async fn listen_to_requests() {}

/// The most players there have been, as the database has it.
pub fn set_record(record: u32) {
    PLAYERS_RECORD.store(record, Ordering::Relaxed);
}

/// Signals, the record of players and what the status protocol answers.
pub fn once_a_second(world: &mut GameWorld) {
    let lua = world.lua.as_ref().map(|lua| lua.0.clone());
    if SAVE_REQUESTED.swap(false, Ordering::Relaxed) {
        if let Some(lua) = &lua {
            dispatch_global_event(lua, "save");
        }
        world.save_in_background("SIGUSR1");
    }
    if RELOAD_REQUESTED.swap(false, Ordering::Relaxed) {
        if let Some(lua) = &lua {
            crate::lua::reload::reload_all(lua);
        }
    }
    let players: Vec<OnlinePlayer> = world
        .players
        .iter()
        .filter(|(_, player)| player.online)
        .filter_map(|(id, player)| {
            Some(OnlinePlayer {
                name: world.creatures.get(id)?.name.clone(),
                level: player.level as u32,
                ip: player.last_ip,
                idle_ms: player.idle_time_ms,
            })
        })
        .collect();
    check_record(lua.as_ref(), players.len() as u32);
    status::update(Snapshot {
        players,
        record: PLAYERS_RECORD.load(Ordering::Relaxed),
        monsters: world.monsters.len(),
        npcs: world.npcs.len(),
        map_size: world.map.read().dimensions(),
    });
}

/// C++ `Game::checkPlayersRecord`.
fn check_record(lua: Option<&Lua>, online: u32) {
    let before = PLAYERS_RECORD.fetch_max(online, Ordering::Relaxed);
    if online <= before {
        return;
    }
    if let Some(lua) = lua {
        dispatch_global_event_with(lua, "record", (online, before));
    }
    let Some((pool, handle)) = GameWorld::db_context() else { return };
    handle.spawn(async move {
        if let Err(e) = crate::database::queries::save_players_record(pool, online).await {
            tracing::error!("The record of {online} players was not saved: {e:#}");
        }
    });
}

/// Returns when a script shuts the server down.
pub async fn shutdown_requested() {
    SHUTDOWN_REQUESTED.notified().await;
}

/// Change the state from a script, with the world free.
pub fn set(lua: &Lua, state: u8) {
    let before = current();
    // A shutdown cannot be stopped.
    if before == SHUTDOWN || before == state {
        return;
    }
    STATE.store(state, Ordering::Relaxed);
    tracing::info!("Game state: {state}");
    if state == CLOSED || state == SHUTDOWN {
        dispatch_global_event(lua, "save");
        with_world_mut(|world| close(world, state));
    }
    if state == SHUTDOWN {
        // The tick loop runs the shutdown events and saves.
        SHUTDOWN_REQUESTED.notify_one();
    }
}

/// Everybody leaves, which saves them; when closed, staff stays.
fn close(world: &mut GameWorld, state: u8) {
    let stays = |flags: u64| state == CLOSED && flags & CAN_ALWAYS_LOGIN != 0;
    let players: Vec<(CreatureId, bool)> =
        world.players.iter().map(|(id, player)| (*id, stays(player.group_flags))).collect();
    for (id, stays) in players {
        if stays {
            world.save_player_now(id);
        } else {
            world.remove_player(id);
        }
    }
    if state == CLOSED {
        crate::game::tick::persist_house_tile_store(world, "server closed");
    }
}

/// Why a character of the group may not enter now.
pub fn refusal(group_id: u8) -> Option<String> {
    refusal_in(current(), group(group_id).map_or(0, |group| group.flags))
}

fn refusal_in(state: u8, flags: u64) -> Option<String> {
    let always = flags & CAN_ALWAYS_LOGIN != 0;
    let message = match state {
        SHUTDOWN => "The game is just going down.".to_string(),
        MAINTAIN => "Gameworld is under maintenance. Please re-connect in a while.".to_string(),
        CLOSING if !always => "The game is just going down.\nPlease try again later.".to_string(),
        CLOSED if !always => {
            let configured = crate::config::get_string("maintainModeMessage");
            if configured.is_empty() {
                "Server is currently closed.\nPlease try again later.".to_string()
            } else {
                configured
            }
        }
        _ => return None,
    };
    Some(message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::creature::Creature;
    use crate::enums::creature::CreatureType;
    use crate::creatures::player::player::Player;
    use crate::game::game::WorldToPlayerMessage;

    #[test]
    fn a_new_record_reaches_the_scripts_once() {
        let lua = crate::lua::create_lua_state().unwrap();
        lua.load("seen = {}; local e = GlobalEvent('r'); e:onRecord(function(now, old) table.insert(seen, now .. '/' .. old) end); e:register()")
            .exec()
            .unwrap();
        set_record(5);
        for online in [4, 5, 7, 6, 7] {
            check_record(Some(&lua), online);
        }
        assert_eq!(lua.load("return table.concat(seen, ' ')").eval::<String>().unwrap(), "7/5");
    }

    #[test]
    fn a_closed_server_keeps_only_who_may_always_login() {
        assert_eq!(refusal_in(NORMAL, 0), None);
        assert!(refusal_in(CLOSED, 0).is_some() && refusal_in(CLOSING, 0).is_some());
        assert_eq!(refusal_in(CLOSED, CAN_ALWAYS_LOGIN), None);
        assert!(refusal_in(MAINTAIN, CAN_ALWAYS_LOGIN).is_some());

        let mut world = GameWorld::new(tokio::sync::mpsc::unbounded_channel().1);
        let mut kicked = |state| {
            [(1, 0), (2, CAN_ALWAYS_LOGIN)].map(|(id, flags)| {
                let mut player = Player::new(id, 1);
                player.group_flags = flags;
                // Nothing to write to the database.
                player.save = 0;
                world.players.insert(id, player);
                world.creatures.insert(id, Creature::new(id, "Player".into(), CreatureType::Player));
                let (sender, receiver) = tokio::sync::mpsc::unbounded_channel();
                world.player_senders.insert(id, sender);
                receiver
            })
            .map(|mut receiver| {
                if receiver.is_empty() {
                    close(&mut world, state);
                }
                matches!(receiver.try_recv(), Ok(WorldToPlayerMessage::Kick { .. }))
            })
        };
        assert_eq!(kicked(CLOSED), [true, false]);
        assert_eq!(kicked(SHUTDOWN), [true, true]);
    }
}
