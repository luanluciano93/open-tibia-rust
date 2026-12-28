//! World side of the 15.25 "Vocation Balancing": stance packets, spell unlock
//! banners and the damage rules that depend on both creatures of a hit.
//!
//! The per-player state lives in `creatures/player/stance.rs`; the C++ side is
//! spread over `Player`, `Combat` and `Game::combatChangeHealth`.

use crate::combat::DamageFormula;
use crate::creatures::player::stance::{
    Stance, VOCATION_DRUID, VOCATION_MONK, VOCATION_SORCERER,
};
use crate::enums::combat::{CombatOrigin, CombatType};
use crate::game::game::{GameWorld, WorldToPlayerMessage};
use crate::network::output::OutputMessage;
use crate::server::protocol::protocolgame::send;
use crate::utils::definitions::CreatureId;

/// `BANNER_TYPE_WEEKLY_TASK_ANY_CREATURE` (C++ `Banner_t`).
pub const BANNER_WEEKLY_TASK_ANY_CREATURE: u8 = 15;

/// Sap Strength and Expose Weakness last 10 s (200 ticks) and refresh on hit.
const CRIPPLING_AURA_TICKS: u64 = 200;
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

/// Divine Defiance: 15% chance to dodge an attack that is not adjacent.
pub fn dodges_attack(
    world: &GameWorld,
    attacker_id: CreatureId,
    target_id: CreatureId,
    seed: u64,
) -> bool {
    let Some(player) = world.players.get(&target_id) else {
        return false;
    };
    if player.stance != Stance::DivineDefiance {
        return false;
    }
    let (Some(attacker), Some(target)) = (
        world.creatures.get(&attacker_id),
        world.creatures.get(&target_id),
    ) else {
        return false;
    };
    let (a, t) = (attacker.position, target.position);
    let adjacent = a.z == t.z && a.x.abs_diff(t.x) <= 1 && a.y.abs_diff(t.y) <= 1;
    !adjacent && DamageFormula::roll_damage(0, 10_000, seed ^ 0xD0D6_E000) < 1500
}

/// Damage after the 15.25 modifiers that need both creatures: the two crippling
/// auras, Combat Mastery on each side and the monk shrines.
pub fn modify_damage(
    world: &GameWorld,
    attacker_id: CreatureId,
    target_id: CreatureId,
    damage_type: CombatType,
    origin: CombatOrigin,
    amount: i32,
    tick: u64,
) -> i32 {
    let mut damage = f64::from(amount);
    let attacker = world.creatures.get(&attacker_id);
    let target = world.creatures.get(&target_id);

    let elemental = matches!(
        damage_type,
        CombatType::FireDamage
            | CombatType::IceDamage
            | CombatType::EnergyDamage
            | CombatType::EarthDamage
    );
    if elemental && target.is_some_and(|c| c.expose_weakness_until > tick) {
        damage *= 1.08;
    }
    if attacker.is_some_and(|c| c.sap_strength_until > tick) {
        damage *= 0.90;
    }

    if let (Some(player), Some(target)) = (world.players.get(&attacker_id), target) {
        let bonus = player.wheel.combat_mastery_percent(
            target.health,
            target.health_max,
            player.wields_two_handed(),
        );
        damage += damage * f64::from(bonus) / 100.0;
    }
    if let (Some(player), Some(target)) = (world.players.get(&target_id), target) {
        let reduction = player
            .wheel
            .combat_mastery_percent(target.health, target.health_max, player.has_real_shield())
            .min(50);
        damage -= damage * f64::from(reduction) / 100.0;

        // The Way of the Monk: 2% less melee damage per honoured shrine.
        if origin == CombatOrigin::Melee && player.base_vocation() == VOCATION_MONK {
            let shrines = crate::game::kv_store::get(&format!(
                "player.{}.quests.the_way_of_the_monk_quest.shrineCounter",
                player.id
            ))
            .and_then(|value| value.as_f64())
            .unwrap_or(0.0);
            damage -= damage * (shrines * 2.0).clamp(0.0, 20.0) / 100.0;
        }
    }
    damage as i32
}

/// Refresh the sorcerer's crippling aura on an enemy that was just damaged.
pub fn apply_crippling_aura(
    world: &mut GameWorld,
    attacker_id: CreatureId,
    target_id: CreatureId,
    tick: u64,
) {
    let Some(stance) = world.players.get(&attacker_id).map(|p| p.stance) else {
        return;
    };
    let Some(target) = world.creatures.get_mut(&target_id) else {
        return;
    };
    match stance {
        Stance::SapStrength => target.sap_strength_until = tick + CRIPPLING_AURA_TICKS,
        Stance::ExposeWeakness => target.expose_weakness_until = tick + CRIPPLING_AURA_TICKS,
        _ => {}
    }
}

/// Mana Buffer: a sorcerer or druid pays 8 mana per point of overkill (plus 25%
/// of the maximum mana, at most once every 2 s) and stays at 1 HP. Returns
/// whether the hit was survived.
pub fn try_mana_buffer(
    world: &mut GameWorld,
    target_id: CreatureId,
    damage: i32,
    tick: u64,
) -> bool {
    let Some(player) = world.players.get_mut(&target_id) else {
        return false;
    };
    if !matches!(player.base_vocation(), VOCATION_SORCERER | VOCATION_DRUID) {
        return false;
    }
    let Some(creature) = world.creatures.get_mut(&target_id) else {
        return false;
    };
    if creature.health <= 0 || damage < creature.health {
        return false;
    }
    let overkill = i64::from(damage) - i64::from(creature.health) + 1;
    let taxed = player.mana_buffer_tax_tick <= tick;
    let tax = if taxed {
        (f64::from(creature.mana_max) * 0.25) as i64
    } else {
        0
    };
    let cost = overkill * 8 + tax;
    if i64::from(creature.mana) < cost {
        return false;
    }
    if taxed {
        player.mana_buffer_tax_tick = tick + MANA_BUFFER_TAX_TICKS;
    }
    creature.mana -= cost as i32;
    creature.health = 1;
    player.mana = creature.mana;
    player.health = 1;
    true
}

/// Damage absorbed by mana and the mana it costs. Without the Magic Shield
/// spell the shield comes from an energy ring, which costs 2 mana per point.
pub fn mana_shield_absorb(from_spell: bool, mana: i32, damage: i32) -> (i32, i32) {
    let cost = if from_spell { 1 } else { 2 };
    let absorbed = (mana.max(0) / cost).min(damage);
    (absorbed, absorbed * cost)
}

/// Healing of a player's own spell after the Wheel of Destiny perks reworked in
/// 15.25: Battle Healing and Blessing of the Grove, which can also critical.
pub fn spell_healing(
    world: &GameWorld,
    caster_id: CreatureId,
    target_id: CreatureId,
    amount: i32,
    seed: u64,
) -> i32 {
    let Some(player) = world.players.get(&caster_id) else {
        return amount;
    };
    let mut healing =
        (f64::from(amount) * player.wheel.battle_healing_multiplier(player.has_real_shield()))
            .round();

    use crate::creatures::player::wheel::WheelRevelationPerk;
    if player.wheel.get_revelation_perk(WheelRevelationPerk::BlessingOfTheGrove as usize) > 0 {
        let percent = world
            .creatures
            .get(&target_id)
            .map(|c| i32::from(c.health_percent()))
            .unwrap_or(100);
        let bonus = player
            .wheel
            .check_blessing_grove_healing(caster_id == target_id, percent);
        healing += healing * bonus / 100.0;

        let chance = player.skills.get(7).map(|s| i32::from(s.level)).unwrap_or(0)
            + player.get_equipment_skill_bonus(7);
        if chance > 0 && i32::from(DamageFormula::roll_percent(seed ^ 0xC417)) < chance {
            let extra = player.skills.get(8).map(|s| i32::from(s.level)).unwrap_or(0)
                + player.get_equipment_skill_bonus(8);
            healing += healing * f64::from(extra) / 100.0;
        }
    }
    healing as i32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::creature::Creature;
    use crate::creatures::player::Player;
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
        assert!(!try_mana_buffer(&mut world, 1, 99, 0), "not lethal");
        // overkill = 110 - 100 + 1 = 11 -> 88 mana, plus 250 of tax.
        assert!(try_mana_buffer(&mut world, 1, 110, 0));
        assert_eq!(world.creatures[&1].health, 1);
        assert_eq!(world.creatures[&1].mana, 662);
        // 1 HP, overkill 10 -> 80, no tax inside the 2 seconds.
        assert!(try_mana_buffer(&mut world, 1, 10, 39));
        assert_eq!(world.creatures[&1].mana, 582);
        // Not enough mana: dies normally and nothing is charged.
        assert!(!try_mana_buffer(&mut world, 1, 500, 100));
        assert_eq!(world.creatures[&1].mana, 582);
    }

    #[test]
    fn mana_buffer_is_only_for_mages() {
        let mut world = world_with_players(&[VocationType::Knight]);
        assert!(!try_mana_buffer(&mut world, 1, 110, 0));
    }

    #[test]
    fn energy_ring_costs_twice_as_much_as_the_spell() {
        assert_eq!(mana_shield_absorb(true, 100, 60), (60, 60));
        assert_eq!(mana_shield_absorb(false, 100, 60), (50, 100));
        assert_eq!(mana_shield_absorb(false, 0, 60), (0, 0));
    }

    #[test]
    fn crippling_auras_expire() {
        let mut world = world_with_players(&[VocationType::Sorcerer, VocationType::Knight]);
        let hit = |world: &GameWorld, from, to, kind, tick| {
            modify_damage(world, from, to, kind, CombatOrigin::Spell, 1000, tick)
        };
        world.players.get_mut(&1).unwrap().stance = Stance::ExposeWeakness;
        apply_crippling_aura(&mut world, 1, 2, 10);
        assert_eq!(hit(&world, 1, 2, CombatType::FireDamage, 11), 1080);
        assert_eq!(hit(&world, 1, 2, CombatType::DeathDamage, 11), 1000);
        assert_eq!(hit(&world, 1, 2, CombatType::FireDamage, 210), 1000);

        world.players.get_mut(&1).unwrap().stance = Stance::SapStrength;
        apply_crippling_aura(&mut world, 1, 2, 10);
        assert_eq!(hit(&world, 2, 1, CombatType::PhysicalDamage, 11), 900);
    }

    #[test]
    fn divine_defiance_dodges_only_distant_attackers() {
        let mut world = world_with_players(&[VocationType::Paladin, VocationType::Knight]);
        world.players.get_mut(&1).unwrap().stance = Stance::DivineDefiance;
        let dodges = |world: &GameWorld| {
            (0..10_000u64)
                .filter(|&seed| dodges_attack(world, 2, 1, seed))
                .count()
        };
        let far = dodges(&world);
        assert!((1300..1700).contains(&far), "esperado ~15%, veio {far}");
        world.creatures.get_mut(&2).unwrap().position = Position::new(101, 101, 7);
        assert_eq!(dodges(&world), 0);
        world.creatures.get_mut(&2).unwrap().position = Position::new(100, 100, 6);
        assert!(dodges(&world) > 0, "outro andar nao e adjacente");
    }
}
