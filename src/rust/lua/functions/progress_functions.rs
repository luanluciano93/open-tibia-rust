//! Player methods of the progress systems: Wheel of Destiny.
//!
//! Spell scripts get the caster as `Player` or as `Creature`, so both types
//! receive the methods.

use crate::creatures::player::wheel::WheelOnThink;
use crate::game::game::{send_stats_update, GameWorld};
use crate::lua::world_bridge::{with_world, with_world_mut};
use mlua::prelude::*;
use mlua::Variadic;

fn text(args: &Variadic<LuaValue>, index: usize) -> Option<String> {
    match args.get(index)? {
        LuaValue::String(text) => Some(text.to_string_lossy().to_string()),
        _ => None,
    }
}

fn number(args: &Variadic<LuaValue>, index: usize) -> Option<i64> {
    match args.get(index)? {
        LuaValue::Integer(value) => Some(*value),
        LuaValue::Number(value) => Some(*value as i64),
        _ => None,
    }
}

/// `true`, or a number other than 0.
fn truth(args: &Variadic<LuaValue>, index: usize) -> bool {
    match args.get(index) {
        Some(LuaValue::Boolean(value)) => *value,
        _ => number(args, index).is_some_and(|value| value != 0),
    }
}

fn known_spell(name: &str) -> bool {
    crate::game::spell_registry::find_spell_by_name(name).is_some()
}

fn set_wheel(player_id: u32, change: impl FnOnce(&mut crate::creatures::player::wheel::PlayerWheel)) {
    with_world_mut(|world: &mut GameWorld| {
        if let Some(player) = world.players.get_mut(&player_id) {
            change(&mut player.wheel);
        }
    });
}

pub fn add_wheel_methods<T: 'static, M: LuaUserDataMethods<T>>(methods: &mut M, id: fn(&T) -> u32) {
    // player:instantSkillWOD(name[, value])
    methods.add_method("instantSkillWOD", move |_, this, args: Variadic<LuaValue>| {
        let name = text(&args, 0).unwrap_or_default();
        if args.len() < 2 {
            return Ok(with_world(|world| {
                Some(LuaValue::Boolean(world.players.get(&id(this))?.wheel.instant(&name)))
            })
            .flatten()
            .unwrap_or(LuaValue::Boolean(false)));
        }
        set_wheel(id(this), |wheel| wheel.set_instant(&name, truth(&args, 1)));
        Ok(LuaValue::Boolean(true))
    });
    // player:upgradeSpellsWOD(name[, add])
    methods.add_method("upgradeSpellsWOD", move |_, this, args: Variadic<LuaValue>| {
        let Some(name) = text(&args, 0) else { return Ok(LuaValue::Nil) };
        if args.len() < 2 {
            let grade = with_world(|world| {
                Some(world.players.get(&id(this))?.wheel.spell_grade(&name))
            });
            return Ok(LuaValue::Integer(grade.flatten().unwrap_or(0).into()));
        }
        set_wheel(id(this), |wheel| {
            if truth(&args, 1) {
                wheel.upgrade_spell(&name);
            } else {
                wheel.downgrade_spell(&name);
            }
        });
        Ok(LuaValue::Boolean(true))
    });
    // player:revelationStageWOD(name[, set])
    methods.add_method("revelationStageWOD", move |_, this, args: Variadic<LuaValue>| {
        let Some(name) = text(&args, 0) else { return Ok(LuaValue::Nil) };
        if args.len() < 2 {
            let stage = with_world(|world| {
                Some(world.players.get(&id(this))?.wheel.stage_by_name(&name))
            });
            return Ok(LuaValue::Integer(stage.flatten().unwrap_or(0).into()));
        }
        set_wheel(id(this), |wheel| wheel.set_instant(&name, truth(&args, 1)));
        Ok(LuaValue::Boolean(true))
    });
    methods.add_method("getWheelSpellAdditionalArea", move |_, this, name: String| {
        if !known_spell(&name) {
            tracing::error!("getWheelSpellAdditionalArea: spell '{name}' not found");
            return Ok(false);
        }
        Ok(with_world(|world| {
            Some(world.players.get(&id(this))?.wheel.spell_additional_area(&name))
        })
        .flatten()
        .unwrap_or(false))
    });
    methods.add_method("getWheelSpellAdditionalTarget", move |_, this, name: String| {
        Ok(with_world(|world| {
            Some(world.players.get(&id(this))?.wheel.spell_additional_target(&name))
        })
        .flatten()
        .unwrap_or(0))
    });
    methods.add_method("getWheelSpellAdditionalDuration", move |_, this, name: String| {
        Ok(with_world(|world| {
            Some(world.players.get(&id(this))?.wheel.spell_additional_duration(&name))
        })
        .flatten()
        .unwrap_or(0))
    });
    // player:avatarTimer([value])
    methods.add_method("avatarTimer", move |_, this, args: Variadic<LuaValue>| {
        let timer = WheelOnThink::AvatarSpell as usize;
        let Some(value) = number(&args, 0) else {
            let value = with_world(|world| {
                Some(world.players.get(&id(this))?.wheel.get_on_think_timer(timer))
            });
            return Ok(LuaValue::Integer(value.flatten().unwrap_or(0)));
        };
        set_wheel(id(this), |wheel| wheel.set_on_think_timer(timer, value));
        Ok(LuaValue::Boolean(true))
    });
    // player:onThinkWheelOfDestiny([force = false])
    methods.add_method("onThinkWheelOfDestiny", move |_, this, args: Variadic<LuaValue>| {
        with_world_mut(|world| world.think_wheel(id(this), truth(&args, 0)));
        Ok(true)
    });
    methods.add_method("reloadData", move |_, this, ()| {
        with_world(|world| {
            world.send_skills_update(id(this));
            send_stats_update(world, id(this));
            world.send_gift_of_life_cooldown(id(this));
        });
        Ok(true)
    });
}
