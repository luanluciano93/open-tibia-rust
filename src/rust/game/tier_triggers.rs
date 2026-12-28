//! Momentum of the helmet and transcendence of the legs: what classified
//! equipment sets off by itself during a fight, checked once a second.
//! C++ `Player::triggerMomentum` and `Player::triggerTranscendence`.

use rand::Rng;

use crate::creatures::player::combat_state::now_ms;
use crate::creatures::player::player::Player;
use crate::creatures::player::wheel::WheelOnThink;
use crate::game::condition_system::{self, Condition, ConditionType, Effect};
use crate::game::game::{send_stats_update, GameWorld};
use crate::game::hit::show_effect;
use crate::items::item::Item;
use crate::network::output::OutputMessage;
use crate::server::protocol::protocolgame::send;
use crate::utils::definitions::{CreatureId, Outfit};

const HEAD: u8 = 1;
const LEGS: u8 = 7;
const FEET: u8 = 8;
const EFFECT_HOURGLASS: u16 = 232;
const EFFECT_AVATAR: u16 = 244;
const MESSAGE_ATTENTION: u8 = 48;
const GROUP_SUPPORT: u8 = 3;
const MOMENTUM_MS: u64 = 2_000;
const AGGRESSIVE_MS: i64 = 2_000;

/// The chance of a piece in percent, raised by the amplification of the boots.
fn chance(player: &Player, slot: u8, of: fn(&Item) -> f64) -> Option<f64> {
    let item = player.get_inventory_item(slot).filter(|item| item.tier > 0)?;
    let boots = player.get_inventory_item(FEET);
    Some(of(item) * (1.0 + boots.map_or(0.0, Item::get_amplification_chance) / 100.0))
}

/// Both only happen in the even seconds.
fn triggers(chance: f64, now: i64) -> bool {
    (now / 1000) % 2 == 0
        && chance > 0.0
        && f64::from(rand::thread_rng().gen_range(0..=10_000)) / 100.0 < chance
}

/// Once a second for every player.
pub fn think(world: &mut GameWorld) {
    let now = now_ms();
    let mut momentum = Vec::new();
    let mut transcendence = Vec::new();
    let mut ended = Vec::new();
    for (&id, player) in &mut world.players {
        if player.combat.avatar_until_ms.is_some_and(|until| until <= now) {
            player.combat.avatar_until_ms = None;
            ended.push(id);
        }
        let head = chance(player, HEAD, Item::get_momentum_chance)
            .map(|chance| chance + player.wheel.momentum);
        if head.is_some_and(|chance| triggers(chance, now)) {
            momentum.push(id);
        }
        let aggressive = now - player.combat.last_aggressive_ms < AGGRESSIVE_MS;
        let up = player.wheel.get_on_think_timer(WheelOnThink::AvatarForge as usize) > now;
        if aggressive
            && !up
            && chance(player, LEGS, Item::get_transcendence_chance)
                .is_some_and(|chance| triggers(chance, now))
        {
            transcendence.push(id);
        }
    }
    for id in ended {
        show_player(world, id);
    }
    for id in transcendence {
        if !in_protection_zone(world, id) {
            start_avatar(world, id, now);
        }
    }
    for id in momentum {
        let fighting = world
            .creatures
            .get(&id)
            .is_some_and(|creature| creature.has_active_condition(ConditionType::InFight));
        if fighting && !in_protection_zone(world, id) {
            shorten_cooldowns(world, id);
        }
    }
}

fn in_protection_zone(world: &GameWorld, id: CreatureId) -> bool {
    let Some(creature) = world.creatures.get(&id) else {
        return true;
    };
    world.map.read().get_tile(&creature.position).is_some_and(|tile| tile.is_protection_zone())
}

fn show_player(world: &mut GameWorld, id: CreatureId) {
    world.send_skills_update(id);
    send_stats_update(world, id);
}

/// Two seconds less for every spell, and for the groups above support.
fn shorten_cooldowns(world: &mut GameWorld, id: CreatureId) {
    let now = world.tick_count;
    let Some(player) = world.players.get_mut(&id) else {
        return;
    };
    let shorten = |expires: &mut u64| {
        *expires = expires.saturating_sub(MOMENTUM_MS / 50).max(now);
        (*expires - now) as u32 * 50
    };
    let mut packets = OutputMessage::new();
    for (&spell, expires) in player.spell_cooldowns.iter_mut().filter(|(_, e)| **e > now) {
        send::send_spell_cooldown(&mut packets, spell, shorten(expires));
    }
    let groups = player.spell_group_cooldowns.iter_mut();
    for (&group, expires) in groups.filter(|(group, e)| **group > GROUP_SUPPORT && **e > now) {
        send::send_spell_group_cooldown(&mut packets, group, shorten(expires));
    }
    world.send_raw(id, &packets);
    if let Some(position) = world.creatures.get(&id).map(|creature| creature.position) {
        show_effect(world, position, EFFECT_HOURGLASS);
    }
    world.send_text_message(id, MESSAGE_ATTENTION, "Momentum was triggered.");
}

fn start_avatar(world: &mut GameWorld, id: CreatureId, now: i64) {
    let duration = crate::config::get_integer("transcendenceAvatarDuration");
    let Some(player) = world.players.get_mut(&id) else {
        return;
    };
    let look_type = crate::io::xml::get_vocation(player.vocation as u16)
        .map_or(0, |vocation| vocation.avatar_look_type);
    player.wheel.set_on_think_timer(WheelOnThink::AvatarForge as usize, now + duration);
    player.combat.avatar_until_ms = Some(now + duration);
    let outfit = Outfit { look_type, ..Outfit::default() };
    let ticks = condition_system::ms_to_ticks(duration as i32);
    let illusion =
        Condition::new(ConditionType::Outfit, ticks).with_effect(Effect::Outfit(outfit));
    condition_system::add(world, id, illusion);
    if let Some(position) = world.creatures.get(&id).map(|creature| creature.position) {
        show_effect(world, position, EFFECT_AVATAR);
    }
    show_player(world, id);
    world.send_text_message(id, MESSAGE_ATTENTION, "Transcendence was triggered.");
    world.send_gift_of_life_cooldown(id);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::creature::Creature;
    use crate::enums::creature::CreatureType;
    use crate::utils::definitions::Position;

    const ID: CreatureId = 0x1000_0001;

    fn world() -> GameWorld {
        let (_, receiver) = tokio::sync::mpsc::unbounded_channel();
        let mut world = GameWorld::new(receiver);
        let mut creature = Creature::new(ID, "Tester".into(), CreatureType::Player);
        creature.position = Position::new(100, 100, 7);
        creature.conditions.push(Condition::new(ConditionType::InFight, 200));
        world.creatures.insert(ID, creature);
        world.players.insert(ID, Player::new(1, 1));
        world
    }

    #[test]
    fn momentum_takes_two_seconds_from_spells_and_special_groups() {
        let mut world = world();
        world.tick_count = 1_000;
        let player = world.players.get_mut(&ID).expect("player");
        player.spell_cooldowns.extend([(1, 1_100), (2, 1_010)]);
        player.spell_group_cooldowns.extend([(1, 1_100), (8, 1_100)]);
        shorten_cooldowns(&mut world, ID);
        let player = &world.players[&ID];
        assert_eq!((player.spell_cooldowns[&1], player.spell_cooldowns[&2]), (1_060, 1_000));
        let groups = &player.spell_group_cooldowns;
        assert_eq!((groups[&1], groups[&8]), (1_100, 1_060), "the attack group stays");
    }

    #[test]
    fn transcendence_gives_the_strongest_avatar_for_a_while() {
        use crate::creatures::player::wheel::WheelAvatarSkill;
        let mut world = world();
        let now = now_ms();
        start_avatar(&mut world, ID, now);
        let player = &world.players[&ID];
        assert!(player.avatar_skill(WheelAvatarSkill::CriticalChance) > 0);
        assert!(world.creatures[&ID].has_active_condition(ConditionType::Outfit));
        world.players.get_mut(&ID).expect("player").combat.avatar_until_ms = Some(now - 1);
        think(&mut world);
        assert_eq!(world.players[&ID].combat.avatar_until_ms, None);
    }

    #[test]
    fn nothing_happens_without_a_tier() {
        let mut player = Player::new(1, 1);
        assert_eq!(chance(&player, HEAD, Item::get_momentum_chance), None);
        player.inventory[usize::from(HEAD)] = Some(Item::from_type_with_id(0, 3351, 1));
        assert_eq!(chance(&player, HEAD, Item::get_momentum_chance), None);
    }
}
