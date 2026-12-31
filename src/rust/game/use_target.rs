//! Items used on something: runes, potions, tools ("use with").
//!
//! Maps to C++ `Game::playerUseItemEx`, `Game::playerUseWithCreature`
//! (`game/game.cpp`) and `Actions::useItemEx` (`lua/creature/actions.cpp`).

use crate::game::combat_validation::CombatError;
use crate::game::condition_system::{ms_to_ticks, ConditionType};
use crate::game::game::{GameWorld, PlayerToWorldMessage, WorldToPlayerMessage};
use crate::game::house_system::HouseAccessLevel;
use crate::game::item_system::{self, LocatedItem};
use crate::game::{push, spell_cast, spell_registry, weapon_attack};
use crate::items::item_type::{get_item_type, is_dummy, is_ladder};
use crate::lua::event_dispatch::{self, UseTarget};
use crate::lua::event_index;
use crate::utils::definitions::{CreatureId, Position};

const MESSAGE_FAILURE: u8 = 21;
const MESSAGE_HOTKEY: u8 = 39;
pub const CANNOT_USE: &str = "You cannot use this object.";
const TOO_FAR: &str = "Too far away.";
/// Position of the items of the player.
const HELD: u16 = 0xFFFF;
const SLOT_NECKLACE: usize = 2;
const SLOT_RING: usize = 9;

/// What a client asked to use, and on what.
#[derive(Debug, Clone, Copy)]
pub struct Use {
    pub from: Position,
    pub item_id: u16,
    pub to: Position,
    pub creature: Option<CreatureId>,
}

impl Use {
    /// The client sends no place for the items of the hotkeys.
    fn is_hotkey(&self) -> bool {
        self.from == Position::new(HELD, 0, 0)
    }

    fn message(self, player_id: CreatureId) -> PlayerToWorldMessage {
        let Self { from, item_id, to, creature } = self;
        match creature {
            Some(target_id) => PlayerToWorldMessage::UseWithCreature {
                player_id,
                from_pos: from,
                sprite_id: item_id,
                target_id,
            },
            None => PlayerToWorldMessage::UseItemEx {
                player_id,
                from_pos: from,
                from_sprite: item_id,
                to_pos: to,
                to_sprite: 0,
            },
        }
    }
}

/// A use that waits: for the previous one to cool down, or for the walk to
/// the item.
#[derive(Debug)]
pub struct DelayedUse {
    tick: u64,
    after_walk: bool,
    message: PlayerToWorldMessage,
}

fn delay(world: &mut GameWorld, id: CreatureId, message: PlayerToWorldMessage, ticks: u64, after_walk: bool) {
    let tick = world.tick_count + ticks.max(1);
    let message = world.as_asked(id, message);
    world.delayed_uses.insert(id, DelayedUse { tick, after_walk, message });
}

/// Run the uses whose time has come. Called every tick.
pub fn run_delayed(world: &mut GameWorld) {
    let now = world.tick_count;
    let ready: Vec<CreatureId> = world
        .delayed_uses
        .iter()
        .filter(|(id, waiting)| {
            let walking = world.players.get(id).is_some_and(|player| !player.walk_queue.is_empty());
            waiting.tick <= now && !(waiting.after_walk && walking)
        })
        .map(|(id, _)| *id)
        .collect();
    for id in ready {
        if let Some(waiting) = world.delayed_uses.remove(&id) {
            world.handle_message(waiting.message);
        }
    }
}

/// Use an item on a creature.
pub fn use_on_creature(
    world: &mut GameWorld,
    id: CreatureId,
    from: Position,
    item_id: u16,
    target: CreatureId,
) {
    const RANGE_X: u16 = 7;
    const RANGE_Y: u16 = 5;
    let (Some(player), Some(creature)) = (world.creatures.get(&id), world.creatures.get(&target))
    else {
        return;
    };
    let (at, to) = (player.position, creature.position);
    if at.z != to.z || at.x.abs_diff(to.x) > RANGE_X || at.y.abs_diff(to.y) > RANGE_Y {
        return;
    }
    let own_familiar = creature.master == Some(id)
        && world.monsters.get(&target).is_some_and(|monster| {
            crate::creatures::monster::monster::get_monster_type(&monster.type_name)
                .is_some_and(|kind| kind.is_familiar)
        });
    let using = Use { from, item_id, to, creature: Some(target) };
    if !crate::config::get_boolean("hotkeyAimbotEnabled")
        && (world.players.contains_key(&target) || using.is_hotkey())
    {
        fail(world, id, "You are not allowed to shoot directly on players.");
        return;
    }
    if own_familiar && is_rune_or_potion(item_id) {
        start_delay(world, id, item_id);
        fail(world, id, CANNOT_USE);
        return;
    }
    use_item(world, id, using);
}

/// Use an item on a tile, or on an item.
pub fn use_on_position(
    world: &mut GameWorld,
    id: CreatureId,
    from: Position,
    item_id: u16,
    to: Position,
) {
    let using = Use { from, item_id, to, creature: None };
    if using.is_hotkey() && !crate::config::get_boolean("hotkeyAimbotEnabled") {
        return;
    }
    use_item(world, id, using);
}

fn fail(world: &GameWorld, id: CreatureId, text: &str) {
    world.send_text_message(id, MESSAGE_FAILURE, text);
}

fn is_rune_or_potion(item_id: u16) -> bool {
    get_item_type(item_id).is_some_and(|it| it.is_rune() || it.is_potion())
}

/// Whether the house does not let the player use an item lying in it
/// (C++ `playerCanUseItemOnHouseTile`). The doors have lists of their own.
pub fn house_refuses(world: &GameWorld, id: CreatureId, position: Position, item_id: u16) -> bool {
    if position.x == HELD || !crate::config::get_boolean("onlyInvitedCanMoveHouseItems") {
        return false;
    }
    let Some(house) = world.map.read().get_tile(&position).and_then(|tile| tile.house_id) else {
        return false;
    };
    let Some(it) = get_item_type(item_id).filter(|it| !it.is_door()) else {
        return false;
    };
    let level = world.players.get(&id).zip(world.house_system.get_house(house)).map(|(player, house)| {
        house.level_of(player)
    });
    let for_guests = it.flags.used_by_guests || is_dummy(item_id) || is_ladder(item_id);
    match level {
        None | Some(HouseAccessLevel::NotInvited) => true,
        Some(HouseAccessLevel::Guest) => !for_guests || is_dummy(item_id),
        Some(HouseAccessLevel::SubOwner | HouseAccessLevel::Owner) => false,
    }
}

/// C++ `Player::walkExhausted`.
fn is_paralyzed_walking(world: &GameWorld, id: CreatureId) -> bool {
    let paralyzed = world
        .creatures
        .get(&id)
        .is_some_and(|creature| creature.has_active_condition(ConditionType::Paralyze));
    let until = world.players.get(&id).map_or(0, |player| player.walk_exhausted_until);
    paralyzed && until > world.tick_count
}

/// A paralyzed player that walks uses nothing for a while (C++ `Player::onWalk`).
/// False when the player is not paralyzed.
pub fn walk_paralyzed(world: &mut GameWorld, id: CreatureId) -> bool {
    let creature = world.creatures.get(&id);
    if !creature.is_some_and(|creature| creature.has_active_condition(ConditionType::Paralyze)) {
        return false;
    }
    let end = after(world, "timeAfterParalyze");
    if let Some(player) = world.players.get_mut(&id) {
        player.next_action_time = end;
        player.walk_exhausted_until = end;
    }
    true
}

/// The tick when an interval of the configuration, in ms, is over.
pub fn after(world: &GameWorld, interval: &str) -> u64 {
    let ms = crate::config::get_integer(interval) as i32;
    world.tick_count + u64::from(ms_to_ticks(ms))
}

/// Until the next item can be used. Potions and runes have a time of their own.
fn start_wait(world: &mut GameWorld, id: CreatureId, item_id: u16, interval: &str) {
    let end = after(world, interval);
    if let Some(player) = world.players.get_mut(&id) {
        match is_rune_or_potion(item_id) {
            true => player.next_potion_time = end,
            false => player.next_action_time = end,
        }
    }
}

/// When the last use is too recent, this one waits for its time.
fn waits(world: &mut GameWorld, id: CreatureId, item_id: u16, message: PlayerToWorldMessage) -> bool {
    let next = world.players.get(&id).map_or(0, |player| match is_rune_or_potion(item_id) {
        true => player.next_potion_time,
        false => player.next_action_time,
    });
    if next > world.tick_count {
        delay(world, id, message, next - world.tick_count, false);
        return true;
    }
    world.delayed_uses.remove(&id);
    false
}

/// The last action is too recent: this one waits for its time.
pub(crate) fn waits_for_action(world: &mut GameWorld, id: CreatureId, message: PlayerToWorldMessage) -> bool {
    let next = world.players.get(&id).map_or(0, |player| player.next_action_time);
    if next > world.tick_count {
        delay(world, id, message, next - world.tick_count, false);
        return true;
    }
    world.delayed_uses.remove(&id);
    false
}

fn start_delay(world: &mut GameWorld, id: CreatureId, item_id: u16) {
    const INTERVAL: &str = "timeBetweenExActions";
    start_wait(world, id, item_id, INTERVAL);
    let time = crate::config::get_unsigned(INTERVAL) as u32;
    world.send_to_player(id, WorldToPlayerMessage::UseItemCooldown { time });
}

/// Whether an item may be used now, on nothing (C++ `Game::playerUseItem`).
/// If not, the player was told or it is used later.
pub fn may_use(world: &mut GameWorld, id: CreatureId, item_id: u16, message: PlayerToWorldMessage) -> bool {
    if is_rune_or_potion(item_id) && is_paralyzed_walking(world, id) {
        fail(world, id, "You are exhausted.");
        return false;
    }
    if waits(world, id, item_id, message) {
        return false;
    }
    if let Some(player) = world.players.get_mut(&id) {
        player.reset_idle_time();
    }
    push::interrupt(world, id);
    start_wait(world, id, item_id, "timeBetweenActions");
    true
}

/// Wear or take off an item by its key, or do it when its time comes.
pub fn may_equip(world: &mut GameWorld, id: CreatureId, slot: usize, message: PlayerToWorldMessage) -> bool {
    let Some(player) = world.players.get(&id) else { return false };
    let next = match slot {
        SLOT_NECKLACE => player.next_necklace_time,
        SLOT_RING => player.next_ring_time,
        _ => player.next_action_time,
    };
    if next <= world.tick_count {
        return true;
    }
    if slot != SLOT_NECKLACE && slot != SLOT_RING {
        delay(world, id, message, next - world.tick_count, false);
    }
    false
}

pub fn equipped(world: &mut GameWorld, id: CreatureId, slot: usize) {
    let interval = match slot {
        SLOT_NECKLACE => "timeBetweenNecklace",
        SLOT_RING => "timeBetweenRing",
        _ => "timeBetweenActions",
    };
    let end = after(world, interval);
    let Some(player) = world.players.get_mut(&id) else { return };
    match slot {
        SLOT_NECKLACE => player.next_necklace_time = end,
        SLOT_RING => player.next_ring_time = end,
        _ => player.next_action_time = end,
    }
}

fn use_item(world: &mut GameWorld, id: CreatureId, using: Use) {
    let Some(item) = item_system::locate(world, id, using.from, using.item_id) else {
        fail(world, id, "Sorry, not possible.");
        return;
    };
    if house_refuses(world, id, using.from, using.item_id) {
        fail(world, id, CANNOT_USE);
        return;
    }
    if is_rune_or_potion(using.item_id) && is_paralyzed_walking(world, id) {
        fail(world, id, "You are exhausted.");
        return;
    }
    if let Err(refusal) = check_reach(world, id, using, &item) {
        match refusal {
            Refusal::Message(text) => fail(world, id, text),
            Refusal::TooFar(goal) => walk_and_then(world, id, goal, using.message(id)),
        }
        return;
    }
    if waits(world, id, using.item_id, using.message(id)) {
        return;
    }
    if is_rune_or_potion(using.item_id) {
        push::cancel(world, id);
    } else {
        push::interrupt(world, id);
    }
    if let Some(player) = world.players.get_mut(&id) {
        player.reset_idle_time();
    }
    if using.is_hotkey() {
        tell_hotkey(world, id, using.item_id);
    }
    match spell_registry::find_rune(using.item_id) {
        Some(rune) => {
            let hotkey = using.is_hotkey();
            if !spell_cast::use_rune(world, id, &rune, using.creature, using.to, hotkey) {
                return;
            }
            if spell_cast::spends_charge(&rune) {
                item_system::spend_one(world, id, using.from, using.item_id);
                weapon_attack::track_supply(world, id, using.item_id);
            }
        }
        None => {
            if !run_action(world, id, using, &item) {
                return;
            }
        }
    }
    start_delay(world, id, using.item_id);
}

// ── Reach ────────────────────────────────────────────────────────────────────

enum Refusal {
    Message(&'static str),
    /// Walking there solves it.
    TooFar(Position),
}

/// How far an action may be used, as its script says.
struct Reach {
    far: bool,
    line_of_sight: bool,
    check_floor: bool,
}

fn reach_of(world: &GameWorld, item: &LocatedItem, from: Position) -> Reach {
    if let Some(rune) = spell_registry::find_rune(item.type_id) {
        return Reach {
            far: rune.allow_far_use,
            line_of_sight: rune.line_of_sight,
            check_floor: rune.check_floor,
        };
    }
    let action = world.lua.as_ref().and_then(|lua| {
        event_index::find_action(&lua.0, item.ids(), from)
    });
    let flag = |name: &str, default: bool| {
        action
            .as_ref()
            .and_then(|action| action.raw_get::<Option<bool>>(name).ok().flatten())
            .unwrap_or(default)
    };
    Reach {
        far: flag("_allow_far_use", false),
        line_of_sight: flag("_block_walls", true),
        check_floor: flag("_check_floor", true),
    }
}

pub(crate) fn floor_message(from: Position, to: Position) -> &'static str {
    match from.z > to.z {
        true => "First go upstairs.",
        false => "First go downstairs.",
    }
}

fn beside(at: Position, to: Position) -> Result<(), Refusal> {
    if to.x == HELD {
        Ok(())
    } else if at.z != to.z {
        Err(Refusal::Message(floor_message(at, to)))
    } else if at.x.abs_diff(to.x) > 1 || at.y.abs_diff(to.y) > 1 {
        Err(Refusal::TooFar(to))
    } else {
        Ok(())
    }
}

/// C++ `Actions::canUse` for the item and `Action::canExecuteAction` for what
/// it is used on.
fn check_reach(
    world: &GameWorld,
    id: CreatureId,
    using: Use,
    item: &LocatedItem,
) -> Result<(), Refusal> {
    const FAR_X: u16 = 7;
    const FAR_Y: u16 = 5;
    let Some(at) = world.creatures.get(&id).map(|creature| creature.position) else {
        return Err(Refusal::Message(CANNOT_USE));
    };
    beside(at, using.from)?;
    let reach = reach_of(world, item, using.from);
    let to = using.to;
    if !reach.far {
        return beside(at, to);
    }
    if to.x == HELD {
        return Ok(());
    }
    if reach.check_floor && at.z != to.z {
        return Err(Refusal::Message(floor_message(at, to)));
    }
    if at.x.abs_diff(to.x) > FAR_X || at.y.abs_diff(to.y) > FAR_Y {
        return Err(Refusal::TooFar(to));
    }
    if reach.line_of_sight && !world.map.read().is_sight_clear(at, to) {
        return Err(Refusal::Message(CombatError::CannotThrow.message()));
    }
    Ok(())
}

/// Walk beside `goal`, and handle the message then.
pub(crate) fn walk_and_then(world: &mut GameWorld, id: CreatureId, goal: Position, message: PlayerToWorldMessage) {
    const RETRY_TICKS: u64 = 8;
    let Some(at) = world.creatures.get(&id).map(|creature| creature.position) else {
        return;
    };
    if at.z != goal.z {
        fail(world, id, TOO_FAR);
    } else if walk_beside(world, id, goal) {
        delay(world, id, message, RETRY_TICKS, true);
    } else {
        fail(world, id, "There is no way.");
    }
}

/// Start walking to a tile beside the goal. False when there is no way.
pub(crate) fn walk_beside(world: &mut GameWorld, id: CreatureId, goal: Position) -> bool {
    let Some(at) = world.creatures.get(&id).map(|creature| creature.position) else {
        return false;
    };
    let config = crate::world::pathfinding::PathConfig::default();
    let path = {
        let map = world.map.read();
        let around = (-1..=1).flat_map(|dx: i16| (-1..=1).map(move |dy: i16| (dx, dy)));
        around
            .filter_map(|(dx, dy)| {
                let beside = Position {
                    x: goal.x.checked_add_signed(dx)?,
                    y: goal.y.checked_add_signed(dy)?,
                    z: goal.z,
                };
                crate::world::pathfinding::find_path(at, beside, &map, &config)
            })
            .min_by_key(Vec::len)
    };
    let Some(path) = path else { return false };
    if let Some(player) = world.players.get_mut(&id) {
        player.walk_queue = path.into();
    }
    true
}

// ── Scripts ──────────────────────────────────────────────────────────────────

/// Run the action of the item. False when nothing was used.
fn run_action(world: &mut GameWorld, id: CreatureId, using: Use, item: &LocatedItem) -> bool {
    let creature = using.creature.or_else(|| top_visible_creature(world, id, using.to));
    let target = match creature {
        Some(creature) => UseTarget::Creature(creature),
        None => item_system::item_at(world, id, using.to).map_or(UseTarget::Floor, UseTarget::Item),
    };
    let done = world.lua.as_ref().is_some_and(|lua| {
        let (way, by_hotkey) = ((using.from, using.to), using.is_hotkey());
        event_dispatch::dispatch_action_ex(&lua.0, id, item.ids(), way, target, by_hotkey)
    });
    crate::game::cast::process_script_casts(world);
    if !done {
        fail(world, id, CANNOT_USE);
    }
    done
}

/// Newest creature of a tile the player sees (C++ `getTopVisibleCreature`).
fn top_visible_creature(
    world: &GameWorld,
    viewer: CreatureId,
    position: Position,
) -> Option<CreatureId> {
    let creatures = world.map.read().get_tile(&position)?.creatures.clone();
    creatures.into_iter().rev().find(|id| spell_cast::sees(world, viewer, *id))
}

/// "Using one of 12 mana potions...".
fn tell_hotkey(world: &GameWorld, id: CreatureId, item_id: u16) {
    let (Some(player), Some(it)) =
        (world.players.get(&id), crate::items::item_type::get_item_type(item_id))
    else {
        return;
    };
    let text = match player.carried_item_count(item_id) {
        1 => format!("Using the last {}...", it.name),
        count if it.flags.stackable => {
            let plural = if it.plural.is_empty() { format!("{}s", it.name) } else { it.plural.clone() };
            format!("Using one of {count} {plural}...")
        }
        _ => format!("Using one of {}...", it.name),
    };
    world.send_text_message(id, MESSAGE_HOTKEY, &text);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_item_is_used_from_beside() {
        let at = Position::new(100, 100, 7);
        assert!(beside(at, Position::new(101, 101, 7)).is_ok());
        assert!(beside(at, Position::new(HELD, 3, 0)).is_ok());
        let far = Position::new(103, 100, 7);
        assert!(matches!(beside(at, far), Err(Refusal::TooFar(goal)) if goal == far));
        let above = beside(at, Position::new(100, 100, 6));
        assert!(matches!(above, Err(Refusal::Message("First go upstairs."))));
    }

    #[test]
    fn uses_have_a_time_between_them() {
        const ID: CreatureId = 0x1000_0002;
        const ROPE: u16 = 3003;
        let mut world = GameWorld::default();
        world.players.insert(ID, crate::creatures::player::Player::new(2, 1));
        world.creatures.insert(ID, crate::creatures::creature::Creature::new(
            ID, "Ana".into(), crate::enums::creature::CreatureType::Player,
        ));
        let message = || PlayerToWorldMessage::CloseTrade { player_id: ID };
        assert!(may_use(&mut world, ID, ROPE, message()));
        assert!(!may_use(&mut world, ID, ROPE, message()));
        assert_eq!(world.delayed_uses.len(), 1, "it is used later");
        world.tick_count = after(&world, "timeBetweenActions");
        assert!(may_use(&mut world, ID, ROPE, message()));

        world.players.get_mut(&ID).expect("player").next_action_time = 0;
        equipped(&mut world, ID, SLOT_RING);
        assert!(!may_equip(&mut world, ID, SLOT_RING, message()));
        assert!(may_equip(&mut world, ID, SLOT_NECKLACE, message()), "each has its own");
        assert!(!walk_paralyzed(&mut world, ID));
    }

    #[test]
    fn a_late_use_waits_for_its_tick_and_for_the_walk() {
        const ID: CreatureId = 0x1000_0001;
        let mut world = GameWorld::default();
        world.players.insert(ID, crate::creatures::player::Player::new(1, 1));
        delay(&mut world, ID, PlayerToWorldMessage::CloseTrade { player_id: ID }, 2, true);
        world.players.get_mut(&ID).expect("player").walk_queue.push_back(crate::utils::definitions::Direction::North);
        world.tick_count = 1;
        run_delayed(&mut world);
        world.tick_count = 2;
        run_delayed(&mut world);
        assert_eq!(world.delayed_uses.len(), 1, "still walking");
        world.players.get_mut(&ID).expect("player").walk_queue.clear();
        run_delayed(&mut world);
        assert!(world.delayed_uses.is_empty());
    }
}
