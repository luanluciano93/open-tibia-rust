//! Lua bindings for Combat, Condition classes.
//!
//! Maps to C++ combat_functions.cpp, condition_functions.cpp.

use crate::combat::combat::{CombatArea, CombatDamage, DamageFormula};
use crate::combat::condition::Condition;
use crate::enums::combat::{CombatOrigin, CombatType};
use crate::lua::refs::{LuaCreatureRef, LuaMonsterRef, LuaNpcRef, LuaPlayerRef};
use crate::lua::world_bridge::{with_world, with_world_mut};
use crate::utils::definitions::Position;
use mlua::prelude::*;

// ─────────────────────────────────────────────────────────────────────────────
// Condition UserData
// ─────────────────────────────────────────────────────────────────────────────

impl mlua::UserData for Condition {
    fn add_methods<M: LuaUserDataMethods<Self>>(methods: &mut M) {
        // Getters
        methods.add_method("getType", |_, c, ()| Ok(c.condition_type as u8));
        methods.add_method("getId", |_, c, ()| Ok(c.condition_id as i8));
        methods.add_method("getTicks", |_, c, ()| Ok(c.ticks));
        methods.add_method("isPermanent", |_, c, ()| Ok(c.is_permanent()));
        methods.add_method("isBuff", |_, c, ()| Ok(c.is_buff));
        methods.add_method("getSubId", |_, c, ()| Ok(c.sub_id));

        // Setters (used by spell scripts) — all return true for Lua non-nil check
        methods.add_method_mut("setTicks", |_, c, v: i32| {
            c.ticks = v;
            Ok(true)
        });
        methods.add_method_mut(
            "setParameter",
            |_, c, (key, value): (LuaValue, LuaValue)| {
                let key: u8 = match &key {
                    LuaValue::Integer(v) => *v as u8,
                    LuaValue::Number(v) => *v as u8,
                    _ => return Ok(true),
                };
                // Uses CONDITION_PARAM_* enum values from C++ creatures_definitions.hpp
                let int_val = || -> i32 {
                    match &value {
                        LuaValue::Integer(v) => *v as i32,
                        LuaValue::Number(v) => *v as i32,
                        _ => 0,
                    }
                };
                match key {
                    1 => c.owner = Some(int_val() as u32),       // CONDITION_PARAM_OWNER
                    2 => c.ticks = int_val(),                     // CONDITION_PARAM_TICKS
                    8 => c.delayed = int_val() != 0,              // CONDITION_PARAM_DELAYED
                    9 => c.speed_delta = int_val(),               // CONDITION_PARAM_SPEED
                    // Keys 12-16: SOULGAIN/SOULTICKS/MINVALUE/MAXVALUE/STARTVALUE
                    // (NOT formula coefficients — those use setFormula()).
                    // TODO: Condition struct lacks these fields; logged as noop until added.
                    12 => tracing::trace!("Condition:setParameter SOULGAIN ({}): unhandled", int_val()),
                    13 => tracing::trace!("Condition:setParameter SOULTICKS ({}): unhandled", int_val()),
                    14 => tracing::trace!("Condition:setParameter MINVALUE ({}): unhandled", int_val()),
                    15 => tracing::trace!("Condition:setParameter MAXVALUE ({}): unhandled", int_val()),
                    16 => tracing::trace!("Condition:setParameter STARTVALUE ({}): unhandled", int_val()),
                    17 => c.periodic_ticks = int_val().abs(),     // CONDITION_PARAM_TICKINTERVAL
                    35 => c.periodic_damage = int_val(),          // CONDITION_PARAM_PERIODICDAMAGE
                    44 => c.is_buff = int_val() != 0,             // CONDITION_PARAM_BUFF_SPELL
                    45 => c.sub_id = int_val() as u32,            // CONDITION_PARAM_SUBID
                    _ => {}
                }
                Ok(true)
            },
        );

        methods.add_method_mut(
            "setFormula",
            |_, c, (min_a, min_b, max_a, max_b): (f64, f64, f64, f64)| {
                c.formula_min_a = min_a;
                c.formula_min_b = min_b;
                c.formula_max_a = max_a;
                c.formula_max_b = max_b;
                Ok(true)
            },
        );
        methods.add_method_mut(
            "addDamage",
            |_, c, (rounds, period, value): (i32, i32, i32)| {
                for _ in 0..rounds {
                    c.damage_rounds.push(crate::combat::condition::DamageRound {
                        interval_ms: period as u32,
                        value,
                    });
                }
                Ok(true)
            },
        );
        methods.add_method_mut("setOutfit", |_, c, outfit: LuaValue| {
            match outfit {
                LuaValue::Integer(looktype) => {
                    c.outfit_look_type = looktype as u16;
                }
                LuaValue::Number(looktype) => {
                    c.outfit_look_type = looktype as u16;
                }
                LuaValue::Table(t) => {
                    if let Ok(lt) = t.get::<u16>("lookType") {
                        c.outfit_look_type = lt;
                    }
                    if let Ok(ltx) = t.get::<u16>("lookTypeEx") {
                        c.outfit_look_type_ex = ltx;
                    }
                }
                _ => {}
            }
            Ok(true)
        });

        // getFoodTicks() — returns the remaining food ticks (for regeneration conditions).
        // C++ ConditionRegeneration stores food ticks; we approximate from periodic config.
        methods.add_method("getFoodTicks", |_, c, ()| {
            // If this is a regeneration condition, return remaining ticks
            if c.ticks > 0 {
                Ok(c.ticks)
            } else {
                Ok(0i32)
            }
        });
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// LuaCombatInstance — real Combat() object
// ─────────────────────────────────────────────────────────────────────────────

/// Internal combat instance created by Combat() in Lua.
/// Stores all parameters set via setParameter/setFormula/setArea/setCallback.
#[derive(Debug, Clone)]
struct LuaCombatInstance {
    /// COMBAT_PARAM_TYPE (0)
    combat_type: CombatType,
    /// COMBAT_PARAM_EFFECT (1) — visual effect on impact
    effect: u16,
    /// COMBAT_PARAM_DISTANCEEFFECT (2) — projectile effect
    distance_effect: u16,
    /// COMBAT_PARAM_BLOCKSHIELD (3)
    block_shield: bool,
    /// COMBAT_PARAM_BLOCKARMOR (4)
    block_armor: bool,
    /// COMBAT_PARAM_AGGRESSIVE (7)
    aggressive: bool,
    /// COMBAT_PARAM_DISPEL (8) — condition to dispel
    dispel: u8,
    /// COMBAT_PARAM_USECHARGES (9)
    use_charges: bool,
    /// `setFormula`: COMBAT_FORMULA_* and mina, minb, maxa, maxb
    formula_type: u8,
    formula: (f64, f64, f64, f64),
    /// CALLBACK_PARAM_LEVELMAGICVALUE or CALLBACK_PARAM_SKILLVALUE. The function
    /// is kept, not its name: every spell file defines a global with the same one.
    value_callback: Option<(u8, LuaFunction)>,
    /// CALLBACK_PARAM_TARGETTILE
    tile_callback: Option<LuaFunction>,
    /// CALLBACK_PARAM_TARGETCREATURE
    target_callback: Option<LuaFunction>,
    /// CALLBACK_PARAM_CHAINVALUE: maximum targets, jump distance, backtracking.
    chain_callback: Option<LuaFunction>,
    /// CALLBACK_PARAM_CHAINPICKER: whether a creature can take part.
    chain_picker: Option<LuaFunction>,
    /// COMBAT_PARAM_CHAIN_EFFECT (12), drawn on each jump
    chain_effect: u16,
    /// Area of effect (from createCombatArea)
    area: Option<CombatArea>,
    /// Condition to apply alongside damage
    condition: Option<Condition>,
    /// Combat origin
    origin: CombatOrigin,
}

impl Default for LuaCombatInstance {
    fn default() -> Self {
        Self {
            combat_type: CombatType::None,
            effect: 0,
            distance_effect: 0,
            block_shield: false,
            block_armor: false,
            aggressive: true,
            dispel: 0,
            use_charges: false,
            formula_type: 0,
            formula: (0.0, 0.0, 0.0, 0.0),
            value_callback: None,
            tile_callback: None,
            target_callback: None,
            chain_callback: None,
            chain_picker: None,
            chain_effect: 0,
            area: None,
            condition: None,
            origin: CombatOrigin::Spell,
        }
    }
}

const CALLBACK_LEVELMAGIC: u8 = 1;
const CALLBACK_SKILL: u8 = 2;
const CALLBACK_TARGET_TILE: u8 = 3;
const CALLBACK_TARGET_CREATURE: u8 = 4;
const CALLBACK_CHAIN_VALUE: u8 = 5;
const CALLBACK_CHAIN_PICKER: u8 = 6;
const FORMULA_LEVELMAGIC: u8 = 1;
const FORMULA_SKILL: u8 = 2;
const FORMULA_DAMAGE: u8 = 3;

impl LuaCombatInstance {
    /// `args` = callback kind and the function or the name of a global.
    fn set_callback(&mut self, lua: &Lua, args: &[LuaValue]) {
        let kind = args.first().map(lua_to_u8).unwrap_or(0);
        let function = match args.get(1) {
            Some(LuaValue::Function(function)) => function.clone(),
            Some(LuaValue::String(name)) => {
                match lua.globals().get::<LuaFunction>(name.clone()) {
                    Ok(function) => function,
                    Err(_) => {
                        tracing::warn!("Combat callback '{}' not found", name.to_string_lossy());
                        return;
                    }
                }
            }
            _ => return,
        };
        match kind {
            CALLBACK_LEVELMAGIC | CALLBACK_SKILL => self.value_callback = Some((kind, function)),
            CALLBACK_TARGET_TILE => self.tile_callback = Some(function),
            CALLBACK_TARGET_CREATURE => self.target_callback = Some(function),
            CALLBACK_CHAIN_VALUE => self.chain_callback = Some(function),
            CALLBACK_CHAIN_PICKER => self.chain_picker = Some(function),
            _ => {}
        }
    }

    /// `args` = COMBAT_FORMULA_*, mina, minb, maxa, maxb.
    fn set_formula(&mut self, args: &[LuaValue]) {
        let number = |index: usize| match args.get(index) {
            Some(LuaValue::Integer(v)) => *v as f64,
            Some(LuaValue::Number(v)) => *v,
            _ => 0.0,
        };
        self.formula_type = args.first().map(lua_to_u8).unwrap_or(0);
        self.formula = (number(1), number(2), number(3), number(4));
    }
}

impl LuaUserData for LuaCombatInstance {
    fn add_methods<M: LuaUserDataMethods<Self>>(methods: &mut M) {
        methods.add_method_mut(
            "setParameter",
            |_, this, (key, val): (LuaValue, LuaValue)| {
                let key: u8 = match &key {
                    LuaValue::Integer(v) => *v as u8,
                    LuaValue::Number(v) => *v as u8,
                    _ => return Ok(true),
                };
                match key {
                    0 => {
                        // COMBAT_PARAM_TYPE
                        let v: u8 = lua_to_u8(&val);
                        this.combat_type = combat_type_from_u8(v);
                    }
                    1 => {
                        // COMBAT_PARAM_EFFECT
                        this.effect = lua_to_u16(&val);
                    }
                    2 => {
                        // COMBAT_PARAM_DISTANCEEFFECT
                        this.distance_effect = lua_to_u16(&val);
                    }
                    3 => {
                        // COMBAT_PARAM_BLOCKSHIELD
                        this.block_shield = lua_to_bool(&val);
                    }
                    4 => {
                        // COMBAT_PARAM_BLOCKARMOR
                        this.block_armor = lua_to_bool(&val);
                    }
                    7 => {
                        // COMBAT_PARAM_AGGRESSIVE
                        this.aggressive = lua_to_bool(&val);
                    }
                    8 => {
                        // COMBAT_PARAM_DISPEL
                        this.dispel = lua_to_u8(&val);
                    }
                    9 => {
                        // COMBAT_PARAM_USECHARGES
                        this.use_charges = lua_to_bool(&val);
                    }
                    12 => {
                        // COMBAT_PARAM_CHAIN_EFFECT
                        this.chain_effect = lua_to_u16(&val);
                    }
                    _ => {}
                }
                Ok(true)
            },
        );

        methods.add_method_mut("setArea", |_, this, area: LuaValue| {
            if let LuaValue::Table(t) = area {
                this.area = parse_combat_area(&t);
            }
            Ok(true)
        });

        methods.add_method_mut("setFormula", |_, this, args: mlua::Variadic<LuaValue>| {
            this.set_formula(&args);
            Ok(true)
        });

        methods.add_method_mut("setCallback", |lua, this, args: mlua::Variadic<LuaValue>| {
            this.set_callback(lua, &args);
            Ok(true)
        });

        methods.add_method_mut("setCondition", |_, this, cond: LuaValue| {
            if let LuaValue::UserData(ud) = cond {
                if let Ok(c) = ud.borrow::<Condition>() {
                    this.condition = Some(c.clone());
                }
            }
            Ok(true)
        });

        methods.add_method_mut("addCondition", |_, this, cond: LuaValue| {
            if let LuaValue::UserData(ud) = cond {
                if let Ok(c) = ud.borrow::<Condition>() {
                    this.condition = Some(c.clone());
                }
            }
            Ok(true)
        });

        methods.add_method_mut("setOrigin", |_, this, origin: LuaValue| {
            let v = lua_to_u8(&origin);
            this.origin = combat_origin_from_u8(v);
            Ok(true)
        });

        // getPositions(caster, variant) — returns table of affected positions
        methods.add_method("getPositions", |lua, this, args: mlua::Variadic<LuaValue>| {
            let table = lua.create_table()?;
            for (i, position) in script_positions(this, &args).into_iter().enumerate() {
                table.set(i + 1, lua.create_userdata(position)?)?;
            }
            Ok(table)
        });

        // getTargets(caster, variant) — returns table of creatures in affected area
        methods.add_method("getTargets", |lua, this, args: mlua::Variadic<LuaValue>| {
            let table = lua.create_table()?;
            let targets = creatures_at(&script_positions(this, &args));
            for (i, creature_id) in targets.into_iter().enumerate() {
                table.set(i + 1, lua.create_userdata(LuaCreatureRef(creature_id))?)?;
            }
            Ok(table)
        });

        methods.add_method("execute", |lua, this, args: mlua::Variadic<LuaValue>| {
            execute_combat(lua, this, &args)
        });
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Combat execution
// ─────────────────────────────────────────────────────────────────────────────

/// Extract creature ID from various Lua types (UserData ref, table with _cid, integer).
fn extract_creature_id(val: &LuaValue) -> Option<u32> {
    match val {
        LuaValue::UserData(ud) => {
            if let Ok(p) = ud.borrow::<LuaPlayerRef>() {
                Some(p.0)
            } else if let Ok(c) = ud.borrow::<LuaCreatureRef>() {
                Some(c.0)
            } else if let Ok(m) = ud.borrow::<LuaMonsterRef>() {
                Some(m.0)
            } else if let Ok(n) = ud.borrow::<LuaNpcRef>() {
                Some(n.0)
            } else {
                None
            }
        }
        LuaValue::Table(t) => t.get("_cid").ok(),
        LuaValue::Integer(n) if *n > 0 => Some(*n as u32),
        _ => None,
    }
}

/// Where the script aimed the combat, read from its variant.
#[derive(Debug, Clone, Copy, PartialEq)]
enum CombatSpot {
    Creature(u32),
    Position(Position),
}

/// Accepts a `Variant`, a creature, an id or a bare position. `None` means the
/// script gave no target and the combat lands on the caster.
fn resolve_combat_spot(value: Option<&LuaValue>) -> Option<CombatSpot> {
    let value = value?;
    if let Some(id) = extract_creature_id(value) {
        return Some(CombatSpot::Creature(id));
    }
    match value {
        LuaValue::UserData(ud) => ud.borrow::<Position>().ok().map(|p| CombatSpot::Position(*p)),
        LuaValue::Table(table) => {
            if let Ok(inner @ (LuaValue::Table(_) | LuaValue::UserData(_) | LuaValue::Integer(_))) =
                table.raw_get::<LuaValue>("_val")
            {
                return resolve_combat_spot(Some(&inner));
            }
            match table.raw_get::<LuaValue>("_val") {
                Ok(LuaValue::Number(id)) => return Some(CombatSpot::Creature(id as u32)),
                Ok(LuaValue::String(name)) => {
                    let name = name.to_string_lossy();
                    return with_world(|w| {
                        w.players.keys().copied().find(|id| {
                            w.creatures
                                .get(id)
                                .is_some_and(|c| c.name.eq_ignore_ascii_case(&name))
                        })
                    })
                    .flatten()
                    .map(CombatSpot::Creature);
                }
                _ => {}
            }
            Some(CombatSpot::Position(Position::new(
                table.raw_get("x").ok()?,
                table.raw_get("y").ok()?,
                table.raw_get("z").ok()?,
            )))
        }
        _ => None,
    }
}

fn creature_position(creature_id: u32) -> Option<Position> {
    with_world(|w| w.creatures.get(&creature_id).map(|c| c.position)).flatten()
}

/// Userdata of the most specific class for the creature.
fn creature_userdata(lua: &Lua, creature_id: u32) -> LuaResult<LuaAnyUserData> {
    let (player, monster) = with_world(|w| {
        (
            w.players.contains_key(&creature_id),
            w.monsters.contains_key(&creature_id),
        )
    })
    .unwrap_or_default();
    if player {
        lua.create_userdata(LuaPlayerRef(creature_id))
    } else if monster {
        lua.create_userdata(LuaMonsterRef(creature_id))
    } else {
        lua.create_userdata(LuaCreatureRef(creature_id))
    }
}

/// Base power of the instant spell being cast, 0 outside of one.
fn variant_base_power(value: Option<&LuaValue>) -> u16 {
    let Some(LuaValue::Table(variant)) = value else {
        return 0;
    };
    variant
        .raw_get::<Option<String>>("instantName")
        .ok()
        .flatten()
        .and_then(|name| crate::game::spell_registry::find_spell_by_name(&name))
        .map(|spell| spell.extra.base_power)
        .unwrap_or(0)
}

/// Flat part of the spell formulas since 15.25 (C++ `getBaseDamageHealing`).
pub(crate) fn base_damage_healing(level: u32) -> i32 {
    let step = ((f64::from(2 * level + 2025).sqrt() + 5.0) / 10.0).floor();
    ((f64::from(level + 1000) / step).floor() + 50.0 * step - 450.0) as i32
}

/// Minimum and maximum of the combat for this caster, in the sign the script
/// uses (negative for damage).
fn combat_values(
    lua: &Lua,
    combat: &LuaCombatInstance,
    caster_id: u32,
    base_power: u16,
) -> (f64, f64) {
    let (min_a, min_b, max_a, max_b) = combat.formula;
    if combat.formula_type == FORMULA_DAMAGE {
        return (min_a, max_a);
    }
    // C++ only runs player formulas for players; monster spells bring their own
    // values.
    let Some((level, magic_level)) = with_world(|w| {
        let player = w.players.get(&caster_id)?;
        let specialized = player
            .total_abilities
            .specialized_magic_level
            .get(combat.combat_type as usize)
            .copied()
            .unwrap_or(0);
        let bonus = specialized + player.stance_magic_level_bonus(combat.combat_type);
        Some((
            player.level,
            (player.magic_level as i32).saturating_add(bonus).max(0),
        ))
    })
    .flatten() else {
        return (0.0, 0.0);
    };
    let weapon = || {
        with_world(|w| crate::game::combat_system::player_weapon_formula_input(w, caster_id))
            .flatten()
            .unwrap_or((0, 7, 0.0))
    };

    if let Some((kind, callback)) = &combat.value_callback {
        let result = lua
            .create_userdata(LuaPlayerRef(caster_id))
            .and_then(|player| match *kind {
                CALLBACK_SKILL => {
                    let (skill, attack, factor) = weapon();
                    callback.call::<(f64, f64)>((player, skill, attack, factor, base_power))
                }
                _ => callback.call::<(f64, f64)>((player, level, magic_level, base_power)),
            });
        return result.unwrap_or_else(|error| {
            tracing::warn!("Combat value callback failed: {error}");
            (0.0, 0.0)
        });
    }

    match combat.formula_type {
        FORMULA_LEVELMAGIC => {
            let base = f64::from(base_damage_healing(level) * 2 + magic_level * 3);
            (base * min_a + min_b, base * max_a + max_b)
        }
        FORMULA_SKILL => {
            let (skill, attack, factor) = weapon();
            let damage = if skill == 0 {
                0
            } else {
                crate::game::combat_formulas::max_weapon_damage(level, skill, attack, factor, true)
            };
            (min_b, f64::from(damage) * max_a + max_b)
        }
        _ => (0.0, 0.0),
    }
}

/// Execute the combat — resolve damage, apply to targets, send effects.
fn execute_combat(lua: &Lua, combat: &LuaCombatInstance, args: &[LuaValue]) -> LuaResult<bool> {
    use crate::game::game::WorldToPlayerMessage;

    // args[0] = caster, args[1] = variant
    let Some(caster_id) = args.first().and_then(extract_creature_id) else {
        return Ok(false);
    };
    let Some(caster_pos) = creature_position(caster_id) else {
        return Ok(false);
    };
    let spot = resolve_combat_spot(args.get(1)).unwrap_or(CombatSpot::Position(caster_pos));
    let target_pos = match spot {
        CombatSpot::Position(position) => position,
        CombatSpot::Creature(id) => match creature_position(id) {
            Some(position) => position,
            None => return Ok(false),
        },
    };

    let chain = match &combat.chain_callback {
        Some(callback) => {
            let first = match spot {
                CombatSpot::Creature(id) if id != caster_id => Some(id),
                _ => None,
            };
            let hops = pick_chain_targets(lua, combat, callback, caster_id, first)?;
            if hops.is_empty() {
                return Ok(false);
            }
            Some(hops)
        }
        None => None,
    };

    // An area hits everyone in it, a creature only itself, a bare position
    // whoever stands there and a chain the creatures it jumps to.
    let positions = match &chain {
        Some(hops) => hops.iter().map(|hop| hop.to).collect(),
        None => affected_positions(combat, caster_pos, target_pos),
    };
    let candidates = match spot {
        _ if chain.is_some() => chain.iter().flatten().map(|hop| hop.target_id).collect(),
        CombatSpot::Creature(id) if combat.area.is_none() => vec![id],
        _ => creatures_at(&positions),
    };
    let targets: Vec<u32> = candidates
        .into_iter()
        .filter(|&id| {
            !combat.aggressive
                || creature_position(id)
                    .is_some_and(|pos| can_lua_combat_target(caster_id, id, &pos, true))
        })
        .collect();

    // One roll for the whole combat, as in C++ getCombatDamage.
    let tick = with_world(|w| w.tick_count).unwrap_or(0);
    let seed = ((caster_id as u64) << 32)
        ^ (u64::from(target_pos.x) << 16)
        ^ u64::from(target_pos.y)
        ^ tick
        ^ ((combat.combat_type as u64) << 48);
    let mut damage_type = combat.combat_type;
    let mut amount = 0;
    if combat.combat_type != CombatType::None {
        let (a, b) = combat_values(lua, combat, caster_id, variant_base_power(args.get(1)));
        let (low, high) = (a.abs().min(b.abs()) as i32, a.abs().max(b.abs()) as i32);
        amount = DamageFormula::roll_damage(low, high, seed).max(0);
        if combat.origin == CombatOrigin::Spell {
            let (kind, multiplier) = with_world_mut(|w| {
                w.players
                    .get_mut(&caster_id)
                    .map(|player| player.apply_elemental_stance(combat.combat_type))
            })
            .flatten()
            .unwrap_or((combat.combat_type, 1.0));
            damage_type = kind;
            amount = (f64::from(amount) * multiplier) as i32;
        }
    }

    with_world(|w| {
        let shots: Vec<(Position, Position)> = match &chain {
            Some(hops) => hops.iter().map(|hop| (hop.from, hop.to)).collect(),
            None => vec![(caster_pos, target_pos)],
        };
        for (from, to) in shots {
            if combat.distance_effect > 0 && from != to {
                w.broadcast_in_range(
                    &from,
                    9,
                    7,
                    WorldToPlayerMessage::DistanceShoot {
                        from,
                        to,
                        effect_type: combat.distance_effect,
                    },
                );
            }
            if chain.is_some() && combat.chain_effect > 0 {
                for position in chain_path(from, to) {
                    w.broadcast_in_range(
                        &position,
                        9,
                        7,
                        WorldToPlayerMessage::MagicEffect {
                            position,
                            effect_id: combat.chain_effect,
                        },
                    );
                }
            }
        }
        if combat.effect > 0 {
            for position in &positions {
                w.broadcast_in_range(
                    position,
                    9,
                    7,
                    WorldToPlayerMessage::MagicEffect {
                        position: *position,
                        effect_id: combat.effect,
                    },
                );
            }
        }
    });

    for &target_id in &targets {
        if damage_type == CombatType::Healing {
            with_world_mut(|w| {
                // Players do not heal monsters.
                if target_id != caster_id && w.monsters.contains_key(&target_id) {
                    return;
                }
                let healing = crate::game::stance_system::spell_healing(
                    w,
                    caster_id,
                    target_id,
                    amount,
                    seed ^ u64::from(target_id),
                );
                crate::game::combat_system::heal_creature(w, target_id, healing, 0);
            });
        } else if amount > 0 {
            crate::combat::queue_script_damage(crate::combat::ScriptDamage {
                attacker_id: caster_id,
                target_id,
                amount,
                damage_type,
                origin: combat.origin,
                blocked_by_armor: combat.block_armor,
            });
        }

        with_world_mut(|w| {
            let Some(creature) = w.creatures.get_mut(&target_id) else {
                return;
            };
            if combat.dispel > 0 {
                creature.remove_condition(
                    crate::enums::combat::ConditionType::from_u8(combat.dispel)
                        .unwrap_or(crate::enums::combat::ConditionType::None),
                );
            }
            if let Some(condition) = &combat.condition {
                creature.add_condition(condition.condition_type);
            }
        });

        if let Some(callback) = &combat.target_callback {
            let caster = creature_userdata(lua, caster_id)?;
            let target = creature_userdata(lua, target_id)?;
            if let Err(error) = callback.call::<LuaMultiValue>((caster, target)) {
                tracing::warn!("Combat target callback failed: {error}");
            }
        }
    }

    if let Some(callback) = &combat.tile_callback {
        for position in &positions {
            let caster = creature_userdata(lua, caster_id)?;
            let position =
                crate::lua::functions::position_functions::make_position_table(lua, *position)?;
            if let Err(error) = callback.call::<LuaMultiValue>((caster, position)) {
                tracing::warn!("Combat tile callback failed: {error}");
            }
        }
    }

    Ok(true)
}

/// One jump of a chain combat.
struct ChainHop {
    from: Position,
    to: Position,
    target_id: u32,
}

/// Straight line between two creatures, both ends left out.
fn chain_path(from: Position, to: Position) -> Vec<Position> {
    let (dx, dy) = (
        i32::from(to.x) - i32::from(from.x),
        i32::from(to.y) - i32::from(from.y),
    );
    let steps = dx.abs().max(dy.abs());
    (1..steps)
        .map(|i| {
            let along = |start: u16, delta: i32| {
                (f64::from(start) + f64::from(delta) * f64::from(i) / f64::from(steps)).round()
                    as u16
            };
            Position::new(along(from.x, dx), along(from.y, dy), from.z)
        })
        .collect()
}

/// Jump from creature to creature, always to the closest one not hit yet
/// (C++ `Combat::pickChainTargets`). All jumps land in the same tick.
fn pick_chain_targets(
    lua: &Lua,
    combat: &LuaCombatInstance,
    callback: &LuaFunction,
    caster_id: u32,
    first: Option<u32>,
) -> LuaResult<Vec<ChainHop>> {
    let values = callback
        .call::<LuaMultiValue>(creature_userdata(lua, caster_id)?)
        .unwrap_or_else(|error| {
            tracing::warn!("Combat chain callback failed: {error}");
            LuaMultiValue::new()
        });
    let number = |index: usize| values.get(index).map(lua_to_u8).unwrap_or(0);
    let is_number = matches!(values.front(), Some(LuaValue::Integer(_) | LuaValue::Number(_)));
    let max_targets = if is_number { usize::from(number(0)) } else { 0 };
    let distance = i32::from(number(1));
    let backtracking = values.get(2).map(lua_to_bool).unwrap_or(false);

    let Some(caster_pos) = creature_position(caster_id) else {
        return Ok(Vec::new());
    };
    let mut hops = Vec::new();
    let mut visited = std::collections::HashSet::from([caster_id]);
    let mut trail = vec![caster_pos];
    if let Some((id, to)) = first.and_then(|id| Some((id, creature_position(id)?))) {
        visited.insert(id);
        hops.push(ChainHop { from: caster_pos, to, target_id: id });
        trail = vec![to];
    }

    while hops.len() < max_targets {
        let Some(&from) = trail.last() else { break };
        // Closest first; the picker is Lua, so it runs outside of the world borrow.
        let mut nearby: Vec<(i32, u32, Position)> = with_world(|w| {
            w.spatial
                .get_in_range(&from, distance, distance)
                .into_iter()
                .filter(|id| !visited.contains(id) && !w.npcs.contains_key(id))
                .filter_map(|id| {
                    let creature = w.creatures.get(&id)?;
                    let to = creature.position;
                    let clear = crate::game::combat_system::world_has_sight_clear_pub(w, from, to);
                    let dx = (i32::from(to.x) - i32::from(from.x)).abs();
                    let dy = (i32::from(to.y) - i32::from(from.y)).abs();
                    // The spatial index answers by cell, wider than the range.
                    let close = to.z == from.z && dx.max(dy) <= distance;
                    (creature.health > 0 && close && clear)
                        .then_some((dx * dx + dy * dy, id, to))
                })
                .collect()
        })
        .unwrap_or_default();
        nearby.sort_unstable_by_key(|(distance, id, _)| (*distance, *id));

        let mut next = None;
        for (_, id, to) in nearby {
            let picked = can_lua_combat_target(caster_id, id, &to, combat.aggressive)
                && match &combat.chain_picker {
                    Some(picker) => picker
                        .call::<bool>((
                            creature_userdata(lua, caster_id)?,
                            creature_userdata(lua, id)?,
                        ))
                        .unwrap_or(false),
                    None => true,
                };
            if picked {
                next = Some((id, to));
                break;
            }
            visited.insert(id);
        }
        match next {
            Some((id, to)) => {
                visited.insert(id);
                hops.push(ChainHop { from, to, target_id: id });
                trail.push(to);
            }
            None if backtracking => {
                trail.pop();
            }
            None => break,
        }
    }
    Ok(hops)
}

/// Tiles hit by the combat. An area is centred on the target tile, turned to
/// the side the target is on and stopped by walls (C++ `AreaCombat::getList`).
fn affected_positions(
    combat: &LuaCombatInstance,
    caster_pos: Position,
    target_pos: Position,
) -> Vec<Position> {
    let Some(area) = &combat.area else {
        return vec![target_pos];
    };
    let positions = rotate_combat_area(area, area_direction(caster_pos, target_pos))
        .get_affected_positions(target_pos);
    with_world(|w| {
        positions
            .iter()
            .copied()
            .filter(|p| {
                crate::game::combat_system::world_has_sight_clear_pub(w, target_pos, *p)
                    && crate::game::combat_validation::can_do_combat_tile(
                        w.map.read().get_tile(p),
                        combat.aggressive,
                    )
                    .is_ok()
            })
            .collect()
    })
    .unwrap_or(positions)
}

fn area_direction(from: Position, to: Position) -> crate::utils::definitions::Direction {
    use crate::utils::definitions::Direction;
    let dx = i32::from(to.x) - i32::from(from.x);
    let dy = i32::from(to.y) - i32::from(from.y);
    match (dx, dy) {
        (..=-1, _) => Direction::West,
        (1.., _) => Direction::East,
        (0, ..=-1) => Direction::North,
        _ => Direction::South,
    }
}

fn creatures_at(positions: &[Position]) -> Vec<u32> {
    with_world(|w| {
        let map = w.map.read();
        positions
            .iter()
            .filter_map(|position| map.get_tile(position))
            .flat_map(|tile| tile.creatures.iter().copied())
            .collect()
    })
    .unwrap_or_default()
}

/// Tiles of `getPositions(caster, variant)` / `getTargets(caster, variant)`.
fn script_positions(combat: &LuaCombatInstance, args: &[LuaValue]) -> Vec<Position> {
    let Some(caster_pos) = args.first().and_then(extract_creature_id).and_then(creature_position)
    else {
        return Vec::new();
    };
    let target_pos = match resolve_combat_spot(args.get(1)) {
        Some(CombatSpot::Position(position)) => position,
        Some(CombatSpot::Creature(id)) => creature_position(id).unwrap_or(caster_pos),
        None => caster_pos,
    };
    affected_positions(combat, caster_pos, target_pos)
}

// ─────────────────────────────────────────────────────────────────────────────
// Helper functions
// ─────────────────────────────────────────────────────────────────────────────

/// Safe conversion from u8 to CombatType. Replaces previous `unsafe transmute`
/// which was UB for any byte not exactly mapping to a variant (the enum has
/// gaps: 14..=254 are invalid; only 0..=13 and 255 are valid).
fn combat_type_from_u8(v: u8) -> CombatType {
    match v {
        0 => CombatType::PhysicalDamage,
        1 => CombatType::EnergyDamage,
        2 => CombatType::EarthDamage,
        3 => CombatType::FireDamage,
        4 => CombatType::UndefinedDamage,
        5 => CombatType::LifeDrain,
        6 => CombatType::ManaDrain,
        7 => CombatType::Healing,
        8 => CombatType::DrownDamage,
        9 => CombatType::IceDamage,
        10 => CombatType::HolyDamage,
        11 => CombatType::DeathDamage,
        12 => CombatType::AgonyDamage,
        13 => CombatType::NeutralDamage,
        _ => CombatType::None,
    }
}

/// Safe conversion from u8 to CombatOrigin. Replaces previous unsafe transmute.
/// Five valid variants (0..=4); anything else collapses to `None`.
fn combat_origin_from_u8(v: u8) -> CombatOrigin {
    match v {
        0 => CombatOrigin::None,
        1 => CombatOrigin::Condition,
        2 => CombatOrigin::Spell,
        3 => CombatOrigin::Melee,
        4 => CombatOrigin::Ranged,
        _ => CombatOrigin::None,
    }
}

/// Inline subset of `combat_validation::can_do_combat_creature` for the Lua
/// AoE path. Returns true if the caster can hit the target.
///
/// Mirrors the gameplay-critical checks from `game/combat_validation.rs`:
/// PZ blocks, secure-mode skull check, party/guild membership, GM bypass.
/// Without this filter, `Combat:execute` with an `area` would damage party
/// members, players in PZ, and unmarked players in secure mode.
fn can_lua_combat_target(
    caster_id: u32,
    target_id: u32,
    target_pos: &crate::utils::definitions::Position,
    aggressive: bool,
) -> bool {
    if caster_id == target_id {
        return false;
    }
    if !aggressive {
        // Healing-style AoE never filters by these rules.
        return true;
    }
    with_world(|w| {
        // GM bypass — group_id >= 2 ignores secure mode / party / guild
        let caster_player = w.players.get(&caster_id);
        if let Some(p) = caster_player {
            if p.group_id >= 2 {
                return true;
            }
        }

        // Target tile checks (PZ, no-PvP)
        if let Some(tile) = w.map.read().get_tile(target_pos) {
            if tile.flags.protection_zone {
                return false;
            }
            if let Some(target_player) = w.players.get(&target_id) {
                if tile.flags.no_pvp_zone && caster_player.is_some() {
                    let _ = target_player;
                    return false;
                }
            }
        }

        if let (Some(a), Some(t)) = (caster_player, w.players.get(&target_id)) {
            // Party membership
            if let (Some(ap), Some(tp)) = (a.party_id, t.party_id) {
                if ap == tp {
                    return false;
                }
            }
            // Guild membership
            if let (Some(ag), Some(tg)) = (a.guild_id, t.guild_id) {
                if ag == tg {
                    return false;
                }
            }
            // Secure mode — non-skulled targets are protected
            if a.secure_mode && t.skull == 0 {
                return false;
            }
        }
        true
    })
    .unwrap_or(true)
}

/// Rotate a 2D area matrix by the caster's facing direction so that a "north
/// facing" beam/cone shoots in the right cardinal direction.
///
/// Matches C++ `AreaCombat::getList` which picks `areas[direction]`.
/// We implement the rotations programmatically: north (default) is 0°,
/// east 90° clockwise, south 180°, west 270°. Diagonals fall back to the
/// nearest cardinal.
fn rotate_combat_area(
    area: &CombatArea,
    direction: crate::utils::definitions::Direction,
) -> CombatArea {
    use crate::utils::definitions::Direction;
    let normalized = match direction {
        Direction::North => Direction::North,
        Direction::East => Direction::East,
        Direction::South => Direction::South,
        Direction::West => Direction::West,
        Direction::NorthEast | Direction::SouthEast => Direction::East,
        Direction::NorthWest | Direction::SouthWest => Direction::West,
    };
    if matches!(normalized, Direction::North) {
        return area.clone();
    }
    let h = area.matrix.len();
    let w = area.matrix.first().map(|r| r.len()).unwrap_or(0);
    let mut out: Vec<Vec<bool>> = match normalized {
        Direction::East => vec![vec![false; h]; w],
        Direction::South => vec![vec![false; w]; h],
        Direction::West => vec![vec![false; h]; w],
        _ => return area.clone(),
    };
    let rotate = |x: usize, y: usize| match normalized {
        Direction::East => (h - 1 - y, x),
        Direction::South => (w - 1 - x, h - 1 - y),
        _ => (y, w - 1 - x),
    };
    for (y, row) in area.matrix.iter().enumerate() {
        for (x, _) in row.iter().enumerate().filter(|(_, hit)| **hit) {
            let (new_x, new_y) = rotate(x, y);
            out[new_y][new_x] = true;
        }
    }
    let (new_cx, new_cy) = rotate(area.center_x, area.center_y);
    CombatArea {
        matrix: out,
        center_x: new_cx,
        center_y: new_cy,
    }
}

fn lua_to_u8(val: &LuaValue) -> u8 {
    match val {
        LuaValue::Integer(v) => *v as u8,
        LuaValue::Number(v) => *v as u8,
        LuaValue::Boolean(true) => 1,
        _ => 0,
    }
}

fn lua_to_u16(val: &LuaValue) -> u16 {
    match val {
        LuaValue::Integer(v) => *v as u16,
        LuaValue::Number(v) => *v as u16,
        _ => 0,
    }
}

fn lua_to_bool(val: &LuaValue) -> bool {
    match val {
        LuaValue::Boolean(v) => *v,
        LuaValue::Integer(v) => *v != 0,
        LuaValue::Number(v) => *v != 0.0,
        _ => false,
    }
}

/// Parse a Lua area table (matrix of 0s and 1s) into a CombatArea.
fn parse_combat_area(table: &LuaTable) -> Option<CombatArea> {
    let mut matrix = Vec::new();
    let mut center_x = 0;
    let mut center_y = 0;

    for row_idx in 1..=20 {
        let row: LuaTable = match table.get(row_idx) {
            Ok(r) => r,
            Err(_) => break,
        };
        let mut row_vec = Vec::new();
        for col_idx in 1..=20 {
            let val: i32 = match row.get(col_idx) {
                Ok(v) => v,
                Err(_) => break,
            };
            // C++ AreaCombat semantics:
            //   1 = hit cell
            //   2 = center, not hit
            //   3 = center and hit
            let is_center = val == 2 || val == 3;
            let is_hit = val == 1 || val == 3;
            if is_center {
                center_x = col_idx - 1;
                center_y = row_idx - 1;
            }
            row_vec.push(is_hit);
        }
        if row_vec.is_empty() {
            break;
        }
        matrix.push(row_vec);
    }

    if matrix.is_empty() {
        return None;
    }

    Some(CombatArea {
        matrix,
        center_x,
        center_y,
    })
}

// ─────────────────────────────────────────────────────────────────────────────
// Registration
// ─────────────────────────────────────────────────────────────────────────────

pub fn register_combat(lua: &Lua) -> LuaResult<()> {
    // CombatDamage userdata
    lua.register_userdata_type::<CombatDamage>(|reg| {
        reg.add_method("getType", |_, cd, ()| Ok(cd.primary_type as u8));
        reg.add_method("getValue", |_, cd, ()| Ok(cd.primary_value));
        reg.add_method("getSecondaryType", |_, cd, ()| Ok(cd.secondary_type as u8));
        reg.add_method("getSecondaryValue", |_, cd, ()| Ok(cd.secondary_value));
        reg.add_method("getTotalDamage", |_, cd, ()| Ok(cd.total_damage()));
        reg.add_method("isCritical", |_, cd, ()| Ok(cd.critical));
        reg.add_method("getOrigin", |_, cd, ()| Ok(cd.origin as u8));
    })?;

    // Combat() — callable constructor that returns LuaCombatInstance UserData
    let combat_meta = lua.create_table()?;
    combat_meta.set(
        "__call",
        lua.create_function(|lua, _args: mlua::Variadic<LuaValue>| {
            Ok(LuaValue::UserData(
                lua.create_userdata(LuaCombatInstance::default())?,
            ))
        })?,
    )?;
    let combat_table = lua.create_table()?;
    combat_table.set_metatable(Some(combat_meta));
    combat_table.set("create", lua.create_function(|_, ()| Ok(LuaNil))?)?;

    // Static methods used by compat.lua (setCombatCallback = Combat.setCallback)
    // These operate on a combat instance passed as first arg
    combat_table.set(
        "setCallback",
        lua.create_function(|lua, args: mlua::Variadic<LuaValue>| {
            if let Some(LuaValue::UserData(ud)) = args.first() {
                if let Ok(mut combat) = ud.borrow_mut::<LuaCombatInstance>() {
                    combat.set_callback(lua, &args[1..]);
                }
            }
            Ok(true)
        })?,
    )?;
    combat_table.set(
        "setParameter",
        lua.create_function(|_, args: mlua::Variadic<LuaValue>| {
            if let Some(LuaValue::UserData(ud)) = args.first() {
                if let Ok(mut combat) = ud.borrow_mut::<LuaCombatInstance>() {
                    let key = args.get(1).cloned().unwrap_or(LuaNil);
                    let val = args.get(2).cloned().unwrap_or(LuaNil);
                    let key_u8: u8 = lua_to_u8(&key);
                    match key_u8 {
                        0 => combat.combat_type = combat_type_from_u8(lua_to_u8(&val)),
                        1 => combat.effect = lua_to_u16(&val),
                        2 => combat.distance_effect = lua_to_u16(&val),
                        3 => combat.block_shield = lua_to_bool(&val),
                        4 => combat.block_armor = lua_to_bool(&val),
                        7 => combat.aggressive = lua_to_bool(&val),
                        8 => combat.dispel = lua_to_u8(&val),
                        9 => combat.use_charges = lua_to_bool(&val),
                        12 => combat.chain_effect = lua_to_u16(&val),
                        _ => {}
                    }
                }
            }
            Ok(true)
        })?,
    )?;
    combat_table.set(
        "setArea",
        lua.create_function(|_, args: mlua::Variadic<LuaValue>| {
            if let Some(LuaValue::UserData(ud)) = args.first() {
                if let Ok(mut combat) = ud.borrow_mut::<LuaCombatInstance>() {
                    if let Some(LuaValue::Table(t)) = args.get(1) {
                        combat.area = parse_combat_area(t);
                    }
                }
            }
            Ok(true)
        })?,
    )?;
    combat_table.set(
        "setFormula",
        lua.create_function(|_, args: mlua::Variadic<LuaValue>| {
            if let Some(LuaValue::UserData(ud)) = args.first() {
                if let Ok(mut combat) = ud.borrow_mut::<LuaCombatInstance>() {
                    combat.set_formula(&args[1..]);
                }
            }
            Ok(true)
        })?,
    )?;
    combat_table.set(
        "setCondition",
        lua.create_function(|_, args: mlua::Variadic<LuaValue>| {
            if let Some(LuaValue::UserData(ud)) = args.first() {
                if let Ok(mut combat) = ud.borrow_mut::<LuaCombatInstance>() {
                    if let Some(LuaValue::UserData(cond_ud)) = args.get(1) {
                        if let Ok(c) = cond_ud.borrow::<Condition>() {
                            combat.condition = Some(c.clone());
                        }
                    }
                }
            }
            Ok(true)
        })?,
    )?;
    combat_table.set(
        "execute",
        lua.create_function(|lua, args: mlua::Variadic<LuaValue>| {
            if let Some(LuaValue::UserData(ud)) = args.first() {
                if let Ok(combat) = ud.borrow::<LuaCombatInstance>() {
                    let remaining: Vec<LuaValue> = args.iter().skip(1).cloned().collect();
                    return execute_combat(lua, &combat, &remaining);
                }
            }
            Ok(true)
        })?,
    )?;

    // Combat.addCondition(combat, condition) — static alias
    combat_table.set(
        "addCondition",
        lua.create_function(|_, args: mlua::Variadic<LuaValue>| {
            if let Some(LuaValue::UserData(ud)) = args.first() {
                if let Ok(mut combat) = ud.borrow_mut::<LuaCombatInstance>() {
                    if let Some(LuaValue::UserData(cond_ud)) = args.get(1) {
                        if let Ok(c) = cond_ud.borrow::<Condition>() {
                            combat.condition = Some(c.clone());
                        }
                    }
                }
            }
            Ok(true)
        })?,
    )?;

    lua.globals().set("Combat", combat_table)?;

    // createCombatArea() — parse matrix into CombatArea
    lua.globals().set(
        "createCombatArea",
        lua.create_function(|_lua, matrix: LuaTable| {
            // Store as userdata or return table — scripts pass it to combat:setArea()
            // Keep as table for compatibility since setArea handles both
            Ok(matrix)
        })?,
    )?;

    // Condition registration moved to condition_lua_functions.rs (single source of truth)

    Ok(())
}

// ─────────────────────────────────────────────────────────────────────────────
// Tests
// ─────────────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::combat::condition::Condition;
    use crate::enums::combat::{ConditionId, ConditionType};
    use mlua::Lua;

    /// Create a fresh Lua VM with combat bindings registered.
    fn setup_lua() -> Lua {
        let lua = Lua::new();
        register_combat(&lua).expect("register_combat");
        lua
    }

    // ── Combat() constructor ────────────────────────────────────────────────

    #[test]
    fn combat_constructor_returns_userdata() {
        let lua = setup_lua();
        let is_ud: bool = lua
            .load("local c = Combat(); return type(c) == 'userdata'")
            .eval()
            .unwrap();
        assert!(is_ud);
    }

    #[test]
    fn combat_constructor_can_be_called_multiple_times() {
        let lua = setup_lua();
        let ok: bool = lua
            .load("local a = Combat(); local b = Combat(); return a ~= nil and b ~= nil")
            .eval()
            .unwrap();
        assert!(ok);
    }

    #[test]
    fn combat_create_returns_nil_legacy_alias() {
        let lua = setup_lua();
        let is_nil: bool = lua.load("return Combat.create() == nil").eval().unwrap();
        assert!(is_nil);
    }

    // ── Combat:setParameter ─────────────────────────────────────────────────

    #[test]
    fn combat_set_parameter_combat_type_returns_true() {
        let lua = setup_lua();
        let r: bool = lua
            .load("local c = Combat(); return c:setParameter(0, 1)")
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn combat_set_parameter_effect() {
        let lua = setup_lua();
        let r: bool = lua
            .load("local c = Combat(); return c:setParameter(1, 5)")
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn combat_set_parameter_distance_effect() {
        let lua = setup_lua();
        let r: bool = lua
            .load("local c = Combat(); return c:setParameter(2, 12)")
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn combat_set_parameter_block_shield_bool_true() {
        let lua = setup_lua();
        let r: bool = lua
            .load("local c = Combat(); return c:setParameter(3, true)")
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn combat_set_parameter_block_armor_int_one() {
        let lua = setup_lua();
        let r: bool = lua
            .load("local c = Combat(); return c:setParameter(4, 1)")
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn combat_set_parameter_aggressive() {
        let lua = setup_lua();
        let r: bool = lua
            .load("local c = Combat(); return c:setParameter(7, false)")
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn combat_set_parameter_dispel() {
        let lua = setup_lua();
        let r: bool = lua
            .load("local c = Combat(); return c:setParameter(8, 4)")
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn combat_set_parameter_use_charges() {
        let lua = setup_lua();
        let r: bool = lua
            .load("local c = Combat(); return c:setParameter(9, true)")
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn combat_set_parameter_unknown_key_does_not_panic() {
        let lua = setup_lua();
        // Unknown keys silently ignored — must still return true
        let r: bool = lua
            .load("local c = Combat(); return c:setParameter(99, 42)")
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn combat_set_parameter_string_key_returns_true_no_op() {
        let lua = setup_lua();
        // Non-numeric key: returns true without applying
        let r: bool = lua
            .load("local c = Combat(); return c:setParameter('foo', 42)")
            .eval()
            .unwrap();
        assert!(r);
    }

    // ── Combat:setFormula ───────────────────────────────────────────────────

    #[test]
    fn combat_set_formula_returns_true() {
        let lua = setup_lua();
        let r: bool = lua
            .load("local c = Combat(); return c:setFormula(1, -1.0, 0.0, -1.5, 0.0)")
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn combat_set_formula_no_args_returns_true() {
        let lua = setup_lua();
        let r: bool = lua
            .load("local c = Combat(); return c:setFormula()")
            .eval()
            .unwrap();
        assert!(r);
    }

    // ── Combat:setArea ──────────────────────────────────────────────────────

    #[test]
    fn combat_set_area_with_matrix() {
        let lua = setup_lua();
        let r: bool = lua
            .load(
                "local c = Combat();
                 local area = {{0,1,0},{1,3,1},{0,1,0}};
                 return c:setArea(area)",
            )
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn combat_set_area_with_nil_returns_true() {
        let lua = setup_lua();
        // Non-table arg ignored, but call doesn't panic
        let r: bool = lua
            .load("local c = Combat(); return c:setArea(nil)")
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn combat_set_area_via_create_combat_area_helper() {
        let lua = setup_lua();
        let r: bool = lua
            .load(
                "local c = Combat();
                 local a = createCombatArea({{0,3,0},{3,3,3},{0,3,0}});
                 return c:setArea(a)",
            )
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn create_combat_area_returns_table() {
        let lua = setup_lua();
        let is_table: bool = lua
            .load("return type(createCombatArea({{1}})) == 'table'")
            .eval()
            .unwrap();
        assert!(is_table);
    }

    // ── Combat:setCallback ──────────────────────────────────────────────────

    #[test]
    fn combat_set_callback_with_string() {
        let lua = setup_lua();
        let r: bool = lua
            .load("local c = Combat(); return c:setCallback(1, 'onGetFormulaValues')")
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn combat_set_callback_with_function_object() {
        let lua = setup_lua();
        let r: bool = lua
            .load("local c = Combat(); return c:setCallback(2, function() return 0,0 end)")
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn combat_set_callback_no_args_returns_true() {
        let lua = setup_lua();
        let r: bool = lua
            .load("local c = Combat(); return c:setCallback()")
            .eval()
            .unwrap();
        assert!(r);
    }

    // ── Combat:setOrigin ────────────────────────────────────────────────────

    #[test]
    fn combat_set_origin_spell() {
        let lua = setup_lua();
        let r: bool = lua
            .load("local c = Combat(); return c:setOrigin(1)")
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn combat_set_origin_clamped_to_max() {
        let lua = setup_lua();
        // Origin > 4 is clamped via .min(4) — must still return true
        let r: bool = lua
            .load("local c = Combat(); return c:setOrigin(99)")
            .eval()
            .unwrap();
        assert!(r);
    }

    // ── Combat:setCondition / addCondition ──────────────────────────────────

    #[test]
    fn combat_set_condition_with_userdata() {
        let lua = setup_lua();
        // Inject a Condition userdata directly via Rust (no register_condition needed)
        let cond = Condition::new(ConditionType::Poison, ConditionId::Default, 5000);
        lua.globals().set("cond", lua.create_userdata(cond).unwrap()).unwrap();
        let r: bool = lua
            .load("local c = Combat(); return c:setCondition(cond)")
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn combat_set_condition_with_nil_returns_true() {
        let lua = setup_lua();
        let r: bool = lua
            .load("local c = Combat(); return c:setCondition(nil)")
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn combat_add_condition_with_userdata() {
        let lua = setup_lua();
        let cond = Condition::new(ConditionType::Fire, ConditionId::Combat, 10000);
        lua.globals().set("cond", lua.create_userdata(cond).unwrap()).unwrap();
        let r: bool = lua
            .load("local c = Combat(); return c:addCondition(cond)")
            .eval()
            .unwrap();
        assert!(r);
    }

    // ── Combat static methods (Combat.setCallback / setParameter / setArea) ──

    #[test]
    fn combat_static_set_parameter_with_instance() {
        let lua = setup_lua();
        let r: bool = lua
            .load("local c = Combat(); return Combat.setParameter(c, 1, 7)")
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn combat_static_set_callback_with_instance() {
        let lua = setup_lua();
        let r: bool = lua
            .load("local c = Combat(); return Combat.setCallback(c, 1, 'onGetFormulaValues')")
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn combat_static_set_area_with_instance() {
        let lua = setup_lua();
        let r: bool = lua
            .load("local c = Combat(); return Combat.setArea(c, {{0,3,0},{3,3,3}})")
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn combat_static_set_formula_returns_true() {
        let lua = setup_lua();
        let r: bool = lua
            .load("local c = Combat(); return Combat.setFormula(c, 1, -1, 0, -2, 0)")
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn combat_static_set_condition_with_userdata() {
        let lua = setup_lua();
        let cond = Condition::new(ConditionType::Energy, ConditionId::Default, 3000);
        lua.globals().set("cond", lua.create_userdata(cond).unwrap()).unwrap();
        let r: bool = lua
            .load("local c = Combat(); return Combat.setCondition(c, cond)")
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn combat_static_add_condition_with_userdata() {
        let lua = setup_lua();
        let cond = Condition::new(ConditionType::Drown, ConditionId::Default, 2000);
        lua.globals().set("cond", lua.create_userdata(cond).unwrap()).unwrap();
        let r: bool = lua
            .load("local c = Combat(); return Combat.addCondition(c, cond)")
            .eval()
            .unwrap();
        assert!(r);
    }

    #[test]
    fn combat_static_methods_with_no_args_no_panic() {
        let lua = setup_lua();
        // Missing first arg path should still return true
        let r: bool = lua.load("return Combat.setParameter()").eval().unwrap();
        assert!(r);
    }

    // ── Combat:execute (no world → returns false) ──────────────────────────

    #[test]
    fn combat_execute_without_world_returns_false() {
        let lua = setup_lua();
        // execute_combat tries with_world() which returns None outside tick context
        let r: bool = lua
            .load("local c = Combat(); return c:execute(1, 2)")
            .eval()
            .unwrap();
        assert!(!r);
    }

    #[test]
    fn combat_execute_no_args_returns_false() {
        let lua = setup_lua();
        let r: bool = lua
            .load("local c = Combat(); return c:execute()")
            .eval()
            .unwrap();
        assert!(!r);
    }

    #[test]
    fn combat_execute_static_no_args_returns_true() {
        let lua = setup_lua();
        // Static execute path: no instance arg → returns true (no-op)
        let r: bool = lua.load("return Combat.execute()").eval().unwrap();
        assert!(r);
    }

    // ── Combat:getPositions / getTargets (no world → empty table) ──────────

    #[test]
    fn combat_get_positions_without_world_returns_empty_table() {
        let lua = setup_lua();
        let len: i64 = lua
            .load("local c = Combat(); return #c:getPositions(1)")
            .eval()
            .unwrap();
        assert_eq!(len, 0);
    }

    #[test]
    fn combat_get_targets_without_world_returns_empty_table() {
        let lua = setup_lua();
        let len: i64 = lua
            .load("local c = Combat(); return #c:getTargets(1, 2)")
            .eval()
            .unwrap();
        assert_eq!(len, 0);
    }

    #[test]
    fn combat_get_positions_no_caster_returns_empty_table() {
        let lua = setup_lua();
        let is_table: bool = lua
            .load("local c = Combat(); return type(c:getPositions()) == 'table'")
            .eval()
            .unwrap();
        assert!(is_table);
    }

    // ── Condition UserData methods (via direct injection) ──────────────────

    #[test]
    fn condition_get_type() {
        let lua = setup_lua();
        let cond = Condition::new(ConditionType::Poison, ConditionId::Default, -1);
        lua.globals().set("cond", lua.create_userdata(cond).unwrap()).unwrap();
        let t: u8 = lua.load("return cond:getType()").eval().unwrap();
        assert_eq!(t, ConditionType::Poison as u8);
    }

    #[test]
    fn condition_get_ticks_default() {
        let lua = setup_lua();
        let cond = Condition::new(ConditionType::Fire, ConditionId::Default, 5000);
        lua.globals().set("cond", lua.create_userdata(cond).unwrap()).unwrap();
        let t: i32 = lua.load("return cond:getTicks()").eval().unwrap();
        assert_eq!(t, 5000);
    }

    #[test]
    fn condition_set_ticks_returns_true() {
        let lua = setup_lua();
        let cond = Condition::new(ConditionType::Fire, ConditionId::Default, 5000);
        lua.globals().set("cond", lua.create_userdata(cond).unwrap()).unwrap();
        let ok: bool = lua.load("return cond:setTicks(8000)").eval().unwrap();
        assert!(ok);
    }

    #[test]
    fn condition_set_ticks_roundtrip() {
        let lua = setup_lua();
        let cond = Condition::new(ConditionType::Fire, ConditionId::Default, 0);
        lua.globals().set("cond", lua.create_userdata(cond).unwrap()).unwrap();
        let t: i32 = lua
            .load("cond:setTicks(1234); return cond:getTicks()")
            .eval()
            .unwrap();
        assert_eq!(t, 1234);
    }

    #[test]
    fn condition_is_permanent_for_negative_ticks() {
        let lua = setup_lua();
        let cond = Condition::new(ConditionType::Haste, ConditionId::Default, -1);
        lua.globals().set("cond", lua.create_userdata(cond).unwrap()).unwrap();
        let p: bool = lua.load("return cond:isPermanent()").eval().unwrap();
        assert!(p);
    }

    #[test]
    fn condition_is_buff_default_false() {
        let lua = setup_lua();
        let cond = Condition::new(ConditionType::Fire, ConditionId::Default, 1000);
        lua.globals().set("cond", lua.create_userdata(cond).unwrap()).unwrap();
        let b: bool = lua.load("return cond:isBuff()").eval().unwrap();
        assert!(!b);
    }

    #[test]
    fn condition_get_sub_id_default_zero() {
        let lua = setup_lua();
        let cond = Condition::new(ConditionType::Fire, ConditionId::Default, 1000);
        lua.globals().set("cond", lua.create_userdata(cond).unwrap()).unwrap();
        let s: u32 = lua.load("return cond:getSubId()").eval().unwrap();
        assert_eq!(s, 0);
    }

    #[test]
    fn condition_set_parameter_ticks() {
        let lua = setup_lua();
        let cond = Condition::new(ConditionType::Fire, ConditionId::Default, 1000);
        lua.globals().set("cond", lua.create_userdata(cond).unwrap()).unwrap();
        // CONDITION_PARAM_TICKS = 2
        let new_ticks: i32 = lua
            .load("cond:setParameter(2, 9999); return cond:getTicks()")
            .eval()
            .unwrap();
        assert_eq!(new_ticks, 9999);
    }

    #[test]
    fn condition_set_parameter_subid() {
        let lua = setup_lua();
        let cond = Condition::new(ConditionType::Fire, ConditionId::Default, 1000);
        lua.globals().set("cond", lua.create_userdata(cond).unwrap()).unwrap();
        // CONDITION_PARAM_SUBID = 45
        let s: u32 = lua
            .load("cond:setParameter(45, 77); return cond:getSubId()")
            .eval()
            .unwrap();
        assert_eq!(s, 77);
    }

    #[test]
    fn condition_set_parameter_buff_spell() {
        let lua = setup_lua();
        let cond = Condition::new(ConditionType::Haste, ConditionId::Default, 5000);
        lua.globals().set("cond", lua.create_userdata(cond).unwrap()).unwrap();
        // CONDITION_PARAM_BUFF_SPELL = 44
        let b: bool = lua
            .load("cond:setParameter(44, 1); return cond:isBuff()")
            .eval()
            .unwrap();
        assert!(b);
    }

    #[test]
    fn condition_set_parameter_unknown_key_returns_true() {
        let lua = setup_lua();
        let cond = Condition::new(ConditionType::Fire, ConditionId::Default, 1000);
        lua.globals().set("cond", lua.create_userdata(cond).unwrap()).unwrap();
        let ok: bool = lua.load("return cond:setParameter(200, 1)").eval().unwrap();
        assert!(ok);
    }

    #[test]
    fn condition_set_formula_returns_true() {
        let lua = setup_lua();
        let cond = Condition::new(ConditionType::Fire, ConditionId::Default, 1000);
        lua.globals().set("cond", lua.create_userdata(cond).unwrap()).unwrap();
        let ok: bool = lua
            .load("return cond:setFormula(0.5, -10.0, 1.0, -20.0)")
            .eval()
            .unwrap();
        assert!(ok);
    }

    #[test]
    fn condition_add_damage_returns_true() {
        let lua = setup_lua();
        let cond = Condition::new(ConditionType::Fire, ConditionId::Default, 1000);
        lua.globals().set("cond", lua.create_userdata(cond).unwrap()).unwrap();
        let ok: bool = lua.load("return cond:addDamage(3, 4000, -50)").eval().unwrap();
        assert!(ok);
    }

    #[test]
    fn condition_set_outfit_int_looktype() {
        let lua = setup_lua();
        let cond = Condition::new(ConditionType::Outfit, ConditionId::Default, 5000);
        lua.globals().set("cond", lua.create_userdata(cond).unwrap()).unwrap();
        let ok: bool = lua.load("return cond:setOutfit(128)").eval().unwrap();
        assert!(ok);
    }

    #[test]
    fn condition_set_outfit_table() {
        let lua = setup_lua();
        let cond = Condition::new(ConditionType::Outfit, ConditionId::Default, 5000);
        lua.globals().set("cond", lua.create_userdata(cond).unwrap()).unwrap();
        let ok: bool = lua
            .load("return cond:setOutfit({lookType=128, lookTypeEx=0})")
            .eval()
            .unwrap();
        assert!(ok);
    }

    #[test]
    fn condition_get_food_ticks_returns_ticks() {
        let lua = setup_lua();
        let cond = Condition::new(ConditionType::Regeneration, ConditionId::Default, 7777);
        lua.globals().set("cond", lua.create_userdata(cond).unwrap()).unwrap();
        let t: i32 = lua.load("return cond:getFoodTicks()").eval().unwrap();
        assert_eq!(t, 7777);
    }

    #[test]
    fn condition_get_food_ticks_zero_when_no_ticks() {
        let lua = setup_lua();
        let cond = Condition::new(ConditionType::Regeneration, ConditionId::Default, -1);
        lua.globals().set("cond", lua.create_userdata(cond).unwrap()).unwrap();
        // ticks = -1 (permanent) → not >0 → returns 0
        let t: i32 = lua.load("return cond:getFoodTicks()").eval().unwrap();
        assert_eq!(t, 0);
    }

    // ── Helpers (lua_to_u8 / lua_to_u16 / lua_to_bool) ─────────────────────

    #[test]
    fn helper_lua_to_u8_integer() {
        let lua = setup_lua();
        let v = lua_to_u8(&LuaValue::Integer(42));
        assert_eq!(v, 42);
        // Use lua to silence unused warning
        let _ = lua;
    }

    #[test]
    fn helper_lua_to_u8_bool_true() {
        assert_eq!(lua_to_u8(&LuaValue::Boolean(true)), 1);
        assert_eq!(lua_to_u8(&LuaValue::Boolean(false)), 0);
    }

    #[test]
    fn helper_lua_to_u8_nil_zero() {
        assert_eq!(lua_to_u8(&LuaValue::Nil), 0);
    }

    #[test]
    fn helper_lua_to_u16_integer() {
        assert_eq!(lua_to_u16(&LuaValue::Integer(60000)), 60000);
    }

    #[test]
    fn helper_lua_to_u16_nil_zero() {
        assert_eq!(lua_to_u16(&LuaValue::Nil), 0);
    }

    #[test]
    fn helper_lua_to_bool_variants() {
        assert!(lua_to_bool(&LuaValue::Boolean(true)));
        assert!(!lua_to_bool(&LuaValue::Boolean(false)));
        assert!(lua_to_bool(&LuaValue::Integer(1)));
        assert!(!lua_to_bool(&LuaValue::Integer(0)));
        assert!(!lua_to_bool(&LuaValue::Nil));
    }

    // ── parse_combat_area ───────────────────────────────────────────────────

    #[test]
    fn parse_combat_area_simple_3x3_with_center() {
        let lua = setup_lua();
        let table = lua
            .load("return {{0,1,0},{1,3,1},{0,1,0}}")
            .eval::<LuaTable>()
            .unwrap();
        let area = parse_combat_area(&table).unwrap();
        assert_eq!(area.matrix.len(), 3);
        assert_eq!(area.matrix[0].len(), 3);
        // Center should be at (1, 1) since 3 was at row=2 col=2 (1-indexed → 0-indexed = 1,1)
        assert_eq!(area.center_x, 1);
        assert_eq!(area.center_y, 1);
        // Center cell is also marked true
        assert!(area.matrix[1][1]);
    }

    #[test]
    fn parse_combat_area_empty_table_returns_none() {
        let lua = setup_lua();
        let table = lua.load("return {}").eval::<LuaTable>().unwrap();
        assert!(parse_combat_area(&table).is_none());
    }

    #[test]
    fn parse_combat_area_center_value_2_recognized() {
        let lua = setup_lua();
        // Center can be marked as 2 too (per source comment)
        let table = lua
            .load("return {{1,2,1}}")
            .eval::<LuaTable>()
            .unwrap();
        let area = parse_combat_area(&table).unwrap();
        assert_eq!(area.center_x, 1);
        assert_eq!(area.center_y, 0);
    }

    // ── extract_creature_id ─────────────────────────────────────────────────

    #[test]
    fn extract_creature_id_from_integer() {
        let id = extract_creature_id(&LuaValue::Integer(42));
        assert_eq!(id, Some(42));
    }

    #[test]
    fn extract_creature_id_from_zero_integer_is_none() {
        let id = extract_creature_id(&LuaValue::Integer(0));
        assert_eq!(id, None);
    }

    #[test]
    fn extract_creature_id_from_negative_is_none() {
        let id = extract_creature_id(&LuaValue::Integer(-1));
        assert_eq!(id, None);
    }

    #[test]
    fn extract_creature_id_from_nil_is_none() {
        let id = extract_creature_id(&LuaValue::Nil);
        assert_eq!(id, None);
    }

    #[test]
    fn extract_creature_id_from_table_with_cid() {
        let lua = setup_lua();
        let t = lua.load("return {_cid=1234}").eval::<LuaTable>().unwrap();
        let id = extract_creature_id(&LuaValue::Table(t));
        assert_eq!(id, Some(1234));
    }

    #[test]
    fn extract_creature_id_from_table_without_cid_is_none() {
        let lua = setup_lua();
        let t = lua.load("return {foo='bar'}").eval::<LuaTable>().unwrap();
        let id = extract_creature_id(&LuaValue::Table(t));
        assert_eq!(id, None);
    }

    // ── LuaCombatInstance defaults ──────────────────────────────────────────

    #[test]
    fn lua_combat_instance_default_aggressive_true() {
        let inst = LuaCombatInstance::default();
        assert!(inst.aggressive);
        assert!(!inst.block_shield);
        assert!(!inst.block_armor);
        assert!(!inst.use_charges);
        assert_eq!(inst.effect, 0);
        assert_eq!(inst.distance_effect, 0);
        assert_eq!(inst.dispel, 0);
        assert!(inst.area.is_none());
        assert!(inst.condition.is_none());
        assert!(inst.value_callback.is_none());
    }

    // ── Chained API usage ───────────────────────────────────────────────────

    #[test]
    fn combat_full_chain_setup_no_panic() {
        let lua = setup_lua();
        let r: bool = lua
            .load(
                "local c = Combat();
                 c:setParameter(0, 1);
                 c:setParameter(1, 5);
                 c:setParameter(2, 12);
                 c:setParameter(3, true);
                 c:setParameter(7, true);
                 c:setFormula(1, -1, 0, -2, 0);
                 c:setArea({{0,1,0},{1,3,1},{0,1,0}});
                 c:setCallback(1, 'onGetFormulaValues');
                 c:setOrigin(1);
                 return true",
            )
            .eval()
            .unwrap();
        assert!(r);
    }
}
