//! Attacks, defenses and summons of the monsters.
//!
//! Maps to C++ `Monster::doAttacking`, `Monster::onThinkDefense` and
//! `CombatSpell::castSpell` (`creatures/monsters/monster.cpp`,
//! `creatures/combat/spells.cpp`).

use std::borrow::Cow;
use std::rc::Rc;

use crate::combat::uniform_random;
use crate::creatures::monster::monster::{get_monster_type, MonsterType};
use crate::creatures::monster::spell::{MonsterSpell, SpellCondition};
use crate::creatures::player::combat_state::now_ms;
use crate::game::cast::{self, Aim, Cast, CombatSpec, Formula};
use crate::game::condition_system::{Condition, ConditionType, Effect};
use crate::game::game::GameWorld;
use crate::game::hit::show_effect;
use crate::game::monster_creation::{self, Placing};
use crate::game::{spell_cast, spell_registry};
use crate::utils::definitions::{CreatureId, Direction, Position};

/// C++ `EVENT_CREATURE_THINK_INTERVAL`.
const THINK_MS: u32 = 1000;
const THINK_TICKS: u64 = 20;
const MELEE_INTERVAL_MS: i64 = 1500;

/// One tick of a monster that has a target. The monsters take turns, so that a
/// second does not carry all of them in one tick.
pub fn process(world: &mut GameWorld, id: CreatureId, target: CreatureId) {
    if (world.tick_count + u64::from(id)) % THINK_TICKS == 0 {
        attack(world, id, target, THINK_MS);
        defend(world, id);
    } else if world.monsters.get(&id).is_some_and(|monster| monster.extra_melee_attack) {
        // The swing that did not reach goes as soon as it does.
        attack(world, id, target, 0);
    }
}

type Spells = Vec<Cow<'static, MonsterSpell>>;

fn spells(world: &GameWorld, id: CreatureId, attacks: bool) -> Spells {
    let Some(monster) = world.monsters.get(&id) else {
        return Vec::new();
    };
    let own = if attacks { &monster.runtime_attack_spells } else { &monster.runtime_defense_spells };
    let kind = get_monster_type(&monster.type_name);
    let of_type = kind.map(|kind| if attacks { &kind.attack_spells } else { &kind.defense_spells });
    of_type
        .into_iter()
        .flatten()
        .map(Cow::Borrowed)
        .chain(own.iter().cloned().map(Cow::Owned))
        .collect()
}

fn roll(chance: u8) -> bool {
    i32::from(chance) >= uniform_random(1, 100)
}

/// C++ `Monster::isFleeing`.
pub fn is_fleeing(world: &GameWorld, id: CreatureId) -> bool {
    let (Some(creature), Some(monster)) = (world.creatures.get(&id), world.monsters.get(&id)) else {
        return false;
    };
    creature.master.is_none()
        && monster.challenged_until_ms <= now_ms()
        && monster.no_flee_until_ms <= now_ms()
        && monster.is_fleeing(creature.health)
}

/// Make a monster turn on who challenges it (C++ `Monster::challengeCreature`).
pub fn challenge(world: &mut GameWorld, id: CreatureId, challenger: CreatureId, duration_ms: i64) -> bool {
    let free = world.creatures.get(&id).is_some_and(|creature| creature.master.is_none());
    if !free || !world.creatures.contains_key(&challenger) {
        return false;
    }
    let Some(monster) = world.monsters.get_mut(&id) else {
        return false;
    };
    monster.challenged_until_ms = now_ms() + duration_ms;
    monster.last_target_tick = world.tick_count;
    if let Some(creature) = world.creatures.get_mut(&id) {
        creature.attack_target = Some(challenger);
        creature.follow_target = Some(challenger);
    }
    world.combat_active.insert(id);
    true
}

fn attack(world: &mut GameWorld, id: CreatureId, target: CreatureId, interval: u32) {
    let position = |world: &GameWorld, id| world.creatures.get(&id).map(|creature| creature.position);
    let (Some(from), Some(to)) = (position(world, id), position(world, target)) else {
        return;
    };
    if id == target || from.z != to.z || !world.map.read().is_sight_clear(from, to) {
        return;
    }
    let distance = from.distance_to(&to);
    let fleeing = is_fleeing(world, id);
    let Some(monster) = world.monsters.get_mut(&id) else {
        return;
    };
    monster.attack_ticks = monster.attack_ticks.saturating_add(interval);
    let ticks = monster.attack_ticks;
    let mut finished = interval != 0;
    let mut turned = false;

    for spell in spells(world, id, true) {
        if spell.is_melee && fleeing {
            continue;
        }
        let Some(monster) = world.monsters.get_mut(&id) else {
            return;
        };
        let extra = monster.extra_melee_attack;
        if extra {
            monster.last_melee_ms = now_ms();
        } else if spell.is_melee && now_ms() - monster.last_melee_ms < MELEE_INTERVAL_MS {
            continue;
        }
        if !spell.is_melee || !extra {
            if spell.interval_ms > ticks {
                finished = false;
                continue;
            }
            // Already used in this round.
            if ticks % spell.interval_ms >= interval {
                continue;
            }
        }
        if spell.range != 0 && distance > i32::from(spell.range) {
            monster.extra_melee_attack |= spell.is_melee;
            continue;
        }
        if !roll(spell.chance) {
            continue;
        }
        if spell.is_melee {
            monster.extra_melee_attack = false;
        }
        if !std::mem::replace(&mut turned, true) {
            look_at(world, id, from, to);
        }
        cast_spell(world, id, target, &spell);
        // Any of them may be gone.
        if !world.creatures.contains_key(&target) {
            break;
        }
    }
    if !turned {
        look_at(world, id, from, to);
    }
    if let Some(monster) = world.monsters.get_mut(&id).filter(|_| finished) {
        monster.attack_ticks = 0;
    }
}

fn defend(world: &mut GameWorld, id: CreatureId) {
    let Some(monster) = world.monsters.get_mut(&id) else {
        return;
    };
    monster.defense_ticks = monster.defense_ticks.saturating_add(THINK_MS);
    let ticks = monster.defense_ticks;
    let Some(kind) = get_monster_type(&monster.type_name) else {
        return;
    };
    let mut finished = true;
    for spell in spells(world, id, false) {
        if spell.interval_ms > ticks {
            finished = false;
        } else if ticks % spell.interval_ms < THINK_MS && roll(spell.chance) {
            cast_spell(world, id, id, &spell);
        }
    }
    let is_summon = world.creatures.get(&id).is_none_or(|creature| creature.master.is_some());
    if !is_summon {
        finished &= call_summons(world, id, kind, ticks);
    }
    if let Some(monster) = world.monsters.get_mut(&id).filter(|_| finished) {
        monster.defense_ticks = 0;
    }
}

/// Whether every summon had its turn.
fn call_summons(world: &mut GameWorld, id: CreatureId, kind: &MonsterType, ticks: u32) -> bool {
    const MAGIC_BLUE: u16 = 13;
    const TELEPORT: u16 = 11;
    let count = |world: &GameWorld, name: Option<&str>| {
        let summons = world.creatures.get(&id).map_or(&[][..], |creature| &creature.summons);
        let same = |other: &&CreatureId| {
            world.creatures.get(other).is_some_and(|creature| {
                name.is_none_or(|name| creature.name.eq_ignore_ascii_case(name))
            })
        };
        summons.iter().filter(same).count()
    };
    let most = usize::from(kind.max_summons);
    let mut finished = true;
    if count(world, None) >= most {
        return finished;
    }
    for block in &kind.summon_list {
        let interval = block.interval_ms.max(1);
        if interval > ticks {
            finished = false;
            continue;
        }
        if count(world, None) >= most
            || ticks % interval >= THINK_MS
            || count(world, Some(&block.name)) >= usize::from(block.max_count)
            || !roll(block.chance)
        {
            continue;
        }
        let Some(position) = world.creatures.get(&id).map(|creature| creature.position) else {
            return finished;
        };
        let placing = Placing { master: Some(id), ..Placing::default() };
        let Some(summon) = monster_creation::create_near(world, &block.name, position, placing) else {
            continue;
        };
        let stack = world.monsters.get(&id).filter(|m| m.soul_pit).map(|m| m.forge_stack as u8);
        if let Some(stack) = stack {
            monster_creation::enter_soul_pit(world, summon, stack, true);
        }
        let place = world.creatures.get(&summon).map_or(position, |creature| creature.position);
        show_effect(world, position, MAGIC_BLUE);
        show_effect(world, place, TELEPORT);
    }
    finished
}

/// Turn to the target (C++ `Monster::updateLookDirection`). On a diagonal it
/// keeps looking at the target when it already is.
fn look_at(world: &mut GameWorld, id: CreatureId, from: Position, to: Position) {
    use Direction::{East, North, South, West};
    let Some(now) = world.creatures.get(&id).map(|creature| creature.direction) else {
        return;
    };
    let (x, y) = (i32::from(to.x) - i32::from(from.x), i32::from(to.y) - i32::from(from.y));
    let direction = match x.abs().cmp(&y.abs()) {
        std::cmp::Ordering::Greater => if x < 0 { West } else { East },
        std::cmp::Ordering::Less => if y < 0 { North } else { South },
        std::cmp::Ordering::Equal => match (x < 0, y < 0, now) {
            (true, true, South) | (true, false, North) => West,
            (true, true, East) | (false, true, West) => North,
            (true, false, East) | (false, false, West) => South,
            (false, true, South) | (false, false, North) => East,
            _ => now,
        },
    };
    world.turn_creature_for_spectators(id, direction);
}

/// Cast one spell on `target`, the monster itself for the defenses.
pub fn cast_spell(world: &mut GameWorld, id: CreatureId, target: CreatureId, spell: &MonsterSpell) {
    let Some(monster) = world.monsters.get_mut(&id) else {
        return;
    };
    // The combats of the scripts read it.
    monster.combat_values = (spell.min, spell.max);

    if let Some(scripted) = spell_registry::find_monster_spell(&spell.name) {
        spell_cast::cast_as_creature(world, id, &scripted, Some(target));
        cast::process_script_casts(world);
        return;
    }
    let position = |id| world.creatures.get(&id).map(|creature| (creature.position, creature.direction));
    let (Some((from, direction)), Some((to, _))) = (position(id), position(target)) else {
        return;
    };
    let aim = match &spell.area {
        None => Aim::Creature(target),
        Some(_) if spell.need_target => Aim::Position(to),
        Some(_) if spell.need_direction => Aim::Position(from + direction),
        Some(_) => Aim::Position(from),
    };
    let spec = Rc::new(spec_of(world, spell));
    cast::land(world, Cast::new(world, id, aim, spec));
    cast::process_script_casts(world);
}

fn spec_of(world: &GameWorld, spell: &MonsterSpell) -> CombatSpec {
    let ready = |condition: &SpellCondition| match condition {
        SpellCondition::Ready(condition) => Some(condition.clone()),
        SpellCondition::MonsterOutfit { name, ticks } => {
            let outfit = world.monster_outfit(name)?;
            Some(Condition::new(ConditionType::Outfit, *ticks).with_effect(Effect::Outfit(outfit)))
        }
    };
    CombatSpec {
        kind: spell.kind,
        origin: spell.origin,
        formula: Formula::Range(spell.min, spell.max),
        effect: spell.effect,
        distance_effect: spell.distance_effect,
        cast_sound: spell.cast_sound,
        impact_sound: spell.impact_sound,
        blocked_by_armor: spell.blocked_by_armor,
        blocked_by_shield: spell.blocked_by_shield,
        aggressive: spell.aggressive,
        item_id: spell.item_id,
        conditions: spell.conditions.iter().filter_map(ready).collect(),
        area: spell.area.clone(),
        ..CombatSpec::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::creature::Creature;
    use crate::creatures::monster::monster::Monster;
    use crate::enums::creature::CreatureType;

    const RAT: CreatureId = 0x4000_0001;
    const PLAYER: CreatureId = 0x1000_0001;

    fn world() -> GameWorld {
        let mut world = GameWorld::default();
        world.creatures.insert(RAT, Creature::new(RAT, "Rat".into(), CreatureType::Monster));
        world.monsters.insert(RAT, Monster::new(RAT, "Rat".into()));
        world.creatures.insert(PLAYER, Creature::new(PLAYER, "Ana".into(), CreatureType::Player));
        world
    }

    #[test]
    fn a_challenged_monster_turns_on_who_challenged() {
        let mut world = world();
        assert!(challenge(&mut world, RAT, PLAYER, 6_000));
        assert_eq!(world.creatures[&RAT].attack_target, Some(PLAYER));
        assert!(world.combat_active.contains(&RAT) && !is_fleeing(&world, RAT));
    }

    #[test]
    fn a_summon_is_not_challenged() {
        let mut world = world();
        world.creatures.get_mut(&RAT).expect("monster").master = Some(PLAYER);
        assert!(!challenge(&mut world, RAT, PLAYER, 6_000));
        assert_eq!(world.creatures[&RAT].attack_target, None);
    }
}
