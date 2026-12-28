//! Friends and targets of the monsters, as the scripts see and change them
//! (C++ `Monster::getTargetList`, `selectTarget`, `searchTarget`...).
//!
//! The lists are not kept: they are who is around now, plus what the scripts
//! added to them.

use crate::creatures::monster::monster::{get_monster_type, Monster, MonsterType, TargetSearchType};
use crate::creatures::player::combat_state::{
    now_ms, FLAG_CANNOT_BE_ATTACKED, FLAG_IGNORED_BY_MONSTERS,
};
use crate::game::combat_validation::{
    faction_of, is_enemy_faction, is_partner, FACTION_DEFAULT, FACTION_PLAYER,
};
use crate::game::creature_control::{can_see, can_see_creature, set_follow, set_target};
use crate::game::game::GameWorld;
use crate::utils::definitions::{CreatureId, Position};

/// Farthest a creature can be seen, counting the ones of other floors.
const VIEW: i32 = 13;

fn kind_of(world: &GameWorld, id: CreatureId) -> Option<&'static MonsterType> {
    get_monster_type(&world.monsters.get(&id)?.type_name)
}

fn position_of(world: &GameWorld, id: CreatureId) -> Position {
    world.creatures.get(&id).map(|creature| creature.position).unwrap_or_default()
}

fn master_of(world: &GameWorld, id: CreatureId) -> Option<CreatureId> {
    world.creatures.get(&id)?.master
}

fn player_master(world: &GameWorld, id: CreatureId) -> Option<CreatureId> {
    master_of(world, id).filter(|master| world.players.contains_key(master))
}

/// C++ `Monster::isFriend`.
pub fn is_friend(world: &GameWorld, id: CreatureId, other: CreatureId) -> bool {
    if let Some(master) = player_master(world, id) {
        let owner = if world.players.contains_key(&other) {
            Some(other)
        } else {
            player_master(world, other)
        };
        let ally = owner.is_some_and(|owner| {
            let (a, b) = (world.players.get(&master), world.players.get(&owner));
            owner == master || a.zip(b).is_some_and(|(a, b)| is_partner(a, b))
        });
        if ally {
            return true;
        }
    }
    world.monsters.contains_key(&other) && master_of(world, other).is_none()
}

/// C++ `Monster::isOpponent`.
pub fn is_opponent(world: &GameWorld, id: CreatureId, other: CreatureId) -> bool {
    if !world.creatures.contains_key(&other) {
        return false;
    }
    if let Some(master) = player_master(world, id) {
        return other != master;
    }
    let player = world.players.get(&other);
    if player.is_some_and(|player| player.has_flag(FLAG_IGNORED_BY_MONSTERS)) {
        return false;
    }
    if faction_of(world, id) != FACTION_DEFAULT {
        let faction = faction_of(world, other);
        return faction == FACTION_PLAYER || is_enemy_faction(world, id, faction);
    }
    player.is_some() || player_master(world, other).is_some()
}

fn is_attackable(world: &GameWorld, id: CreatureId) -> bool {
    match world.players.get(&id) {
        Some(player) => !player.has_flag(FLAG_CANNOT_BE_ATTACKED),
        None => {
            !world.npcs.contains_key(&id)
                && world.creatures.get(&id).is_some_and(|creature| creature.attackable)
        }
    }
}

/// Whether the monster could attack it now (C++ `Monster::isTarget`).
pub fn is_target(world: &GameWorld, id: CreatureId, other: CreatureId) -> bool {
    let place = position_of(world, other);
    let protected =
        world.map.read().get_tile(&place).is_some_and(|tile| tile.flags.protection_zone);
    if protected
        || !world.creatures.contains_key(&other)
        || !is_attackable(world, other)
        || !can_see_creature(world, id, other)
        || place.z != position_of(world, id).z
    {
        return false;
    }
    if master_of(world, id).is_some() {
        return true;
    }
    let offline = world.players.contains_key(&other) && !world.player_senders.contains_key(&other);
    let faction = faction_of(world, id);
    !offline
        && (faction == FACTION_DEFAULT || is_enemy_faction(world, id, faction_of(world, other)))
}

fn list(
    world: &GameWorld,
    id: CreatureId,
    belongs: fn(&GameWorld, CreatureId, CreatureId) -> bool,
    added: impl Fn(&Monster) -> &Vec<CreatureId>,
) -> Vec<CreatureId> {
    let Some(monster) = world.monsters.get(&id) else {
        return Vec::new();
    };
    let here = position_of(world, id);
    let around = world.spatial.get_in_range_multifloor(&here, VIEW, VIEW);
    let mut found: Vec<CreatureId> =
        around.into_iter().filter(|&other| belongs(world, id, other)).collect();
    found.extend(added(monster));
    found.sort_unstable();
    found.dedup();
    found.retain(|&other| {
        other != id
            && !monster.scripted.dropped.contains(&other)
            && world.creatures.get(&other).is_some_and(|creature| creature.health > 0)
            && can_see(world, id, position_of(world, other))
    });
    found
}

pub fn friends(world: &GameWorld, id: CreatureId) -> Vec<CreatureId> {
    list(world, id, is_friend, |monster| &monster.scripted.friends)
}

pub fn targets(world: &GameWorld, id: CreatureId) -> Vec<CreatureId> {
    list(world, id, is_opponent, |monster| &monster.scripted.targets)
}

/// C++ `Monster::selectTarget`: only somebody of its list.
pub fn select_target(world: &mut GameWorld, id: CreatureId, target: CreatureId) -> bool {
    let Some(kind) = kind_of(world, id) else {
        return false;
    };
    let just_arrived = world
        .players
        .get(&target)
        .is_some_and(|player| world.tick_count < player.login_protection_until_tick);
    if !kind.can_target
        || just_arrived
        || !is_target(world, id, target)
        || !targets(world, id).contains(&target)
    {
        return false;
    }
    if kind.is_hostile || master_of(world, id).is_some() {
        set_target(world, id, Some(target));
    }
    set_follow(world, id, Some(target))
}

/// C++ `Monster::searchTarget`. Without a kind of search it draws one by the
/// strategies of the type.
pub fn search_target(
    world: &mut GameWorld,
    id: CreatureId,
    search: Option<TargetSearchType>,
) -> bool {
    let Some(kind) = kind_of(world, id) else {
        return false;
    };
    let search = search.unwrap_or_else(|| kind.target_strategy.pick(&mut rand::thread_rng()));
    let all = targets(world, id);
    let here = position_of(world, id);
    let close_combat = target_distance(world, id) == 1;
    let sees = |other: CreatureId| {
        close_combat || world.map.read().is_sight_clear(here, position_of(world, other))
    };
    let reachable: Vec<CreatureId> = all
        .iter()
        .copied()
        .filter(|&other| is_target(world, id, other) && sees(other))
        .collect();
    let best = match search {
        TargetSearchType::Nearest => reachable
            .iter()
            .min_by_key(|&&other| here.distance_to(&position_of(world, other)))
            .copied(),
        TargetSearchType::Weakest => reachable
            .iter()
            .min_by_key(|other| world.creatures.get(other).map(|creature| creature.health))
            .copied(),
        TargetSearchType::MostDamage => {
            let done = |other: &CreatureId| {
                let damage = world.creatures.get(&id).and_then(|own| own.damage_map.get(other));
                damage.map_or(0, |(total, _)| *total)
            };
            // The first one when nobody hurt it.
            reachable.iter().rev().max_by_key(|other| done(other)).copied()
        }
        TargetSearchType::Random => {
            use rand::seq::SliceRandom;
            reachable.choose(&mut rand::thread_rng()).copied()
        }
    };
    let Some(best) = best else {
        return false;
    };
    select_target(world, id, best)
        || search != TargetSearchType::Random
            && all.into_iter().any(|other| select_target(world, id, other))
}

/// Distance it keeps from the target, with the change of a challenge.
pub fn target_distance(world: &GameWorld, id: CreatureId) -> u8 {
    let Some(monster) = world.monsters.get(&id) else {
        return 1;
    };
    match monster.target_distance_override {
        Some((distance, until)) if (now_ms() as u64) < until => distance,
        _ => monster.target_distance(),
    }
}

/// C++ `Monster::changeTargetDistance`: neither summons nor reward bosses.
pub fn change_target_distance(
    world: &mut GameWorld,
    id: CreatureId,
    distance: u8,
    duration_ms: u32,
) -> bool {
    let kept = master_of(world, id).is_some() || kind_of(world, id).is_none_or(|kind| kind.is_boss);
    let Some(monster) = world.monsters.get_mut(&id).filter(|_| !kept) else {
        return false;
    };
    monster.change_target_distance(distance, duration_ms, now_ms() as u64);
    true
}

/// C++ `Monster::setIdle`: an idle monster forgets who it was fighting.
pub fn set_idle(world: &mut GameWorld, id: CreatureId, idle: bool) {
    let Some(creature) = world.creatures.get_mut(&id).filter(|creature| creature.health > 0) else {
        return;
    };
    if idle {
        creature.damage_map.clear();
        creature.attack_target = None;
        creature.follow_target = None;
        world.clear_combat_active(id);
    }
    if let Some(monster) = world.monsters.get_mut(&id) {
        monster.is_idle = idle;
        if idle {
            monster.scripted.friends.clear();
            monster.scripted.targets.clear();
        }
    }
}
