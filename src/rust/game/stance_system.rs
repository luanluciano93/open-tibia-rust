//! World side of the 15.25 "Vocation Balancing": stance packets, spell unlock
//! banners and the damage rules that depend on both creatures of a hit.
//!
//! The per-player state lives in `creatures/player/stance.rs`; the C++ side is
//! spread over `Player`, `Combat` and `Game::combatChangeHealth`.

use crate::creatures::player::stance::{Stance, VOCATION_DRUID, VOCATION_SORCERER};
use crate::creatures::player::Player;
use crate::game::condition_system::{Condition, ConditionType, COMBAT_ID};
use crate::game::game::{GameWorld, WorldToPlayerMessage};
use crate::network::output::OutputMessage;
use crate::server::protocol::protocolgame::send;
use crate::utils::definitions::CreatureId;

/// `BANNER_TYPE_WEEKLY_TASK_ANY_CREATURE` (C++ `Banner_t`).
pub const BANNER_WEEKLY_TASK_ANY_CREATURE: u8 = 15;

/// Sap Strength and Expose Weakness last 10 s (200 ticks) and refresh on hit.
const CRIPPLING_AURA_TICKS: u32 = 200;
/// Their sub ids (C++ `AttrSubId_t`).
const SAP_STRENGTH: u32 = 18;
const EXPOSE_WEAKNESS: u32 = 19;
/// Mana Buffer charges its extra 25% at most once every 2 s.
const MANA_BUFFER_TAX_TICKS: u64 = 40;

pub fn send_packet(world: &GameWorld, player_id: CreatureId, write: impl FnOnce(&mut OutputMessage)) {
    let mut msg = OutputMessage::new();
    write(&mut msg);
    world.send_to_player(
        player_id,
        WorldToPlayerMessage::RawMessage {
            data: msg.as_bytes().to_vec(),
        },
    );
}

/// Resend the highlighted stances and the skills they change.
pub fn send_stances(world: &GameWorld, player_id: CreatureId) {
    let Some(player) = world.players.get(&player_id) else {
        return;
    };
    let ids = player.active_stance_spell_ids();
    let player = player.clone();
    send_packet(world, player_id, |msg| send::send_stance_protocol(msg, &ids));
    world.send_to_player(player_id, WorldToPlayerMessage::SkillsUpdate { player });
}

/// "New Spell Unlocked" for every spell the advance made available, except the
/// ones that have to be learned (C++ `checkSpellUnlocksOnAdvance`).
pub fn check_spell_unlocks(
    world: &GameWorld,
    player_id: CreatureId,
    old: (u32, u32),
    new: (u32, u32),
) {
    let Some(player) = world.players.get(&player_id) else {
        return;
    };
    let vocation = player.vocation_name();
    for spell_id in crate::game::spell_registry::spells_unlocked_between(vocation, old, new) {
        send_packet(world, player_id, |msg| send::send_banner_spell(msg, spell_id));
    }
}

/// Shrines the monk honoured in The Way of the Monk.
pub fn monk_shrines(player: &Player) -> i32 {
    crate::game::kv_store::scoped("player")
        .scoped(&player.id.to_string())
        .scoped("quests")
        .scoped("the_way_of_the_monk_quest")
        .get("shrineCounter")
        .and_then(|value| value.as_f64())
        .map_or(0, |shrines| (shrines as i32).clamp(0, 255))
}

/// Refresh the sorcerer's crippling aura on an enemy that was just damaged.
pub fn apply_crippling_aura(world: &mut GameWorld, attacker: CreatureId, target: CreatureId) {
    const DAMAGE_DEALT_PERCENT: u8 = 56;
    const ABSORB_PERCENT: [u8; 4] = [63, 64, 65, 66];
    let Some(stance) = world.players.get(&attacker).map(|player| player.stance) else {
        return;
    };
    let mut aura = Condition::new(ConditionType::Attributes, CRIPPLING_AURA_TICKS)
        .with_condition_id(COMBAT_ID)
        .with_sub_id(match stance {
            Stance::SapStrength => SAP_STRENGTH,
            Stance::ExposeWeakness => EXPOSE_WEAKNESS,
            _ => return,
        });
    aura.owner = attacker;
    if stance == Stance::SapStrength {
        aura.set_param(DAMAGE_DEALT_PERCENT, 90);
    } else {
        // Fire, energy, ice and earth.
        for param in ABSORB_PERCENT {
            aura.set_param(param, -8);
        }
    }
    world.add_condition(target, aura);
}

/// Mana Buffer: a sorcerer or druid pays 8 mana per point of overkill (plus 25%
/// of the maximum mana, at most once every 2 s) and stays at 1 HP. Returns
/// whether the mana was there.
pub fn pay_mana_buffer(world: &mut GameWorld, target: CreatureId, overkill: i32, tick: u64) -> bool {
    let (Some(player), Some(creature)) =
        (world.players.get_mut(&target), world.creatures.get_mut(&target))
    else {
        return false;
    };
    if !matches!(player.base_vocation(), VOCATION_SORCERER | VOCATION_DRUID) {
        return false;
    }
    let taxed = player.mana_buffer_tax_tick <= tick;
    let tax = if taxed { (f64::from(creature.mana_max) * 0.25) as i64 } else { 0 };
    let cost = i64::from(overkill) * 8 + tax;
    if i64::from(creature.mana) < cost {
        return false;
    }
    if taxed {
        player.mana_buffer_tax_tick = tick + MANA_BUFFER_TAX_TICKS;
    }
    creature.mana -= cost as i32;
    player.mana = creature.mana;
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::creature::Creature;
    use crate::enums::combat::CombatType;
    use crate::enums::creature::{CreatureType, VocationType};
    use crate::utils::definitions::Position;

    fn world_with_players(vocations: &[VocationType]) -> GameWorld {
        let mut world = GameWorld::default();
        for (i, &vocation) in vocations.iter().enumerate() {
            let id = i as CreatureId + 1;
            let mut creature = Creature::new(id, format!("P{id}"), CreatureType::Player);
            creature.position = Position::new(100 + 3 * i as u16, 100, 7);
            creature.health = 100;
            creature.health_max = 100;
            creature.mana = 1000;
            creature.mana_max = 1000;
            world.add_creature(creature);
            let mut player = Player::new(id, 1);
            player.vocation = vocation;
            world.players.insert(id, player);
        }
        world
    }

    #[test]
    fn mana_buffer_pays_for_the_overkill_and_taxes_once() {
        let mut world = world_with_players(&[VocationType::Druid]);
        // 11 points -> 88 mana, plus 250 of tax.
        assert!(pay_mana_buffer(&mut world, 1, 11, 0));
        assert_eq!(world.creatures[&1].mana, 662);
        // No tax inside the 2 seconds.
        assert!(pay_mana_buffer(&mut world, 1, 10, 39));
        assert_eq!(world.creatures[&1].mana, 582);
        // Not enough mana: nothing is charged.
        assert!(!pay_mana_buffer(&mut world, 1, 500, 100));
        assert_eq!(world.creatures[&1].mana, 582);
    }

    #[test]
    fn mana_buffer_is_only_for_mages() {
        let mut world = world_with_players(&[VocationType::Knight]);
        assert!(!pay_mana_buffer(&mut world, 1, 11, 0));
    }

    #[test]
    fn crippling_auras_refresh_and_expire() {
        const FIRE: usize = CombatType::FireDamage as usize;
        let mut world = world_with_players(&[VocationType::Sorcerer, VocationType::Knight]);
        world.players.get_mut(&1).unwrap().stance = Stance::ExposeWeakness;
        apply_crippling_aura(&mut world, 1, 2);
        apply_crippling_aura(&mut world, 1, 2);
        assert_eq!(world.creatures[&2].absorb_percent[FIRE], -8);

        world.players.get_mut(&1).unwrap().stance = Stance::SapStrength;
        apply_crippling_aura(&mut world, 1, 2);
        assert_eq!(world.creatures[&2].get_buff(0), 90);

        for _ in 0..CRIPPLING_AURA_TICKS {
            crate::game::condition_system::process_conditions(&mut world);
        }
        assert_eq!(world.creatures[&2].absorb_percent[FIRE], 0);
        assert_eq!(world.creatures[&2].get_buff(0), 100);
    }
}
