//! What happens around an NPC and reaches its script: talking, walking past,
//! thinking, and who it is talking to.
//!
//! C++ side: `src/creatures/npcs/npc.cpp`, `Game::playerSpeakToNpc`,
//! `Game::playerNpcGreet` and `Game::playerCloseNpcChannel`.

use crate::creatures::npc::npc::{SPEECHBUBBLE_QUESTTRADER, SPEECHBUBBLE_TRADE, SPEECHBUBBLE_TRAVELER};
use crate::creatures::npc::{Npc, NpcType};
use crate::creatures::player::player::ActionDelay;
use crate::game::game::{GameWorld, WorldToPlayerMessage};
use crate::lua::event_dispatch::{make_creature_ref_pub, make_player_ref_pub};
use crate::network::output::OutputMessage;
use crate::server::protocol::protocolgame::send;
use crate::utils::definitions::{CreatureId, Direction, Position};
use mlua::prelude::*;
use std::sync::Arc;

pub const TALKTYPE_SAY: u8 = 1;
const TALKTYPE_YELL: u8 = 3;
pub const TALKTYPE_PRIVATE_NP: u8 = 10;
pub const TALKTYPE_PRIVATE_PN: u8 = 12;
pub(crate) const TALKTYPE_MONSTER_YELL: u8 = 37;

const TALK_RANGE: u32 = 4;
const VIEW_X: i32 = 9;
const VIEW_Y: i32 = 7;
/// How often `onThink` runs (C++ `EVENT_CREATURE_THINK_INTERVAL`).
const THINK_INTERVAL_MS: u32 = 1000;

/// Number of the buttons the client knows, by their text.
pub(crate) fn dialog_option_id(text: &str) -> Option<u8> {
    Some(match text.to_ascii_lowercase().as_str() {
        "trade" => 0,
        "passage" => 3,
        "deposit all" => 4,
        "withdraw" => 5,
        "balance" => 6,
        "yes" => 7,
        "no" => 8,
        "bye" => 9,
        _ => return None,
    })
}

/// Buttons of the conversation window (C++ `Npc::sendDialogOptions`).
fn dialog_options(kind: &NpcType, speech_bubble: u8) -> Vec<(u8, &str)> {
    let own = || kind.dialog_options.iter().map(|(id, text)| (*id, text.as_str()));
    let has = |option: &(u8, &str)| own().any(|(id, text)| id == option.0 || text == option.1);
    let mut options = vec![(7, "yes"), (8, "no"), (9, "bye")];
    options.retain(|option| !has(option));
    let has_bank = own().any(|(_, text)| ["withdraw", "deposit all", "balance"].contains(&text));
    let trades = matches!(speech_bubble, SPEECHBUBBLE_TRADE | SPEECHBUBBLE_QUESTTRADER);
    if trades && !has(&(0, "trade")) && !has_bank {
        options.push((0, "trade"));
    }
    if speech_bubble == SPEECHBUBBLE_TRAVELER && !has(&(3, "passage")) {
        options.push((3, "passage"));
    }
    options.extend(own());
    options
}

/// C++ `Creature::turnToCreature`.
fn direction_to(from: Position, to: Position) -> Option<Direction> {
    let dx = i32::from(from.x) - i32::from(to.x);
    let dy = i32::from(from.y) - i32::from(to.y);
    if dx == 0 && dy == 0 {
        return None;
    }
    Some(match (dx.abs() > dy.abs(), dx > 0, dy > 0) {
        (true, true, _) => Direction::West,
        (true, false, _) => Direction::East,
        (false, _, true) => Direction::North,
        (false, _, false) => Direction::South,
    })
}

fn in_range(a: Position, b: Position, range_x: i32, range_y: i32) -> bool {
    a.z == b.z
        && (i32::from(a.x) - i32::from(b.x)).abs() <= range_x
        && (i32::from(a.y) - i32::from(b.y)).abs() <= range_y
}

/// `Position` table with its class, for the scripts.
pub(crate) fn position_to_lua(lua: &Lua, position: Position) -> LuaResult<LuaValue> {
    let table = lua.create_table()?;
    table.set("x", position.x)?;
    table.set("y", position.y)?;
    table.set("z", position.z)?;
    let classes = lua.named_registry_value::<LuaTable>("__class_metatables");
    if let Ok(class) = classes.and_then(|classes| classes.get::<LuaTable>("Position")) {
        table.set_metatable(Some(class));
    }
    Ok(LuaValue::Table(table))
}

impl GameWorld {
    /// Turn a creature of the world into an NPC of the type with its name.
    pub fn register_npc(&mut self, npc_id: CreatureId) {
        let Some((name, position)) = self.creatures.get(&npc_id).map(|c| (c.name.clone(), c.position))
        else {
            return;
        };
        let kind = match &self.lua {
            Some(lua) => NpcType::find(lua, &name),
            None => NpcType { name: name.clone(), type_name: name, ..NpcType::default() },
        };
        self.insert_npc(Npc::new(npc_id, kind).with_spawn(position));
    }

    pub(crate) fn insert_npc(&mut self, npc: Npc) {
        if let Some(creature) = self.creatures.get_mut(&npc.creature_id) {
            creature.name = npc.kind.name.clone();
            creature.speech_bubble = npc.speech_bubble;
        }
        self.npcs.insert(npc.creature_id, npc);
    }

    pub(crate) fn npcs_in_view(&self, center: Position, range_x: i32, range_y: i32) -> Vec<CreatureId> {
        let mut npcs = self.spatial.get_in_range(&center, range_x, range_y);
        npcs.retain(|id| self.npcs.contains_key(id));
        npcs
    }

    /// Run `event` of the NPC script. The first argument is the NPC itself.
    pub(crate) fn call_npc(
        &self,
        npc_id: CreatureId,
        event: &str,
        args: impl FnOnce(&Lua) -> LuaResult<Vec<LuaValue>>,
    ) {
        let (Some(lua), Some(npc)) = (self.lua.as_ref(), self.npcs.get(&npc_id)) else { return };
        let lua: Lua = Lua::clone(lua);
        let type_name = npc.type_name.clone();
        let handler = lua
            .globals()
            .get::<LuaTable>("__npcTypes")
            .and_then(|types| types.get::<LuaTable>(type_name.as_str()))
            .and_then(|kind| kind.raw_get::<Option<LuaFunction>>(event));
        let Ok(Some(handler)) = handler else { return };
        let called = lua.create_userdata(crate::lua::refs::LuaNpcRef(npc_id)).and_then(|npc| {
            let mut all = LuaMultiValue::from_vec(args(&lua)?);
            all.push_front(LuaValue::UserData(npc));
            handler.call::<()>(all)
        });
        if let Err(error) = called {
            tracing::warn!("NPC {type_name} {event}: {error}");
        }
    }

    fn call_npc_about(&self, npc_id: CreatureId, event: &str, creature_id: CreatureId) {
        self.call_npc(npc_id, event, |lua| Ok(vec![self.any_creature_ref(lua, creature_id)]));
    }

    fn any_creature_ref(&self, lua: &Lua, creature_id: CreatureId) -> LuaValue {
        if self.players.contains_key(&creature_id) {
            make_player_ref_pub(lua, creature_id)
        } else {
            make_creature_ref_pub(lua, creature_id)
        }
    }

    /// C++ `Npc::onCreatureSay`.
    fn npc_hears(&self, npc_id: CreatureId, player_id: CreatureId, speak_type: u8, text: &str) {
        self.call_npc(npc_id, "onSay", |lua| {
            Ok(vec![
                make_player_ref_pub(lua, player_id),
                LuaValue::Integer(i64::from(speak_type)),
                LuaValue::String(lua.create_string(text)?),
            ])
        });
    }

    /// What a player said out loud reaches the NPCs around.
    pub(crate) fn npcs_hear(&self, player_id: CreatureId, speak_type: u8, text: &str) {
        let Some(position) = self.creatures.get(&player_id).map(|c| c.position) else { return };
        let (range_x, range_y) = match speak_type {
            TALKTYPE_YELL => (2 * VIEW_X, 2 * VIEW_Y),
            _ => (VIEW_X, VIEW_Y),
        };
        for npc_id in self.npcs_in_view(position, range_x, range_y) {
            self.npc_hears(npc_id, player_id, speak_type, text);
        }
    }

    /// C++ `Game::playerSpeakToNpc`: the text of the NPC channel.
    pub(crate) fn speak_to_npcs(&mut self, player_id: CreatureId, text: &str) {
        if !self.can_do_action(player_id, ActionDelay::Ui) {
            return;
        }
        self.npcs_hear(player_id, TALKTYPE_PRIVATE_PN, text);
        self.start_action_delay(player_id, ActionDelay::Ui);
    }

    /// C++ `Game::playerNpcGreet`.
    pub(crate) fn greet_npc(&mut self, player_id: CreatureId, npc_id: CreatureId) {
        if !self.npcs.contains_key(&npc_id) || !self.can_do_action(player_id, ActionDelay::Ui) {
            return;
        }
        let Some(player) = self.creatures.get(&player_id) else { return };
        let (position, name) = (player.position, player.name.clone());
        let level = self.players.get(&player_id).map_or(0, |player| player.level as u16);
        self.broadcast_in_range(
            &position,
            9,
            7,
            WorldToPlayerMessage::CreatureSay {
                creature_id: player_id,
                name,
                level,
                speak_type: TALKTYPE_SAY,
                position,
                text: "hi".into(),
            },
        );
        self.npc_hears(npc_id, player_id, TALKTYPE_SAY, "hi");
        self.send_dialog_options(npc_id, player_id, 1);
        self.start_action_delay(player_id, ActionDelay::Ui);
    }

    /// C++ `Game::playerCloseNpcChannel`.
    pub(crate) fn close_npc_channel(&mut self, player_id: CreatureId) {
        let Some(position) = self.creatures.get(&player_id).map(|c| c.position) else { return };
        for npc_id in self.npcs_in_view(position, VIEW_X, VIEW_Y) {
            self.player_leaves_npc(npc_id, player_id);
        }
    }

    /// C++ `Npc::onPlayerCloseChannel`.
    fn player_leaves_npc(&mut self, npc_id: CreatureId, player_id: CreatureId) {
        self.call_npc_about(npc_id, "onCloseChannel", player_id);
        self.remove_npc_interaction(npc_id, player_id);
    }

    /// C++ `Npc::setPlayerInteraction`.
    pub(crate) fn set_npc_interaction(&mut self, npc_id: CreatureId, player_id: CreatureId, topic: u16) {
        if !self.creatures.contains_key(&player_id) {
            return;
        }
        let Some(npc) = self.npcs.get_mut(&npc_id) else { return };
        npc.player_interactions.insert(player_id, topic);
        if !npc.player_interactions_order.contains(&player_id) {
            npc.player_interactions_order.push(player_id);
            self.turn_npc_to(npc_id, player_id);
            self.send_dialog_options(npc_id, player_id, 1);
        }
    }

    /// C++ `Npc::removePlayerInteraction`.
    pub(crate) fn remove_npc_interaction(&mut self, npc_id: CreatureId, player_id: CreatureId) {
        let Some(npc) = self.npcs.get_mut(&npc_id) else { return };
        npc.player_interactions_order.retain(|&id| id != player_id);
        let was_talking = npc.player_interactions.remove(&player_id).is_some();
        let next = npc.player_interactions_order.last().copied();
        if was_talking {
            self.close_shop_window(player_id);
            self.send_dialog_options(npc_id, player_id, 0);
        }
        if let Some(next) = next {
            self.turn_npc_to(npc_id, next);
        }
    }

    fn send_dialog_options(&self, npc_id: CreatureId, player_id: CreatureId, conversation: u8) {
        let Some(npc) = self.npcs.get(&npc_id) else { return };
        if !self.players.contains_key(&player_id) {
            return;
        }
        let mut msg = OutputMessage::new();
        let options = dialog_options(&npc.kind, npc.speech_bubble);
        send::send_npc_dialog_options(&mut msg, npc_id, conversation, &options);
        self.send_raw(player_id, &msg);
    }

    pub(crate) fn turn_npc_to(&mut self, npc_id: CreatureId, target_id: CreatureId) {
        let position_of = |id| self.creatures.get(id).map(|creature| creature.position);
        let (Some(from), Some(to)) = (position_of(&npc_id), position_of(&target_id)) else { return };
        if let Some(direction) = direction_to(from, to) {
            self.turn_creature_for_spectators(npc_id, direction);
        }
    }

    pub(crate) fn npc_can_interact(&self, npc_id: CreatureId, position: Position, range: u32) -> bool {
        let range = range.min(i32::MAX as u32) as i32;
        self.creatures.get(&npc_id).is_some_and(|npc| in_range(npc.position, position, range, range))
    }

    /// Put on the map an NPC that is nowhere yet (C++ `Game::placeCreature`).
    pub(crate) fn place_npc(&mut self, id: CreatureId, to: Position, force: bool) -> bool {
        let nowhere =
            self.creatures.get(&id).is_some_and(|npc| npc.position == Position::default());
        let free = self
            .map
            .read()
            .get_tile(&to)
            .is_some_and(|tile| force || (tile.is_walkable() && tile.creatures.is_empty()));
        if !free || !nowhere {
            return false;
        }
        let Some(mut creature) = self.creatures.remove(&id) else {
            return false;
        };
        creature.position = to;
        if let Some(npc) = self.npcs.get_mut(&id) {
            npc.spawn_position = to;
            npc.master_pos = to;
        }
        self.add_creature(creature.clone());
        let message = WorldToPlayerMessage::CreatureAppear {
            creature,
            stack_pos: 1,
            viewer_augment_icons: Vec::new(),
        };
        self.broadcast_in_range(&to, 9, 7, message);
        true
    }

    /// C++ `Game::internalCreatureSay` for an NPC. With `target` only that
    /// player hears it.
    pub(crate) fn npc_say(
        &self,
        npc_id: CreatureId,
        speak_type: u8,
        text: &str,
        target: Option<CreatureId>,
        position: Option<Position>,
    ) -> bool {
        let Some(npc) = self.creatures.get(&npc_id).filter(|_| !text.is_empty()) else { return false };
        let position = position.unwrap_or(npc.position);
        let message = WorldToPlayerMessage::CreatureSay {
            creature_id: npc_id,
            name: npc.name.clone(),
            level: 0,
            speak_type,
            position,
            text: text.to_string(),
        };
        match target {
            Some(player_id) => self.send_to_player(player_id, message),
            None if matches!(speak_type, TALKTYPE_YELL | TALKTYPE_MONSTER_YELL) => {
                self.broadcast_in_range(&position, 18, 14, message)
            }
            None => self.broadcast_in_range(&position, 9, 7, message),
        }
        true
    }

    /// Remember a step for the scripts of the NPCs around: the walk may come
    /// from a script, and scripts do not nest.
    pub(crate) fn note_player_step(&mut self, player_id: CreatureId, from: Position, to: Position) {
        if !self.npcs.is_empty() && self.players.contains_key(&player_id) {
            self.npc_witnessed_steps.push((player_id, from, to));
        }
    }

    /// C++ `Npc::onCreatureMove`, `onCreatureAppear` and `handlePlayerMove`,
    /// for the steps since the last tick.
    pub(crate) fn process_npc_witnesses(&mut self) {
        for (player_id, from, to) in std::mem::take(&mut self.npc_witnessed_steps) {
            let mut npcs = self.npcs_in_view(from, VIEW_X, VIEW_Y);
            for npc_id in self.npcs_in_view(to, VIEW_X, VIEW_Y) {
                if !npcs.contains(&npc_id) {
                    npcs.push(npc_id);
                }
            }
            for npc_id in npcs {
                self.npc_sees_step(npc_id, player_id, from, to);
            }
        }
    }

    fn npc_sees_step(&mut self, npc_id: CreatureId, player_id: CreatureId, from: Position, to: Position) {
        let Some(position) = self.creatures.get(&npc_id).map(|npc| npc.position) else { return };
        let sees = |target| in_range(position, target, VIEW_X, VIEW_Y);
        if from == to || !sees(from) {
            self.call_npc_about(npc_id, "onAppear", player_id);
        }
        if from != to {
            self.call_npc(npc_id, "onMove", |lua| {
                Ok(vec![
                    make_player_ref_pub(lua, player_id),
                    position_to_lua(lua, from)?,
                    position_to_lua(lua, to)?,
                ])
            });
        }
        if !self.npc_can_interact(npc_id, to, TALK_RANGE) {
            self.player_leaves_npc(npc_id, player_id);
        } else if self
            .npcs
            .get(&npc_id)
            .is_some_and(|npc| npc.player_interactions_order.last() == Some(&player_id))
        {
            self.turn_npc_to(npc_id, player_id);
        }
        if !sees(to) {
            self.remove_npc_interaction(npc_id, player_id);
        }
    }

    /// C++ `Npc::onRemoveCreature`, before the player leaves the world.
    pub(crate) fn npcs_lose_player(&mut self, player_id: CreatureId) {
        let Some(position) = self.creatures.get(&player_id).map(|c| c.position) else { return };
        for npc_id in self.npcs_in_view(position, VIEW_X, VIEW_Y) {
            self.call_npc_about(npc_id, "onDisappear", player_id);
            self.remove_npc_interaction(npc_id, player_id);
        }
        self.close_shop_window(player_id);
        self.npc_witnessed_steps.retain(|(id, _, _)| *id != player_id);
    }

    /// C++ `Npc::onThink` and `onThinkYell`, once a second, for the NPCs that
    /// somebody can see.
    pub(crate) fn process_npc_think(&mut self) {
        let mut awake: Vec<CreatureId> = Vec::new();
        for player_id in self.players.keys() {
            if let Some(position) = self.creatures.get(player_id).map(|c| c.position) {
                awake.extend(self.npcs_in_view(position, VIEW_X, VIEW_Y));
            }
        }
        awake.sort_unstable();
        awake.dedup();
        for npc_id in awake {
            self.call_npc(npc_id, "onThink", |_| Ok(vec![LuaValue::Integer(i64::from(THINK_INTERVAL_MS))]));
            self.npc_calls_out(npc_id);
        }
    }

    fn npc_calls_out(&mut self, npc_id: CreatureId) {
        use rand::Rng;
        let Some(npc) = self.npcs.get_mut(&npc_id) else { return };
        let kind = Arc::clone(&npc.kind);
        if kind.yell_interval_ms == 0 || kind.voices.is_empty() {
            return;
        }
        npc.yell_ticks_ms += THINK_INTERVAL_MS;
        if npc.yell_ticks_ms < kind.yell_interval_ms {
            return;
        }
        npc.yell_ticks_ms = 0;
        let mut rng = rand::thread_rng();
        if kind.yell_chance >= rng.gen_range(1..=100) {
            let (text, yell) = &kind.voices[rng.gen_range(0..kind.voices.len())];
            let speak_type = if *yell { TALKTYPE_YELL } else { TALKTYPE_SAY };
            self.npc_say(npc_id, speak_type, text, None, None);
            self.note_speech(npc_id, speak_type, text, None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(options: &[&str], bubble: u8) -> Vec<String> {
        let kind = NpcType {
            dialog_options: options
                .iter()
                .map(|text| (dialog_option_id(text).unwrap_or(20), text.to_string()))
                .collect(),
            ..NpcType::default()
        };
        dialog_options(&kind, bubble).into_iter().map(|(_, text)| text.to_string()).collect()
    }

    #[test]
    fn dialog_options_follow_the_bubble() {
        assert_eq!(texts(&[], 1), ["yes", "no", "bye"]);
        assert_eq!(texts(&[], SPEECHBUBBLE_TRADE), ["yes", "no", "bye", "trade"]);
        assert_eq!(texts(&[], SPEECHBUBBLE_TRAVELER), ["yes", "no", "bye", "passage"]);
        // A bank does not offer a trade by itself.
        assert_eq!(texts(&["balance", "yes"], SPEECHBUBBLE_TRADE), ["no", "bye", "balance", "yes"]);
    }

    #[test]
    fn turns_to_the_longest_side() {
        let at = |x, y| Position::new(x, y, 7);
        assert_eq!(direction_to(at(10, 10), at(7, 11)), Some(Direction::West));
        assert_eq!(direction_to(at(10, 10), at(11, 7)), Some(Direction::North));
        assert_eq!(direction_to(at(10, 10), at(11, 11)), Some(Direction::South));
        assert_eq!(direction_to(at(10, 10), at(10, 10)), None);
    }
}
