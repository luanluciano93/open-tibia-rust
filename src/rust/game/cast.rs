//! A cast landing on the map: who it reaches and what it leaves there.
//!
//! Maps to C++ `Combat::doCombat`, `CombatFunc`, `combatTileEffects`,
//! `getCombatDamage` and `doCombatChain` (`creatures/combat/combat.cpp`).
//! Player spells, runes, monster spells and the combat functions of the scripts
//! all describe themselves as a [`Cast`]; [`crate::game::hit`] deals each hit.
//!
//! A script never lands its own cast: hits run other scripts, which need the
//! world too. It queues the cast, and [`process_script_casts`] lands it as soon
//! as the script returns.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use mlua::prelude::*;

use crate::combat::area::CombatArea;
use crate::combat::normal_random;
use crate::creatures::player::combat_state::now_ms;
use crate::creatures::player::wheel::{WheelOnThink, WheelRevelationPerk, WheelSpellBoostType};
use crate::creatures::player::Player;
use crate::enums::combat::{CombatOrigin, CombatType};
use crate::game::combat_validation::{
    can_do_combat_creature, can_do_combat_tile, enter_fight, player_behind,
};
use crate::game::condition_system::{Condition, ConditionType};
use crate::game::game::{GameWorld, WorldToPlayerMessage};
use crate::game::hit::{self, Hit, NOBODY};
use crate::game::spell_registry::{self, SpellData};
use crate::game::{magic_field, weapon_attack};
use crate::items::item_script::AugmentKind;
use crate::lua::event_dispatch::make_player_ref_pub;
use crate::network::output::OutputMessage;
use crate::server::protocol::protocolgame::send;
use crate::server::protocol::protocolgame::view_context::WorldType;
use crate::utils::definitions::{CreatureId, Position};

pub const EFFECT_POFF: u16 = 3;
/// Distance effect chosen by the weapon in the hands.
const MESSAGE_FAILURE: u8 = 21;
const SHOT_BY_WEAPON: u16 = 254;

/// How the value of a cast is found.
#[derive(Debug, Clone, Default)]
pub enum Formula {
    #[default]
    None,
    /// `COMBAT_FORMULA_DAMAGE`: the same for every caster.
    Range(i32, i32),
    /// Rolled by the script that asked for the hit.
    Given(i32),
    /// `COMBAT_FORMULA_LEVELMAGIC`.
    LevelMagic(Factors),
    /// `COMBAT_FORMULA_SKILL`.
    Skill(Factors),
    /// `CALLBACK_PARAM_LEVELMAGICVALUE`.
    LevelMagicScript(LuaFunction),
    /// `CALLBACK_PARAM_SKILLVALUE`.
    SkillScript(LuaFunction),
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Factors {
    pub min_a: f64,
    pub min_b: f64,
    pub max_a: f64,
    pub max_b: f64,
}

/// Jumps from target to target.
#[derive(Debug, Clone)]
pub enum Chain {
    Fixed(ChainLimits),
    /// `CALLBACK_PARAM_CHAINVALUE`.
    Script(LuaFunction),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ChainLimits {
    pub targets: u8,
    pub distance: u8,
    /// Go back to an earlier target when the last one has no neighbour left.
    pub backtracking: bool,
}

/// C++ `CombatParams` and the formula of a `Combat`.
#[derive(Debug, Clone)]
pub struct CombatSpec {
    pub kind: CombatType,
    pub origin: CombatOrigin,
    pub formula: Formula,
    pub effect: u16,
    pub distance_effect: u16,
    pub chain_effect: u16,
    pub cast_sound: u16,
    pub impact_sound: u16,
    pub blocked_by_armor: bool,
    pub blocked_by_shield: bool,
    pub aggressive: bool,
    pub use_charges: bool,
    /// Only the caster on its own tile and the top creature on the others.
    pub top_most: bool,
    /// Item left on each tile.
    pub item_id: u16,
    pub dispel: Option<ConditionType>,
    pub conditions: Vec<Condition>,
    pub area: Option<CombatArea>,
    pub chain: Option<Chain>,
    /// `CALLBACK_PARAM_CHAINPICKER`: whether a creature may be the next one.
    pub chain_picker: Option<LuaFunction>,
    pub on_target: Option<LuaFunction>,
    pub on_tile: Option<LuaFunction>,
}

impl Default for CombatSpec {
    fn default() -> Self {
        Self {
            kind: CombatType::None,
            origin: CombatOrigin::Spell,
            formula: Formula::None,
            effect: 0,
            distance_effect: 0,
            chain_effect: 0,
            cast_sound: 0,
            impact_sound: 0,
            blocked_by_armor: false,
            blocked_by_shield: false,
            aggressive: true,
            use_charges: false,
            top_most: false,
            item_id: 0,
            dispel: None,
            conditions: Vec::new(),
            area: None,
            chain: None,
            chain_picker: None,
            on_target: None,
            on_tile: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Aim {
    Creature(CreatureId),
    Position(Position),
}

/// One jump of a chain.
#[derive(Debug, Clone, Copy)]
struct Hop {
    from: Position,
    /// Groups of targets of the whole chain, which share the leech.
    affected: usize,
}

#[derive(Debug, Clone)]
pub struct Cast {
    /// [`NOBODY`] for casts without a caster.
    pub caster: CreatureId,
    pub aim: Aim,
    pub spec: Rc<CombatSpec>,
    /// Names of the spell, which decide the bonuses it gets.
    pub instant_spell: String,
    pub rune_spell: String,
    /// Where the caster was when it cast.
    from: Option<Position>,
    /// Damage range of the monster spell being cast.
    monster_range: Option<(i32, i32)>,
    hop: Option<Hop>,
}

impl Cast {
    pub fn new(world: &GameWorld, caster: CreatureId, aim: Aim, spec: Rc<CombatSpec>) -> Self {
        Self {
            caster,
            aim,
            spec,
            instant_spell: String::new(),
            rune_spell: String::new(),
            from: world.creatures.get(&caster).map(|creature| creature.position),
            monster_range: world.monsters.get(&caster).and_then(|monster| monster.combat_range()),
            hop: None,
        }
    }

    pub fn named(mut self, instant_spell: String, rune_spell: String) -> Self {
        self.instant_spell = instant_spell;
        self.rune_spell = rune_spell;
        self
    }

    fn may_reach(&self, world: &GameWorld, target: CreatureId) -> bool {
        !self.spec.aggressive
            || (self.caster != target
                && can_do_combat_creature(world, self.caster, target, true).is_ok())
    }
}

// ── Queue ────────────────────────────────────────────────────────────────────

struct Queued {
    due_tick: u64,
    cast: Cast,
}

thread_local! {
    /// Scripts only run on the game thread, so the queue belongs to it.
    static QUEUE: RefCell<Vec<Queued>> = const { RefCell::new(Vec::new()) };
}

fn push(due_tick: u64, cast: Cast) {
    QUEUE.with(|queue| queue.borrow_mut().push(Queued { due_tick, cast }));
}

/// Queue a cast from a script, or its jumps when it is a chain. Returns whether
/// it found somebody to jump to.
pub fn queue(world: &GameWorld, cast: Cast) -> bool {
    if cast.spec.chain.is_none() || cast.caster == NOBODY {
        push(world.tick_count, cast);
        return true;
    }
    let target = match cast.aim {
        Aim::Creature(id) => id,
        Aim::Position(_) => cast.caster,
    };
    queue_chain(world, &cast, target, false)
}

/// Queue the jumps of a chain that starts at `target`
/// (C++ `Combat::doCombatChain`).
pub fn queue_chain(world: &GameWorld, cast: &Cast, target: CreatureId, skip_first: bool) -> bool {
    let groups = chain_targets(world, cast, target);
    let affected = groups.len();
    if affected == 0 {
        return false;
    }
    let delay = crate::config::get_unsigned("combatChainDelay").max(50) / 50;
    for (index, (from, targets)) in groups.into_iter().skip(usize::from(skip_first)).enumerate() {
        for target in targets {
            let mut jump = cast.clone();
            jump.aim = Aim::Creature(target);
            jump.hop = Some(Hop { from, affected });
            push(world.tick_count + index as u64 * delay, jump);
        }
    }
    true
}

/// Land the casts the scripts queued, and the ones those casts cause.
pub fn process_script_casts(world: &mut GameWorld) {
    land_queue(world);
    crate::game::death::process_script_deaths(world);
}

fn land_queue(world: &mut GameWorld) {
    /// A script that casts again from its own callback has to stop somewhere.
    const MAX_ROUNDS: usize = 16;
    for _ in 0..MAX_ROUNDS {
        let now = world.tick_count;
        let due = QUEUE.with(|queue| {
            let mut queue = queue.borrow_mut();
            let (due, later) = std::mem::take(&mut *queue)
                .into_iter()
                .partition::<Vec<_>, _>(|queued| queued.due_tick <= now);
            *queue = later;
            due
        });
        if due.is_empty() {
            return;
        }
        for queued in due {
            land(world, queued.cast);
        }
    }
    tracing::error!("combat callbacks keep casting: the rest waits for the next tick");
}

// ── Landing ──────────────────────────────────────────────────────────────────

pub fn land(world: &mut GameWorld, cast: Cast) {
    if cast.caster != NOBODY && !world.creatures.contains_key(&cast.caster) {
        return;
    }
    match (cast.aim, cast.hop) {
        (Aim::Creature(target), Some(hop)) => land_hop(world, &cast, target, hop),
        (Aim::Creature(target), None) => land_on_creature(world, &cast, target),
        (Aim::Position(position), _) => land_on_area(world, &cast, position),
    }
}

/// C++ `Combat::doCombatHealth` / `doCombatDefault` on one creature.
fn land_on_creature(world: &mut GameWorld, cast: &Cast, target: CreatureId) {
    let Some(position) = position_of(world, target) else {
        return;
    };
    let spec = &cast.spec;
    let may_reach = cast.may_reach(world, target);

    if spec.kind == CombatType::None {
        if may_reach {
            let hit = roll(world, cast, Some(target));
            hit::deliver(world, cast.caster, target, hit);
            tile_effects(world, cast, position);
            call_on_target(world, cast, target);
            distance_effect(world, cast, position);
            play_sound(world, cast, position);
        }
        return;
    }

    if cast.caster != NOBODY && (cast.caster == target || may_reach) {
        hit::show_effect_of(world, position, spec.effect, cast.caster);
    }
    let heals_monster = spec.kind == CombatType::Healing && world.monsters.contains_key(&target);
    if !may_reach || (heals_monster && target != cast.caster) {
        return;
    }
    distance_effect(world, cast, position);
    let hit = roll(world, cast, Some(target));
    hit::strike(world, cast.caster, target, hit);
    call_on_target(world, cast, target);
    play_sound(world, cast, position);
}

/// One jump of a chain: no critical and no effect but the one of the chain.
fn land_hop(world: &mut GameWorld, cast: &Cast, target: CreatureId, hop: Hop) {
    let Some(position) = position_of(world, target) else {
        return;
    };
    chain_effect(world, hop.from, position, cast.spec.chain_effect);
    let mut hit = roll(world, cast, Some(target));
    hit.affected = hop.affected;
    hit::deliver(world, cast.caster, target, hit);
    call_on_target(world, cast, target);
}

/// C++ `Combat::CombatFunc`.
fn land_on_area(world: &mut GameWorld, cast: &Cast, aim: Position) {
    let spec = &cast.spec;
    let center = position_of(world, cast.caster).unwrap_or(aim);
    let tiles = match &spec.area {
        Some(area) => area.tiles(&world.map.read(), center, aim),
        None => vec![aim],
    };
    if hidden_under_others(world, cast, &tiles) {
        return;
    }

    let caster = cast.caster;
    let open: Vec<(Position, Vec<CreatureId>)> = tiles
        .into_iter()
        .filter(|&tile| can_do_combat_tile(world, caster, tile, spec.aggressive).is_ok())
        .map(|tile| (tile, targets_on(world, cast, tile)))
        .collect();
    let targets: Vec<CreatureId> = open.iter().flat_map(|(_, ids)| ids).copied().collect();

    let mut hit = roll(world, cast, None);
    hit.affected = targets.len().max(1);
    let mut hits = hit::with_extensions(world, caster, &targets, hit).into_iter();
    let mut beam = BeamMastery::of(world, cast);
    for (tile, ids) in open {
        for (target, mut hit) in hits.by_ref().take(ids.len()) {
            // Whoever died or left by an earlier hit is not there any more.
            if position_of(world, target) != Some(tile) {
                continue;
            }
            beam.reach(world, caster, &mut hit);
            hit::deliver(world, caster, target, hit);
            call_on_target(world, cast, target);
        }
        tile_effects(world, cast, tile);
    }
    distance_effect(world, cast, aim);
    play_sound(world, cast, aim);
}

/// In a world without PvP a player cannot hide below others to hit an area.
fn hidden_under_others(world: &GameWorld, cast: &Cast, tiles: &[Position]) -> bool {
    let Some(here) = cast.from.filter(|here| tiles.contains(here)) else {
        return false;
    };
    if WorldType::from_config() != WorldType::NoPvp || !world.players.contains_key(&cast.caster) {
        return false;
    }
    let first = creatures_on(world, here).first().copied();
    if first.is_none() || first == Some(cast.caster) {
        return false;
    }
    world.send_to_player(
        cast.caster,
        WorldToPlayerMessage::TextMessage {
            text: "Sorry, not possible.".into(),
            message_type: MESSAGE_FAILURE,
        },
    );
    hit::show_effect(world, here, EFFECT_POFF);
    true
}

/// Creatures of a tile from the bottom to the top of the pile.
fn creatures_on(world: &GameWorld, tile: Position) -> Vec<CreatureId> {
    world.positions.get(&(tile.x, tile.y, tile.z)).map_or_else(Vec::new, |ids| ids.to_vec())
}

fn targets_on(world: &GameWorld, cast: &Cast, tile: Position) -> Vec<CreatureId> {
    let mut creatures = creatures_on(world, tile);
    creatures.reverse();
    if cast.spec.top_most {
        let chosen = if position_of(world, cast.caster) == Some(tile) {
            Some(cast.caster)
        } else {
            creatures.first().copied()
        };
        creatures.retain(|id| Some(*id) == chosen);
    }
    creatures.retain(|id| cast.may_reach(world, *id));
    creatures
}

fn position_of(world: &GameWorld, id: CreatureId) -> Option<Position> {
    world.creatures.get(&id).map(|creature| creature.position)
}

/// Each of the first targets of a beam makes the next ones suffer more and
/// brings every spell back sooner.
struct BeamMastery {
    left: u8,
    step: i32,
    multiplier: i32,
}

impl BeamMastery {
    fn of(world: &GameWorld, cast: &Cast) -> Self {
        const SPELLS: [&str; 3] = ["Energy Beam", "Great Death Beam", "Great Energy Beam"];
        let stage = world
            .players
            .get(&cast.caster)
            .filter(|_| SPELLS.contains(&cast.instant_spell.as_str()))
            .filter(|player| player.wheel.stage(WheelRevelationPerk::BeamMastery) > 0);
        Self {
            left: if stage.is_some() { 3 } else { 0 },
            step: stage.map_or(0, |player| player.wheel.check_beam_mastery_damage()),
            multiplier: 0,
        }
    }

    fn reach(&mut self, world: &mut GameWorld, caster: CreatureId, hit: &mut Hit) {
        if self.left > 0 {
            self.left -= 1;
            self.multiplier += self.step;
            world.reduce_spell_cooldowns(caster, 1000);
        }
        hit.damage_multiplier += self.multiplier;
    }
}

// ── What a tile gets ─────────────────────────────────────────────────────────

/// C++ `Combat::combatTileEffects`.
fn tile_effects(world: &mut GameWorld, cast: &Cast, tile: Position) {
    if cast.spec.item_id != 0 {
        create_item(world, cast.caster, tile, cast.spec.item_id);
    }
    if let (Some(function), Some(lua)) = (&cast.spec.on_tile, lua_of(world)) {
        let position =
            crate::lua::functions::position_functions::make_position_table(&lua, tile);
        report(position.and_then(|position| {
            function.call::<()>((creature_arg(&lua, cast.caster), position))
        }));
    }
    hit::show_effect_of(world, tile, cast.spec.effect, cast.caster);
}

/// The fields a spell makes hurt with a guilty owner, or nobody where players
/// do not fight each other.
fn create_item(world: &mut GameWorld, caster: CreatureId, tile: Position, item_id: u16) {
    /// Persistent, against players and harmless to them.
    const FIELDS: [[u16; 3]; 5] = [
        [2123, 2118, 2131],
        [2121, 105, 2134],
        [2126, 2122, 2135],
        [2129, 2128, 10181],
        [3635, 2130, 10182],
    ];
    const SMALLER_FIRES: [[u16; 2]; 2] = [[2124, 2119], [2125, 2120]];
    let mut item_id = item_id;
    if let Some([_, smaller]) = SMALLER_FIRES.iter().find(|[lasting, _]| *lasting == item_id) {
        item_id = *smaller;
    }
    if let Some(&[_, harmful, safe]) = FIELDS.iter().find(|ids| ids[..2].contains(&item_id)) {
        item_id = harmful;
        if let Some(player) = player_behind(world, caster) {
            let peaceful = WorldType::from_config() == WorldType::NoPvp
                || world.map.read().get_tile(&tile).is_some_and(|tile| tile.flags.no_pvp_zone);
            if peaceful {
                item_id = safe;
            } else {
                enter_fight(world, player, false);
            }
        }
    }
    if world.drop_created_item(tile, item_id) {
        magic_field::placed(world, tile, caster);
    }
}

// ── What everybody sees ──────────────────────────────────────────────────────

/// Shot from where the caster was (C++ `Combat::postCombatEffects`).
fn distance_effect(world: &GameWorld, cast: &Cast, to: Position) {
    if let Some(from) = cast.from {
        show_shot(world, cast.caster, from, to, cast.spec.distance_effect);
    }
}

pub fn show_shot(world: &GameWorld, caster: CreatureId, from: Position, to: Position, effect: u16) {
    let effect = match effect {
        SHOT_BY_WEAPON => world.players.get(&caster).map_or(0, weapon_attack::shot_of),
        effect => effect,
    };
    if effect != 0 {
        world.broadcast_in_range(
            &from,
            9,
            7,
            WorldToPlayerMessage::DistanceShoot { from, to, effect_type: effect, actor: caster },
        );
    }
}

fn chain_effect(world: &GameWorld, from: Position, to: Position, effect: u16) {
    if effect == 0 {
        return;
    }
    let path = crate::world::pathfinding::find_path(
        from,
        to,
        &world.map.read(),
        &crate::world::pathfinding::PathConfig::default(),
    );
    let mut position = from;
    for direction in path.unwrap_or_default() {
        position = position + direction;
        if position == to {
            break;
        }
        hit::show_effect(world, position, effect);
    }
    hit::show_effect(world, to, effect);
}

fn play_sound(world: &GameWorld, cast: &Cast, position: Position) {
    play_sounds(world, cast.caster, position, cast.spec.cast_sound, cast.spec.impact_sound);
}

/// C++ `Game::sendDoubleSoundEffect`: each player hears where it comes from.
pub fn play_sounds(
    world: &GameWorld,
    actor: CreatureId,
    position: Position,
    main: u16,
    secondary: u16,
) {
    const GLOBAL: u8 = 0;
    const OWN: u8 = 1;
    const OTHERS: u8 = 2;
    const CREATURES: u8 = 3;
    const MAIN_EFFECT: u8 = 0x06;
    if main == 0 && secondary == 0 {
        return;
    }
    let source = match actor {
        NOBODY => GLOBAL,
        id if world.players.contains_key(&id) => OTHERS,
        id if world.monsters.contains_key(&id) => CREATURES,
        _ => GLOBAL,
    };
    for listener in world.spatial.get_in_range(&position, 9, 7) {
        if !world.player_senders.contains_key(&listener) {
            continue;
        }
        let source = if listener == actor { OWN } else { source };
        let mut packet = OutputMessage::new();
        if secondary == 0 {
            send::send_single_sound_effect(&mut packet, &position, MAIN_EFFECT, source, main);
        } else {
            send::send_double_sound_effect(&mut packet, &position, source, main, source, secondary);
        }
        world.send_to_player(
            listener,
            WorldToPlayerMessage::RawMessage { data: packet.to_raw() },
        );
    }
}

// ── Scripts ──────────────────────────────────────────────────────────────────

fn lua_of(world: &GameWorld) -> Option<Lua> {
    world.lua.as_ref().map(|lua| lua.0.clone())
}

fn creature_arg(lua: &Lua, id: CreatureId) -> LuaValue {
    crate::lua::creature_events::creature_value(lua, (id != NOBODY).then_some(id))
}

fn report(result: LuaResult<()>) {
    if let Err(e) = result {
        tracing::error!("combat callback Lua error: {e:?}");
    }
}

fn call_on_target(world: &mut GameWorld, cast: &Cast, target: CreatureId) {
    if let (Some(function), Some(lua)) = (&cast.spec.on_target, lua_of(world)) {
        let args = (creature_arg(&lua, cast.caster), creature_arg(&lua, target));
        report(function.call::<()>(args));
    }
}

// ── Value ────────────────────────────────────────────────────────────────────

/// Value of a cast with the bonuses of the spell (C++ `getCombatDamage`).
fn roll(world: &mut GameWorld, cast: &Cast, target: Option<CreatureId>) -> Hit {
    let spec = &cast.spec;
    let mut hit = Hit {
        primary_type: spec.kind,
        origin: spec.origin,
        affected: 1,
        instant_spell: cast.instant_spell.clone(),
        rune_spell: cast.rune_spell.clone(),
        blocked_by_armor: spec.blocked_by_armor,
        blocked_by_shield: spec.blocked_by_shield,
        aggressive: spec.aggressive,
        conditions: spec.conditions.clone(),
        dispel: spec.dispel,
        ..Hit::default()
    };
    if spec.kind == CombatType::None {
        return hit;
    }
    let is_player = world.players.contains_key(&cast.caster);
    let spell = spell_of(cast);
    let spell = spell.as_deref();
    if let (true, Some(spell)) = (is_player, spell) {
        spell_bonuses(world, cast.caster, spell, &mut hit);
    }

    if let Formula::Range(min, max) = spec.formula {
        set_value(&mut hit, normal_random(min, max));
    } else if let Formula::Given(value) = spec.formula {
        set_value(&mut hit, value);
        let instant = spell.filter(|_| !hit.instant_spell.is_empty());
        if let (Some(player), Some(spell)) = (world.players.get(&cast.caster), instant) {
            augments(player, spell, &mut hit);
        }
    } else {
        if let Some((min, max)) = cast.monster_range {
            set_value(&mut hit, normal_random(min, max));
        } else if is_player {
            player_value(world, cast, spell, target, &mut hit);
        }
        if let Some(player) = world.players.get(&cast.caster) {
            spend_harmony(player, &mut hit);
            if let Some(spell) = spell.filter(|_| !hit.instant_spell.is_empty()) {
                augments(player, spell, &mut hit);
            }
        }
    }
    if is_player && hit.origin == CombatOrigin::Spell {
        elemental_stance(world, cast.caster, &mut hit);
    }
    hit
}

/// Scripts return damage as a negative number and healing as a positive one.
fn set_value(hit: &mut Hit, value: i32) {
    hit.gives_mana = hit.primary_type == CombatType::ManaDrain && value > 0;
    hit.primary = if hit.primary_type == CombatType::Healing || hit.gives_mana {
        value.max(0)
    } else {
        value.min(0).saturating_neg()
    };
}

fn spell_of(cast: &Cast) -> Option<Arc<SpellData>> {
    if cast.instant_spell.is_empty() {
        spell_registry::find_rune_by_name(&cast.rune_spell)
    } else {
        spell_registry::find_spell_by_name(&cast.instant_spell)
    }
}

/// C++ `PlayerWheel::getCombatDataSpell`.
fn spell_bonuses(world: &mut GameWorld, caster: CreatureId, spell: &SpellData, hit: &mut Hit) {
    use WheelSpellBoostType as Boost;
    let Some(player) = world.players.get_mut(&caster) else {
        return;
    };
    let now = now_ms();
    let name = spell.name.as_str();
    hit.offensive_rune = !hit.rune_spell.is_empty() && spell.is_attack();
    hit.damage_multiplier += player.wheel.check_focus_mastery_damage(now);
    if matches!(name, "Nature's Embrace" | "Heal Friend") && player.wheel.instant("Healing Link") {
        hit.healing_link += 25;
    }
    if player.wheel.instant("Sanctuary")
        && spends_harmony(name)
        && player.combat.sanctuary_until_ms < now
    {
        player.combat.sanctuary_until_ms = now + 5_000;
        player.combat.sanctuary = 1.0 + f32::from(player.combat.harmony) * 2.0 / 100.0;
    }
    if spell.secondary_group == spell_registry::GROUP_FOCUS && player.wheel.instant("Focus Mastery") {
        player.wheel.set_on_think_timer(WheelOnThink::FocusMastery as usize, now + 12_000);
    }
    let boost = |kind: Boost| {
        player.wheel.spell_grade_boost(name, kind) + player.wheel.get_spell_bonus(name, kind)
    };
    hit.critical_damage += boost(Boost::CriticalDamage) * 100;
    hit.critical_chance += boost(Boost::CriticalChance);
    hit.damage_multiplier += boost(Boost::Damage);
    hit.damage_reduction += boost(Boost::DamageReduction);
    hit.healing_multiplier += boost(Boost::Heal);
    hit.mana_leech += boost(Boost::ManaLeech);
    hit.life_leech += boost(Boost::LifeLeech);
}

fn player_value(
    world: &mut GameWorld,
    cast: &Cast,
    spell: Option<&SpellData>,
    target: Option<CreatureId>,
    hit: &mut Hit,
) {
    let caster = cast.caster;
    match &cast.spec.formula {
        Formula::None | Formula::Range(..) | Formula::Given(_) => {}
        Formula::LevelMagic(factors) => {
            let magic = magic_level(world, caster, hit);
            let Some(player) = world.players.get(&caster) else {
                return;
            };
            let base = i32::from(player.flat_damage_healing()) * 2 + magic * 3;
            let value = |a: f64, b: f64| (f64::from(base) * a + b) as i32;
            set_value(
                hit,
                normal_random(
                    value(factors.min_a, factors.min_b),
                    value(factors.max_a, factors.max_b),
                ),
            );
        }
        Formula::Skill(factors) => {
            let max = weapon_attack::spell_damage(world, caster, target, hit, cast.spec.use_charges);
            let max = max.map_or(factors.max_b, |max| f64::from(max) * factors.max_a + factors.max_b);
            // The weapon part comes as damage, whatever the sign of the script.
            set_value(hit, -normal_random(factors.min_b.abs() as i32, max.abs() as i32));
        }
        Formula::LevelMagicScript(function) => {
            let magic = magic_level(world, caster, hit);
            let Some(level) = world.players.get(&caster).map(|player| player.level) else {
                return;
            };
            if let Some(value) = call_formula(world, caster, function, (level, magic, power(spell))) {
                set_value(hit, value);
            }
        }
        Formula::SkillScript(function) => {
            let weapon =
                weapon_attack::skill_formula(world, caster, hit, cast.spec.use_charges);
            let args = (weapon.skill, weapon.attack, weapon.factor, power(spell));
            let Some(value) = call_formula(world, caster, function, args) else {
                return;
            };
            set_value(hit, value);
            if weapon.element_attack.is_some() && weapon.attack > 0 {
                let share =
                    f64::from(weapon.element_attack.unwrap_or(0)) / f64::from(weapon.attack);
                let total = f64::from(hit.primary);
                hit.secondary = (total * share).round() as i32;
                hit.primary = (total * (1.0 - share)).round() as i32;
            } else {
                hit.secondary_type = CombatType::None;
            }
        }
    }
}

fn power(spell: Option<&SpellData>) -> u16 {
    spell.map_or(0, |spell| spell.base_power)
}

fn call_formula(
    world: &GameWorld,
    caster: CreatureId,
    function: &LuaFunction,
    args: impl IntoLuaMulti,
) -> Option<i32> {
    let lua = lua_of(world)?;
    let result = args.into_lua_multi(&lua).and_then(|mut args| {
        args.push_front(make_player_ref_pub(&lua, caster));
        function.call::<(Option<f64>, Option<f64>)>(args)
    });
    match result {
        Ok((min, max)) => {
            Some(normal_random(min.unwrap_or(0.0) as i32, max.unwrap_or(0.0) as i32))
        }
        Err(e) => {
            tracing::error!("combat formula Lua error: {e:?}");
            None
        }
    }
}

/// Magic level of a spell, with the bonus of Runic Mastery on runes.
fn magic_level(world: &GameWorld, caster: CreatureId, hit: &Hit) -> i32 {
    let Some(player) = world.players.get(&caster) else {
        return 0;
    };
    let mut magic = player.total_magic_level() as i32;
    if hit.instant_spell.is_empty()
        && !hit.rune_spell.is_empty()
        && player.wheel.instant("Runic Mastery")
        && normal_random(0, 100) <= 25
    {
        if let Some(conjure) = spell_registry::find_spell_by_name(&hit.rune_spell) {
            let percent = if conjure.accepts_vocation(player.vocation_name()) { 20 } else { 10 };
            magic += magic * percent / 100;
        }
    }
    magic + player.element_magic_level(hit.primary_type)
}

/// Monk spells that use up the harmony (C++ `harmonySpells`).
pub fn spends_harmony(spell: &str) -> bool {
    const SPELLS: [&str; 5] = [
        "Devastating Knockout",
        "Greater Tiger Clash",
        "Spiritual Outburst",
        "Sweeping Takedown",
        "Tiger Clash",
    ];
    SPELLS.contains(&spell)
}

/// C++ `applyImproveMonkAttackSpender`.
fn spend_harmony(player: &Player, hit: &mut Hit) {
    const VIRTUE_HARMONY: u8 = 1;
    let harmony = player.combat.harmony;
    if !(1..=5).contains(&harmony) || !spends_harmony(&hit.instant_spell) {
        return;
    }
    let mut percent = 7.0 + 0.005 * f64::from(player.level);
    if player.virtue == VIRTUE_HARMONY {
        percent *= if player.combat.serene { 2.0 } else { 1.5 };
    }
    percent += f64::from(player.wheel.stage(WheelRevelationPerk::Ascetic).min(3));
    percent *= f64::from(1 << (harmony - 1));
    scale(hit, percent / 100.0);
}

/// Add a share of the value to itself.
fn scale(hit: &mut Hit, share: f64) {
    hit.primary = (f64::from(hit.primary) * (1.0 + share)) as i32;
    hit.secondary = (f64::from(hit.secondary) * (1.0 + share)) as i32;
}

/// Items and weapon perks that improve one spell
/// (C++ `Spell::getCombatDataAugment`).
fn augments(player: &Player, spell: &SpellData, hit: &mut Hit) {
    for augment in player.worn_augments(&spell.name) {
        let value = augment.value();
        match augment.kind {
            kind if kind.is_damage() => scale(hit, f64::from(value) / 10_000.0),
            AugmentKind::LifeLeech => hit.life_leech += value,
            AugmentKind::ManaLeech => hit.mana_leech += value,
            AugmentKind::CriticalExtraDamage => hit.critical_damage += value,
            AugmentKind::CriticalHitChance => hit.critical_chance += value,
            _ => {}
        }
    }
    let perks = player.weapon_perks.spell_augments.iter();
    for augment in perks.filter(|augment| augment.spell_id == spell.spell_id) {
        use crate::creatures::player::systems::weapon_perks::augment_kind as kind;
        let points = (augment.value * 1000.0) as i32;
        match augment.kind {
            kind::BASE_DAMAGE | kind::HEALING => scale(hit, f64::from(augment.value)),
            kind::LIFE_LEECH => hit.life_leech += points,
            kind::MANA_LEECH => hit.mana_leech += points,
            kind::CRITICAL_EXTRA_DAMAGE => hit.critical_damage += points,
            kind::CRITICAL_HIT_CHANCE => hit.critical_chance += points,
            _ => {}
        }
    }
}

/// C++ `applyElementalStance`.
fn elemental_stance(world: &mut GameWorld, caster: CreatureId, hit: &mut Hit) {
    if hit.gives_mana {
        return;
    }
    let Some(player) = world.players.get_mut(&caster) else {
        return;
    };
    let native = hit.primary_type;
    let (element, multiplier) = player.apply_elemental_stance(native);
    let (chance, damage) = player.elemental_stance_critical(element);
    hit.critical_chance += chance;
    hit.critical_damage += damage;
    if element != native && hit.secondary_type != CombatType::None {
        hit.secondary_type = element;
    }
    hit.primary_type = element;
    hit.primary = (f64::from(hit.primary) * multiplier) as i32;
    if hit.secondary_type == element {
        hit.secondary = (f64::from(hit.secondary) * multiplier) as i32;
    }
}

// ── Chain ────────────────────────────────────────────────────────────────────

/// Targets of a chain, grouped by the tile they are reached from
/// (C++ `Combat::pickChainTargets`).
fn chain_targets(
    world: &GameWorld,
    cast: &Cast,
    first: CreatureId,
) -> Vec<(Position, Vec<CreatureId>)> {
    let caster = cast.caster;
    let Some(from) = position_of(world, caster) else {
        return Vec::new();
    };
    let mut limits = match &cast.spec.chain {
        Some(Chain::Fixed(limits)) => *limits,
        Some(Chain::Script(function)) => chain_limits(world, caster, function),
        None => return Vec::new(),
    };
    let mut groups: Vec<(Position, Vec<CreatureId>)> = Vec::new();
    let mut trail = vec![first];
    let mut visited = vec![caster];
    if first == caster {
        limits.targets = limits.targets.saturating_add(1);
    } else {
        visited.push(first);
        groups.push((from, vec![first]));
    }

    let mut attempts = 10;
    while let Some(current) = trail.last().copied() {
        if trail.len() > usize::from(limits.targets) || attempts == 0 {
            break;
        }
        let Some(here) = position_of(world, current) else {
            break;
        };
        match next_in_chain(world, cast, here, limits.distance, &mut visited) {
            Some(next) => {
                match groups.iter_mut().find(|(from, _)| *from == here) {
                    Some((_, targets)) => targets.push(next),
                    None => groups.push((here, vec![next])),
                }
                trail.push(next);
                visited.push(next);
            }
            None if limits.backtracking => {
                trail.pop();
                attempts -= 1;
            }
            None => break,
        }
    }
    groups
}

fn chain_limits(world: &GameWorld, caster: CreatureId, function: &LuaFunction) -> ChainLimits {
    let Some(lua) = lua_of(world) else {
        return ChainLimits::default();
    };
    match function.call::<(u8, u8, Option<bool>)>(creature_arg(&lua, caster)) {
        Ok((targets, distance, backtracking)) => {
            ChainLimits { targets, distance, backtracking: backtracking.unwrap_or(false) }
        }
        Err(e) => {
            tracing::error!("combat chain Lua error: {e:?}");
            ChainLimits::default()
        }
    }
}

/// Closest creature the chain may jump to. The refused ones are not asked again.
fn next_in_chain(
    world: &GameWorld,
    cast: &Cast,
    here: Position,
    distance: u8,
    visited: &mut Vec<CreatureId>,
) -> Option<CreatureId> {
    let range = i32::from(distance);
    let mut best: Option<(u32, CreatureId)> = None;
    for id in world.spatial.get_in_range(&here, range, range) {
        let Some(there) = position_of(world, id).filter(|there| there.z == here.z) else {
            continue;
        };
        if visited.contains(&id) {
            continue;
        }
        if !may_jump_to(world, cast, here, id, there) {
            visited.push(id);
            continue;
        }
        let (dx, dy) = (u32::from(here.x.abs_diff(there.x)), u32::from(here.y.abs_diff(there.y)));
        // The index answers with whole chunks.
        if dx.max(dy) > u32::from(distance) {
            continue;
        }
        let apart = dx * dx + dy * dy;
        if best.is_none_or(|(closest, _)| apart < closest) {
            best = Some((apart, id));
        }
    }
    best.map(|(_, id)| id)
}

fn may_jump_to(
    world: &GameWorld,
    cast: &Cast,
    here: Position,
    id: CreatureId,
    there: Position,
) -> bool {
    let is_player = world.players.contains_key(&id);
    if !is_player && !world.monsters.contains_key(&id) {
        return false;
    }
    if world.map.read().get_tile(&there).is_some_and(|tile| tile.flags.protection_zone) {
        return false;
    }
    let of_player = player_behind(world, id).is_some();
    let allowed = match world.players.get(&cast.caster) {
        Some(player) => !(player.secure_mode && of_player),
        None => of_player,
    };
    allowed
        && can_do_combat_creature(world, cast.caster, id, cast.spec.aggressive).is_ok()
        && picked_by_script(world, cast, id)
        && world.map.read().is_sight_clear(here, there)
}

fn picked_by_script(world: &GameWorld, cast: &Cast, id: CreatureId) -> bool {
    let (Some(function), Some(lua)) = (&cast.spec.chain_picker, lua_of(world)) else {
        return true;
    };
    match function.call::<bool>((creature_arg(&lua, cast.caster), creature_arg(&lua, id))) {
        Ok(picked) => picked,
        Err(e) => {
            tracing::error!("combat chain picker Lua error: {e:?}");
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creatures::creature::Creature;
    use crate::creatures::monster::monster::Monster;
    use crate::enums::creature::CreatureType;
    use crate::world::tile::Tile;

    const CASTER: CreatureId = 0x4000_0001;

    /// Monsters in a row; the first one casts.
    fn world(count: u16) -> GameWorld {
        let mut world = GameWorld::default();
        for index in 0..count {
            let id = CASTER + u32::from(index);
            let position = Position::new(100 + index, 100, 7);
            world.map.write().set_tile(Tile::new(position));
            let mut creature = Creature::new(id, "Rat".into(), CreatureType::Monster);
            creature.position = position;
            (creature.health, creature.health_max) = (100, 100);
            world.monsters.insert(id, Monster::new(id, "Rat".into()));
            world.add_creature(creature);
        }
        world
    }

    fn healing(area: Option<CombatArea>) -> Rc<CombatSpec> {
        let spec = CombatSpec { kind: CombatType::Healing, formula: Formula::Range(30, 30), aggressive: false, area, ..CombatSpec::default() };
        Rc::new(spec)
    }

    #[test]
    fn a_script_cast_lands_after_the_script() {
        let mut world = world(1);
        world.creatures.get_mut(&CASTER).expect("caster").health = 50;
        let cast = Cast::new(&world, CASTER, Aim::Creature(CASTER), healing(None));
        assert!(queue(&world, cast));
        assert_eq!(world.creatures[&CASTER].health, 50);
        process_script_casts(&mut world);
        assert_eq!(world.creatures[&CASTER].health, 80);
        process_script_casts(&mut world);
        assert_eq!(world.creatures[&CASTER].health, 80, "it lands once");
    }

    #[test]
    fn an_area_reaches_every_creature_of_its_tiles() {
        let mut world = world(4);
        for creature in world.creatures.values_mut() {
            creature.health = 50;
        }
        let spec = healing(Some(CombatArea::circle(2)));
        let aim = world.creatures[&CASTER].position;
        let cast = Cast::new(&world, CASTER, Aim::Position(aim), spec);
        land(&mut world, cast);
        let healed: Vec<bool> = (0..4).map(|index| world.creatures[&(CASTER + index)].health > 50).collect();
        assert_eq!(healed, [true, true, false, false]);
    }

    #[test]
    fn nobody_casts_after_leaving() {
        let mut world = world(2);
        world.creatures.get_mut(&(CASTER + 1)).expect("target").health = 50;
        let cast = Cast::new(&world, CASTER, Aim::Creature(CASTER + 1), healing(None));
        world.creatures.remove(&CASTER);
        land(&mut world, cast);
        assert_eq!(world.creatures[&(CASTER + 1)].health, 50);
    }
}
