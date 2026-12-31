//! Runtime monster AI.
//!
//! Runs every tick, but each monster throttles its own target selection,
//! pathfinding and walk cadence to keep the 50ms budget stable.

use crate::game::creature_control::can_step_on;
use crate::creatures::monster::monster::{get_monster_type, MonsterType, TargetSearchType};
use crate::enums::creature::CreatureType;
use crate::game::chat_constants::TALKTYPE_MONSTER_SAY;
use crate::game::npc_events::TALKTYPE_MONSTER_YELL;
use crate::game::{condition_system, monster_attack, monster_targets};
use crate::game::game::{GameWorld, WorldToPlayerMessage};
use crate::game::movement::{calculate_step_duration, get_ground_speed};
use crate::utils::definitions::{CreatureId, Direction, Position};
use crate::world::pathfinding::{find_path, PathConfig};
use fxhash::FxHashSet;
use std::time::Duration;

#[allow(dead_code)]
const VIEW_RANGE_X: i32 = 9;
#[allow(dead_code)]
const VIEW_RANGE_Y: i32 = 7;
const SEARCH_INTERVAL_TICKS: u64 = 10; // 500ms
const PATH_RECALC_TICKS: u64 = 4; // 200ms
const IDLE_STEP_TICKS: u64 = 20; // 1s
const DEFAULT_AGGRO_RANGE: i32 = 8;
/// Grace window before an orphaned, non-spawn-anchored, masterless monster
/// (a `Game.createMonster` script add) is idle-despawned. 1200 ticks @ 50ms
/// = 60s with ZERO players in an 11×11 window (much larger than the 9×7
/// client viewport) — a safe "abandoned add" signal. Resets the instant a
/// player re-enters range. Real map spawns (`from_spawn = true`) and active
/// summons (`master` set) are exempt — this only reaps the unbounded
/// accumulation path. See `Monster::from_spawn` doc + game_functions
/// `Game.createMonster`.
const ORPHAN_DESPAWN_TICKS: u64 = 1200;

pub fn process_monster_ai(world: &mut GameWorld) {
    let current_tick = world.tick_count;
    // Iterate player_senders (small, ~100 entries) instead of all 86K+
    // creatures. Prior code was O(all creatures) per tick — measurable
    // waste with dense maps.
    let player_positions: Vec<Position> = world
        .player_senders
        .keys()
        .filter_map(|id| {
            let creature = world.creatures.get(id)?;
            if !creature.is_alive() {
                return None;
            }
            Some(creature.position)
        })
        .collect();

    if player_positions.is_empty() {
        return;
    }

    let mut candidate_ids = FxHashSet::default();
    for position in &player_positions {
        for creature_id in world.spatial.get_in_range(position, 11, 11) {
            candidate_ids.insert(creature_id);
        }
    }
    // Active-chase: reuse the `combat_active` hot-set (mantido por
    // combat_system para proc de process_combat). Garante que monstros com
    // attack_target ativo continuam pensando mesmo fora da 11x11 window.
    // Antes (sessao 19b) isto iterava TODOS os `monsters` (~89k entries) a
    // cada tick — O(N) puro. Agora O(|combat_active|) ~ <100 entries.
    for &creature_id in world.combat_active.iter() {
        candidate_ids.insert(creature_id);
    }

    let monster_ids: Vec<CreatureId> = candidate_ids
        .into_iter()
        .filter(|creature_id| {
            world
                .creatures
                .get(creature_id)
                .is_some_and(|creature| creature.is_monster() && creature.is_alive())
        })
        .collect();

    for monster_id in monster_ids {
        think(world, monster_id, current_tick);
    }
}

fn think(world: &mut GameWorld, monster_id: CreatureId, current_tick: u64) {
    let kind = world.monsters.get(&monster_id).and_then(|monster| get_monster_type(&monster.type_name));
    let Some(monster_type) = kind else {
        return;
    };

    let (monster_pos, spawn_pos) = match (
        world.creatures.get(&monster_id),
        world.monsters.get(&monster_id),
    ) {
        (Some(creature), Some(monster)) => {
            (creature.position, monster.spawn_position)
        }
        _ => return,
    };

    if !monster_type.respawn.allows(monster_pos, crate::game::world_clock::is_day()) {
        crate::game::combat_system::creature_leaves(world, monster_id);
        crate::game::creature_control::despawn(world, monster_id);
        return;
    }
    let from_spawn = world.monsters.get(&monster_id).is_some_and(|monster| monster.from_spawn);
    if from_spawn && !is_in_spawn_range(spawn_pos, monster_pos) {
        clear_targets(world, monster_id);
        crate::game::creature_control::teleport(world, monster_id, spawn_pos, true);
        return;
    }

    let target_id = refresh_target(world, monster_id, monster_pos, monster_type, current_tick);
    maybe_sound(world, monster_id, monster_pos, monster_type, current_tick);
    maybe_say(
        world,
        monster_id,
        monster_pos,
        monster_type,
        current_tick,
        target_id.is_some(),
    );

    let is_idle = target_id.is_none();
    if let Some(monster) = world.monsters.get_mut(&monster_id) {
        monster.scripted.dropped.clear();
        if is_idle && !monster.is_idle {
            if let Some(creature) = world.creatures.get_mut(&monster_id).filter(|c| c.health > 0) {
                creature.damage_map.clear();
            }
        }
        monster.is_idle = is_idle;
    }

    let Some(target_id) = target_id else {
        // ── Orphan idle-despawn ────────────────────────────────────────
        // A monster that is NOT spawn-anchored (`from_spawn == false`, i.e.
        // created out-of-band by `Game.createMonster`) AND has no master
        // accumulates forever: it has no respawn slot, no master-death
        // cascade, and the walk-back/random-walk below keeps it alive
        // indefinitely. Under sustained combat this leaked ~3k creatures/h
        // (soak 2026-05-15: 87k→108k over 7h → monster_ai density blowup →
        // tick 6ms→1200ms). Reap it once it has had zero players in an
        // 11×11 window for `ORPHAN_DESPAWN_TICKS`. The despawn precondition
        // (no players near) guarantees there are no spectators to notify,
        // so no CreatureDisappear broadcast is needed.
        let from_spawn = world
            .monsters
            .get(&monster_id)
            .map(|m| m.from_spawn)
            .unwrap_or(true);
        let has_master = world
            .creatures
            .get(&monster_id)
            .map(|c| c.master.is_some())
            .unwrap_or(false);
        if !from_spawn && !has_master {
            let player_near = world
                .spatial
                .get_in_range(&monster_pos, 11, 11)
                .into_iter()
                .any(|cid| world.players.contains_key(&cid));
            if player_near {
                if let Some(m) = world.monsters.get_mut(&monster_id) {
                    m.idle_despawn_since = None;
                }
            } else {
                let since = world
                    .monsters
                    .get_mut(&monster_id)
                    .map(|m| *m.idle_despawn_since.get_or_insert(current_tick))
                    .unwrap_or(current_tick);
                if current_tick.saturating_sub(since) >= ORPHAN_DESPAWN_TICKS {
                    crate::game::combat_system::creature_leaves(world, monster_id);
                    crate::game::creature_control::despawn(world, monster_id);
                    return;
                }
            }
        }

        let master_pos = world
            .creatures
            .get(&monster_id)
            .and_then(|creature| creature.master)
            .and_then(|master| world.creatures.get(&master))
            .map(|master| master.position);
        if let Some(master_pos) = master_pos {
            if monster_pos.distance_to(&master_pos) > 1 {
                move_towards(world, monster_id, monster_pos, master_pos, monster_type, current_tick);
            }
        } else if walk_on(world, monster_id, monster_pos, monster_type, current_tick) {
            // On its way to where a script sent it.
        } else if is_watched(world, monster_pos) {
            let last = world.creatures.get(&monster_id).map_or(current_tick, |creature| creature.last_step_time);
            if current_tick >= last + IDLE_STEP_TICKS {
                random_walk(world, monster_id, monster_pos, monster_type, current_tick);
            }
        } else if monster_pos != spawn_pos {
            move_towards(world, monster_id, monster_pos, spawn_pos, monster_type, current_tick);
        }
        return;
    };

    let Some(target_pos) = world
        .creatures
        .get(&target_id)
        .map(|creature| creature.position)
    else {
        clear_targets(world, monster_id);
        return;
    };

    let desired_distance = i32::from(monster_targets::target_distance(world, monster_id).max(1));
    let fleeing = monster_attack::is_fleeing(world, monster_id);

    let distance = monster_pos.distance_to(&target_pos);
    if fleeing {
        flee_from_target(
            world,
            monster_id,
            monster_pos,
            target_pos,
            monster_type,
            current_tick,
        );
    } else if distance > desired_distance {
        move_towards(
            world,
            monster_id,
            monster_pos,
            target_pos,
            monster_type,
            current_tick,
        );
    } else if desired_distance > 1 && distance < desired_distance {
        move_away(
            world,
            monster_id,
            monster_pos,
            target_pos,
            monster_type,
            current_tick,
        );
    }
}

fn refresh_target(
    world: &mut GameWorld,
    monster_id: CreatureId,
    monster_pos: Position,
    monster_type: &MonsterType,
    current_tick: u64,
) -> Option<CreatureId> {
    let current_target = world
        .creatures
        .get(&monster_id)
        .and_then(|creature| creature.attack_target);
    if let Some(master) = world.creatures.get(&monster_id).and_then(|creature| creature.master) {
        return target_of_master(world, monster_id, master);
    }
    let keep_range = aggro_range(monster_type) + 2;

    if let Some(target_id) = current_target {
        let still_valid = world.creatures.get(&target_id).is_some_and(|target| {
            target.is_alive()
                && target.position.z == monster_pos.z
                && monster_pos.distance_to(&target.position) <= keep_range
        });
        if still_valid && !should_change_target(world, monster_id, monster_type, current_tick) {
            return Some(target_id);
        }
    }

    if !monster_type.can_target || !can_search_target(world, monster_id, current_tick) {
        return current_target;
    }

    let candidates = candidate_players(world, monster_id, monster_pos, monster_type);
    let next_target = select_target(
        world,
        monster_id,
        monster_pos,
        monster_type,
        current_tick,
        &candidates,
    );

    if let Some(monster) = world.monsters.get_mut(&monster_id) {
        monster.last_target_tick = current_tick;
    }

    if let Some(creature) = world.creatures.get_mut(&monster_id) {
        creature.attack_target = next_target;
        creature.follow_target = next_target;
    }
    // Sincronizar combat_active: monstros com target sao processados por
    // process_combat (em vez de varrer os 86K+ creatures do mapa).
    if next_target.is_some() {
        world.combat_active.insert(monster_id);
        if let Some(tid) = next_target {
            world.combat_active.insert(tid);
            crate::game::combat_validation::on_attacked(world, tid);
        }
    } else {
        world.combat_active.remove(&monster_id);
    }

    next_target
}

/// A summon attacks what its master does, and nobody else.
fn target_of_master(
    world: &mut GameWorld,
    monster_id: CreatureId,
    master: CreatureId,
) -> Option<CreatureId> {
    let target = world
        .creatures
        .get(&master)
        .and_then(|creature| creature.attack_target)
        .filter(|target| *target != monster_id && world.creatures.contains_key(target));
    if let Some(creature) = world.creatures.get_mut(&monster_id) {
        creature.attack_target = target;
        creature.follow_target = target;
    }
    if target.is_some() {
        world.combat_active.insert(monster_id);
    } else {
        world.combat_active.remove(&monster_id);
    }
    target
}

fn can_search_target(world: &GameWorld, monster_id: CreatureId, current_tick: u64) -> bool {
    world.monsters.get(&monster_id).is_some_and(|monster| {
        monster.last_target_tick == 0
            || current_tick >= monster.last_target_tick + SEARCH_INTERVAL_TICKS
    })
}

fn should_change_target(
    world: &GameWorld,
    monster_id: CreatureId,
    monster_type: &MonsterType,
    current_tick: u64,
) -> bool {
    let challenged = world.monsters.get(&monster_id).is_some_and(|monster| {
        monster.challenged_until_ms > crate::creatures::player::combat_state::now_ms()
    });
    if challenged
        || monster_type.change_target_interval_ms == 0
        || monster_type.change_target_chance == 0
    {
        return false;
    }

    let interval_ticks =
        ((u64::from(monster_type.change_target_interval_ms) + 49) / 50).max(SEARCH_INTERVAL_TICKS);
    let Some(monster) = world.monsters.get(&monster_id) else {
        return false;
    };
    if monster.last_target_tick != 0 && current_tick < monster.last_target_tick + interval_ticks {
        return false;
    }

    let roll = (seed(monster_id, current_tick, 17) % 100) as u8;
    roll < monster_type.change_target_chance
}

fn candidate_players(
    world: &GameWorld,
    monster_id: CreatureId,
    monster_pos: Position,
    monster_type: &MonsterType,
) -> Vec<CreatureId> {
    let range = aggro_range(monster_type);
    let map_guard = world.map.read();
    world
        .spatial
        .get_in_range(&monster_pos, range, range)
        .into_iter()
        .filter(|creature_id| world.player_senders.contains_key(creature_id))
        .filter(|creature_id| {
            world.creatures.get(creature_id).is_some_and(|target| {
                target.is_alive()
                    && target.position.z == monster_pos.z
                    && monster_pos.distance_to(&target.position) <= range
                    // Skip invisible players (most monsters can see invisible in modern Tibia)
                    && !world.players.get(creature_id).is_some_and(|p| {
                        p.ghost_mode || world.tick_count < p.login_protection_until_tick
                    })
            })
        })
        // C++ Monster::isTarget (monster.cpp:941-957) rejeita target em PZ.
        // Antes Rust nao checava → monstro travava AI tentando bater alvo
        // intocavel (combat_validation bloqueia o hit, mas AI ja focou).
        .filter(|player_id| {
            world
                .creatures
                .get(player_id)
                .map(|c| c.position)
                .and_then(|pos| map_guard.get_tile(&pos))
                .map(|tile| !tile.flags.protection_zone)
                .unwrap_or(true)
        })
        // C++ Creature::isOpponent rejeita PlayerFlags_t::IgnoredByMonsters.
        .filter(|player_id| {
            world
                .players
                .get(player_id)
                .is_none_or(|p| {
                    !p.has_flag(crate::creatures::player::combat_state::FLAG_IGNORED_BY_MONSTERS)
                })
        })
        .filter(|player_id| {
            monster_type.is_hostile
                || is_aggressor(world, monster_id, *player_id, current_tick_hint(world))
        })
        .collect()
}

fn current_tick_hint(world: &GameWorld) -> u64 {
    world.tick_count
}

fn is_aggressor(
    world: &GameWorld,
    monster_id: CreatureId,
    player_id: CreatureId,
    current_tick: u64,
) -> bool {
    world.creatures.get(&player_id).is_some_and(|creature| {
        creature.attack_target == Some(monster_id)
            || current_tick.saturating_sub(creature.last_attack_tick) <= SEARCH_INTERVAL_TICKS * 2
    })
}

fn select_target(
    world: &GameWorld,
    monster_id: CreatureId,
    monster_pos: Position,
    monster_type: &MonsterType,
    current_tick: u64,
    candidates: &[CreatureId],
) -> Option<CreatureId> {
    if candidates.is_empty() {
        return None;
    }

    // Deterministic per-monster pick using `pick_seeded`. Multiple candidates
    // sharing the same tick will not collide because the seed mixes
    // `monster_id`. Production callers that prefer global RNG can instead
    // call `pick(&mut rand::thread_rng())`.
    match monster_type
        .target_strategy
        .pick_seeded(seed(monster_id, current_tick, candidates.len() as u64))
    {
        TargetSearchType::Nearest => candidates.iter().copied().min_by_key(|target_id| {
            world
                .creatures
                .get(target_id)
                .map(|creature| monster_pos.distance_to(&creature.position))
                .unwrap_or(i32::MAX)
        }),
        TargetSearchType::Weakest => candidates.iter().copied().min_by_key(|target_id| {
            world
                .creatures
                .get(target_id)
                .map(|creature| creature.health.max(1))
                .unwrap_or(i32::MAX)
        }),
        // C++ TARGETSEARCH_DAMAGE: maior dano causado a esse monstro entre
        // os candidatos. Lookup em creature.damage_map (HashMap<attacker_id,
        // (i64 total, u64 last_tick)>). Sem entries → fallback Nearest.
        // Usado por bosses (Ferumbras, Soul Pit, Hazard) com strategy=damage.
        TargetSearchType::MostDamage => {
            let monster_creature = world.creatures.get(&monster_id);
            candidates
                .iter()
                .copied()
                .max_by_key(|cand_id| {
                    monster_creature
                        .and_then(|c| c.damage_map.get(cand_id).map(|(total, _)| *total))
                        .unwrap_or(0)
                })
                .or_else(|| {
                    // Fallback: se nenhum damage tracked, usar nearest.
                    candidates.iter().copied().min_by_key(|target_id| {
                        world
                            .creatures
                            .get(target_id)
                            .map(|creature| monster_pos.distance_to(&creature.position))
                            .unwrap_or(i32::MAX)
                    })
                })
        }
        TargetSearchType::Random => {
            let index = (seed(monster_id, current_tick, 31) as usize) % candidates.len();
            candidates.get(index).copied()
        }
    }
}

fn aggro_range(monster_type: &MonsterType) -> i32 {
    i32::from(monster_type.target_distance.max(1)).max(DEFAULT_AGGRO_RANGE)
}

/// C++ `Monster::isInSpawnRange`: one drawn too far goes back.
fn is_in_spawn_range(spawn: Position, position: Position) -> bool {
    use crate::config::{get_boolean, get_integer};
    get_boolean("allowLureCreatures")
        || is_near(spawn, position, get_integer("deSpawnRadius"), get_integer("deSpawnRange"))
}

/// Without a radius nothing is far; without floors only the radius counts.
fn is_near(spawn: Position, position: Position, radius: i64, floors: i64) -> bool {
    let away = spawn.x.abs_diff(position.x).max(spawn.y.abs_diff(position.y));
    let in_radius = radius == -1 || i64::from(away) <= radius;
    radius == 0 || (in_radius && (floors == 0 || i64::from(spawn.z.abs_diff(position.z)) <= floors))
}

/// C++ `Monster::onThinkSound`.
fn maybe_sound(
    world: &mut GameWorld,
    id: CreatureId,
    position: Position,
    monster_type: &MonsterType,
    current_tick: u64,
) {
    let sounds = &monster_type.sounds;
    let Some(monster) = world.monsters.get_mut(&id).filter(|_| !sounds.ids.is_empty()) else { return };
    let interval = u64::from(sounds.interval_ms).div_ceil(50);
    if interval == 0 || current_tick < monster.last_sound_tick + interval {
        return;
    }
    monster.last_sound_tick = current_tick;
    let chance = i32::try_from(sounds.chance).unwrap_or(100);
    if chance >= crate::combat::uniform_random(1, 100) {
        let index = crate::combat::uniform_random(0, sounds.ids.len() as i32 - 1);
        crate::game::cast::play_sounds(world, id, position, sounds.ids[index as usize], 0);
    }
}

fn maybe_say(
    world: &mut GameWorld,
    monster_id: CreatureId,
    monster_pos: Position,
    monster_type: &MonsterType,
    current_tick: u64,
    active: bool,
) {
    if !active
        || monster_type.voice_interval_ms == 0
        || monster_type.voice_chance == 0
        || monster_type.voices.is_empty()
    {
        return;
    }

    let interval_ticks = ((u64::from(monster_type.voice_interval_ms) + 49) / 50).max(1);
    let can_speak = world.monsters.get(&monster_id).is_some_and(|monster| {
        monster.last_voice_tick == 0 || current_tick >= monster.last_voice_tick + interval_ticks
    });
    if !can_speak {
        return;
    }

    let roll = (seed(monster_id, current_tick, 97) % 100) as u8;
    if roll >= monster_type.voice_chance {
        return;
    }

    let index = (seed(monster_id, current_tick, 131) as usize) % monster_type.voices.len();
    let voice = &monster_type.voices[index];
    let kind = if voice.yell { TALKTYPE_MONSTER_YELL } else { TALKTYPE_MONSTER_SAY };
    let name = world
        .creatures
        .get(&monster_id)
        .map(|creature| creature.name.clone())
        .unwrap_or_else(|| monster_type.name.clone());

    world.broadcast_in_range(
        &monster_pos,
        if voice.yell { 18 } else { 9 },
        if voice.yell { 14 } else { 7 },
        WorldToPlayerMessage::CreatureSay {
            creature_id: monster_id,
            name,
            level: 0,
            speak_type: kind,
            position: monster_pos,
            text: voice.text.clone(),
        },
    );

    if let Some(monster) = world.monsters.get_mut(&monster_id) {
        monster.last_voice_tick = current_tick;
    }
    world.note_speech(monster_id, kind, &voice.text, None);
}

/// Next step of `monster:walkTo`; `false` when there is no way left to go.
fn walk_on(
    world: &mut GameWorld,
    id: CreatureId,
    from: Position,
    monster_type: &MonsterType,
    current_tick: u64,
) -> bool {
    let path = world.monsters.get(&id).map(|monster| &monster.scripted.path);
    let Some(direction) = path.and_then(|path| path.front().copied()) else {
        return false;
    };
    if !can_step(world, id, from, current_tick, direction) {
        return true;
    }
    let next = from + direction;
    let free = can_step_on(world, id, next, false);
    let walked = free && try_move(world, id, from, direction, monster_type, current_tick, None);
    let arrived = world.creatures.get(&id).is_some_and(|monster| monster.position == next);
    if let Some(monster) = world.monsters.get_mut(&id) {
        if walked && arrived {
            monster.scripted.path.pop_front();
        } else {
            monster.scripted.path.clear();
        }
    }
    walked
}

/// Somebody has the monster on the screen: it wanders and does not go home.
fn is_watched(world: &GameWorld, position: Position) -> bool {
    world.spatial.get_in_range(&position, 9, 7).iter().any(|id| world.player_senders.contains_key(id))
}

/// C++ `Monster::getRandomStep`.
fn random_walk(
    world: &mut GameWorld,
    monster_id: CreatureId,
    from: Position,
    monster_type: &MonsterType,
    current_tick: u64,
) {
    const SIDES: [Direction; 4] = [Direction::North, Direction::East, Direction::South, Direction::West];
    let Some(monster) = world.monsters.get(&monster_id) else { return };
    let (home, stays) = (monster.spawn_position, monster.from_spawn);
    let first = seed(monster_id, current_tick, 7) as usize;
    let free = (0..SIDES.len()).map(|turn| SIDES[(first + turn) % SIDES.len()]).find(|&side| {
        let to = from + side;
        (!stays || is_in_spawn_range(home, to)) && can_step_on(world, monster_id, to, false)
    });
    if let Some(side) = free {
        try_move(world, monster_id, from, side, monster_type, current_tick, None);
    }
}

fn flee_from_target(
    world: &mut GameWorld,
    monster_id: CreatureId,
    monster_pos: Position,
    target_pos: Position,
    monster_type: &MonsterType,
    current_tick: u64,
) {
    let mut options = candidate_directions_away(monster_pos, target_pos);
    options.sort_by_key(|direction| {
        let next = monster_pos + *direction;
        -next.distance_to(&target_pos)
    });

    for direction in options {
        if try_move(
            world,
            monster_id,
            monster_pos,
            direction,
            monster_type,
            current_tick,
            None,
        ) {
            return;
        }
    }
}

fn move_away(
    world: &mut GameWorld,
    monster_id: CreatureId,
    monster_pos: Position,
    target_pos: Position,
    monster_type: &MonsterType,
    current_tick: u64,
) {
    flee_from_target(
        world,
        monster_id,
        monster_pos,
        target_pos,
        monster_type,
        current_tick,
    );
}

fn move_towards(
    world: &mut GameWorld,
    monster_id: CreatureId,
    monster_pos: Position,
    target_pos: Position,
    monster_type: &MonsterType,
    current_tick: u64,
) {
    let path_due = world.monsters.get(&monster_id).is_some_and(|monster| {
        monster.last_path_tick == 0 || current_tick >= monster.last_path_tick + PATH_RECALC_TICKS
    });
    if !path_due {
        return;
    }

    if let Some(monster) = world.monsters.get_mut(&monster_id) {
        monster.last_path_tick = current_tick;
    }
    // A diagonal step takes longer, so this holds for every direction. The
    // search is the expensive part, and `try_move` would drop its result.
    if !monster_type.can_walk
        || world.is_rooted(monster_id)
        || !can_step(world, monster_id, monster_pos, current_tick, Direction::North)
    {
        return;
    }

    let preferred = next_path_direction(world, monster_id, monster_pos, target_pos);
    if let Some(direction) = preferred {
        let _ = try_move(
            world,
            monster_id,
            monster_pos,
            direction,
            monster_type,
            current_tick,
            Some(target_pos),
        );
    }
}

fn next_path_direction(
    world: &GameWorld,
    monster_id: CreatureId,
    from: Position,
    to: Position,
) -> Option<Direction> {
    let config = PathConfig {
        max_nodes: 100,
        timeout: Duration::from_millis(2),
        allow_diagonal: true,
        ..PathConfig::default()
    };

    let path_opt = {
        let map_guard = world.map.read();
        find_path(from, to, &*map_guard, &config)
    };
    if let Some(path) = path_opt {
        for direction in path {
            let next = from + direction;
            if can_step_on(world, monster_id, next, false) {
                return Some(direction);
            }
        }
    }

    preferred_direction(from, to)
}

fn try_move(
    world: &mut GameWorld,
    monster_id: CreatureId,
    from: Position,
    preferred: Direction,
    monster_type: &MonsterType,
    current_tick: u64,
    target_pos: Option<Position>,
) -> bool {
    if !monster_type.can_walk
        || world.is_rooted(monster_id)
        || !can_step(world, monster_id, from, current_tick, preferred)
    {
        return false;
    }

    let hurt = world.monsters.get(&monster_id).is_some_and(|monster| monster.ignores_fields);
    let tries = [false, true].into_iter().take(1 + usize::from(hurt));
    let steps = tries.flat_map(|through| rotate_directions(preferred).into_iter().map(move |to| (to, through)));
    for (direction, through_fields) in steps {
        let next = from + direction;
        if target_pos == Some(next) || !can_step_on(world, monster_id, next, through_fields) {
            continue;
        }
        if let Some(monster) = world.monsters.get_mut(&monster_id) {
            monster.ignores_fields = false;
        }
        // Push blocking items/creatures from the destination tile (C++ Monster::getNextStep)
        if monster_type.can_push_items || monster_type.can_push_creatures {
            if monster_type.can_push_items {
                push_items(world, &next, direction);
            }
            if monster_type.can_push_creatures {
                push_creatures(world, &next, monster_id);
            }
        }

        let stumble = condition_system::drunken_step(world, monster_id, direction);
        let next = from + stumble;
        if stumble != direction && !can_step_on(world, monster_id, next, true) {
            // The step is lost.
            if let Some(creature) = world.creatures.get_mut(&monster_id) {
                creature.last_step_time = current_tick;
            }
            return false;
        }
        let facing = facing_direction(from, next).unwrap_or(stumble);
        return world.move_creature_for_spectators(monster_id, next, facing);
    }

    false
}

/// Push blocking items on a tile to perpendicular tiles (C++ Monster::pushItems).
/// Items must be movable AND (block_path OR block_solid). Max 20 pushed, 10 removed.
fn push_items(world: &mut GameWorld, tile_pos: &Position, direction: Direction) {
    use crate::items::item_type::get_item_type;

    let items_to_push: Vec<(u16, u8)> = {
        let map_guard = world.map.read();
        let Some(tile) = map_guard.get_tile(tile_pos) else {
            return;
        };
        // Don't push items in houses
        if tile.house_id.is_some() {
            return;
        }
        // Collect items that need pushing (movable + blocking)
        tile.items
            .iter()
            .filter(|item| {
                get_item_type(item.type_id).map_or(false, |it| {
                    it.flags.moveable && (it.flags.block_path || it.flags.block_solid)
                })
            })
            .map(|item| (item.type_id, item.subtype))
            .collect()
    };

    if items_to_push.is_empty() {
        return;
    }

    let push_offsets = get_push_item_offsets(direction);
    let mut move_count = 0u32;
    let mut remove_count = 0u32;

    for (type_id, _subtype) in items_to_push {
        if move_count >= 20 && remove_count >= 10 {
            break;
        }

        // Try to push to perpendicular tiles
        let mut pushed = false;
        if move_count < 20 {
            for &(dx, dy) in &push_offsets {
                let target = Position::new(
                    (tile_pos.x as i32 + dx as i32) as u16,
                    (tile_pos.y as i32 + dy as i32) as u16,
                    tile_pos.z,
                );
                let target_walkable = world
                    .map
                    .read()
                    .get_tile(&target)
                    .map(|t| t.is_walkable())
                    .unwrap_or(false);
                if target_walkable {
                    // Move item: remove from source, add to target. We take the
                    // write guard twice because tile_pos and target are distinct
                    // entries; doing it inside one guard would need split-borrow.
                    let removed_item = {
                        let mut map = world.map.write();
                        map.get_tile_mut(tile_pos).and_then(|tile| {
                            tile.items
                                .iter()
                                .position(|i| i.type_id == type_id)
                                .map(|idx| tile.items.remove(idx))
                        })
                    };
                    if let Some(item) = removed_item {
                        let mut map = world.map.write();
                        if let Some(target_tile) = map.get_tile_mut(&target) {
                            target_tile.add_tile_item(item);
                        }
                        pushed = true;
                        move_count += 1;
                        break;
                    }
                }
            }
        }

        // If push failed, try to remove (C++ skips corpses, we skip container items)
        if !pushed && remove_count < 10 {
            let is_container = get_item_type(type_id).map_or(false, |it| it.flags.container);
            if !is_container {
                if let Some(tile) = world.map.write().get_tile_mut(tile_pos) {
                    if let Some(idx) = tile.items.iter().position(|i| i.type_id == type_id) {
                        tile.items.remove(idx);
                        remove_count += 1;
                    }
                }
            }
        }
    }

    // POFF effect when items are removed
    if remove_count > 0 {
        world.broadcast_in_range(
            tile_pos,
            9,
            7,
            WorldToPlayerMessage::MagicEffect {
                position: *tile_pos,
                effect_id: 3, // CONST_ME_POFF (C++ utils_definitions.hpp)
                actor: 0,
            },
        );
    }
}

/// Push pushable monsters on a tile to adjacent tiles (C++ Monster::pushCreatures).
/// If push fails, the monster is killed.
fn push_creatures(world: &mut GameWorld, tile_pos: &Position, pusher_id: CreatureId) {
    // Collect creature IDs on this tile (excluding the pusher)
    let creatures_on_tile: Vec<CreatureId> = {
        let map_guard = world.map.read();
        let Some(tile) = map_guard.get_tile(tile_pos) else {
            return;
        };
        tile.creatures
            .iter()
            .copied()
            .filter(|&cid| cid != pusher_id)
            .collect()
    };

    let directions = [
        Direction::North,
        Direction::West,
        Direction::East,
        Direction::South,
    ];

    let mut killed_count = 0u32;

    for creature_id in creatures_on_tile {
        // Only push other monsters that are pushable.
        // C++ Monster::isPushable: m_monsterType->info.pushable && baseSpeed != 0
        // Rust mirrors that with the MonsterType.pushable flag + non-zero speed.
        let is_pushable_monster = world.monsters.contains_key(&creature_id)
            && world
                .creatures
                .get(&creature_id)
                .is_some_and(|c| c.creature_type == CreatureType::Monster && c.speed != 0)
            && world
                .monsters
                .get(&creature_id)
                .and_then(|m| get_monster_type(&m.type_name))
                .is_some_and(|mt| mt.pushable);

        if !is_pushable_monster {
            continue;
        }

        // Try each direction (shuffled via seed)
        let mut pushed = false;
        let s = seed(creature_id, world.tick_count, 13);
        for i in 0..4 {
            let dir = directions[((s as usize) + i) % 4];
            let target = *tile_pos + dir;
            let can_move = world
                .map
                .read()
                .get_tile(&target)
                .map_or(false, |t| t.is_walkable() && !t.flags.immovable_block_path);
            if can_move {
                if world.move_creature_for_spectators(creature_id, target, dir) {
                    pushed = true;
                    break;
                }
            }
        }

        // If push failed, kill the monster
        if !pushed {
            if let Some(creature) = world.creatures.get_mut(&creature_id) {
                creature.health = 0;
            }
            killed_count += 1;
        }
    }

    if killed_count > 0 {
        world.broadcast_in_range(
            tile_pos,
            9,
            7,
            WorldToPlayerMessage::MagicEffect {
                position: *tile_pos,
                effect_id: 4, // CONST_ME_BLOCKHIT (C++ utils_definitions.hpp)
                actor: 0,
            },
        );
    }
}

/// Get perpendicular tile offsets for pushing items based on direction (C++ Monster::getPushItemLocationOptions).
fn get_push_item_offsets(direction: Direction) -> Vec<(i8, i8)> {
    match direction {
        Direction::West | Direction::East => vec![(0, -1), (0, 1)],
        Direction::North | Direction::South => vec![(-1, 0), (1, 0)],
        Direction::NorthWest => vec![(0, -1), (-1, 0)],
        Direction::NorthEast => vec![(0, -1), (1, 0)],
        Direction::SouthWest => vec![(0, 1), (-1, 0)],
        Direction::SouthEast => vec![(0, 1), (1, 0)],
    }
}

fn can_step(
    world: &GameWorld,
    monster_id: CreatureId,
    position: Position,
    current_tick: u64,
    direction: Direction,
) -> bool {
    let Some(creature) = world.creatures.get(&monster_id).filter(|creature| creature.speed > 0) else {
        return false;
    };
    let map_guard = world.map.read();
    let ground_speed = get_ground_speed(&*map_guard, &position);
    drop(map_guard);
    let step_ms = calculate_step_duration(creature.speed, ground_speed, direction.is_diagonal());
    let step_ticks = ((u64::from(step_ms) + 49) / 50).max(1);
    current_tick >= creature.last_step_time.saturating_add(step_ticks)
}

fn preferred_direction(from: Position, to: Position) -> Option<Direction> {
    let dx = (to.x as i32 - from.x as i32).signum();
    let dy = (to.y as i32 - from.y as i32).signum();
    match (dx, dy) {
        (0, 0) => None,
        (0, -1) => Some(Direction::North),
        (1, -1) => Some(Direction::NorthEast),
        (1, 0) => Some(Direction::East),
        (1, 1) => Some(Direction::SouthEast),
        (0, 1) => Some(Direction::South),
        (-1, 1) => Some(Direction::SouthWest),
        (-1, 0) => Some(Direction::West),
        (-1, -1) => Some(Direction::NorthWest),
        _ => None,
    }
}

/// Side a creature looks at after a step: a diagonal one looks north or south.
pub(crate) fn facing_direction(from: Position, to: Position) -> Option<Direction> {
    let dx = i32::from(to.x) - i32::from(from.x);
    let dy = i32::from(to.y) - i32::from(from.y);
    match (dx, dy) {
        (0, 0) => None,
        _ if dx.abs() > dy.abs() => Some(if dx > 0 { Direction::East } else { Direction::West }),
        _ => Some(if dy > 0 { Direction::South } else { Direction::North }),
    }
}

fn rotate_directions(preferred: Direction) -> [Direction; 8] {
    const DIRECTIONS: [Direction; 8] = [
        Direction::North,
        Direction::NorthEast,
        Direction::East,
        Direction::SouthEast,
        Direction::South,
        Direction::SouthWest,
        Direction::West,
        Direction::NorthWest,
    ];

    let index = DIRECTIONS
        .iter()
        .position(|direction| *direction == preferred)
        .unwrap_or(0);

    [
        DIRECTIONS[index],
        DIRECTIONS[(index + 1) % 8],
        DIRECTIONS[(index + 7) % 8],
        DIRECTIONS[(index + 2) % 8],
        DIRECTIONS[(index + 6) % 8],
        DIRECTIONS[(index + 3) % 8],
        DIRECTIONS[(index + 5) % 8],
        DIRECTIONS[(index + 4) % 8],
    ]
}

fn candidate_directions_away(from: Position, target: Position) -> Vec<Direction> {
    let mut directions = vec![
        Direction::North,
        Direction::East,
        Direction::South,
        Direction::West,
        Direction::NorthEast,
        Direction::SouthEast,
        Direction::SouthWest,
        Direction::NorthWest,
    ];
    directions.sort_by_key(|direction| {
        let next = from + *direction;
        -next.distance_to(&target)
    });
    directions
}

fn clear_targets(world: &mut GameWorld, monster_id: CreatureId) {
    if let Some(creature) = world.creatures.get_mut(&monster_id) {
        creature.attack_target = None;
        creature.follow_target = None;
    }
    world.combat_active.remove(&monster_id);
}

fn seed(monster_id: CreatureId, current_tick: u64, salt: u64) -> u64 {
    ((u64::from(monster_id) << 32) ^ current_tick).wrapping_mul(31) ^ salt
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::monster::monster::{
        LootEntry, MonsterType, MonsterVoice, TargetStrategyWeights,
    };
    use crate::enums::creature::RaceType;
    use std::collections::HashMap;

    /// Cria um MonsterType minimo populando todos campos requeridos.
#[test]
    fn a_monster_belongs_near_its_spawn() {
        let spawn = Position::new(100, 100, 7);
        assert!(is_near(spawn, Position::new(150, 50, 9), 50, 2));
        assert!(!is_near(spawn, Position::new(151, 100, 7), 50, 2));
        assert!(!is_near(spawn, Position::new(100, 100, 10), 50, 2));
        assert!(is_near(spawn, Position::new(100, 100, 15), 50, 0));
        assert!(is_near(spawn, Position::new(900, 900, 15), 0, 2));
        assert!(is_near(spawn, Position::new(900, 900, 7), -1, 2));
    }

    fn make_monster_type(name: &str) -> MonsterType {
        MonsterType {
            outfit: Default::default(),
            condition_immunities: Default::default(),
            damage_immunities: Default::default(),
            events: Vec::new(),
            name: name.to_string(),
            name_description: format!("a {}", name.to_lowercase()),
            race: RaceType::Blood,
            experience: 0,
            health: 100,
            health_max: 100,
            speed: 200,
            armor: 0,
            defense: 0,
            run_health: 0,
            light_level: 0,
            light_color: 0,
            target_distance: 1,
            is_hostile: true,
            can_push_items: false,
            can_push_creatures: false,
            is_boss: false,
            is_bosstiary: false,
            in_bestiary: false,
            attackable: true,
            can_walk: true,
            can_target: true,
            variant: String::new(),
            sounds: Default::default(),
            skull: crate::enums::creature::Skull::None,
            respawn: Default::default(),
            corpse_id: 0,
            change_target_interval_ms: 0,
            change_target_chance: 0,
            target_strategy: TargetStrategyWeights::default(),
            attack_spells: Vec::new(),
            defense_spells: Vec::new(),
            voice_interval_ms: 0,
            voice_chance: 0,
            voices: Vec::new(),
            loot: Vec::<LootEntry>::new(),
            elements: HashMap::new(),
            faction: 0,
            enemy_factions: Vec::new(),
            max_summons: 0,
            race_id: 0,
            summon_list: Vec::new(),
            static_attack_chance: 95,
            reflect_map: HashMap::new(),
            healing_map: HashMap::new(),
            mitigation: 0.0,
            is_summonable: false,
            is_convinceable: false,
            pushable: false,
            mana_cost: 0,
            can_walk_on_fire: false,
            can_walk_on_energy: false,
            can_walk_on_poison: false,
            bestiary_class: String::new(),
            bestiary_stars: 0,
            bestiary_occurrence: 0,
            bestiary_locations: String::new(),
            bestiary_charm_points: 0,
            crit_chance: 0,
            target_strategy_damage: 0,
            is_preyable: false,
            is_prey_exclusive: false,
            is_illusionable: false,
            is_health_hidden: false,
            is_blockable: false,
            is_forge_creature: false,
            is_familiar: false,
            target_prefer_player: false,
            target_prefer_master: false,
            bestiary_race: 0,
            unlocks: Default::default(),
        }
    }

    // ─────────────────────────────────────────────────────────────────────
    // preferred_direction / facing_direction — testes geometricos
    // ─────────────────────────────────────────────────────────────────────

    #[test]
    fn test_preferred_direction_cardinal() {
        let from = Position::new(100, 100, 7);
        assert_eq!(
            preferred_direction(from, Position::new(100, 99, 7)),
            Some(Direction::North)
        );
        assert_eq!(
            preferred_direction(from, Position::new(101, 100, 7)),
            Some(Direction::East)
        );
        assert_eq!(
            preferred_direction(from, Position::new(100, 101, 7)),
            Some(Direction::South)
        );
        assert_eq!(
            preferred_direction(from, Position::new(99, 100, 7)),
            Some(Direction::West)
        );
    }

    #[test]
    fn test_preferred_direction_diagonal() {
        let from = Position::new(100, 100, 7);
        assert_eq!(
            preferred_direction(from, Position::new(101, 99, 7)),
            Some(Direction::NorthEast)
        );
        assert_eq!(
            preferred_direction(from, Position::new(99, 101, 7)),
            Some(Direction::SouthWest)
        );
    }

    #[test]
    fn test_preferred_direction_same_position_is_none() {
        let p = Position::new(100, 100, 7);
        assert!(preferred_direction(p, p).is_none());
    }

    // ─────────────────────────────────────────────────────────────────────
    // aggro_range / combat_distance — params do MonsterType
    // ─────────────────────────────────────────────────────────────────────

    #[test]
    fn test_aggro_range_uses_max_of_target_distance_and_default() {
        let mut mt = make_monster_type("Rat");
        mt.target_distance = 3;
        assert_eq!(aggro_range(&mt), DEFAULT_AGGRO_RANGE); // default=8 maior

        let mut mt2 = make_monster_type("Demon");
        mt2.target_distance = 12;
        assert_eq!(aggro_range(&mt2), 12);
    }

    // ─────────────────────────────────────────────────────────────────────
    // candidate_directions_away — fugir do alvo
    // ─────────────────────────────────────────────────────────────────────

    #[test]
    fn test_candidate_directions_away_prefers_opposite() {
        // Alvo no leste (East). Direcoes fora do East devem vir antes.
        let from = Position::new(100, 100, 7);
        let target = Position::new(105, 100, 7);
        let dirs = candidate_directions_away(from, target);
        // primeiro elemento deve aumentar distance
        let first = from + dirs[0];
        let last = from + dirs[dirs.len() - 1];
        assert!(
            first.distance_to(&target) >= last.distance_to(&target),
            "primeiro deve ser tao longe ou mais longe que ultimo"
        );
        // Direcao oeste deve estar antes da direcao leste
        let west_idx = dirs.iter().position(|&d| d == Direction::West).unwrap();
        let east_idx = dirs.iter().position(|&d| d == Direction::East).unwrap();
        assert!(west_idx < east_idx);
    }

    // ─────────────────────────────────────────────────────────────────────
    // rotate_directions — ordering invariants
    // ─────────────────────────────────────────────────────────────────────

    #[test]
    fn test_rotate_directions_preferred_first() {
        let order = rotate_directions(Direction::North);
        assert_eq!(order[0], Direction::North);
        assert_eq!(order.len(), 8);

        let order_e = rotate_directions(Direction::East);
        assert_eq!(order_e[0], Direction::East);
    }

    // ─────────────────────────────────────────────────────────────────────
    // seed — determinismo
    // ─────────────────────────────────────────────────────────────────────

    #[test]
    fn test_seed_deterministic_per_input() {
        let s1 = seed(42, 1000, 7);
        let s2 = seed(42, 1000, 7);
        assert_eq!(s1, s2);
        assert_ne!(s1, seed(43, 1000, 7));
        assert_ne!(s1, seed(42, 1001, 7));
        assert_ne!(s1, seed(42, 1000, 8));
    }

    // ─────────────────────────────────────────────────────────────────────
    // can_search_target / should_change_target — gating logic
    // ─────────────────────────────────────────────────────────────────────

    #[test]
    fn test_can_search_target_first_call_always_true() {
        let mut world = GameWorld::default();
        world
            .monsters
            .insert(1, crate::creatures::monster::Monster::new(1, "Rat".into()));
        // last_target_tick == 0 → true
        assert!(can_search_target(&world, 1, 100));
    }

    #[test]
    fn test_can_search_target_throttles_within_interval() {
        let mut world = GameWorld::default();
        let mut monster = crate::creatures::monster::Monster::new(1, "Rat".into());
        monster.last_target_tick = 100;
        world.monsters.insert(1, monster);
        // 100 + 5 (interval=10) → ainda nao
        assert!(!can_search_target(&world, 1, 105));
        // 100 + 10 → sim
        assert!(can_search_target(&world, 1, 110));
    }

    #[test]
    fn test_should_change_target_disabled_for_zero_interval_or_chance() {
        let mut world = GameWorld::default();
        world
            .monsters
            .insert(1, crate::creatures::monster::Monster::new(1, "Rat".into()));

        let mut mt = make_monster_type("Rat");
        mt.change_target_interval_ms = 0;
        mt.change_target_chance = 50;
        assert!(!should_change_target(&world, 1, &mt, 1000));

        let mut mt2 = make_monster_type("Rat");
        mt2.change_target_interval_ms = 1000;
        mt2.change_target_chance = 0;
        assert!(!should_change_target(&world, 1, &mt2, 1000));
    }

    // ─────────────────────────────────────────────────────────────────────
    // select_target — strategies
    // ─────────────────────────────────────────────────────────────────────

    #[test]
    fn test_select_target_empty_returns_none() {
        let world = GameWorld::default();
        let mt = make_monster_type("Rat");
        let pos = Position::new(100, 100, 7);
        assert!(select_target(&world, 1, pos, &mt, 0, &[]).is_none());
    }

    #[test]
    fn test_select_target_nearest_picks_closest() {
        let mut world = GameWorld::default();
        for (id, x) in [(10, 102), (11, 105), (12, 101)] {
            let mut c = crate::creatures::creature::Creature::new(
                id,
                "Player".into(),
                CreatureType::Player,
            );
            c.position = Position::new(x, 100, 7);
            c.health = 100;
            c.health_max = 100;
            world.add_creature(c);
        }
        let mut mt = make_monster_type("Rat");
        // Pick weights tudo no Nearest
        mt.target_strategy = TargetStrategyWeights {
            nearest: 100,
            health: 0,
            damage: 0,
            random: 0,
        };
        let pick = select_target(&world, 1, Position::new(100, 100, 7), &mt, 0, &[10, 11, 12]);
        assert_eq!(pick, Some(12), "12 esta a 1 tile, mais proximo");
    }

    #[test]
    fn test_select_target_weakest_picks_lowest_hp() {
        let mut world = GameWorld::default();
        for (id, hp) in [(10, 100), (11, 5), (12, 50)] {
            let mut c = crate::creatures::creature::Creature::new(
                id,
                "Player".into(),
                CreatureType::Player,
            );
            c.position = Position::new(100, 100, 7);
            c.health = hp;
            c.health_max = 100;
            world.add_creature(c);
        }
        let mut mt = make_monster_type("Rat");
        mt.target_strategy = TargetStrategyWeights {
            nearest: 0,
            health: 100,
            damage: 0,
            random: 0,
        };
        let pick = select_target(&world, 1, Position::new(100, 100, 7), &mt, 0, &[10, 11, 12]);
        assert_eq!(pick, Some(11), "id 11 tem HP 5");
    }

    // ─────────────────────────────────────────────────────────────────────
    // MonsterVoice / spell helpers
    // ─────────────────────────────────────────────────────────────────────

    // ─────────────────────────────────────────────────────────────────────
    // get_push_item_offsets — paridade com C++ Monster::getPushItemLocationOptions
    // ─────────────────────────────────────────────────────────────────────

    #[test]
    fn test_push_item_offsets_match_cpp() {
        // C++ monster.cpp:2795-2816
        assert_eq!(get_push_item_offsets(Direction::West), vec![(0, -1), (0, 1)]);
        assert_eq!(get_push_item_offsets(Direction::East), vec![(0, -1), (0, 1)]);
        assert_eq!(
            get_push_item_offsets(Direction::North),
            vec![(-1, 0), (1, 0)]
        );
        assert_eq!(
            get_push_item_offsets(Direction::South),
            vec![(-1, 0), (1, 0)]
        );
        assert_eq!(
            get_push_item_offsets(Direction::NorthWest),
            vec![(0, -1), (-1, 0)]
        );
        assert_eq!(
            get_push_item_offsets(Direction::NorthEast),
            vec![(0, -1), (1, 0)]
        );
        assert_eq!(
            get_push_item_offsets(Direction::SouthWest),
            vec![(0, 1), (-1, 0)]
        );
        assert_eq!(
            get_push_item_offsets(Direction::SouthEast),
            vec![(0, 1), (1, 0)]
        );
    }

    #[test]
    fn test_voice_struct_construction() {
        let v = MonsterVoice {
            text: "GROAR!".into(),
            yell: true,
        };
        assert_eq!(v.text, "GROAR!");
        assert!(v.yell);
    }
}
