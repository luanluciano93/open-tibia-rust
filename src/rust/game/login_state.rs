//! What the client gets of a player that enters the world, in the order of the
//! C++ `ProtocolGame::sendAddCreature`. The map goes ahead, see `game::sight`.

use crate::creatures::player::Player;
use crate::game::game::GameWorld;
use crate::game::spell_registry;
use crate::game::stance_system::send_packet;
use crate::game::vip;
use crate::io::xml::get_vocation;
use crate::server::protocol::protocolgame::send;
use crate::server::protocol::protocolgame::view_context::PlayerViewContext;
use crate::utils::definitions::CreatureId;

/// Windows the client of CipSoft can have open.
const CLIENT_WINDOWS: u8 = 32;

/// The spells of the vocation; 0 stands for one that still has to be learned.
fn spell_list(player: &Player) -> Vec<u16> {
    let vocation = get_vocation(player.vocation as u16).map(|vocation| vocation.name.as_str());
    let spells = spell_registry::spells_of_vocation(vocation.unwrap_or_default());
    let known = |spell: &spell_registry::SpellData| {
        !spell.need_learn || (player.has_learned_spell(&spell.name) && player.wheel.spell_grade(&spell.name) > 0)
    };
    spells.iter().map(|spell| if known(spell) { spell.spell_id } else { 0 }).collect()
}

pub(crate) fn send_basic_data(world: &GameWorld, id: CreatureId) {
    let Some(player) = world.players.get(&id) else { return };
    let magic_shield = get_vocation(player.vocation as u16).is_some_and(|vocation| vocation.magic_shield);
    let spells = spell_list(player);
    send_packet(world, id, |msg| send::send_basic_data(msg, player, &spells, magic_shield, player.is_access()));
}

/// 0xF5, by which the client knows what its action bars can use.
pub(crate) fn send_carried_ids(world: &GameWorld, id: CreatureId) -> Option<bool> {
    let player = world.players.get(&id)?;
    // The eleven slots come first, by their numbers.
    let slots: Vec<(u16, u8)> = (1..=11).map(|slot| (slot, 0)).collect();
    let carried = player.carried_by_tier().into_iter();
    let carried: Vec<_> = carried.map(|((id, tier), count)| (id, tier, count)).collect();
    send_packet(world, id, |msg| send::send_inventory_ids(msg, &slots, &carried));
    Some(true)
}

/// Status of the monk and stances, before anything else.
pub(crate) fn send_before_world(world: &GameWorld, id: CreatureId) {
    let Some(player) = world.players.get(&id) else { return };
    send_packet(world, id, |msg| {
        send::send_stance_protocol(msg, &player.active_stance_spell_ids());
        send::send_harmony_protocol(msg, player.combat.harmony);
    });
}

pub(crate) fn send_after_world(world: &mut GameWorld, id: CreatureId) {
    let (Some(player), Some(creature)) = (world.players.get(&id), world.creatures.get(&id)) else { return };
    let price = |key| crate::config::get_integer(key).clamp(0, 255) as u8;
    let guild_bank = world.guild_bank_balance(player);
    let clock = crate::game::world_clock::now();
    let view = PlayerViewContext::new(id, player.group_id);
    send_packet(world, id, send::send_disable_login_music);
    world.shown.forget(id);
    (1..=11).for_each(|slot| world.refresh_slot(id, slot));
    send_packet(world, id, |msg| {
        send::send_player_stats(msg, player, creature);
        send::send_player_skills(msg, player);
        send::send_bless_status(msg, player);
        send::send_premium_trigger(msg);
    });
    crate::game::item_prices::log_in(world, id);
    let Some(player) = world.players.get(&id) else { return };
    send_packet(world, id, |msg| {
        let (bonus, list) = (price("preyBonusRerollPrice"), price("preySelectListPrice"));
        send::send_prey_prices(msg, player.prey_reroll_price(), bonus, list);
        for slot in &player.prey.slots {
            send::send_prey_data(msg, slot, player.is_premium());
        }
        send::send_resources_balance(msg, player, guild_bank);
    });
    world.send_charm_balances(id);
    send_packet(world, id, |msg| {
        send::send_forging_data(msg, &crate::items::classification::all(), player.forge.dust_limit);
    });
    world.show_task_board_on_login(id);
    let Some(creature) = world.creatures.get(&id) else { return };
    send_packet(world, id, |msg| {
        send::send_world_light(msg, clock.level(), crate::game::world_clock::LIGHT_COLOR);
        send::send_creature_light(msg, &view, id, &creature.shown_light());
    });
    vip::send_all(world, id);
    world.keep_loot_in_main_backpack(id);
    world.tell_carried_to(id);
    let Some(player) = world.players.get(&id) else { return };
    send_basic_data(world, id);
    world.send_houses_info(id);
    world.send_gift_of_life_cooldown(id);
    let otclient = player.client.is_otclient();
    send_packet(world, id, |msg| {
        send::send_client_check(msg);
        send::send_game_news(msg);
    });
    crate::game::condition_system::send_icons(world, id);
    send_packet(world, id, |msg| {
        for window in (0..CLIENT_WINDOWS).filter(|_| !otclient) {
            send::send_empty_container(msg, window);
            send::send_close_container(msg, window);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::creature::Creature;
    use crate::enums::creature::CreatureType;
    use crate::game::game::WorldToPlayerMessage;

    #[test]
    fn the_character_comes_before_its_friends_and_the_windows() {
        let mut world = GameWorld::default();
        world.creatures.insert(1, Creature::new(1, "Ana".into(), CreatureType::Player));
        world.players.insert(1, Player::new(1, 1));
        let (sender, mut screen) = tokio::sync::mpsc::unbounded_channel();
        world.player_senders.insert(1, sender);
        send_before_world(&world, 1);
        send_after_world(&mut world, 1);
        let mut first_bytes = Vec::new();
        while let Ok(message) = screen.try_recv() {
            if let WorldToPlayerMessage::RawMessage { data } = message {
                first_bytes.push(data[0]);
            }
        }
        // Monk, music, prey prices, task board, light, friends, items and last the windows.
        for order in [0xC1, 0x85, 0xE9, 0x82, 0xF5, 0xC0, 0x9F, 0x63, 0x6E].windows(2) {
            let place = |byte| first_bytes.iter().position(|first| *first == byte);
            assert!(place(order[0]).is_some() && place(order[0]) < place(order[1]), "{order:x?} in {first_bytes:x?}");
        }
    }
}
