//! Cyclopedia map donations and the improved respawn they pay for (15.30).
//!
//! The donation pools live in the KV store, under `discovery-donations.`:
//! `goal`, `area-N` (gold given to area N) and `boost-until-N` (unix time).
//! `data/scripts/discovery_system.lua` reads them at the server save, turns the
//! boost on and tells the server where, with `Game.setImprovedRespawnZones`.

use crate::game::game::{GameWorld, WorldToPlayerMessage};
use crate::game::kv_store::{self, KvValue};
use crate::network::output::OutputMessage;
use crate::server::protocol::protocolgame::parse::MapDonation;
use crate::server::protocol::protocolgame::send::{self, DiscoveryDonation};
use crate::utils::definitions::{CreatureId, Position};

const DEFAULT_GOAL: u64 = 10_000_000;
const MAX_SINGLE_DONATION: u64 = 1_000_000_000_000;
const MESSAGE_EVENT_ADVANCE: u8 = 19;

/// Rectangle, on every floor, where monsters come back twice as fast.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImprovedRespawnZone {
    pub from: (u16, u16),
    pub to: (u16, u16),
}

impl ImprovedRespawnZone {
    fn contains(&self, position: &Position) -> bool {
        (self.from.0..=self.to.0).contains(&position.x)
            && (self.from.1..=self.to.1).contains(&position.y)
    }
}

/// Every area with a pool, in order.
fn donations(now: u64) -> Vec<DiscoveryDonation> {
    let store = kv_store::scoped("discovery-donations");
    let number = |key: &str| {
        store
            .get(key)
            .and_then(|value| value.as_f64())
            .unwrap_or(0.0) as u64
    };
    let mut areas: Vec<u16> = store
        .keys()
        .iter()
        .filter_map(|key| key.strip_prefix("area-")?.parse().ok())
        .filter(|area| (1..1000).contains(area))
        .collect();
    areas.sort_unstable();
    areas.dedup();
    areas
        .into_iter()
        .map(|area_id| DiscoveryDonation {
            area_id,
            improved_respawn: number(&format!("boost-until-{area_id}")) > now,
            donated: number(&format!("area-{area_id}")),
        })
        .collect()
}

impl GameWorld {
    /// Seconds until a monster killed at a spawn comes back.
    pub fn respawn_seconds_at(&self, position: &Position, respawn_time: u32) -> u32 {
        if self
            .improved_respawn_zones
            .iter()
            .any(|zone| zone.contains(position))
        {
            (respawn_time / 2).max(1)
        } else {
            respawn_time
        }
    }

    /// Answer to 0x92: a donation, or the last discovery data once more.
    pub(crate) fn handle_map_request(
        &mut self,
        player_id: CreatureId,
        donation: Option<MapDonation>,
    ) {
        if let Some(donation) = donation {
            self.handle_map_donation(player_id, donation);
            return;
        }
        let Some(player) = self.players.get(&player_id) else {
            return;
        };
        if !player.discovery.main_areas.is_empty() {
            let mut msg = OutputMessage::new();
            send::send_map_discovery_data(&mut msg, &player.discovery);
            self.send_raw(player_id, &msg);
        }
    }

    pub(crate) fn handle_map_donation(&mut self, player_id: CreatureId, donation: MapDonation) {
        let MapDonation { area_id, amount } = donation;
        let Some(player) = self.players.get_mut(&player_id) else {
            return;
        };
        if amount == 0 || amount > MAX_SINGLE_DONATION {
            return;
        }
        if !player.pay_with_bank(amount) {
            self.send_text_message(
                player_id,
                MESSAGE_EVENT_ADVANCE,
                "You do not have that much money (including your bank balance).",
            );
            return;
        }
        self.send_resource_balances(player_id);

        let store = kv_store::scoped("discovery-donations");
        let goal = store
            .get("goal")
            .and_then(|value| value.as_f64())
            .map_or(DEFAULT_GOAL, |goal| goal as u64);
        let key = format!("area-{area_id}");
        let before = store
            .get(&key)
            .and_then(|value| value.as_f64())
            .unwrap_or(0.0) as u64;
        let pool = before.saturating_add(amount);
        store.set(&key, KvValue::Double(pool as f64));

        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let mut msg = OutputMessage::new();
        send::send_map_donations(&mut msg, goal, &donations(now));
        let online: Vec<CreatureId> = self.players.keys().copied().collect();
        for id in online {
            self.send_raw(id, &msg);
            if before < goal && pool >= goal {
                self.send_text_message(
                    id,
                    MESSAGE_EVENT_ADVANCE,
                    "Donations for the area reached their goal - improved respawn rate will \
                     activate at the next server save and last one day!",
                );
            }
        }
        self.send_text_message(
            player_id,
            MESSAGE_EVENT_ADVANCE,
            &format!("You donated {amount} gold (area pool: {pool}/{goal})."),
        );
    }

    /// Every common balance of the player, guild bank included.
    pub(crate) fn send_resource_balances(&self, player_id: CreatureId) {
        let Some(player) = self.players.get(&player_id) else {
            return;
        };
        let mut msg = OutputMessage::new();
        send::send_resources_balance(&mut msg, player, self.guild_bank_balance(player));
        self.send_raw(player_id, &msg);
    }

    pub(crate) fn guild_bank_balance(
        &self,
        player: &crate::creatures::player::player::Player,
    ) -> Option<u64> {
        self.guild_system
            .get(player.guild_id?)
            .map(|guild| guild.bank_balance)
    }

    pub(crate) fn send_raw(&self, player_id: CreatureId, msg: &OutputMessage) {
        self.send_to_player(
            player_id,
            WorldToPlayerMessage::RawMessage {
                data: msg.as_bytes().to_vec(),
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zones_halve_the_respawn_inside_them() {
        let mut world = GameWorld::default();
        world.improved_respawn_zones = vec![ImprovedRespawnZone {
            from: (100, 200),
            to: (110, 210),
        }];
        assert_eq!(
            world.respawn_seconds_at(&Position::new(110, 210, 9), 60),
            30
        );
        assert_eq!(
            world.respawn_seconds_at(&Position::new(111, 210, 9), 60),
            60
        );
        assert_eq!(world.respawn_seconds_at(&Position::new(100, 200, 7), 1), 1);
    }

    #[test]
    fn a_donation_takes_the_money_and_fills_the_pool() {
        let _guard = kv_store::GLOBAL_KV_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        kv_store::init();
        let mut world = GameWorld::default();
        let mut player = crate::creatures::player::player::Player::new(7, 7);
        player.balance = 1_000;
        world.players.insert(7, player);
        kv_store::remove("discovery-donations.area-901");

        let donation = |amount| MapDonation {
            area_id: 901,
            amount,
        };
        world.handle_map_donation(7, donation(400));
        world.handle_map_donation(7, donation(5_000)); // more than the player has
        assert_eq!(world.players[&7].balance, 600);
        let pool = donations(0)
            .into_iter()
            .find(|area| area.area_id == 901)
            .unwrap();
        assert_eq!((pool.donated, pool.improved_respawn), (400, false));
        kv_store::remove("discovery-donations.area-901");
    }
}
