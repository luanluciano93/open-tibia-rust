//! Who gets what from a death: the damage map, the experience and the killers.
//! C++ `Creature::onDeath`.

use std::cell::RefCell;
use std::collections::HashMap;

use crate::creatures::monster::monster::get_monster_type;
use crate::game::game::{GameWorld, WorldToPlayerMessage};
use crate::lua::creature_events::{self, Killers};
use crate::utils::definitions::{CreatureId, Position};

/// Note who took the health of `target` (C++ `Creature::addDamagePoints`) and,
/// against a hostile monster, that the attacker is active in the party
/// (`Player::onAttackedCreatureDrainHealth`).
pub fn record_damage(world: &mut GameWorld, attacker: CreatureId, target: CreatureId, amount: i32) {
    if amount <= 0 || attacker == target {
        return;
    }
    if let Some(creature) = world.creatures.get_mut(&target) {
        creature.record_damage(attacker, amount.into());
    }
    let hostile = world.creatures.get(&target).is_some_and(|creature| {
        creature.is_monster()
            && crate::creatures::monster::monster::get_monster_type(&creature.name)
                .is_some_and(|kind| kind.is_hostile)
    });
    let party = world.players.get(&attacker).and_then(|player| player.party_id);
    if let Some(party) = party.filter(|_| hostile).and_then(|id| world.parties.get_mut(&id)) {
        party.last_action.insert(attacker, now_ms());
    }
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |now| now.as_millis() as u64)
}

thread_local! {
    /// Creatures whose health a script took to zero. The events of a death
    /// cannot run inside the binding, which has the world borrowed.
    static SCRIPT_DEATHS: RefCell<Vec<CreatureId>> = const { RefCell::new(Vec::new()) };
}

pub fn queue_script_death(creature: CreatureId) {
    SCRIPT_DEATHS.with(|queue| queue.borrow_mut().push(creature));
}

pub fn process_script_deaths(world: &mut GameWorld) {
    for id in SCRIPT_DEATHS.with(|queue| std::mem::take(&mut *queue.borrow_mut())) {
        let alive = world.players.get(&id).is_none_or(|player| !player.dead);
        let position = world.creatures.get(&id).filter(|c| c.health <= 0).map(|c| c.position);
        if let (true, Some(position)) = (alive, position) {
            super::combat_system::handle_death_by_condition(world, id, &position);
        }
    }
}

/// Bring the shared experience of the parties in the fight up to date.
fn refresh_parties(world: &mut GameWorld, victim: CreatureId) {
    let attackers: Vec<CreatureId> = world
        .creatures
        .get(&victim)
        .map(|creature| creature.damage_map.keys().copied().collect())
        .unwrap_or_default();
    for id in attackers {
        let player = master_or_self(world, id);
        if let Some(party) = world.players.get(&player).and_then(|player| player.party_id) {
            world.update_party_shared_experience_state(party);
        }
    }
}

/// What the damage map of a dead creature says.
#[derive(Debug, Default)]
pub struct Credit {
    /// Attackers and the experience of each one.
    pub experience: Vec<(CreatureId, u64)>,
    /// Players that take part in the kill.
    pub participants: Vec<CreatureId>,
    pub killers: Killers,
}

fn master_or_self(world: &GameWorld, id: CreatureId) -> CreatureId {
    world.creatures.get(&id).and_then(|creature| creature.master).unwrap_or(id)
}

/// Experience one attacker earns (C++ `getGainedExperience`).
fn gained_experience(world: &GameWorld, victim: CreatureId, attacker: CreatureId) -> u64 {
    let Some(ratio) = world.creatures.get(&victim).map(|c| c.get_damage_ratio(attacker)) else {
        return 0;
    };
    if let Some(player) = world.players.get(&victim) {
        let Some(other) = world.players.get(&attacker).filter(|_| attacker != victim) else {
            return 0;
        };
        let range = crate::config::get_unsigned("expFromPlayersLevelRange");
        if !crate::config::get_boolean("experienceByKillingPlayers")
            || u64::from(other.level.abs_diff(player.level)) > range
        {
            return 0;
        }
        let lost = (player.experience as f64 * player.get_lost_percent()).floor();
        return (lost * ratio * 0.75).floor() as u64;
    }
    (lost_experience(world, victim) as f64 * ratio).floor() as u64
}

/// C++ `Monster::getLostExperience`.
fn lost_experience(world: &GameWorld, victim: CreatureId) -> u64 {
    let Some(monster) = world.monsters.get(&victim) else {
        return 0;
    };
    // A summon gives none, nor who a script told not to (`setSkillLoss`).
    let gives = |creature: &crate::creatures::creature::Creature| creature.master.is_none() && creature.skill_loss;
    if !world.creatures.get(&victim).is_none_or(gives) {
        return 0;
    }
    let base = get_monster_type(&monster.type_name).map_or(0, |kind| kind.experience);
    let extra = if monster.forge_stack <= 15 { (u64::from(monster.forge_stack) + 10) / 10 } else { 28 };
    base * extra
}

/// Read the damage map. `last_hit` is the creature of the final blow.
pub fn credit(world: &mut GameWorld, victim: CreatureId, last_hit: CreatureId) -> Credit {
    refresh_parties(world, victim);
    read_credit(world, victim, last_hit)
}

fn read_credit(world: &GameWorld, victim: CreatureId, last_hit: CreatureId) -> Credit {
    let mut credit = Credit::default();
    credit.killers.last_hit =
        Some(last_hit).filter(|id| *id != victim && world.creatures.contains_key(id));
    let Some(creature) = world.creatures.get(&victim) else {
        return credit;
    };
    let in_fight = crate::config::get_unsigned("pzLocked");
    let now = now_ms();
    let mut most_damage = 0;
    let mut experience: HashMap<CreatureId, u64> = HashMap::new();
    let mut attackers: Vec<_> = creature.damage_map.iter().collect();
    // The order of the C++ map.
    attackers.sort_by_key(|(id, _)| **id);
    for (&id, &(total, last)) in attackers {
        if total <= 0 || !world.creatures.contains_key(&id) {
            continue;
        }
        if total > most_damage && now.saturating_sub(last) <= in_fight {
            most_damage = total;
            credit.killers.most_damage = Some(id);
        }
        if id == victim {
            continue;
        }
        let gained = gained_experience(world, victim, id);
        let mut earner = id;
        let player = master_or_self(world, id);
        if world.players.contains_key(&player) {
            credit.participants.push(player);
            let party = world.players[&player].party_id.and_then(|id| world.parties.get(&id));
            if let Some(party) = party.filter(|p| p.shared_experience_active && p.shared_experience) {
                earner = party.leader;
                credit.killers.most_damage = Some(party.leader);
                credit.participants.extend(&party.members);
            }
        }
        *experience.entry(earner).or_default() += gained;
    }
    credit.killers.most_damage = credit.killers.most_damage.map(|id| master_or_self(world, id));
    credit.participants.sort_unstable();
    credit.participants.dedup();
    credit.experience = experience.into_iter().collect();
    credit.experience.sort_unstable();
    credit
}

/// Hand out the experience (C++ `Creature::onGainExperience`): a summon earns
/// for its master, half of it unless it is a familiar.
pub fn give_experience(world: &mut GameWorld, victim: CreatureId, credit: &Credit) {
    for &(earner, amount) in &credit.experience {
        if amount == 0 {
            continue;
        }
        if world.players.contains_key(&earner) {
            super::rates::gain_experience(world, earner, Some(victim), amount);
            continue;
        }
        let Some(master) = world.creatures.get(&earner).and_then(|creature| creature.master) else {
            continue;
        };
        let familiar = world
            .monsters
            .get(&earner)
            .and_then(|monster| get_monster_type(&monster.type_name))
            .is_some_and(|kind| kind.is_familiar);
        let amount = if familiar { amount } else { amount / 2 };
        if world.players.contains_key(&master) {
            super::rates::gain_experience(world, master, Some(victim), amount);
        }
    }
}

/// `onPrepareDeath`: false when a script keeps the creature alive.
pub fn may_die(world: &GameWorld, attacker: CreatureId, target: CreatureId, damage: i32) -> bool {
    let deadly = damage > 0 && world.creatures.get(&target).is_some_and(|c| damage >= c.health);
    // `creature:addHealth` asks by itself, before it takes hold of the world.
    let asks = deadly && crate::lua::world_bridge::scripts_can_run();
    let Some(lua) = world.lua.as_ref().filter(|_| asks).map(|lua| lua.0.clone()) else {
        return true;
    };
    let killer = Some(attacker).filter(|id| *id != target);
    creature_events::prepare_death(&lua, target, killer, damage.into())
}

/// The `onKill` events, from the master down (C++ `deprecatedOnKilledCreature`).
pub fn dispatch_kill(world: &GameWorld, killer: CreatureId, victim: CreatureId, last_hit: bool) {
    let Some(lua) = world.lua.as_ref().map(|lua| lua.0.clone()) else {
        return;
    };
    if let Some(master) = world.creatures.get(&killer).and_then(|creature| creature.master) {
        creature_events::kill(&lua, master, victim, last_hit);
    }
    creature_events::kill(&lua, killer, victim, last_hit);
}

pub fn magic_effect(world: &GameWorld, position: Position, effect_id: u16) {
    let message = WorldToPlayerMessage::MagicEffect { position, effect_id, actor: 0 };
    world.broadcast_in_range(&position, 9, 7, message);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::creature::Creature;
    use crate::creatures::player::party::Party;
    use crate::creatures::player::player::Player;
    use crate::enums::creature::CreatureType;

    const VICTIM: CreatureId = 0x4000_0001;

    fn world() -> GameWorld {
        let mut world = GameWorld::default();
        for id in [1, 2] {
            world.players.insert(id, Player::new(id, id));
            world.creatures.insert(id, Creature::new(id, format!("P{id}"), CreatureType::Player));
        }
        for id in [VICTIM, 0x4000_0002] {
            world.creatures.insert(id, Creature::new(id, "Rat".into(), CreatureType::Monster));
        }
        world
    }

    fn hit(world: &mut GameWorld, attacker: CreatureId, damage: i64, at: u64) {
        world.creatures.get_mut(&VICTIM).unwrap().add_damage_points(attacker, damage, at);
    }

    #[test]
    fn the_corpse_belongs_to_who_did_most_damage_lately() {
        let mut world = world();
        let now = now_ms();
        hit(&mut world, 1, 500, now.saturating_sub(600_000));
        hit(&mut world, 2, 40, now);
        let credit = read_credit(&world, VICTIM, 1);
        assert_eq!(credit.killers.last_hit, Some(1));
        assert_eq!(credit.killers.most_damage, Some(2));
        assert_eq!(credit.participants, [1, 2]);
    }

    #[test]
    fn a_summon_kills_for_its_master() {
        let mut world = world();
        world.creatures.get_mut(&0x4000_0002).unwrap().master = Some(2);
        hit(&mut world, 0x4000_0002, 40, now_ms());
        let credit = read_credit(&world, VICTIM, 0x4000_0002);
        assert_eq!(credit.killers.most_damage, Some(2));
        assert_eq!(credit.killers.last_hit, Some(0x4000_0002));
        assert_eq!(credit.participants, [2]);
    }

    #[test]
    fn a_sharing_party_kills_as_its_leader() {
        let mut world = world();
        let mut party = Party::new(1);
        party.members.push(2);
        party.shared_experience = true;
        party.shared_experience_active = true;
        world.parties.insert(9, party);
        for player in world.players.values_mut() {
            player.party_id = Some(9);
        }
        hit(&mut world, 2, 40, now_ms());
        let credit = read_credit(&world, VICTIM, 2);
        assert_eq!(credit.killers.most_damage, Some(1));
        assert_eq!(credit.participants, [1, 2]);
        assert_eq!(credit.experience, [(1, 0)]);
    }
}
