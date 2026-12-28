//! Lua bindings for Spell class.
//!
//! Maps to C++ `src/lua/functions/creatures/combat/spell_functions.cpp`.

use mlua::prelude::*;

fn lua_value_to_string(value: &LuaValue) -> LuaResult<Option<String>> {
    Ok(match value {
        LuaValue::Nil => None,
        LuaValue::String(value) => Some(value.to_str()?.to_string()),
        LuaValue::Integer(value) => Some(value.to_string()),
        LuaValue::Number(value) => Some(value.to_string()),
        LuaValue::Boolean(value) => Some(value.to_string()),
        _ => None,
    })
}

pub fn register_spell(lua: &Lua) -> LuaResult<()> {
    let mt = lua.create_table()?;

    // Getters
    mt.set(
        "getId",
        lua.create_function(|_, (this,): (LuaTable,)| -> LuaResult<u32> {
            Ok(this.get::<u32>("_id").unwrap_or(0))
        })?,
    )?;
    mt.set(
        "getName",
        lua.create_function(|_, (this,): (LuaTable,)| -> LuaResult<String> {
            Ok(this.get::<String>("_name").unwrap_or_default())
        })?,
    )?;

    // Setters — todos retornam self para chaining
    mt.set(
        "setId",
        lua.create_function(|_, (this, v): (LuaTable, LuaValue)| {
            this.set("_id", v)?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "setName",
        lua.create_function(|_, (this, v): (LuaTable, LuaValue)| {
            this.set("_name", v)?;
            Ok(this)
        })?,
    )?;

    // Chaining methods (spell:name("x"):words("y"):register())
    mt.set(
        "name",
        lua.create_function(|_, (this, v): (LuaTable, LuaValue)| {
            this.set("_name", v)?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "words",
        lua.create_function(|_, (this, v): (LuaTable, LuaValue)| {
            this.set("_words", v)?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "group",
        lua.create_function(|_, (this, values): (LuaTable, mlua::Variadic<LuaValue>)| {
            // spell:group() reads the client id of the main group.
            let Some(group) = values.first() else {
                let group = lua_value_to_string(&this.get("_group")?)?.unwrap_or_default();
                let id = crate::game::spell_registry::spell_group_id(&group);
                return Ok(LuaValue::Integer(id.into()));
            };
            this.set("_group", group.clone())?;
            if let Some(secondary_group) = values.get(1) {
                this.set("_secondary_group", secondary_group.clone())?;
            }
            Ok(LuaValue::Table(this))
        })?,
    )?;
    mt.set(
        "id",
        lua.create_function(|_, (this, v): (LuaTable, Option<LuaValue>)| match v {
            Some(v) => {
                this.set("_id", v)?;
                Ok(LuaValue::Table(this))
            }
            None => this.get("_id"),
        })?,
    )?;
    mt.set(
        "cooldown",
        lua.create_function(|_, (this, v): (LuaTable, Option<LuaValue>)| match v {
            Some(v) => {
                this.set("_cooldown", v)?;
                Ok(LuaValue::Table(this))
            }
            None => this.get("_cooldown"),
        })?,
    )?;
    // Note: `groupCooldown` setter is registered ONCE further below
    // (see "C++ Spell::setGroupCooldown" block) — the earlier duplicate
    // duplicate was removed to keep a single source of truth.
    mt.set(
        "level",
        lua.create_function(|_, (this, v): (LuaTable, LuaValue)| {
            this.set("_level", v)?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "mana",
        lua.create_function(|_, (this, v): (LuaTable, LuaValue)| {
            this.set("_mana", v)?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "manaPercent",
        lua.create_function(|_, (this, v): (LuaTable, LuaValue)| {
            this.set("_mana_percent", v)?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "soul",
        lua.create_function(|_, (this, v): (LuaTable, LuaValue)| {
            this.set("_soul", v)?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "range",
        lua.create_function(|_, (this, v): (LuaTable, LuaValue)| {
            this.set("_range", v)?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "magicLevel",
        lua.create_function(|_, (this, v): (LuaTable, LuaValue)| {
            this.set("_magic_level", v)?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "premium",
        lua.create_function(|_, (this, v): (LuaTable, LuaValue)| {
            this.set("_premium", v)?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "needTarget",
        lua.create_function(|_, (this, v): (LuaTable, LuaValue)| {
            this.set("_need_target", v)?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "needWeapon",
        lua.create_function(|_, (this, v): (LuaTable, LuaValue)| {
            this.set("_need_weapon", v)?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "needLearn",
        lua.create_function(|_, (this, v): (LuaTable, LuaValue)| {
            this.set("_need_learn", v)?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "aggressive",
        lua.create_function(|_, (this, v): (LuaTable, LuaValue)| {
            this.set("_aggressive", v)?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "blockWalls",
        lua.create_function(|_, (this, v): (LuaTable, LuaValue)| {
            this.set("_block_walls", v)?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "isPzLock",
        lua.create_function(|_, (this, v): (LuaTable, LuaValue)| {
            this.set("_is_pz_lock", v)?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "isBlocking",
        lua.create_function(|_, (this, v): (LuaTable, LuaValue)| {
            this.set("_is_blocking", v)?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "isEnabled",
        lua.create_function(|_, (this, v): (LuaTable, LuaValue)| {
            this.set("_is_enabled", v)?;
            Ok(this)
        })?,
    )?;

    // Vocation management
    mt.set(
        "addVocation",
        lua.create_function(|_, (this, name): (LuaTable, String)| {
            // Store as comma-separated string
            let existing: String = this.get::<String>("_vocations").unwrap_or_default();
            let new_val = if existing.is_empty() {
                name
            } else {
                format!("{},{}", existing, name)
            };
            this.set("_vocations", new_val)?;
            Ok(this)
        })?,
    )?;

    // Spell-specific setters (todos retornam self)
    // spell:vocation("knight;true", "elite knight;true"): the flag after `;`
    // only tells whether the vocation shows in the item description.
    mt.set(
        "vocation",
        lua.create_function(|_, (this, values): (LuaTable, mlua::Variadic<LuaValue>)| {
            let mut names = Vec::new();
            for value in values.iter() {
                if let Some(value) = lua_value_to_string(value)? {
                    let name = value.split(';').next().unwrap_or_default().trim();
                    if !name.is_empty() {
                        names.push(name.to_string());
                    }
                }
            }
            this.set("_vocation", names.join(","))?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "basePower",
        lua.create_function(|_, (this, power): (LuaTable, Option<u16>)| match power {
            Some(power) => {
                this.set("_base_power", power)?;
                Ok(LuaValue::Boolean(true))
            }
            None => this.get::<Option<u16>>("_base_power").map(|power| {
                LuaValue::Integer(power.unwrap_or(0).into())
            }),
        })?,
    )?;
    mt.set(
        "needPosition",
        lua.create_function(|_, (this, v): (LuaTable, Option<LuaValue>)| {
            this.set("_need_position", v.unwrap_or(LuaValue::Boolean(true)))?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "isAggressive",
        lua.create_function(|_, (this, v): (LuaTable, LuaValue)| {
            this.set("_aggressive", v)?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "isSelfTarget",
        lua.create_function(|_, (this, v): (LuaTable, LuaValue)| {
            this.set("_is_self_target", v)?;
            Ok(this)
        })?,
    )?;
    // Note: `castSound` and `impactSound` setters live in a single block
    // further below — the earlier duplicates were removed.
    mt.set(
        "needDirection",
        lua.create_function(|_, (this, v): (LuaTable, LuaValue)| {
            this.set("_need_direction", v)?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "isPremium",
        lua.create_function(|_, (this, v): (LuaTable, LuaValue)| {
            this.set("_premium", v)?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "blockFamiliars",
        lua.create_function(|_, (this, v): (LuaTable, LuaValue)| {
            this.set("_block_familiars", v)?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "position",
        lua.create_function(|_, (this, v): (LuaTable, LuaValue)| {
            this.set("_position", v)?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "time",
        lua.create_function(|_, (this, v): (LuaTable, LuaValue)| {
            this.set("_time", v)?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "speechBubble",
        lua.create_function(|_, (this, v): (LuaTable, LuaValue)| {
            this.set("_speech_bubble", v)?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "runeId",
        lua.create_function(|_, (this, v): (LuaTable, LuaValue)| {
            this.set("_rune_id", v)?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "attack",
        lua.create_function(|_, (this, v): (LuaTable, LuaValue)| {
            this.set("_attack", v)?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "setDescription",
        lua.create_function(|_, (this, v): (LuaTable, LuaValue)| {
            this.set("_description", v)?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "charges",
        lua.create_function(|_, (this, v): (LuaTable, LuaValue)| {
            this.set("_charges", v)?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "allowOnSelf",
        lua.create_function(|_, (this, v): (LuaTable, LuaValue)| {
            this.set("_allow_on_self", v)?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "pzLock",
        lua.create_function(|_, (this, v): (LuaTable, LuaValue)| {
            this.set("_pz_lock", v)?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "combatType",
        lua.create_function(|_, (this, v): (LuaTable, LuaValue)| {
            this.set("_combat_type", v)?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "needCasterTargetOrDirection",
        lua.create_function(|_, (this, v): (LuaTable, LuaValue)| {
            this.set("_need_caster_target_or_direction", v)?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "harmony",
        lua.create_function(|_, (this, v): (LuaTable, LuaValue)| {
            this.set("_harmony", v)?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "isBlockingWalls",
        lua.create_function(|_, (this, v): (LuaTable, LuaValue)| {
            this.set("_block_walls", v)?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "canCombat",
        lua.create_function(|_, (this, v): (LuaTable, LuaValue)| {
            this.set("_can_combat", v)?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "type",
        lua.create_function(|_, (this, v): (LuaTable, LuaValue)| {
            this.set("_type", v)?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "allowFarUse",
        lua.create_function(|_, (this, v): (LuaTable, LuaValue)| {
            this.set("_allow_far_use", v)?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "checkFloor",
        lua.create_function(|_, (this, v): (LuaTable, LuaValue)| {
            this.set("_check_floor", v)?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "blockWallsAndPath",
        lua.create_function(|_, (this, v): (LuaTable, LuaValue)| {
            this.set("_block_walls_and_path", v)?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "setPzLocked",
        lua.create_function(|_, (this, v): (LuaTable, LuaValue)| {
            this.set("_pz_locked", v)?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "hasParams",
        lua.create_function(|_, (this, v): (LuaTable, LuaValue)| {
            this.set("_has_params", v)?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "hasPlayerNameParam",
        lua.create_function(|_, (this, v): (LuaTable, LuaValue)| {
            this.set("_has_player_name_param", v)?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "castSound",
        lua.create_function(|_, (this, v): (LuaTable, LuaValue)| {
            this.set("_cast_sound", v)?;
            Ok(this)
        })?,
    )?;
    mt.set(
        "impactSound",
        lua.create_function(|_, (this, v): (LuaTable, LuaValue)| {
            this.set("_impact_sound", v)?;
            Ok(this)
        })?,
    )?;

    // C++ Spell::setGroupCooldown — sessao 61 iter 18 (audit spell #2)
    // Aceita 1 ou 2 args: (group_cd) ou (group_cd, secondary_group_cd).
    mt.set(
        "groupCooldown",
        lua.create_function(
            |_, (this, gc, sgc): (LuaTable, Option<u32>, Option<u32>)| {
                let Some(gc) = gc else {
                    return this.get("_group_cooldown");
                };
                this.set("_group_cooldown", gc)?;
                if let Some(sgc) = sgc {
                    this.set("_secondary_group_cooldown", sgc)?;
                }
                Ok(LuaValue::Table(this))
            },
        )?,
    )?;

    // Callbacks — salvar no campo _onCastSpell para execucao posterior
    mt.set(
        "onCastSpell",
        lua.create_function(|_, (this, func): (LuaTable, LuaValue)| {
            this.set("_onCastSpell", func)?;
            Ok(this)
        })?,
    )?;

    // Register — salvar no registry global de spells por words
    mt.set(
        "register",
        lua.create_function(|lua, this: LuaTable| {
            let words: String = this.get::<String>("_words").unwrap_or_default();
            if !words.is_empty() {
                let words = words.trim().to_lowercase();
                let name = this
                    .get::<String>("_name")
                    .unwrap_or_else(|_| words.clone());
                let mana = this.get::<u32>("_mana").unwrap_or(0);
                let level = this.get::<u32>("_level").unwrap_or(0);
                let cooldown = this.get::<u32>("_cooldown").unwrap_or(1000);
                let spell_id = this.get::<u16>("_id").ok().filter(|id| *id != 0);
                let group = match this.get::<LuaValue>("_group") {
                    Ok(value) => lua_value_to_string(&value)?,
                    Err(_) => None,
                };

                // Registry global: __spells[words] = spell_table
                let spells: LuaTable = match lua.globals().get::<LuaTable>("__spells") {
                    Ok(t) => t,
                    Err(_) => {
                        let t = lua.create_table()?;
                        lua.globals().set("__spells", t.clone())?;
                        t
                    }
                };
                spells.set(words.clone(), this.clone())?;

                // Registry reduzido usado pelo spell_registry Rust.
                let registered_spells: LuaTable =
                    match lua.globals().get::<LuaTable>("__registered_spells") {
                        Ok(t) => t,
                        Err(_) => {
                            let t = lua.create_table()?;
                            lua.globals().set("__registered_spells", t.clone())?;
                            t
                        }
                    };
                let metadata = lua.create_table()?;
                metadata.set("spell_id", spell_id.unwrap_or(0))?;
                metadata.set("name", name.clone())?;
                metadata.set("words", words.clone())?;
                metadata.set("mana", mana)?;
                metadata.set("level", level)?;
                metadata.set("cooldown", cooldown)?;
                metadata.set("group", group.clone().unwrap_or_default())?;
                registered_spells.set(words.clone(), metadata)?;

                crate::game::spell_registry::register_lua_spell(
                    spell_id, words.clone(), name, mana, level, cooldown, group,
                );

                // Sessao 61 iter 18 (audit spell #2): aplicar groupCooldown
                // override do script Lua. Antes Rust usava hardcoded 1000/
                // 2000ms ignorando spell:groupCooldown(ms).
                if let Ok(gcd) = this.get::<u32>("_group_cooldown") {
                    if gcd > 0 {
                        crate::game::spell_registry::set_spell_group_cooldown(&words, gcd);
                    }
                }

                // Audit spell #4: vocations whitelist. Antes o filtro nao
                // existia no Rust — qualquer player conseguia castar
                // qualquer spell. Lua define vocacoes via dois campos:
                //   _vocation  : string unica (spell:vocation("Knight"))
                //   _vocations : CSV acumulado (spell:addVocation("X"))
                // Mesclamos os dois e deduplicamos antes de persistir.
                let mut vocs: Vec<String> = Vec::new();
                if let Ok(value) = this.get::<LuaValue>("_vocation") {
                    if let Some(s) = lua_value_to_string(&value)? {
                        let s = s.trim();
                        if !s.is_empty() {
                            for piece in s.split(',') {
                                let v = piece.trim();
                                if !v.is_empty() && !vocs.iter().any(|x| x.eq_ignore_ascii_case(v))
                                {
                                    vocs.push(v.to_string());
                                }
                            }
                        }
                    }
                }
                if let Ok(csv) = this.get::<String>("_vocations") {
                    for piece in csv.split(',') {
                        let v = piece.trim();
                        if !v.is_empty() && !vocs.iter().any(|x| x.eq_ignore_ascii_case(v)) {
                            vocs.push(v.to_string());
                        }
                    }
                }
                if !vocs.is_empty() {
                    crate::game::spell_registry::set_spell_vocations(&words, vocs);
                }

                let flag = |key: &str, default: bool| {
                    this.get::<Option<LuaValue>>(key)
                        .ok()
                        .flatten()
                        .map(|value| !matches!(value, LuaValue::Boolean(false) | LuaValue::Nil))
                        .unwrap_or(default)
                };
                let text = |key: &str| {
                    this.get::<LuaValue>(key)
                        .ok()
                        .and_then(|value| lua_value_to_string(&value).ok().flatten())
                        .unwrap_or_default()
                };
                crate::game::spell_registry::set_spell_extra(
                    &words,
                    crate::game::spell_registry::SpellExtra {
                        has_id: spell_id.is_some(),
                        base_power: this.get("_base_power").unwrap_or(0),
                        magic_level: this.get("_magic_level").unwrap_or(0),
                        range: this.get::<i32>("_range").ok().filter(|range| *range >= 0),
                        need_position: flag("_need_position", false),
                        need_target: flag("_need_target", false),
                        need_direction: flag("_need_direction", false),
                        caster_target_or_direction: flag("_need_caster_target_or_direction", false),
                        self_target: flag("_is_self_target", false),
                        allow_on_self: flag("_allow_on_self", true),
                        has_params: flag("_has_params", false)
                            || flag("_has_player_name_param", false),
                        need_learn: flag("_need_learn", false),
                        block_walls: flag("_block_walls", false),
                        aggressive: flag("_aggressive", true),
                        secondary_group: text("_secondary_group"),
                        secondary_group_cooldown_ms: this
                            .get("_secondary_group_cooldown")
                            .unwrap_or(0),
                    },
                );
            }
            Ok(true)
        })?,
    )?;
    mt.set("__index", mt.clone())?;

    let registry: LuaTable = lua.named_registry_value("__class_metatables")?;
    registry.set("Spell", mt.clone())?;

    let spell_table = lua.create_table()?;
    let spell_meta = lua.create_table()?;
    spell_meta.set(
        "__call",
        lua.create_function(|lua, _args: mlua::Variadic<LuaValue>| {
            let inst = lua.create_table()?;
            let reg: LuaTable = lua.named_registry_value("__class_metatables")?;
            let mt: LuaTable = reg.get("Spell")?;
            inst.set_metatable(Some(mt));
            Ok(inst)
        })?,
    )?;
    spell_table.set_metatable(Some(spell_meta));
    lua.globals().set("Spell", spell_table)?;

    Ok(())
}

// ════════════════════════════════════════════════════════════════════════════════
// Tests — Fase 9f: unit tests Spell bindings
// ════════════════════════════════════════════════════════════════════════════════

#[cfg(test)]
mod tests {
    use super::*;
    use mlua::Lua;

    /// Cria um Lua VM com o registry `__class_metatables` inicializado e a
    /// classe Spell registrada — sem inicializar GameWorld ou outros sistemas.
    fn lua_with_spell() -> Lua {
        let lua = Lua::new();
        let class_mt_registry = lua.create_table().expect("create class registry");
        lua.set_named_registry_value("__class_metatables", class_mt_registry)
            .expect("set class registry");
        register_spell(&lua).expect("register_spell ok");
        lua
    }

    #[test]
    fn spell_constructor_returns_table() {
        let lua = lua_with_spell();
        let v: bool = lua
            .load("local s = Spell(); return type(s) == 'table'")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn spell_constructor_has_metatable() {
        let lua = lua_with_spell();
        let v: bool = lua
            .load("local s = Spell(); return getmetatable(s) ~= nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn spell_default_get_id_is_zero() {
        let lua = lua_with_spell();
        let v: u32 = lua
            .load("return Spell():getId()")
            .eval()
            .unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn spell_default_get_name_is_empty() {
        let lua = lua_with_spell();
        let v: String = lua
            .load("return Spell():getName()")
            .eval()
            .unwrap();
        assert_eq!(v, "");
    }

    #[test]
    fn spell_set_id_then_get_id() {
        let lua = lua_with_spell();
        let v: u32 = lua
            .load(
                r#"
                local s = Spell()
                s:setId(42)
                return s:getId()
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, 42);
    }

    #[test]
    fn spell_set_name_then_get_name() {
        let lua = lua_with_spell();
        let v: String = lua
            .load(
                r#"
                local s = Spell()
                s:setName("Test Spell")
                return s:getName()
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, "Test Spell");
    }

    #[test]
    fn spell_chaining_name_then_get() {
        let lua = lua_with_spell();
        let v: String = lua
            .load(
                r#"
                local s = Spell():name("Heal Friend")
                return s:getName()
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, "Heal Friend");
    }

    #[test]
    fn spell_chaining_id_then_get() {
        let lua = lua_with_spell();
        let v: u32 = lua
            .load("return Spell():id(123):getId()")
            .eval()
            .unwrap();
        assert_eq!(v, 123);
    }

    #[test]
    fn spell_chaining_returns_self() {
        let lua = lua_with_spell();
        let v: bool = lua
            .load(
                r#"
                local s = Spell()
                local r = s:name("foo")
                return r == s
            "#,
            )
            .eval()
            .unwrap();
        assert!(v, "chaining setters should return self for fluent API");
    }

    #[test]
    fn spell_words_persists_to_internal_field() {
        let lua = lua_with_spell();
        let v: String = lua
            .load(
                r#"
                local s = Spell():words("exura")
                return s._words
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, "exura");
    }

    #[test]
    fn spell_cooldown_persists() {
        let lua = lua_with_spell();
        let v: u32 = lua
            .load("return Spell():cooldown(2000)._cooldown")
            .eval()
            .unwrap();
        assert_eq!(v, 2000);
    }

    #[test]
    fn spell_level_persists() {
        let lua = lua_with_spell();
        let v: u32 = lua
            .load("return Spell():level(20)._level")
            .eval()
            .unwrap();
        assert_eq!(v, 20);
    }

    #[test]
    fn spell_mana_persists() {
        let lua = lua_with_spell();
        let v: u32 = lua
            .load("return Spell():mana(50)._mana")
            .eval()
            .unwrap();
        assert_eq!(v, 50);
    }

    #[test]
    fn spell_mana_percent_persists() {
        let lua = lua_with_spell();
        let v: u32 = lua
            .load("return Spell():manaPercent(15)._mana_percent")
            .eval()
            .unwrap();
        assert_eq!(v, 15);
    }

    #[test]
    fn spell_soul_persists() {
        let lua = lua_with_spell();
        let v: u32 = lua
            .load("return Spell():soul(3)._soul")
            .eval()
            .unwrap();
        assert_eq!(v, 3);
    }

    #[test]
    fn spell_range_persists() {
        let lua = lua_with_spell();
        let v: i32 = lua
            .load("return Spell():range(7)._range")
            .eval()
            .unwrap();
        assert_eq!(v, 7);
    }

    #[test]
    fn spell_magic_level_persists() {
        let lua = lua_with_spell();
        let v: u32 = lua
            .load("return Spell():magicLevel(80)._magic_level")
            .eval()
            .unwrap();
        assert_eq!(v, 80);
    }

    #[test]
    fn spell_premium_persists_bool() {
        let lua = lua_with_spell();
        let v: bool = lua
            .load("return Spell():premium(true)._premium")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn spell_need_target_persists_bool() {
        let lua = lua_with_spell();
        let v: bool = lua
            .load("return Spell():needTarget(true)._need_target")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn spell_need_weapon_persists_bool() {
        let lua = lua_with_spell();
        let v: bool = lua
            .load("return Spell():needWeapon(false)._need_weapon")
            .eval()
            .unwrap();
        assert!(!v);
    }

    #[test]
    fn spell_need_learn_persists() {
        let lua = lua_with_spell();
        let v: bool = lua
            .load("return Spell():needLearn(true)._need_learn")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn spell_aggressive_persists() {
        let lua = lua_with_spell();
        let v: bool = lua
            .load("return Spell():aggressive(false)._aggressive")
            .eval()
            .unwrap();
        assert!(!v);
    }

    #[test]
    fn spell_is_aggressive_alias_persists() {
        let lua = lua_with_spell();
        // isAggressive maps to same _aggressive field as aggressive
        let v: bool = lua
            .load(
                r#"
                local s = Spell():isAggressive(true)
                return s._aggressive
            "#,
            )
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn spell_is_self_target_persists() {
        let lua = lua_with_spell();
        let v: bool = lua
            .load("return Spell():isSelfTarget(true)._is_self_target")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn spell_block_walls_via_block_walls_alias() {
        let lua = lua_with_spell();
        // blockWalls and isBlockingWalls both set _block_walls
        let v: bool = lua
            .load("return Spell():blockWalls(true)._block_walls")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn spell_is_blocking_walls_alias_persists() {
        let lua = lua_with_spell();
        let v: bool = lua
            .load("return Spell():isBlockingWalls(true)._block_walls")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn spell_is_pz_lock_persists() {
        let lua = lua_with_spell();
        let v: bool = lua
            .load("return Spell():isPzLock(true)._is_pz_lock")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn spell_is_blocking_persists() {
        let lua = lua_with_spell();
        let v: bool = lua
            .load("return Spell():isBlocking(false)._is_blocking")
            .eval()
            .unwrap();
        assert!(!v);
    }

    #[test]
    fn spell_is_enabled_persists() {
        let lua = lua_with_spell();
        let v: bool = lua
            .load("return Spell():isEnabled(true)._is_enabled")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn spell_is_premium_alias_persists() {
        let lua = lua_with_spell();
        // isPremium is alias for premium (both write to _premium)
        let v: bool = lua
            .load("return Spell():isPremium(true)._premium")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn spell_block_familiars_persists() {
        let lua = lua_with_spell();
        let v: bool = lua
            .load("return Spell():blockFamiliars(true)._block_familiars")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn spell_group_single_arg() {
        let lua = lua_with_spell();
        let v: u32 = lua
            .load("return Spell():group(2)._group")
            .eval()
            .unwrap();
        assert_eq!(v, 2);
    }

    #[test]
    fn spell_group_two_args_persists_secondary() {
        let lua = lua_with_spell();
        let (g, sg): (u32, u32) = lua
            .load(
                r#"
                local s = Spell():group(1, 4)
                return s._group, s._secondary_group
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(g, 1);
        assert_eq!(sg, 4);
    }

    #[test]
    fn spell_group_cooldown_two_args_persists() {
        let lua = lua_with_spell();
        let (gc, sgc): (u32, u32) = lua
            .load(
                r#"
                local s = Spell():groupCooldown(1500, 2500)
                return s._group_cooldown, s._secondary_group_cooldown
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(gc, 1500);
        assert_eq!(sgc, 2500);
    }

    #[test]
    fn spell_group_cooldown_single_arg_persists() {
        let lua = lua_with_spell();
        let v: u32 = lua
            .load("return Spell():groupCooldown(1000)._group_cooldown")
            .eval()
            .unwrap();
        assert_eq!(v, 1000);
    }

    #[test]
    fn spell_vocation_persists() {
        let lua = lua_with_spell();
        let v: String = lua
            .load(r#"return Spell():vocation("Sorcerer")._vocation"#)
            .eval()
            .unwrap();
        assert_eq!(v, "Sorcerer");
    }

    #[test]
    fn spell_add_vocation_appends_csv() {
        let lua = lua_with_spell();
        let v: String = lua
            .load(
                r#"
                local s = Spell()
                s:addVocation("Knight")
                s:addVocation("Paladin")
                return s._vocations
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, "Knight,Paladin");
    }

    #[test]
    fn spell_add_vocation_first_no_comma() {
        let lua = lua_with_spell();
        let v: String = lua
            .load(r#"return Spell():addVocation("Druid")._vocations"#)
            .eval()
            .unwrap();
        assert_eq!(v, "Druid");
    }

    #[test]
    fn spell_cast_sound_persists() {
        let lua = lua_with_spell();
        let v: u32 = lua
            .load("return Spell():castSound(101)._cast_sound")
            .eval()
            .unwrap();
        assert_eq!(v, 101);
    }

    #[test]
    fn spell_impact_sound_persists() {
        let lua = lua_with_spell();
        let v: u32 = lua
            .load("return Spell():impactSound(202)._impact_sound")
            .eval()
            .unwrap();
        assert_eq!(v, 202);
    }

    #[test]
    fn spell_need_direction_persists() {
        let lua = lua_with_spell();
        let v: bool = lua
            .load("return Spell():needDirection(true)._need_direction")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn spell_position_persists_arbitrary_value() {
        let lua = lua_with_spell();
        let v: u32 = lua
            .load("return Spell():position(99)._position")
            .eval()
            .unwrap();
        assert_eq!(v, 99);
    }

    #[test]
    fn spell_time_persists() {
        let lua = lua_with_spell();
        let v: u32 = lua
            .load("return Spell():time(5000)._time")
            .eval()
            .unwrap();
        assert_eq!(v, 5000);
    }

    #[test]
    fn spell_speech_bubble_persists() {
        let lua = lua_with_spell();
        let v: u32 = lua
            .load("return Spell():speechBubble(2)._speech_bubble")
            .eval()
            .unwrap();
        assert_eq!(v, 2);
    }

    #[test]
    fn spell_rune_id_persists() {
        let lua = lua_with_spell();
        let v: u32 = lua
            .load("return Spell():runeId(2293)._rune_id")
            .eval()
            .unwrap();
        assert_eq!(v, 2293);
    }

    #[test]
    fn spell_attack_persists() {
        let lua = lua_with_spell();
        let v: i32 = lua
            .load("return Spell():attack(50)._attack")
            .eval()
            .unwrap();
        assert_eq!(v, 50);
    }

    #[test]
    fn spell_set_description_persists() {
        let lua = lua_with_spell();
        let v: String = lua
            .load(r#"return Spell():setDescription("a healing spell")._description"#)
            .eval()
            .unwrap();
        assert_eq!(v, "a healing spell");
    }

    #[test]
    fn spell_charges_persists() {
        let lua = lua_with_spell();
        let v: u32 = lua
            .load("return Spell():charges(5)._charges")
            .eval()
            .unwrap();
        assert_eq!(v, 5);
    }

    #[test]
    fn spell_allow_on_self_persists() {
        let lua = lua_with_spell();
        let v: bool = lua
            .load("return Spell():allowOnSelf(true)._allow_on_self")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn spell_pz_lock_persists() {
        let lua = lua_with_spell();
        let v: bool = lua
            .load("return Spell():pzLock(true)._pz_lock")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn spell_combat_type_persists() {
        let lua = lua_with_spell();
        let v: u32 = lua
            .load("return Spell():combatType(7)._combat_type")
            .eval()
            .unwrap();
        assert_eq!(v, 7);
    }

    #[test]
    fn spell_need_caster_target_or_direction_persists() {
        let lua = lua_with_spell();
        let v: bool = lua
            .load("return Spell():needCasterTargetOrDirection(true)._need_caster_target_or_direction")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn spell_harmony_persists() {
        let lua = lua_with_spell();
        let v: u32 = lua
            .load("return Spell():harmony(10)._harmony")
            .eval()
            .unwrap();
        assert_eq!(v, 10);
    }

    #[test]
    fn spell_can_combat_persists() {
        let lua = lua_with_spell();
        let v: bool = lua
            .load("return Spell():canCombat(true)._can_combat")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn spell_type_persists() {
        let lua = lua_with_spell();
        let v: u32 = lua
            .load("return Spell():type(2)._type")
            .eval()
            .unwrap();
        assert_eq!(v, 2);
    }

    #[test]
    fn spell_allow_far_use_persists() {
        let lua = lua_with_spell();
        let v: bool = lua
            .load("return Spell():allowFarUse(true)._allow_far_use")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn spell_check_floor_persists() {
        let lua = lua_with_spell();
        let v: bool = lua
            .load("return Spell():checkFloor(false)._check_floor")
            .eval()
            .unwrap();
        assert!(!v);
    }

    #[test]
    fn spell_block_walls_and_path_persists() {
        let lua = lua_with_spell();
        let v: bool = lua
            .load("return Spell():blockWallsAndPath(true)._block_walls_and_path")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn spell_set_pz_locked_persists() {
        let lua = lua_with_spell();
        let v: bool = lua
            .load("return Spell():setPzLocked(true)._pz_locked")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn spell_has_params_persists() {
        let lua = lua_with_spell();
        let v: bool = lua
            .load("return Spell():hasParams(true)._has_params")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn spell_has_player_name_param_persists() {
        let lua = lua_with_spell();
        let v: bool = lua
            .load("return Spell():hasPlayerNameParam(true)._has_player_name_param")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn spell_on_cast_spell_callback_stored() {
        let lua = lua_with_spell();
        // Callback must be stored as a function (not invoked here).
        let v: String = lua
            .load(
                r#"
                local s = Spell()
                s:onCastSpell(function(creature, var) return true end)
                return type(s._onCastSpell)
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(v, "function");
    }

    #[test]
    fn spell_register_with_empty_words_returns_true_no_register() {
        let lua = lua_with_spell();
        // No words set -> register short-circuits but returns true.
        let v: bool = lua
            .load(
                r#"
                local s = Spell():name("nameless"):mana(10)
                return s:register()
            "#,
            )
            .eval()
            .unwrap();
        assert!(v);
        // __spells global should NOT exist or NOT contain "nameless"
        let no_global: bool = lua
            .load(r#"return __spells == nil or __spells[""] == nil"#)
            .eval()
            .unwrap();
        assert!(no_global);
    }

    #[test]
    fn spell_register_with_words_populates_global_spells() {
        let lua = lua_with_spell();
        // Use a unique word to avoid polluting other tests' static registry view
        let v: bool = lua
            .load(
                r#"
                local s = Spell()
                s:words("ut_test_spell_a")
                s:name("UT Spell A")
                s:mana(20)
                s:level(5)
                s:cooldown(1500)
                s:register()
                return __spells["ut_test_spell_a"] ~= nil
            "#,
            )
            .eval()
            .unwrap();
        assert!(v, "register() should insert spell into __spells global by words");
    }

    #[test]
    fn spell_register_lowercases_words() {
        let lua = lua_with_spell();
        let v: bool = lua
            .load(
                r#"
                Spell():words("UT_TEST_UPPER"):name("X"):register()
                return __spells["ut_test_upper"] ~= nil
                       and __spells["UT_TEST_UPPER"] == nil
            "#,
            )
            .eval()
            .unwrap();
        assert!(v, "words should be normalized to lowercase before storing");
    }

    #[test]
    fn spell_register_populates_metadata_table() {
        let lua = lua_with_spell();
        let (name, mana, level, cooldown): (String, u32, u32, u32) = lua
            .load(
                r#"
                local s = Spell()
                s:words("ut_test_meta_b"):name("Meta B"):mana(40):level(10):cooldown(3000)
                s:register()
                local m = __registered_spells["ut_test_meta_b"]
                return m.name, m.mana, m.level, m.cooldown
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(name, "Meta B");
        assert_eq!(mana, 40);
        assert_eq!(level, 10);
        assert_eq!(cooldown, 3000);
    }

    #[test]
    fn spell_full_chain_then_get() {
        let lua = lua_with_spell();
        // Mimics how scripts define spells: chained setters culminating in name + id roundtrip.
        let (id, name): (u32, String) = lua
            .load(
                r#"
                local s = Spell()
                    :id(7)
                    :name("Chain Test")
                    :words("ut_chain_xyz")
                    :mana(15)
                    :level(8)
                    :cooldown(1000)
                    :groupCooldown(1000, 0)
                    :needTarget(false)
                    :isAggressive(true)
                return s:getId(), s:getName()
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(id, 7);
        assert_eq!(name, "Chain Test");
    }

    #[test]
    fn spell_index_metamethod_falls_back_to_mt() {
        let lua = lua_with_spell();
        // Direct field access for unknown keys should miss; setter functions live on mt.
        let v: bool = lua
            .load(
                r#"
                local s = Spell()
                return type(s.setId) == "function" and type(s.name) == "function"
            "#,
            )
            .eval()
            .unwrap();
        assert!(v, "metatable __index should expose registered methods");
    }
}
