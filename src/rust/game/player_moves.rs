//! What a step changes for a player: the zone, the mount, the target.
//!
//! C++ `Player::onCreatureMove`, `onChangeZone`, `onAttackedCreatureChangeZone`
//! and `canWalkthrough`.

use mlua::prelude::*;
use rand::seq::SliceRandom;

use crate::config::{get_boolean, get_integer, get_unsigned};
use crate::creatures::player::Player;
use crate::creatures::player::combat_state::{now_ms, FLAG_IGNORE_PROTECTION_ZONE};
use crate::game::condition_system::{self, Condition, ConditionType};
use crate::game::game::{GameWorld, WorldToPlayerMessage};
use crate::game::house_system::HouseAccessLevel;
use crate::game::monster_creation::NEXT_TO;
use crate::game::outfit;
use crate::lua::creature_events::creature_value;
use crate::lua::{event_dispatch, events_xml};
use crate::server::protocol::protocolgame::view_context::WorldType;
use crate::utils::definitions::{CreatureId, Direction, Position};
use crate::world::tile::{ReturnValue, Tile, ZoneType};

const MESSAGE_FAILURE: u8 = 21;
/// Time between two pushes against a player to walk over them.
const WALKTHROUGH_MS: i64 = 2000;

/// Where a player was in the last tick.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Standing {
    position: Position,
    zone: ZoneType,
}

fn zone_at(world: &GameWorld, position: Position) -> ZoneType {
    world.map.read().get_tile(&position).map_or(ZoneType::Normal, Tile::get_zone_type)
}

/// Look at who moved since the last tick.
pub fn process(world: &mut GameWorld) {
    crate::game::offline_players::forget(world);
    let moved: Vec<(CreatureId, Option<Standing>, Position)> = world
        .players
        .iter()
        .filter_map(|(id, player)| {
            let position = world.creatures.get(id)?.position;
            let before = player.combat.standing;
            before.is_none_or(|before| before.position != position).then_some((*id, before, position))
        })
        .collect();
    for (id, before, position) in moved {
        moved_to(world, id, before, position);
    }
    drop_protected_targets(world);
}

/// C++ calls `onChangeZone` for who has just been placed.
pub(crate) fn enter_first_zone(world: &mut GameWorld, id: CreatureId) {
    if let Some(position) = world.creatures.get(&id).map(|creature| creature.position) {
        moved_to(world, id, None, position);
    }
}

fn moved_to(world: &mut GameWorld, id: CreatureId, before: Option<Standing>, position: Position) {
    let zone = zone_at(world, position);
    let Some(player) = world.players.get_mut(&id) else { return };
    player.combat.standing = Some(Standing { position, zone });
    if let Some(before) = before {
        player.is_training = false;
        player.in_market = false;
        let from = before.position;
        if from.z != position.z || from.x.abs_diff(position.x) > 1 || from.y.abs_diff(position.y) > 1 {
            pacify(world, id);
        }
        crate::game::beds::abort_training(world, id);
        crate::game::ground_containers::close_far_windows(world, id, position);
    }
    if let Some(party) = world.players.get(&id).and_then(|player| player.party_id) {
        world.update_party_shared_experience_state(party);
    }
    if before.is_none_or(|before| before.zone != zone) {
        change_zone(world, id, zone);
    }
}

/// No attack right after a stair or a teleport.
fn pacify(world: &mut GameWorld, id: CreatureId) {
    let ticks = condition_system::ms_to_ticks(get_integer("stairJumpExhaustion") as i32);
    if ticks > 0 {
        condition_system::add(world, id, Condition::new(ConditionType::Pacified, ticks));
    }
}

fn change_zone(world: &mut GameWorld, id: CreatureId, zone: ZoneType) {
    let Some(player) = world.players.get(&id) else { return };
    if zone == ZoneType::Protection {
        if !player.has_flag(FLAG_IGNORE_PROTECTION_ZONE) {
            lose_target(world, id);
        }
        outfit::enter_protection_zone(world, id);
    } else {
        pacify(world, id);
        outfit::mount_again(world, id);
    }
    crate::game::imbuing::update_tracker(world, id);
    world.send_gift_of_life_cooldown(id);
    show_walkthrough(world, id);
    condition_system::send_icons(world, id);
    let Some(lua) = world.lua.as_ref() else { return };
    let args = [creature_value(lua, Some(id)), LuaValue::Integer(zone as i64)];
    if let Some(event) = events_xml::event(lua, "Player:onChangeZone") {
        if let Err(e) = event.call::<LuaValue>(LuaMultiValue::from_iter(args.clone())) {
            tracing::error!("Player:onChangeZone: {e:?}");
        }
    }
    event_dispatch::dispatch_event_callback(lua, "playerOnChangeZone", &args);
}

/// The client looks another way (C++ `Game::playerTurn`).
pub(crate) fn turn(world: &mut GameWorld, id: CreatureId, direction: Direction) {
    if let Some(lua) = world.lua.as_ref() {
        let args = [creature_value(lua, Some(id)), LuaValue::Integer(direction as i64)];
        if let Some(event) = events_xml::event(lua, "Player:onTurn") {
            match event.call::<bool>(LuaMultiValue::from_iter(args.clone())) {
                Ok(true) => {}
                Ok(false) => return,
                Err(e) => return tracing::error!("Player:onTurn: {e:?}"),
            }
        }
        if !event_dispatch::event_callback_allows(lua, "playerOnTurn", &args) {
            return;
        }
    }
    world.turn_creature_for_spectators(id, direction);
}

fn lose_target(world: &mut GameWorld, id: CreatureId) {
    let target = world.creatures.get_mut(&id).and_then(|creature| creature.attack_target.take());
    if target.is_none() {
        return;
    }
    world.clear_combat_active(id);
    world.send_to_player(id, WorldToPlayerMessage::CancelTarget);
    world.send_text_message(id, MESSAGE_FAILURE, "Target lost.");
}

/// The target went to a zone where the player may not attack it.
fn drop_protected_targets(world: &mut GameWorld) {
    let safe: Vec<CreatureId> = world
        .combat_active
        .iter()
        .copied()
        .filter(|id| {
            let Some(player) = world.players.get(id) else { return false };
            let target = world.creatures.get(id).and_then(|creature| creature.attack_target);
            let Some(target) = target.filter(|_| !player.has_flag(FLAG_IGNORE_PROTECTION_ZONE)) else {
                return false;
            };
            let Some(there) = world.creatures.get(&target).map(|creature| creature.position) else {
                return false;
            };
            match zone_at(world, there) {
                ZoneType::Protection => true,
                ZoneType::NoPvp => world.players.contains_key(&target),
                ZoneType::Normal => {
                    WorldType::from_config() == WorldType::NoPvp && world.players.contains_key(&target)
                }
                _ => false,
            }
        })
        .collect();
    for id in safe {
        lose_target(world, id);
    }
}

// ── Walking over others ──────────────────────────────────────────────────────

/// Whether the client may plan a way over the creature
/// (C++ `Player::canWalkthroughEx`).
pub fn may_walk_over(world: &GameWorld, viewer: CreatureId, other: CreatureId) -> bool {
    if world.players.get(&viewer).is_some_and(|player| player.is_access()) {
        return true;
    }
    if let Some(monster) = world.monsters.get(&other) {
        return crate::creatures::monster::monster::get_monster_type(&monster.type_name)
            .is_some_and(|kind| kind.is_familiar);
    }
    let Some(position) = world.creatures.get(&other).map(|creature| creature.position) else {
        return false;
    };
    let map = world.map.read();
    let Some(tile) = map.get_tile(&position) else { return false };
    match world.players.get(&other) {
        Some(player) => {
            tile.flags.no_pvp_zone
                || tile.flags.protection_zone
                || u64::from(player.level) <= get_unsigned("protectionLevel")
                || WorldType::from_config() == WorldType::NoPvp
        }
        None => tile.house_id.is_some(),
    }
}

/// Where a player enters the world: the place itself, one next to it when it is
/// taken, or the temple whatever is there. C++ `Map::placeCreature`.
pub fn login_place(world: &GameWorld, player: &Player, center: Position) -> Position {
    let hidden = |id: &CreatureId| world.players.get(id).is_some_and(|other| other.ghost_mode);
    let map = world.map.read();
    let is_free = |position: Position| {
        map.get_tile(&position).is_some_and(|tile| {
            let empty = player.is_access() || tile.creatures.iter().all(hidden);
            empty && tile.ground.is_some() && !tile.flags.immovable_block_solid && !tile.flags.no_logout
        })
    };
    if is_free(center) {
        return center;
    }
    let safe = |position: Position| map.get_tile(&position).is_some_and(|tile| tile.flags.protection_zone);
    let mut around = NEXT_TO.to_vec();
    around.shuffle(&mut rand::thread_rng());
    let near = around.into_iter().filter_map(|(x, y)| {
        let x = u16::try_from(i32::from(center.x) + x).ok()?;
        Some(Position::new(x, u16::try_from(i32::from(center.y) + y).ok()?, center.z))
    });
    let teleports = |position: Position| map.get_tile(&position).is_some_and(Tile::has_teleport);
    let mut near = near.filter(|&place| is_free(place) && !teleports(place) && (safe(place) || !safe(center)));
    near.next().unwrap_or_else(|| world.temple_position(player.town_id))
}

/// The entry of the house at the position, when the player may not be in it.
pub fn house_refusing(world: &GameWorld, player: &Player, position: Position) -> Option<Position> {
    let house = world.map.read().get_tile(&position)?.house_id?;
    let house = world.house_system.get_house(house)?;
    (house.level_of(player) == HouseAccessLevel::NotInvited).then_some(house.entry_pos)
}

/// How many characters of the account may be outside the protection zones,
/// when the others already are that many.
pub fn full_outside(world: &GameWorld, id: CreatureId) -> Option<i64> {
    outside_limit(world, world.players.get(&id)?)
}

fn outside_limit(world: &GameWorld, player: &Player) -> Option<i64> {
    if get_integer("maxPlayersOnlinePerAccount") <= 1 || player.is_access() {
        return None;
    }
    let limit = get_integer("maxPlayersOutsidePZPerAccount");
    let map = world.map.read();
    let others = world
        .players
        .iter()
        .filter(|(_, other)| other.id != player.id && other.account_id == player.account_id)
        .filter_map(|(other, _)| map.get_tile(&world.creatures.get(other)?.position))
        .filter(|tile| !tile.flags.protection_zone)
        .count() as i64;
    (others >= limit).then_some(limit)
}

fn outside_text(limit: i64) -> String {
    let (count, plural) = if limit == 1 { ("one".to_string(), "") } else { (limit.to_string(), "s") };
    format!("You can only have {count} character{plural} from your account outside of a protection zone.")
}

/// Why a player, about to be at the position, may not enter the game now
/// (C++ `ProtocolGame::login`).
pub fn login_refusal(world: &GameWorld, player: &Player, position: Position) -> Option<String> {
    if player.is_access() {
        return None;
    }
    if get_boolean("onlyPremiumAccount") && !player.is_premium() {
        const NOT_PREMIUM: &str = "Your premium time for this account is out.\n\n\
            To play please buy additional premium time from our website";
        return Some(NOT_PREMIUM.to_string());
    }
    let most = get_integer("maxPlayersOnlinePerAccount");
    let others = world
        .players
        .values()
        .filter(|other| other.id != player.id && other.account_id == player.account_id)
        .count() as i64;
    if others >= most {
        let plural = if most > 1 { "s" } else { "" };
        return Some(format!(
            "You may only login with {most} character{plural}\nof your account at the same time."
        ));
    }
    let safe = world.map.read().get_tile(&position).is_some_and(|tile| tile.flags.protection_zone);
    outside_limit(world, player).filter(|_| !safe).map(outside_text)
}

fn check_zones(world: &GameWorld, id: CreatureId, from: Position, to: Position) -> Result<(), ReturnValue> {
    let (from, to) = {
        let map = world.map.read();
        let (Some(from), Some(to)) = (map.get_tile(&from), map.get_tile(&to)) else { return Ok(()) };
        (from.flags.clone(), to.flags.clone())
    };
    if from.protection_zone && !to.protection_zone {
        if let Some(limit) = full_outside(world, id) {
            world.send_text_message(id, MESSAGE_FAILURE, &outside_text(limit));
            return Err(ReturnValue::NotPossible);
        }
    }
    if !world.players.get(&id).is_some_and(|player| player.pz_locked) {
        return Ok(());
    }
    match (from.pvp_zone, to.pvp_zone) {
        (false, true) => return Err(ReturnValue::PzLockedEnterPvpZone),
        (true, false) => return Err(ReturnValue::PzLockedLeavePvpZone),
        _ => {}
    }
    let enters = (!from.no_pvp_zone && to.no_pvp_zone) || (!from.protection_zone && to.protection_zone);
    if enters { Err(ReturnValue::PlayerIsPzLocked) } else { Ok(()) }
}

/// Whether a player may go to a tile, besides what is on it (C++
/// `HouseTile::queryAdd` and the part of `Tile::queryAdd` for players).
pub fn check_entry(
    world: &mut GameWorld,
    id: CreatureId,
    from: Position,
    to: Position,
) -> Result<(), ReturnValue> {
    if world.players.get(&id).is_some_and(|player| house_refusing(world, player, to).is_some()) {
        return Err(ReturnValue::PlayerIsNotInvited);
    }
    world.check_creatures_ahead(id, to)?;
    check_zones(world, id, from, to)
}

/// Whether the player steps over who stands there. The first push against a
/// player only asks (C++ `Player::canWalkthrough`).
pub fn walks_over(world: &mut GameWorld, id: CreatureId, other: CreatureId) -> bool {
    let is_ghost = world.players.get(&other).is_some_and(|player| player.ghost_mode);
    if is_ghost || world.players.get(&id).is_some_and(|player| player.is_access()) {
        return true;
    }
    if !may_walk_over(world, id, other) || !world.players.contains_key(&other) {
        return !world.players.contains_key(&other) && may_walk_over(world, id, other);
    }
    let there = world.creatures.get(&other).map(|creature| creature.position);
    let Some(player) = world.players.get_mut(&id) else { return false };
    let push = &mut player.combat.walkthrough;
    if now_ms() - push.asked_ms > WALKTHROUGH_MS {
        push.asked_ms = now_ms();
        return false;
    }
    std::mem::replace(&mut push.position, there) == there
}

/// The last push against a player.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Push {
    asked_ms: i64,
    position: Option<Position>,
}

/// Tell who sees the player whether they can walk over them.
fn show_walkthrough(world: &GameWorld, id: CreatureId) {
    let Some(center) = world.creatures.get(&id).map(|creature| creature.position) else { return };
    for viewer in world.spatial.get_in_range(&center, 11, 11) {
        let sees = world.creatures.get(&viewer).is_some_and(|creature| creature.position.z == center.z);
        if sees && world.player_senders.contains_key(&viewer) {
            let walkthrough = may_walk_over(world, viewer, id);
            world.send_to_player(viewer, WorldToPlayerMessage::CreatureWalkthrough { creature_id: id, walkthrough });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::creature::Creature;
    use crate::creatures::player::player::Player;
    use crate::enums::creature::CreatureType;

    const ANA: CreatureId = 0x1000_0001;
    const BIA: CreatureId = 0x1000_0002;

    /// Ana outside, Bia one step to the east, in a protection zone.
    fn world() -> GameWorld {
        let mut world = GameWorld::default();
        for x in 95..=110 {
            let mut tile = Tile::new(Position::new(x, 100, 7));
            tile.flags.protection_zone = x > 100;
            world.map.write().set_tile(tile);
        }
        for (id, x) in [(ANA, 100), (BIA, 101)] {
            let mut creature = Creature::new(id, "Ana".into(), CreatureType::Player);
            creature.position = Position::new(x, 100, 7);
            let mut player = Player::new(id, 1);
            player.level = 5000;
            world.creatures.insert(id, creature);
            world.players.insert(id, player);
        }
        process(&mut world);
        world
    }

    fn step(world: &mut GameWorld, id: CreatureId, x: u16) {
        world.creatures.get_mut(&id).expect("creature").position.x = x;
        process(world);
    }

    #[test]
    fn a_target_is_lost_in_the_protection_zone() {
        let mut world = world();
        for (who, x) in [(ANA, 101), (BIA, 102)] {
            step(&mut world, ANA, 99);
            step(&mut world, BIA, 98);
            world.creatures.get_mut(&ANA).expect("Ana").attack_target = Some(BIA);
            world.combat_active.insert(ANA);
            process(&mut world);
            assert_eq!(world.creatures[&ANA].attack_target, Some(BIA));
            step(&mut world, who, x);
            assert_eq!(world.creatures[&ANA].attack_target, None);
        }
    }

    #[test]
    fn a_teleport_holds_the_attacks_for_a_moment() {
        let mut world = world();
        condition_system::remove_where(&mut world, ANA, |_| true);
        step(&mut world, ANA, 99);
        assert!(!world.creatures[&ANA].has_active_condition(ConditionType::Pacified));
        step(&mut world, ANA, 95);
        assert!(world.creatures[&ANA].has_active_condition(ConditionType::Pacified));
    }

    #[test]
    fn a_player_in_a_protection_zone_is_walked_over_after_a_push() {
        let mut world = world();
        assert!(!may_walk_over(&world, BIA, ANA), "Ana is outside");
        assert!(may_walk_over(&world, ANA, BIA));
        assert!(!walks_over(&mut world, ANA, BIA), "it asks first");
        assert!(!walks_over(&mut world, ANA, BIA), "and again in this place");
        assert!(walks_over(&mut world, ANA, BIA));
    }
}
