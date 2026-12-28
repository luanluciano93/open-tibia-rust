//! Characters that scripts use while nobody plays them.
//!
//! C++ side: `Game::getPlayerByName` and `getPlayerByGUID` with `allowOffline`.
//! There the script owns the player; here it stays in the world, without a
//! place in it, until the script that asked for it is over.

use crate::database::queries;
use crate::game::game::GameWorld;
use crate::server::protocol::character_load;
use crate::server::protocol::game_loop::generate_player_id;
use crate::utils::definitions::CreatureId;

/// A script that goes through every character does not keep them all.
const MOST_AT_ONCE: usize = 32;

pub enum Wanted {
    /// Id in the database.
    Guid(u32),
    Name(String),
}

/// The id in the world of a character read from the database.
pub fn load(world: &mut GameWorld, wanted: &Wanted) -> Option<CreatureId> {
    let known = world.offline_players.iter().copied().find(|id| {
        world.players.get(id).is_some_and(|player| match wanted {
            Wanted::Guid(guid) => player.id == *guid,
            Wanted::Name(name) => player.name.eq_ignore_ascii_case(name),
        })
    });
    if known.is_some() {
        return known;
    }
    let (pool, handle) = GameWorld::db_context()?;
    let id = generate_player_id();
    let loaded = handle.block_on(async {
        let name = match wanted {
            Wanted::Name(name) => Some(name.clone()),
            Wanted::Guid(guid) => queries::get_player_name(pool, *guid).await?,
        };
        let Some(name) = name else { return Ok(None) };
        let Some(row) = queries::load_player(pool, &name).await? else { return Ok(None) };
        character_load::load(Some(pool), id, &row.name, Some(&row)).await.map(Some)
    });
    let mut character = match loaded {
        Ok(character) => character?,
        Err(e) => {
            tracing::error!("Offline character could not be loaded: {e:#}");
            return None;
        }
    };
    let player = &mut character.player;
    player.online = false;
    // Saving it is not a login.
    (player.session_started_at, player.last_ip) = (0, 0);
    if world.offline_players.len() >= MOST_AT_ONCE {
        let oldest = world.offline_players.remove(0);
        drop_one(world, oldest);
    }
    world.offline_players.push(id);
    world.players.insert(id, character.player);
    world.creatures.insert(id, character.creature);
    Some(id)
}

fn drop_one(world: &mut GameWorld, id: CreatureId) {
    world.players.remove(&id);
    world.creatures.remove(&id);
}

/// The scripts are over: the characters they asked for go away.
pub fn forget(world: &mut GameWorld) {
    for id in std::mem::take(&mut world.offline_players) {
        drop_one(world, id);
    }
}
