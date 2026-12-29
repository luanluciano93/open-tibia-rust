//! Loot, supplies, damage and healing of each member of a party (0x2B).
//!
//! C++ side: the analyzer of `Party` (`creatures/players/grouping/party.cpp`).
//! The members are told at once of what the leader does, and some ticks later of the rest.

use std::collections::HashMap;

use crate::creatures::player::party::{PartyAnalyzerEntry, PartyId, PriceType};
use crate::game::game::GameWorld;
use crate::game::item_prices::MarketPrices;
use crate::game::kv_store::now_seconds;
use crate::game::stance_system::send_packet;
use crate::server::protocol::protocolgame::send;
use crate::utils::definitions::CreatureId;

const ACTION_RESET: u8 = 0;
const ACTION_PRICE_TYPE: u8 = 1;
const ACTION_PRICES: u8 = 2;
/// In ticks.
const INTERVAL: u64 = 4;

#[derive(Debug, Clone, Copy)]
pub enum Event {
    Loot { item_id: u16, count: u16 },
    Supply(u16),
    Damage(i32),
    Healing(i32),
}

/// A member of a party did something that counts.
pub fn note(world: &mut GameWorld, id: CreatureId, event: Event) {
    let Some(player) = world.players.get(&id) else { return };
    let Some(party) = player.party_id.and_then(|party| world.parties.get_mut(&party)) else { return };
    let entry = party.analyzer.entry(id).or_insert_with(|| PartyAnalyzerEntry {
        name: player.name.clone(),
        ..Default::default()
    });
    match event {
        Event::Loot { item_id, count } => {
            *entry.loot.entry(item_id).or_default() += u64::from(count.max(1));
        }
        Event::Supply(item_id) => *entry.supplies.entry(item_id).or_default() += 1,
        Event::Damage(amount) => entry.damage += amount.max(0) as u64,
        Event::Healing(amount) => entry.healing += amount.max(0) as u64,
    }
    party.analyzer_changed = true;
}

/// What the leader does in the window of the client.
pub fn act(world: &mut GameWorld, id: CreatureId, action: u8, price_type: Option<u8>, prices: &[(u16, u64)]) {
    let Some(party_id) = world.players.get(&id).and_then(|player| player.party_id) else { return };
    let Some(party) = world.parties.get_mut(&party_id) else { return };
    if !party.is_leader(id) {
        return;
    }
    match action {
        ACTION_RESET => {
            party.analyzer.clear();
            party.analyzer_since = now_seconds();
        }
        ACTION_PRICE_TYPE => {
            party.price_type = match (price_type, party.price_type) {
                (Some(0), _) | (None, PriceType::Leader) => PriceType::Market,
                _ => PriceType::Leader,
            };
        }
        ACTION_PRICES => {
            if let Some(player) = world.players.get_mut(&id) {
                player.item_prices.extend(prices.iter().copied());
            }
        }
        _ => return,
    }
    tell(world, party_id);
}

fn worth(world: &GameWorld, party: PartyId, items: &HashMap<u16, u64>, asked: bool) -> u64 {
    let market: &MarketPrices = &world.market_prices;
    let own = world
        .parties
        .get(&party)
        .filter(|party| party.price_type == PriceType::Leader)
        .and_then(|party| world.players.get(&party.leader))
        .map(|leader| &leader.item_prices);
    items
        .iter()
        .map(|(item_id, count)| {
            let price = own.and_then(|own| own.get(item_id)).copied();
            price.unwrap_or_else(|| market.of(*item_id, asked)).saturating_mul(*count)
        })
        .fold(0, u64::saturating_add)
}

fn tell(world: &GameWorld, party_id: PartyId) {
    let Some(party) = world.parties.get(&party_id) else { return };
    let mut entries: Vec<_> = party.analyzer.iter().collect();
    entries.sort_by_key(|(id, _)| **id);
    let rows: Vec<_> = entries
        .iter()
        .map(|(&id, entry)| {
            let loot = worth(world, party_id, &entry.loot, false);
            let supplies = worth(world, party_id, &entry.supplies, true);
            (id, party.is_member(id), loot, supplies, entry.damage, entry.healing)
        })
        .collect();
    let names: Vec<_> = entries.iter().map(|(&id, entry)| (id, entry.name.clone())).collect();
    let passed = now_seconds().saturating_sub(party.analyzer_since) as u32;
    for &member in &party.members {
        send_packet(world, member, |msg| {
            send::send_party_analyzer(msg, passed, party.leader, party.price_type as u8, &rows, &names);
        });
    }
}

/// Tell the parties where something changed. Called every tick.
pub fn update(world: &mut GameWorld) {
    if world.tick_count % INTERVAL != 0 {
        return;
    }
    let changed: Vec<PartyId> = world
        .parties
        .iter_mut()
        .filter_map(|(id, party)| std::mem::take(&mut party.analyzer_changed).then_some(*id))
        .collect();
    for party in changed {
        tell(world, party);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::player::party::Party;
    use crate::creatures::player::Player;

    #[test]
    fn members_count_together_and_the_leader_names_the_prices() {
        const GEM: u16 = 63_010;
        let mut world = GameWorld::default();
        let mut receivers = Vec::new();
        for id in [1, 2] {
            let mut player = Player::new(id, id);
            player.party_id = Some(1);
            world.players.insert(id, player);
            let (sender, receiver) = tokio::sync::mpsc::unbounded_channel();
            world.player_senders.insert(id, sender);
            receivers.push(receiver);
        }
        let mut party = Party::new(1);
        party.members.push(2);
        world.parties.insert(1, party);
        note(&mut world, 2, Event::Loot { item_id: GEM, count: 3 });
        note(&mut world, 2, Event::Loot { item_id: 3031, count: 50 });
        note(&mut world, 2, Event::Damage(70));
        note(&mut world, 1, Event::Healing(30));
        act(&mut world, 2, ACTION_RESET, None, &[]);
        assert_eq!(world.parties[&1].analyzer.len(), 2, "only the leader resets it");
        let loot = |world: &GameWorld| worth(world, 1, &world.parties[&1].analyzer[&2].loot, false);
        act(&mut world, 1, ACTION_PRICES, None, &[(GEM, 1000)]);
        assert_eq!(loot(&world), 50, "it starts with the prices of the market");
        act(&mut world, 1, ACTION_PRICE_TYPE, None, &[]);
        assert_eq!(loot(&world), 3050);
        let mut told = || receivers.iter_mut().map(|receiver| std::iter::from_fn(|| receiver.try_recv().ok()).count()).collect::<Vec<_>>();
        assert_eq!(told(), [2, 2], "at once");
        update(&mut world);
        assert_eq!(told(), [1, 1], "what was noted before");
        update(&mut world);
        assert_eq!(told(), [0, 0], "nothing changed");
        act(&mut world, 1, ACTION_RESET, None, &[]);
        assert!(world.parties[&1].analyzer.is_empty());
    }
}
