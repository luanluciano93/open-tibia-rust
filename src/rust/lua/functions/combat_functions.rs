//! `Combat` and the combat functions of the scripts.
//!
//! Maps to C++ `combat_functions.cpp` and to the `do*Combat*` functions of
//! `global_functions.cpp`. Nothing lands here: every call queues a
//! [`Cast`], see `game/cast.rs`.

use std::rc::Rc;

use mlua::prelude::*;

use crate::combat::area::CombatArea;
use crate::combat::normal_random;
use crate::creatures::monster::spell::{combat_type, condition_type};
use crate::enums::combat::{CombatOrigin, CombatType};
use crate::game::cast::{self, Aim, Cast, Chain, CombatSpec, Factors, Formula, EFFECT_POFF};
use crate::game::condition_system::Condition;
use crate::game::hit::{show_effect, NOBODY};
use crate::game::spell_cast::{
    VARIANT_NUMBER, VARIANT_POSITION, VARIANT_STRING, VARIANT_TARGET_POSITION,
};
use crate::lua::functions::condition_lua_functions::LuaCondition;
use crate::lua::functions::position_functions::make_position_table;
use crate::lua::functions::value::{number, text, truthy};
use crate::lua::refs::{LuaCreatureRef, LuaMonsterRef, LuaNpcRef, LuaPlayerRef};
use crate::lua::world_bridge::with_world;
use crate::utils::definitions::{CreatureId, Position};

type Args = mlua::Variadic<LuaValue>;

/// What `createCombatArea` returns.
struct LuaArea(CombatArea);

impl LuaUserData for LuaArea {}

fn area_of(value: &LuaValue) -> Option<CombatArea> {
    match value {
        LuaValue::UserData(area) => Some(area.borrow::<LuaArea>().ok()?.0.clone()),
        LuaValue::Table(rows) => Some(CombatArea::from_rows(&rows_of(rows)?, None)),
        _ => None,
    }
}

fn rows_of(table: &LuaTable) -> Option<Vec<Vec<u8>>> {
    let row = |row: LuaTable| {
        let cells = row.sequence_values::<LuaValue>();
        cells.map(|cell| Some(number(&cell.ok()?) as u8)).collect::<Option<Vec<_>>>()
    };
    let rows: Vec<Vec<u8>> =
        table.sequence_values::<LuaTable>().map(|cells| row(cells.ok()?)).collect::<Option<_>>()?;
    Some(rows).filter(|rows| !rows.is_empty())
}

fn condition_of(value: Option<&LuaValue>) -> Option<Condition> {
    let LuaValue::UserData(condition) = value? else {
        return None;
    };
    Some(condition.borrow::<LuaCondition>().ok()?.condition.clone())
}

fn origin_of(value: Option<&LuaValue>) -> CombatOrigin {
    match value {
        None | Some(LuaValue::Nil) => CombatOrigin::Spell,
        Some(value) => CombatOrigin::from_u8(number(value) as u8).unwrap_or(CombatOrigin::None),
    }
}

/// Number of an argument, 0 when it is not there.
fn int(args: &[LuaValue], index: usize) -> i64 {
    args.get(index).map_or(0, number)
}

fn float(value: Option<&LuaValue>) -> f64 {
    match value {
        Some(LuaValue::Integer(value)) => *value as f64,
        Some(LuaValue::Number(value)) => *value,
        _ => 0.0,
    }
}

// ── Combat ───────────────────────────────────────────────────────────────────

/// The spec is shared with the casts waiting to land.
#[derive(Debug, Clone, Default)]
struct LuaCombat(Rc<CombatSpec>);

impl LuaCombat {
    fn spec(&mut self) -> &mut CombatSpec {
        Rc::make_mut(&mut self.0)
    }

    /// C++ `Combat::setParam`.
    fn set_parameter(&mut self, key: i64, value: &LuaValue) {
        let spec = self.spec();
        let value = match value {
            LuaValue::Boolean(value) => i64::from(*value),
            value => number(value),
        };
        let (flag, id) = (value != 0, value as u16);
        match key {
            0 => spec.kind = combat_type(value),
            1 => spec.effect = id,
            2 => spec.distance_effect = id,
            3 => spec.blocked_by_shield = flag,
            4 => spec.blocked_by_armor = flag,
            5 => spec.top_most = flag,
            6 => spec.item_id = id,
            7 => spec.aggressive = flag,
            8 => spec.dispel = condition_type(value),
            9 => spec.use_charges = flag,
            10 => spec.cast_sound = id,
            11 => spec.impact_sound = id,
            12 => spec.chain_effect = id,
            _ => {}
        }
    }

    /// C++ `Combat::setPlayerCombatValues`.
    fn set_formula(&mut self, args: &[LuaValue]) {
        let factor = |index| float(args.get(index));
        let factors = Factors { min_a: factor(1), min_b: factor(2), max_a: factor(3), max_b: factor(4) };
        self.spec().formula = match int(args, 0) {
            1 => Formula::LevelMagic(factors),
            2 => Formula::Skill(factors),
            3 => Formula::Range(factors.min_a as i32, factors.max_a as i32),
            _ => Formula::None,
        };
    }

    /// The function is kept, not its name: every spell file defines a global
    /// with the same one.
    fn set_callback(&mut self, lua: &Lua, args: &[LuaValue]) -> LuaResult<bool> {
        let function = match args.get(1) {
            Some(LuaValue::Function(function)) => function.clone(),
            name => {
                let name = name.map(text).unwrap_or_default();
                let Some(function) = lua.globals().get::<Option<LuaFunction>>(name.as_str())? else {
                    tracing::error!("Combat:setCallback: no function called '{name}'");
                    return Ok(false);
                };
                function
            }
        };
        let spec = self.spec();
        match int(args, 0) {
            0 => spec.formula = Formula::LevelMagicScript(function),
            1 => spec.formula = Formula::SkillScript(function),
            2 => spec.on_tile = Some(function),
            3 => spec.on_target = Some(function),
            4 => spec.chain = Some(Chain::Script(function)),
            5 => spec.chain_picker = Some(function),
            _ => return Ok(false),
        }
        Ok(true)
    }

    fn add_condition(&mut self, condition: &LuaValue) -> Option<bool> {
        let condition = condition_of(Some(condition))?;
        self.spec().conditions.push(condition);
        Some(true)
    }

    /// C++ `luaCombatExecute`.
    fn execute(&self, args: &[LuaValue]) -> bool {
        let Some(caster) = args.first().and_then(extract_creature_id) else {
            return false;
        };
        let Some(variant) = args.get(1).and_then(Aimed::read) else {
            tracing::error!("Combat:execute: variant not found");
            return false;
        };
        let has_area = self.0.area.is_some();
        with_world(|world| {
            if !world.creatures.contains_key(&caster) {
                return false;
            }
            let position_of = |id| world.creatures.get(&id).map(|creature| creature.position);
            let aim = match &variant.at {
                At::Creature(id) => match position_of(*id) {
                    Some(position) if has_area => Aim::Position(position),
                    Some(_) => Aim::Creature(*id),
                    None => return false,
                },
                At::Name(name) => {
                    let found = world.players.keys().find(|id| {
                        world.creatures.get(id).is_some_and(|c| c.name.eq_ignore_ascii_case(name))
                    });
                    match found {
                        Some(id) => Aim::Creature(*id),
                        None => return false,
                    }
                }
                At::TargetPosition(position) if !has_area => {
                    if let Some(from) = position_of(caster) {
                        cast::show_shot(world, caster, from, *position, self.0.distance_effect);
                    }
                    show_effect(world, *position, EFFECT_POFF);
                    return true;
                }
                At::Position(position) | At::TargetPosition(position) => Aim::Position(*position),
            };
            let cast = Cast::new(world, caster, aim, self.0.clone())
                .named(variant.instant.clone(), variant.rune.clone());
            cast::queue(world, cast)
        })
        .unwrap_or(false)
    }

    /// Tiles a cast would reach.
    fn positions(&self, args: &[LuaValue]) -> Vec<Position> {
        let caster = args.first().and_then(extract_creature_id);
        let variant = args.get(1).and_then(Aimed::read);
        with_world(|world| {
            let position_of = |id| world.creatures.get(&id).map(|creature| creature.position);
            let from = position_of(caster?)?;
            let to = match variant.map(|variant| variant.at) {
                Some(At::Creature(id)) => position_of(id)?,
                Some(At::Position(position) | At::TargetPosition(position)) => position,
                _ => from,
            };
            Some(match &self.0.area {
                Some(area) => area.tiles(&world.map.read(), from, to),
                None => vec![to],
            })
        })
        .flatten()
        .unwrap_or_default()
    }
}

impl LuaUserData for LuaCombat {
    fn add_methods<M: LuaUserDataMethods<Self>>(methods: &mut M) {
        methods.add_method_mut("setParameter", |_, this, (key, value): (LuaValue, LuaValue)| {
            this.set_parameter(number(&key), &value);
            Ok(true)
        });
        methods.add_method_mut("setFormula", |_, this, args: Args| {
            this.set_formula(&args);
            Ok(true)
        });
        methods.add_method_mut("setArea", |_, this, area: LuaValue| {
            let Some(area) = area_of(&area) else {
                tracing::error!("Combat:setArea: area not found");
                return Ok(None);
            };
            this.spec().area = Some(area);
            Ok(Some(true))
        });
        methods.add_method_mut("addCondition", |_, this, value: LuaValue| Ok(this.add_condition(&value)));
        methods.add_method_mut("setCondition", |_, this, value: LuaValue| Ok(this.add_condition(&value)));
        methods.add_method_mut("setCallback", |lua, this, args: Args| this.set_callback(lua, &args));
        methods.add_method_mut("setOrigin", |_, this, value: LuaValue| {
            this.spec().origin = origin_of(Some(&value));
            Ok(true)
        });
        methods.add_method("execute", |_, this, args: Args| Ok(this.execute(&args)));
        // The library of the datapack collects these while the combat runs, but
        // here it only runs after the script.
        methods.add_method("getPositions", |lua, this, args: Args| {
            let table = lua.create_table()?;
            for position in this.positions(&args) {
                table.push(make_position_table(lua, position)?)?;
            }
            Ok(table)
        });
        methods.add_method("getTargets", |lua, this, args: Args| {
            let tiles = this.positions(&args);
            let targets = with_world(|world| {
                let here = |tile: &Position| world.positions.get(&(tile.x, tile.y, tile.z));
                tiles.iter().filter_map(here).flatten().copied().collect::<Vec<_>>()
            });
            let table = lua.create_table()?;
            for target in targets.unwrap_or_default() {
                table.push(crate::lua::creature_events::creature_value(lua, Some(target)))?;
            }
            Ok(table)
        });
    }
}

// ── Variants ─────────────────────────────────────────────────────────────────

/// C++ `LuaVariant`.
struct Aimed {
    at: At,
    instant: String,
    rune: String,
}

enum At {
    Creature(CreatureId),
    Name(String),
    Position(Position),
    TargetPosition(Position),
}

impl Aimed {
    /// A `Variant`, or what one is made from.
    fn read(value: &LuaValue) -> Option<Self> {
        let plain = |at| Self { at, instant: String::new(), rune: String::new() };
        if let Some(id) = extract_creature_id(value) {
            return Some(plain(At::Creature(id)));
        }
        let table = match value {
            LuaValue::String(name) => return Some(plain(At::Name(name.to_string_lossy()))),
            LuaValue::Number(id) if *id > 0.0 => return Some(plain(At::Creature(*id as u32))),
            LuaValue::Table(table) => table,
            _ => return position(value).map(|position| plain(At::Position(position))),
        };
        let kind = table.raw_get::<Option<u8>>("type").ok()?;
        let Some(kind) = kind else {
            return position(value).map(|position| plain(At::Position(position)));
        };
        let place = || position(&table.raw_get("pos").ok()?);
        let at = match kind {
            VARIANT_NUMBER => At::Creature(table.raw_get("number").ok()?),
            VARIANT_STRING => At::Name(table.raw_get("string").ok()?),
            VARIANT_POSITION => At::Position(place()?),
            VARIANT_TARGET_POSITION => At::TargetPosition(place()?),
            _ => return None,
        };
        let name = |field: &str| table.raw_get::<Option<String>>(field).ok().flatten().unwrap_or_default();
        Some(Self { at, instant: name("instantName"), rune: name("runeName") })
    }
}

fn position(value: &LuaValue) -> Option<Position> {
    crate::lua::functions::game_functions::position_from_lua(value).ok().flatten()
}

/// Extract creature ID from various Lua types (UserData ref, table with _cid, integer).
pub(crate) fn extract_creature_id(val: &LuaValue) -> Option<u32> {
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

// ── Global functions ─────────────────────────────────────────────────────────

/// Queue a cast of a `do*Combat*` function. `at` is the position and the area,
/// or the target.
fn cast_for(name: &str, args: &[LuaValue], aim: Aim, spec: CombatSpec, spells: [String; 2]) -> bool {
    let caster = match args.first() {
        Some(value) if extract_creature_id(value).is_none() && !is_zero(value) => None,
        Some(value) => Some(extract_creature_id(value).unwrap_or(NOBODY)),
        None => None,
    };
    with_world(|world| {
        let known = |id: CreatureId| world.creatures.contains_key(&id);
        let caster = caster.filter(|id| *id == NOBODY || known(*id));
        let target_is_there = !matches!(aim, Aim::Creature(id) if !known(id));
        let (Some(caster), true) = (caster, target_is_there) else {
            tracing::error!("{name}: creature not found");
            return false;
        };
        let [instant, rune] = spells;
        cast::queue(world, Cast::new(world, caster, aim, Rc::new(spec)).named(instant, rune))
    })
    .unwrap_or(false)
}

fn is_zero(value: &LuaValue) -> bool {
    matches!(value, LuaValue::Integer(0)) || matches!(value, LuaValue::Number(id) if *id == 0.0)
}

/// Read what the function acts on: `(position, area)` at `index`, or a target.
fn aim_of(name: &str, args: &[LuaValue], index: usize, area: bool) -> Option<(Aim, Option<CombatArea>)> {
    if !area {
        let target = args.get(index).and_then(extract_creature_id);
        if target.is_none() {
            tracing::error!("{name}: creature not found");
        }
        return Some((Aim::Creature(target?), None));
    }
    let center = args.get(index).and_then(position).unwrap_or_default();
    let shape = args.get(index + 1).unwrap_or(&LuaValue::Nil);
    let found = area_of(shape);
    if found.is_none() && !matches!(shape, LuaValue::Nil) && !is_zero(shape) {
        tracing::error!("{name}: area not found");
        return None;
    }
    Some((Aim::Position(center), found))
}

fn spell_names(args: &[LuaValue], index: usize) -> [String; 2] {
    let name = |index: usize| args.get(index).map(text).unwrap_or_default();
    [name(index), name(index + 1)]
}

/// `do(Area|Target)Combat(Health|Mana)`. `kind` is `None` when it is an
/// argument.
fn deal(name: &str, args: &[LuaValue], area: bool, kind: Option<CombatType>) -> bool {
    // (cid, type, position, area, ...) or (cid, target, type, ...), and the
    // type is not there for the mana.
    let has_type = usize::from(kind.is_none());
    let at = if area { 1 + has_type } else { 1 };
    let Some((aim, shape)) = aim_of(name, args, at, area) else {
        return false;
    };
    let kind = kind.unwrap_or_else(|| combat_type(int(args, if area { 1 } else { 2 })));
    let next = 2 + usize::from(area) + has_type;
    let (min, max) = (int(args, next) as i32, int(args, next + 1) as i32);
    let value = normal_random(min, max);
    let gives = kind == CombatType::Healing || (kind == CombatType::ManaDrain && value > 0);
    let spec = CombatSpec {
        kind,
        origin: origin_of(args.get(next + 3)),
        formula: Formula::Given(value),
        effect: int(args, next + 2) as u16,
        aggressive: area || !gives,
        area: shape,
        ..CombatSpec::default()
    };
    cast_for(name, args, aim, spec, spell_names(args, next + 4))
}

/// `do(Area|Target)Combat(Condition|Dispel)`.
fn touch(name: &str, args: &[LuaValue], area: bool, dispel: bool) -> bool {
    let Some((aim, area_shape)) = aim_of(name, args, 1, area) else {
        return false;
    };
    let next = 2 + usize::from(area);
    let mut spec =
        CombatSpec { effect: int(args, next + 1) as u16, area: area_shape, ..CombatSpec::default() };
    if dispel {
        spec.dispel = condition_type(int(args, next));
    } else if let Some(condition) = condition_of(args.get(next)) {
        spec.conditions.push(condition);
    } else {
        tracing::error!("{name}: condition not found");
        return false;
    }
    cast_for(name, args, aim, spec, Default::default())
}

pub fn register_combat(lua: &Lua) -> LuaResult<()> {
    let globals = lua.globals();
    globals.set("__createCombat", lua.create_function(|_, _: Args| Ok(LuaCombat::default()))?)?;
    // `Combat.setArea(combat, area)` is as common as `combat:setArea(area)`.
    lua.load(
        r#"
        local create = __createCombat
        __createCombat = nil
        Combat = setmetatable({}, { __call = function() return create() end })
        local names = { "setParameter", "setFormula", "setArea", "addCondition", "setCondition",
            "setCallback", "setOrigin", "execute", "getPositions", "getTargets" }
        for _, name in ipairs(names) do
            Combat[name] = function(self, ...) return self[name](self, ...) end
        end
        "#,
    )
    .set_name("=Combat")
    .exec()?;

    globals.set(
        "createCombatArea",
        lua.create_function(|_, (area, diagonal): (LuaValue, LuaValue)| {
            let rows = |value: &LuaValue| value.as_table().and_then(rows_of);
            let Some(area) = rows(&area) else {
                tracing::error!("createCombatArea: invalid area table");
                return Ok(None);
            };
            if truthy(&diagonal) && rows(&diagonal).is_none() {
                tracing::error!("createCombatArea: invalid extended area table");
                return Ok(None);
            }
            Ok(Some(LuaArea(CombatArea::from_rows(&area, rows(&diagonal).as_deref()))))
        })?,
    )?;

    let mana = Some(CombatType::ManaDrain);
    type Function = Box<dyn Fn(&str, &[LuaValue]) -> bool>;
    let functions: [(&'static str, Function); 8] = [
        ("doAreaCombatHealth", Box::new(|name, args| deal(name, args, true, None))),
        ("doTargetCombatHealth", Box::new(|name, args| deal(name, args, false, None))),
        ("doAreaCombatMana", Box::new(move |name, args| deal(name, args, true, mana))),
        ("doTargetCombatMana", Box::new(move |name, args| deal(name, args, false, mana))),
        ("doAreaCombatCondition", Box::new(|name, args| touch(name, args, true, false))),
        ("doTargetCombatCondition", Box::new(|name, args| touch(name, args, false, false))),
        ("doAreaCombatDispel", Box::new(|name, args| touch(name, args, true, true))),
        ("doTargetCombatDispel", Box::new(|name, args| touch(name, args, false, true))),
    ];
    for (name, function) in functions {
        globals.set(name, lua.create_function(move |_, args: Args| Ok(function(name, &args)))?)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn combat(lua: &Lua, source: &str) -> CombatSpec {
        register_combat(lua).unwrap();
        let combat: LuaAnyUserData = lua.load(source).eval().unwrap();
        let combat = combat.borrow::<LuaCombat>().unwrap();
        (*combat.0).clone()
    }

    #[test]
    fn parameters_follow_the_enum_of_the_scripts() {
        let lua = Lua::new();
        let spec = combat(
            &lua,
            r#"
            local combat = Combat()
            combat:setParameter(0, 3)
            combat:setParameter(1, 37)
            combat:setParameter(3, true)
            combat:setParameter(4, 1)
            combat:setParameter(6, 2118)
            combat:setParameter(7, false)
            combat:setParameter(10, 11)
            combat:setParameter(11, 12)
            assert(Combat.setFormula(combat, 1, -1.5, -10, -2.5, -20))
            assert(combat:setArea(createCombatArea({{0, 1, 0}, {1, 3, 1}, {0, 1, 0}})))
            return combat
            "#,
        );
        assert_eq!((spec.kind, spec.effect), (CombatType::FireDamage, 37));
        assert!(spec.blocked_by_shield && spec.blocked_by_armor && !spec.aggressive);
        assert_eq!((spec.item_id, spec.cast_sound, spec.impact_sound), (2118, 11, 12));
        assert!(spec.area.is_some());
        let Formula::LevelMagic(factors) = spec.formula else { panic!("wrong formula") };
        assert_eq!((factors.min_a, factors.max_b), (-1.5, -20.0));
    }

    #[test]
    fn a_callback_keeps_the_function_and_not_the_name() {
        let lua = Lua::new();
        let spec = combat(
            &lua,
            r#"
            function onGetFormulaValues() return 1, 2 end
            local combat = Combat()
            assert(combat:setCallback(0, "onGetFormulaValues"))
            assert(not combat:setCallback(0, "missing"))
            function onGetFormulaValues() return 3, 4 end
            return combat
            "#,
        );
        let Formula::LevelMagicScript(function) = spec.formula else { panic!("wrong formula") };
        assert_eq!(function.call::<(i64, i64)>(()).unwrap(), (1, 2));
    }

    #[test]
    fn variants_say_where_and_which_spell() {
        let lua = Lua::new();
        let read = |source: &str| Aimed::read(&lua.load(source).eval().unwrap());
        assert!(matches!(read("return {type = 1, number = 7}").unwrap().at, At::Creature(7)));
        assert!(matches!(read("return {type = 4, string = 'Bob'}").unwrap().at, At::Name(name) if name == "Bob"));
        let rune = read("return {type = 3, pos = {x = 1, y = 2, z = 3}, runeName = 'Fireball'}").unwrap();
        assert!(matches!(rune.at, At::TargetPosition(at) if at == Position::new(1, 2, 3)));
        assert_eq!(rune.rune, "Fireball");
        assert!(read("return nil").is_none());
    }

    #[test]
    fn without_a_world_nothing_happens() {
        let lua = Lua::new();
        register_combat(&lua).unwrap();
        let done: bool = lua.load("return Combat():execute(1, 2)").eval().unwrap();
        let hit: bool = lua.load("return doTargetCombatHealth(0, 5, 0, -1, -2, 0)").eval().unwrap();
        assert!(!done && !hit);
    }
}
