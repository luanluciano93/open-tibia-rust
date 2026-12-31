//! What scripts command a creature to do: look, choose a target, follow, find a
//! path, step, talk and leave. C++ `Creature` with the parts of `Game` it uses.

use crate::creatures::monster::monster::get_monster_type;
use crate::creatures::player::combat_state::FLAG_CAN_SENSE_INVISIBILITY;
use crate::game::chat_constants::TALKTYPE_YELL;
use crate::game::npc_events::TALKTYPE_MONSTER_YELL;
use crate::game::combat_validation;
use crate::game::condition_system::ConditionType;
use crate::game::game::{GameWorld, RespawnEntry, WorldToPlayerMessage};
use crate::game::hit;
use crate::game::house_system::HouseAccessLevel;
use crate::game::player_moves;
use crate::items::item_type::get_item_type;
use crate::network::output::OutputMessage;
use crate::server::protocol::protocolgame::send;
use crate::utils::definitions::{CreatureId, Direction, Position};
use crate::world::pathfinding::{find_path_matching, Arrival};
use crate::world::tile::{ReturnValue, Tile};

const VIEW: i32 = 11;
/// Cost of walking over a creature that has to be pushed, and over a field.
const CREATURE_COST: i32 = 40;
const FIELD_COST: i32 = 180;
const MESSAGE_FAILURE: u8 = 20;

// ── Sight ────────────────────────────────────────────────────────────────────

/// C++ `Creature::canSee(myPos, pos)`.
pub fn position_in_view(from: Position, to: Position) -> bool {
    let depth = i32::from(from.z) - i32::from(to.z);
    let same_side = if from.z <= 7 { to.z <= 7 } else { depth.abs() <= 2 };
    let near = |a: u16, b: u16| (i32::from(b) - i32::from(a) - depth).abs() <= VIEW;
    same_side && near(from.x, to.x) && near(from.y, to.y)
}

fn position_of(world: &GameWorld, id: CreatureId) -> Option<Position> {
    world.creatures.get(&id).map(|creature| creature.position)
}

pub fn can_see(world: &GameWorld, id: CreatureId, position: Position) -> bool {
    position_of(world, id).is_some_and(|from| position_in_view(from, position))
}

/// C++ `canSeeCreature`: only what hides the target, not where it is.
pub fn can_see_creature(world: &GameWorld, viewer: CreatureId, target: CreatureId) -> bool {
    let Some(creature) = world.creatures.get(&target) else {
        return false;
    };
    if let Some(player) = world.players.get(&viewer) {
        let ghost = world.players.get(&target).is_some_and(|other| other.ghost_mode);
        let senses = player.is_access() || player.has_flag(FLAG_CAN_SENSE_INVISIBILITY);
        return viewer == target
            || (!ghost || player.is_access())
                && (world.players.contains_key(&target) || senses || !creature.is_invisible());
    }
    world.npcs.contains_key(&viewer)
        || !creature.is_invisible()
        || hit::is_immune_to_condition(world, viewer, ConditionType::Invisible)
}

/// Whether a creature may turn to a target: same floor and in view.
fn reaches(world: &GameWorld, id: CreatureId, target: CreatureId) -> bool {
    match (position_of(world, id), position_of(world, target)) {
        (Some(from), Some(to)) => from.z == to.z && position_in_view(from, to),
        _ => false,
    }
}

// ── Target, follow and master ────────────────────────────────────────────────

/// C++ `setAttackedCreature`: the summons turn on the same target.
pub fn set_target(world: &mut GameWorld, id: CreatureId, target: Option<CreatureId>) -> bool {
    let changed = change_target(world, id, target);
    if !world.players.contains_key(&id) {
        return changed;
    }
    if !changed {
        world.send_to_player(id, WorldToPlayerMessage::CancelTarget);
        return false;
    }
    let chase = world.players.get(&id).is_some_and(|player| player.chase_mode);
    let following = world.creatures.get(&id).and_then(|creature| creature.follow_target);
    if chase && target.is_some() {
        set_follow(world, id, target);
    } else if following.is_some() {
        set_follow(world, id, None);
    }
    true
}

fn change_target(world: &mut GameWorld, id: CreatureId, target: Option<CreatureId>) -> bool {
    if let Some(target) = target {
        if rests_in_protection_zone(world, id) {
            return false;
        }
        if !reaches(world, id, target) {
            put_target(world, id, None);
            return false;
        }
    }
    put_target(world, id, target);
    if let Some(target) = target {
        combat_validation::on_attack(world, id, target);
        combat_validation::on_attacked(world, target);
    }
    let summons = world.creatures.get(&id).map(|creature| creature.summons.clone());
    for summon in summons.unwrap_or_default() {
        change_target(world, summon, target);
    }
    true
}

fn put_target(world: &mut GameWorld, id: CreatureId, target: Option<CreatureId>) {
    let Some(creature) = world.creatures.get_mut(&id) else {
        return;
    };
    creature.attack_target = target;
    match target {
        Some(target) => {
            world.mark_combat_active(id);
            world.mark_combat_active(target);
        }
        None => world.clear_combat_active(id),
    }
}

/// Familiars do not fight from a protection zone.
fn rests_in_protection_zone(world: &GameWorld, id: CreatureId) -> bool {
    let familiar = world
        .monsters
        .get(&id)
        .and_then(|monster| get_monster_type(&monster.type_name))
        .is_some_and(|kind| kind.is_familiar);
    familiar
        && position_of(world, id).is_some_and(|position| {
            world.map.read().get_tile(&position).is_some_and(|tile| tile.flags.protection_zone)
        })
}

/// C++ `setFollowCreature`.
pub fn set_follow(world: &mut GameWorld, id: CreatureId, target: Option<CreatureId>) -> bool {
    let current = world.creatures.get(&id).and_then(|creature| creature.follow_target);
    if target.is_some() && current == target {
        return true;
    }
    let reachable = target.is_none_or(|target| {
        let feared = world
            .creatures
            .get(&id)
            .is_some_and(|creature| creature.has_active_condition(ConditionType::Feared));
        !feared && reaches(world, id, target)
    });
    if let Some(creature) = world.creatures.get_mut(&id) {
        creature.follow_target = target.filter(|_| reachable);
    }
    if !reachable && world.players.contains_key(&id) {
        put_target(world, id, None);
        let text = "There is no way.".to_string();
        world.send_to_player(
            id,
            WorldToPlayerMessage::TextMessage { text, message_type: MESSAGE_FAILURE },
        );
        world.send_to_player(id, WorldToPlayerMessage::CancelTarget);
    }
    reachable
}

/// C++ `setMaster(newMaster, true)`.
pub fn set_master(world: &mut GameWorld, id: CreatureId, master: Option<CreatureId>) -> bool {
    let Some(creature) = world.creatures.get_mut(&id) else {
        return false;
    };
    creature.summoned = true;
    let old = creature.master;
    if master.is_none() && old.is_none() {
        return false;
    }
    creature.follow_target = None;
    creature.drop_loot = false;
    creature.skill_loss = false;
    creature.master = master;
    if let Some(old) = old.and_then(|old| world.creatures.get_mut(&old)) {
        old.summons.retain(|&summon| summon != id);
    }
    if let Some(master) = master.and_then(|master| world.creatures.get_mut(&master)) {
        master.summons.push(id);
    }
    true
}

// ── Paths and steps ──────────────────────────────────────────────────────────

/// Extra cost for a creature to walk a tile, or `None` when it cannot
/// (C++ `Map::canWalkTo` and `AStarNodes::getTileWalkCost`).
fn walk_cost(world: &GameWorld, id: CreatureId, position: Position) -> Option<i32> {
    let map = world.map.read();
    let tile = map.get_tile(&position)?;
    let kind = world.monsters.get(&id).and_then(|monster| get_monster_type(&monster.type_name));
    let occupied = tile.creatures.iter().any(|&other| {
        other != id && !world.players.get(&other).is_some_and(|player| player.ghost_mode)
    });
    if position_of(world, id) != Some(position) {
        let mut flags = Tile::FLAG_PATHFINDING | Tile::FLAG_IGNOREFIELDDAMAGE;
        if occupied {
            let pushes = kind.is_some_and(|kind| kind.can_push_creatures)
                && tile.creatures.iter().all(|other| {
                    world.monsters.get(other).is_some_and(|monster| monster.is_pushable())
                });
            if !pushes {
                return None;
            }
        }
        flags |= Tile::FLAG_IGNOREBLOCKCREATURE;
        if kind.is_some_and(|kind| kind.can_push_items) {
            flags |= Tile::FLAG_IGNOREBLOCKITEM;
        }
        let is_monster = world.monsters.contains_key(&id);
        // A familiar with nobody to attack goes where its master goes.
        let master = world.creatures.get(&id).and_then(|creature| creature.master);
        let peaceful = kind.is_some_and(|kind| kind.is_familiar)
            && !master.and_then(|id| world.creatures.get(&id)).is_some_and(|master| master.attack_target.is_some());
        tile.query_add_creature(flags, is_monster && !peaceful, world.npcs.contains_key(&id)).ok()?;
        let host = tile.house_id.and_then(|house| world.house_system.get_house(house));
        let uninvited = host.zip(master.and_then(|master| world.players.get(&master))).is_some_and(
            |(house, master)| house.level_of(master) == HouseAccessLevel::NotInvited,
        );
        let walled = tile.items.iter().any(|item| {
            get_item_type(item.type_id).is_some_and(|it| it.flags.block_solid && !it.flags.moveable)
        });
        if uninvited || walled {
            return None;
        }
    }
    drop(map);
    let burns = world.monsters.get(&id).is_some_and(|monster| {
        crate::game::magic_field::element_at(world, position)
            .is_some_and(|element| !monster.can_walk_on_field(element))
    });
    Some(if occupied { CREATURE_COST } else { 0 } + if burns { FIELD_COST } else { 0 })
}

/// Whether a monster takes a step there (C++ `Monster::canWalkTo`).
pub fn can_step_on(world: &GameWorld, id: CreatureId, position: Position, through_fields: bool) -> bool {
    walk_cost(world, id, position).is_some_and(|cost| cost < FIELD_COST || through_fields)
}

/// C++ `Creature::getPathTo`.
pub fn path_to(
    world: &GameWorld,
    id: CreatureId,
    target: Position,
    arrival: &Arrival,
) -> Option<Vec<Direction>> {
    let from = position_of(world, id)?;
    find_path_matching(
        from,
        target,
        arrival,
        |position| walk_cost(world, id, position),
        |position| position.z == target.z && world.map.read().is_sight_clear(position, target),
    )
}

fn house_refuses(world: &GameWorld, id: CreatureId, to: Position) -> bool {
    world.players.get(&id).is_some_and(|player| player_moves::house_refusing(world, player, to).is_some())
}

/// C++ `Game::internalMoveCreature` to a tile, with the flags of the query.
pub fn step_to(world: &mut GameWorld, id: CreatureId, to: Position, flags: u32) -> ReturnValue {
    let Some((from, speed, direction)) = world
        .creatures
        .get(&id)
        .map(|creature| (creature.position, creature.base_speed, creature.direction))
    else {
        return ReturnValue::NotPossible;
    };
    if speed == 0 {
        return ReturnValue::NotMovable;
    }
    if world.is_rooted(id) {
        return ReturnValue::NotPossible;
    }
    let is_player = world.players.contains_key(&id);
    if house_refuses(world, id, to) {
        return ReturnValue::PlayerIsNotInvited;
    }
    if is_player && flags & Tile::FLAG_NOLIMIT == 0 {
        if let Err(reason) = player_moves::check_entry(world, id, from, to) {
            return reason;
        }
    }
    let checked = match world.map.read().get_tile(&to) {
        Some(tile) => tile.query_add_creature(
            if is_player { flags | Tile::FLAG_IGNOREBLOCKCREATURE } else { flags },
            world.monsters.contains_key(&id),
            world.npcs.contains_key(&id),
        ),
        None => Err(ReturnValue::NotPossible),
    };
    if let Err(reason) = checked {
        return reason;
    }
    let feared = world.creatures[&id].has_active_condition(ConditionType::Feared);
    if feared && crate::game::magic_field::element_at(world, to).is_some() {
        return ReturnValue::NotPossible;
    }
    let facing = crate::game::monster_ai::facing_direction(from, to);
    match facing {
        _ if !world.players.contains_key(&id) => {
            world.move_creature_for_spectators(id, to, facing.unwrap_or(direction));
        }
        Some(facing) if from + facing == to => world.take_step(id, from, facing),
        _ => world.teleport_player(id, to),
    }
    ReturnValue::NoError
}

/// C++ `Game::internalTeleport`.
fn place_at(world: &mut GameWorld, id: CreatureId, from: Position, to: Position) -> bool {
    if from == to || world.map.read().get_tile(&to).is_none() || house_refuses(world, id, to) {
        return false;
    }
    world.teleport_player(id, to);
    true
}

/// The same, showing the effects to who went.
pub fn force_teleport(world: &mut GameWorld, id: CreatureId, to: Position) -> bool {
    let from = position_of(world, id);
    let moved = from.is_some_and(|from| place_at(world, id, from, to));
    if let Some(from) = from.filter(|_| moved) {
        world.show_teleport(id, from, to);
    }
    moved
}

/// C++ `Game::internalTeleport`, turning towards the new place unless pushed.
pub fn teleport(world: &mut GameWorld, id: CreatureId, to: Position, pushed: bool) -> bool {
    let Some(from) = position_of(world, id) else {
        return false;
    };
    let moved = if pushed { place_at(world, id, from, to) } else { force_teleport(world, id, to) };
    if !moved {
        return false;
    }
    if !pushed {
        let direction = match (from.x.cmp(&to.x), from.y < to.y) {
            (std::cmp::Ordering::Equal, true) => Direction::South,
            (std::cmp::Ordering::Equal, false) => Direction::North,
            (std::cmp::Ordering::Greater, _) => Direction::West,
            (std::cmp::Ordering::Less, _) => Direction::East,
        };
        world.turn_creature_for_spectators(id, direction);
    }
    true
}

// ── Speech ───────────────────────────────────────────────────────────────────

pub struct Speech<'a> {
    pub kind: u8,
    pub text: &'a str,
    /// Only who can see the speaker reads it.
    pub ghost: bool,
    /// The only one to hear it.
    pub listener: Option<CreatureId>,
    pub position: Option<Position>,
}

/// C++ `Game::internalCreatureSay`.
pub fn say(world: &mut GameWorld, id: CreatureId, speech: &Speech) -> bool {
    let Some(creature) = world.creatures.get(&id).filter(|_| !speech.text.is_empty()) else {
        return false;
    };
    let position = speech.position.unwrap_or(creature.position);
    let message = WorldToPlayerMessage::CreatureSay {
        creature_id: id,
        name: creature.name.clone(),
        level: world.players.get(&id).map_or(0, |player| player.level as u16),
        speak_type: speech.kind,
        position,
        text: speech.text.to_string(),
    };
    let yells = matches!(speech.kind, TALKTYPE_YELL | TALKTYPE_MONSTER_YELL);
    let (range_x, range_y) = if yells { (18, 14) } else { (8, 6) };
    let hearers = match speech.listener {
        Some(listener) => vec![listener],
        None => world.spatial.get_in_range(&position, range_x, range_y),
    };
    for hearer in hearers {
        let hears = speech.listener.is_some()
            || position_of(world, hearer).is_some_and(|at| {
                (i32::from(at.x) - i32::from(position.x)).abs() <= range_x
                    && (i32::from(at.y) - i32::from(position.y)).abs() <= range_y
            });
        if hears
            && world.player_senders.contains_key(&hearer)
            && (!speech.ghost || can_see_creature(world, hearer, id))
        {
            world.send_to_player(hearer, message.clone());
        }
    }
    world.note_speech(id, speech.kind, speech.text, speech.listener);
    true
}

// ── What the players around see ──────────────────────────────────────────────

fn viewers(world: &GameWorld, id: CreatureId) -> Vec<CreatureId> {
    let Some(position) = position_of(world, id) else {
        return Vec::new();
    };
    let mut players = world.spatial.get_in_range(&position, VIEW, VIEW);
    players.retain(|viewer| {
        world.players.contains_key(viewer) && can_see(world, *viewer, position)
    });
    players
}

/// Send the creature again (C++ `Game::reloadCreature`): it leaves the tile and
/// comes back with what changed.
pub fn reload(world: &GameWorld, id: CreatureId) {
    for viewer in viewers(world, id) {
        world.show_again(viewer, id);
    }
}

/// Packets that only OTClient knows.
fn show_to_otclient(world: &GameWorld, id: CreatureId, write: impl Fn(&mut OutputMessage)) {
    send_to_otclient(world, viewers(world, id), write);
}

fn send_to_otclient(world: &GameWorld, viewers: Vec<CreatureId>, write: impl Fn(&mut OutputMessage)) {
    let mut msg = OutputMessage::new();
    write(&mut msg);
    for viewer in viewers {
        if world.players.get(&viewer).is_some_and(|player| player.client.is_otcr()) {
            world.send_raw(viewer, &msg);
        }
    }
}

/// The player began to write, or stopped (C++ `Game::playerSetTyping`).
pub(crate) fn show_typing(world: &GameWorld, id: CreatureId, typing: u8) {
    let Some(position) = position_of(world, id) else { return };
    let around = world.spatial.get_in_range_multifloor_default(&position);
    send_to_otclient(world, around, |msg| send::send_player_typing(msg, id, typing));
}

/// A temporary effect is only shown; the others stay until detached.
pub fn attach_effect(world: &mut GameWorld, id: CreatureId, effect: u16, temporary: bool) {
    let Some(creature) = world.creatures.get_mut(&id) else {
        return;
    };
    if !temporary {
        if creature.attached_effects.contains(&effect) {
            return;
        }
        creature.attached_effects.push(effect);
    }
    show_to_otclient(world, id, |msg| send::send_attached_effect(msg, id, effect));
}

pub fn detach_effect(world: &mut GameWorld, id: CreatureId, effect: u16) {
    let Some(creature) = world.creatures.get_mut(&id) else {
        return;
    };
    let Some(index) = creature.attached_effects.iter().position(|&active| active == effect) else {
        return;
    };
    creature.attached_effects.remove(index);
    show_to_otclient(world, id, |msg| send::send_detach_effect(msg, id, effect));
}

pub fn set_shader(world: &mut GameWorld, id: CreatureId, shader: &str) {
    if let Some(creature) = world.creatures.get_mut(&id) {
        creature.shader = shader.to_string();
        show_to_otclient(world, id, |msg| send::send_shader(msg, id, shader));
    }
}

// ── Leaving the world ────────────────────────────────────────────────────────

/// Take a creature out of the world (C++ `Game::removeCreature`). Its summons
/// go with it and its spawn, if any, brings another one.
pub fn despawn(world: &mut GameWorld, id: CreatureId) -> bool {
    if world.players.contains_key(&id) {
        world.remove_player(id);
        return true;
    }
    let Some((position, summons)) =
        world.creatures.get(&id).map(|creature| (creature.position, creature.summons.clone()))
    else {
        return false;
    };
    world.show_removal(&world.departure(id));
    release_attackers(world, id);
    erase(world, id, position);
    for summon in summons {
        despawn(world, summon);
    }
    true
}

/// Nobody keeps a target that is gone (C++ `Creature::onCreatureDisappear`).
/// Only the fighters are searched, not the whole map.
pub fn release_attackers(world: &mut GameWorld, id: CreatureId) {
    let fighters: Vec<CreatureId> =
        world.combat_active.iter().copied().filter(|&other| other != id).collect();
    for fighter in fighters {
        let Some(creature) = world.creatures.get_mut(&fighter) else {
            continue;
        };
        let had_it = [creature.attack_target, creature.follow_target].contains(&Some(id));
        creature.on_target_disappeared(id);
        // "Target lost." is only for a target that is still in the world.
        if had_it && world.player_senders.contains_key(&fighter) {
            world.send_to_player(fighter, WorldToPlayerMessage::CancelTarget);
        }
    }
}

/// Forget a monster or NPC, and have its spawn bring another one. Summons and
/// what scripts and raids create do not come back.
pub fn erase(world: &mut GameWorld, id: CreatureId, position: Position) {
    let master = world.creatures.get(&id).and_then(|creature| creature.master);
    let spawn = world
        .monsters
        .get(&id)
        .filter(|monster| monster.from_spawn && master.is_none())
        .map(|monster| {
            (monster.type_name.clone(), monster.spawn_position, monster.respawn_time.max(1))
        });

    // The zone scripts still see the creature in its place.
    world.dispatch_zone_leave_only(id, &position);
    if let Some(master) = master.and_then(|master| world.creatures.get_mut(&master)) {
        master.summons.retain(|&summon| summon != id);
    }
    world.position_remove_pub(id, &position);
    world.spatial.remove(id);
    world.creatures.remove(&id);
    world.monsters.remove(&id);
    world.npcs.remove(&id);
    world.combat_active.remove(&id);
    world.witnesses.remove(&id);

    if let Some((name, position, respawn_time)) = spawn {
        schedule_respawn(world, name, position, respawn_time);
    }
}

impl GameWorld {
    /// The monsters that are to come back to `places` come as `variant|name`,
    /// or not at all when there is no such type.
    pub(crate) fn vary_respawns(&mut self, places: &std::collections::HashSet<Position>, variant: &str) {
        self.respawn_queue.retain_mut(|entry| {
            if !places.contains(&entry.position) {
                return true;
            }
            let base = entry.name.rsplit('|').next().unwrap_or(&entry.name);
            let name = format!("{variant}|{base}");
            if get_monster_type(&name).is_none() {
                return false;
            }
            if let Some(look) = self.monster_spawn_data.get(&name.to_lowercase()) {
                entry.outfit_data = *look;
            }
            entry.name = name;
            true
        });
    }
}

/// Bring a monster to a place after the interval, in seconds before the rates.
pub fn schedule_respawn(world: &mut GameWorld, name: String, position: Position, interval: u32) {
    let name = world.spawn_kinds.choose(position, &name);
    let outfit_data = world
        .monster_spawn_data
        .get(&name.to_lowercase())
        .copied()
        .unwrap_or((0, 0, 0, 0, 0, 0, 0, 100, 200));
    let seconds = crate::game::rates::spawn_seconds(&name, world.respawn_seconds_at(&position, interval));
    let respawn_tick = world.tick_count + u64::from(seconds) * 20;
    world.respawn_queue.push(RespawnEntry {
        name,
        position,
        respawn_tick,
        respawn_time: interval,
        outfit_data,
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::creature::Creature;
    use crate::creatures::player::Player;
    use crate::enums::creature::CreatureType;
    use crate::game::game::WorldToPlayerMessage;
    use crate::server::protocol::game::ClientKind;

    #[test]
    fn only_otclient_hears_of_somebody_typing() {
        const OTCLIENT: u8 = 11;
        let kinds = [(OTCLIENT, false, 7), (5, false, 7), (OTCLIENT, true, 7), (OTCLIENT, false, 6), (OTCLIENT, false, 11)];
        let mut world = GameWorld::default();
        let mut screens = Vec::new();
        for ((system, is_otcv8, z), id) in kinds.into_iter().zip(1..) {
            let mut creature = Creature::new(id, format!("P{id}"), CreatureType::Player);
            creature.position = Position::new(100, 100, z);
            world.add_creature(creature);
            let mut player = Player::new(id, id);
            player.client = ClientKind { system, is_otcv8 };
            world.players.insert(id, player);
            let (sender, screen) = tokio::sync::mpsc::unbounded_channel();
            world.player_senders.insert(id, sender);
            screens.push(screen);
        }
        world.handle_message(crate::game::game::PlayerToWorldMessage::PlayerTyping { player_id: 1, typing: 1 });
        let heard = screens.iter_mut().map(|screen| match screen.try_recv() {
            Ok(WorldToPlayerMessage::RawMessage { data }) => Some(data.to_vec()),
            _ => None,
        });
        let notice = Some(vec![0x38, 1, 0, 0, 0, 1]);
        // Who types too, and who is on a floor that may see it.
        assert_eq!(heard.collect::<Vec<_>>(), [notice.clone(), None, None, notice, None]);
    }
}
