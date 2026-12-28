//! The fight, tick by tick: who attacks now and what a death leaves.
//!
//! The attacks live in [`monster_attack`] and [`weapon_attack`], the hits in
//! [`crate::game::hit`]. Maps to C++ `Game::checkCreatureAttack` and
//! `Creature::onDeath`.

use std::time::Instant;

use crate::game::game::{GameWorld, WorldToPlayerMessage};
use crate::game::{creature_control, monster_attack, weapon_attack};
use crate::utils::definitions::{CreatureId, Position};

/// Let every creature with a target attack.
///
/// Goes through `world.combat_active`, kept in step by whoever changes
/// `attack_target`, and not through the tens of thousands of creatures of the
/// map. Entries left behind are dropped here.
pub fn process_combat(world: &mut GameWorld) {
    let start = Instant::now();
    // The attacks change the set.
    let candidates: Vec<CreatureId> = world.combat_active.iter().copied().collect();
    let mut attackers = Vec::with_capacity(candidates.len());
    for &id in &candidates {
        match world.creatures.get(&id).and_then(|creature| creature.attack_target) {
            Some(target) => attackers.push((id, target)),
            None => {
                world.combat_active.remove(&id);
            }
        }
    }
    let metrics = crate::metrics::GLOBAL_METRICS.get();
    if let Some(metrics) = metrics {
        metrics.record_combat_snapshot(start.elapsed().as_micros() as u64);
        metrics.record_combat_candidates(candidates.len() as u64);
    }

    let (mut monsters_us, mut players_us) = (0, 0);
    for (id, target) in attackers {
        if !world.creatures.get(&target).is_some_and(|creature| creature.is_alive()) {
            if let Some(creature) = world.creatures.get_mut(&id) {
                creature.attack_target = None;
                creature.follow_target = None;
            }
            world.combat_active.remove(&id);
            continue;
        }
        let start = Instant::now();
        if world.monsters.contains_key(&id) {
            monster_attack::process(world, id, target);
            monsters_us += start.elapsed().as_micros() as u64;
        } else if world.players.contains_key(&id) {
            weapon_attack::attack(world, id, target);
            players_us += start.elapsed().as_micros() as u64;
        }
    }
    if let Some(metrics) = metrics {
        metrics.record_combat_monster(monsters_us);
        metrics.record_combat_player(players_us);
    }
}

pub(crate) fn send_target_stats_if_player(world: &GameWorld, target_id: CreatureId, alive: bool) {
    if !alive || !world.players.contains_key(&target_id) {
        return;
    }

    if let (Some(player), Some(creature)) = (
        world.players.get(&target_id).cloned(),
        world.creatures.get(&target_id).cloned(),
    ) {
        world.send_to_player(
            target_id,
            WorldToPlayerMessage::StatsUpdate { player, creature },
        );
    }
}

/// Processa morte de uma criatura.
pub(crate) fn handle_death(
    world: &mut GameWorld,
    killer_id: CreatureId,
    target_id: CreatureId,
    _target_name: &str,
    target_pos: &Position,
) {
    world.clear_conditions(target_id);

    if world.players.contains_key(&target_id) {
        crate::game::player_death::handle_player_death(world, target_id, killer_id, *target_pos);
        return;
    }
    if !world.monsters.contains_key(&target_id) {
        return;
    }
    crate::game::monster_death::create_corpse(world, target_id, killer_id, *target_pos);
    // A script may have removed it.
    if !world.monsters.contains_key(&target_id) {
        return;
    }

    creature_leaves(world, target_id);
    let stack_pos = world
        .map
        .read()
        .get_tile(target_pos)
        .map_or(1, |tile| tile.get_creature_stack_pos(target_id));
    world.broadcast_in_range(
        target_pos,
        9,
        7,
        WorldToPlayerMessage::CreatureDisappear {
            creature_id: target_id,
            position: *target_pos,
            stack_pos,
        },
    );
    creature_control::release_attackers(world, target_id);
    creature_control::erase(world, target_id, *target_pos);
}

/// Tell the scripts of the monsters around that a creature is about to leave.
pub(crate) fn creature_leaves(world: &GameWorld, id: CreatureId) {
    if world.witnesses.is_empty() || !crate::lua::world_bridge::scripts_can_run() {
        return;
    }
    if let Some(lua) = &world.lua {
        crate::lua::monster_events::disappear(lua, id);
    }
}

pub fn handle_death_by_condition(
    world: &mut GameWorld,
    target_id: CreatureId,
    target_pos: &Position,
) {
    let target_name = world
        .creatures
        .get(&target_id)
        .map(|creature| creature.name.clone())
        .unwrap_or_default();

    handle_death(world, target_id, target_id, &target_name, target_pos);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::creature::Creature;
    use crate::creatures::monster::monster::Monster;
    use crate::creatures::player::player::Player;
    use crate::enums::creature::CreatureType;

    /// Nobody in the fight keeps a target that died, not even who only follows.
    #[test]
    fn death_clears_the_targets_and_queues_the_respawn() {
        let mut world = GameWorld::default();
        world.tick_count = 1;

        // Attacker player perseguindo o monstro.
        let mut attacker = Creature::new(100, "Knight".into(), CreatureType::Player);
        attacker.position = Position::new(100, 100, 7);
        attacker.attack_target = Some(200);
        attacker.follow_target = Some(200);
        world.add_creature(attacker);
        world.players.insert(100, Player::new(100, 1));

        // Outro monstro tambem follow-ing the soon-to-die monster (sumao).
        let mut bystander = Creature::new(150, "Pet Wolf".into(), CreatureType::Monster);
        bystander.position = Position::new(99, 100, 7);
        bystander.follow_target = Some(200);
        // Sem attack_target — so' follower passivo. Mas precisa estar em
        // combat_active para o cleanup pegar.
        world.add_creature(bystander);
        world.monsters.insert(150, Monster::new(150, "Pet Wolf".into()));

        // Vitima
        let mut victim = Creature::new(200, "Rat".into(), CreatureType::Monster);
        victim.position = Position::new(101, 100, 7);
        victim.health = 1;
        victim.health_max = 10;
        world.add_creature(victim);
        world.monsters.insert(200, Monster::new(200, "Rat".into()));
        world
            .monster_spawn_data
            .insert("rat".to_string(), (21, 0, 0, 0, 0, 0, 0, 100, 60));

        // Setup combat_active: ambos attackers/followers + vitima.
        world.combat_active.insert(100);
        world.combat_active.insert(150);
        world.combat_active.insert(200);

        // Mata o rato e ativa o cleanup.
        let pos = Position::new(101, 100, 7);
        handle_death(&mut world, 100, 200, "Rat", &pos);

        // Attacker player: ambos campos zerados via on_target_disappeared.
        let attacker = world.creatures.get(&100).expect("attacker still alive");
        assert_eq!(
            attacker.attack_target, None,
            "attack_target deve ser limpo apos handle_death"
        );
        assert_eq!(
            attacker.follow_target, None,
            "follow_target deve ser limpo (mesmo sem ser primary attacker target)"
        );

        // Bystander follower passivo: tambem limpo (combat_active hit).
        let bystander = world.creatures.get(&150).expect("bystander still alive");
        assert_eq!(
            bystander.follow_target, None,
            "follower passivo em combat_active tambem deve ter follow_target limpo"
        );
        assert!(!world.creatures.contains_key(&200) && !world.monsters.contains_key(&200));
        assert_eq!(world.respawn_queue.len(), 1);
    }
}
