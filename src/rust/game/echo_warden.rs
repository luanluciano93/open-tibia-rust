//! Echo Wardens (15.30): a rare, stronger version of any bestiary creature.
//!
//! The scripts in the datapack choose which spawn becomes one. The first warden
//! of each creature type a player beats pays charm points and marks the entry in
//! the Cyclopedia. C++ `Monster::applyEchoWarden` and
//! `IOBestiary::addLeaderMonsterKill`.

use crate::creatures::monster::monster::EchoWarden;
use crate::creatures::player::player::Player;
use crate::game::game::{GameWorld, WorldToPlayerMessage};
use crate::game::kv_store::{self, KvValue};
use crate::network::output::OutputMessage;
use crate::server::protocol::protocolgame::send;
use crate::utils::definitions::CreatureId;

/// Category and id of the creature icon (`CreatureIconModifications_t::Fiendish`).
const ICON_CATEGORY_MODIFICATIONS: u8 = 1;
const ICON_FIENDISH: u8 = 5;

fn kill_key(player: &Player, monster_name: &str) -> String {
    format!("player.{}.echo_warden.{monster_name}", player.id)
}

/// The player has beaten an Echo Warden of this creature type.
pub fn has_killed_warden(player: &Player, monster_name: &str) -> bool {
    kv_store::get(&kill_key(player, monster_name)) == Some(KvValue::Bool(true))
}

/// Charm points of the first warden, by bestiary difficulty.
pub fn warden_charm_points(stars: u8) -> u32 {
    [1, 2, 5, 10, 15, 30]
        .get(usize::from(stars))
        .copied()
        .unwrap_or(0)
}

/// What 0xD7 shows on the entry: the points earned, 0 when not beaten.
pub fn earned_charm_points(player: &Player, monster_name: &str, stars: u8) -> u8 {
    if has_killed_warden(player, monster_name) {
        warden_charm_points(stars).max(1) as u8
    } else {
        0
    }
}

impl GameWorld {
    /// Turn a monster into an Echo Warden. False when it cannot be one.
    pub fn apply_echo_warden(
        &mut self,
        monster_id: CreatureId,
        health_multiplier: f32,
        attack_multiplier: f32,
    ) -> bool {
        let Some(creature) = self.creatures.get_mut(&monster_id) else {
            return false;
        };
        let Some(monster) = self.monsters.get_mut(&monster_id) else {
            return false;
        };
        if monster.echo_warden.is_some()
            || creature.master.is_some()
            || monster.is_boss()
            || monster.forge_stack > 0
            || monster.soul_pit
        {
            return false;
        }
        monster.echo_warden = Some(EchoWarden {
            health: health_multiplier,
            attack: attack_multiplier,
        });
        creature.health_max = (creature.health_max as f32 * health_multiplier).ceil() as i32;
        creature.health = creature.health_max;
        creature.set_icon_keyed(
            "warden".to_string(),
            ICON_FIENDISH,
            ICON_CATEGORY_MODIFICATIONS,
            0,
        );
        true
    }

    /// Credit the first Echo Warden of a creature type. False when the player
    /// already had it.
    pub fn add_warden_kill(
        &mut self,
        player_id: CreatureId,
        monster_name: &str,
        race_id: u16,
        stars: u8,
    ) -> bool {
        let Some(player) = self.players.get_mut(&player_id) else {
            return false;
        };
        if monster_name.is_empty() || has_killed_warden(player, monster_name) {
            return false;
        }
        kv_store::set(&kill_key(player, monster_name), KvValue::Bool(true));
        let points = warden_charm_points(stars);
        player.bestiary.charm_points = player.bestiary.charm_points.saturating_add(points);

        let mut msg = OutputMessage::new();
        send::send_resource_balance(&mut msg, 0x1E, u64::from(player.bestiary.charm_points));
        if race_id != 0 {
            send::send_banner_leader_monster(&mut msg, race_id, points);
            send::send_bestiary_entry_changed(&mut msg, race_id);
        }
        self.send_to_player(
            player_id,
            WorldToPlayerMessage::RawMessage {
                data: msg.as_bytes().to_vec(),
            },
        );
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_first_warden_of_a_type_pays() {
        let _guard = kv_store::GLOBAL_KV_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        kv_store::init();
        let mut world = GameWorld::default();
        world.players.insert(9, Player::new(9, 9));
        let name = "Warden Test Rat";
        assert_eq!(earned_charm_points(&world.players[&9], name, 3), 0);
        assert!(world.add_warden_kill(9, name, 21, 3));
        assert!(!world.add_warden_kill(9, name, 21, 3));
        assert_eq!(world.players[&9].bestiary.charm_points, 10);
        assert_eq!(earned_charm_points(&world.players[&9], name, 3), 10);
        kv_store::remove(&kill_key(&world.players[&9], name));
    }

    #[test]
    fn a_warden_is_stronger_and_only_made_once() {
        use crate::creatures::{creature::Creature, monster::monster::Monster};
        let mut world = GameWorld::default();
        let mut creature = Creature::new(
            5,
            "Rat".into(),
            crate::enums::creature::CreatureType::Monster,
        );
        creature.health = 10;
        creature.health_max = 21;
        world.creatures.insert(5, creature);
        world.monsters.insert(5, Monster::new(5, "Rat".into()));
        assert!(world.apply_echo_warden(5, 2.5, 1.5));
        assert_eq!(
            (world.creatures[&5].health, world.creatures[&5].health_max),
            (53, 53)
        );
        assert_eq!(world.creatures[&5].icons.len(), 1);
        assert!(!world.apply_echo_warden(5, 2.5, 1.5));

        world.creatures.get_mut(&5).unwrap().master = Some(1);
        world.monsters.get_mut(&5).unwrap().echo_warden = None;
        assert!(!world.apply_echo_warden(5, 2.5, 1.5), "summon");
    }
}
