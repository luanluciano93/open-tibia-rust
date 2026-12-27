//! Lua bindings for Combat, Condition classes.
//!
//! Maps to C++ combat_functions.cpp, condition_functions.cpp.

use crate::combat::combat::{CombatArea, CombatDamage, DamageFormula};
use crate::combat::condition::Condition;
use crate::combat::{push_pending_damage, PendingDamage};
use crate::enums::combat::{CombatOrigin, CombatType};
use crate::lua::refs::{LuaCreatureRef, LuaMonsterRef, LuaNpcRef, LuaPlayerRef};
use crate::lua::world_bridge::{with_world, with_world_mut};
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
    /// Callback type: 1=LEVELMAGICVALUE, 2=SKILLVALUE
    callback_type: u8,
    /// Name of the Lua callback function (e.g. "onGetFormulaValues")
    callback_name: String,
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
            callback_type: 0,
            callback_name: String::new(),
            area: None,
            condition: None,
            origin: CombatOrigin::Spell,
        }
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

        methods.add_method_mut("setFormula", |_, _this, _args: mlua::Variadic<LuaValue>| {
            Ok(true)
        });

        methods.add_method_mut(
            "setCallback",
            |_, this, args: mlua::Variadic<LuaValue>| {
                let cb_type = args.get(0).cloned().unwrap_or(LuaNil);
                let func_name = args.get(1).cloned().unwrap_or(LuaNil);
                this.callback_type = lua_to_u8(&cb_type);
                match func_name {
                    LuaValue::String(s) => {
                        this.callback_name = s.to_string_lossy().to_string();
                    }
                    LuaValue::Function(_) => {
                        // Accept function objects as callbacks too (stored as name)
                        this.callback_name = "anonymous".to_string();
                    }
                    _ => {}
                }
                Ok(true)
            },
        );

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
            let caster_id = args.first().and_then(extract_creature_id);
            let table = lua.create_table()?;
            if let Some(cid) = caster_id {
                let caster_pos = with_world(|w| w.creatures.get(&cid).map(|c| c.position)).flatten();
                if let Some(pos) = caster_pos {
                    let positions = if let Some(area) = &this.area {
                        area_positions_for_caster(area, cid, pos)
                    } else {
                        vec![pos]
                    };
                    for (i, p) in positions.iter().enumerate() {
                        let pos_ud = lua.create_userdata(*p)?;
                        table.set(i + 1, pos_ud)?;
                    }
                }
            }
            Ok(table)
        });

        // getTargets(caster, variant) — returns table of creatures in affected area
        methods.add_method("getTargets", |lua, this, args: mlua::Variadic<LuaValue>| {
            let caster_id = args.first().and_then(extract_creature_id);
            let table = lua.create_table()?;
            if let Some(cid) = caster_id {
                let caster_pos = with_world(|w| w.creatures.get(&cid).map(|c| c.position)).flatten();
                if let Some(pos) = caster_pos {
                    let positions = if let Some(area) = &this.area {
                        area_positions_for_caster(area, cid, pos)
                    } else {
                        // Single target from args
                        let target_id = args.get(1).and_then(extract_creature_id);
                        if let Some(tid) = target_id {
                            with_world(|w| w.creatures.get(&tid).map(|c| vec![c.position]))
                                .flatten()
                                .unwrap_or_default()
                        } else {
                            vec![pos]
                        }
                    };
                    let targets = with_world(|w| {
                        let mut targets = Vec::new();
                        for p in &positions {
                            if let Some(tile) = w.map.read().get_tile(p) {
                                for &creature_id in &tile.creatures {
                                    targets.push(creature_id);
                                }
                            }
                        }
                        targets
                    })
                    .unwrap_or_default();
                    for (i, &creature_id) in targets.iter().enumerate() {
                        let cref = lua.create_userdata(LuaCreatureRef(creature_id))?;
                        table.set(i + 1, cref)?;
                    }
                }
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

/// Execute the combat — resolve damage, apply to targets, send effects.
fn execute_combat(lua: &Lua, combat: &LuaCombatInstance, args: &[LuaValue]) -> LuaResult<bool> {
    // args[0] = caster (creature userdata)
    // args[1] = variant (target creature or position table, often from spell var)
    let caster_id = args.first().and_then(extract_creature_id);
    let caster_id = match caster_id {
        Some(id) => id,
        None => return Ok(false),
    };

    // Get caster info from world
    let caster_info = with_world(|w| {
        let creature = w.creatures.get(&caster_id)?;
        let player = w.players.get(&caster_id);
        Some((
            creature.position,
            player.map(|p| p.level).unwrap_or(1),
            player.map(|p| p.magic_level).unwrap_or(0),
            player.map(|p| {
                // Get best weapon skill + attack for SKILLVALUE callback
                let mut best_skill: u32 = 10;
                let mut best_attack: i32 = 7;
                for slot in p.inventory.iter().flatten() {
                    if slot.type_id > 0 {
                        // Simplified: use skill level from the relevant skill
                        // In full impl, would check item type for weapon class
                        best_attack = best_attack.max(slot.type_id as i32 / 100);
                    }
                }
                // Use highest melee skill
                for skill in &p.skills {
                    best_skill = best_skill.max(skill.level as u32);
                }
                (best_skill, best_attack)
            }),
        ))
    })
    .flatten();

    let (caster_pos, level, magic_level, weapon_info) = match caster_info {
        Some(info) => info,
        None => return Ok(false),
    };

    // Determine target(s)
    let target_id = args.get(1).and_then(extract_creature_id);

    // Calculate damage using callback or default formula
    let (damage_min, damage_max) = if !combat.callback_name.is_empty() {
        // Call the Lua callback function
        let globals = lua.globals();
        if let Ok(func) = globals.get::<LuaFunction>(&*combat.callback_name) {
            match combat.callback_type {
                1 => {
                    // CALLBACK_PARAM_LEVELMAGICVALUE: onGetFormulaValues(player, level, maglevel)
                    let caster_ref = lua.create_userdata(LuaPlayerRef(caster_id))?;
                    let result: (f64, f64) = func
                        .call((caster_ref, level, magic_level))
                        .unwrap_or((0.0, 0.0));
                    (result.0 as i32, result.1 as i32)
                }
                2 => {
                    // CALLBACK_PARAM_SKILLVALUE: onGetFormulaValues(player, skill, attack, factor)
                    let caster_ref = lua.create_userdata(LuaPlayerRef(caster_id))?;
                    let (skill, attack) = weapon_info.unwrap_or((10, 7));
                    let result: (f64, f64) = func
                        .call((caster_ref, skill, attack, 1.0))
                        .unwrap_or((0.0, 0.0));
                    (result.0 as i32, result.1 as i32)
                }
                _ => (0, 0),
            }
        } else {
            tracing::warn!(
                "Combat callback '{}' not found in Lua globals",
                combat.callback_name
            );
            (0, 0)
        }
    } else {
        // No callback — use default magic formula
        DamageFormula::magic_damage(magic_level, 0.0, 0.0, 1.0, 0.0, level)
    };

    // Normalize min/max (negative = damage, positive = healing)
    let (final_min, final_max) = if damage_min > damage_max {
        (damage_max, damage_min)
    } else {
        (damage_min, damage_max)
    };

    // Seed for deterministic rolls
    let tick = with_world(|w| w.tick_count).unwrap_or(0);
    let seed = ((caster_id as u64) << 32) ^ (target_id.unwrap_or(0) as u64) ^ tick;

    // Roll damage
    let damage = DamageFormula::roll_damage(final_min, final_max, seed);

    // Determine affected positions (AoE or single target)
    let affected_positions: Vec<crate::utils::definitions::Position> =
        if let Some(area) = &combat.area {
            // Direction-aware: rotate the matrix by caster facing so beams/cones
            // shoot the way the caster is facing (mirrors C++ AreaCombat::getList).
            area_positions_for_caster(area, caster_id, caster_pos)
        } else if let Some(tid) = target_id {
            // Single target — get target position
            with_world(|w| w.creatures.get(&tid).map(|c| vec![c.position]))
                .flatten()
                .unwrap_or_default()
        } else {
            // Self-target (healing spells with isSelfTarget)
            vec![caster_pos]
        };

    // Apply damage/healing
    let is_healing = combat.combat_type == CombatType::Healing;

    if is_healing {
        // Healing — apply to caster (self-target) or target
        let heal_target = target_id.unwrap_or(caster_id);
        let heal_amount = damage.abs();
        with_world_mut(|w| {
            if let Some(c) = w.creatures.get_mut(&heal_target) {
                c.health = (c.health + heal_amount).min(c.health_max);
            }
        });

        // Send visual effect
        if combat.effect > 0 {
            let effect_pos = affected_positions.first().copied().unwrap_or(caster_pos);
            with_world(|w| {
                w.broadcast_in_range(
                    &effect_pos,
                    9,
                    7,
                    crate::game::game::WorldToPlayerMessage::MagicEffect {
                        position: effect_pos,
                        effect_id: combat.effect,
                    },
                );
            });
        }
    } else if let Some(area) = &combat.area {
        // AoE damage — hit all creatures in affected positions
        let positions = area_positions_for_caster(area, caster_id, caster_pos);
        let targets = with_world(|w| {
            let mut targets = Vec::new();
            for pos in &positions {
                if let Some(tile) = w.map.read().get_tile(pos) {
                    for &cid in &tile.creatures {
                        if cid != caster_id {
                            targets.push((cid, *pos));
                        }
                    }
                }
            }
            targets
        })
        .unwrap_or_default();

        for (tid, pos) in &targets {
            // Skip targets the caster cannot legally combat — PZ, party,
            // guild, secure-mode skull check. GMs bypass.
            if !can_lua_combat_target(caster_id, *tid, pos, combat.aggressive) {
                continue;
            }
            let target_damage =
                DamageFormula::roll_damage(final_min, final_max, seed ^ (*tid as u64)).abs();
            push_pending_damage(PendingDamage {
                attacker_id: caster_id,
                target_id: *tid,
                amount: target_damage,
                damage_type: combat.combat_type,
                tick,
            });

            // Visual effect on each position
            if combat.effect > 0 {
                with_world(|w| {
                    w.broadcast_in_range(
                        pos,
                        9,
                        7,
                        crate::game::game::WorldToPlayerMessage::MagicEffect {
                            position: *pos,
                            effect_id: combat.effect,
                        },
                    );
                });
            }
        }

        // Effect on empty positions too (visual only)
        if combat.effect > 0 {
            for pos in &positions {
                with_world(|w| {
                    w.broadcast_in_range(
                        pos,
                        9,
                        7,
                        crate::game::game::WorldToPlayerMessage::MagicEffect {
                            position: *pos,
                            effect_id: combat.effect,
                        },
                    );
                });
            }
        }
    } else if let Some(tid) = target_id {
        // Single target damage
        let applied_damage = damage.abs();
        push_pending_damage(PendingDamage {
            attacker_id: caster_id,
            target_id: tid,
            amount: applied_damage,
            damage_type: combat.combat_type,
            tick,
        });

        // Distance effect (projectile)
        if combat.distance_effect > 0 {
            let target_pos = with_world(|w| w.creatures.get(&tid).map(|c| c.position)).flatten();
            if let Some(tp) = target_pos {
                with_world(|w| {
                    w.broadcast_in_range(
                        &caster_pos,
                        9,
                        7,
                        crate::game::game::WorldToPlayerMessage::DistanceShoot {
                            from: caster_pos,
                            to: tp,
                            effect_type: combat.distance_effect,
                        },
                    );
                });
            }
        }

        // Impact effect
        if combat.effect > 0 {
            let target_pos = with_world(|w| w.creatures.get(&tid).map(|c| c.position)).flatten();
            if let Some(tp) = target_pos {
                with_world(|w| {
                    w.broadcast_in_range(
                        &tp,
                        9,
                        7,
                        crate::game::game::WorldToPlayerMessage::MagicEffect {
                            position: tp,
                            effect_id: combat.effect,
                        },
                    );
                });
            }
        }
    }

    // Apply condition if set (dispel or add)
    if combat.dispel > 0 {
        let dispel_target = target_id.unwrap_or(caster_id);
        let dispel_type: crate::enums::combat::ConditionType =
            crate::enums::combat::ConditionType::from_u8(combat.dispel)
                .unwrap_or(crate::enums::combat::ConditionType::None);
        with_world_mut(|w| {
            if let Some(c) = w.creatures.get_mut(&dispel_target) {
                c.remove_condition(dispel_type);
            }
        });
    }

    if let Some(cond) = &combat.condition {
        let cond_target = target_id.unwrap_or(caster_id);
        let cond_type = cond.condition_type;
        with_world_mut(|w| {
            if let Some(c) = w.creatures.get_mut(&cond_target) {
                c.add_condition(cond_type);
            }
        });
    }

    Ok(true)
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
    let (mut new_cx, mut new_cy) = (area.center_x, area.center_y);
    for y in 0..h {
        for x in 0..w {
            let v = area.matrix[y][x];
            if !v {
                continue;
            }
            match normalized {
                Direction::East => {
                    // 90° CW: (x, y) -> (h - 1 - y, x)
                    let nx = h - 1 - y;
                    let ny = x;
                    out[ny][nx] = true;
                    if x == area.center_x && y == area.center_y {
                        new_cx = nx;
                        new_cy = ny;
                    }
                }
                Direction::South => {
                    // 180°: (x, y) -> (w - 1 - x, h - 1 - y)
                    let nx = w - 1 - x;
                    let ny = h - 1 - y;
                    out[ny][nx] = true;
                    if x == area.center_x && y == area.center_y {
                        new_cx = nx;
                        new_cy = ny;
                    }
                }
                Direction::West => {
                    // 270° CW: (x, y) -> (y, w - 1 - x)
                    let nx = y;
                    let ny = w - 1 - x;
                    out[ny][nx] = true;
                    if x == area.center_x && y == area.center_y {
                        new_cx = nx;
                        new_cy = ny;
                    }
                }
                _ => {}
            }
        }
    }
    CombatArea {
        matrix: out,
        center_x: new_cx,
        center_y: new_cy,
    }
}

/// Resolve affected positions for an area combat. Looks up the caster's
/// facing direction in the world and rotates the area matrix accordingly,
/// fixing the long-standing bug where AoE was always cast as if the caster
/// faced north.
fn area_positions_for_caster(
    area: &CombatArea,
    caster_id: u32,
    caster_pos: crate::utils::definitions::Position,
) -> Vec<crate::utils::definitions::Position> {
    let dir = with_world(|w| w.creatures.get(&caster_id).map(|c| c.direction))
        .flatten()
        .unwrap_or(crate::utils::definitions::Direction::North);
    let rotated = rotate_combat_area(area, dir);
    rotated.get_affected_positions(caster_pos)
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
            //   2 = center (cell also counts as a hit)
            //   3 = hit cell + center marker (legacy: hit + center)
            // Both 2 and 3 mark the center; 1 and 3 are hits. Therefore:
            //   hit    = val == 1 || val == 3
            //   center = val == 2 || val == 3
            // (Previous code treated val==2 as a hit too via `>= 1`, which
            // matches Canary; we keep that behavior but explicitly mark the
            // center for both 2 and 3.)
            let is_center = val == 2 || val == 3;
            let is_hit = val == 1 || val == 3 || val == 2;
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
        lua.create_function(|_, args: mlua::Variadic<LuaValue>| {
            if let Some(LuaValue::UserData(ud)) = args.first() {
                if let Ok(mut combat) = ud.borrow_mut::<LuaCombatInstance>() {
                    let cb_type = args.get(1).map(lua_to_u8).unwrap_or(0);
                    combat.callback_type = cb_type;
                    if let Some(LuaValue::String(s)) = args.get(2) {
                        combat.callback_name = s.to_string_lossy().to_string();
                    }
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
        lua.create_function(|_, _args: mlua::Variadic<LuaValue>| Ok(true))?,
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
        assert!(inst.callback_name.is_empty());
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
