//! Impact and damage input analyzers of the client.
//!
//! Maps to C++ `Player::updateImpactTracker` and `updateInputAnalyzer`.

use crate::enums::combat::CombatType;
use crate::game::game::GameWorld;
use crate::game::party_analyzer::{self, Event};
use crate::game::stance_system::send_packet;
use crate::items::item::Item;
use crate::items::item_type::get_item_type;
use crate::server::protocol::protocolgame::send;
use crate::utils::definitions::CreatureId;

const HEALING: u8 = 0;
const DAMAGE_DEALT: u8 = 1;
const DAMAGE_RECEIVED: u8 = 2;

/// Element as the client numbers it (C++ `getCipbiaElement`).
pub const fn client_element(kind: CombatType) -> u8 {
    match kind {
        CombatType::FireDamage => 1,
        CombatType::EarthDamage => 2,
        CombatType::EnergyDamage => 3,
        CombatType::IceDamage => 4,
        CombatType::HolyDamage => 5,
        CombatType::DeathDamage => 6,
        CombatType::Healing => 7,
        CombatType::DrownDamage => 8,
        CombatType::LifeDrain => 9,
        CombatType::ManaDrain => 10,
        CombatType::AgonyDamage | CombatType::NeutralDamage => 11,
        _ => 0,
    }
}

/// Healing a player did.
pub fn healed(world: &mut GameWorld, healer: CreatureId, amount: i32) {
    if amount > 0 && world.players.contains_key(&healer) {
        send_packet(world, healer, |msg| {
            send::send_update_impact_tracker(msg, HEALING, amount as u32, None);
        });
        party_analyzer::note(world, healer, Event::Healing(amount));
    }
}

/// Damage a player dealt, only for the window of that player.
pub fn show_dealt(world: &GameWorld, attacker: CreatureId, kind: CombatType, amount: i32) {
    if world.players.contains_key(&attacker) {
        let element = client_element(kind);
        send_packet(world, attacker, |msg| {
            send::send_update_impact_tracker(msg, DAMAGE_DEALT, amount as u32, Some(element));
        });
    }
}

/// Damage, for the one who dealt it and the one who took it.
pub fn damage(
    world: &mut GameWorld,
    attacker: CreatureId,
    target: CreatureId,
    kind: CombatType,
    amount: i32,
) {
    if kind == CombatType::None {
        return;
    }
    let element = client_element(kind);
    show_dealt(world, attacker, kind, amount);
    if world.players.contains_key(&attacker) {
        party_analyzer::note(world, attacker, Event::Damage(amount));
    }
    if world.players.contains_key(&target) {
        let source = world.creatures.get(&attacker).map_or("(other)", |creature| &creature.name);
        send_packet(world, target, |msg| {
            send::send_update_input_analyzer(msg, DAMAGE_RECEIVED, amount as u32, element, source);
        });
    }
}

/// Something a player looted.
pub fn looted(world: &mut GameWorld, id: CreatureId, item: &Item) {
    let name = get_item_type(item.type_id).map_or("", |kind| kind.name.as_str());
    send_packet(world, id, |msg| send::send_loot_stats(msg, item, name));
    party_analyzer::note(world, id, Event::Loot { item_id: item.type_id, count: item.count });
}
