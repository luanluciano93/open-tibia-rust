//! How a session ends (`ProtocolGame::logout`, `Player::sendPing` and the idle
//! part of `Player::onThink`), and one session at a time for each character.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use mlua::prelude::*;
use parking_lot::Mutex;
use tokio::sync::OwnedMutexGuard;

use crate::creatures::player::combat_state::FLAG_IS_GAME_TESTER;
use crate::creatures::player::groups;
use crate::game::combat_validation::check_skull_time;
use crate::game::condition_system::ConditionType;
use crate::game::game::{GameWorld, PlayerToWorldMessage, WorldToPlayerMessage};
use crate::game::hit::{send_stats, show_effect};
use crate::lua::creature_events::creature_value;
use crate::lua::event_dispatch;
use crate::server::protocol::protocolgame::send::DisconnectReason;
use crate::utils::definitions::CreatureId;
use crate::world::tile::ZoneType;

const MESSAGE_ADMINISTRATOR: u8 = 18;
const MESSAGE_FAILURE: u8 = 21;
const EFFECT_POFF: u16 = 3;
const TICKS_PER_SECOND: u64 = 20;
/// How long a character stays after its client went away.
const LOST_CONNECTION_SECONDS: u64 = 60;
/// How long a login waits for the session of before to be saved.
const TURN_TIMEOUT: Duration = Duration::from_secs(30);

type Turns = HashMap<String, Arc<tokio::sync::Mutex<()>>>;
static TURNS: Mutex<Option<Turns>> = Mutex::new(None);

/// The right to load a character and to be in the world with it. It is held
/// until the character is saved, so that the next session loads all of it.
pub(crate) struct SessionTurn {
    name: String,
    _guard: OwnedMutexGuard<()>,
}

impl SessionTurn {
    /// `leave` is called when somebody is online with the character. `None`
    /// when that session does not end.
    pub(crate) async fn take(name: &str, leave: impl FnOnce() -> bool) -> Option<Self> {
        let name = name.to_lowercase();
        let turn = TURNS.lock().get_or_insert_default().entry(name.clone()).or_default().clone();
        let guard = match turn.clone().try_lock_owned() {
            Ok(guard) => guard,
            Err(_) if leave() => tokio::time::timeout(TURN_TIMEOUT, turn.lock_owned()).await.ok()?,
            Err(_) => return None,
        };
        Some(Self { name, _guard: guard })
    }
}

impl Drop for SessionTurn {
    fn drop(&mut self) {
        let mut turns = TURNS.lock();
        let Some(turns) = turns.as_mut() else { return };
        // This guard and the map, and nobody in the queue.
        if turns.get(&self.name).is_some_and(|turn| Arc::strong_count(turn) <= 2) {
            turns.remove(&self.name);
        }
    }
}

/// These do not leave the player idle.
fn acting_player(msg: &PlayerToWorldMessage) -> Option<CreatureId> {
    match msg {
        PlayerToWorldMessage::Walk { player_id, .. }
        | PlayerToWorldMessage::AutoWalk { player_id, .. }
        | PlayerToWorldMessage::Turn { player_id, .. }
        | PlayerToWorldMessage::Say { player_id, .. }
        | PlayerToWorldMessage::UseItem { player_id, .. }
        | PlayerToWorldMessage::UseItemEx { player_id, .. }
        | PlayerToWorldMessage::UseWithCreature { player_id, .. } => Some(*player_id),
        _ => None,
    }
}

impl GameWorld {
    pub(crate) fn notice_activity(&mut self, msg: &PlayerToWorldMessage) {
        if let Some(player) = acting_player(msg).and_then(|id| self.players.get_mut(&id)) {
            player.reset_idle_time();
        }
    }

    fn is_access_player(&self, player_id: CreatureId) -> bool {
        self.players
            .get(&player_id)
            .and_then(|player| groups::group(player.group_id))
            .is_some_and(|group| group.access)
    }

    fn zone_of(&self, player_id: CreatureId) -> ZoneType {
        self.creatures
            .get(&player_id)
            .and_then(|creature| self.map.read().get_tile(&creature.position).map(|tile| tile.get_zone_type()))
            .unwrap_or(ZoneType::Normal)
    }

    fn is_fighting(&self, player_id: CreatureId) -> bool {
        self.creatures
            .get(&player_id)
            .is_some_and(|creature| creature.has_active_condition(ConditionType::InFight))
    }

    /// C++ `Player::removePlayer`: the connection closes and the usual logout
    /// follows, with its save.
    pub(crate) fn remove_player(&mut self, player_id: CreatureId) {
        self.send_to_player(player_id, WorldToPlayerMessage::Kick { notice: None });
    }

    /// The player leaves, with a puff of smoke unless it goes to sleep.
    pub(crate) fn log_out(&mut self, player_id: CreatureId, smoke: bool) {
        let tester = self.players.get(&player_id).is_some_and(|player| player.has_flag(FLAG_IS_GAME_TESTER));
        if !tester && !self.is_access_player(player_id) {
            let refusal = match self.zone_of(player_id) {
                ZoneType::NoLogout => Some("You can not logout here."),
                ZoneType::Protection => None,
                _ if self.is_fighting(player_id) => {
                    Some("You may not logout during or immediately after a fight!")
                }
                _ => None,
            };
            if let Some(refusal) = refusal {
                self.send_text_message(player_id, MESSAGE_FAILURE, refusal);
                return;
            }
        }
        if !self.session_event_allows(player_id, "logout") {
            return;
        }
        if let Some(player) = self.players.get_mut(&player_id) {
            player.logout_announced = true;
        }
        let hidden = !smoke || self.players.get(&player_id).is_none_or(|player| player.ghost_mode);
        if let Some(creature) = self.creatures.get(&player_id).filter(|_| !hidden) {
            show_effect(self, creature.position, EFFECT_POFF);
        }
        self.remove_player(player_id);
    }

    /// False when a `login` or `logout` script refuses.
    pub(crate) fn session_event_allows(&self, player_id: CreatureId, event: &str) -> bool {
        self.lua.as_ref().is_none_or(|lua| event_dispatch::session_event_allows(lua, player_id, event))
    }

    /// The rest of C++ `Player::onThink`: the offline training time grows online
    /// too, and the scripts think.
    fn think_online(&mut self, player_id: CreatureId) {
        const MAX_TRAINING_MS: u32 = 12 * 3600 * 1000;
        let Some(player) = self.players.get_mut(&player_id) else { return };
        player.offline_training_time = (player.offline_training_time + 1000).min(MAX_TRAINING_MS);
        let minutes = player.offline_training_time / 60_000;
        if std::mem::replace(&mut player.shown_training_minutes, minutes) != minutes {
            send_stats(self, player_id);
        }
        if let Some(lua) = self.lua.as_ref() {
            let player = creature_value(lua, Some(player_id));
            event_dispatch::dispatch_event_callback(lua, "playerOnThink", &[player, LuaValue::Integer(1000)]);
        }
    }

    /// C++ `Player::canLogout`.
    fn can_log_out(&self, player_id: CreatureId) -> bool {
        match self.zone_of(player_id) {
            ZoneType::NoLogout => false,
            ZoneType::Protection => true,
            _ => {
                let locked = self.players.get(&player_id).is_some_and(|player| player.pz_locked);
                !locked && !self.is_fighting(player_id)
            }
        }
    }

    /// The character stays for a while, and as long as it is in a fight.
    /// `silent_for` is how many seconds ago the client was last heard.
    pub(crate) fn connection_lost(&mut self, player_id: CreatureId, silent_for: u64) {
        let now = self.tick_count;
        let Some(player) = self.players.get_mut(&player_id) else { return };
        player.connection_lost_at = Some(now.saturating_sub(silent_for * TICKS_PER_SECOND));
        if player.dead {
            self.remove_player(player_id);
            return;
        }
        let target = self.creatures.get(&player_id).and_then(|creature| creature.attack_target);
        if target.is_some_and(|target| self.players.contains_key(&target)) {
            if let Some(creature) = self.creatures.get_mut(&player_id) {
                creature.attack_target = None;
            }
            self.clear_combat_active(player_id);
        }
    }

    pub(crate) fn replace_session(&mut self, name: &str) {
        let Some(&player_id) = self.logged_characters.get(&name.to_lowercase()) else { return };
        let text = "You are already connected through another client. Please use only one client at a time!";
        let notice = Some((text.to_string(), DisconnectReason::Notice));
        self.send_to_player(player_id, WorldToPlayerMessage::Kick { notice });
    }

    /// Once a second: the skull, the idle players and the ones that lost the
    /// connection.
    pub(crate) fn think_sessions(&mut self) {
        let kick_after_ms = crate::config::get_unsigned("kickIdlePlayerAfterMinutes") * 60_000;
        let vip_stays = crate::config::get_boolean("vipStayOnline");
        let online: Vec<CreatureId> = self.players.keys().copied().collect();
        for id in online {
            check_skull_time(self, id, 1);
            self.think_online(id);
            let Some(player) = self.players.get_mut(&id) else { continue };
            player.idle_time_ms += 1000;
            let idle = player.idle_time_ms;
            let stays = player.is_training || (vip_stays && player.is_vip());
            let lost_for = player.connection_lost_at.map(|at| self.tick_count.saturating_sub(at) / TICKS_PER_SECOND);
            if lost_for.is_some_and(|seconds| seconds >= LOST_CONNECTION_SECONDS) && self.can_log_out(id) {
                self.remove_player(id);
                continue;
            }
            if idle < kick_after_ms || stays || self.is_access_player(id) || self.zone_of(id) == ZoneType::NoLogout {
                continue;
            }
            if idle > kick_after_ms + 60_000 {
                self.remove_player(id);
            } else if idle == kick_after_ms {
                let minutes = kick_after_ms / 60_000;
                let text = format!(
                    "There was no variation in your behaviour for {minutes} minutes. You will be disconnected in \
                     one minute if there is no change in your actions until then."
                );
                self.send_text_message(id, MESSAGE_ADMINISTRATOR, &text);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::creature::Creature;
    use crate::creatures::player::player::Player;
    use crate::enums::creature::CreatureType;
    use crate::game::condition_system::Condition;
    use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver};

    const HERO: CreatureId = 0x1000_0001;

    fn world() -> (GameWorld, UnboundedReceiver<WorldToPlayerMessage>) {
        let mut world = GameWorld::default();
        let (sender, receiver) = unbounded_channel();
        world.creatures.insert(HERO, Creature::new(HERO, "Hero".into(), CreatureType::Player));
        world.players.insert(HERO, Player::new(HERO, 1));
        world.player_senders.insert(HERO, sender);
        (world, receiver)
    }

    fn kicked(receiver: &mut UnboundedReceiver<WorldToPlayerMessage>) -> bool {
        let mut kicked = false;
        while let Ok(msg) = receiver.try_recv() {
            kicked |= matches!(msg, WorldToPlayerMessage::Kick { .. });
        }
        kicked
    }

    #[test]
    fn nobody_logs_out_of_a_fight() {
        let (mut world, mut messages) = world();
        world.add_condition(HERO, Condition::new(ConditionType::InFight, 1200));
        world.log_out(HERO, true);
        assert!(!kicked(&mut messages));
        world.remove_condition(HERO, ConditionType::InFight);
        world.log_out(HERO, true);
        assert!(kicked(&mut messages));
    }

    #[test]
    fn a_lost_character_stays_for_a_minute_and_through_the_fight() {
        let (mut world, mut messages) = world();
        world.add_condition(HERO, Condition::new(ConditionType::InFight, 1200));
        world.connection_lost(HERO, 0);
        world.tick_count += LOST_CONNECTION_SECONDS * TICKS_PER_SECOND;
        world.think_sessions();
        assert!(!kicked(&mut messages));
        world.remove_condition(HERO, ConditionType::InFight);
        world.think_sessions();
        assert!(kicked(&mut messages));

        world.connection_lost(HERO, 0);
        world.think_sessions();
        assert!(!kicked(&mut messages));
        world.connection_lost(HERO, LOST_CONNECTION_SECONDS);
        world.tick_count += LOST_CONNECTION_SECONDS * TICKS_PER_SECOND;
        world.think_sessions();
        assert!(kicked(&mut messages));
    }

    #[tokio::test]
    async fn the_next_session_waits_for_the_one_before() {
        let first = SessionTurn::take("Turn Test", || panic!("nobody is online")).await.expect("free");
        assert!(SessionTurn::take("turn test", || false).await.is_none());
        let next = tokio::spawn(SessionTurn::take("TURN TEST", || true));
        tokio::task::yield_now().await;
        assert!(!next.is_finished());
        drop(first);
        assert!(next.await.expect("task").is_some());
        assert!(!TURNS.lock().as_ref().is_some_and(|turns| turns.contains_key("turn test")));
    }
}
