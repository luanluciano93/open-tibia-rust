//! Registry de spells carregados do Lua, com fallback hardcoded.

//!

//! O registro Lua e preenchido durante o startup via `Spell():register()`.

//! O fallback hardcoded cobre o subset de spells simplificadas ja suportadas

//! pelo combat system para nao depender exclusivamente do carregamento Lua.



use crate::combat::{CombatArea, DamageFormula, SpellResult};

use crate::enums::combat::CombatType;

use crate::game::condition_system::{Condition, ConditionType};

use crate::utils::definitions::{CreatureId, Position};

use std::collections::HashMap;

use std::sync::{Mutex, OnceLock};



/// Tipo de ataque da spell.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]

pub enum SpellAttackType {

    #[default]

    None, // buff, utility, sem dano

    SingleTarget, // dano no attack_target

    Area,         // dano em todos inimigos ao redor (raio)

    SelfHeal,     // cura no caster

}



/// Cast rules set by the Lua script that do not change the numbers above.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpellExtra {
    /// `spell:id()` was given; ids derived from the words mean nothing to the client.
    pub has_id: bool,
    /// Base power of the 15.25 formulas (`spell:basePower()`).
    pub base_power: u16,
    pub magic_level: u32,
    pub range: Option<i32>,
    /// Cast on the tile aimed by the client (`spell:needPosition()`).
    pub need_position: bool,
    pub need_target: bool,
    pub need_direction: bool,
    pub caster_target_or_direction: bool,
    pub self_target: bool,
    pub allow_on_self: bool,
    pub has_params: bool,
    pub need_learn: bool,
    pub block_walls: bool,
    pub aggressive: bool,
    pub secondary_group: String,
    pub secondary_group_cooldown_ms: u32,
}
impl Default for SpellExtra {
    fn default() -> Self {
        Self {
            has_id: false,
            base_power: 0,
            magic_level: 0,
            range: None,
            need_position: false,
            need_target: false,
            need_direction: false,
            caster_target_or_direction: false,
            self_target: false,
            allow_on_self: true,
            has_params: false,
            need_learn: false,
            block_walls: false,
            aggressive: true,
            secondary_group: String::new(),
            secondary_group_cooldown_ms: 0,
        }
    }
}
/// Dados de uma spell carregada do Lua ou do fallback hardcoded.
#[derive(Debug, Clone, Default)]

pub struct SpellData {

    pub spell_id: u16,

    pub name: String,

    pub words: String,

    pub mana: u32,

    pub level: u32,

    pub cooldown: u32,

    pub group: String,

    pub attack_type: SpellAttackType,

    pub min_damage: i32,

    pub max_damage: i32,

    pub effect_on_target: u16, // efeito no alvo (0 = usar default)

    pub area_radius: u16,      // raio para Area spells (0 = nao e area)

    /// Group cooldown override (ms). `None` = usar fallback hardcoded
    /// por grupo (1=2000ms, 2=1000ms, 3=2000ms). C++ Spell::groupCooldown
    /// e configurado pelo script Lua via spell:groupCooldown(...).
    /// (sessao 61 iter 18, audit spell #2)
    pub group_cooldown_ms: Option<u32>,

    /// Vocations allowed to use this spell. Empty = no restriction (any
    /// vocation can cast). Populated from Lua via `spell:vocation("Name")`
    /// or `spell:addVocation("Name")` (CSV decoded). The check itself is
    /// performed by the caller (game.rs spell processing) against
    /// `Player::vocation_name()`.
    pub vocations: Vec<String>,

    /// Cast rules of the script.
    pub extra: SpellExtra,
}



/// Alias publico usado pela API de execucao de spells.

pub type Spell = SpellData;



/// Registry Lua preenchido no startup e readonly depois.

static LUA_SPELL_REGISTRY: OnceLock<HashMap<String, SpellData>> = OnceLock::new();

static LUA_SPELL_REGISTRY_MUT: Mutex<Option<HashMap<String, SpellData>>> = Mutex::new(None);



/// Fallback hardcoded para spells simplificadas ja suportadas.

static HARDCODED_SPELL_REGISTRY: OnceLock<HashMap<String, SpellData>> = OnceLock::new();



/// Registrar um spell vindo do Lua com os campos minimos usados no runtime.

///

/// Mantido para compatibilidade com o bootstrap antigo em `main.rs`.

pub fn register_spell(words: String, name: String, mana: u32, level: u32, cooldown: u32) {

    register_lua_spell(None, words, name, mana, level, cooldown, None);

}



/// Registrar um spell Lua com metadados completos.

pub fn register_lua_spell(

    spell_id: Option<u16>,

    words: String,

    name: String,

    mana: u32,

    level: u32,

    cooldown: u32,

    group: Option<String>,

) {

    let words = normalize_words(&words);

    if words.is_empty() {

        return;

    }



    let explicit_spell_id = spell_id.filter(|id| *id != 0);

    let derived_spell_id = explicit_spell_id.unwrap_or_else(|| fallback_spell_id(&words));

    let mut guard = LUA_SPELL_REGISTRY_MUT.lock().unwrap();

    let map = guard.get_or_insert_with(HashMap::new);

    let entry = map.entry(words.clone()).or_insert_with(|| SpellData {

        spell_id: derived_spell_id,

        name: if name.is_empty() {

            words.clone()

        } else {

            name.clone()

        },

        words: words.clone(),

        mana,

        level,

        cooldown,

        group: group.clone().unwrap_or_default(),

        attack_type: SpellAttackType::None,

        min_damage: 0,

        max_damage: 0,

        effect_on_target: 0,

        area_radius: 0,

        group_cooldown_ms: None,

        vocations: Vec::new(),
        extra: SpellExtra::default(),

    });



    if explicit_spell_id.is_some() || entry.spell_id == 0 {

        entry.spell_id = derived_spell_id;

    }

    if !name.is_empty() {

        entry.name = name;

    } else if entry.name.is_empty() {

        entry.name = words.clone();

    }

    entry.words = words;

    entry.mana = mana;

    entry.level = level;

    entry.cooldown = cooldown;

    if let Some(group) = group.filter(|group| !group.is_empty()) {

        entry.group = group;

    }

    apply_spell_profile(entry);

}



/// Set group cooldown override para um spell ja registrado (chamado por
/// Lua via Spell:groupCooldown(...)). Tem efeito apenas antes de finalize().
/// Sessao 61 iter 18 (audit spell #2): antes Rust usava hardcoded 1000/2000ms
/// ignorando o valor do script Lua.
pub fn set_spell_group_cooldown(words: &str, group_cooldown_ms: u32) -> bool {
    let normalized = normalize_words(words);
    if normalized.is_empty() {
        return false;
    }
    let mut guard = LUA_SPELL_REGISTRY_MUT.lock().unwrap();
    if let Some(map) = guard.as_mut() {
        if let Some(entry) = map.get_mut(&normalized) {
            entry.group_cooldown_ms = Some(group_cooldown_ms);
            return true;
        }
    }
    false
}

/// Persist the vocation whitelist for a spell already registered by
/// `register_lua_spell`. Empty list = no restriction. Names are stored as
/// provided by the script (typically capitalized like "Knight"/"Sorcerer");
/// the runtime check (game.rs spell processing) uses case-insensitive
/// comparison against `Player::vocation_name()`.
///
/// Returns `true` if the spell was found and updated. Has effect only
/// before `finalize()` is called (mirrors `set_spell_group_cooldown`).
pub fn set_spell_vocations(words: &str, vocations: Vec<String>) -> bool {
    let normalized = normalize_words(words);
    if normalized.is_empty() {
        return false;
    }
    let mut guard = LUA_SPELL_REGISTRY_MUT.lock().unwrap();
    if let Some(map) = guard.as_mut() {
        if let Some(entry) = map.get_mut(&normalized) {
            entry.vocations = vocations;
            return true;
        }
    }
    false
}

/// Lookup helper used by game.rs spell processing to enforce vocation
/// restrictions. Returns:
/// - `Ok(())` if the spell is missing or has no vocation restriction.
/// - `Ok(())` if `player_vocation_name` matches one of the allowed
///   vocations (case-insensitive).
/// - `Err("Vocation cannot use this spell")` otherwise.
pub fn check_spell_vocation(words: &str, player_vocation_name: &str) -> Result<(), &'static str> {
    let normalized = normalize_words(words);
    if normalized.is_empty() {
        return Ok(());
    }
    let Some(spell) = find_spell(&normalized) else {
        return Ok(());
    };
    if spell.vocations.is_empty() {
        return Ok(());
    }
    let allowed = spell
        .vocations
        .iter()
        .any(|v| v.eq_ignore_ascii_case(player_vocation_name));
    if allowed {
        Ok(())
    } else {
        Err("Vocation cannot use this spell")
    }
}

/// Attach the cast rules read by `Spell:register()`. Only before `finalize()`.
pub fn set_spell_extra(words: &str, extra: SpellExtra) -> bool {
    let words = normalize_words(words);
    let mut guard = LUA_SPELL_REGISTRY_MUT.lock().unwrap();
    match guard.as_mut().and_then(|map| map.get_mut(&words)) {
        Some(entry) => {
            entry.extra = extra;
            true
        }
        None => false,
    }
}

/// Split `words "param` when the spell takes a parameter.
pub fn find_spell_with_param(text: &str) -> Option<(&'static SpellData, Option<&str>)> {
    if let Some(spell) = find_spell(text) {
        return Some((spell, None));
    }
    let (words, param) = text.split_once('"')?;
    let spell = find_spell(words).filter(|spell| spell.extra.has_params)?;
    Some((spell, Some(param.trim_end_matches('"').trim())))
}

/// Spell registered by a script with this name (case-insensitive).
pub fn find_spell_by_name(name: &str) -> Option<&'static SpellData> {
    LUA_SPELL_REGISTRY
        .get()?
        .values()
        .find(|spell| spell.name.eq_ignore_ascii_case(name))
}

/// Ids of the spells `vocation` can cast at (level, magic level) `new` but
/// could not at `old`, leaving out the ones that have to be learned.
pub fn spells_unlocked_between(vocation: &str, old: (u32, u32), new: (u32, u32)) -> Vec<u16> {
    LUA_SPELL_REGISTRY
        .get()
        .map(|registry| unlocked_between(registry.values(), vocation, old, new))
        .unwrap_or_default()
}

fn unlocked_between<'a>(
    spells: impl Iterator<Item = &'a SpellData>,
    vocation: &str,
    old: (u32, u32),
    new: (u32, u32),
) -> Vec<u16> {
    let mut ids: Vec<u16> = spells
        .filter(|spell| {
            let castable = |(level, magic_level): (u32, u32)| {
                level >= spell.level && magic_level >= spell.extra.magic_level
            };
            spell.extra.has_id
                && !spell.extra.need_learn
                && spell.vocations.iter().any(|v| v.eq_ignore_ascii_case(vocation))
                && castable(new)
                && !castable(old)
        })
        .map(|spell| spell.spell_id)
        .collect();
    ids.sort_unstable();
    ids
}

/// C++ `stringToSpellGroup`.
pub fn spell_group_id(group: &str) -> u8 {
    match group.trim().to_ascii_lowercase().as_str() {
        "attack" | "1" => 1,
        "healing" | "2" => 2,
        "support" | "3" => 3,
        "special" | "4" => 4,
        "crippling" | "6" => 6,
        "focus" | "7" => 7,
        "ultimatestrikes" | "8" => 8,
        "greatbeams" | "9" => 9,
        "burstsofnature" | "10" => 10,
        "stance" | "11" => 11,
        _ => 0,
    }
}

/// Finalizar o registry Lua (mover do Mutex para OnceLock).

pub fn finalize() {

    let mut guard = LUA_SPELL_REGISTRY_MUT.lock().unwrap();

    let map = guard.take().unwrap_or_default();

    let _ = LUA_SPELL_REGISTRY.set(map);

    let _ = HARDCODED_SPELL_REGISTRY.get_or_init(build_hardcoded_registry);

}



/// Mantido por compatibilidade com o startup.

pub fn classify_spells() {

    let lua_total = LUA_SPELL_REGISTRY.get().map(|m| m.len()).unwrap_or(0);

    let lua_classified = LUA_SPELL_REGISTRY.get().map(count_classified).unwrap_or(0);

    let hardcoded = HARDCODED_SPELL_REGISTRY.get_or_init(build_hardcoded_registry);

    let hardcoded_classified = count_classified(hardcoded);



    tracing::info!(

        "Spell registries ready: {} lua ({} classified), {} hardcoded ({} classified)",

        lua_total,

        lua_classified,

        hardcoded.len(),

        hardcoded_classified

    );

}



/// Buscar spell por palavras magicas (lowercase).

///

/// A prioridade e:

/// 1. registry Lua preenchido por `Spell():register()`

/// 2. fallback hardcoded

pub fn find_spell(words: &str) -> Option<&'static SpellData> {

    let words = normalize_words(words);

    if words.is_empty() {

        return None;

    }



    LUA_SPELL_REGISTRY

        .get()

        .and_then(|registry| registry.get(&words))

        .or_else(|| {

            HARDCODED_SPELL_REGISTRY

                .get_or_init(build_hardcoded_registry)

                .get(&words)

        })

}



/// Numero total de spells conhecidas entre registry Lua e fallback.

pub fn spell_count() -> usize {

    let lua_count = LUA_SPELL_REGISTRY.get().map(|m| m.len()).unwrap_or(0);

    let hardcoded_count = HARDCODED_SPELL_REGISTRY

        .get_or_init(build_hardcoded_registry)

        .len();

    lua_count + hardcoded_count

}



/// Execute a spell and return the resolved damage/healing, area, visuals, and

/// optional runtime condition to apply later.

pub fn execute_spell(caster_id: CreatureId, spell: &Spell, target_pos: Position) -> SpellResult {

    let visual_effect = spell_visual_effect(spell);

    let damage_type = spell_combat_type(spell);

    let area = spell_area(spell, target_pos);

    let seed = spell_seed(caster_id, target_pos, spell.spell_id);

    let applied_condition = spell_condition(spell);



    let damage_amount = match spell.attack_type {

        SpellAttackType::SelfHeal => -DamageFormula::spell_damage(

            spell.min_damage.max(0),

            spell.max_damage.max(spell.min_damage.max(0)),

            seed,

        ),

        SpellAttackType::SingleTarget | SpellAttackType::Area => {

            let base_damage = DamageFormula::spell_damage(

                spell.min_damage.max(0),

                spell.max_damage.max(spell.min_damage.max(0)),

                seed,

            );

            DamageFormula::apply_critical_hit(base_damage, seed.wrapping_add(1)).0

        }

        SpellAttackType::None => 0,

    };



    SpellResult {

        damage_amount,

        damage_type,

        affected_positions: area,

        visual_effect,

        applied_condition,

    }

}



fn normalize_words(words: &str) -> String {

    words.trim().to_lowercase()

}



fn spell_seed(caster_id: CreatureId, target_pos: Position, spell_id: u16) -> u64 {

    u64::from(caster_id)

        ^ (u64::from(target_pos.x) << 16)

        ^ (u64::from(target_pos.y) << 32)

        ^ (u64::from(target_pos.z) << 48)

        ^ u64::from(spell_id)

}



fn spell_area(spell: &Spell, target_pos: Position) -> Vec<Position> {

    match spell.attack_type {

        SpellAttackType::Area => {

            CombatArea::circle(spell.area_radius.max(1) as u8).get_affected_positions(target_pos)

        }

        _ => vec![target_pos],

    }

}



fn spell_combat_type(spell: &Spell) -> CombatType {

    let words = spell.words.as_str();

    if matches!(spell.attack_type, SpellAttackType::SelfHeal) {

        return CombatType::Healing;

    }

    if words.contains("flam") {

        return CombatType::FireDamage;

    }

    if words.contains("frigo") {

        return CombatType::IceDamage;

    }

    if words.contains("tera") {

        return CombatType::EarthDamage;

    }

    if words.contains("mort") {

        return CombatType::DeathDamage;

    }

    if words.contains("san") {

        return CombatType::HolyDamage;

    }

    if words.contains("vis") || words.contains("lux") {

        return CombatType::EnergyDamage;

    }

    CombatType::PhysicalDamage

}



fn spell_visual_effect(spell: &Spell) -> u16 {

    if spell.effect_on_target != 0 {

        return spell.effect_on_target;

    }



    match spell.attack_type {

        SpellAttackType::SelfHeal | SpellAttackType::None => 2,

        SpellAttackType::SingleTarget | SpellAttackType::Area => match spell_combat_type(spell) {

            CombatType::FireDamage => 13,

            CombatType::IceDamage => 10,

            CombatType::EarthDamage => 17,

            CombatType::DeathDamage => 16,

            CombatType::HolyDamage => 39,

            CombatType::EnergyDamage => 15,

            CombatType::PhysicalDamage => 1,

            _ => 2,

        },

    }

}



fn spell_condition(spell: &Spell) -> Option<Condition> {

    let words = spell.words.as_str();



    if words.contains("flam") {

        return Some(Condition::new(ConditionType::Fire, 40, 10, -8));

    }

    if words.contains("tera") {

        return Some(Condition::new(ConditionType::Poison, 50, 10, -6));

    }

    if words.contains("vis") && spell.attack_type != SpellAttackType::SelfHeal {

        return Some(Condition::new(ConditionType::Energy, 30, 10, -7));

    }

    if spell.words == "exura gran mas res" {

        return Some(Condition::new(ConditionType::Regeneration, 40, 10, 12).with_mana_delta(5));

    }



    None

}



fn fallback_spell_id(words: &str) -> u16 {

    let mut hash = 0x811C9DC5u32;

    for byte in words.as_bytes() {

        hash ^= u32::from(*byte);

        hash = hash.wrapping_mul(0x01000193);

    }



    let id = (hash % u32::from(u16::MAX)) as u16;

    id.max(1)

}



fn count_classified(registry: &HashMap<String, SpellData>) -> usize {

    registry

        .values()

        .filter(|spell| spell.attack_type != SpellAttackType::None)

        .count()

}



fn build_hardcoded_registry() -> HashMap<String, SpellData> {

    let hardcoded_words = [

        "exori",

        "exori gran",

        "exori min",

        "exori vis",

        "exori flam",

        "exori frigo",

        "exori mort",

        "exori tera",

        "exori con",

        "exori san",

        "exori ico",

        "exori gran ico",

        "exori hur",

        "exori amp vis",

        "exori max vis",

        "exori max flam",

        "exori max frigo",

        "exori max tera",

        "exori gran vis",

        "exori gran flam",

        "exori gran frigo",

        "exori gran mort",

        "exori gran tera",

        "exura",

        "exura gran",

        "exura vita",

        "exura gran mas res",

        "exura sio",

        "exevo gran mas flam",

        "exevo gran mas frigo",

        "exevo gran mas vis",

        "exevo gran mas tera",

        "exevo gran mas mort",

        "exevo mas san",

        "exevo mas flam",

        "exevo vis lux",

        "exevo vis hur",

        "exevo gran vis lux",

        "exevo flam hur",

        "exevo gran flam hur",

        "exevo frigo hur",

        "exevo gran frigo hur",

        "exevo tera hur",

        "exevo max mort",

        "exori mas",

    ];



    hardcoded_words

        .into_iter()

        .map(|words| {

            let mut spell = SpellData {

                spell_id: fallback_spell_id(words),

                name: words.to_string(),

                words: words.to_string(),

                mana: 0,

                level: 0,

                cooldown: 1000,

                group: String::new(),

                attack_type: SpellAttackType::None,

                min_damage: 0,

                max_damage: 0,

                effect_on_target: 0,

                area_radius: 0,

                group_cooldown_ms: None,

                vocations: Vec::new(),
                extra: SpellExtra::default(),

            };

            apply_spell_profile(&mut spell);

            (spell.words.clone(), spell)

        })

        .collect()

}



fn apply_spell_profile(spell: &mut SpellData) {

    spell.attack_type = SpellAttackType::None;

    spell.min_damage = 0;

    spell.max_damage = 0;

    spell.effect_on_target = 0;

    spell.area_radius = 0;



    match spell.words.as_str() {

        // Instant attack spells

        "exori" => {

            spell.attack_type = SpellAttackType::SingleTarget;

            spell.min_damage = 10;

            spell.max_damage = 30;

        }

        "exori gran" => {

            spell.attack_type = SpellAttackType::SingleTarget;

            spell.min_damage = 30;

            spell.max_damage = 60;

        }

        "exori min" => {

            spell.attack_type = SpellAttackType::SingleTarget;

            spell.min_damage = 5;

            spell.max_damage = 15;

        }

        "exori vis" => {

            spell.attack_type = SpellAttackType::SingleTarget;

            spell.min_damage = 15;

            spell.max_damage = 40;

            spell.effect_on_target = 15;

        }

        "exori flam" => {

            spell.attack_type = SpellAttackType::SingleTarget;

            spell.min_damage = 15;

            spell.max_damage = 40;

            spell.effect_on_target = 13;

        }

        "exori frigo" => {

            spell.attack_type = SpellAttackType::SingleTarget;

            spell.min_damage = 15;

            spell.max_damage = 40;

            spell.effect_on_target = 10;

        }

        "exori mort" => {

            spell.attack_type = SpellAttackType::SingleTarget;

            spell.min_damage = 15;

            spell.max_damage = 40;

            spell.effect_on_target = 16;

        }

        "exori tera" => {

            spell.attack_type = SpellAttackType::SingleTarget;

            spell.min_damage = 15;

            spell.max_damage = 40;

            spell.effect_on_target = 17;

        }

        "exori con" => {

            spell.attack_type = SpellAttackType::SingleTarget;

            spell.min_damage = 10;

            spell.max_damage = 25;

        }

        "exori san" => {

            spell.attack_type = SpellAttackType::SingleTarget;

            spell.min_damage = 10;

            spell.max_damage = 30;

        }

        "exori ico" => {

            spell.attack_type = SpellAttackType::SingleTarget;

            spell.min_damage = 20;

            spell.max_damage = 45;

        }

        "exori gran ico" => {

            spell.attack_type = SpellAttackType::SingleTarget;

            spell.min_damage = 45;

            spell.max_damage = 90;

        }

        "exori amp vis" => {

            spell.attack_type = SpellAttackType::SingleTarget;

            spell.min_damage = 25;

            spell.max_damage = 60;

            spell.effect_on_target = 15;

        }

        "exori max vis" => {

            spell.attack_type = SpellAttackType::SingleTarget;

            spell.min_damage = 60;

            spell.max_damage = 120;

            spell.effect_on_target = 15;

        }

        "exori max flam" => {

            spell.attack_type = SpellAttackType::SingleTarget;

            spell.min_damage = 60;

            spell.max_damage = 120;

            spell.effect_on_target = 13;

        }

        "exori max frigo" => {

            spell.attack_type = SpellAttackType::SingleTarget;

            spell.min_damage = 60;

            spell.max_damage = 120;

            spell.effect_on_target = 10;

        }

        "exori max tera" => {

            spell.attack_type = SpellAttackType::SingleTarget;

            spell.min_damage = 60;

            spell.max_damage = 120;

            spell.effect_on_target = 17;

        }

        "exori gran vis" => {

            spell.attack_type = SpellAttackType::SingleTarget;

            spell.min_damage = 40;

            spell.max_damage = 90;

            spell.effect_on_target = 15;

        }

        "exori gran flam" => {

            spell.attack_type = SpellAttackType::SingleTarget;

            spell.min_damage = 40;

            spell.max_damage = 90;

            spell.effect_on_target = 13;

        }

        "exori gran frigo" => {

            spell.attack_type = SpellAttackType::SingleTarget;

            spell.min_damage = 40;

            spell.max_damage = 90;

            spell.effect_on_target = 10;

        }

        "exori gran mort" => {

            spell.attack_type = SpellAttackType::SingleTarget;

            spell.min_damage = 40;

            spell.max_damage = 90;

            spell.effect_on_target = 16;

        }

        "exori gran tera" => {

            spell.attack_type = SpellAttackType::SingleTarget;

            spell.min_damage = 40;

            spell.max_damage = 90;

            spell.effect_on_target = 17;

        }



        // Healing spells

        "exura" => {

            spell.attack_type = SpellAttackType::SelfHeal;

            spell.min_damage = 20;

            spell.max_damage = 50;

        }

        "exura gran" => {

            spell.attack_type = SpellAttackType::SelfHeal;

            spell.min_damage = 60;

            spell.max_damage = 120;

        }

        "exura vita" => {

            spell.attack_type = SpellAttackType::SelfHeal;

            spell.min_damage = 150;

            spell.max_damage = 300;

        }

        "exura gran mas res" => {

            spell.attack_type = SpellAttackType::SelfHeal;

            spell.min_damage = 200;

            spell.max_damage = 400;

        }

        "exura sio" => {

            spell.attack_type = SpellAttackType::SelfHeal;

            spell.min_damage = 80;

            spell.max_damage = 180;

        }



        // Area spells

        "exevo gran mas flam" => {

            spell.attack_type = SpellAttackType::Area;

            spell.min_damage = 80;

            spell.max_damage = 180;

            spell.effect_on_target = 13;

            spell.area_radius = 3;

        }

        "exevo gran mas frigo" => {

            spell.attack_type = SpellAttackType::Area;

            spell.min_damage = 80;

            spell.max_damage = 180;

            spell.effect_on_target = 10;

            spell.area_radius = 3;

        }

        "exevo gran mas vis" => {

            spell.attack_type = SpellAttackType::Area;

            spell.min_damage = 80;

            spell.max_damage = 180;

            spell.effect_on_target = 15;

            spell.area_radius = 3;

        }

        "exevo gran mas tera" => {

            spell.attack_type = SpellAttackType::Area;

            spell.min_damage = 80;

            spell.max_damage = 180;

            spell.effect_on_target = 17;

            spell.area_radius = 3;

        }

        "exevo gran mas mort" => {

            spell.attack_type = SpellAttackType::Area;

            spell.min_damage = 80;

            spell.max_damage = 180;

            spell.effect_on_target = 16;

            spell.area_radius = 3;

        }

        "exevo mas san" => {

            spell.attack_type = SpellAttackType::Area;

            spell.min_damage = 60;

            spell.max_damage = 130;

            spell.area_radius = 3;

        }

        "exevo mas flam" => {

            spell.attack_type = SpellAttackType::Area;

            spell.min_damage = 40;

            spell.max_damage = 100;

            spell.effect_on_target = 13;

            spell.area_radius = 3;

        }

        "exevo vis lux" => {

            spell.attack_type = SpellAttackType::Area;

            spell.min_damage = 30;

            spell.max_damage = 70;

            spell.effect_on_target = 15;

            spell.area_radius = 2;

        }

        "exevo vis hur" => {

            spell.attack_type = SpellAttackType::Area;

            spell.min_damage = 45;

            spell.max_damage = 100;

            spell.effect_on_target = 15;

            spell.area_radius = 3;

        }

        "exevo gran vis lux" => {

            spell.attack_type = SpellAttackType::Area;

            spell.min_damage = 60;

            spell.max_damage = 120;

            spell.effect_on_target = 15;

            spell.area_radius = 3;

        }

        "exevo flam hur" => {

            spell.attack_type = SpellAttackType::Area;

            spell.min_damage = 30;

            spell.max_damage = 80;

            spell.effect_on_target = 13;

            spell.area_radius = 2;

        }

        "exevo gran flam hur" => {

            spell.attack_type = SpellAttackType::Area;

            spell.min_damage = 50;

            spell.max_damage = 110;

            spell.effect_on_target = 13;

            spell.area_radius = 3;

        }

        "exevo frigo hur" => {

            spell.attack_type = SpellAttackType::Area;

            spell.min_damage = 30;

            spell.max_damage = 80;

            spell.effect_on_target = 10;

            spell.area_radius = 2;

        }

        "exevo gran frigo hur" => {

            spell.attack_type = SpellAttackType::Area;

            spell.min_damage = 50;

            spell.max_damage = 110;

            spell.effect_on_target = 10;

            spell.area_radius = 3;

        }

        "exevo tera hur" => {

            spell.attack_type = SpellAttackType::Area;

            spell.min_damage = 30;

            spell.max_damage = 80;

            spell.effect_on_target = 17;

            spell.area_radius = 2;

        }

        "exevo max mort" => {

            spell.attack_type = SpellAttackType::Area;

            spell.min_damage = 70;

            spell.max_damage = 150;

            spell.effect_on_target = 16;

            spell.area_radius = 3;

        }

        "exori mas" => {

            spell.attack_type = SpellAttackType::Area;

            spell.min_damage = 30;

            spell.max_damage = 60;

            spell.area_radius = 2;

        }

        "exori hur" => {

            spell.attack_type = SpellAttackType::Area;

            spell.min_damage = 20;

            spell.max_damage = 45;

            spell.area_radius = 2;

        }

        _ => {}

    }

}



#[cfg(test)]

mod tests {

    use super::*;



    #[test]

    fn test_execute_heal_spell_returns_negative_amount() {

        let spell = find_spell("exura").expect("heal spell should exist");

        let result = execute_spell(1, spell, Position::new(100, 100, 7));



        assert!(result.damage_amount < 0);

        assert_eq!(result.damage_type, CombatType::Healing);

        assert_eq!(result.affected_positions, vec![Position::new(100, 100, 7)]);

    }



    #[test]

    fn test_execute_area_spell_builds_circle() {

        let spell = find_spell("exevo vis hur").expect("area spell should exist");

        let center = Position::new(100, 100, 7);

        let result = execute_spell(5, spell, center);



        assert_eq!(result.damage_type, CombatType::EnergyDamage);

        assert_eq!(result.visual_effect, 15);

        assert_eq!(result.affected_positions.len(), 29);

        assert!(result.affected_positions.contains(&center));

        assert!(result

            .affected_positions

            .contains(&Position::new(103, 100, 7)));

        assert!(result

            .affected_positions

            .contains(&Position::new(100, 97, 7)));

    }



    #[test]

    fn test_execute_spell_returns_condition_for_fire_spell() {

        let spell = find_spell("exori flam").expect("fire spell should exist");

        let result = execute_spell(10, spell, Position::new(100, 100, 7));



        assert!(result.damage_amount > 0);

        let condition = result.applied_condition.expect("fire spell should burn");

        assert_eq!(condition.condition_type, ConditionType::Fire);

        assert_eq!(condition.param, -8);

    }



    // ─────────────────────────────────────────────────────────────────────

    // Pure helpers / classification tests

    // ─────────────────────────────────────────────────────────────────────



    #[test]

    fn test_normalize_words_lowercases_and_trims() {

        assert_eq!(normalize_words("  Exori Min  "), "exori min");

        assert_eq!(normalize_words("EXORI"), "exori");

        assert_eq!(normalize_words(""), "");

    }



    #[test]

    fn test_fallback_spell_id_deterministic_and_nonzero() {

        let id1 = fallback_spell_id("exori");

        let id2 = fallback_spell_id("exori");

        assert_eq!(id1, id2);

        assert!(id1 > 0);

        assert_ne!(fallback_spell_id("exori"), fallback_spell_id("exori gran"));

    }



    #[test]

    fn test_spell_seed_changes_with_inputs() {

        let s1 = spell_seed(1, Position::new(10, 10, 7), 5);

        let s2 = spell_seed(2, Position::new(10, 10, 7), 5);

        let s3 = spell_seed(1, Position::new(11, 10, 7), 5);

        let s4 = spell_seed(1, Position::new(10, 10, 7), 6);

        assert_ne!(s1, s2);

        assert_ne!(s1, s3);

        assert_ne!(s1, s4);

        // Determinismo

        assert_eq!(s1, spell_seed(1, Position::new(10, 10, 7), 5));

    }



    #[test]

    fn test_spell_combat_type_keyword_classification() {

        let mut spell = SpellData {

            spell_id: 1,

            name: "test".into(),

            words: "exori flam".into(),

            mana: 0,

            level: 0,

            cooldown: 0,

            group: String::new(),

            attack_type: SpellAttackType::SingleTarget,

            min_damage: 1,

            max_damage: 10,

            effect_on_target: 0,

            area_radius: 0,

            group_cooldown_ms: None,
            vocations: Vec::new(),
            extra: SpellExtra::default(),
        };

        assert_eq!(spell_combat_type(&spell), CombatType::FireDamage);



        spell.words = "exori frigo".into();

        assert_eq!(spell_combat_type(&spell), CombatType::IceDamage);



        spell.words = "exori tera".into();

        assert_eq!(spell_combat_type(&spell), CombatType::EarthDamage);



        spell.words = "exori mort".into();

        assert_eq!(spell_combat_type(&spell), CombatType::DeathDamage);



        spell.words = "exori san".into();

        assert_eq!(spell_combat_type(&spell), CombatType::HolyDamage);



        spell.words = "exori vis".into();

        assert_eq!(spell_combat_type(&spell), CombatType::EnergyDamage);



        spell.words = "exori".into();

        assert_eq!(spell_combat_type(&spell), CombatType::PhysicalDamage);

    }



    #[test]

    fn test_spell_combat_type_self_heal_overrides_keywords() {

        let spell = SpellData {

            spell_id: 1,

            name: "test".into(),

            // mesmo com keyword "flam", SelfHeal sobrescreve

            words: "flam something".into(),

            mana: 0,

            level: 0,

            cooldown: 0,

            group: String::new(),

            attack_type: SpellAttackType::SelfHeal,

            min_damage: -50,

            max_damage: -10,

            effect_on_target: 0,

            area_radius: 0,

            group_cooldown_ms: None,
            vocations: Vec::new(),
            extra: SpellExtra::default(),
        };

        assert_eq!(spell_combat_type(&spell), CombatType::Healing);

    }



    #[test]

    fn test_spell_visual_effect_explicit_overrides_default() {

        let mut spell = SpellData {

            spell_id: 1,

            name: "test".into(),

            words: "exori flam".into(),

            mana: 0,

            level: 0,

            cooldown: 0,

            group: String::new(),

            attack_type: SpellAttackType::SingleTarget,

            min_damage: 1,

            max_damage: 10,

            effect_on_target: 99, // explicit

            area_radius: 0,

            group_cooldown_ms: None,
            vocations: Vec::new(),
            extra: SpellExtra::default(),
        };

        assert_eq!(spell_visual_effect(&spell), 99);



        spell.effect_on_target = 0;

        // sem explicito, fire = 13

        assert_eq!(spell_visual_effect(&spell), 13);

    }



    #[test]

    fn test_spell_area_returns_single_position_for_non_area() {

        let spell = SpellData {

            spell_id: 1,

            name: "test".into(),

            words: "exori".into(),

            mana: 0,

            level: 0,

            cooldown: 0,

            group: String::new(),

            attack_type: SpellAttackType::SingleTarget,

            min_damage: 1,

            max_damage: 10,

            effect_on_target: 0,

            area_radius: 5, // ignorado para non-area

            group_cooldown_ms: None,
            vocations: Vec::new(),
            extra: SpellExtra::default(),

        };

        let positions = spell_area(&spell, Position::new(50, 50, 7));

        assert_eq!(positions, vec![Position::new(50, 50, 7)]);

    }



    #[test]

    fn test_find_spell_normalizes_lookup() {

        // o registro hardcoded e' built lazy via find_spell.

        let s = find_spell("EXORI").expect("upper-case lookup deve normalizar");

        assert_eq!(s.words, "exori");

    }



    #[test]

    fn test_find_spell_unknown_returns_none() {

        assert!(find_spell("zzzz unknown spell").is_none());

    }



    #[test]

    fn test_apply_spell_profile_sets_known_damage_ranges() {

        let mut spell = SpellData {

            spell_id: 0,

            name: "exori".into(),

            words: "exori".into(),

            mana: 0,

            level: 0,

            cooldown: 0,

            group: String::new(),

            attack_type: SpellAttackType::None,

            min_damage: 0,

            max_damage: 0,

            effect_on_target: 0,

            area_radius: 0,

            group_cooldown_ms: None,
            vocations: Vec::new(),
            extra: SpellExtra::default(),
        };

        apply_spell_profile(&mut spell);

        assert_eq!(spell.attack_type, SpellAttackType::SingleTarget);

        assert!(spell.min_damage > 0);

        assert!(spell.max_damage > spell.min_damage);

    }



    #[test]

    fn test_apply_spell_profile_unknown_keeps_none() {

        let mut spell = SpellData {

            spell_id: 0,

            name: "?".into(),

            words: "totally fake spell".into(),

            mana: 0,

            level: 0,

            cooldown: 0,

            group: String::new(),

            attack_type: SpellAttackType::SingleTarget, // sera resetada

            min_damage: 99,

            max_damage: 99,

            effect_on_target: 0,

            area_radius: 0,

            group_cooldown_ms: None,
            vocations: Vec::new(),
            extra: SpellExtra::default(),
        };

        apply_spell_profile(&mut spell);

        // Unknown spell → reset para None

        assert_eq!(spell.attack_type, SpellAttackType::None);

        assert_eq!(spell.min_damage, 0);

        assert_eq!(spell.max_damage, 0);

    }



    #[test]

    fn test_spell_condition_returns_fire_for_flam_spells() {

        let spell = find_spell("exori flam").expect("exists");

        let cond = spell_condition(spell).expect("flam should burn");

        assert_eq!(cond.condition_type, ConditionType::Fire);

        assert_eq!(cond.param, -8);

    }



    #[test]

    fn test_spell_condition_none_for_neutral_spell() {

        let spell = find_spell("exori").expect("exists");

        assert!(spell_condition(spell).is_none());

    }



    #[test]

    fn test_spell_count_after_classify_is_positive() {

        // Garante que o registro hardcoded foi populado e ha spells classificadas.

        let _ = find_spell("exori"); // forca init

        assert!(spell_count() > 0);

    }



    // ─────────────────────────────────────────────────────────────────────

    // Fase 9p — additional coverage: helpers, classification, edge cases

    // ─────────────────────────────────────────────────────────────────────



    fn make_spell(words: &str, attack_type: SpellAttackType) -> SpellData {

        SpellData {

            spell_id: 1,

            name: words.into(),

            words: words.into(),

            mana: 0,

            level: 0,

            cooldown: 0,

            group: String::new(),

            attack_type,

            min_damage: 10,

            max_damage: 30,

            effect_on_target: 0,

            area_radius: 0,

            group_cooldown_ms: None,
            vocations: Vec::new(),
            extra: SpellExtra::default(),
        }

    }



    #[test]

    fn test_normalize_words_preserves_internal_whitespace() {

        // Trim + lowercase mas mantem o " " interno.

        assert_eq!(normalize_words("  Exori Gran Ico  "), "exori gran ico");

        assert_eq!(normalize_words("\tExori\n"), "exori");

    }



    #[test]

    fn test_normalize_words_returns_empty_for_pure_whitespace() {

        assert_eq!(normalize_words("   "), "");

        assert_eq!(normalize_words("\n\t  "), "");

    }



    #[test]

    fn test_normalize_words_handles_unicode_lowercasing() {

        // ASCII only no nosso dominio mas a funcao usa to_lowercase

        // que e Unicode-aware.

        assert_eq!(normalize_words("ÉXORI"), "éxori");

    }



    #[test]

    fn test_fallback_spell_id_never_zero_for_arbitrary_input() {

        // FNV-1a + max(1) garante > 0 sempre.

        for words in &["a", "exori", "test", "z", "exori gran ico", ""] {

            let id = fallback_spell_id(words);

            assert!(id >= 1, "id for {:?} = {}", words, id);

        }

    }



    #[test]

    fn test_fallback_spell_id_collision_resistance_basic() {

        // Diferentes palavras geram diferentes ids no nosso dominio

        // de spells conhecidas.

        let ids: Vec<u16> = [

            "exori", "exori gran", "exori min", "exori vis", "exori flam",

            "exori frigo", "exori mort", "exori tera", "exura", "exura gran",

            "exura vita", "exevo gran mas flam",

        ]

        .iter()

        .map(|w| fallback_spell_id(w))

        .collect();



        // Pelo menos > 80% sao unicos no conjunto reduzido (sanity).

        let mut sorted = ids.clone();

        sorted.sort();

        sorted.dedup();

        assert!(sorted.len() >= (ids.len() * 8 / 10));

    }



    #[test]

    fn test_spell_seed_is_xor_combination() {

        // Variar cada eixo isoladamente produz seeds distintas.

        let base = spell_seed(0, Position::new(0, 0, 0), 0);

        assert_ne!(base, spell_seed(1, Position::new(0, 0, 0), 0));

        assert_ne!(base, spell_seed(0, Position::new(1, 0, 0), 0));

        assert_ne!(base, spell_seed(0, Position::new(0, 1, 0), 0));

        assert_ne!(base, spell_seed(0, Position::new(0, 0, 1), 0));

        assert_ne!(base, spell_seed(0, Position::new(0, 0, 0), 1));

    }



    #[test]

    fn test_spell_combat_type_keyword_priority_flam_first() {

        // Documenta a ordem: flam vence os outros se vier primeiro no match.

        let s = make_spell("flam frigo tera", SpellAttackType::SingleTarget);

        assert_eq!(spell_combat_type(&s), CombatType::FireDamage);

    }



    #[test]

    fn test_spell_combat_type_lux_classifies_as_energy() {

        // "lux" tambem classifica como Energy (alem de "vis").

        let s = make_spell("exevo gran lux", SpellAttackType::Area);

        assert_eq!(spell_combat_type(&s), CombatType::EnergyDamage);

    }



    #[test]

    fn test_spell_combat_type_no_keyword_defaults_physical() {

        let s = make_spell("exori", SpellAttackType::SingleTarget);

        assert_eq!(spell_combat_type(&s), CombatType::PhysicalDamage);

    }



    #[test]

    fn test_spell_visual_effect_default_for_self_heal_is_two() {

        let s = make_spell("exura", SpellAttackType::SelfHeal);

        assert_eq!(spell_visual_effect(&s), 2);

    }



    #[test]

    fn test_spell_visual_effect_default_for_none_is_two() {

        let s = make_spell("utamo vita", SpellAttackType::None);

        assert_eq!(spell_visual_effect(&s), 2);

    }



    #[test]

    fn test_spell_visual_effect_for_each_combat_type() {

        // Verifica todos os mapeamentos de visual effect.

        let cases = [

            ("flam", 13u16),

            ("frigo", 10),

            ("tera", 17),

            ("mort", 16),

            ("san", 39),

            ("vis", 15),

        ];

        for (kw, expected) in cases {

            let s = make_spell(&format!("exori {}", kw), SpellAttackType::SingleTarget);

            assert_eq!(

                spell_visual_effect(&s),

                expected,

                "kw={} expected={}",

                kw,

                expected

            );

        }

    }



    #[test]

    fn test_spell_visual_effect_physical_default_is_one() {

        let s = make_spell("exori", SpellAttackType::SingleTarget);

        assert_eq!(spell_visual_effect(&s), 1);

    }



    #[test]

    fn test_spell_area_circle_for_area_with_zero_radius_uses_min_one() {

        let mut s = make_spell("exevo mas", SpellAttackType::Area);

        s.area_radius = 0;

        let positions = spell_area(&s, Position::new(50, 50, 7));

        // Radius coerced to 1 → some area > 1 tile.

        assert!(positions.len() >= 1);

        assert!(positions.contains(&Position::new(50, 50, 7)));

    }



    #[test]

    fn test_spell_area_for_self_heal_is_only_target_pos() {

        let s = make_spell("exura", SpellAttackType::SelfHeal);

        assert_eq!(

            spell_area(&s, Position::new(20, 20, 7)),

            vec![Position::new(20, 20, 7)]

        );

    }



    #[test]

    fn test_spell_area_for_none_is_only_target_pos() {

        let s = make_spell("utamo", SpellAttackType::None);

        assert_eq!(

            spell_area(&s, Position::new(20, 20, 7)),

            vec![Position::new(20, 20, 7)]

        );

    }



    #[test]

    fn test_spell_condition_for_tera_spells_is_poison() {

        let s = find_spell("exori tera").expect("exists");

        let c = spell_condition(s).expect("tera should poison");

        assert_eq!(c.condition_type, ConditionType::Poison);

        assert_eq!(c.param, -6);

    }



    #[test]

    fn test_spell_condition_vis_attack_is_energy() {

        let s = find_spell("exori vis").expect("exists");

        let c = spell_condition(s).expect("vis should shock");

        assert_eq!(c.condition_type, ConditionType::Energy);

    }



    #[test]

    fn test_spell_condition_vis_self_heal_is_none() {

        // Surprising: condicional `vis` aplica para attacks mas NAO

        // para SelfHeal. Documentamos comportamento atual.

        let mut s = make_spell("vis self", SpellAttackType::SelfHeal);

        s.words = "vis self".to_string();

        assert!(spell_condition(&s).is_none());

    }



    #[test]

    fn test_spell_condition_special_exura_gran_mas_res_has_mana_delta() {

        let s = find_spell("exura gran mas res").expect("exists");

        let c = spell_condition(s).expect("regen");

        assert_eq!(c.condition_type, ConditionType::Regeneration);

        assert_eq!(c.mana_delta, 5);

        assert_eq!(c.param, 12);

    }



    #[test]

    fn test_count_classified_only_counts_non_none_attack_type() {

        let mut map = HashMap::new();

        map.insert(

            "a".into(),

            make_spell("a", SpellAttackType::SingleTarget),

        );

        map.insert("b".into(), make_spell("b", SpellAttackType::None));

        map.insert("c".into(), make_spell("c", SpellAttackType::SelfHeal));

        map.insert("d".into(), make_spell("d", SpellAttackType::Area));

        assert_eq!(count_classified(&map), 3);

    }



    #[test]

    fn test_apply_spell_profile_resets_before_applying_known() {

        // Mesmo se min_damage estiver alto, apply_spell_profile reseta

        // e depois aplica o profile conhecido.

        let mut s = SpellData {

            spell_id: 0,

            name: "exori".into(),

            words: "exori".into(),

            mana: 0,

            level: 0,

            cooldown: 0,

            group: String::new(),

            attack_type: SpellAttackType::Area,

            min_damage: 9999,

            max_damage: 9999,

            effect_on_target: 77,

            area_radius: 5,

            group_cooldown_ms: None,
            vocations: Vec::new(),
            extra: SpellExtra::default(),
        };

        apply_spell_profile(&mut s);

        assert_eq!(s.attack_type, SpellAttackType::SingleTarget);

        assert_eq!(s.min_damage, 10);

        assert_eq!(s.max_damage, 30);

        assert_eq!(s.effect_on_target, 0); // exori sem effect_on_target

        assert_eq!(s.area_radius, 0);

    }



    #[test]

    fn test_apply_spell_profile_for_area_spell_sets_radius() {

        let mut s = SpellData {

            spell_id: 0,

            name: "exevo gran mas flam".into(),

            words: "exevo gran mas flam".into(),

            mana: 0,

            level: 0,

            cooldown: 0,

            group: String::new(),

            attack_type: SpellAttackType::None,

            min_damage: 0,

            max_damage: 0,

            effect_on_target: 0,

            area_radius: 0,

            group_cooldown_ms: None,
            vocations: Vec::new(),
            extra: SpellExtra::default(),
        };

        apply_spell_profile(&mut s);

        assert_eq!(s.attack_type, SpellAttackType::Area);

        assert_eq!(s.area_radius, 3);

        assert_eq!(s.effect_on_target, 13);

    }



    #[test]

    fn test_apply_spell_profile_for_heal_spell_sets_self_heal() {

        let mut s = SpellData {

            spell_id: 0,

            name: "exura vita".into(),

            words: "exura vita".into(),

            mana: 0,

            level: 0,

            cooldown: 0,

            group: String::new(),

            attack_type: SpellAttackType::None,

            min_damage: 0,

            max_damage: 0,

            effect_on_target: 0,

            area_radius: 0,

            group_cooldown_ms: None,
            vocations: Vec::new(),
            extra: SpellExtra::default(),
        };

        apply_spell_profile(&mut s);

        assert_eq!(s.attack_type, SpellAttackType::SelfHeal);

        assert_eq!(s.min_damage, 150);

        assert_eq!(s.max_damage, 300);

    }



    #[test]

    fn test_find_spell_for_empty_string_returns_none() {

        assert!(find_spell("").is_none());

        assert!(find_spell("   ").is_none());

    }



    #[test]

    fn test_find_spell_for_self_heal_returns_correct_attack_type() {

        let s = find_spell("exura").expect("exists");

        assert_eq!(s.attack_type, SpellAttackType::SelfHeal);

    }



    #[test]

    fn test_find_spell_for_area_returns_radius() {

        let s = find_spell("exevo gran mas flam").expect("exists");

        assert_eq!(s.attack_type, SpellAttackType::Area);

        assert!(s.area_radius >= 1);

    }



    #[test]

    fn test_execute_spell_for_none_attack_type_yields_zero_damage() {

        let s = make_spell("test", SpellAttackType::None);

        let r = execute_spell(1, &s, Position::new(10, 10, 7));

        assert_eq!(r.damage_amount, 0);

    }



    #[test]

    fn test_execute_spell_self_heal_uses_negative_amount() {

        // SelfHeal sempre retorna damage negativo.

        let s = find_spell("exura vita").expect("exists");

        let r = execute_spell(1, s, Position::new(10, 10, 7));

        assert!(r.damage_amount < 0);

        assert_eq!(r.damage_type, CombatType::Healing);

    }



    #[test]

    fn test_execute_spell_single_target_returns_only_target_pos() {

        let s = find_spell("exori").expect("exists");

        let target = Position::new(50, 50, 7);

        let r = execute_spell(1, s, target);

        assert_eq!(r.affected_positions, vec![target]);

    }



    #[test]

    fn test_execute_spell_deterministic_for_same_inputs() {

        // Mesmo (caster, spell_id, target) → mesmo damage (seed-based).

        let s = find_spell("exori").expect("exists");

        let target = Position::new(50, 50, 7);

        let r1 = execute_spell(7, s, target);

        let r2 = execute_spell(7, s, target);

        assert_eq!(r1.damage_amount, r2.damage_amount);

        assert_eq!(r1.affected_positions, r2.affected_positions);

        assert_eq!(r1.visual_effect, r2.visual_effect);

    }



    #[test]

    fn test_execute_spell_area_returns_multiple_positions() {

        let s = find_spell("exevo vis hur").expect("exists");

        let target = Position::new(100, 100, 7);

        let r = execute_spell(1, s, target);

        assert!(r.affected_positions.len() > 1);

        assert!(r.affected_positions.contains(&target));

    }



    #[test]

    fn test_register_lua_spell_with_empty_words_is_noop() {

        // normalize_words("") == "" → register retorna sem inserir.

        register_lua_spell(

            None,

            "  ".into(),

            "Empty".into(),

            10,

            5,

            1000,

            None,

        );

        assert!(find_spell("  ").is_none());

    }



    #[test]

    fn test_register_lua_spell_basic_compat_helper() {

        // O wrapper antigo `register_spell` delega ao register_lua_spell

        // mas executa antes de finalize() — apenas garantimos que nao

        // panique.

        register_spell(

            "test_compat_words".into(),

            "TestCompat".into(),

            10,

            5,

            1000,

        );

        // Nao validamos lookup pois o registry Lua so e visivel apos finalize().

    }



    #[test]

    fn test_spell_data_clone_preserves_fields() {

        let s = make_spell("clone test", SpellAttackType::Area);

        let c = s.clone();

        assert_eq!(c.spell_id, s.spell_id);

        assert_eq!(c.words, s.words);

        assert_eq!(c.attack_type, s.attack_type);

        assert_eq!(c.min_damage, s.min_damage);

        assert_eq!(c.max_damage, s.max_damage);

    }



    #[test]

    fn test_spell_attack_type_default_is_none() {

        assert_eq!(SpellAttackType::default(), SpellAttackType::None);

    }



    #[test]

    fn test_spell_attack_type_partial_eq() {

        assert_eq!(SpellAttackType::Area, SpellAttackType::Area);

        assert_ne!(SpellAttackType::Area, SpellAttackType::SingleTarget);

        assert_ne!(SpellAttackType::SelfHeal, SpellAttackType::None);

    }



    #[test]

    fn test_classify_spells_does_not_panic() {

        // Smoke: roda o reporter de classificacao.

        classify_spells();

    }



    #[test]

    fn test_spell_count_includes_hardcoded_register() {

        // Forca init e checa que tem >= numero de hardcoded spells (44).

        let _ = find_spell("exori");

        assert!(spell_count() >= 44);

    }



    #[test]

    fn test_apply_spell_profile_unknown_words_resets_all_combat_fields() {

        let mut s = SpellData {

            spell_id: 0,

            name: "?".into(),

            words: "fake unknown spell xyz".into(),

            mana: 0,

            level: 0,

            cooldown: 0,

            group: String::new(),

            attack_type: SpellAttackType::Area,

            min_damage: 50,

            max_damage: 100,

            effect_on_target: 99,

            area_radius: 7,

            group_cooldown_ms: None,
            vocations: Vec::new(),
            extra: SpellExtra::default(),
        };

        apply_spell_profile(&mut s);

        assert_eq!(s.attack_type, SpellAttackType::None);

        assert_eq!(s.min_damage, 0);

        assert_eq!(s.max_damage, 0);

        assert_eq!(s.effect_on_target, 0);

        assert_eq!(s.area_radius, 0);

    }



    #[test]

    fn test_find_spell_returns_static_reference() {

        // Lifetime: ponteiro &'static permite share entre threads.

        let s1: &'static SpellData = find_spell("exori").expect("exists");

        let s2: &'static SpellData = find_spell("exori").expect("exists");

        // Mesmo ponteiro (mesma entrada do registry).

        assert!(std::ptr::eq(s1, s2));

    }



    #[test]

    fn test_spell_condition_lone_san_returns_none() {

        // "san" sozinho como keyword nao mapeia condicao especifica.

        let s = make_spell("san test", SpellAttackType::SingleTarget);

        assert!(spell_condition(&s).is_none());

    }



    #[test]

    fn test_execute_spell_visual_effect_matches_explicit_when_set() {

        let s = find_spell("exori vis").expect("exists");

        // exori vis tem effect_on_target = 15

        let r = execute_spell(1, s, Position::new(0, 0, 0));

        assert_eq!(r.visual_effect, 15);

    }



    #[test]

    fn test_fallback_spell_id_within_u16_range() {

        // Hash mod u16::MAX + max(1) sempre cabe em u16.

        for w in &[

            "abc", "long words spell test", "exori", "x", "12345",

        ] {

            let id = fallback_spell_id(w);

            assert!(id >= 1 && id < u16::MAX);

        }

    }



    #[test]

    fn test_register_lua_spell_explicit_id_zero_falls_back_to_hash() {

        // spell_id = Some(0) cai no fallback (filter !=0).

        register_lua_spell(

            Some(0),

            "test_zero_id_words".into(),

            "Test".into(),

            0,

            0,

            0,

            None,

        );

        // Nao validamos o id final pois finalize() ainda nao foi chamado;

        // apenas garantimos nao panicar.

    }



    // ─────────────────────────────────────────────────────────────────────

    // Fase 9v — additional edge case coverage (NEW)

    // ─────────────────────────────────────────────────────────────────────



    #[test]

    fn test_normalize_words_lowercases_all_caps_input() {

        // Caso variantes 100% maiusculo com espacos internos preservados.

        assert_eq!(normalize_words("EXORI GRAN ICO"), "exori gran ico");

        assert_eq!(normalize_words("EXURA"), "exura");

    }



    #[test]

    fn test_normalize_words_mixed_case_keyword_classifies_correctly() {

        // "Flam" (capitalizado) — apos normalize_words vira "flam" e classifica fire.

        let normalized = normalize_words("Exori Flam");

        let s = make_spell(&normalized, SpellAttackType::SingleTarget);

        assert_eq!(spell_combat_type(&s), CombatType::FireDamage);

    }



    #[test]

    fn test_fallback_spell_id_distinct_for_distinct_inputs() {

        // FNV-1a deve gerar IDs distintos para palavras diferentes (alta probabilidade).

        let id_a = fallback_spell_id("exori");

        let id_b = fallback_spell_id("exori gran");

        let id_c = fallback_spell_id("exura");

        assert_ne!(id_a, id_b);

        assert_ne!(id_a, id_c);

        assert_ne!(id_b, id_c);

    }



    #[test]

    fn test_fallback_spell_id_empty_string_still_nonzero() {

        // FNV-1a com input vazio retorna o seed, mod u16::MAX -> max(1) garante >= 1.

        let id = fallback_spell_id("");

        assert!(id >= 1);

    }



    #[test]

    fn test_fallback_spell_id_single_char_consistency() {

        // ID determinístico para mesma entrada (re-chamadas).

        let a1 = fallback_spell_id("a");

        let a2 = fallback_spell_id("a");

        assert_eq!(a1, a2);

    }



    #[test]

    fn test_spell_seed_preserves_spell_id_low_bits_for_zero_pos_zero_caster() {

        // Com caster=0 e pos=(0,0,0), seed colapsa para u64::from(spell_id).

        let pos = Position::new(0, 0, 0);

        assert_eq!(spell_seed(0, pos, 0), 0);

        assert_eq!(spell_seed(0, pos, 1234), 1234);

        assert_eq!(spell_seed(0, pos, u16::MAX), u64::from(u16::MAX));

    }



    #[test]

    fn test_spell_seed_caster_id_xors_into_low_bits() {

        // caster_id ocupa bits baixos; pos.x desloca 16; pos.y 32; pos.z 48.

        let pos = Position::new(0, 0, 0);

        let seed = spell_seed(0xFFFF_FFFF, pos, 0);

        assert_eq!(seed, 0xFFFF_FFFFu64);

    }



    #[test]

    fn test_spell_seed_position_z_shifts_to_high_bits() {

        // pos.z << 48 produz bits altos.

        let pos = Position::new(0, 0, 7);

        let seed = spell_seed(0, pos, 0);

        assert_eq!(seed, 7u64 << 48);

    }



    #[test]

    fn test_spell_area_radius_scales_with_input() {

        // Raio maior produz mais posicoes afetadas.

        let mut s = make_spell("exori area test", SpellAttackType::Area);

        s.area_radius = 1;

        let r1 = spell_area(&s, Position::new(50, 50, 7)).len();

        s.area_radius = 3;

        let r3 = spell_area(&s, Position::new(50, 50, 7)).len();

        s.area_radius = 5;

        let r5 = spell_area(&s, Position::new(50, 50, 7)).len();

        assert!(r1 < r3);

        assert!(r3 < r5);

    }



    #[test]

    fn test_spell_area_self_heal_ignores_radius() {

        // SelfHeal nunca expande area mesmo com radius > 0.

        let mut s = make_spell("exura test", SpellAttackType::SelfHeal);

        s.area_radius = 10;

        let center = Position::new(100, 100, 7);

        assert_eq!(spell_area(&s, center), vec![center]);

    }



    #[test]

    fn test_spell_combat_type_self_heal_with_attack_keyword_returns_healing() {

        // SelfHeal vence keywords como "flam" / "tera".

        let s_flam = make_spell("flam heal", SpellAttackType::SelfHeal);

        assert_eq!(spell_combat_type(&s_flam), CombatType::Healing);

        let s_tera = make_spell("tera heal", SpellAttackType::SelfHeal);

        assert_eq!(spell_combat_type(&s_tera), CombatType::Healing);

    }



    #[test]

    fn test_spell_combat_type_keyword_substring_matches_anywhere() {

        // "flam" em qualquer posicao da palavra dispara fire.

        let s = make_spell("xxxflamxxx", SpellAttackType::SingleTarget);

        assert_eq!(spell_combat_type(&s), CombatType::FireDamage);

    }



    #[test]

    fn test_spell_visual_effect_explicit_overrides_self_heal_default() {

        // effect_on_target != 0 vence a regra default-2 do SelfHeal.

        let mut s = make_spell("exura custom", SpellAttackType::SelfHeal);

        s.effect_on_target = 42;

        assert_eq!(spell_visual_effect(&s), 42);

    }



    #[test]

    fn test_spell_visual_effect_explicit_overrides_none_default() {

        // None com effect_on_target explicito retorna o explicito.

        let mut s = make_spell("any", SpellAttackType::None);

        s.effect_on_target = 99;

        assert_eq!(spell_visual_effect(&s), 99);

    }



    #[test]

    fn test_spell_condition_flam_self_heal_still_returns_fire() {

        // Documenta o comportamento atual: spell_condition checa "flam"

        // antes de checar SelfHeal — aplica condicao fire mesmo em SelfHeal.

        // Comportamento provavelmente nao intencional mas atual.

        let s = make_spell("exura flam", SpellAttackType::SelfHeal);

        let c = spell_condition(&s).expect("flam still maps to fire");

        assert_eq!(c.condition_type, ConditionType::Fire);

    }



    #[test]

    fn test_spell_condition_keyword_priority_flam_over_tera() {

        // "flam" e checado antes de "tera" — palavra com ambos vira fire.

        let s = make_spell("flam tera mix", SpellAttackType::SingleTarget);

        let c = spell_condition(&s).expect("flam wins");

        assert_eq!(c.condition_type, ConditionType::Fire);

    }



    #[test]

    fn test_spell_condition_exura_gran_mas_res_only_exact_match() {

        // Variantes proximas (espacos extras nao normalizados) nao casam.

        let s_close = make_spell("exura gran mas resx", SpellAttackType::SelfHeal);

        // Nao casa o branch especifico — sem fire/tera/vis tambem.

        assert!(spell_condition(&s_close).is_none());

    }



    #[test]

    fn test_count_classified_empty_registry_returns_zero() {

        let empty: HashMap<String, SpellData> = HashMap::new();

        assert_eq!(count_classified(&empty), 0);

    }



    #[test]

    fn test_count_classified_all_none_returns_zero() {

        let mut m: HashMap<String, SpellData> = HashMap::new();

        m.insert("a".into(), make_spell("a", SpellAttackType::None));

        m.insert("b".into(), make_spell("b", SpellAttackType::None));

        assert_eq!(count_classified(&m), 0);

    }



    #[test]

    fn test_count_classified_mixed_attack_types() {

        let mut m: HashMap<String, SpellData> = HashMap::new();

        m.insert("a".into(), make_spell("a", SpellAttackType::SingleTarget));

        m.insert("b".into(), make_spell("b", SpellAttackType::Area));

        m.insert("c".into(), make_spell("c", SpellAttackType::SelfHeal));

        m.insert("d".into(), make_spell("d", SpellAttackType::None));

        assert_eq!(count_classified(&m), 3);

    }



    #[test]

    fn test_apply_spell_profile_hardcoded_areas_have_radius_set() {

        // Area spells em hardcoded registry tem radius > 0 e attack_type Area.

        let area_words = [

            "exevo gran mas flam",

            "exevo gran mas frigo",

            "exevo gran mas vis",

            "exevo vis hur",

        ];

        for w in &area_words {

            let s = find_spell(w).unwrap_or_else(|| panic!("missing {}", w));

            assert_eq!(s.attack_type, SpellAttackType::Area, "{}", w);

            assert!(s.area_radius > 0, "{} radius=0", w);

        }

    }



    #[test]

    fn test_apply_spell_profile_self_heal_has_positive_damage_range() {

        // Self-heal spells: damage range positivo (negado em execute_spell).

        let heal_words = ["exura", "exura gran", "exura vita", "exura sio"];

        for w in &heal_words {

            let s = find_spell(w).unwrap_or_else(|| panic!("missing {}", w));

            assert_eq!(s.attack_type, SpellAttackType::SelfHeal, "{}", w);

            assert!(s.min_damage > 0, "{} min<=0", w);

            assert!(s.max_damage >= s.min_damage, "{} max<min", w);

        }

    }



    #[test]

    fn test_find_spell_case_insensitive_via_normalize() {

        // Lookups via find_spell normalizam — variantes de case casam.

        let lower = find_spell("exori").expect("exists");

        let upper = find_spell("EXORI").expect("exists");

        let mixed = find_spell("ExOrI").expect("exists");

        // Mesmo ponteiro static.

        assert!(std::ptr::eq(lower, upper));

        assert!(std::ptr::eq(lower, mixed));

    }



    #[test]

    fn test_find_spell_with_surrounding_whitespace_normalizes() {

        let trimmed = find_spell("exori").expect("exists");

        let padded = find_spell("   exori  ").expect("exists after trim");

        assert!(std::ptr::eq(trimmed, padded));

    }



    #[test]

    fn test_execute_spell_zero_damage_range_returns_zero() {

        // min=max=0 -> spell_damage(0,0,seed) == 0 -> dano 0.

        let mut s = make_spell("xxx zero dmg", SpellAttackType::SingleTarget);

        s.min_damage = 0;

        s.max_damage = 0;

        let r = execute_spell(7, &s, Position::new(10, 10, 7));

        // SingleTarget aplica critical mas base 0 → 0.

        assert_eq!(r.damage_amount, 0);

    }



    #[test]

    fn test_execute_spell_negative_min_clamped_to_zero() {

        // Caso patologico: max(0) garante que valores negativos viram 0.

        let mut s = make_spell("neg dmg", SpellAttackType::SingleTarget);

        s.min_damage = -50;

        s.max_damage = -10;

        let r = execute_spell(1, &s, Position::new(0, 0, 0));

        // Apos clamp ambos viram 0 → spell_damage(0, 0) == 0.

        assert_eq!(r.damage_amount, 0);

    }



    #[test]

    fn test_execute_spell_self_heal_with_zero_range_yields_zero() {

        let mut s = make_spell("exura zero", SpellAttackType::SelfHeal);

        s.min_damage = 0;

        s.max_damage = 0;

        let r = execute_spell(1, &s, Position::new(0, 0, 0));

        assert_eq!(r.damage_amount, 0);

        assert_eq!(r.damage_type, CombatType::Healing);

    }



    #[test]

    fn test_execute_spell_max_u16_spell_id_does_not_panic() {

        let mut s = make_spell("max id", SpellAttackType::SingleTarget);

        s.spell_id = u16::MAX;

        let _r = execute_spell(u32::MAX, &s, Position::new(u16::MAX, u16::MAX, 15));

        // Apenas valida que nao panica (overflow-safe).

    }



    #[test]

    fn test_execute_spell_area_includes_target_pos_in_affected() {

        let mut s = make_spell("area inc", SpellAttackType::Area);

        s.area_radius = 2;

        let center = Position::new(200, 200, 5);

        let r = execute_spell(3, &s, center);

        assert!(r.affected_positions.contains(&center));

        assert!(r.affected_positions.len() > 1);

    }



    #[test]

    fn test_spell_data_default_via_struct_literal() {

        // SpellAttackType::default() = None; cobre clone-eq a partir de literal.

        let s = SpellData {

            spell_id: 0,

            name: String::new(),

            words: String::new(),

            mana: 0,

            level: 0,

            cooldown: 0,

            group: String::new(),

            attack_type: SpellAttackType::default(),

            min_damage: 0,

            max_damage: 0,

            effect_on_target: 0,

            area_radius: 0,

            group_cooldown_ms: None,
            vocations: Vec::new(),
            extra: SpellExtra::default(),
        };

        assert_eq!(s.attack_type, SpellAttackType::None);

    }



    #[test]

    fn test_spell_count_consistent_across_calls() {

        // Sem registry Lua (nao-finalize), spell_count e estavel.

        let n1 = spell_count();

        let n2 = spell_count();

        assert_eq!(n1, n2);

    }



    #[test]

    fn test_spell_combat_type_san_alone_classifies_holy() {

        // "san" como substring (sem ser parte de keyword maior) → Holy.

        let s = make_spell("exori san test", SpellAttackType::SingleTarget);

        assert_eq!(spell_combat_type(&s), CombatType::HolyDamage);

    }



    #[test]

    fn test_spell_combat_type_mort_classifies_death() {

        let s = make_spell("exori mort", SpellAttackType::SingleTarget);

        assert_eq!(spell_combat_type(&s), CombatType::DeathDamage);

    }



    #[test]

    fn test_spell_combat_type_frigo_classifies_ice() {

        let s = make_spell("exori frigo", SpellAttackType::SingleTarget);

        assert_eq!(spell_combat_type(&s), CombatType::IceDamage);

    }



    #[test]

    fn test_spell_visual_effect_zero_radius_area_uses_combat_type_default() {

        // Area spell sem effect_on_target explicito -> usa default por combat type.

        let mut s = make_spell("exori flam area", SpellAttackType::Area);

        s.effect_on_target = 0;

        s.area_radius = 1;

        // "flam" -> fire -> 13.

        assert_eq!(spell_visual_effect(&s), 13);

    }



    #[test]

    fn test_apply_spell_profile_hardcoded_words_all_classified() {

        // Cada palavra do hardcoded registry produz attack_type != None.

        let registry = build_hardcoded_registry();

        for (words, spell) in registry.iter() {

            assert_ne!(

                spell.attack_type,

                SpellAttackType::None,

                "hardcoded {} ficou None",

                words

            );

        }

    }


    #[test]
    fn unlock_ignores_learned_and_other_vocations() {
        let spell = |spell_id, level, vocation: &str| SpellData {
            spell_id,
            level,
            vocations: vec![vocation.to_string()],
            extra: SpellExtra { has_id: true, ..SpellExtra::default() },
            ..SpellData::default()
        };
        let mut learned = spell(4, 20, "Druid");
        learned.extra.need_learn = true;
        let mut magic = spell(5, 1, "Druid");
        magic.extra.magic_level = 3;
        let mut derived = spell(6, 20, "Druid");
        derived.extra.has_id = false;
        let spells = [
            spell(1, 20, "Druid"),
            spell(2, 21, "druid"),
            spell(3, 20, "Knight"),
            learned,
            magic,
            derived,
        ];
        let unlocked = |old, new| unlocked_between(spells.iter(), "Druid", old, new);
        assert_eq!(unlocked((19, 0), (20, 0)), vec![1]);
        assert_eq!(unlocked((19, 0), (25, 0)), vec![1, 2]);
        assert_eq!(unlocked((20, 0), (20, 0)), Vec::<u16>::new());
        assert_eq!(unlocked((20, 2), (20, 3)), vec![5]);
    }

    #[test]
    fn spell_groups_match_the_client_ids() {
        assert_eq!(spell_group_id("Attack"), 1);
        assert_eq!(spell_group_id("stance"), 11);
        assert_eq!(spell_group_id(""), 0);
    }
}
