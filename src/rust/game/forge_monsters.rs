//! Influenced and fiendish monsters: who may become one, how many there are and
//! when they change. C++ `Game::makeInfluencedMonster` and the functions around
//! it, and the forge part of `Monster`.

use std::collections::HashMap;

use rand::Rng;

use crate::config::{get_integer, get_string};
use crate::creatures::monster::monster::{get_monster_type, Monster, MonsterType};
use crate::game::events_scheduler;
use crate::game::game::{GameWorld, WorldToPlayerMessage};
use crate::game::kv_store::now_seconds;
use crate::items::surprise_bags::normal_random;
use crate::utils::definitions::CreatureId;

pub const NORMAL: u8 = 0;
pub const INFLUENCED: u8 = 1;
pub const FIENDISH: u8 = 2;
/// Gives the dust (data/scripts/creaturescripts/monster/forge_kill.lua).
const DUST_EVENT: &str = "ForgeSystemMonster";

const ICON_CATEGORY_MODIFICATIONS: u8 = 1;
const ICON_INFLUENCED: u8 = 4;
const ICON_FIENDISH: u8 = 5;

const TICKS_PER_SECOND: u64 = 20;
const FIRST_CREATION: u64 = 11 * TICKS_PER_SECOND;
const UPDATE_INTERVAL: u64 = 10 * TICKS_PER_SECOND;
const INFLUENCED_DELAY: u64 = 10 * TICKS_PER_SECOND;
const FIENDISH_DELAY: u64 = 270 * TICKS_PER_SECOND;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Task {
    CreateInfluenced,
    CreateFiendish,
    ChangeFiendish(CreatureId),
}

#[derive(Debug, Default)]
pub struct ForgeMonsters {
    /// Monsters that can become one of the two, rebuilt before every use.
    candidates: Vec<CreatureId>,
    pub influenced: Vec<CreatureId>,
    pub fiendish: Vec<CreatureId>,
    tasks: Vec<(u64, Task)>,
    /// When the influenced monsters are replaced by others.
    refresh_at: Option<u64>,
}

/// Seconds of an interval given by a `second`, `minute` or `hour` key and an
/// amount. One hour when the type is unknown.
fn interval_seconds(kind: &str, amount: &str) -> u64 {
    let unit = match kind {
        "second" => 1,
        "minute" => 60,
        "hour" => 3600,
        _ => {
            tracing::warn!("The interval type {kind:?} of the forge monsters is wrong, using 1 hour");
            return 3600;
        }
    };
    amount.trim().parse::<u64>().unwrap_or(0).saturating_mul(unit)
}

fn limit(key: &str) -> usize {
    get_integer(key).max(0) as usize
}

fn scheduled(limit: usize, percent: u32) -> usize {
    limit * percent as usize / 100
}

/// Health with the forge stacks (C++ `Monster::applyStacks`).
fn stacked_health(health_max: i32, stack: u16) -> i32 {
    let factor = 1.0 + f32::from(15 * stack.min(1000) + 35) / 100.0;
    (health_max as f32 * factor).ceil() as i32
}

fn type_may_be_forged(kind: &MonsterType) -> bool {
    !kind.is_boss && !kind.loot.is_empty() && kind.is_forge_creature && kind.race_id > 0
}

/// C++ `Monster::canBeForgeMonster`, without the type.
fn instance_may_be_forged(monster: &Monster) -> bool {
    monster.forge_stack == 0 && !monster.is_reward_boss && !monster.never_forged
}

pub fn can_be_forged(world: &GameWorld, id: CreatureId) -> bool {
    let Some(monster) = world.monsters.get(&id) else {
        return false;
    };
    instance_may_be_forged(monster)
        && world.creatures.get(&id).is_some_and(|creature| creature.master.is_none())
        && get_monster_type(&monster.type_name).is_some_and(type_may_be_forged)
}

fn show_change(world: &GameWorld, id: CreatureId) {
    let Some(creature) = world.creatures.get(&id) else {
        return;
    };
    crate::lua::refs::send_creature_icon_to_viewers(world, id, creature.position);
    world.broadcast_in_range(
        &creature.position,
        9,
        7,
        WorldToPlayerMessage::CreatureHealth { creature_id: id, percent: creature.shown_health_percent() },
    );
}

fn apply_stack(world: &mut GameWorld, id: CreatureId, stack: u16, icon: (u8, u16)) {
    stack_up(world, id, stack);
    let Some(creature) = world.creatures.get_mut(&id) else { return };
    creature.set_icon_keyed("forge".to_string(), icon.0, ICON_CATEGORY_MODIFICATIONS, icon.1);
}

/// The stacks make the monster stronger every time they are set, as in C++.
pub(crate) fn stack_up(world: &mut GameWorld, id: CreatureId, stack: u16) {
    let (Some(monster), Some(creature)) = (world.monsters.get_mut(&id), world.creatures.get_mut(&id))
    else {
        return;
    };
    monster.forge_stack = stack;
    creature.health_max = stacked_health(creature.health_max, stack);
    creature.health = creature.health_max;
}

/// `monster:setForgeStack(stack)`.
pub fn set_stack(world: &mut GameWorld, id: CreatureId, stack: u16) {
    let icon = if stack < 15 { (ICON_INFLUENCED, stack) } else { (ICON_FIENDISH, 0) };
    apply_stack(world, id, stack, icon);
    show_change(world, id);
}

/// C++ `Monster::configureForgeSystem`: the stacks of the classification.
pub fn configure(world: &mut GameWorld, id: CreatureId) {
    if !can_be_forged(world, id) {
        return;
    }
    let classification = world.monsters.get(&id).map_or(NORMAL, |monster| monster.forge_classification);
    match classification {
        FIENDISH => apply_stack(world, id, 15, (ICON_FIENDISH, 0)),
        INFLUENCED => {
            let stack = normal_random(1, 5) as u16;
            apply_stack(world, id, stack, (ICON_INFLUENCED, stack));
        }
        _ => {}
    }
    if let Some(monster) = world.monsters.get_mut(&id) {
        if !monster.registered_events.iter().any(|name| name == DUST_EVENT) {
            monster.registered_events.push(DUST_EVENT.to_string());
        }
    }
    show_change(world, id);
}

/// C++ `Monster::clearFiendishStatus` and `clearInfluencedStatus`.
pub fn clear_status(world: &mut GameWorld, id: CreatureId) {
    let (Some(monster), Some(creature)) = (world.monsters.get_mut(&id), world.creatures.get_mut(&id))
    else {
        return;
    };
    monster.time_to_change_fiendish = 0;
    monster.forge_stack = 0;
    monster.forge_classification = NORMAL;
    if let Some(kind) = get_monster_type(&monster.type_name) {
        let rate = crate::game::rates::monster_rates(kind).health;
        creature.health = ((f64::from(kind.health) * rate) as i32).max(1);
        creature.health_max = ((f64::from(kind.health_max) * rate) as i32).max(1);
    }
    creature.remove_icon_keyed("forge");
    show_change(world, id);
}

/// Every living monster that can be forged, outside the no-logout zones.
fn rebuild_candidates(world: &mut GameWorld) {
    let mut types: HashMap<&str, bool> = HashMap::new();
    let map = world.map.read();
    let candidates = world
        .monsters
        .iter()
        .filter(|(_, monster)| instance_may_be_forged(monster))
        .filter(|(_, monster)| {
            *types.entry(monster.type_name.as_str()).or_insert_with(|| {
                get_monster_type(&monster.type_name).is_some_and(type_may_be_forged)
            })
        })
        .filter(|(id, _)| {
            world.creatures.get(id).is_some_and(|creature| {
                creature.master.is_none()
                    && creature.health > 0
                    && map.get_tile(&creature.position).is_some_and(|tile| !tile.flags.no_logout)
            })
        })
        .map(|(&id, _)| id)
        .collect();
    drop(map);
    world.forge_monsters.candidates = candidates;
}

/// Take a random candidate, or `wanted` when it is one.
fn pick(world: &mut GameWorld, wanted: Option<CreatureId>) -> Option<CreatureId> {
    let candidates = &mut world.forge_monsters.candidates;
    if candidates.is_empty() {
        return None;
    }
    let index = match wanted {
        Some(id) => candidates.iter().position(|&candidate| candidate == id)?,
        None => rand::thread_rng().gen_range(0..candidates.len()),
    };
    let id = candidates.swap_remove(index);
    can_be_forged(world, id).then_some(id)
}

fn classify(world: &mut GameWorld, id: CreatureId, classification: u8) {
    if let Some(monster) = world.monsters.get_mut(&id) {
        monster.forge_classification = classification;
    }
    configure(world, id);
}

fn make_influenced(world: &mut GameWorld) -> Option<CreatureId> {
    if world.forge_monsters.influenced.len() >= limit("forgeInfluencedLimit") {
        return None;
    }
    let id = pick(world, None)?;
    classify(world, id, INFLUENCED);
    world.forge_monsters.influenced.push(id);
    Some(id)
}

/// `Game.makeFiendishMonster(monsterId, createForgeableMonsters)`: with
/// `replace`, one of the current ones gives its place when the limit is full.
pub fn make_fiendish(
    world: &mut GameWorld,
    wanted: Option<CreatureId>,
    replace: bool,
) -> Option<CreatureId> {
    let maximum = limit("forgeFiendishLimit");
    if replace {
        for id in world.forge_monsters.fiendish.clone() {
            if !world.monsters.contains_key(&id) {
                remove_fiendish(world, id, true);
            } else if world.forge_monsters.fiendish.len() >= maximum {
                clear_status(world, id);
                remove_fiendish(world, id, true);
                break;
            }
        }
    }
    if world.forge_monsters.fiendish.len() >= maximum {
        return None;
    }
    rebuild_candidates(world);
    take_fiendish(world, wanted)
}

/// Make one of the candidates fiendish.
fn take_fiendish(world: &mut GameWorld, wanted: Option<CreatureId>) -> Option<CreatureId> {
    let id = pick(world, wanted)?;
    classify(world, id, FIENDISH);
    let seconds = interval_seconds(
        &get_string("forgeFiendishIntervalType"),
        &get_string("forgeFiendishIntervalTime"),
    );
    if let Some(monster) = world.monsters.get_mut(&id) {
        monster.time_to_change_fiendish = now_seconds() + seconds;
    }
    world.forge_monsters.fiendish.push(id);
    let due = world.tick_count + seconds * TICKS_PER_SECOND;
    world.forge_monsters.tasks.push((due, Task::ChangeFiendish(id)));
    Some(id)
}

/// `Game.addInfluencedMonster(monster)`.
pub fn add_influenced(world: &mut GameWorld, id: CreatureId) -> bool {
    let maximum =
        scheduled(limit("forgeInfluencedLimit"), events_scheduler::schedule().influenced);
    if !can_be_forged(world, id) || world.forge_monsters.influenced.len() >= maximum {
        return false;
    }
    classify(world, id, INFLUENCED);
    world.forge_monsters.influenced.push(id);
    true
}

pub fn remove_influenced(world: &mut GameWorld, id: CreatureId, create: bool) {
    let forge = &mut world.forge_monsters;
    if let Some(index) = forge.influenced.iter().position(|&other| other == id) {
        forge.influenced.swap_remove(index);
        if create {
            forge.tasks.push((world.tick_count + INFLUENCED_DELAY, Task::CreateInfluenced));
        }
    }
}

pub fn remove_fiendish(world: &mut GameWorld, id: CreatureId, create: bool) {
    let forge = &mut world.forge_monsters;
    if let Some(index) = forge.fiendish.iter().position(|&other| other == id) {
        forge.fiendish.swap_remove(index);
        forge.tasks.retain(|(_, task)| *task != Task::ChangeFiendish(id));
        if create {
            forge.tasks.push((world.tick_count + FIENDISH_DELAY, Task::CreateFiendish));
        }
    }
}

/// The monster died: another one takes its place after a while.
pub fn on_death(world: &mut GameWorld, id: CreatureId) {
    match world.monsters.get(&id).map(|monster| monster.forge_classification) {
        Some(FIENDISH) => remove_fiendish(world, id, true),
        Some(INFLUENCED) => remove_influenced(world, id, true),
        _ => {}
    }
}

fn fill_influenced(world: &mut GameWorld) {
    let maximum =
        scheduled(limit("forgeInfluencedLimit"), events_scheduler::schedule().influenced);
    let missing = maximum.saturating_sub(world.forge_monsters.influenced.len());
    if missing == 0 {
        return;
    }
    rebuild_candidates(world);
    for _ in 0..missing {
        if make_influenced(world).is_none() {
            break;
        }
    }
}

fn fill_fiendish(world: &mut GameWorld) {
    // Looking for the candidates goes over every monster: once is enough.
    rebuild_candidates(world);
    while world.forge_monsters.fiendish.len() < limit("forgeFiendishLimit") {
        if take_fiendish(world, None).is_none() {
            break;
        }
    }
}

/// C++ `Game::batchRefreshInfluencedMonsters`, and when it comes again.
fn refresh_influenced(world: &mut GameWorld) {
    for id in std::mem::take(&mut world.forge_monsters.influenced) {
        clear_status(world, id);
    }
    fill_influenced(world);
    let seconds = interval_seconds(
        &get_string("forgeInfluencedIntervalType"),
        &get_string("forgeInfluencedIntervalTime"),
    );
    let due = world.tick_count + seconds.max(1) * TICKS_PER_SECOND;
    world.forge_monsters.refresh_at = Some(due);
}

/// C++ `Game::updateForgeableMonsters`.
fn update(world: &mut GameWorld) {
    for id in world.forge_monsters.fiendish.clone() {
        if !world.monsters.contains_key(&id) {
            remove_fiendish(world, id, true);
        }
    }
    for id in world.forge_monsters.influenced.clone() {
        if !world.monsters.contains_key(&id) {
            remove_influenced(world, id, false);
        }
    }
    let schedule = events_scheduler::schedule().fiendish;
    let missing = world.forge_monsters.fiendish.len() < limit("forgeFiendishLimit");
    if missing && world.forge_monsters.fiendish.len() < scheduled(limit("forgeFiendishLimit"), schedule) {
        fill_fiendish(world);
    }
    fill_influenced(world);
}

/// Called every tick.
pub fn process(world: &mut GameWorld) {
    let now = world.tick_count;
    if world.forge_monsters.refresh_at.is_none() {
        world.forge_monsters.refresh_at = Some(now + FIRST_CREATION);
    }
    let mut due = Vec::new();
    world.forge_monsters.tasks.retain(|&(at, task)| {
        if at <= now {
            due.push(task);
        }
        at > now
    });
    for task in due {
        match task {
            Task::CreateInfluenced => {
                rebuild_candidates(world);
                make_influenced(world);
            }
            Task::CreateFiendish => {
                make_fiendish(world, None, false);
            }
            Task::ChangeFiendish(id) if world.monsters.contains_key(&id) => {
                clear_status(world, id);
                remove_fiendish(world, id, false);
                make_fiendish(world, None, false);
            }
            Task::ChangeFiendish(_) => {}
        }
    }
    if now > 0 && now.is_multiple_of(UPDATE_INTERVAL) {
        update(world);
    }
    if world.forge_monsters.refresh_at.is_some_and(|at| at <= now) {
        refresh_influenced(world);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::creature::Creature;
    use crate::enums::creature::CreatureType;

    #[test]
    fn the_stacks_raise_the_health() {
        assert_eq!(stacked_health(100, 1), 150);
        assert_eq!(stacked_health(100, 5), 210);
        assert_eq!(stacked_health(1000, 15), 3600);
    }

    #[test]
    fn the_interval_follows_its_unit() {
        assert_eq!(interval_seconds("minute", "30"), 1800);
        assert_eq!(interval_seconds("hour", " 1 "), 3600);
        assert_eq!(interval_seconds("week", "2"), 3600);
        assert_eq!(scheduled(300, 150), 450);
    }

    #[test]
    fn a_dead_fiendish_gives_its_place_after_a_while() {
        let mut world = GameWorld::default();
        let mut monster = Monster::new(7, "Rat".into());
        monster.forge_classification = FIENDISH;
        world.monsters.insert(7, monster);
        world.creatures.insert(7, Creature::new(7, "Rat".into(), CreatureType::Monster));
        world.forge_monsters.fiendish.push(7);
        world.forge_monsters.tasks.push((900, Task::ChangeFiendish(7)));
        on_death(&mut world, 7);
        assert!(world.forge_monsters.fiendish.is_empty());
        assert_eq!(world.forge_monsters.tasks, [(FIENDISH_DELAY, Task::CreateFiendish)]);
    }

    #[test]
    fn a_monster_without_a_type_is_never_forged() {
        let mut world = GameWorld::default();
        world.monsters.insert(7, Monster::new(7, "No Such Monster".into()));
        world.creatures.insert(7, Creature::new(7, "Rat".into(), CreatureType::Monster));
        assert!(!add_influenced(&mut world, 7));
        assert!(make_fiendish(&mut world, Some(7), true).is_none());
    }
}
