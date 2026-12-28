//! Highscores window. C++ `ProtocolGame::parseHighscores` and `Game::playerHighscores`.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::database::highscores::{HighscorePage, HighscoreQuery, Place};
use crate::game::game::{GameWorld, WorldToPlayerMessage};
use crate::io::xml::VOCATIONS;
use crate::network::{NetworkMessage, OutputMessage};
use crate::server::protocol::protocolgame::send;
use crate::utils::definitions::CreatureId;

const CACHE_TIME: Duration = Duration::from_secs(600);
const OWN_WORLD: &str = "OWN";
const OUR_RANK: u8 = 1;
const EXPERIENCE: u8 = 0;
pub const ALL_VOCATIONS: u32 = u32::MAX;
pub const CATEGORIES: [(u8, &str); 13] = [
    (15, "Bounty Points earned"),
    (14, "Boss Points"),
    (EXPERIENCE, "Experience Points"),
    (1, "Fist Fighting"),
    (2, "Club Fighting"),
    (3, "Sword Fighting"),
    (4, "Axe Fighting"),
    (5, "Distance Fighting"),
    (6, "Shielding"),
    (7, "Fishing"),
    (8, "Magic Level"),
    (9, "Loyalty Points"),
    (16, "Weekly Tasks completed"),
];

struct CachedPage {
    read_at: Instant,
    updated_at: u32,
    page: HighscorePage,
}

/// The pages read lately, and who waits for one.
#[derive(Default)]
pub struct Highscores {
    pages: HashMap<HighscoreQuery, CachedPage>,
    waiting: HashSet<u32>,
}

#[derive(Debug, PartialEq, Eq)]
struct Request {
    our_rank: bool,
    category: u8,
    vocation: u32,
    world: String,
    page: u16,
    per_page: u8,
}

fn read_request(data: &[u8]) -> anyhow::Result<Request> {
    let mut msg = NetworkMessage::from_bytes(data.to_vec());
    let our_rank = msg.read_u8()? == OUR_RANK;
    let category = msg.read_u8()?;
    let vocation = msg.read_u32()?;
    let world = msg.read_string()?;
    msg.read_u8()?; // Kind of world.
    msg.read_u8()?; // BattlEye.
    let page = if our_rank { 1 } else { msg.read_u16()?.max(1) };
    let per_page = msg.read_u8()?.clamp(5, 30);
    let known = CATEGORIES.iter().any(|(id, _)| *id == category);
    Ok(Request {
        our_rank,
        category: if known { category } else { EXPERIENCE },
        vocation,
        world,
        page,
        per_page,
    })
}

/// Base id and name of the vocations nobody is promoted to.
fn base_vocations() -> Vec<(u32, &'static str)> {
    let mut found: Vec<_> = VOCATIONS
        .get()
        .into_iter()
        .flat_map(HashMap::values)
        .filter(|vocation| vocation.from_vocation == vocation.id)
        .map(|vocation| (vocation.id, u32::from(vocation.base_id), vocation.name.as_str()))
        .collect();
    found.sort_unstable();
    found.into_iter().map(|(_, base_id, name)| (base_id, name)).collect()
}

fn vocations_of(base_id: u32) -> Vec<u16> {
    let mut found: Vec<u16> = VOCATIONS
        .get()
        .into_iter()
        .flat_map(HashMap::values)
        .filter(|vocation| u32::from(vocation.base_id) == base_id)
        .map(|vocation| vocation.id)
        .collect();
    found.sort_unstable();
    found
}

impl GameWorld {
    pub fn show_highscores(&mut self, player_id: CreatureId, data: &[u8]) {
        let Some(guid) = self.players.get(&player_id).map(|player| player.id) else { return };
        let request = match read_request(data) {
            Ok(request) => request,
            Err(error) => {
                tracing::warn!("Highscore request of player {guid}: {error}");
                return;
            }
        };
        let own_world = request.our_rank || request.world == OWN_WORLD;
        let query = HighscoreQuery {
            category: request.category,
            vocations: vocations_of(request.vocation),
            world: if own_world { crate::config::get_string("serverName") } else { request.world },
            place: if request.our_rank { Place::Of(guid) } else { Place::Page(request.page) },
            per_page: request.per_page,
        };
        let Some(sender) = self.player_senders.get(&player_id).cloned() else { return };
        let vocation = request.vocation;
        let answer = move |query: &HighscoreQuery, page: Option<&CachedPage>| {
            let mut msg = OutputMessage::new();
            match page {
                Some(cached) => send::send_highscores(
                    &mut msg,
                    query,
                    &cached.page,
                    (&base_vocations(), vocation),
                    guid,
                    cached.updated_at,
                ),
                None => send::send_highscores_no_data(&mut msg),
            }
            // The player may have left meanwhile.
            let _ = sender.send(WorldToPlayerMessage::RawMessage { data: msg.as_bytes().to_vec() });
        };

        let highscores = Arc::clone(&self.highscores);
        {
            let mut known = highscores.lock();
            known.pages.retain(|_, cached| cached.read_at.elapsed() < CACHE_TIME);
            if let Some(cached) = known.pages.get(&query) {
                return answer(&query, Some(cached));
            }
        }
        let Some((pool, handle)) = Self::db_context() else { return answer(&query, None) };
        if !highscores.lock().waiting.insert(guid) {
            return;
        }
        handle.spawn(async move {
            let read = query.run(pool).await.unwrap_or_else(|error| {
                tracing::error!("Highscores {query:?}: {error}");
                None
            });
            let cached = read.map(|page| CachedPage {
                read_at: Instant::now(),
                updated_at: SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_or(0, |now| now.as_secs() as u32),
                page,
            });
            answer(&query, cached.as_ref());
            let mut known = highscores.lock();
            known.waiting.remove(&guid);
            if let Some(cached) = cached {
                known.pages.insert(query, cached);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_is_read_as_the_cpp_does() {
        let head = |kind: u8, category: u8| {
            let mut data = vec![kind, category, 4, 0, 0, 0, 3, 0];
            data.extend(b"OWN");
            data.extend([0, 0]);
            data
        };
        let mut page = head(0, 9);
        page.extend([2, 0, 100]);
        let read = read_request(&page).expect("request");
        assert_eq!((read.category, read.vocation, read.page, read.per_page), (9, 4, 2, 30));
        let mut ours = head(OUR_RANK, 12);
        ours.push(20);
        let read = read_request(&ours).expect("request");
        assert!(read.our_rank);
        assert_eq!((read.category, read.page, read.per_page), (EXPERIENCE, 1, 20));
        assert!(read_request(&head(0, 1)).is_err());
    }
}
