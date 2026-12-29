//! Lua bindings for the `Spell` class.
//!
//! Maps to C++ `src/lua/functions/creatures/combat/spell_functions.cpp`.
//! A spell is a table with the fields the setters fill; `register()` hands them
//! to [`crate::game::spell_registry`] and keeps the table, which holds the
//! `onCastSpell` of the script.

use mlua::prelude::*;

use super::value::{self, Kind};
use crate::game::spell_registry::{self, SpellData};

/// Registered instant spells by their words.
pub const INSTANTS: &str = "__spells";
/// Registered runes by the id of their item.
pub const RUNES: &str = "__runes";

const TYPE_INSTANT: i64 = 1;
const TYPE_RUNE: i64 = 2;

/// Which spells a method exists for; it answers nil on the others.
#[derive(Clone, Copy, PartialEq)]
enum For {
    Any,
    Instant,
    Rune,
}

impl For {
    fn fits(self, spell: &LuaTable) -> bool {
        let kind: i64 = spell.raw_get("_type").unwrap_or(0);
        match self {
            Self::Any => true,
            Self::Instant => kind == TYPE_INSTANT,
            Self::Rune => kind == TYPE_RUNE,
        }
    }
}

const FLAG: Kind = Kind::Flag(false);
const FLAG_ON: Kind = Kind::Flag(true);
const NUMBER: Kind = Kind::Number(0);

/// Methods that read a field without arguments and write it with one.
const PROPERTIES: [(&str, &str, Kind, For); 33] = [
    ("name", "_name", Kind::Text, For::Any),
    ("id", "_id", NUMBER, For::Any),
    ("cooldown", "_cooldown", Kind::Number(1000), For::Any),
    ("level", "_level", NUMBER, For::Any),
    ("basePower", "_base_power", NUMBER, For::Any),
    ("magicLevel", "_magic_level", NUMBER, For::Any),
    ("removeOnUse", "_remove_on_use", FLAG, For::Any),
    ("mana", "_mana", NUMBER, For::Any),
    ("manaPercent", "_mana_percent", NUMBER, For::Any),
    ("soul", "_soul", NUMBER, For::Any),
    ("range", "_range", Kind::Number(-1), For::Any),
    ("isPremium", "_premium", FLAG, For::Any),
    ("isEnabled", "_enabled", FLAG_ON, For::Any),
    ("needTarget", "_need_target", FLAG, For::Any),
    ("needWeapon", "_need_weapon", FLAG, For::Any),
    ("needLearn", "_need_learn", FLAG, For::Any),
    ("allowOnSelf", "_allow_on_self", FLAG_ON, For::Any),
    ("setPzLocked", "_pz_locked", FLAG, For::Any),
    ("isSelfTarget", "_self_target", FLAG, For::Any),
    ("isAggressive", "_aggressive", FLAG_ON, For::Any),
    ("castSound", "_cast_sound", NUMBER, For::Any),
    ("impactSound", "_impact_sound", NUMBER, For::Any),
    ("harmony", "_harmony", FLAG, For::Any),
    ("needDirection", "_need_direction", FLAG, For::Instant),
    ("needPosition", "_need_position", FLAG, For::Instant),
    ("hasParams", "_has_params", FLAG, For::Instant),
    ("hasPlayerNameParam", "_has_player_name_param", FLAG, For::Instant),
    ("needCasterTargetOrDirection", "_caster_target_or_direction", FLAG, For::Instant),
    ("isBlockingWalls", "_line_of_sight", FLAG_ON, For::Instant),
    ("runeId", "_rune_id", NUMBER, For::Rune),
    ("charges", "_charges", NUMBER, For::Rune),
    ("allowFarUse", "_allow_far_use", FLAG, For::Rune),
    ("checkFloor", "_check_floor", FLAG_ON, For::Rune),
];

pub fn register_spell(lua: &Lua) -> LuaResult<()> {
    let methods = lua.create_table()?;
    for (name, field, kind, scope) in PROPERTIES {
        let property = lua.create_function(
            move |lua, (spell, new): (LuaTable, LuaMultiValue)| -> LuaResult<LuaValue> {
                if !scope.fits(&spell) {
                    return Ok(LuaValue::Nil);
                }
                let Some(new) = new.front() else {
                    return kind.read(lua, &spell, field);
                };
                spell.raw_set(field, kind.convert(lua, new)?)?;
                Ok(LuaValue::Boolean(true))
            },
        )?;
        methods.set(name, property)?;
    }
    // `blockWalls` of a rune is the `isBlockingWalls` of an instant spell.
    methods.set(
        "blockWalls",
        lua.create_function(|lua, (spell, new): (LuaTable, LuaMultiValue)| {
            if !For::Rune.fits(&spell) {
                return Ok(LuaValue::Nil);
            }
            match new.front() {
                None => FLAG_ON.read(lua, &spell, "_line_of_sight"),
                Some(new) => {
                    spell.raw_set("_line_of_sight", value::truthy(new))?;
                    Ok(LuaValue::Boolean(true))
                }
            }
        })?,
    )?;
    methods.set("words", lua.create_function(words)?)?;
    methods.set("group", lua.create_function(group)?)?;
    methods.set("groupCooldown", lua.create_function(group_cooldown)?)?;
    methods.set("isBlocking", lua.create_function(blocking)?)?;
    methods.set("vocation", lua.create_function(vocation)?)?;
    methods.set(
        "onCastSpell",
        lua.create_function(|_, (spell, callback): (LuaTable, LuaFunction)| {
            spell.raw_set("onCastSpell", callback)?;
            Ok(true)
        })?,
    )?;
    methods.set("register", lua.create_function(register)?)?;

    let metatable = lua.create_table()?;
    metatable.set("__index", methods.clone())?;
    lua.named_registry_value::<LuaTable>("__class_metatables")?.set("Spell", metatable.clone())?;

    let class_meta = lua.create_table()?;
    class_meta.set(
        "__call",
        lua.create_function(move |lua, (_, what): (LuaValue, LuaValue)| {
            create(lua, &metatable, &what)
        })?,
    )?;
    // `Spell` itself also has the methods, as every class of the C++ does.
    methods.set_metatable(Some(class_meta));
    lua.globals().set("Spell", methods)
}

/// `Spell("instant")` and `Spell("rune")` start a new one; a name, words or the
/// id of a rune find one already registered.
fn create(lua: &Lua, metatable: &LuaTable, what: &LuaValue) -> LuaResult<LuaValue> {
    let registered = |table: &str, key: LuaValue| -> LuaResult<LuaValue> {
        match lua.globals().get::<Option<LuaTable>>(table)? {
            Some(spells) => spells.raw_get(key),
            None => Ok(LuaValue::Nil),
        }
    };
    let kind = match what {
        LuaValue::Integer(_) | LuaValue::Number(_) => {
            let number = value::number(what);
            let rune = registered(RUNES, LuaValue::Integer(number))?;
            if !rune.is_nil() {
                return Ok(rune);
            }
            number
        }
        LuaValue::String(_) => {
            let text = value::text(what);
            let instant = spell_registry::find_spell_by_name(&text)
                .or_else(|| spell_registry::find_spell(&text));
            if let Some(spell) = instant {
                return registered(INSTANTS, spell.words.as_str().into_lua(lua)?);
            }
            if let Some(rune) = spell_registry::find_rune_by_name(&text) {
                return registered(RUNES, LuaValue::Integer(rune.rune_id.into()));
            }
            match text.to_ascii_lowercase().as_str() {
                "instant" => TYPE_INSTANT,
                "rune" => TYPE_RUNE,
                _ => 0,
            }
        }
        _ => 0,
    };
    if !matches!(kind, TYPE_INSTANT | TYPE_RUNE) {
        return Ok(LuaValue::Nil);
    }
    let spell = lua.create_table()?;
    spell.raw_set("_type", kind)?;
    spell.set_metatable(Some(metatable.clone()));
    Ok(LuaValue::Table(spell))
}

/// `spell:words(words[, separator])`.
fn words(lua: &Lua, (spell, args): (LuaTable, LuaMultiValue)) -> LuaResult<LuaMultiValue> {
    if !For::Instant.fits(&spell) {
        return LuaValue::Nil.into_lua_multi(lua);
    }
    if args.is_empty() {
        let words = Kind::Text.read(lua, &spell, "_words")?;
        let separator = Kind::Text.read(lua, &spell, "_separator")?;
        return (words, separator).into_lua_multi(lua);
    }
    let separator = args.get(1).map(value::text).filter(|text| !text.is_empty());
    spell.raw_set("_words", value::text(&args[0]))?;
    spell.raw_set("_separator", separator.unwrap_or_else(|| "\"".to_string()))?;
    true.into_lua_multi(lua)
}

/// `spell:group(primary[, secondary])`, by name or number.
fn group(lua: &Lua, (spell, args): (LuaTable, LuaMultiValue)) -> LuaResult<LuaMultiValue> {
    const FIELDS: [&str; 2] = ["_group", "_secondary_group"];
    if args.is_empty() {
        let read = |field| NUMBER.read(lua, &spell, field);
        return (read(FIELDS[0])?, read(FIELDS[1])?).into_lua_multi(lua);
    }
    for (field, group) in FIELDS.into_iter().zip(&args) {
        let id = spell_registry::spell_group_id(&value::text(group));
        if id == 0 {
            tracing::warn!("Spell:group: unknown group {}", value::text(group));
            return false.into_lua_multi(lua);
        }
        spell.raw_set(field, id)?;
    }
    true.into_lua_multi(lua)
}

/// `spell:groupCooldown(primary[, secondary])`.
fn group_cooldown(
    lua: &Lua,
    (spell, args): (LuaTable, LuaMultiValue),
) -> LuaResult<LuaMultiValue> {
    if args.is_empty() {
        let primary = Kind::Number(1000).read(lua, &spell, "_group_cooldown")?;
        let secondary = NUMBER.read(lua, &spell, "_secondary_group_cooldown")?;
        return (primary, secondary).into_lua_multi(lua);
    }
    for (field, time) in ["_group_cooldown", "_secondary_group_cooldown"].into_iter().zip(&args) {
        spell.raw_set(field, value::number(time))?;
    }
    true.into_lua_multi(lua)
}

/// `spell:isBlocking(solid, creature)`.
fn blocking(lua: &Lua, (spell, args): (LuaTable, LuaMultiValue)) -> LuaResult<LuaMultiValue> {
    if args.is_empty() {
        let read = |field| FLAG.read(lua, &spell, field);
        return (read("_blocking_solid")?, read("_blocking_creature")?).into_lua_multi(lua);
    }
    spell.raw_set("_blocking_solid", value::truthy(&args[0]))?;
    spell.raw_set("_blocking_creature", args.get(1).is_some_and(value::truthy))?;
    true.into_lua_multi(lua)
}

/// `spell:vocation("knight;true", ...)`: the flag tells whether the vocation
/// has it in its list of spells and in the description of the rune.
fn vocation(lua: &Lua, (spell, args): (LuaTable, LuaMultiValue)) -> LuaResult<LuaValue> {
    let known = spell.raw_get::<Option<LuaTable>>("_vocations")?;
    if args.is_empty() {
        return known.map_or_else(|| lua.create_table(), Ok).map(LuaValue::Table);
    }
    let known = known.map_or_else(|| lua.create_table(), Ok)?;
    let listed = spell.raw_get::<Option<LuaTable>>("_listed_for")?;
    let listed = listed.map_or_else(|| lua.create_table(), Ok)?;
    for name in &args {
        let text = value::text(name);
        let (name, flag) = text.split_once(';').unwrap_or((&text, ""));
        let name = name.trim();
        if name.is_empty() {
            continue;
        }
        known.raw_push(name)?;
        if flag == "true" {
            listed.raw_push(name)?;
        }
    }
    spell.raw_set("_vocations", known)?;
    spell.raw_set("_listed_for", listed)?;
    Ok(LuaValue::Boolean(true))
}

/// `spell:register()`: false without a script or when the words are taken.
fn register(lua: &Lua, spell: LuaTable) -> LuaResult<bool> {
    if !matches!(spell.raw_get("onCastSpell")?, LuaValue::Function(_)) {
        return Ok(false);
    }
    let data = read_data(&spell)?;
    let (table, key) = if data.is_rune() {
        (RUNES, LuaValue::Integer(data.rune_id.into()))
    } else if For::Instant.fits(&spell) && !data.words.is_empty() {
        (INSTANTS, data.words.as_str().into_lua(lua)?)
    } else {
        tracing::error!("Spell:register: missing words or rune id of {}", data.name);
        return Ok(false);
    };
    let name = data.name.clone();
    if !spell_registry::register(data) {
        tracing::warn!("Spell:register: duplicate registered spell {name}");
        return Ok(false);
    }
    let globals = lua.globals();
    let spells = match globals.get::<Option<LuaTable>>(table)? {
        Some(spells) => spells,
        None => {
            let spells = lua.create_table()?;
            globals.set(table, spells.clone())?;
            spells
        }
    };
    spells.raw_set(key, spell)?;
    Ok(true)
}

fn read_data(spell: &LuaTable) -> LuaResult<SpellData> {
    let default = SpellData::default();
    let number = |field: &str, default: i64| {
        spell.raw_get::<Option<i64>>(field).map(|value| value.unwrap_or(default))
    };
    let unsigned = |field: &str, default: u32| {
        number(field, default.into()).map(|value| u32::try_from(value).unwrap_or(0))
    };
    let short = |field: &str| number(field, 0).map(|value| u16::try_from(value).unwrap_or(0));
    let flag = |field: &str, default: bool| {
        spell.raw_get::<Option<bool>>(field).map(|value| value.unwrap_or(default))
    };
    let text = |field: &str| spell.raw_get::<Option<String>>(field).map(Option::unwrap_or_default);
    let names = |field: &str| match spell.raw_get::<Option<LuaTable>>(field)? {
        Some(names) => names.sequence_values::<String>().collect::<LuaResult<Vec<_>>>(),
        None => Ok(Vec::new()),
    };
    Ok(SpellData {
        spell_id: short("_id")?,
        name: text("_name")?,
        words: text("_words")?.trim().to_lowercase(),
        rune_id: short("_rune_id")?,
        level: unsigned("_level", 0)?,
        magic_level: unsigned("_magic_level", 0)?,
        mana: unsigned("_mana", 0)?,
        mana_percent: unsigned("_mana_percent", 0)?,
        soul: unsigned("_soul", 0)?,
        cooldown: unsigned("_cooldown", default.cooldown)?,
        group: short("_group")? as u8,
        group_cooldown: unsigned("_group_cooldown", default.group_cooldown)?,
        secondary_group: short("_secondary_group")? as u8,
        secondary_group_cooldown: unsigned("_secondary_group_cooldown", 0)?,
        base_power: short("_base_power")?,
        range: i32::try_from(number("_range", -1)?).ok().filter(|range| *range >= 0),
        enabled: flag("_enabled", default.enabled)?,
        premium: flag("_premium", default.premium)?,
        need_learn: flag("_need_learn", default.need_learn)?,
        need_weapon: flag("_need_weapon", default.need_weapon)?,
        vocations: names("_vocations")?,
        listed_for: names("_listed_for")?,
        harmony: flag("_harmony", default.harmony)?,
        aggressive: flag("_aggressive", default.aggressive)?,
        pz_locked: flag("_pz_locked", default.pz_locked)?,
        self_target: flag("_self_target", default.self_target)?,
        need_target: flag("_need_target", default.need_target)?,
        allow_on_self: flag("_allow_on_self", default.allow_on_self)?,
        blocking_solid: flag("_blocking_solid", default.blocking_solid)?,
        blocking_creature: flag("_blocking_creature", default.blocking_creature)?,
        cast_sound: number("_cast_sound", default.cast_sound.into()).map(|value| u16::try_from(value).unwrap_or(0))?,
        impact_sound: short("_impact_sound")?,
        need_direction: flag("_need_direction", default.need_direction)?,
        need_position: flag("_need_position", default.need_position)?,
        caster_target_or_direction: flag(
            "_caster_target_or_direction",
            default.caster_target_or_direction,
        )?,
        has_params: flag("_has_params", default.has_params)?,
        has_player_name_param: flag("_has_player_name_param", default.has_player_name_param)?,
        line_of_sight: flag("_line_of_sight", default.line_of_sight)?,
        charges: unsigned("_charges", 0)?,
        remove_on_use: flag("_remove_on_use", default.remove_on_use)?,
        allow_far_use: flag("_allow_far_use", default.allow_far_use)?,
        check_floor: flag("_check_floor", default.check_floor)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lua_with_spell() -> Lua {
        let lua = Lua::new();
        let classes = lua.create_table().expect("class registry");
        lua.set_named_registry_value("__class_metatables", classes).expect("class registry");
        register_spell(&lua).expect("register_spell");
        lua
    }

    fn run(script: &str) {
        lua_with_spell().load(script).exec().expect("script");
    }

    #[test]
    fn setters_answer_true_and_getters_the_value() {
        run(r#"
            local s = Spell("instant")
            assert(s:name("UT Setter") == true and s:name() == "UT Setter")
            assert(s:level() == 0 and s:cooldown() == 1000 and s:range() == -1)
            assert(s:level("20") == true and s:level() == 20)
            assert(s:isAggressive() == true and s:isAggressive(false) == true)
            assert(s:isAggressive() == false and s:allowOnSelf() == true)
            assert(s:groupCooldown(2000, 500))
            local primary, secondary = s:groupCooldown()
            assert(primary == 2000 and secondary == 500)
        "#);
    }

    #[test]
    fn groups_go_by_name_or_number() {
        run(r#"
            local s = Spell("instant")
            assert(s:group("attack", "focus") == true)
            local a, b = s:group()
            assert(a == 1 and b == 7)
            assert(s:group(2) == true and s:group() == 2)
            assert(s:group("nenhum") == false)
        "#);
    }

    #[test]
    fn methods_of_the_other_kind_answer_nil() {
        run(r#"
            local instant, rune = Spell("instant"), Spell("rune")
            assert(instant:runeId(1) == nil and instant:charges() == nil)
            assert(rune:words("x") == nil and rune:needDirection(true) == nil)
            assert(rune:blockWalls(false) == true and rune:blockWalls() == false)
            assert(instant:blockWalls(false) == nil)
            assert(Spell("nenhum") == nil and Spell() == nil)
        "#);
    }

    #[test]
    fn registered_spell_is_found_again() {
        run(r#"
            local s = Spell("instant")
            assert(s:register() == false, "sem script")
            function s.onCastSpell() return true end
            assert(s:register() == false, "sem palavras")
            s:name("UT Lua Spell")
            s:words("UTLua Spell")
            s:id(9001)
            s:vocation("knight;true", "elite knight;true")
            assert(s:register() == true)
            assert(Spell("ut lua spell") == s and Spell("utlua spell") == s)
            assert(__spells["utlua spell"].onCastSpell())

            local again = Spell("instant")
            function again.onCastSpell() end
            again:words("utlua spell")
            assert(again:register() == false, "palavras repetidas")
        "#);
        let spell = spell_registry::find_spell("utlua spell").expect("registrada");
        assert_eq!((spell.spell_id, spell.name.as_str()), (9001, "UT Lua Spell"));
        assert!(spell.accepts_vocation("Elite Knight") && !spell.accepts_vocation("Druid"));
    }

    #[test]
    fn rune_is_registered_by_its_item() {
        run(r#"
            local r = Spell("rune")
            function r.onCastSpell() return true end
            r:name("UT Lua Rune")
            r:runeId(60321)
            r:charges(3)
            r:isBlocking(true, false)
            assert(r:register() == true)
            assert(Spell(60321) == r and Spell("ut lua rune") == r)
        "#);
        let rune = spell_registry::find_rune(60_321).expect("registrada");
        assert!(rune.blocking_solid && !rune.blocking_creature);
        assert_eq!(rune.charges, 3);
    }
}
