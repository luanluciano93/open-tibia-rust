//! Checks and casting of instant spells and runes, up to what they cost.
//!
//! Maps to C++ `Spells::playerSaySpell`, `Spell::playerSpellCheck`,
//! `InstantSpell::playerCastInstant`, `RuneSpell::executeUse` and
//! `Spell::postCastSpell` (`creatures/combat/spells.cpp`). What the script of
//! the spell casts lands through [`crate::game::cast`].

use mlua::prelude::*;

use crate::creatures::player::combat_state::{
    now_ms, FLAG_CANNOT_USE_SPELLS, FLAG_IGNORE_PROTECTION_ZONE, FLAG_IGNORE_SPELL_CHECK,
    FLAG_INFINITE_HARMONY, FLAG_INFINITE_MANA, FLAG_INFINITE_SOUL,
    FLAG_NO_EXHAUSTION,
};
use crate::creatures::player::wheel::WheelSpellBoostType;
use crate::creatures::player::Player;
use crate::enums::creature::Skull;
use crate::game::cast;
use crate::game::combat_validation::{
    can_do_combat_tile, enter_fight, in_pvp_zone, skull_seen_by, CombatError,
};
use crate::game::condition_system::{ms_to_ticks, ConditionType};
use crate::game::game::{GameWorld, WorldToPlayerMessage};
use crate::game::hit;
use crate::game::spell_registry::{self, SpellData, GROUP_FOCUS};
use crate::items::item_script::AugmentKind;
use crate::lua::functions::spell_functions::{INSTANTS, RUNES};
use crate::server::protocol::protocolgame::view_context::WorldType;
use crate::utils::definitions::{CreatureId, Direction, Position};

/// Range of a spell without `spell:range()`: the client viewport.
const VIEWPORT_X: i32 = 8;
const VIEWPORT_Y: i32 = 6;

const NOT_POSSIBLE: &str = "Sorry, not possible.";
const EXHAUSTED: &str = "You are exhausted.";
const GO_UP: &str = "First go upstairs.";
const GO_DOWN: &str = "First go downstairs.";
const NOT_ENOUGH_ROOM: &str = "There is not enough room.";
const NOT_ONLINE: &str = "A player with this name is not online.";

/// Value of the variant a spell gets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpellTarget {
    Creature(CreatureId),
    Position(Position),
    /// Position the shot of a weapon flies to.
    TargetPosition(Position),
    Text(String),
}

/// Why a spell is not cast.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// Nothing is told.
    Silent,
    Message(&'static str),
    /// With the smoke over the caster.
    Puff(&'static str),
    /// The name in the spell matches nobody: smoke, and the cooldown counts.
    UnknownName(&'static str),
}

use Refusal::{Message, Puff, Silent, UnknownName};

/// What became of a text said by a player.
pub enum Said {
    /// It is no spell.
    Nothing,
    /// The spell was refused.
    Refused,
    /// The words everybody around hears.
    Cast(String),
}

// ── Saying ───────────────────────────────────────────────────────────────────

/// C++ `Spells::playerSaySpell`.
pub fn say(world: &mut GameWorld, id: CreatureId, text: &str, aim: Option<Position>) -> Said {
    let Some((spell, param)) = spell_registry::find_spell_with_param(text) else {
        // A feared player does not even speak.
        if has(world, id, ConditionType::Feared) {
            world.send_text_message(id, MESSAGE_FAILURE, "You are feared.");
            return Said::Refused;
        }
        return Said::Nothing;
    };
    if let Some(limit) = too_many_outside(world, id) {
        world.send_text_message(
            id,
            MESSAGE_FAILURE,
            &format!(
                "You cannot cast spells while you have {limit} character(s) outside of a \
                 protection zone."
            ),
        );
        return Said::Refused;
    }
    let mut param = param.map(str::to_string);
    let sought = param.as_deref().filter(|_| spell.name == "Find Person");
    if sought.is_some_and(|name| !crate::creatures::player::exiva::can_find(world, id, name)) {
        const PROTECTED: &str =
            "The character you are trying to find with Exiva is currently protected from your spell.";
        world.send_text_message(id, MESSAGE_TRADE, PROTECTED);
        return Said::Refused;
    }
    if let Err(refusal) = cast_instant(world, id, &spell, &mut param, aim) {
        refuse(world, id, &spell, refusal);
        return Said::Refused;
    }
    crate::game::push::interrupt(world, id);
    let mut words = match crate::config::get_boolean("spellNameInsteadOfWords") {
        true => spell.name.clone(),
        false => spell.words.clone(),
    };
    if let Some(param) = param {
        words.push_str(&format!(" \"{param}\""));
    }
    Said::Cast(words)
}

const MESSAGE_FAILURE: u8 = 21;
const MESSAGE_TRADE: u8 = 32;

fn too_many_outside(world: &GameWorld, id: CreatureId) -> Option<i64> {
    let at = position_of(world, id)?;
    if in_protection_zone(world, at) { None } else { crate::game::player_moves::full_outside(world, id) }
}

fn refuse(world: &mut GameWorld, id: CreatureId, spell: &SpellData, refusal: Refusal) {
    let (text, puff) = match refusal {
        Silent => return,
        Message(text) => (text, false),
        Puff(text) => (text, true),
        UnknownName(text) => {
            start_cooldowns(world, id, spell);
            (text, true)
        }
    };
    world.send_text_message(id, MESSAGE_FAILURE, text);
    if puff {
        if let Some(position) = position_of(world, id) {
            hit::show_effect(world, position, cast::EFFECT_POFF);
        }
    }
}

// ── Checks ───────────────────────────────────────────────────────────────────

fn position_of(world: &GameWorld, id: CreatureId) -> Option<Position> {
    world.creatures.get(&id).map(|creature| creature.position)
}

fn has(world: &GameWorld, id: CreatureId, kind: ConditionType) -> bool {
    world.creatures.get(&id).is_some_and(|creature| creature.has_active_condition(kind))
}

fn in_protection_zone(world: &GameWorld, position: Position) -> bool {
    world.map.read().get_tile(&position).is_some_and(|tile| tile.flags.protection_zone)
}

fn exhausted(player: &Player, spell: &SpellData, now: u64) -> bool {
    let running = |end: Option<&u64>| end.is_some_and(|end| *end > now);
    running(player.spell_group_cooldowns.get(&spell.group))
        || running(player.spell_cooldowns.get(&spell.spell_id))
        || spell.has_secondary_group()
            && running(player.spell_group_cooldowns.get(&spell.secondary_group))
}

/// C++ `Spell::playerSpellCheck`.
fn check(world: &GameWorld, id: CreatureId, spell: &SpellData) -> Result<(), Refusal> {
    let (Some(player), Some(creature)) = (world.players.get(&id), world.creatures.get(&id)) else {
        return Err(Silent);
    };
    if player.has_flag(FLAG_CANNOT_USE_SPELLS) {
        return Err(Silent);
    }
    if player.has_flag(FLAG_IGNORE_SPELL_CHECK) {
        return Ok(());
    }
    if has(world, id, ConditionType::Feared) {
        return Err(Message("You are feared."));
    }
    if !spell.enabled {
        return Err(Silent);
    }
    if spell.aggressive {
        let aimless = spell.range.unwrap_or(0) < 1 || creature.attack_target.is_none();
        if aimless && creature.skull == Skull::Black {
            return Err(Message(NOT_POSSIBLE));
        }
        if has(world, id, ConditionType::Pacified) {
            return Err(Puff(EXHAUSTED));
        }
        if !player.has_flag(FLAG_IGNORE_PROTECTION_ZONE)
            && in_protection_zone(world, creature.position)
        {
            return Err(Message(CombatError::ProtectionZone.message()));
        }
    }
    if exhausted(player, spell, world.tick_count) {
        return Err(if spell.is_rune() { Message(EXHAUSTED) } else { Puff(EXHAUSTED) });
    }
    if player.level < spell.level {
        return Err(Puff("You do not have enough level."));
    }
    if player.total_magic_level() < spell.magic_level {
        return Err(Puff("You do not have enough magic level."));
    }
    if i64::from(player.mana) < i64::from(mana_cost(player, spell))
        && !player.has_flag(FLAG_INFINITE_MANA)
    {
        return Err(Puff("You do not have enough mana."));
    }
    if player.soul < spell.soul && !player.has_flag(FLAG_INFINITE_SOUL) {
        return Err(Puff("You do not have enough soul."));
    }
    if spell.harmony && player.combat.harmony == 0 && !player.has_flag(FLAG_INFINITE_HARMONY) {
        return Err(Puff("You do not have enough harmony."));
    }
    check_knowledge(player, spell)?;
    if spell.need_weapon && !holds_melee_weapon(player) {
        return Err(Puff("You need to equip a weapon to use this spell."));
    }
    if spell.premium && !player.is_premium() {
        return Err(Puff("You need a premium account."));
    }
    Ok(())
}

/// Spells learned from the masters and spells of the vocation.
fn check_knowledge(player: &Player, spell: &SpellData) -> Result<(), Refusal> {
    const FIRST_STAFF_GROUP: u8 = 4;
    let every_spell_is_learned = crate::config::get_boolean("toggleLearnSpells");
    if !spell.is_rune() && (every_spell_is_learned || spell.need_learn) {
        return match player.has_learned_spell(&spell.name) {
            true => Ok(()),
            false => Err(Puff("You need to learn this spell first.")),
        };
    }
    if !every_spell_is_learned
        && player.group_id < FIRST_STAFF_GROUP
        && !spell.accepts_vocation(player.vocation_name())
    {
        return Err(Puff("Your vocation cannot use this spell."));
    }
    Ok(())
}

fn holds_melee_weapon(player: &Player) -> bool {
    const SWORD: u8 = 1;
    const CLUB: u8 = 2;
    const AXE: u8 = 3;
    const FIST: u8 = 9;
    matches!(player.get_weapon_type(), SWORD | CLUB | AXE | FIST)
}

/// The floor of the position a spell lands on.
fn check_floor(from: Position, to: Position) -> Result<(), Refusal> {
    match from.z.cmp(&to.z) {
        std::cmp::Ordering::Greater => Err(Puff(GO_UP)),
        std::cmp::Ordering::Less => Err(Puff(GO_DOWN)),
        std::cmp::Ordering::Equal => Ok(()),
    }
}

/// C++ `Player::canSeeCreature`.
pub fn sees(world: &GameWorld, viewer: CreatureId, id: CreatureId) -> bool {
    if id == viewer || world.players.get(&viewer).is_some_and(Player::is_access) {
        return true;
    }
    world.creatures.get(&id).is_some_and(|creature| {
        !world.players.get(&id).map_or(creature.is_invisible(), |player| player.ghost_mode)
    })
}

/// Lowest creature of a tile the player sees (C++ `getBottomVisibleCreature`).
pub fn bottom_visible_creature(
    world: &GameWorld,
    viewer: CreatureId,
    position: Position,
) -> Option<CreatureId> {
    let creatures = world.map.read().get_tile(&position)?.creatures.clone();
    creatures.into_iter().find(|id| sees(world, viewer, *id))
}

/// C++ `Spell::playerInstantSpellCheck`: what blocks the tile it lands on.
fn check_instant_tile(
    world: &GameWorld,
    id: CreatureId,
    spell: &SpellData,
    to: Position,
) -> Result<(), Refusal> {
    let from = position_of(world, id).ok_or(Silent)?;
    check_floor(from, to)?;
    let occupied = spell.blocking_creature && bottom_visible_creature(world, id, to).is_some();
    if occupied || spell.blocking_solid && is_solid(world, to) {
        return Err(Puff(NOT_ENOUGH_ROOM));
    }
    Ok(())
}

fn is_solid(world: &GameWorld, position: Position) -> bool {
    world.map.read().get_tile(&position).is_some_and(|tile| {
        tile.has_flag(crate::world::tile::TILESTATE_BLOCKSOLID)
    })
}

/// C++ `Game::canThrowObjectTo`.
fn can_throw(
    world: &GameWorld,
    from: Position,
    to: Position,
    range: Option<i32>,
    in_sight: bool,
) -> bool {
    let (range_x, range_y) = range.map_or((VIEWPORT_X, VIEWPORT_Y), |range| (range, range));
    from.z == to.z
        && i32::from(from.x.abs_diff(to.x)) <= range_x
        && i32::from(from.y.abs_diff(to.y)) <= range_y
        && (!in_sight || world.map.read().is_sight_clear(from, to))
}

// ── Instant spells ───────────────────────────────────────────────────────────

/// C++ `InstantSpell::playerCastInstant`. The name a spell takes comes back as
/// the player is called.
fn cast_instant(
    world: &mut GameWorld,
    id: CreatureId,
    spell: &SpellData,
    param: &mut Option<String>,
    aim: Option<Position>,
) -> Result<(), Refusal> {
    check(world, id, spell)?;
    if spell.is_attack() && has(world, id, ConditionType::Powerless) {
        return Err(Silent);
    }
    let target = resolve_target(world, id, spell, param, aim)?;
    lock_protection_zone(world, id, spell);
    if !run_script(world, id, spell, &target, None) {
        return Err(Silent);
    }
    pay(world, id, spell);
    Ok(())
}

/// Where the spell lands. `aim` is the tile sent by the 15.25 client.
pub fn resolve_target(
    world: &GameWorld,
    id: CreatureId,
    spell: &SpellData,
    param: &mut Option<String>,
    aim: Option<Position>,
) -> Result<SpellTarget, Refusal> {
    let caster = world.creatures.get(&id).ok_or(Silent)?;
    let from = caster.position;
    if spell.self_target {
        return Ok(SpellTarget::Creature(id));
    }
    if spell.need_target || spell.caster_target_or_direction {
        let named = param.is_some();
        let target = match param.as_deref() {
            Some(name) => find_player(world, name).map(|target| visible_to(world, id, target)),
            None => Ok(caster.attack_target),
        };
        let alive = |target: &CreatureId| {
            world.creatures.get(target).is_some_and(|creature| creature.health > 0)
        };
        let found = target.as_ref().ok().copied().flatten().filter(alive);
        let Some(target) = found else {
            if spell.caster_target_or_direction {
                let front = from + caster.direction;
                check_instant_tile(world, id, spell, front)?;
                return Ok(SpellTarget::Position(front));
            }
            return Err(match target {
                Err(message) => UnknownName(message),
                Ok(_) if named => UnknownName(NOT_ONLINE),
                Ok(_) => Puff("You can only use it on creatures."),
            });
        };
        let creature = &world.creatures[&target];
        if named {
            *param = Some(creature.name.clone());
        }
        if !can_throw(world, from, creature.position, spell.range, spell.line_of_sight) {
            return Err(Puff("Creature is not reachable."));
        }
        if !spell.allow_on_self && named && target == id {
            return Err(Message(NOT_POSSIBLE));
        }
        return Ok(SpellTarget::Creature(target));
    }
    if spell.has_params {
        if spell.has_player_name_param {
            let name = param.as_deref().unwrap_or_default();
            let target = find_player(world, name).map_err(UnknownName)?;
            if !spell.allow_on_self && target == id {
                return Err(Message(NOT_POSSIBLE));
            }
            if visible_to(world, id, target).is_some() {
                *param = world.creatures.get(&target).map(|creature| creature.name.clone());
            }
        }
        return Ok(SpellTarget::Text(param.clone().unwrap_or_default()));
    }
    let to = match aim.filter(|aim| spell.need_position && aim.x != 0) {
        _ if spell.need_direction => from + facing(world, id, spell),
        Some(aim) => {
            if aim.z == from.z {
                if !can_throw(world, from, aim, spell.range, false) {
                    return Err(Puff("Too far away."));
                }
                if spell.line_of_sight && !can_throw(world, from, aim, spell.range, true) {
                    return Err(Puff(CombatError::CannotThrow.message()));
                }
            }
            aim
        }
        None => from,
    };
    check_instant_tile(world, id, spell, to)?;
    Ok(SpellTarget::Position(to))
}

/// Direction of a wave: the one of the target when the player chose so for
/// this spell in the client.
fn facing(world: &GameWorld, id: CreatureId, spell: &SpellData) -> Direction {
    let Some(caster) = world.creatures.get(&id) else {
        return Direction::South;
    };
    let aims = world
        .players
        .get(&id)
        .is_some_and(|player| player.spells_aimed_at_target.contains(&spell.spell_id));
    caster
        .attack_target
        .filter(|_| aims)
        .and_then(|target| world.creatures.get(&target))
        .filter(|target| target.health > 0)
        .map_or(caster.direction, |target| straight_direction(caster.position, target.position))
}

/// C++ `getStraightDirectionTo`.
pub fn straight_direction(from: Position, to: Position) -> Direction {
    let dx = i32::from(to.x) - i32::from(from.x);
    let dy = i32::from(to.y) - i32::from(from.y);
    match dx.abs() > dy.abs() {
        true if dx > 0 => Direction::East,
        true => Direction::West,
        false if dy > 0 => Direction::South,
        false => Direction::North,
    }
}

/// Staff is hidden from the spells of the others.
fn visible_to(world: &GameWorld, id: CreatureId, target: CreatureId) -> Option<CreatureId> {
    let staff = |id| world.players.get(&id).is_some_and(Player::is_access);
    (!staff(target) || staff(id)).then_some(target)
}

/// C++ `Game::getPlayerByNameWildcard`: `name~` is the only player whose name
/// starts with it.
pub fn find_player(world: &GameWorld, name: &str) -> Result<CreatureId, &'static str> {
    const LONGEST_NAME: usize = 29;
    if name.is_empty() || name.len() > LONGEST_NAME {
        return Err(NOT_ONLINE);
    }
    let named = |matches: &dyn Fn(&str) -> bool| {
        let ids = world.players.keys().copied();
        let mut found = ids.filter(|id| {
            world.creatures.get(id).is_some_and(|creature| matches(&creature.name.to_lowercase()))
        });
        (found.next(), found.next())
    };
    let name = name.to_lowercase();
    match name.strip_suffix('~') {
        Some(start) => match named(&|other| other.starts_with(start)) {
            (Some(_), Some(_)) => Err("Player name is ambiguous."),
            (found, _) => found.ok_or(NOT_ONLINE),
        },
        None => named(&|other| other == name).0.ok_or(NOT_ONLINE),
    }
}

/// Spells that lock the protection zone in the worlds with open PvP.
fn lock_protection_zone(world: &mut GameWorld, id: CreatureId, spell: &SpellData) {
    if spell.pz_locked && WorldType::from_config() == WorldType::Pvp {
        enter_fight(world, id, true);
        note_aggression(world, id);
    }
}

fn note_aggression(world: &mut GameWorld, id: CreatureId) {
    if let Some(player) = world.players.get_mut(&id) {
        player.combat.last_aggressive_ms = now_ms();
    }
}

// ── Runes ────────────────────────────────────────────────────────────────────

/// C++ `Spell::playerRuneSpellCheck`.
fn check_rune(
    world: &GameWorld,
    id: CreatureId,
    rune: &SpellData,
    to: Position,
) -> Result<(), Refusal> {
    check(world, id, rune)?;
    let from = position_of(world, id).ok_or(Silent)?;
    check_floor(from, to)?;
    if world.map.read().get_tile(&to).is_none() {
        return Err(Puff(NOT_POSSIBLE));
    }
    if rune.range.is_some() && !can_throw(world, from, to, rune.range, true) {
        return Err(Puff("Destination is out of reach."));
    }
    can_do_combat_tile(world, id, to, rune.aggressive).map_err(|error| Puff(error.message()))?;
    let creature = bottom_visible_creature(world, id, to);
    if rune.blocking_creature && creature.is_some()
        || rune.blocking_solid && creature.is_none() && is_solid(world, to)
    {
        return Err(Puff(NOT_ENOUGH_ROOM));
    }
    if !rune.need_target {
        return Ok(());
    }
    let Some(creature) = creature else {
        return Err(Puff("You can only use this rune on creatures."));
    };
    let unmarked_player = rune.aggressive
        && creature != id
        && world.players.contains_key(&creature)
        && world.players.get(&id).is_some_and(|player| player.secure_mode)
        && skull_seen_by(world, id, creature) == Skull::None
        && !in_pvp_zone(world, id, creature);
    match unmarked_player {
        true => Err(Puff(CombatError::SecureMode.message())),
        false => Ok(()),
    }
}

/// Use a rune (C++ `RuneSpell::executeUse`). True when it was cast; the item is
/// spent by the caller when [`spends_charge`] says so.
pub fn use_rune(
    world: &mut GameWorld,
    id: CreatureId,
    rune: &SpellData,
    target: Option<CreatureId>,
    to: Position,
    hotkey: bool,
) -> bool {
    const INVENTORY: u16 = 0xFFFF;
    let result = if to.x == INVENTORY && rune.need_target {
        Err(Message("You can only use this rune on creatures."))
    } else if to.x == INVENTORY && !rune.self_target {
        Err(Message(NOT_ENOUGH_ROOM))
    } else {
        check_reach(world, id, rune, to).and_then(|()| check_rune(world, id, rune, to))
    };
    if let Err(refusal) = result {
        refuse(world, id, rune, refusal);
        return false;
    }
    if rune.is_attack() && has(world, id, ConditionType::Powerless) {
        return false;
    }
    let target = match rune.need_target {
        true => target.or_else(|| bottom_visible_creature(world, id, to)).map(SpellTarget::Creature),
        false => Some(SpellTarget::Position(to)),
    };
    let Some(target) = target else {
        return false;
    };
    if !run_script(world, id, rune, &target, Some(hotkey)) {
        return false;
    }
    pay(world, id, rune);
    lock_protection_zone(world, id, rune);
    true
}

/// C++ `Actions::canUseFar`, or beside the player.
fn check_reach(
    world: &GameWorld,
    id: CreatureId,
    rune: &SpellData,
    to: Position,
) -> Result<(), Refusal> {
    const FAR_X: u16 = 7;
    const FAR_Y: u16 = 5;
    let from = position_of(world, id).ok_or(Silent)?;
    let (far_x, far_y) = if rune.allow_far_use { (FAR_X, FAR_Y) } else { (1, 1) };
    if from.z != to.z && (rune.check_floor || !rune.allow_far_use) {
        return Err(Message(if from.z > to.z { GO_UP } else { GO_DOWN }));
    }
    if from.x.abs_diff(to.x) > far_x || from.y.abs_diff(to.y) > far_y {
        return Err(Message("Too far away."));
    }
    let sighted = !rune.allow_far_use
        || !rune.line_of_sight
        || from.z != to.z
        || world.map.read().is_sight_clear(from, to);
    match sighted {
        true => Ok(()),
        false => Err(Message(CombatError::CannotThrow.message())),
    }
}

/// Whether the item of a rune loses a charge after the cast.
pub fn spends_charge(rune: &SpellData) -> bool {
    rune.charges > 0
        && (rune.remove_on_use || crate::config::get_boolean("removeChargesFromRunes"))
}

// ── Script ───────────────────────────────────────────────────────────────────

/// Run `onCastSpell` and land what it cast. `hotkey` is only given to runes.
fn run_script(
    world: &mut GameWorld,
    id: CreatureId,
    spell: &SpellData,
    target: &SpellTarget,
    hotkey: Option<bool>,
) -> bool {
    let done = call_script(world, id, spell, target, hotkey);
    cast::process_script_casts(world);
    done
}

fn call_script(
    world: &GameWorld,
    id: CreatureId,
    spell: &SpellData,
    target: &SpellTarget,
    hotkey: Option<bool>,
) -> bool {
    let Some(lua) = world.lua.as_ref().map(|lua| lua.0.clone()) else {
        return false;
    };
    let run = || -> LuaResult<bool> {
        let (table, key) = match spell.is_rune() {
            true => (RUNES, LuaValue::Integer(spell.rune_id.into())),
            false => (INSTANTS, spell.words.as_str().into_lua(&lua)?),
        };
        let spells: LuaTable = lua.globals().get(table)?;
        let callback: LuaFunction = spells.get::<LuaTable>(key)?.raw_get("onCastSpell")?;
        let caster = match world.players.contains_key(&id) {
            true => crate::lua::event_dispatch::make_player_ref_pub(&lua, id),
            false => crate::lua::event_dispatch::make_creature_ref_pub(&lua, id),
        };
        let variant = create_variant(&lua, target, Some(spell))?;
        callback.call((caster, variant, hotkey))
    };
    run().unwrap_or_else(|e| {
        tracing::error!("{} onCastSpell Lua error: {e:?}", spell.name);
        false
    })
}

/// Cast a spell or a rune as a creature, without the checks of a player (C++
/// `InstantSpell::castSpell` and `RuneSpell::castSpell`, used by the monsters).
/// A rune always goes to the target.
pub fn cast_as_creature(
    world: &mut GameWorld,
    id: CreatureId,
    spell: &SpellData,
    target: Option<CreatureId>,
) -> bool {
    let Some(caster) = world.creatures.get(&id) else {
        return false;
    };
    let variant = match target.filter(|_| spell.need_target || spell.is_rune()) {
        Some(target) => SpellTarget::Creature(target),
        None if spell.caster_target_or_direction => {
            let from = caster.position;
            let aimed = caster.attack_target.filter(|target| {
                world.creatures.get(target).is_some_and(|target| {
                    target.health > 0
                        && can_throw(world, from, target.position, spell.range, spell.line_of_sight)
                })
            });
            match aimed {
                Some(target) => SpellTarget::Creature(target),
                None => return false,
            }
        }
        None if spell.need_direction => {
            SpellTarget::Position(caster.position + caster.direction)
        }
        None => SpellTarget::Position(caster.position),
    };
    run_script(world, id, spell, &variant, None)
}

/// `LuaVariantType_t`.
pub const VARIANT_NUMBER: u8 = 1;
pub const VARIANT_POSITION: u8 = 2;
pub const VARIANT_TARGET_POSITION: u8 = 3;
pub const VARIANT_STRING: u8 = 4;

/// Variant table with the metatable created in `lua/environment.rs`.
pub fn create_variant(
    lua: &Lua,
    target: &SpellTarget,
    spell: Option<&SpellData>,
) -> LuaResult<LuaValue> {
    let variant = lua.create_table()?;
    let place = |position: Position| {
        crate::lua::functions::position_functions::make_position_table(lua, position)
    };
    let (kind, field, value) = match target {
        SpellTarget::Creature(id) => (VARIANT_NUMBER, "number", id.into_lua(lua)?),
        SpellTarget::Text(text) => (VARIANT_STRING, "string", text.as_str().into_lua(lua)?),
        SpellTarget::Position(position) => {
            (VARIANT_POSITION, "pos", place(*position)?.into_lua(lua)?)
        }
        SpellTarget::TargetPosition(position) => {
            (VARIANT_TARGET_POSITION, "pos", place(*position)?.into_lua(lua)?)
        }
    };
    variant.set(field, value)?;
    variant.set("type", kind)?;
    if let Some(spell) = spell {
        let field = if spell.is_rune() { "runeName" } else { "instantName" };
        variant.set(field, spell.name.as_str())?;
    }
    let metatable: LuaTable = lua.globals().get("Variant")?;
    variant.set_metatable(Some(metatable));
    Ok(LuaValue::Table(variant))
}

// ── Costs ────────────────────────────────────────────────────────────────────

/// C++ `Spell::getManaCost`.
fn mana_cost(player: &Player, spell: &SpellData) -> u32 {
    let wheel = &player.wheel;
    let discount = wheel.spell_grade_boost(&spell.name, WheelSpellBoostType::ManaCost)
        + wheel.get_spell_bonus(&spell.name, WheelSpellBoostType::ManaCost);
    let base = match spell.mana {
        0 => (i64::from(player.mana_max) * i64::from(spell.mana_percent) / 100) as u32,
        mana => mana,
    };
    base.saturating_sub(discount.max(0) as u32)
}

/// Milliseconds the augments take off the cooldown.
fn augment_reduction(player: &Player, spell: &SpellData) -> i32 {
    use crate::creatures::player::systems::weapon_perks::augment_kind;
    let worn: i32 = player
        .worn_augments(&spell.name)
        .filter(|augment| augment.kind == AugmentKind::Cooldown)
        .map(|augment| augment.value())
        .sum();
    let perks: i32 = player
        .weapon_perks
        .spell_augments
        .iter()
        .filter(|augment| {
            augment.spell_id == spell.spell_id && augment.kind == augment_kind::COOLDOWN
        })
        .map(|augment| (augment.value * -1000.0) as i32)
        .sum();
    worn + perks
}

/// Cooldowns of a cast, in milliseconds before `rateSpellCooldown`: the spell,
/// its group and its secondary group.
fn cooldowns(player: &Player, spell: &SpellData) -> (i32, i32, i32) {
    const FOCUS_MASTERY_MS: i32 = 2000;
    let wheel = &player.wheel;
    let augments = augment_reduction(player, spell);
    let own = match spell.cooldown as i32 {
        0 => 0,
        base => {
            let reduced = base - wheel.spell_cooldown_reduction(&spell.name) - augments;
            // Never below half of what the script says.
            reduced.max(base / 2)
        }
    };
    let group = spell.group_cooldown as i32;
    let secondary = match spell.secondary_group_cooldown as i32 {
        0 => 0,
        base => {
            let boost = WheelSpellBoostType::SecondaryGroupCooldown;
            let focus = spell.secondary_group == GROUP_FOCUS && wheel.instant("Focus Mastery");
            base - wheel.spell_grade_boost(&spell.name, boost)
                - wheel.get_spell_bonus(&spell.name, boost)
                - augments
                - if focus { FOCUS_MASTERY_MS } else { 0 }
        }
    };
    (own, group, secondary)
}

/// Spells that share a cooldown, by what makes them share it.
fn paired_spell(name: &str) -> Option<(&'static str, bool)> {
    const BY_SPELL: bool = false;
    const BY_SECONDARY_GROUP: bool = true;
    Some(match name {
        "Terra Burst" => ("Ice Burst", BY_SPELL),
        "Ice Burst" => ("Terra Burst", BY_SPELL),
        "Great Death Beam" => ("Great Energy Beam", BY_SECONDARY_GROUP),
        "Great Energy Beam" => ("Great Death Beam", BY_SECONDARY_GROUP),
        _ => return None,
    })
}

/// C++ `Spell::applyCooldownConditions`.
fn start_cooldowns(world: &mut GameWorld, id: CreatureId, spell: &SpellData) {
    const SLOWEST_RATE: f64 = 0.1;
    let Some(player) = world.players.get(&id) else {
        return;
    };
    let rate = match crate::config::get_float("rateSpellCooldown") {
        rate if rate.abs() < f64::EPSILON => SLOWEST_RATE,
        rate => rate,
    };
    let rated = |ms: i32| (f64::from(ms) / rate) as i32;
    let (own, group, secondary) = cooldowns(player, spell);
    let pair = paired_spell(&spell.name).and_then(|(name, by_group)| {
        Some((spell_registry::find_spell_by_name(name)?, if by_group { secondary } else { own }))
    });
    start_spell_cooldown(world, id, spell.spell_id, rated(own));
    if let Some((other, ms)) = pair {
        start_spell_cooldown(world, id, other.spell_id, rated(ms));
    }
    start_group_cooldown(world, id, spell.group, rated(group));
    if spell.has_secondary_group() {
        start_group_cooldown(world, id, spell.secondary_group, rated(secondary));
    }
}

/// A cooldown already running never gets shorter.
pub(crate) fn start_spell_cooldown(world: &mut GameWorld, id: CreatureId, spell_id: u16, ms: i32) {
    let end = world.tick_count + u64::from(ms_to_ticks(ms));
    let Some(player) = world.players.get_mut(&id).filter(|_| ms > 0) else {
        return;
    };
    let running = player.spell_cooldowns.entry(spell_id).or_insert(0);
    if end >= *running {
        *running = end;
        if spell_id != 0 {
            let message = WorldToPlayerMessage::SpellCooldown { spell_id, time: ms as u32 };
            world.send_to_player(id, message);
        }
    }
}

pub(crate) fn start_group_cooldown(world: &mut GameWorld, id: CreatureId, group: u8, ms: i32) {
    let end = world.tick_count + u64::from(ms_to_ticks(ms));
    let Some(player) = world.players.get_mut(&id).filter(|_| ms > 0) else {
        return;
    };
    let running = player.spell_group_cooldowns.entry(group).or_insert(0);
    if end >= *running {
        *running = end;
        if group != 0 {
            let message = WorldToPlayerMessage::SpellGroupCooldown { group_id: group, time: ms as u32 };
            world.send_to_player(id, message);
        }
    }
}

/// End every cooldown (C++ `Player::clearCooldowns`).
pub(crate) fn clear_cooldowns(world: &mut GameWorld, id: CreatureId) {
    let now = world.tick_count;
    let Some(player) = world.players.get_mut(&id) else { return };
    let spells = std::mem::take(&mut player.spell_cooldowns);
    let groups = std::mem::take(&mut player.spell_group_cooldowns);
    for (spell_id, _) in spells.into_iter().filter(|&(_, end)| end > now) {
        world.send_to_player(id, WorldToPlayerMessage::SpellCooldown { spell_id, time: 0 });
    }
    for (group_id, _) in groups.into_iter().filter(|&(_, end)| end > now) {
        world.send_to_player(id, WorldToPlayerMessage::SpellGroupCooldown { group_id, time: 0 });
    }
}

/// C++ `Spell::postCastSpell`.
fn pay(world: &mut GameWorld, id: CreatureId, spell: &SpellData) {
    let Some(player) = world.players.get(&id) else {
        return;
    };
    let mana = mana_cost(player, spell);
    let free_soul = player.has_flag(FLAG_INFINITE_SOUL);
    if !player.has_flag(FLAG_NO_EXHAUSTION) {
        start_cooldowns(world, id, spell);
    }
    if spell.aggressive {
        enter_fight(world, id, false);
        note_aggression(world, id);
    }
    if spell.cast_sound != 0 {
        if let Some(position) = position_of(world, id) {
            cast::play_sounds(world, id, position, spell.cast_sound, spell.impact_sound);
        }
    }
    if mana > 0 {
        crate::game::rates::add_mana_spent(&mut *world, id, mana.into());
        hit::change_mana(world, id, -(mana as i32));
    }
    if let Some(player) = world.players.get_mut(&id) {
        if !free_soul {
            player.soul = player.soul.saturating_sub(spell.soul);
        }
    }
    if spell.harmony {
        crate::game::monk::set_harmony(world, id, 0);
    }
    hit::send_stats(world, id);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::creature::Creature;
    use crate::creatures::player::Player;
    use crate::enums::creature::CreatureType;
    use crate::utils::definitions::Direction;

    fn world() -> GameWorld {
        let mut world = GameWorld::default();
        for (id, x) in [(1, 100), (2, 104)] {
            let mut creature = Creature::new(id, format!("P{id}"), CreatureType::Player);
            creature.position = Position::new(x, 100, 7);
            creature.direction = Direction::East;
            creature.health = 100;
            creature.health_max = 100;
            world.add_creature(creature);
            world.players.insert(id, Player::new(id, 1));
        }
        world
    }

    #[test]
    fn aimed_spell_lands_on_the_clicked_tile() {
        let world = world();
        let spell = SpellData {
            need_position: true,
            range: Some(5),
            ..SpellData::default()
        };
        let cast = |aim| resolve_target(&world, 1, &spell, &mut None, aim);
        let near = Position::new(103, 98, 7);
        assert_eq!(cast(Some(near)), Ok(SpellTarget::Position(near)));
        assert_eq!(cast(Some(Position::new(106, 100, 7))), Err(Puff("Too far away.")));
        assert_eq!(cast(Some(Position::new(103, 98, 6))), Err(Puff(GO_UP)));
        // Without an aimed tile (old hotkeys) it lands on the caster.
        assert_eq!(cast(None), Ok(SpellTarget::Position(Position::new(100, 100, 7))));
    }

    #[test]
    fn aim_is_ignored_by_other_spells() {
        let world = world();
        let aim = Some(Position::new(103, 98, 7));
        assert_eq!(
            resolve_target(&world, 1, &SpellData::default(), &mut None, aim),
            Ok(SpellTarget::Position(Position::new(100, 100, 7)))
        );
        let wave = SpellData { need_direction: true, ..SpellData::default() };
        assert_eq!(
            resolve_target(&world, 1, &wave, &mut None, aim),
            Ok(SpellTarget::Position(Position::new(101, 100, 7)))
        );
    }

    #[test]
    fn wave_turns_to_the_target_when_the_player_chose_so() {
        let mut world = world();
        world.creatures.get_mut(&1).unwrap().attack_target = Some(2);
        world.creatures.get_mut(&2).unwrap().position = Position::new(101, 97, 7);
        let wave = SpellData { spell_id: 7, need_direction: true, ..SpellData::default() };
        let front = |world: &GameWorld| resolve_target(world, 1, &wave, &mut None, None);
        assert_eq!(front(&world), Ok(SpellTarget::Position(Position::new(101, 100, 7))));
        world.players.get_mut(&1).unwrap().spells_aimed_at_target.insert(7);
        assert_eq!(front(&world), Ok(SpellTarget::Position(Position::new(100, 99, 7))));
    }

    #[test]
    fn targeted_spell_needs_a_reachable_target() {
        let mut world = world();
        let strike = SpellData { need_target: true, range: Some(3), ..SpellData::default() };
        let cast = |world: &GameWorld| resolve_target(world, 1, &strike, &mut None, None);
        assert_eq!(cast(&world), Err(Puff("You can only use it on creatures.")));
        world.creatures.get_mut(&1).unwrap().attack_target = Some(2);
        assert_eq!(cast(&world), Err(Puff("Creature is not reachable.")));
        world.creatures.get_mut(&2).unwrap().position = Position::new(103, 100, 7);
        assert_eq!(cast(&world), Ok(SpellTarget::Creature(2)));
    }

    #[test]
    fn healing_a_friend_uses_the_name_parameter() {
        let world = world();
        let sio = SpellData {
            need_target: true,
            has_params: true,
            aggressive: false,
            allow_on_self: false,
            ..SpellData::default()
        };
        let cast = |name: &str| {
            let mut param = Some(name.to_string());
            resolve_target(&world, 1, &sio, &mut param, None).map(|target| (target, param))
        };
        assert_eq!(cast("p2"), Ok((SpellTarget::Creature(2), Some("P2".into()))));
        assert_eq!(cast("p1"), Err(Message(NOT_POSSIBLE)), "nao vale em si mesmo");
        assert_eq!(cast("ninguem"), Err(UnknownName(NOT_ONLINE)));
        assert_eq!(cast("p~"), Err(UnknownName("Player name is ambiguous.")));
        assert_eq!(cast("p2~").map(|(target, _)| target), Ok(SpellTarget::Creature(2)));
    }

    #[test]
    fn refusals_follow_the_order_of_the_server() {
        let mut world = world();
        let spell = SpellData {
            spell_id: 5,
            level: 20,
            magic_level: 3,
            mana: 50,
            soul: 1,
            group: 1,
            vocations: vec!["Druid".into()],
            aggressive: false,
            ..SpellData::default()
        };
        let refusal = |world: &GameWorld| match check(world, 1, &spell) {
            Err(Puff(text)) => text,
            other => panic!("{other:?}"),
        };
        let of = |world: &mut GameWorld, change: &dyn Fn(&mut Player)| {
            change(world.players.get_mut(&1).unwrap());
        };
        assert_eq!(refusal(&world), "You do not have enough level.");
        of(&mut world, &|player| player.level = 20);
        assert_eq!(refusal(&world), "You do not have enough magic level.");
        of(&mut world, &|player| player.magic_level = 3);
        assert_eq!(refusal(&world), "You do not have enough mana.");
        of(&mut world, &|player| (player.mana, player.soul) = (50, 0));
        assert_eq!(refusal(&world), "You do not have enough soul.");
        of(&mut world, &|player| player.soul = 1);
        of(&mut world, &|player| player.vocation = crate::enums::creature::VocationType::Druid);
        assert_eq!(check(&world, 1, &spell), Ok(()));
        of(&mut world, &|player| {
            player.spell_group_cooldowns.insert(1, 100);
        });
        assert_eq!(refusal(&world), EXHAUSTED);
    }

    #[test]
    fn a_cast_costs_mana_soul_and_time() {
        let mut world = world();
        for creature in world.creatures.values_mut() {
            (creature.mana, creature.mana_max) = (100, 100);
        }
        let player = world.players.get_mut(&1).unwrap();
        (player.mana, player.mana_max, player.soul) = (100, 100, 10);
        let spell = SpellData {
            spell_id: 5,
            mana: 30,
            soul: 2,
            group: 2,
            cooldown: 1000,
            group_cooldown: 2000,
            aggressive: false,
            ..SpellData::default()
        };
        pay(&mut world, 1, &spell);
        let player = &world.players[&1];
        assert_eq!((player.mana, player.soul), (70, 8));
        assert_eq!(player.spell_cooldowns.get(&5), Some(&20));
        assert_eq!(player.spell_group_cooldowns.get(&2), Some(&40));
        assert!(exhausted(player, &spell, 30), "o grupo ainda espera");
        assert!(!exhausted(player, &spell, 40));
    }

    // ── Lua combat → world ─────────────────────────────────────────────────

    /// Player 1 at (100,100) facing east; monsters 10, 11 and 12 on the tiles
    /// (101,100), (103,100) and (100,103), all with 1000 HP.
    fn battlefield() -> GameWorld {
        let mut world = GameWorld::default();
        for (id, x, y) in [(1, 100, 100), (10, 101, 100), (11, 103, 100), (12, 100, 103)] {
            let kind = if id == 1 { CreatureType::Player } else { CreatureType::Monster };
            let mut creature = Creature::new(id, format!("C{id}"), kind);
            creature.position = Position::new(x, y, 7);
            creature.direction = Direction::East;
            creature.health = 1000;
            creature.health_max = 1000;
            creature.mana_max = 100;
            world.add_creature(creature);
            let mut tile = crate::world::tile::Tile::new(Position::new(x, y, 7));
            tile.creatures.push(id);
            world.map.write().set_tile(tile);
        }
        for id in [10, 11, 12] {
            let monster = crate::creatures::monster::monster::Monster::new(id, "Rat".into());
            world.monsters.insert(id, monster);
        }
        let mut player = Player::new(1, 1);
        player.level = 100;
        player.magic_level = 50;
        world.players.insert(1, player);
        world
    }

    /// Run `script` with `caster` and `var` defined and land what it queued.
    fn run(world: &mut GameWorld, target: SpellTarget, script: &str) {
        let lua = crate::lua::environment::create_lua_state().unwrap();
        world.lua = Some(crate::game::game::SendLua(lua.clone()));
        crate::lua::world_bridge::set_world(world);
        lua.globals()
            .set("caster", lua.create_userdata(crate::lua::refs::LuaPlayerRef(1)).unwrap())
            .unwrap();
        lua.globals().set("var", create_variant(&lua, &target, None).unwrap()).unwrap();
        let result = lua.load(script).exec();
        crate::lua::world_bridge::clear_world();
        result.unwrap();
        cast::process_script_casts(world);
        // The jumps of a chain land one after the other.
        world.tick_count += 100;
        cast::process_script_casts(world);
    }

    /// Health lost, without the 10% that a critical hit adds: everyone has 5%
    /// of chance of one.
    fn lost(world: &GameWorld, id: CreatureId) -> i32 {
        (1000 - world.creatures[&id].health) / 100 * 100
    }

    /// The 4% of the fire stance on a hit of 100, critical (10%) or not.
    fn took_fire(world: &GameWorld, id: CreatureId) -> bool {
        matches!(1000 - world.creatures[&id].health, 104 | 113..=115)
    }

    const FIRE: &str = "local combat = Combat()
        combat:setParameter(COMBAT_PARAM_TYPE, COMBAT_FIREDAMAGE)
        function onGetFormulaValues() return -100, -100 end
        combat:setCallback(CALLBACK_PARAM_LEVELMAGICVALUE, 'onGetFormulaValues')\n";

    #[test]
    fn script_damage_takes_health_from_the_target_only() {
        let mut world = battlefield();
        run(
            &mut world,
            SpellTarget::Creature(10),
            &format!("{FIRE} assert(combat:execute(caster, var))"),
        );
        assert_eq!([lost(&world, 10), lost(&world, 11), lost(&world, 1)], [100, 0, 0]);
    }

    #[test]
    fn combat_keeps_the_callback_it_was_given() {
        // Every spell file redefines the same global after registering its own.
        let mut world = battlefield();
        run(
            &mut world,
            SpellTarget::Creature(10),
            &format!(
                "{FIRE} function onGetFormulaValues() return -900, -900 end
                 combat:execute(caster, var)"
            ),
        );
        assert_eq!(lost(&world, 10), 100);
    }

    #[test]
    fn beam_follows_the_direction_of_the_variant() {
        let mut world = battlefield();
        // 3 tiles forward, starting at the tile in front of the caster.
        run(
            &mut world,
            SpellTarget::Position(Position::new(101, 100, 7)),
            &format!(
                "{FIRE} combat:setArea(createCombatArea({{{{1}}, {{1}}, {{3}}}}))
                 combat:execute(caster, var)"
            ),
        );
        assert_eq!([lost(&world, 10), lost(&world, 11), lost(&world, 12)], [100, 100, 0]);
    }

    #[test]
    fn aimed_area_is_centred_on_the_clicked_tile() {
        let mut world = battlefield();
        run(
            &mut world,
            SpellTarget::Position(Position::new(100, 102, 7)),
            &format!(
                "{FIRE} combat:setArea(createCombatArea({{{{0,1,0}}, {{1,3,1}}, {{0,1,0}}}}))
                 combat:execute(caster, var)"
            ),
        );
        assert_eq!([lost(&world, 10), lost(&world, 12)], [0, 100]);
    }

    #[test]
    fn demotion_on_login_keeps_the_base_vocation() {
        // What login.lua does with a promoted player without premium time.
        crate::io::xml::load_vocations_for_tests();
        let mut world = battlefield();
        let here = SpellTarget::Position(Position::new(100, 100, 7));
        run(
            &mut world,
            here,
            "caster:setVocation(8)
             result = caster:setVocation(caster:getVocation():getDemotion())",
        );
        assert_eq!(world.players[&1].vocation as u16, 4);
    }

    #[test]
    fn chain_jumps_to_the_closest_creature_each_time() {
        let mut world = battlefield();
        let chain = |targets: i32, distance: i32| {
            format!(
                "{FIRE} function getChainValue() return {targets}, {distance}, false end
                 combat:setCallback(CALLBACK_PARAM_CHAINVALUE, 'getChainValue')
                 result = combat:execute(caster, var)"
            )
        };
        let here = SpellTarget::Position(Position::new(100, 100, 7));
        // Starting at the caster it takes one more than it says, as in C++.
        run(&mut world, here.clone(), &chain(1, 3));
        assert_eq!([lost(&world, 10), lost(&world, 11), lost(&world, 12)], [100, 100, 0]);
        // From monster 11 the last one is 3 tiles away, inside the range.
        run(&mut world, here.clone(), &chain(7, 3));
        assert_eq!([lost(&world, 10), lost(&world, 11), lost(&world, 12)], [200, 200, 100]);
        // Jumps of 1 tile only reach the first one.
        run(&mut world, here, &chain(7, 1));
        assert_eq!([lost(&world, 10), lost(&world, 11), lost(&world, 1)], [300, 200, 0]);
    }

    #[test]
    fn fire_stance_converts_the_next_spell() {
        use crate::creatures::player::stance::Stance;
        use crate::enums::creature::VocationType;
        let mut world = battlefield();
        let player = world.players.get_mut(&1).unwrap();
        player.vocation = VocationType::Sorcerer;
        assert!(player.set_elemental_stance(Stance::MasterOfFlames));
        let script = |kind: &str| {
            format!("{FIRE} combat:setParameter(COMBAT_PARAM_TYPE, {kind}); combat:execute(caster, var)")
        };
        run(&mut world, SpellTarget::Creature(10), &script("COMBAT_FIREDAMAGE"));
        assert!(took_fire(&world, 10));
        // The ice spell becomes fire and gets the same 4%.
        run(&mut world, SpellTarget::Creature(11), &script("COMBAT_ICEDAMAGE"));
        assert!(took_fire(&world, 11));
        run(&mut world, SpellTarget::Creature(12), &script("COMBAT_ICEDAMAGE"));
        assert!(!took_fire(&world, 12), "a conversao vale so para uma magia");
    }

    #[test]
    fn healing_reaches_the_caster_and_stops_at_the_maximum() {
        let mut world = battlefield();
        world.creatures.get_mut(&1).unwrap().health = 950;
        run(
            &mut world,
            SpellTarget::Creature(1),
            &format!(
                "{FIRE} function onGetFormulaValues() return 100, 100 end
                 combat:setCallback(CALLBACK_PARAM_LEVELMAGICVALUE, 'onGetFormulaValues')
                 combat:setParameter(COMBAT_PARAM_TYPE, COMBAT_HEALING)
                 combat:setParameter(COMBAT_PARAM_AGGRESSIVE, false)
                 combat:execute(caster, var)"
            ),
        );
        assert_eq!(world.creatures[&1].health, 1000);
        assert_eq!(world.players[&1].health, 1000);
    }

    #[test]
    fn stance_api_is_kept_for_the_next_login() {
        use crate::game::kv_store::{get, KvValue};
        let mut world = battlefield();
        let player = world.players.get_mut(&1).unwrap();
        player.id = 987_654;
        player.vocation = crate::enums::creature::VocationType::Knight;
        run(
            &mut world,
            SpellTarget::Creature(1),
            "assert(caster:getStance() == STANCE_NONE)
             assert(caster:setStance(STANCE_BLOOD_RAGE))
             assert(caster:getStance() == STANCE_BLOOD_RAGE)
             assert(not caster:setElementalStance(STANCE_MASTER_OF_FLAMES))
             assert(caster:getSpellAimPosition() == nil)
             assert(caster:upgradeSpellsWOD('Magic Shield') >= 0)
             assert(caster:kv():scoped('stance'):get('primary') == STANCE_BLOOD_RAGE)",
        );
        assert_eq!(get("player.987654.stance.primary"), Some(KvValue::Int(2)));
    }

}
