//! Soul seals: points spent to fight a creature in the soulpit without its
//! soul core. C++ `Game::playerSoulSealsFight`.

use crate::creatures::monster::monster::MONSTER_TYPES;
use crate::creatures::player::systems::animus_mastery;
use crate::enums::network::Resource;
use crate::game::game::GameWorld;
use crate::network::output::OutputMessage;
use crate::server::protocol::protocolgame::send;
use crate::utils::definitions::{CreatureId, Position};

const MESSAGE_EVENT_ADVANCE: u8 = 19;
const SOULPIT_OBELISKS: [u16; 2] = [47_367, 47_379];

impl GameWorld {
    fn next_to_soulpit_obelisk(&self, position: Position) -> bool {
        let map = self.map.read();
        (-1i32..=1).flat_map(|dx| (-1i32..=1).map(move |dy| (dx, dy))).any(|(dx, dy)| {
            let near = |base: u16, step: i32| u16::try_from(i32::from(base) + step).ok();
            let (Some(x), Some(y)) = (near(position.x, dx), near(position.y, dy)) else {
                return false;
            };
            map.get_tile(&Position::new(x, y, position.z)).is_some_and(|tile| {
                tile.items.iter().any(|item| SOULPIT_OBELISKS.contains(&item.type_id))
            })
        })
    }

    /// 0xBA of the client.
    pub(crate) fn handle_soul_seals_fight(&mut self, player_id: CreatureId, race_id: u16) {
        let (Some(player), Some(creature)) =
            (self.players.get(&player_id), self.creatures.get(&player_id))
        else {
            return;
        };
        if race_id == 0 || !self.next_to_soulpit_obelisk(creature.position) {
            return;
        }
        let monster = MONSTER_TYPES
            .get()
            .and_then(|types| types.values().find(|monster| monster.race_id == race_id));
        let Some(monster) = monster else {
            self.send_text_message(player_id, MESSAGE_EVENT_ADVANCE, "Invalid creature.");
            return;
        };
        let cost = (u64::from(monster.bestiary_stars) + 1) * 10;
        if player.soulseal_points < cost {
            self.send_text_message(
                player_id,
                MESSAGE_EVENT_ADVANCE,
                "You don't have enough soul seal points.",
            );
            return;
        }
        let started = self.lua.as_ref().is_some_and(|lua| {
            let Ok(name) = lua.create_string(&monster.name) else {
                return false;
            };
            let player = crate::lua::event_dispatch::make_player_ref_pub(lua, player_id);
            crate::lua::event_dispatch::event_callback_allows(
                lua,
                "playerOnSoulSealsFight",
                &[player, mlua::Value::String(name)],
            )
        });
        if started {
            self.change_soul_seals(player_id, -(cost as i64));
        }
    }

    /// Adds or takes points and shows the new balance.
    pub fn change_soul_seals(&mut self, player_id: CreatureId, amount: i64) {
        let Some(player) = self.players.get_mut(&player_id) else {
            return;
        };
        player.soulseal_points = player.soulseal_points.saturating_add_signed(amount);
        self.send_soul_seals_balance(player_id);
    }

    fn send_soul_seals_balance(&self, player_id: CreatureId) {
        if let Some(player) = self.players.get(&player_id) {
            let mut msg = OutputMessage::new();
            send::send_resource_balance(
                &mut msg,
                Resource::SoulSealsPoints as u8,
                player.soulseal_points,
            );
            self.send_raw(player_id, &msg);
        }
    }

    /// 0xBA to the client: the creatures whose soul core the player mastered.
    pub(crate) fn send_soul_seals_window(&self, player_id: CreatureId) {
        self.send_soul_seals_balance(player_id);
        if let Some(player) = self.players.get(&player_id) {
            let mut msg = OutputMessage::new();
            animus_mastery::write_soul_seals(&mut msg, &player.progress.animus);
            self.send_raw(player_id, &msg);
        }
    }
}
