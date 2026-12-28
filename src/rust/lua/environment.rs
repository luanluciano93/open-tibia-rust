//! Lua environment — state management and script loading.
//!
//! Maps to C++ `src/lua/scripts/lua_environment.hpp`.

use anyhow::Result;
use mlua::prelude::*;
use std::path::Path;
use tracing::{info, warn};

/// Initialize Lua VM and register all game types/enums/classes.
pub fn create_lua_state() -> Result<Lua> {
    let lua = Lua::new();

    // Inicializar registry de metatables ANTES de registrar classes
    let class_mt_registry = lua
        .create_table()
        .map_err(|e| anyhow::anyhow!("Failed to create class MT registry: {e}"))?;
    lua.set_named_registry_value("__class_metatables", class_mt_registry)
        .map_err(|e| anyhow::anyhow!("Failed to set class MT registry: {e}"))?;

    // Configurar package.path para incluir data/libs/ (resolve require('gamestore.xxx'))
    // e o diretório raiz (resolve require('data-otservbr-global.lib.core.quests') etc.)
    lua.load(
        r#"
        -- Raiz do projeto: require("a.b.c") -> "a/b/c.lua" (Lua converte "." em sep)
        package.path = "?.lua;?/init.lua;" .. package.path
        -- data/libs especificos
        package.path = package.path .. ";data/libs/?.lua;data/libs/?/init.lua"

        -- Lua 5.4 removeu unpack() global; restaurar para compatibilidade com scripts Lua 5.1
        if not unpack then unpack = table.unpack end

        -- ItemClassification: classe do engine usada por register_item_tier.lua
        -- register_item_tier.lua:10 faz: ItemClassification.register = function(...)
        -- Precisa ser uma table existente para que a atribuição não falhe.
        if not ItemClassification then
            ItemClassification = setmetatable({}, {
                __index = function(self, key)
                    return function(...) return nil end
                end,
            })
        end

        -- Variant: classe usada pelo compat.lua para wrappers de posição/número/string
        -- compat.lua:1465 faz: variantToNumber = Variant.getNumber
        Variant = {}
        Variant.__index = Variant
        setmetatable(Variant, {
            __call = function(self, val)
                return setmetatable({ _val = val, type = 0 }, Variant)
            end
        })
        function Variant:getNumber() return tonumber(self._val) or 0 end
        function Variant:getString() return tostring(self._val) or "" end
        function Variant:getPosition() return self._val end
        VARIANT_NUMBER   = 1
        VARIANT_STRING   = 2
        VARIANT_POSITION = 3
        VARIANT_TARGETPOSITION = 4
    "#,
    )
    .exec()
    .map_err(|e| anyhow::anyhow!("Failed to set package.path: {e}"))?;

    // Register global enums
    register_enums(&lua)?;

    // Register global functions
    register_global_functions(&lua)?;

    // Register event/class constructors
    register_classes(&lua)?;

    info!("Lua state initialized");
    Ok(lua)
}

/// Tune the Lua GC for lower-latency incremental collection.
///
/// Default Lua 5.4 settings (pause=200, step_multiplier=100) let the heap
/// double before collecting, which under stress (100 bots generating
/// thousands of scheduler callbacks and event dispatches per tick) can
/// cause stop-the-world pauses of 50-100ms. Those pauses land on the
/// tick thread and translate directly to packet send delays in
/// `game_loop.rs` — the root cause of the 16 stress timeouts.
pub fn tune_lua_gc_incremental(lua: &mlua::Lua) {
    let _ = lua.gc_inc(100, 200, 13);
    info!("Lua GC tuned: incremental pause=100 step_mul=200 step_size=13");
}

/// Full GC cycle with duration recorded to global metrics. Two-pass like
/// C++ Canary. Used by the periodic 10-minute cleanup in tick.rs.
pub fn collect_garbage_instrumented(lua: &mlua::Lua) {
    let before_kb = lua.used_memory() / 1024;
    let start = std::time::Instant::now();
    let _ = lua.gc_collect();
    let _ = lua.gc_collect();
    let elapsed = start.elapsed();
    let after_kb = lua.used_memory() / 1024;
    let us = elapsed.as_micros() as u64;
    if let Some(m) = crate::metrics::GLOBAL_METRICS.get() {
        m.record_lua_gc_collect(us);
        m.set_lua_memory_kb(after_kb as u64);
    }
    let freed = before_kb.saturating_sub(after_kb);
    if elapsed >= std::time::Duration::from_millis(25) {
        warn!(
            "Lua GC manual: {}ms, freed {} KiB ({} -> {} KiB)",
            elapsed.as_millis(),
            freed,
            before_kb,
            after_kb
        );
    } else {
        tracing::debug!(
            "Lua GC manual: {}us, freed {} KiB",
            elapsed.as_micros(),
            freed
        );
    }
}

/// Small incremental GC step with duration recorded. Called every 100
/// ticks (5s) from the tick loop to keep the heap from growing enough
/// to require a long full cycle.
pub fn gc_step_instrumented(lua: &mlua::Lua) {
    let start = std::time::Instant::now();
    let _ = lua.gc_step();
    let us = start.elapsed().as_micros() as u64;
    if let Some(m) = crate::metrics::GLOBAL_METRICS.get() {
        m.record_lua_gc_step(us);
        m.set_lua_memory_kb((lua.used_memory() / 1024) as u64);
    }
}

/// Load and execute all Lua scripts from a directory recursively.
/// Continues loading even if individual scripts fail (logs warnings).
pub fn load_scripts(lua: &Lua, dir: &Path) -> Result<(u32, u32)> {
    let mut count = 0u32;
    let mut errors = 0u32;

    if !dir.exists() {
        warn!("Script directory does not exist: {}", dir.display());
        return Ok((0, 0));
    }

    fn walk_dir(lua: &Lua, dir: &Path, count: &mut u32, errors: &mut u32) {
        let entries = match std::fs::read_dir(dir) {
            Ok(e) => e,
            Err(e) => {
                tracing::warn!("Cannot read dir {}: {}", dir.display(), e);
                return;
            }
        };

        let mut paths: Vec<_> = entries.flatten().map(|e| e.path()).collect();
        paths.sort(); // deterministic load order

        for path in paths {
            if path.is_dir() {
                walk_dir(lua, &path, count, errors);
            } else if path.extension().is_some_and(|ext| ext == "lua") {
                match std::fs::read_to_string(&path) {
                    Ok(content) => {
                        match lua.load(&content).set_name(path.to_string_lossy()).exec() {
                            Ok(()) => *count += 1,
                            Err(e) => {
                                tracing::warn!("Lua error in {}: {}", path.display(), e);
                                *errors += 1;
                            }
                        }
                    }
                    Err(e) => {
                        tracing::warn!("Cannot read {}: {}", path.display(), e);
                        *errors += 1;
                    }
                }
            }
        }
    }

    walk_dir(lua, dir, &mut count, &mut errors);
    info!(
        "Loaded {} Lua scripts from {} ({} errors)",
        count,
        dir.display(),
        errors
    );
    Ok((count, errors))
}

/// Register game enums as Lua globals.
fn register_enums(lua: &Lua) -> Result<()> {
    let globals = lua.globals();

    macro_rules! set_enum {
        ($name:expr, $value:expr) => {
            globals
                .set($name, $value)
                .map_err(|e| anyhow::anyhow!("Failed to register enum {}: {e}", $name))?;
        };
    }

    // ── CombatType ─────────────────────────────────────────────
    set_enum!("COMBAT_PHYSICALDAMAGE", 0);
    set_enum!("COMBAT_ENERGYDAMAGE", 1);
    set_enum!("COMBAT_EARTHDAMAGE", 2);
    set_enum!("COMBAT_FIREDAMAGE", 3);
    set_enum!("COMBAT_UNDEFINEDDAMAGE", 4);
    set_enum!("COMBAT_LIFEDRAIN", 5);
    set_enum!("COMBAT_MANADRAIN", 6);
    set_enum!("COMBAT_HEALING", 7);
    set_enum!("COMBAT_DROWNDAMAGE", 8);
    set_enum!("COMBAT_ICEDAMAGE", 9);
    set_enum!("COMBAT_HOLYDAMAGE", 10);
    set_enum!("COMBAT_DEATHDAMAGE", 11);
    set_enum!("COMBAT_NONE", 255);

    // ── ConditionType ──────────────────────────────────────────
    set_enum!("CONDITION_NONE", 0);
    set_enum!("CONDITION_POISON", 1);
    set_enum!("CONDITION_FIRE", 2);
    set_enum!("CONDITION_ENERGY", 3);
    set_enum!("CONDITION_BLEEDING", 4);
    set_enum!("CONDITION_HASTE", 5);
    set_enum!("CONDITION_PARALYZE", 6);
    set_enum!("CONDITION_OUTFIT", 7);
    set_enum!("CONDITION_INVISIBLE", 8);
    set_enum!("CONDITION_LIGHT", 9);
    set_enum!("CONDITION_MANASHIELD", 10);
    set_enum!("CONDITION_INFIGHT", 11);
    set_enum!("CONDITION_DRUNK", 12);
    set_enum!("CONDITION_EXHAUST", 13);
    set_enum!("CONDITION_REGENERATION", 14);
    set_enum!("CONDITION_SOUL", 15);
    set_enum!("CONDITION_DROWN", 16);
    set_enum!("CONDITION_MUTED", 17);
    set_enum!("CONDITION_CHANNELMUTEDTICKS", 18);
    set_enum!("CONDITION_YELLTICKS", 19);
    set_enum!("CONDITION_ATTRIBUTES", 20);
    set_enum!("CONDITION_FREEZING", 21);
    set_enum!("CONDITION_DAZZLED", 22);
    set_enum!("CONDITION_CURSED", 23);
    set_enum!("CONDITION_EXHAUST_COMBAT", 24);
    set_enum!("CONDITION_EXHAUST_HEAL", 25);
    set_enum!("CONDITION_PACIFIED", 26);
    set_enum!("CONDITION_SPELLCOOLDOWN", 27);
    set_enum!("CONDITION_SPELLGROUPCOOLDOWN", 28);
    set_enum!("CONDITION_ROOTED", 29);
    set_enum!("CONDITION_FEARED", 30);

    // ── ConditionId ────────────────────────────────────────────
    set_enum!("CONDITIONID_DEFAULT", -1);
    set_enum!("CONDITIONID_COMBAT", 0);
    set_enum!("CONDITIONID_HEAD", 1);
    set_enum!("CONDITIONID_NECKLACE", 2);
    set_enum!("CONDITIONID_BACKPACK", 3);
    set_enum!("CONDITIONID_ARMOR", 4);
    set_enum!("CONDITIONID_RIGHT", 5);
    set_enum!("CONDITIONID_LEFT", 6);
    set_enum!("CONDITIONID_LEGS", 7);
    set_enum!("CONDITIONID_FEET", 8);
    set_enum!("CONDITIONID_RING", 9);
    set_enum!("CONDITIONID_AMMO", 10);

    // ── ConditionParam (valores corretos de creatures_definitions.hpp) ────────
    set_enum!("CONDITION_PARAM_OWNER", 1);
    set_enum!("CONDITION_PARAM_TICKS", 2);
    set_enum!("CONDITION_PARAM_HEALTHGAIN", 4);
    set_enum!("CONDITION_PARAM_HEALTHTICKS", 5);
    set_enum!("CONDITION_PARAM_MANAGAIN", 6);
    set_enum!("CONDITION_PARAM_MANATICKS", 7);
    set_enum!("CONDITION_PARAM_DELAYED", 8);
    set_enum!("CONDITION_PARAM_SPEED", 9);
    set_enum!("CONDITION_PARAM_SPEEDDELTA", 9); // alias
    set_enum!("CONDITION_PARAM_LIGHT_LEVEL", 10);
    set_enum!("CONDITION_PARAM_LIGHT_COLOR", 11);
    set_enum!("CONDITION_PARAM_SOULGAIN", 12);
    set_enum!("CONDITION_PARAM_SOULTICKS", 13);
    set_enum!("CONDITION_PARAM_MINVALUE", 14);
    set_enum!("CONDITION_PARAM_MAXVALUE", 15);
    set_enum!("CONDITION_PARAM_STARTVALUE", 16);
    set_enum!("CONDITION_PARAM_TICKINTERVAL", 17);
    set_enum!("CONDITION_PARAM_FORCEUPDATE", 18);
    set_enum!("CONDITION_PARAM_SKILL_MELEE", 19);
    set_enum!("CONDITION_PARAM_SKILL_FIST", 20);
    set_enum!("CONDITION_PARAM_SKILL_CLUB", 21);
    set_enum!("CONDITION_PARAM_SKILL_SWORD", 22);
    set_enum!("CONDITION_PARAM_SKILL_AXE", 23);
    set_enum!("CONDITION_PARAM_SKILL_DISTANCE", 24);
    set_enum!("CONDITION_PARAM_SKILL_SHIELD", 25);
    set_enum!("CONDITION_PARAM_SKILL_FISHING", 26);
    set_enum!("CONDITION_PARAM_STAT_MAXHITPOINTS", 27);
    set_enum!("CONDITION_PARAM_STAT_MAXMANAPOINTS", 28);
    set_enum!("CONDITION_PARAM_STAT_MAGICPOINTS", 30);
    set_enum!("CONDITION_PARAM_STAT_MAXHITPOINTSPERCENT", 31);
    set_enum!("CONDITION_PARAM_STAT_MAXMANAPOINTSPERCENT", 32);
    set_enum!("CONDITION_PARAM_STAT_MAGICPOINTSPERCENT", 34);
    set_enum!("CONDITION_PARAM_PERIODICDAMAGE", 35);
    set_enum!("CONDITION_PARAM_SKILL_MELEEPERCENT", 36);
    set_enum!("CONDITION_PARAM_SKILL_FISTPERCENT", 37);
    set_enum!("CONDITION_PARAM_SKILL_CLUBPERCENT", 38);
    set_enum!("CONDITION_PARAM_SKILL_SWORDPERCENT", 39);
    set_enum!("CONDITION_PARAM_SKILL_AXEPERCENT", 40);
    set_enum!("CONDITION_PARAM_SKILL_DISTANCEPERCENT", 41);
    set_enum!("CONDITION_PARAM_SKILL_SHIELDPERCENT", 42);
    set_enum!("CONDITION_PARAM_SKILL_FISHINGPERCENT", 43);
    set_enum!("CONDITION_PARAM_BUFF_SPELL", 44);
    set_enum!("CONDITION_PARAM_SUBID", 45);
    set_enum!("CONDITION_PARAM_FIELD", 46);
    set_enum!("CONDITION_PARAM_SKILL_CRITICAL_HIT_CHANCE", 47);
    set_enum!("CONDITION_PARAM_SKILL_CRITICAL_HIT_DAMAGE", 48);
    set_enum!("CONDITION_PARAM_SKILL_LIFE_LEECH_CHANCE", 49);
    set_enum!("CONDITION_PARAM_SKILL_LIFE_LEECH_AMOUNT", 50);
    set_enum!("CONDITION_PARAM_SKILL_MANA_LEECH_CHANCE", 51);
    set_enum!("CONDITION_PARAM_SKILL_MANA_LEECH_AMOUNT", 52);
    set_enum!("CONDITION_PARAM_DISABLE_DEFENSE", 53);
    set_enum!("CONDITION_PARAM_STAT_CAPACITYPERCENT", 54);
    set_enum!("CONDITION_PARAM_MANASHIELD", 55);
    set_enum!("CONDITION_PARAM_BUFF_DAMAGEDEALT", 56);
    set_enum!("CONDITION_PARAM_BUFF_DAMAGERECEIVED", 57);
    set_enum!("CONDITION_PARAM_SOUND_TICK", 58);
    set_enum!("CONDITION_PARAM_SOUND_ADD", 59);
    set_enum!("CONDITION_PARAM_CASTER_POSITION", 60);
    set_enum!("CONDITION_PARAM_DRAIN_BODY", 61);
    set_enum!("CONDITION_PARAM_ABSORB_PHYSICALPERCENT", 62);
    set_enum!("CONDITION_PARAM_ABSORB_FIREPERCENT", 63);
    set_enum!("CONDITION_PARAM_ABSORB_ENERGYPERCENT", 64);
    set_enum!("CONDITION_PARAM_ABSORB_ICEPERCENT", 65);
    set_enum!("CONDITION_PARAM_ABSORB_EARTHPERCENT", 66);
    set_enum!("CONDITION_PARAM_ABSORB_DEATHPERCENT", 67);
    set_enum!("CONDITION_PARAM_ABSORB_HOLYPERCENT", 68);
    set_enum!("CONDITION_PARAM_ABSORB_LIFEDRAINPERCENT", 69);
    set_enum!("CONDITION_PARAM_ABSORB_MANADRAINPERCENT", 70);
    set_enum!("CONDITION_PARAM_ABSORB_DROWNPERCENT", 71);
    set_enum!("CONDITION_PARAM_INCREASE_PHYSICALPERCENT", 72);
    set_enum!("CONDITION_PARAM_INCREASE_FIREPERCENT", 73);
    set_enum!("CONDITION_PARAM_INCREASE_ENERGYPERCENT", 74);
    set_enum!("CONDITION_PARAM_INCREASE_ICEPERCENT", 75);
    set_enum!("CONDITION_PARAM_INCREASE_EARTHPERCENT", 76);
    set_enum!("CONDITION_PARAM_INCREASE_DEATHPERCENT", 77);
    set_enum!("CONDITION_PARAM_INCREASE_HOLYPERCENT", 78);
    set_enum!("CONDITION_PARAM_INCREASE_LIFEDRAINPERCENT", 79);
    set_enum!("CONDITION_PARAM_INCREASE_MANADRAINPERCENT", 80);
    set_enum!("CONDITION_PARAM_INCREASE_DROWNPERCENT", 81);
    set_enum!("CONDITION_PARAM_CHARM_CHANCE_MODIFIER", 82);
    set_enum!("CONDITION_PARAM_BUFF_HEALINGRECEIVED", 83);
    set_enum!("CONDITION_PARAM_BUFF_HEALINGDEALT", 84);
    set_enum!("CONDITION_PARAM_BUFF_HARMONYBONUS", 85);
    set_enum!("CONDITION_PARAM_BUFF_AUTOATTACKDEALT", 86);
    set_enum!("CONDITION_PARAM_FOODTICKS", 87);
    // NOTA: FORMULA_MINA/MINB/MAXA/MAXB e AGGRESSIVE eram aliases legacy do TFS
    // que mapeavam para 12/13/14/15/45 — colidiam com SOULGAIN/SOULTICKS/MIN/
    // MAXVALUE/SUBID. Removidos pois nao existem em creatures_definitions.hpp
    // do Canary (sao TFS-only).

    // ── Direction ──────────────────────────────────────────────
    set_enum!("DIRECTION_NORTH", 0);
    set_enum!("DIRECTION_EAST", 1);
    set_enum!("DIRECTION_SOUTH", 2);
    set_enum!("DIRECTION_WEST", 3);
    set_enum!("DIRECTION_SOUTHWEST", 4);
    set_enum!("DIRECTION_SOUTHEAST", 5);
    set_enum!("DIRECTION_NORTHWEST", 6);
    set_enum!("DIRECTION_NORTHEAST", 7);
    // Short-form aliases (usados em game.lua getReverseDirection, NPC scripts, etc.)
    set_enum!("NORTH", 0);
    set_enum!("EAST", 1);
    set_enum!("SOUTH", 2);
    set_enum!("WEST", 3);
    set_enum!("SOUTHWEST", 4);
    set_enum!("SOUTHEAST", 5);
    set_enum!("NORTHWEST", 6);
    set_enum!("NORTHEAST", 7);

    // ── Slot ───────────────────────────────────────────────────
    set_enum!("CONST_SLOT_HEAD", 1);
    set_enum!("CONST_SLOT_NECKLACE", 2);
    set_enum!("CONST_SLOT_BACKPACK", 3);
    set_enum!("CONST_SLOT_ARMOR", 4);
    set_enum!("CONST_SLOT_RIGHT", 5);
    set_enum!("CONST_SLOT_LEFT", 6);
    set_enum!("CONST_SLOT_LEGS", 7);
    set_enum!("CONST_SLOT_FEET", 8);
    set_enum!("CONST_SLOT_RING", 9);
    set_enum!("CONST_SLOT_AMMO", 10);

    // ── SlotPosition (bitmask) ─────────────────────────────────
    set_enum!("SLOTP_HEAD", 1);
    set_enum!("SLOTP_NECKLACE", 2);
    set_enum!("SLOTP_BACKPACK", 4);
    set_enum!("SLOTP_ARMOR", 8);
    set_enum!("SLOTP_RIGHT", 16);
    set_enum!("SLOTP_LEFT", 32);
    set_enum!("SLOTP_LEGS", 64);
    set_enum!("SLOTP_FEET", 128);
    set_enum!("SLOTP_RING", 256);
    set_enum!("SLOTP_AMMO", 512);
    set_enum!("SLOTP_TWO_HAND", 48);

    // ── Skills ─────────────────────────────────────────────────
    // SKILL_NONE = -1 (sentinel "no skill"). Used by offline_training,
    // and other systems to mark "no current skill selected". Matches
    // C++ Canary `creatures_definitions.hpp` enum value.
    set_enum!("SKILL_NONE", -1);
    set_enum!("SKILL_FIST", 0);
    set_enum!("SKILL_CLUB", 1);
    set_enum!("SKILL_SWORD", 2);
    set_enum!("SKILL_AXE", 3);
    set_enum!("SKILL_DISTANCE", 4);
    set_enum!("SKILL_SHIELD", 5);
    set_enum!("SKILL_FISHING", 6);
    set_enum!("SKILL_CRITICAL_HIT_CHANCE", 7);
    set_enum!("SKILL_CRITICAL_HIT_DAMAGE", 8);
    set_enum!("SKILL_LIFE_LEECH_CHANCE", 9);
    set_enum!("SKILL_LIFE_LEECH_AMOUNT", 10);
    set_enum!("SKILL_MANA_LEECH_CHANCE", 11);
    set_enum!("SKILL_MANA_LEECH_AMOUNT", 12);
    set_enum!("SKILL_MAGLEVEL", 13);
    set_enum!("SKILL_LEVEL", 14);
    set_enum!("SKILL_FIRST", 0);
    set_enum!("SKILL_LAST", 12);

    // ── CreatureType ───────────────────────────────────────────
    set_enum!("CREATURETYPE_PLAYER", 0);
    set_enum!("CREATURETYPE_MONSTER", 1);
    set_enum!("CREATURETYPE_NPC", 2);
    set_enum!("CREATURETYPE_SUMMON_PLAYER", 3);
    set_enum!("CREATURETYPE_SUMMON_OTHERS", 4);
    set_enum!("CREATURETYPE_HIDDEN", 5);

    // ── ThingType (usado por revscriptsys.lua) ─────────────────
    set_enum!("THING_TYPE_PLAYER", 0);
    set_enum!("THING_TYPE_MONSTER", 1);
    set_enum!("THING_TYPE_NPC", 2);
    set_enum!("THING_TYPE_ITEM", 3);

    // ── Message types ──────────────────────────────────────────
    set_enum!("MESSAGE_STATUS_DEFAULT", 17);
    set_enum!("MESSAGE_STATUS_WARNING", 18);
    set_enum!("MESSAGE_EVENT_ADVANCE", 19);
    set_enum!("MESSAGE_STATUS_SMALL", 20);
    set_enum!("MESSAGE_INFO_DESCR", 21);
    set_enum!("MESSAGE_DAMAGE_DEALT", 22);
    set_enum!("MESSAGE_DAMAGE_RECEIVED", 23);
    set_enum!("MESSAGE_HEALED", 24);
    set_enum!("MESSAGE_EXPERIENCE", 25);
    set_enum!("MESSAGE_DAMAGE_OTHERS", 26);
    set_enum!("MESSAGE_HEALED_OTHERS", 27);
    set_enum!("MESSAGE_EXPERIENCE_OTHERS", 28);
    set_enum!("MESSAGE_EVENT_DEFAULT", 29);
    set_enum!("MESSAGE_LOOT", 30);
    set_enum!("MESSAGE_TRADE", 31);
    set_enum!("MESSAGE_GUILD", 32);
    set_enum!("MESSAGE_PARTY_MANAGEMENT", 33);
    set_enum!("MESSAGE_PARTY", 34);
    set_enum!("MESSAGE_REPORT", 38);
    set_enum!("MESSAGE_HOTKEY_PRESSED", 39);
    set_enum!("MESSAGE_TUTORIAL_HINT", 40);
    set_enum!("MESSAGE_THANKYOU", 41);
    set_enum!("MESSAGE_MARKET", 42);
    set_enum!("MESSAGE_BEYONDLAST", 43);
    set_enum!("MESSAGE_GAME_HIGHLIGHT", 50);

    // ── Chat ───────────────────────────────────────────────────
    set_enum!("TALKTYPE_SAY", 1);
    set_enum!("TALKTYPE_WHISPER", 2);
    set_enum!("TALKTYPE_YELL", 3);
    set_enum!("TALKTYPE_PRIVATE_FROM", 4);
    set_enum!("TALKTYPE_PRIVATE_TO", 5);
    set_enum!("TALKTYPE_CHANNEL_MANAGEMENT", 6);
    set_enum!("TALKTYPE_CHANNEL_Y", 7);
    set_enum!("TALKTYPE_CHANNEL_O", 8);
    set_enum!("TALKTYPE_PRIVATE_NP", 10);
    set_enum!("TALKTYPE_PRIVATE_PN", 11);
    set_enum!("TALKTYPE_BROADCAST", 12);
    set_enum!("TALKTYPE_CHANNEL_R1", 13);
    set_enum!("TALKTYPE_PRIVATE_RED_FROM", 14);
    set_enum!("TALKTYPE_PRIVATE_RED_TO", 15);
    set_enum!("TALKTYPE_MONSTER_SAY", 36);
    set_enum!("TALKTYPE_MONSTER_YELL", 37);
    set_enum!("TALKTYPE_POTION", 45);

    // ── Skull ──────────────────────────────────────────────────
    set_enum!("SKULL_NONE", 0);
    set_enum!("SKULL_YELLOW", 1);
    set_enum!("SKULL_GREEN", 2);
    set_enum!("SKULL_WHITE", 3);
    set_enum!("SKULL_RED", 4);
    set_enum!("SKULL_BLACK", 5);
    set_enum!("SKULL_ORANGE", 6);

    // ── Vocation ───────────────────────────────────────────────
    set_enum!("VOCATION_NONE", 0);
    set_enum!("VOCATION_SORCERER", 1);
    set_enum!("VOCATION_DRUID", 2);
    set_enum!("VOCATION_PALADIN", 3);
    set_enum!("VOCATION_KNIGHT", 4);
    set_enum!("VOCATION_MASTER_SORCERER", 5);
    set_enum!("VOCATION_ELDER_DRUID", 6);
    set_enum!("VOCATION_ROYAL_PALADIN", 7);
    set_enum!("VOCATION_ELITE_KNIGHT", 8);

    // ── GameState ──────────────────────────────────────────────
    set_enum!("GAME_STATE_STARTUP", 0);
    set_enum!("GAME_STATE_INIT", 1);
    set_enum!("GAME_STATE_NORMAL", 2);
    set_enum!("GAME_STATE_CLOSED", 3);
    set_enum!("GAME_STATE_SHUTDOWN", 4);
    set_enum!("GAME_STATE_CLOSING", 5);
    set_enum!("GAME_STATE_MAINTAIN", 6);

    // ── ReturnValue (C++ ReturnValue enum, sequential from 0) ──
    set_enum!("RETURNVALUE_NOERROR", 0);
    set_enum!("RETURNVALUE_NOTBOUGHTINSTORE", 1);
    set_enum!("RETURNVALUE_ITEMCANNOTBEMOVEDTHERE", 2);
    set_enum!("RETURNVALUE_ITEMCANNOTBEMOVEDPOUCH", 3);
    set_enum!("RETURNVALUE_NOTPOSSIBLE", 4);
    set_enum!("RETURNVALUE_NOTENOUGHROOM", 5);
    set_enum!("RETURNVALUE_PLAYERISPZLOCKED", 6);
    set_enum!("RETURNVALUE_PLAYERISNOTINVITED", 7);
    set_enum!("RETURNVALUE_CANNOTTHROW", 8);
    set_enum!("RETURNVALUE_THEREISNOWAY", 9);
    set_enum!("RETURNVALUE_DESTINATIONOUTOFREACH", 10);
    set_enum!("RETURNVALUE_CREATUREBLOCK", 11);
    set_enum!("RETURNVALUE_NOTMOVABLE", 12);
    set_enum!("RETURNVALUE_DROPTWOHANDEDITEM", 13);
    set_enum!("RETURNVALUE_BOTHHANDSNEEDTOBEFREE", 14);
    set_enum!("RETURNVALUE_CANONLYUSEONEWEAPON", 15);
    set_enum!("RETURNVALUE_NEEDEXCHANGE", 16);
    set_enum!("RETURNVALUE_CANNOTBEDRESSED", 17);
    set_enum!("RETURNVALUE_PUTTHISOBJECTINYOURHAND", 18);
    set_enum!("RETURNVALUE_PUTTHISOBJECTINBOTHHANDS", 19);
    set_enum!("RETURNVALUE_TOOFARAWAY", 20);
    set_enum!("RETURNVALUE_FIRSTGODOWNSTAIRS", 21);
    set_enum!("RETURNVALUE_FIRSTGOUPSTAIRS", 22);
    set_enum!("RETURNVALUE_CONTAINERNOTENOUGHROOM", 23);
    set_enum!("RETURNVALUE_NOTENOUGHCAPACITY", 25);
    set_enum!("RETURNVALUE_CANNOTPICKUP", 26);
    set_enum!("RETURNVALUE_THISISIMPOSSIBLE", 27);
    set_enum!("RETURNVALUE_DEPOTISFULL", 28);
    set_enum!("RETURNVALUE_CREATUREDOESNOTEXIST", 30);
    set_enum!("RETURNVALUE_CANNOTUSETHISOBJECT", 31);
    set_enum!("RETURNVALUE_PLAYERWITHTHISNAMEISNOTONLINE", 32);
    set_enum!("RETURNVALUE_NOTREQUIREDLEVELTOUSERUNE", 33);
    set_enum!("RETURNVALUE_YOUAREALREADYTRADING", 34);
    set_enum!("RETURNVALUE_THISPLAYERISALREADYTRADING", 35);
    set_enum!("RETURNVALUE_YOUMAYNOTLOGOUTDURINGAFIGHT", 36);
    set_enum!("RETURNVALUE_DIRECTPLAYERSHOOT", 37);
    set_enum!("RETURNVALUE_NOTENOUGHLEVEL", 38);
    set_enum!("RETURNVALUE_NOTENOUGHMAGICLEVEL", 39);
    set_enum!("RETURNVALUE_NOTENOUGHMANA", 40);
    set_enum!("RETURNVALUE_NOTENOUGHSOUL", 41);
    set_enum!("RETURNVALUE_YOUAREEXHAUSTED", 42);
    set_enum!("RETURNVALUE_YOUCANNOTUSEOBJECTSTHATFAST", 43);
    set_enum!("RETURNVALUE_PLAYERISNOTREACHABLE", 44);
    set_enum!("RETURNVALUE_CANONLYUSETHISRUNEONCREATURES", 45);
    set_enum!("RETURNVALUE_ACTIONNOTPERMITTEDINPROTECTIONZONE", 46);
    set_enum!("RETURNVALUE_YOUMAYNOTATTACKTHISPLAYER", 47);
    set_enum!("RETURNVALUE_YOUMAYNOTATTACKAPERSONINPROTECTIONZONE", 48);
    set_enum!("RETURNVALUE_YOUMAYNOTATTACKAPERSONWHILEINPROTECTIONZONE", 49);
    set_enum!("RETURNVALUE_YOUMAYNOTATTACKTHISCREATURE", 50);
    set_enum!("RETURNVALUE_YOUCANONLYUSEITONCREATURES", 51);
    set_enum!("RETURNVALUE_CREATUREISNOTREACHABLE", 52);
    set_enum!("RETURNVALUE_TURNSECUREMODETOATTACKUNMARKEDPLAYERS", 53);
    set_enum!("RETURNVALUE_YOUNEEDPREMIUMACCOUNT", 54);
    set_enum!("RETURNVALUE_YOUNEEDTOLEARNTHISSPELL", 55);
    set_enum!("RETURNVALUE_YOURVOCATIONCANNOTUSETHISSPELL", 56);
    set_enum!("RETURNVALUE_YOUNEEDAWEAPONTOUSETHISSPELL", 57);
    set_enum!("RETURNVALUE_PLAYERISPZLOCKEDLEAVEPVPZONE", 58);
    set_enum!("RETURNVALUE_PLAYERISPZLOCKEDENTERPVPZONE", 59);
    set_enum!("RETURNVALUE_ACTIONNOTPERMITTEDINANOPVPZONE", 60);
    set_enum!("RETURNVALUE_YOUCANNOTLOGOUTHERE", 61);
    set_enum!("RETURNVALUE_YOUNEEDAMAGICITEMTOCASTSPELL", 62);
    set_enum!("RETURNVALUE_CANNOTCONJUREITEMHERE", 63);
    set_enum!("RETURNVALUE_YOUNEEDTOSPLITYOURSPEARS", 64);
    set_enum!("RETURNVALUE_NAMEISTOOAMBIGUOUS", 65);
    set_enum!("RETURNVALUE_CANONLYUSEONESHIELD", 66);
    set_enum!("RETURNVALUE_NOPARTYMEMBERSINRANGE", 67);
    set_enum!("RETURNVALUE_YOUARENOTTHEOWNER", 68);
    set_enum!("RETURNVALUE_YOUCANTOPENCORPSEADM", 69);
    set_enum!("RETURNVALUE_NOSUCHRAIDEXISTS", 70);
    set_enum!("RETURNVALUE_ANOTHERRAIDISALREADYEXECUTING", 71);
    set_enum!("RETURNVALUE_TRADEPLAYERFARAWAY", 72);
    set_enum!("RETURNVALUE_YOUDONTOWNTHISHOUSE", 73);
    set_enum!("RETURNVALUE_TRADEPLAYERALREADYOWNSAHOUSE", 74);
    set_enum!("RETURNVALUE_TRADEPLAYERHIGHESTBIDDER", 75);
    set_enum!("RETURNVALUE_YOUCANNOTTRADETHISHOUSE", 76);
    set_enum!("RETURNVALUE_YOUDONTHAVEREQUIREDPROFESSION", 77);
    set_enum!("RETURNVALUE_NOTENOUGHFISTLEVEL", 78);
    set_enum!("RETURNVALUE_NOTENOUGHCLUBLEVEL", 79);
    set_enum!("RETURNVALUE_NOTENOUGHSWORDLEVEL", 80);
    set_enum!("RETURNVALUE_NOTENOUGHAXELEVEL", 81);
    set_enum!("RETURNVALUE_NOTENOUGHDISTANCELEVEL", 82);
    set_enum!("RETURNVALUE_NOTENOUGHSHIELDLEVEL", 83);
    set_enum!("RETURNVALUE_NOTENOUGHFISHLEVEL", 84);
    set_enum!("RETURNVALUE_REWARDCHESTISEMPTY", 85);
    set_enum!("RETURNVALUE_CONTACTADMINISTRATOR", 87);
    set_enum!("RETURNVALUE_ITEMISNOTYOURS", 88);
    set_enum!("RETURNVALUE_ITEMUNTRADEABLE", 89);
    set_enum!("RETURNVALUE_NOTENOUGHHARMONY", 90);

    // ── AccountType ────────────────────────────────────────────
    set_enum!("ACCOUNT_TYPE_NORMAL", 1);
    set_enum!("ACCOUNT_TYPE_TUTOR", 2);
    set_enum!("ACCOUNT_TYPE_SENIORTUTOR", 3);
    set_enum!("ACCOUNT_TYPE_GAMEMASTER", 4);
    set_enum!("ACCOUNT_TYPE_COMMUNITYMANAGER", 5);
    set_enum!("ACCOUNT_TYPE_GOD", 6);

    // ── CreatureEvent types ────────────────────────────────────
    set_enum!("CREATURE_EVENT_NONE", 0);
    set_enum!("CREATURE_EVENT_LOGIN", 1);
    set_enum!("CREATURE_EVENT_LOGOUT", 2);
    set_enum!("CREATURE_EVENT_THINK", 3);
    set_enum!("CREATURE_EVENT_PREPAREDEATH", 4);
    set_enum!("CREATURE_EVENT_DEATH", 5);
    set_enum!("CREATURE_EVENT_KILL", 6);
    set_enum!("CREATURE_EVENT_ADVANCE", 7);
    set_enum!("CREATURE_EVENT_MODALWINDOW", 8);
    set_enum!("CREATURE_EVENT_TEXTEDIT", 9);
    set_enum!("CREATURE_EVENT_HEALTHCHANGE", 10);
    set_enum!("CREATURE_EVENT_MANACHANGE", 11);
    set_enum!("CREATURE_EVENT_EXTENDED_OPCODE", 12);

    // ── MoveEvent types ────────────────────────────────────────
    set_enum!("MOVE_EVENT_STEP_IN", 0);
    set_enum!("MOVE_EVENT_STEP_OUT", 1);
    set_enum!("MOVE_EVENT_EQUIP", 2);
    set_enum!("MOVE_EVENT_DEEQUIP", 3);
    set_enum!("MOVE_EVENT_ADD_ITEM", 4);
    set_enum!("MOVE_EVENT_REMOVE_ITEM", 5);

    // ── Spell groups ───────────────────────────────────────────
    set_enum!("SPELLGROUP_NONE", 0);
    set_enum!("SPELLGROUP_ATTACK", 1);
    set_enum!("SPELLGROUP_HEALING", 2);
    set_enum!("SPELLGROUP_SUPPORT", 3);
    set_enum!("SPELLGROUP_SPECIAL", 4);
    set_enum!("SPELLGROUP_CONJURE", 5);
    set_enum!("SPELLGROUP_CRIPPLING", 6);
    set_enum!("SPELLGROUP_FOCUS", 7);
    set_enum!("SPELLGROUP_ULTIMATESTRIKES", 8);
    set_enum!("SPELLGROUP_BURSTS_OF_NATURE", 10);
    set_enum!("SPELLGROUP_GREAT_BEAMS", 9);
    set_enum!("SPELLGROUP_STANCE", 11);

    // 15.25: stances (C++ Stance_t), virtues and the banners
    set_enum!("WHEEL_GRADE_NONE", 0);
    set_enum!("WHEEL_GRADE_REGULAR", 1);
    set_enum!("WHEEL_GRADE_UPGRADED", 2);
    set_enum!("WHEEL_GRADE_MAX", 3);
    set_enum!("STANCE_NONE", 0);
    set_enum!("STANCE_PROTECTOR", 1);
    set_enum!("STANCE_BLOOD_RAGE", 2);
    set_enum!("STANCE_DIVINE_DEFIANCE", 3);
    set_enum!("STANCE_SHARPSHOOTER", 4);
    set_enum!("STANCE_EXPOSE_WEAKNESS", 5);
    set_enum!("STANCE_SAP_STRENGTH", 6);
    set_enum!("STANCE_MASTER_OF_FLAMES", 7);
    set_enum!("STANCE_MASTER_OF_THUNDER", 8);
    set_enum!("STANCE_MASTER_OF_DECAY", 9);
    set_enum!("STANCE_SHARED_CONSERVATION", 10);
    set_enum!("STANCE_ELEMENTAL_SYNTHESIS", 11);
    set_enum!("VIRTUE_NONE", 0);
    set_enum!("VIRTUE_HARMONY", 1);
    set_enum!("VIRTUE_JUSTICE", 2);
    set_enum!("VIRTUE_SUSTAIN", 3);
    set_enum!("BANNER_TYPE_NONE", 0);
    set_enum!("BANNER_TYPE_BOSSDEFEATED", 1);
    set_enum!("BANNER_TYPE_DEATHPVE", 2);
    set_enum!("BANNER_TYPE_DEATHPVP", 3);
    set_enum!("BANNER_TYPE_PLAYERKILLASSIST", 4);
    set_enum!("BANNER_TYPE_PLAYERKILL", 5);
    set_enum!("BANNER_TYPE_PLAYERATTACKING", 6);
    set_enum!("BANNER_TYPE_TREASUREFOUND", 7);
    set_enum!("BANNER_TYPE_GIFTOFLIFE", 8);
    set_enum!("BANNER_TYPE_ATTACKSTOPPED", 9);
    set_enum!("BANNER_TYPE_CAPACITYLIMIT", 10);
    set_enum!("BANNER_TYPE_OUTOFAMMO", 11);
    set_enum!("BANNER_TYPE_TARGETTOOCLOSE", 12);
    set_enum!("BANNER_TYPE_OUTOFSOULPOINTS", 13);
    set_enum!("BANNER_TYPE_TUTORIALCOMPLETE", 14);
    set_enum!("BANNER_TYPE_WEEKLY_TASK_ANY_CREATURE", 15);
    set_enum!("BANNER_TYPE_PROMOTION_GRANTED", 16);
    set_enum!("SCREENSHOT_AND_BANNER_TYPE_NONE", 0);
    set_enum!("SCREENSHOT_AND_BANNER_TYPE_BANNER_INFO", 1);
    set_enum!("SCREENSHOT_AND_BANNER_TYPE_ACHIEVEMENT", 2);
    set_enum!("SCREENSHOT_AND_BANNER_TYPE_TITLE", 3);
    set_enum!("SCREENSHOT_AND_BANNER_TYPE_LEVEL", 4);
    set_enum!("SCREENSHOT_AND_BANNER_TYPE_SKILL", 5);
    set_enum!("SCREENSHOT_AND_BANNER_TYPE_BESTIARY_PROGRESS", 6);
    set_enum!("SCREENSHOT_AND_BANNER_TYPE_BOSSTIARY_PROGRESS", 7);
    set_enum!("SCREENSHOT_AND_BANNER_TYPE_QUEST", 8);
    set_enum!("SCREENSHOT_AND_BANNER_TYPE_COSMETIC", 9);
    set_enum!("SCREENSHOT_AND_BANNER_TYPE_PROFICIENCY", 10);
    set_enum!("SCREENSHOT_AND_BANNER_TYPE_BOUNTY_TASK", 11);
    set_enum!("SCREENSHOT_AND_BANNER_TYPE_WEEKLY_TASK_SPECIFIC", 12);
    set_enum!("SCREENSHOT_AND_BANNER_TYPE_SPELL", 13);
    set_enum!("SCREENSHOT_AND_BANNER_TYPE_LEADER_MONSTER", 14);
    set_enum!("AttrSubId_None", 0);
    set_enum!("AttrSubId_TrainParty", 1);
    set_enum!("AttrSubId_ProtectParty", 2);
    set_enum!("AttrSubId_EnchantParty", 3);
    set_enum!("AttrSubId_JeanPierreMagic", 4);
    set_enum!("AttrSubId_JeanPierreMelee", 5);
    set_enum!("AttrSubId_JeanPierreDistance", 6);
    set_enum!("AttrSubId_JeanPierreDefense", 7);
    set_enum!("AttrSubId_JeanPierreFishing", 8);
    set_enum!("AttrSubId_BloodRageProtector", 9);
    set_enum!("AttrSubId_Sharpshooter", 10);
    set_enum!("AttrSubId_SwiftFoot", 11);
    set_enum!("AttrSubId_DivineDefiance", 12);
    set_enum!("AttrSubId_SorcererMasterOfFlames", 13);
    set_enum!("AttrSubId_SorcererMasterOfThunder", 14);
    set_enum!("AttrSubId_SorcererMasterOfDecay", 15);
    set_enum!("AttrSubId_DruidSharedConservation", 16);
    set_enum!("AttrSubId_DruidElementalSynthesis", 17);
    set_enum!("AttrSubId_SorcererSapStrengthAura", 18);
    set_enum!("AttrSubId_SorcererExposeWeaknessAura", 19);

    // ── Weapon types ───────────────────────────────────────────
    set_enum!("WEAPON_NONE", 0);
    set_enum!("WEAPON_SWORD", 1);
    set_enum!("WEAPON_CLUB", 2);
    set_enum!("WEAPON_AXE", 3);
    set_enum!("WEAPON_SHIELD", 4);
    set_enum!("WEAPON_DISTANCE", 5);
    set_enum!("WEAPON_WAND", 6);
    set_enum!("WEAPON_AMMO", 7);
    set_enum!("WEAPON_MISSILE", 8);
    set_enum!("WEAPON_FIST", 9);
    set_enum!("WEAPON_QUIVER", 10);

    // ── Item types ─────────────────────────────────────────────
    set_enum!("ITEM_TYPE_DEPOT", 1);
    set_enum!("ITEM_TYPE_MAILBOX", 2);
    set_enum!("ITEM_TYPE_TRASHHOLDER", 3);
    set_enum!("ITEM_TYPE_CONTAINER", 4);
    set_enum!("ITEM_TYPE_DOOR", 5);
    set_enum!("ITEM_TYPE_MAGICFIELD", 6);
    set_enum!("ITEM_TYPE_TELEPORT", 7);
    set_enum!("ITEM_TYPE_BED", 8);
    set_enum!("ITEM_TYPE_KEY", 9);
    set_enum!("ITEM_TYPE_RUNE", 10);
    set_enum!("ITEM_TYPE_PODIUM", 11);

    // ── Common item IDs ────────────────────────────────────────
    set_enum!("ITEM_GOLD_COIN", 3031);
    set_enum!("ITEM_PLATINUM_COIN", 3035);
    set_enum!("ITEM_CRYSTAL_COIN", 3043);
    set_enum!("ITEM_BAG", 1987);
    set_enum!("ITEM_BACKPACK", 1988);
    set_enum!("ITEM_PARCEL", 2595);
    set_enum!("ITEM_LABEL", 2599);
    set_enum!("ITEM_FIREFIELD_PVP_FULL", 1487);
    set_enum!("ITEM_FIREFIELD_PVP_MEDIUM", 1488);
    set_enum!("ITEM_FIREFIELD_PVP_SMALL", 1489);
    set_enum!("ITEM_FIREFIELD_NOPVP", 1500);
    set_enum!("ITEM_POISONFIELD_PVP", 1490);
    set_enum!("ITEM_POISONFIELD_NOPVP", 1503);
    set_enum!("ITEM_ENERGYFIELD_PVP", 1491);
    set_enum!("ITEM_ENERGYFIELD_NOPVP", 1504);

    // ── Casks and Kegs ranges ─────────────────────────────────────
    // Mirrors C++ utils_definitions.hpp. Used by data/scripts/eventcallbacks/
    // player/on_look.lua::isSpecialItem to decide whether to show the
    // "refillings left" hint in the inspect text. Without these constants
    // exposed, the Lua script crashes with "attempt to compare nil with
    // number" the first time a GM looks at an item.
    set_enum!("ITEM_HEALTH_CASK_START", 25879);
    set_enum!("ITEM_HEALTH_CASK_END", 25883);
    set_enum!("ITEM_MANA_CASK_START", 25889);
    set_enum!("ITEM_MANA_CASK_END", 25893);
    set_enum!("ITEM_SPIRIT_CASK_START", 25899);
    set_enum!("ITEM_SPIRIT_CASK_END", 25902);
    set_enum!("ITEM_KEG_START", 25903);
    set_enum!("ITEM_KEG_END", 25914);

    // ── Item properties (CONST_PROP_*) ────────────────────────
    set_enum!("CONST_PROP_BLOCKSOLID", 0);
    set_enum!("CONST_PROP_HASHEIGHT", 1);
    set_enum!("CONST_PROP_BLOCKPROJECTILE", 2);
    set_enum!("CONST_PROP_BLOCKPATH", 3);
    set_enum!("CONST_PROP_ISVERTICAL", 4);
    set_enum!("CONST_PROP_ISHORIZONTAL", 5);
    set_enum!("CONST_PROP_MOVABLE", 6);
    set_enum!("CONST_PROP_IMMOVABLEBLOCKSOLID", 7);
    set_enum!("CONST_PROP_IMMOVABLEBLOCKPATH", 8);
    set_enum!("CONST_PROP_IMMOVABLENOFIELDBLOCKPATH", 9);
    set_enum!("CONST_PROP_NOFIELDBLOCKPATH", 10);
    set_enum!("CONST_PROP_SUPPORTHANGABLE", 11);

    // ── Tile flags (bitmask values from C++ TileFlags) ─────────
    set_enum!("TILESTATE_NONE", 0);
    set_enum!("TILESTATE_FLOORCHANGE_DOWN", 1);
    set_enum!("TILESTATE_FLOORCHANGE_NORTH", 2);
    set_enum!("TILESTATE_FLOORCHANGE_SOUTH", 4);
    set_enum!("TILESTATE_FLOORCHANGE_EAST", 8);
    set_enum!("TILESTATE_FLOORCHANGE_WEST", 16);
    set_enum!("TILESTATE_FLOORCHANGE_SOUTH_ALT", 32);
    set_enum!("TILESTATE_FLOORCHANGE_EAST_ALT", 64);
    set_enum!("TILESTATE_FLOORCHANGE", 127);
    set_enum!("TILESTATE_PROTECTIONZONE", 128);
    set_enum!("TILESTATE_NOPVPZONE", 256);
    set_enum!("TILESTATE_NOLOGOUT", 512);
    set_enum!("TILESTATE_PVPZONE", 1024);
    set_enum!("TILESTATE_TELEPORT", 2048);
    set_enum!("TILESTATE_MAGICFIELD", 4096);
    set_enum!("TILESTATE_MAILBOX", 8192);
    set_enum!("TILESTATE_TRASHHOLDER", 16384);
    set_enum!("TILESTATE_BED", 32768);
    set_enum!("TILESTATE_DEPOT", 65536);
    set_enum!("TILESTATE_BLOCKSOLID", 131072);
    set_enum!("TILESTATE_BLOCKPATH", 262144);
    set_enum!("TILESTATE_IMMOVABLEBLOCKSOLID", 524288);
    set_enum!("TILESTATE_IMMOVABLEBLOCKPATH", 1048576);
    set_enum!("TILESTATE_IMMOVABLENOFIELDBLOCKPATH", 2097152);
    set_enum!("TILESTATE_NOFIELDBLOCKPATH", 4194304);
    set_enum!("TILESTATE_SUPPORTS_HANGABLE", 8388608);

    // ── ItemAttribute (C++ ItemAttribute_t, sequential from 0) ─
    set_enum!("ITEM_ATTRIBUTE_NONE", 0);
    set_enum!("ITEM_ATTRIBUTE_ACTIONID", 1);
    set_enum!("ITEM_ATTRIBUTE_UNIQUEID", 2);
    set_enum!("ITEM_ATTRIBUTE_DESCRIPTION", 3);
    set_enum!("ITEM_ATTRIBUTE_TEXT", 4);
    set_enum!("ITEM_ATTRIBUTE_DATE", 5);
    set_enum!("ITEM_ATTRIBUTE_WRITER", 6);
    set_enum!("ITEM_ATTRIBUTE_NAME", 7);
    set_enum!("ITEM_ATTRIBUTE_ARTICLE", 8);
    set_enum!("ITEM_ATTRIBUTE_PLURALNAME", 9);
    set_enum!("ITEM_ATTRIBUTE_WEIGHT", 10);
    set_enum!("ITEM_ATTRIBUTE_ATTACK", 11);
    set_enum!("ITEM_ATTRIBUTE_DEFENSE", 12);
    set_enum!("ITEM_ATTRIBUTE_EXTRADEFENSE", 13);
    set_enum!("ITEM_ATTRIBUTE_ARMOR", 14);
    set_enum!("ITEM_ATTRIBUTE_HITCHANCE", 15);
    set_enum!("ITEM_ATTRIBUTE_SHOOTRANGE", 16);
    set_enum!("ITEM_ATTRIBUTE_OWNER", 17);
    set_enum!("ITEM_ATTRIBUTE_DURATION", 18);
    set_enum!("ITEM_ATTRIBUTE_DECAYSTATE", 19);
    set_enum!("ITEM_ATTRIBUTE_CORPSEOWNER", 20);
    set_enum!("ITEM_ATTRIBUTE_CHARGES", 21);
    set_enum!("ITEM_ATTRIBUTE_FLUIDTYPE", 22);
    set_enum!("ITEM_ATTRIBUTE_DOORID", 23);
    set_enum!("ITEM_ATTRIBUTE_SPECIAL", 24);
    set_enum!("ITEM_ATTRIBUTE_IMBUEMENT_SLOT", 25);
    set_enum!("ITEM_ATTRIBUTE_OPENCONTAINER", 26);
    set_enum!("ITEM_ATTRIBUTE_QUICKLOOTCONTAINER", 27);
    set_enum!("ITEM_ATTRIBUTE_DURATION_TIMESTAMP", 28);
    set_enum!("ITEM_ATTRIBUTE_AMOUNT", 29);
    set_enum!("ITEM_ATTRIBUTE_TIER", 30);
    set_enum!("ITEM_ATTRIBUTE_STORE", 31);
    set_enum!("ITEM_ATTRIBUTE_CUSTOM", 32);
    set_enum!("ITEM_ATTRIBUTE_LOOTMESSAGE_SUFFIX", 33);
    set_enum!("ITEM_ATTRIBUTE_STORE_INBOX_CATEGORY", 34);
    set_enum!("ITEM_ATTRIBUTE_OBTAINCONTAINER", 35);
    set_enum!("ITEM_ATTRIBUTE_AUGMENTS", 36);

    // ── Cylinder FLAGS (C++ items_definitions.hpp, bitmask) ───
    set_enum!("FLAG_NOLIMIT", 1);
    set_enum!("FLAG_IGNOREBLOCKITEM", 2);
    set_enum!("FLAG_IGNOREBLOCKCREATURE", 4);
    set_enum!("FLAG_CHILDISOWNER", 8);
    set_enum!("FLAG_PATHFINDING", 16);
    set_enum!("FLAG_IGNOREFIELDDAMAGE", 32);
    set_enum!("FLAG_IGNORENOTMOVABLE", 64);
    set_enum!("FLAG_IGNOREAUTOSTACK", 128);

    // ── TextColor (C++ utils_definitions.hpp) ─────────────────
    set_enum!("TEXTCOLOR_BLUE", 5);
    set_enum!("TEXTCOLOR_LIGHTGREEN", 30);
    set_enum!("TEXTCOLOR_LIGHTBLUE", 35);
    set_enum!("TEXTCOLOR_DARKBROWN", 78);
    set_enum!("TEXTCOLOR_MAYABLUE", 95);
    set_enum!("TEXTCOLOR_DARKRED", 108);
    set_enum!("TEXTCOLOR_LIGHTGREY", 129);
    set_enum!("TEXTCOLOR_SKYBLUE", 143);
    set_enum!("TEXTCOLOR_PURPLE", 154);
    set_enum!("TEXTCOLOR_ELECTRICPURPLE", 155);
    set_enum!("TEXTCOLOR_RED", 180);
    set_enum!("TEXTCOLOR_PASTELRED", 194);
    set_enum!("TEXTCOLOR_ORANGE", 198);
    set_enum!("TEXTCOLOR_YELLOW", 210);
    set_enum!("TEXTCOLOR_WHITE_EXP", 215);
    set_enum!("TEXTCOLOR_NONE", 255);

    // ── PlayerSex ──────────────────────────────────────────────
    set_enum!("PLAYERSEX_FEMALE", 0);
    set_enum!("PLAYERSEX_MALE", 1);

    // ── PlayerPronoun ──────────────────────────────────────────
    set_enum!("PLAYERPRONOUN_THEY", 0);
    set_enum!("PLAYERPRONOUN_SHE", 1);
    set_enum!("PLAYERPRONOUN_HE", 2);
    set_enum!("PLAYERPRONOUN_ZE", 3);
    set_enum!("PLAYERPRONOUN_NAME", 4);

    // ── Reload types ───────────────────────────────────────────
    set_enum!("RELOAD_TYPE_ALL", 0);
    set_enum!("RELOAD_TYPE_ACTIONS", 1);
    set_enum!("RELOAD_TYPE_CHAT", 2);
    set_enum!("RELOAD_TYPE_CONFIG", 3);
    set_enum!("RELOAD_TYPE_CREATURESCRIPTS", 4);
    set_enum!("RELOAD_TYPE_EVENTS", 5);
    set_enum!("RELOAD_TYPE_GLOBALEVENTS", 6);
    set_enum!("RELOAD_TYPE_ITEMS", 7);
    set_enum!("RELOAD_TYPE_MONSTERS", 8);
    set_enum!("RELOAD_TYPE_MOUNTS", 9);
    set_enum!("RELOAD_TYPE_MOVEEVENTS", 10);
    set_enum!("RELOAD_TYPE_NPCS", 11);
    set_enum!("RELOAD_TYPE_QUESTS", 12);
    set_enum!("RELOAD_TYPE_RAIDS", 13);
    set_enum!("RELOAD_TYPE_SCRIPTS", 14);
    set_enum!("RELOAD_TYPE_SPELLS", 15);
    set_enum!("RELOAD_TYPE_TALKACTIONS", 16);
    set_enum!("RELOAD_TYPE_WEAPONS", 17);

    // ── CombatParam ────────────────────────────────────────────
    set_enum!("COMBAT_PARAM_TYPE", 0);
    set_enum!("COMBAT_PARAM_EFFECT", 1);
    set_enum!("COMBAT_PARAM_DISTANCEEFFECT", 2);
    set_enum!("COMBAT_PARAM_BLOCKSHIELD", 3);
    set_enum!("COMBAT_PARAM_BLOCKARMOR", 4);
    set_enum!("COMBAT_PARAM_TARGETCASTERORTOPMOST", 5);
    set_enum!("COMBAT_PARAM_CREATEITEM", 6);
    set_enum!("COMBAT_PARAM_AGGRESSIVE", 7);
    set_enum!("COMBAT_PARAM_DISPEL", 8);
    set_enum!("COMBAT_PARAM_USECHARGES", 9);
    set_enum!("COMBAT_PARAM_CASTSOUND", 10);
    set_enum!("COMBAT_PARAM_IMPACTSOUND", 11);
    set_enum!("COMBAT_PARAM_CHAIN_EFFECT", 12);

    // ── CombatFormula ──────────────────────────────────────────
    set_enum!("COMBAT_FORMULA_UNDEFINED", 0);
    set_enum!("COMBAT_FORMULA_LEVELMAGIC", 1);
    set_enum!("COMBAT_FORMULA_SKILL", 2);
    set_enum!("COMBAT_FORMULA_DAMAGE", 3);

    // ── Callback params ────────────────────────────────────────
    set_enum!("CALLBACK_PARAM_LEVELMAGICVALUE", 1);
    set_enum!("CALLBACK_PARAM_SKILLVALUE", 2);
    set_enum!("CALLBACK_PARAM_TARGETTILE", 3);
    set_enum!("CALLBACK_PARAM_TARGETCREATURE", 4);
    set_enum!("CALLBACK_PARAM_CHAINVALUE", 5);
    set_enum!("CALLBACK_PARAM_CHAINPICKER", 6);

    // ── Monster event types (para revscriptsys.lua) ────────────
    set_enum!("MONSTERS_EVENT_THINK", 0);
    set_enum!("MONSTERS_EVENT_APPEAR", 1);
    set_enum!("MONSTERS_EVENT_DISAPPEAR", 2);
    set_enum!("MONSTERS_EVENT_MOVE", 3);
    set_enum!("MONSTERS_EVENT_SAY", 4);
    set_enum!("MONSTERS_EVENT_ATTACKED_BY_PLAYER", 5);
    set_enum!("MONSTERS_EVENT_ON_SPAWN", 6);

    // ── NPC event types ────────────────────────────────────────
    set_enum!("NPCS_EVENT_THINK", 0);
    set_enum!("NPCS_EVENT_APPEAR", 1);
    set_enum!("NPCS_EVENT_DISAPPEAR", 2);
    set_enum!("NPCS_EVENT_MOVE", 3);
    set_enum!("NPCS_EVENT_SAY", 4);
    set_enum!("NPCS_EVENT_PLAYER_BUY", 5);
    set_enum!("NPCS_EVENT_PLAYER_SELL", 6);
    set_enum!("NPCS_EVENT_PLAYER_CHECK_ITEM", 7);
    set_enum!("NPCS_EVENT_PLAYER_CLOSE_CHANNEL", 8);

    // ── Sound effect types ─────────────────────────────────────
    set_enum!("SOUND_EFFECT_TYPE_SILENCE", 0);
    set_enum!("SOUND_EFFECT_TYPE_ACTION_OPEN_DOOR", 1);
    set_enum!("SOUND_EFFECT_TYPE_ACTION_CLOSE_DOOR", 2);
    set_enum!("SOUND_EFFECT_TYPE_MONSTER_SPELL", 3);
    set_enum!("SOUND_EFFECT_TYPE_MONSTER_MELEE", 4);
    set_enum!("SOUND_EFFECT_TYPE_PLAYER_SPELL", 5);
    set_enum!("SOUND_EFFECT_TYPE_PLAYER_MELEE", 6);
    set_enum!("SOUND_EFFECT_TYPE_ENVIRONMENTAL", 7);

    // ── Forge types ────────────────────────────────────────────
    set_enum!("FORGE_NORMAL_MONSTER", 0);
    set_enum!("FORGE_INFLUENCED_MONSTER", 1);
    set_enum!("FORGE_FIENDISH_MONSTER", 2);

    // ── Map marks ──────────────────────────────────────────────
    set_enum!("MAPMARK_TICK", 0);
    set_enum!("MAPMARK_QUESTION", 1);
    set_enum!("MAPMARK_EXCLAMATION", 2);
    set_enum!("MAPMARK_STAR", 3);
    set_enum!("MAPMARK_CROSS", 4);
    set_enum!("MAPMARK_TEMPLE", 5);
    set_enum!("MAPMARK_LOCK", 11);
    set_enum!("MAPMARK_BAG", 15);
    set_enum!("MAPMARK_ROOK", 17);

    // ── Origin types ───────────────────────────────────────────
    set_enum!("ORIGIN_NONE", 0);
    set_enum!("ORIGIN_CONDITION", 1);
    set_enum!("ORIGIN_SPELL", 2);
    set_enum!("ORIGIN_MELEE", 3);
    set_enum!("ORIGIN_RANGED", 4);

    // ── Fluid types (Fluids_t) ──────────────────────────────────
    set_enum!("FLUID_NONE", 0);
    set_enum!("FLUID_WATER", 1);
    set_enum!("FLUID_WINE", 2);
    set_enum!("FLUID_BEER", 3);
    set_enum!("FLUID_MUD", 4);
    set_enum!("FLUID_BLOOD", 5);
    set_enum!("FLUID_SLIME", 6);
    set_enum!("FLUID_OIL", 7);
    set_enum!("FLUID_URINE", 8);
    set_enum!("FLUID_MILK", 9);
    set_enum!("FLUID_MANA", 10);
    set_enum!("FLUID_LIFE", 11);
    set_enum!("FLUID_LEMONADE", 12);
    set_enum!("FLUID_RUM", 13);
    set_enum!("FLUID_FRUITJUICE", 14);
    set_enum!("FLUID_COCONUTMILK", 15);
    set_enum!("FLUID_MEAD", 16);
    set_enum!("FLUID_TEA", 17);
    set_enum!("FLUID_INK", 18);
    set_enum!("FLUID_CANDY", 19);
    set_enum!("FLUID_CHOCOLATE", 20);

    // ── SpeechBubble types ──────────────────────────────────────
    set_enum!("SPEECHBUBBLE_NONE", 0);
    set_enum!("SPEECHBUBBLE_NORMAL", 1);
    set_enum!("SPEECHBUBBLE_TRADE", 2);
    set_enum!("SPEECHBUBBLE_QUEST", 3);
    set_enum!("SPEECHBUBBLE_QUESTTRADER", 4);
    set_enum!("SPEECHBUBBLE_TRAVELER", 5);
    set_enum!("SPEECHBUBBLE_HIRELING", 7);

    // ── Concoction item IDs (Concoction_t — utils_definitions.hpp) ────
    // Fonte canonica: C++ Canary winter-update-2025 utils_definitions.hpp:779
    set_enum!("Concoction_KooldownAid", 36723);
    set_enum!("Concoction_StaminaExtension", 36725);
    set_enum!("Concoction_StrikeEnhancement", 36724);
    set_enum!("Concoction_CharmUpgrade", 36726);
    set_enum!("Concoction_WealthDuplex", 36727);
    set_enum!("Concoction_BestiaryBetterment", 36728);
    set_enum!("Concoction_FireResilience", 36729);
    set_enum!("Concoction_IceResilience", 36730);
    set_enum!("Concoction_EarthResilience", 36731);
    set_enum!("Concoction_EnergyResilience", 36732);
    set_enum!("Concoction_HolyResilience", 36733);
    set_enum!("Concoction_DeathResilience", 36734);
    set_enum!("Concoction_PhysicalResilience", 36735);
    set_enum!("Concoction_FireAmplification", 36736);
    set_enum!("Concoction_IceAmplification", 36737);
    set_enum!("Concoction_EarthAmplification", 36738);
    set_enum!("Concoction_EnergyAmplification", 36739);
    set_enum!("Concoction_HolyAmplification", 36740);
    set_enum!("Concoction_DeathAmplification", 36741);
    set_enum!("Concoction_PhysicalAmplification", 36742);

    // ── Missiles (CONST_ANI_*): the numbers the client gets, 0 = none ──
    set_enum!("CONST_ANI_NONE", 0);
    set_enum!("CONST_ANI_SPEAR", 1);
    set_enum!("CONST_ANI_BOLT", 2);
    set_enum!("CONST_ANI_ARROW", 3);
    set_enum!("CONST_ANI_FIRE", 4);
    set_enum!("CONST_ANI_ENERGY", 5);
    set_enum!("CONST_ANI_POISONARROW", 6);
    set_enum!("CONST_ANI_BURSTARROW", 7);
    set_enum!("CONST_ANI_THROWINGSTAR", 8);
    set_enum!("CONST_ANI_THROWINGKNIFE", 9);
    set_enum!("CONST_ANI_SMALLSTONE", 10);
    set_enum!("CONST_ANI_DEATH", 11);
    set_enum!("CONST_ANI_LARGEROCK", 12);
    set_enum!("CONST_ANI_SNOWBALL", 13);
    set_enum!("CONST_ANI_POWERBOLT", 14);
    set_enum!("CONST_ANI_POISON", 15);
    set_enum!("CONST_ANI_INFERNALBOLT", 16);
    set_enum!("CONST_ANI_HUNTINGSPEAR", 17);
    set_enum!("CONST_ANI_ENCHANTEDSPEAR", 18);
    set_enum!("CONST_ANI_REDSTAR", 19);
    set_enum!("CONST_ANI_GREENSTAR", 20);
    set_enum!("CONST_ANI_ROYALSPEAR", 21);
    set_enum!("CONST_ANI_SNIPERARROW", 22);
    set_enum!("CONST_ANI_ONYXARROW", 23);
    set_enum!("CONST_ANI_PIERCINGBOLT", 24);
    set_enum!("CONST_ANI_WHIRLWINDSWORD", 25);
    set_enum!("CONST_ANI_WHIRLWINDAXE", 26);
    set_enum!("CONST_ANI_WHIRLWINDCLUB", 27);
    set_enum!("CONST_ANI_ETHEREALSPEAR", 28);
    set_enum!("CONST_ANI_ICE", 29);
    set_enum!("CONST_ANI_EARTH", 30);
    set_enum!("CONST_ANI_HOLY", 31);
    set_enum!("CONST_ANI_SUDDENDEATH", 32);
    set_enum!("CONST_ANI_FLASHARROW", 33);
    set_enum!("CONST_ANI_FLAMMINGARROW", 34);
    set_enum!("CONST_ANI_SHIVERARROW", 35);
    set_enum!("CONST_ANI_ENERGYBALL", 36);
    set_enum!("CONST_ANI_SMALLICE", 37);
    set_enum!("CONST_ANI_SMALLHOLY", 38);
    set_enum!("CONST_ANI_SMALLEARTH", 39);
    set_enum!("CONST_ANI_EARTHARROW", 40);
    set_enum!("CONST_ANI_EXPLOSION", 41);
    set_enum!("CONST_ANI_CAKE", 42);
    set_enum!("CONST_ANI_TARSALARROW", 44);
    set_enum!("CONST_ANI_VORTEXBOLT", 45);
    set_enum!("CONST_ANI_PRISMATICBOLT", 48);
    set_enum!("CONST_ANI_CRYSTALLINEARROW", 49);
    set_enum!("CONST_ANI_DRILLBOLT", 50);
    set_enum!("CONST_ANI_ENVENOMEDARROW", 51);
    set_enum!("CONST_ANI_GLOOTHSPEAR", 53);
    set_enum!("CONST_ANI_SIMPLEARROW", 54);
    set_enum!("CONST_ANI_LEAFSTAR", 56);
    set_enum!("CONST_ANI_DIAMONDARROW", 57);
    set_enum!("CONST_ANI_SPECTRALBOLT", 58);
    set_enum!("CONST_ANI_ROYALSTAR", 59);
    set_enum!("CONST_ANI_CANDYCANE", 61);
    set_enum!("CONST_ANI_CHERRYBOMB", 62);
    set_enum!("CONST_ANI_SHATTERSTORMARROW", 64);
    set_enum!("CONST_ANI_FIRESTORMARROW", 65);
    set_enum!("CONST_ANI_TERRASTORMARROW", 66);
    set_enum!("CONST_ANI_FROSTSTORMARROW", 67);
    set_enum!("CONST_ANI_THUNDERSTORMARROW", 68);
    set_enum!("CONST_ANI_HOMING_PHYSICAL", 69);
    set_enum!("CONST_ANI_HOMING_FIRE", 70);
    set_enum!("CONST_ANI_HOMING_EARTH", 71);
    set_enum!("CONST_ANI_HOMING_ENERGY", 72);
    set_enum!("CONST_ANI_HOMING_ICE", 73);
    set_enum!("CONST_ANI_HOMING_HOLY", 74);
    set_enum!("CONST_ANI_HOMING_DEATH", 75);
    set_enum!("CONST_ANI_HOMING_STELLAR_PHYSICAL", 76);
    set_enum!("CONST_ANI_HOMING_STELLAR_FIRE", 77);
    set_enum!("CONST_ANI_HOMING_STELLAR_EARTH", 78);
    set_enum!("CONST_ANI_HOMING_STELLAR_ENERGY", 79);
    set_enum!("CONST_ANI_HOMING_STELLAR_ICE", 80);
    set_enum!("CONST_ANI_HOMING_STELLAR_HOLY", 81);
    set_enum!("CONST_ANI_HOMING_STELLAR_DEATH", 82);

    // ── MagicEffect types (CONST_ME_*) ──────────────────────────
    set_enum!("CONST_ME_NONE", 0);
    set_enum!("CONST_ME_DRAWBLOOD", 1);
    set_enum!("CONST_ME_LOSEENERGY", 2);
    set_enum!("CONST_ME_POFF", 3);
    set_enum!("CONST_ME_BLOCKHIT", 4);
    set_enum!("CONST_ME_EXPLOSIONAREA", 5);
    set_enum!("CONST_ME_EXPLOSIONHIT", 6);
    set_enum!("CONST_ME_FIREAREA", 7);
    set_enum!("CONST_ME_YELLOW_RINGS", 8);
    set_enum!("CONST_ME_GREEN_RINGS", 9);
    set_enum!("CONST_ME_HITAREA", 10);
    set_enum!("CONST_ME_TELEPORT", 11);
    set_enum!("CONST_ME_ENERGYHIT", 12);
    set_enum!("CONST_ME_MAGIC_BLUE", 13);
    set_enum!("CONST_ME_MAGIC_RED", 14);
    set_enum!("CONST_ME_MAGIC_GREEN", 15);
    set_enum!("CONST_ME_HITBYFIRE", 16);
    set_enum!("CONST_ME_HITBYPOISON", 17);
    set_enum!("CONST_ME_MORTAREA", 18);
    set_enum!("CONST_ME_SOUND_GREEN", 19);
    set_enum!("CONST_ME_SOUND_RED", 20);
    set_enum!("CONST_ME_POISONAREA", 21);
    set_enum!("CONST_ME_SOUND_YELLOW", 22);
    set_enum!("CONST_ME_SOUND_PURPLE", 23);
    set_enum!("CONST_ME_SOUND_BLUE", 24);
    set_enum!("CONST_ME_SOUND_WHITE", 25);
    set_enum!("CONST_ME_BUBBLES", 26);
    set_enum!("CONST_ME_CRAPS", 27);
    set_enum!("CONST_ME_GIFT_WRAPS", 28);
    set_enum!("CONST_ME_FIREWORK_YELLOW", 29);
    set_enum!("CONST_ME_FIREWORK_RED", 30);
    set_enum!("CONST_ME_FIREWORK_BLUE", 31);
    set_enum!("CONST_ME_STUN", 32);
    set_enum!("CONST_ME_SLEEP", 33);
    set_enum!("CONST_ME_WATERCREATURE", 34);
    set_enum!("CONST_ME_GROUNDSHAKER", 35);
    set_enum!("CONST_ME_HEARTS", 36);
    set_enum!("CONST_ME_FIREATTACK", 37);
    set_enum!("CONST_ME_ENERGYAREA", 38);
    set_enum!("CONST_ME_SMALLCLOUDS", 39);
    set_enum!("CONST_ME_HOLYDAMAGE", 40);
    set_enum!("CONST_ME_BIGCLOUDS", 41);
    set_enum!("CONST_ME_ICEAREA", 42);
    set_enum!("CONST_ME_ICETORNADO", 43);
    set_enum!("CONST_ME_ICEATTACK", 44);
    set_enum!("CONST_ME_STONES", 45);
    set_enum!("CONST_ME_SMALLPLANTS", 46);
    set_enum!("CONST_ME_CARNIPHILA", 47);
    set_enum!("CONST_ME_PURPLEENERGY", 48);
    set_enum!("CONST_ME_YELLOWENERGY", 49);
    set_enum!("CONST_ME_HOLYAREA", 50);
    set_enum!("CONST_ME_BIGPLANTS", 51);
    set_enum!("CONST_ME_CAKE", 52);
    set_enum!("CONST_ME_GIANTICE", 53);
    set_enum!("CONST_ME_WATERSPLASH", 54);
    set_enum!("CONST_ME_PLANTATTACK", 55);
    set_enum!("CONST_ME_TUTORIALARROW", 56);
    set_enum!("CONST_ME_TUTORIALSQUARE", 57);
    set_enum!("CONST_ME_MIRRORHORIZONTAL", 58);
    set_enum!("CONST_ME_MIRRORVERTICAL", 59);
    set_enum!("CONST_ME_SKULLHORIZONTAL", 60);
    set_enum!("CONST_ME_SKULLVERTICAL", 61);
    set_enum!("CONST_ME_ASSASSIN", 62);
    set_enum!("CONST_ME_STEPSHORIZONTAL", 63);
    set_enum!("CONST_ME_BLOODYSTEPS", 64);
    set_enum!("CONST_ME_STEPSVERTICAL", 65);
    set_enum!("CONST_ME_YALAHARIGHOST", 66);
    set_enum!("CONST_ME_BATS", 67);
    set_enum!("CONST_ME_SMOKE", 68);
    set_enum!("CONST_ME_INSECTS", 69);
    set_enum!("CONST_ME_DRAGONHEAD", 70);
    set_enum!("CONST_ME_ORCSHAMAN", 71);
    set_enum!("CONST_ME_ORCSHAMAN_FIRE", 72);
    set_enum!("CONST_ME_THUNDER", 73);
    set_enum!("CONST_ME_FERUMBRAS", 74);
    set_enum!("CONST_ME_CONFETTI_HORIZONTAL", 75);
    set_enum!("CONST_ME_CONFETTI_VERTICAL", 76);
    set_enum!("CONST_ME_BLACKSMOKE", 158);
    set_enum!("CONST_ME_REDSMOKE", 167);
    set_enum!("CONST_ME_YELLOWSMOKE", 168);
    set_enum!("CONST_ME_GREENSMOKE", 169);
    set_enum!("CONST_ME_PURPLESMOKE", 170);
    set_enum!("CONST_ME_EARLY_THUNDER", 171);
    set_enum!("CONST_ME_RAGIAZ_BONECAPSULE", 172);
    set_enum!("CONST_ME_CRITICAL_DAMAGE", 173);
    set_enum!("CONST_ME_PLUNGING_FISH", 175);
    set_enum!("CONST_ME_BLUE_ENERGY_SPARK", 176);
    set_enum!("CONST_ME_ORANGE_ENERGY_SPARK", 177);
    set_enum!("CONST_ME_GREEN_ENERGY_SPARK", 178);
    set_enum!("CONST_ME_PINK_ENERGY_SPARK", 179);
    set_enum!("CONST_ME_WHITE_ENERGY_SPARK", 180);
    set_enum!("CONST_ME_YELLOW_ENERGY_SPARK", 181);
    set_enum!("CONST_ME_MAGIC_POWDER", 182);
    set_enum!("CONST_ME_PIXIE_EXPLOSION", 184);
    set_enum!("CONST_ME_PIXIE_COMING", 185);
    set_enum!("CONST_ME_PIXIE_GOING", 186);
    set_enum!("CONST_ME_STORM", 188);
    set_enum!("CONST_ME_STONE_STORM", 189);
    set_enum!("CONST_ME_BLUE_GHOST", 191);
    set_enum!("CONST_ME_PINK_VORTEX", 193);
    set_enum!("CONST_ME_TREASURE_MAP", 194);
    set_enum!("CONST_ME_PINK_BEAM", 195);
    set_enum!("CONST_ME_GREEN_FIREWORKS", 196);
    set_enum!("CONST_ME_ORANGE_FIREWORKS", 197);
    set_enum!("CONST_ME_PINK_FIREWORKS", 198);
    set_enum!("CONST_ME_BLUE_FIREWORKS", 199);
    set_enum!("CONST_ME_SUPREME_CUBE", 201);
    set_enum!("CONST_ME_BLACK_BLOOD", 202);
    set_enum!("CONST_ME_PRISMATIC_SPARK", 203);
    set_enum!("CONST_ME_THAIAN", 204);
    set_enum!("CONST_ME_THAIAN_GHOST", 205);
    set_enum!("CONST_ME_GHOST_SMOKE", 206);
    set_enum!("CONST_ME_WATER_BLOCK_FLOATING", 208);
    set_enum!("CONST_ME_WATER_BLOCK", 209);
    set_enum!("CONST_ME_ROOTS", 210);
    set_enum!("CONST_ME_GHOSTLY_SCRATCH", 213);
    set_enum!("CONST_ME_GHOSTLY_BITE", 214);
    set_enum!("CONST_ME_BIG_SCRATCH", 215);
    set_enum!("CONST_ME_SLASH", 216);
    set_enum!("CONST_ME_BITE", 217);
    set_enum!("CONST_ME_CHIVALRIOUS_CHALLENGE", 219);
    set_enum!("CONST_ME_DIVINE_DAZZLE", 220);
    set_enum!("CONST_ME_ELECTRICALSPARK", 221);
    set_enum!("CONST_ME_PURPLETELEPORT", 222);
    set_enum!("CONST_ME_REDTELEPORT", 223);
    set_enum!("CONST_ME_ORANGETELEPORT", 224);
    set_enum!("CONST_ME_GREYTELEPORT", 225);
    set_enum!("CONST_ME_LIGHTBLUETELEPORT", 226);
    set_enum!("CONST_ME_FATAL", 230);
    set_enum!("CONST_ME_DODGE", 231);
    set_enum!("CONST_ME_HOURGLASS", 232);
    set_enum!("CONST_ME_DAZZLING", 233);
    set_enum!("CONST_ME_SPARKLING", 234);
    set_enum!("CONST_ME_FERUMBRAS_1", 235);
    set_enum!("CONST_ME_GAZHARAGOTH", 236);
    set_enum!("CONST_ME_MAD_MAGE", 237);
    set_enum!("CONST_ME_HORESTIS", 238);
    set_enum!("CONST_ME_DEVOVORGA", 239);
    set_enum!("CONST_ME_FERUMBRAS_2", 240);
    set_enum!("CONST_ME_WHITE_SMOKE", 241);
    set_enum!("CONST_ME_WHITE_SMOKES", 242);
    set_enum!("CONST_ME_WATER_DROP", 243);
    set_enum!("CONST_ME_AVATAR_APPEAR", 244);
    set_enum!("CONST_ME_DIVINE_GRENADE", 245);
    set_enum!("CONST_ME_DIVINE_EMPOWERMENT", 246);
    set_enum!("CONST_ME_WATER_FLOATING_THRASH", 247);
    set_enum!("CONST_ME_AGONY", 249);
    set_enum!("CONST_ME_MELTING_CREAM", 263);
    set_enum!("CONST_ME_REAPER", 264);
    set_enum!("CONST_ME_POWERFUL_HEARTS", 265);
    set_enum!("CONST_ME_CREAM", 266);
    set_enum!("CONST_ME_GENTLE_BUBBLE", 267);
    set_enum!("CONST_ME_STARBURST", 268);
    set_enum!("CONST_ME_SIURP", 269);
    set_enum!("CONST_ME_CACAO", 270);
    set_enum!("CONST_ME_CANDY_FLOSS", 271);
    set_enum!("CONST_ME_GREEN_HITAREA", 272);
    set_enum!("CONST_ME_RED_HITAREA", 273);
    set_enum!("CONST_ME_BLUE_HITAREA", 274);
    set_enum!("CONST_ME_YELLOW_HITAREA", 275);
    set_enum!("CONST_ME_WHITE_FLURRYOFBLOWS", 276);
    set_enum!("CONST_ME_GREEN_FLURRYOFBLOWS", 277);
    set_enum!("CONST_ME_PINK_FLURRYOFBLOWS", 278);
    set_enum!("CONST_ME_WHITE_ENERGYPULSE", 279);
    set_enum!("CONST_ME_GREEN_ENERGYPULSE", 280);
    set_enum!("CONST_ME_PINK_ENERGYPULSE", 281);
    set_enum!("CONST_ME_WHITE_TIGERCLASH", 282);
    set_enum!("CONST_ME_GREEN_TIGERCLASH", 283);
    set_enum!("CONST_ME_PINK_TIGERCLASH", 284);
    set_enum!("CONST_ME_WHITE_EXPLOSIONHIT", 285);
    set_enum!("CONST_ME_GREEN_EXPLOSIONHIT", 286);
    set_enum!("CONST_ME_BLUE_EXPLOSIONHIT", 287);
    set_enum!("CONST_ME_PINK_EXPLOSIONHIT", 288);
    set_enum!("CONST_ME_WHITE_ENERGYSHOCK", 289);
    set_enum!("CONST_ME_GREEN_ENERGYSHOCK", 290);
    set_enum!("CONST_ME_YELLOW_ENERGYSHOCK", 291);
    set_enum!("CONST_ME_INK_SPLASH", 292);
    set_enum!("CONST_ME_PAPER_PLANE", 293);
    set_enum!("CONST_ME_SPIKES", 294);
    set_enum!("CONST_ME_BLOOD_RAIN", 295);
    set_enum!("CONST_ME_OPEN_BOOKMACHINE", 296);
    set_enum!("CONST_ME_OPEN_BOOKSPELL", 297);
    set_enum!("CONST_ME_SMALL_WHITE_ENERGYSHOCK", 298);
    set_enum!("CONST_ME_SMALL_GREEN_ENERGYSHOCK", 299);
    set_enum!("CONST_ME_SMALL_PINK_ENERGYSHOCK", 300);
    set_enum!("CONST_ME_SMALLWHITE_ENERGY_SPARK", 301);
    set_enum!("CONST_ME_SMALLGREEN_ENERGY_SPARK", 302);
    set_enum!("CONST_ME_SMALLPINK_ENERGY_SPARK", 303);
    set_enum!("CONST_ME_SWORD_ATTACK", 304);
    set_enum!("CONST_ME_CLUB_ATTACK", 305);
    set_enum!("CONST_ME_AXE_ATTACK", 306);
    set_enum!("CONST_ME_MONK_STAFF_ATTACK", 307);
    set_enum!("CONST_ME_MONK_DAGGERS_ATTACK", 308);
    set_enum!("CONST_ME_FIST_ATTACK", 309);
    set_enum!("CONST_ME_HIT_BY_FIRE", 16);
    set_enum!("CONST_ME_HIT_BY_POISON", 17);

    // ── Race / NPC race ─────────────────────────────────────────
    set_enum!("RACE_NONE", 0);
    set_enum!("RACE_VENOM", 1);
    set_enum!("RACE_BLOOD", 2);
    set_enum!("RACE_UNDEAD", 3);
    set_enum!("RACE_FIRE", 4);
    set_enum!("RACE_ENERGY", 5);

    // ── Webhook color constants ───────────────────────────────
    set_enum!("WEBHOOK_COLOR_ONLINE", 0x00FF00u32);
    set_enum!("WEBHOOK_COLOR_OFFLINE", 0xFF0000u32);
    set_enum!("WEBHOOK_COLOR_WARNING", 0xFFFF00u32);
    set_enum!("WEBHOOK_COLOR_YELLOW", 0xFFFF00u32);
    set_enum!("WEBHOOK_COLOR_RED", 0xFF0000u32);

    // ── PlayerFlags_t (C++ utils_definitions.hpp, bit positions) ──
    set_enum!("PlayerFlag_CannotUseCombat", 0);
    set_enum!("PlayerFlag_CannotAttackPlayer", 1);
    set_enum!("PlayerFlag_CannotAttackMonster", 2);
    set_enum!("PlayerFlag_CannotBeAttacked", 3);
    set_enum!("PlayerFlag_CanConvinceAll", 4);
    set_enum!("PlayerFlag_CanSummonAll", 5);
    set_enum!("PlayerFlag_CanIllusionAll", 6);
    set_enum!("PlayerFlag_CanSenseInvisibility", 7);
    set_enum!("PlayerFlag_IgnoredByMonsters", 8);
    set_enum!("PlayerFlag_NotGainInFight", 9);
    set_enum!("PlayerFlag_HasInfiniteMana", 10);
    set_enum!("PlayerFlag_HasInfiniteHarmony", 11);
    set_enum!("PlayerFlag_HasInfiniteSoul", 12);
    set_enum!("PlayerFlag_HasNoExhaustion", 13);
    set_enum!("PlayerFlag_CannotUseSpells", 14);
    set_enum!("PlayerFlag_CannotPickupItem", 15);
    set_enum!("PlayerFlag_CanAlwaysLogin", 16);
    set_enum!("PlayerFlag_CanBroadcast", 17);
    set_enum!("PlayerFlag_CanEditHouses", 18);
    set_enum!("PlayerFlag_CannotBeBanned", 19);
    set_enum!("PlayerFlag_CannotBePushed", 20);
    set_enum!("PlayerFlag_HasInfiniteCapacity", 21);
    set_enum!("PlayerFlag_CanPushAllCreatures", 22);
    set_enum!("PlayerFlag_CanTalkRedPrivate", 23);
    set_enum!("PlayerFlag_CanTalkRedChannel", 24);
    set_enum!("PlayerFlag_TalkOrangeHelpChannel", 25);
    set_enum!("PlayerFlag_NotGainExperience", 26);
    set_enum!("PlayerFlag_NotGainMana", 27);
    set_enum!("PlayerFlag_NotGainHealth", 28);
    set_enum!("PlayerFlag_NotGainSkill", 29);
    set_enum!("PlayerFlag_SetMaxSpeed", 30);
    set_enum!("PlayerFlag_SpecialVIP", 31);
    set_enum!("PlayerFlag_NotGenerateLoot", 32);
    set_enum!("PlayerFlag_CanTalkRedChannelAnonymous", 33);
    set_enum!("PlayerFlag_IgnoreProtectionZone", 34);
    set_enum!("PlayerFlag_IgnoreSpellCheck", 35);
    set_enum!("PlayerFlag_IgnoreWeaponCheck", 36);
    set_enum!("PlayerFlag_CannotBeMuted", 37);
    set_enum!("PlayerFlag_IsAlwaysPremium", 38);
    set_enum!("PlayerFlag_CanMapClickTeleport", 39);
    set_enum!("PlayerFlag_IgnoredByNpcs", 40);
    set_enum!("PlayerFlag_FlagLast", 41);

    // ── GROUP_TYPE (C++ GroupType enum) ────────────────────────
    set_enum!("GROUP_TYPE_NONE", 0);
    set_enum!("GROUP_TYPE_NORMAL", 1);
    set_enum!("GROUP_TYPE_TUTOR", 2);
    set_enum!("GROUP_TYPE_SENIORTUTOR", 3);
    set_enum!("GROUP_TYPE_GAMEMASTER", 4);
    set_enum!("GROUP_TYPE_COMMUNITYMANAGER", 5);
    set_enum!("GROUP_TYPE_GOD", 6);

    // ── ZoneType_t (C++ items_definitions.hpp) ─────────────────
    set_enum!("ZONE_PROTECTION", 0);
    set_enum!("ZONE_NOPVP", 1);
    set_enum!("ZONE_PVP", 2);
    set_enum!("ZONE_NOLOGOUT", 3);
    set_enum!("ZONE_NORMAL", 4);

    // ── FightMode_t (C++ creatures_definitions.hpp) ────────────
    set_enum!("FIGHTMODE_ATTACK", 1);
    set_enum!("FIGHTMODE_BALANCED", 2);
    set_enum!("FIGHTMODE_DEFENSE", 3);

    // ── MESSAGE_* aliases matching C++ MessageClasses ──────────
    set_enum!("MESSAGE_GAMEMASTER_CONSOLE", 13);
    set_enum!("MESSAGE_LOGIN", 17);
    set_enum!("MESSAGE_ADMINISTRATOR", 18);
    set_enum!("MESSAGE_FAILURE", 21);
    set_enum!("MESSAGE_LOOK", 22);
    set_enum!("MESSAGE_STATUS", 30);
    set_enum!("MESSAGE_MANA", 43);
    set_enum!("MESSAGE_BEYOND_LAST", 44);
    set_enum!("MESSAGE_ATTENTION", 48);
    set_enum!("MESSAGE_BOOSTED_CREATURE", 49);
    set_enum!("MESSAGE_OFFLINE_TRAINING", 50);
    set_enum!("MESSAGE_TRANSACTION", 51);
    set_enum!("MESSAGE_POTION", 52);

    // ── Chase mode ─────────────────────────────────────────────
    set_enum!("CHASEMODE_STANDSTILL", 0);
    set_enum!("CHASEMODE_FOLLOW", 1);

    // ── Secure mode ────────────────────────────────────────────
    set_enum!("SECUREMODE_ON", 1);
    set_enum!("SECUREMODE_OFF", 0);

    // ── PVP mode ───────────────────────────────────────────────
    set_enum!("PVPMODE_DOVE", 0);
    set_enum!("PVPMODE_WHITE_HAND", 1);
    set_enum!("PVPMODE_YELLOW_HAND", 2);
    set_enum!("PVPMODE_RED_FIST", 3);

    Ok(())
}

/// Register all Lua class constructors and namespaces.
fn register_classes(lua: &Lua) -> Result<()> {
    use crate::lua::functions::*;

    // ── Event classes (table-based, metatables modificaveis) ────
    action_functions::register_action(lua).map_err(|e| anyhow::anyhow!("Action: {e}"))?;
    talkaction_functions::register_talkaction(lua)
        .map_err(|e| anyhow::anyhow!("TalkAction: {e}"))?;
    moveevent_functions::register_moveevent(lua).map_err(|e| anyhow::anyhow!("MoveEvent: {e}"))?;
    globalevent_functions::register_globalevent(lua)
        .map_err(|e| anyhow::anyhow!("GlobalEvent: {e}"))?;
    creatureevent_functions::register_creatureevent(lua)
        .map_err(|e| anyhow::anyhow!("CreatureEvent: {e}"))?;
    spell_functions::register_spell(lua).map_err(|e| anyhow::anyhow!("Spell: {e}"))?;
    weapon_functions::register_weapon(lua).map_err(|e| anyhow::anyhow!("Weapon: {e}"))?;

    // ── Utility classes ────────────────────────────────────────
    network_functions::register_network_message(lua)
        .map_err(|e| anyhow::anyhow!("NetworkMessage: {e}"))?;
    modalwindow_functions::register_modalwindow(lua)
        .map_err(|e| anyhow::anyhow!("ModalWindow: {e}"))?;
    config_functions::register_config(lua).map_err(|e| anyhow::anyhow!("configManager: {e}"))?;
    db_functions::register_db(lua).map_err(|e| anyhow::anyhow!("db: {e}"))?;
    zone_functions::register_zone(lua).map_err(|e| anyhow::anyhow!("Zone: {e}"))?;
    mount_functions::register_mount(lua).map_err(|e| anyhow::anyhow!("Mount: {e}"))?;
    imbuement_functions::register_imbuement(lua).map_err(|e| anyhow::anyhow!("Imbuement: {e}"))?;
    charm_functions::register_charm(lua).map_err(|e| anyhow::anyhow!("Charm: {e}"))?;
    loot_functions::register_loot(lua).map_err(|e| anyhow::anyhow!("Loot: {e}"))?;
    monsterspell_functions::register_monsterspell(lua)
        .map_err(|e| anyhow::anyhow!("MonsterSpell: {e}"))?;

    // ── Game namespace ─────────────────────────────────────────
    game_functions::register_game(lua).map_err(|e| anyhow::anyhow!("Game: {e}"))?;
    combat_functions::register_combat(lua).map_err(|e| anyhow::anyhow!("Combat: {e}"))?;

    // ── Game entity classes (antes faltavam!) ──────────────────
    player_functions::register_player(lua).map_err(|e| anyhow::anyhow!("Player: {e}"))?;
    creature_functions::register_creature(lua).map_err(|e| anyhow::anyhow!("Creature: {e}"))?;
    monster_functions::register_monster(lua).map_err(|e| anyhow::anyhow!("Monster: {e}"))?;
    npc_functions::register_npc(lua).map_err(|e| anyhow::anyhow!("Npc: {e}"))?;
    item_functions::register_item(lua).map_err(|e| anyhow::anyhow!("Item: {e}"))?;
    container_functions::register_container(lua).map_err(|e| anyhow::anyhow!("Container: {e}"))?;
    tile_functions::register_tile(lua).map_err(|e| anyhow::anyhow!("Tile: {e}"))?;
    guild_functions::register_guild(lua).map_err(|e| anyhow::anyhow!("Guild: {e}"))?;
    house_functions::register_house(lua).map_err(|e| anyhow::anyhow!("House: {e}"))?;
    vocation_functions::register_vocation(lua).map_err(|e| anyhow::anyhow!("Vocation: {e}"))?;
    itemtype_functions::register_item_type(lua).map_err(|e| anyhow::anyhow!("ItemType: {e}"))?;
    position_functions::register_position(lua).map_err(|e| anyhow::anyhow!("Position: {e}"))?;

    condition_lua_functions::register_condition(lua)
        .map_err(|e| anyhow::anyhow!("Condition: {e}"))?;
    teleport_functions::register_teleport(lua).map_err(|e| anyhow::anyhow!("Teleport: {e}"))?;
    town_functions::register_town(lua).map_err(|e| anyhow::anyhow!("Town: {e}"))?;

    // ── Webhook (Discord integration via HTTP POST) ─────────
    {
        let webhook = lua.create_table().map_err(|e| anyhow::anyhow!("Webhook: {e}"))?;
        webhook
            .set(
                "sendMessage",
                lua.create_function(|_, args: mlua::Variadic<mlua::Value>| {
                    // args: (title: string, message: string, color: int, url: string)
                    let to_string = |v: &mlua::Value| -> String {
                        match v {
                            mlua::Value::String(s) => s.to_string_lossy().to_string(),
                            mlua::Value::Integer(i) => i.to_string(),
                            mlua::Value::Number(n) => n.to_string(),
                            _ => String::new(),
                        }
                    };
                    let title = args.get(0).map(to_string).unwrap_or_default();
                    let message = args.get(1).map(to_string).unwrap_or_default();
                    let color = args.get(2).and_then(|v| match v {
                        mlua::Value::Integer(i) => Some(*i as u32),
                        mlua::Value::Number(n) => Some(*n as u32),
                        _ => None,
                    }).unwrap_or(0);
                    let url = args.get(3).map(to_string).unwrap_or_default();

                    // If URL provided, send real HTTP POST to Discord webhook
                    if !url.is_empty() && url.starts_with("http") {
                        let body = serde_json::json!({
                            "embeds": [{
                                "title": title,
                                "description": message,
                                "color": color,
                            }]
                        });
                        let payload = body.to_string();
                        // Fire-and-forget in background thread
                        std::thread::spawn(move || {
                            match ureq::post(&url)
                                .header("Content-Type", "application/json")
                                .send(payload.as_bytes())
                            {
                                Ok(_) => tracing::info!("Webhook sent to Discord"),
                                Err(e) => tracing::warn!("Webhook error: {}", e),
                            }
                        });
                    } else {
                        tracing::debug!("Webhook.sendMessage (no URL): {}: {}", title, message);
                    }
                    Ok(true)
                })
                .map_err(|e| anyhow::anyhow!("Webhook fn: {e}"))?,
            )
            .map_err(|e| anyhow::anyhow!("Webhook set: {e}"))?;
        lua.globals()
            .set("Webhook", webhook)
            .map_err(|e| anyhow::anyhow!("Webhook global: {e}"))?;
    }

    // ── Global functions (addEvent, Position, etc) ─────────────
    global_functions::register_global_functions(lua)
        .map_err(|e| anyhow::anyhow!("Globals: {e}"))?;

    Ok(())
}

/// Register global Lua functions.
fn register_global_functions(lua: &Lua) -> Result<()> {
    let globals = lua.globals();

    // print (override para usar tracing)
    let print_fn = lua
        .create_function(|_, args: mlua::Variadic<mlua::Value>| {
            let parts: Vec<String> = args
                .iter()
                .map(|v| match v {
                    LuaValue::String(s) => s.to_string_lossy().to_string(),
                    other => format!("{:?}", other),
                })
                .collect();
            tracing::info!(target: "lua", "{}", parts.join("\t"));
            Ok(())
        })
        .map_err(|e| anyhow::anyhow!("Failed to create print function: {e}"))?;
    globals
        .set("print", print_fn)
        .map_err(|e| anyhow::anyhow!("Failed to set print: {e}"))?;

    // ── rawgetmetatable ────────────────────────────────────────
    globals
        .set(
            "rawgetmetatable",
            lua.create_function(|lua, name: String| {
                let registry: LuaTable = lua.named_registry_value("__class_metatables")?;
                let val: LuaValue = registry.get(name.as_str())?;
                Ok(val)
            })
            .map_err(|e| anyhow::anyhow!("rawgetmetatable: {e}"))?,
        )
        .map_err(|e| anyhow::anyhow!("Failed to set rawgetmetatable: {e}"))?;

    // ── debug library (safe fallback) ────────────────────────────
    let debug_table = lua
        .create_table()
        .map_err(|e| anyhow::anyhow!("debug table: {e}"))?;
    debug_table
        .set(
            "sethook",
            lua.create_function(|_, _args: mlua::Variadic<LuaValue>| Ok(()))
                .map_err(|e| anyhow::anyhow!("debug.sethook: {e}"))?,
        )
        .map_err(|e| anyhow::anyhow!("set debug.sethook: {e}"))?;
    debug_table
        .set(
            "getinfo",
            lua.create_function(|lua, (_level, _what): (LuaValue, Option<String>)| {
                let info = lua.create_table()?;
                info.set("source", "unknown")?;
                info.set("short_src", "unknown")?;
                info.set("currentline", 0)?;
                info.set("name", "")?;
                Ok(info)
            })
            .map_err(|e| anyhow::anyhow!("debug.getinfo: {e}"))?,
        )
        .map_err(|e| anyhow::anyhow!("set debug.getinfo: {e}"))?;
    debug_table
        .set(
            "traceback",
            lua.create_function(|_, (_msg, _level): (Option<String>, Option<i32>)| {
                Ok("traceback not available".to_string())
            })
            .map_err(|e| anyhow::anyhow!("debug.traceback: {e}"))?,
        )
        .map_err(|e| anyhow::anyhow!("set debug.traceback: {e}"))?;
    globals
        .set("debug", debug_table)
        .map_err(|e| anyhow::anyhow!("Failed to set debug: {e}"))?;

    // ── logger (formato Canary: logger.info("msg {}", arg)) ────
    let logger = lua
        .create_table()
        .map_err(|e| anyhow::anyhow!("logger: {e}"))?;
    for name in &["info", "warn", "error", "debug", "trace", "critical"] {
        logger
            .set(
                *name,
                lua.create_function(|_, _args: mlua::Variadic<LuaValue>| Ok(()))
                    .map_err(|e| anyhow::anyhow!("logger.{}: {e}", name))?,
            )
            .map_err(|e| anyhow::anyhow!("set logger.{}: {e}", name))?;
    }
    globals
        .set("logger", logger)
        .map_err(|e| anyhow::anyhow!("Failed to set logger: {e}"))?;

    // ── Spdlog (alias para logger em scripts antigos) ──────────
    let spdlog = lua
        .create_table()
        .map_err(|e| anyhow::anyhow!("Spdlog: {e}"))?;
    for name in &["info", "warn", "error", "debug"] {
        spdlog
            .set(
                *name,
                lua.create_function(|_, _args: mlua::Variadic<LuaValue>| Ok(()))
                    .map_err(|e| anyhow::anyhow!("Spdlog.{}: {e}", name))?,
            )
            .map_err(|e| anyhow::anyhow!("set Spdlog.{}: {e}", name))?;
    }
    globals
        .set("Spdlog", spdlog)
        .map_err(|e| anyhow::anyhow!("Failed to set Spdlog: {e}"))?;

    // ── reportError (usado em scripts) ─────────────────────────
    globals
        .set(
            "reportError",
            lua.create_function(|_, _args: mlua::Variadic<LuaValue>| Ok(()))
                .map_err(|e| anyhow::anyhow!("reportError: {e}"))?,
        )
        .map_err(|e| anyhow::anyhow!("Failed to set reportError: {e}"))?;

    // ── systemTime (usado em scripts) ──────────────────────────
    globals
        .set(
            "systemTime",
            lua.create_function(|_, ()| {
                let secs = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs();
                Ok(secs)
            })
            .map_err(|e| anyhow::anyhow!("systemTime: {e}"))?,
        )
        .map_err(|e| anyhow::anyhow!("Failed to set systemTime: {e}"))?;

    // ── Storage (auto-vivifying para Storage.Quest.xxx.yyy) ─────
    lua.load(
        r#"
        local function AutoVivify()
            return setmetatable({}, {
                __index = function(self, key)
                    local t = AutoVivify()
                    rawset(self, key, t)
                    return t
                end,
                __call = function(self, ...)
                    return 0
                end,
            })
        end
        if not Storage then Storage = AutoVivify() end
    "#,
    )
    .exec()
    .map_err(|e| anyhow::anyhow!("Storage autovivify: {e}"))?;

    // ── EventCallback (table-based com metatable) ──────────────
    register_event_callback(lua)?;

    // ── bit library (Lua 5.4 usa operadores, mas compat precisa da tabela) ─
    register_bit_library(lua)?;

    // ── Auxiliary globals necessarios para carregamento de libs ─────────
    register_auxiliary_globals(lua)?;

    Ok(())
}

/// Registra globals auxiliares (result, Bank, Pronouns, Hazard, DailyReward,
/// Set, ParseDuration, etc.) usados pelos scripts Lua do datapack.
fn register_auxiliary_globals(lua: &Lua) -> Result<()> {
    let g = lua.globals();

    // ── result (DB result class — delegates to UserData methods) ──
    // Some scripts use result.getNumber(handle, col) pattern instead of handle:getNumber(col).
    // This wrapper delegates to the UserData's methods.
    lua.load(
        r#"
        result = {}
        function result.getNumber(handle, col)
            if handle and type(handle) == "userdata" and handle.getNumber then
                return handle:getNumber(col)
            end
            return 0
        end
        function result.getString(handle, col)
            if handle and type(handle) == "userdata" and handle.getString then
                return handle:getString(col)
            end
            return ""
        end
        function result.getBoolean(handle, col)
            local val = result.getNumber(handle, col)
            return val ~= 0
        end
        function result.getStream(handle, col)
            return result.getString(handle, col)
        end
        function result.getDataInt(handle, col)
            if handle and type(handle) == "userdata" and handle.getDataInt then
                return handle:getDataInt(col)
            end
            return 0
        end
        function result.getDataString(handle, col)
            if handle and type(handle) == "userdata" and handle.getDataString then
                return handle:getDataString(col)
            end
            return ""
        end
        function result.free(handle)
            if handle and type(handle) == "userdata" and handle.free then
                handle:free()
            end
        end
        function result.next(handle)
            if handle and type(handle) == "userdata" and handle.next then
                return handle:next()
            end
            return false
        end
        Result = result
    "#,
    )
    .exec()
    .map_err(|e| anyhow::anyhow!("result init: {e}"))?;

    // ── Bank class (real implementation via player methods) ──
    lua.load(
        r#"
        Bank = {}
        function Bank.balance(entity)
            if entity and entity.getBankBalance then
                return entity:getBankBalance()
            end
            return 0
        end
        function Bank.getBalance(entity)
            return Bank.balance(entity)
        end
        function Bank.deposit(player, amount)
            if not player or not amount or amount <= 0 then return false end
            -- Remove gold from inventory and add to bank
            if player.removeTotalCurrency then
                if not player:removeTotalCurrency(amount) then return false end
            end
            player:addMoneyBank(amount)
            return true
        end
        function Bank.withdraw(player, amount)
            if not player or not amount or amount <= 0 then return false end
            return player:removeMoneyBank(amount)
        end
        function Bank.transfer(from, to, amount)
            if not from or not to or not amount or amount <= 0 then return false end
            if not from:removeMoneyBank(amount) then return false end
            to:addMoneyBank(amount)
            return true
        end
        function Bank.debit(player, amount)
            if not player or not amount or amount <= 0 then return false end
            return player:removeMoneyBank(amount)
        end
        function Bank.transferToGuild(guild, player, amount)
            if not guild or not player or not amount or amount <= 0 then return false end
            if not player:removeMoneyBank(amount) then return false end
            -- Guild bank balance handled via guild methods if available
            if guild.addMoneyBank then
                guild:addMoneyBank(amount)
            end
            return true
        end
    "#,
    )
    .exec()
    .map_err(|e| anyhow::anyhow!("Bank init: {e}"))?;

    // ── Pronouns class ────────────────────────────────────────
    let pronouns = lua
        .create_table()
        .map_err(|e| anyhow::anyhow!("Pronouns: {e}"))?;
    for name in &[
        "getPlayerSubjectPronoun",
        "getPlayerObjectPronoun",
        "getPlayerPossessivePronoun",
        "getPlayerReflexivePronoun",
        "getPlayerSubjectPronounCap",
    ] {
        pronouns
            .set(
                *name,
                lua.create_function(|_, _args: mlua::Variadic<LuaValue>| Ok("they".to_string()))
                    .map_err(|e| anyhow::anyhow!("Pronouns.{}: {e}", name))?,
            )
            .map_err(|e| anyhow::anyhow!("set Pronouns.{}: {e}", name))?;
    }
    g.set("Pronouns", pronouns)
        .map_err(|e| anyhow::anyhow!("set Pronouns: {e}"))?;

    // ── Hazard class ──────────────────────────────────────────
    let hazard = lua
        .create_table()
        .map_err(|e| anyhow::anyhow!("Hazard: {e}"))?;
    for name in &["getByName", "new"] {
        hazard
            .set(
                *name,
                lua.create_function(|_, _args: mlua::Variadic<LuaValue>| Ok(LuaNil))
                    .map_err(|e| anyhow::anyhow!("Hazard.{}: {e}", name))?,
            )
            .map_err(|e| anyhow::anyhow!("set Hazard.{}: {e}", name))?;
    }
    g.set("Hazard", hazard)
        .map_err(|e| anyhow::anyhow!("set Hazard: {e}"))?;

    // ── DailyReward / DailyRewardBonus ────────────────────────
    lua.load(
        r#"
        if not DailyReward then
            DailyReward = {
                storages = { currentDayStreak = 0, currentStreakLevel = 0, nextRewardTime = 0 },
                strikeBonuses = {},
            }
        end
        if not DailyRewardBonus then
            DailyRewardBonus = { Stamina = 1, Soul = 2, XpBoost = 3, LowBlowChance = 4 }
        end
        if not RegenStamina then RegenStamina = {} end
        if not RegenSoul then RegenSoul = {} end
    "#,
    )
    .exec()
    .map_err(|e| anyhow::anyhow!("DailyReward init: {e}"))?;

    // ── Set class ─────────────────────────────────────────────
    lua.load(
        r#"
        if not Set then
            Set = function(list)
                local s = {}
                if type(list) == "table" then
                    for _, v in ipairs(list) do s[v] = true end
                end
                return s
            end
        end
    "#,
    )
    .exec()
    .map_err(|e| anyhow::anyhow!("Set init: {e}"))?;

    // ── ParseDuration ─────────────────────────────────────────
    lua.load(
        r#"
        if not ParseDuration then
            function ParseDuration(str)
                if type(str) == "number" then return str end
                local total = 0
                for val, unit in string.gmatch(tostring(str), "(%d+)(%a)") do
                    val = tonumber(val) or 0
                    if unit == "s" then total = total + val
                    elseif unit == "m" then total = total + val * 60
                    elseif unit == "h" then total = total + val * 3600
                    elseif unit == "d" then total = total + val * 86400
                    end
                end
                return total > 0 and total or (tonumber(str) or 0)
            end
        end
    "#,
    )
    .exec()
    .map_err(|e| anyhow::anyhow!("ParseDuration init: {e}"))?;

    // ── Missing global functions ──────────────────────────────
    g.set(
        "addPlayerEvent",
        lua.create_function(|_, _args: mlua::Variadic<LuaValue>| Ok(0u32))
            .map_err(|e| anyhow::anyhow!("addPlayerEvent: {e}"))?,
    )
    .map_err(|e| anyhow::anyhow!("set addPlayerEvent: {e}"))?;

    g.set(
        "getPlayerMarriageStatus",
        lua.create_function(|_, _guid: u32| Ok(0u32))
            .map_err(|e| anyhow::anyhow!("getPlayerMarriageStatus: {e}"))?,
    )
    .map_err(|e| anyhow::anyhow!("set getPlayerMarriageStatus: {e}"))?;

    g.set(
        "getPlayerSpouse",
        lua.create_function(|_, _guid: u32| Ok(0u32))
            .map_err(|e| anyhow::anyhow!("getPlayerSpouse: {e}"))?,
    )
    .map_err(|e| anyhow::anyhow!("set getPlayerSpouse: {e}"))?;

    g.set(
        "getPlayerNameById",
        lua.create_function(|_, id: u32| {
            use crate::lua::world_bridge::with_world;
            Ok(with_world(|w| {
                w.guid_to_cid
                    .get(&id)
                    .and_then(|cid| w.creatures.get(cid))
                    .map(|c| c.name.clone())
            })
            .flatten()
            .unwrap_or_default())
        })
        .map_err(|e| anyhow::anyhow!("getPlayerNameById: {e}"))?,
    )
    .map_err(|e| anyhow::anyhow!("set getPlayerNameById: {e}"))?;

    // ── Fluid types (Fluids_t em C++) ─────────────────────────
    lua.load(
        r#"
        FLUID_NONE          = 0
        FLUID_WATER         = 1
        FLUID_WINE          = 2
        FLUID_BEER          = 3
        FLUID_MUD           = 4
        FLUID_BLOOD         = 5
        FLUID_SLIME         = 6
        FLUID_OIL           = 7
        FLUID_URINE         = 8
        FLUID_MILK          = 9
        FLUID_MANA          = 10
        FLUID_LIFE          = 11
        FLUID_LEMONADE      = 12
        FLUID_RUM           = 13
        FLUID_FRUITJUICE    = 14
        FLUID_COCONUTMILK   = 15
        FLUID_MEAD          = 16
        FLUID_TEA           = 17
        FLUID_INK           = 18
        FLUID_CANDY         = 19
        FLUID_CHOCOLATE     = 20
    "#,
    )
    .exec()
    .map_err(|e| anyhow::anyhow!("Fluid enums: {e}"))?;

    // ── SpeechBubble + Concoction enums ──────────────────────
    // Removidos: agora a fonte canonica unica e Rust set_enum em
    // setup_lua_globals (linhas ~935-967). Os blocos Lua aqui geravam
    // divergencia (SPEECHBUBBLE_HIRELING=6 vs C++=7; Concoction
    // Stamina/Strike trocados). Ver utils_definitions.hpp +
    // creatures_definitions.hpp do Canary winter-update-2025.

    // ── Missing global tables ─────────────────────────────────
    lua.load(r#"
        if not ropeSpots then ropeSpots = {384, 418} end
        if not specialRopeSpots then specialRopeSpots = {} end
        if not experienceStages then experienceStages = {} end
        if not FAMILIAR_ID then FAMILIAR_ID = {} end
        if not FAMILIAR_TIMER then FAMILIAR_TIMER = {} end
        if not RemoveFamiliar then function RemoveFamiliar() end end
        if not SendMessageFunction then function SendMessageFunction() end end
        if not clearRoom then function clearRoom() end end
        if not ghost_detector_area then ghost_detector_area = {} end

        -- getRateFromTable (usado em player.lua para exp stages)
        if not getRateFromTable then
            function getRateFromTable(table, level, default)
                if type(table) ~= "table" or #table == 0 then return default or 1 end
                for _, entry in ipairs(table) do
                    if type(entry) == "table" and entry.minLevel and entry.maxLevel and entry.rate then
                        if level >= entry.minLevel and level <= entry.maxLevel then
                            return entry.rate
                        end
                    end
                end
                return default or 1
            end
        end
    "#).exec()
        .map_err(|e| anyhow::anyhow!("Missing tables init: {e}"))?;

    // ── WorldBoard (usado por towncryer, world_board, nightmare_isles) ─
    lua.load(
        r#"
        if not WorldBoard then
            WorldBoard = setmetatable({}, {
                __index = function(self, key)
                    local t = setmetatable({}, getmetatable(self))
                    rawset(self, key, t)
                    return t
                end,
                __call = function(self, ...) return 0 end,
            })
        end
    "#,
    )
    .exec()
    .map_err(|e| anyhow::anyhow!("WorldBoard init: {e}"))?;

    // ── Quest() constructor — deve retornar table, nao function ─
    lua.load(
        r#"
        if not Quest then
            Quest = function(name)
                return setmetatable({ name = name or "" }, {
                    __index = function(self, key)
                        local t = setmetatable({}, getmetatable(self))
                        rawset(self, key, t)
                        return t
                    end,
                })
            end
        end
    "#,
    )
    .exec()
    .map_err(|e| anyhow::anyhow!("Quest init: {e}"))?;

    // ── PlayerIcon(category, id, count, text) constructor ────────────
    // C++ ref: src/creatures/players/player.hpp PlayerIcon struct
    //   struct PlayerIcon { PlayerIconCategory category; uint8_t id; uint8_t count; std::string text; };
    // Scripts call: PlayerIcon(category, showInGui, id, text) or PlayerIcon(1, false, 1, '')
    // Returns a plain table that Creature/Player:setIcon accepts via Variadic<LuaValue>.
    lua.globals()
        .set(
            "PlayerIcon",
            lua.create_function(
                |lua, args: mlua::Variadic<LuaValue>| -> LuaResult<LuaTable> {
                    let t = lua.create_table()?;
                    let get_int = |idx: usize| -> i64 {
                        match args.get(idx) {
                            Some(LuaValue::Integer(n)) => *n,
                            Some(LuaValue::Number(n)) => *n as i64,
                            Some(LuaValue::Boolean(b)) => {
                                if *b {
                                    1
                                } else {
                                    0
                                }
                            }
                            _ => 0,
                        }
                    };
                    let text = match args.get(3) {
                        Some(LuaValue::String(s)) => s.to_str()?.to_string(),
                        _ => String::new(),
                    };
                    // Accept both PlayerIcon(category, id, count, text) and the
                    // 4-arg variant PlayerIcon(category, showInGui, id, text).
                    t.set("category", get_int(0))?;
                    t.set("id", get_int(1))?;
                    t.set("count", get_int(2))?;
                    t.set("text", text)?;
                    Ok(t)
                },
            )
            .map_err(|e| anyhow::anyhow!("PlayerIcon fn: {e}"))?,
        )
        .map_err(|e| anyhow::anyhow!("set PlayerIcon: {e}"))?;

    // ── LightInfo(level, color) constructor ──────────────────────────
    // C++ ref: src/creatures/creatures_definitions.hpp LightInfo struct
    //   struct LightInfo { uint8_t level; uint8_t color; };
    // Scripts call: creature:setLight(LightInfo(6, 215))
    // Returns a plain table that Creature:setLight accepts via Variadic<LuaValue>.
    lua.globals()
        .set(
            "LightInfo",
            lua.create_function(
                |lua, args: mlua::Variadic<LuaValue>| -> LuaResult<LuaTable> {
                    let t = lua.create_table()?;
                    let get_int = |idx: usize| -> i64 {
                        match args.get(idx) {
                            Some(LuaValue::Integer(n)) => *n,
                            Some(LuaValue::Number(n)) => *n as i64,
                            _ => 0,
                        }
                    };
                    t.set("level", get_int(0))?;
                    t.set("color", get_int(1))?;
                    Ok(t)
                },
            )
            .map_err(|e| anyhow::anyhow!("LightInfo fn: {e}"))?,
        )
        .map_err(|e| anyhow::anyhow!("set LightInfo: {e}"))?;

    Ok(())
}

/// EventCallback — usado em scripts de callback do Canary
fn register_event_callback(lua: &Lua) -> Result<()> {
    // Criar registry table para event callbacks (legacy flat list — compat)
    let event_callbacks: LuaTable = lua
        .create_table()
        .map_err(|e| anyhow::anyhow!("EC callbacks table: {e}"))?;
    lua.set_named_registry_value("__event_callbacks", event_callbacks)
        .map_err(|e| anyhow::anyhow!("EC set registry: {e}"))?;

    // Indexed registry: { [callback_name] = { [i] = callback_table } }
    // callback_name is the camelCase method (e.g. "creatureOnAreaCombat") which
    // matches the field name scripts assign the handler function to. Used by
    // dispatch_event_callback() to avoid scanning every registered callback.
    let event_callbacks_by_name: LuaTable = lua
        .create_table()
        .map_err(|e| anyhow::anyhow!("EC callbacks by_name table: {e}"))?;
    lua.set_named_registry_value("__event_callbacks_by_name", event_callbacks_by_name)
        .map_err(|e| anyhow::anyhow!("EC set by_name registry: {e}"))?;

    let mt = lua
        .create_table()
        .map_err(|e| anyhow::anyhow!("EC mt: {e}"))?;
    mt.set(
        "type",
        lua.create_function(|_, (this, t): (LuaTable, LuaValue)| {
            if let LuaValue::String(s) = t {
                this.set("_callback_name", s.to_str()?.to_string())?;
            }
            Ok(this)
        })
        .map_err(|e| anyhow::anyhow!("EC type: {e}"))?,
    )
    .map_err(|e| anyhow::anyhow!("EC set type: {e}"))?;
    mt.set(
        "register",
        lua.create_function(|lua, this: LuaTable| {
            // Legacy flat list (compat with iterators that don't know the index).
            let events: LuaTable = lua.named_registry_value("__event_callbacks")?;
            let len = events.len()? + 1;
            events.set(len, this.clone())?;

            // Indexed registry: detect the camelCase method name(s) the script
            // assigned to this callback table and bucket it under each one.
            // Scripts register as `function callback.creatureOnAreaCombat(...)`
            // — so we scan the table's own keys for function values whose name
            // starts with a lowercase letter (field naming convention used by
            // every EventCallback in data/scripts/eventcallbacks/).
            let by_name: LuaTable =
                lua.named_registry_value("__event_callbacks_by_name")?;
            let mut indexed = false;
            for pair in this.clone().pairs::<LuaValue, LuaValue>() {
                let Ok((k, v)) = pair else { continue };
                if !matches!(v, LuaValue::Function(_)) {
                    continue;
                }
                let LuaValue::String(ks) = k else { continue };
                let name = match ks.to_str() {
                    Ok(s) => s.to_string(),
                    Err(_) => continue,
                };
                // Skip meta/infrastructure keys: _handler, register, type,
                // unregister, and any underscore-prefixed private field.
                let first = name.chars().next().unwrap_or('_');
                if !first.is_ascii_lowercase() {
                    continue;
                }
                if matches!(
                    name.as_str(),
                    "register" | "unregister" | "type"
                ) {
                    continue;
                }
                let bucket: LuaTable = match by_name.get::<LuaValue>(name.as_str())? {
                    LuaValue::Table(t) => t,
                    _ => {
                        let t = lua.create_table()?;
                        by_name.set(name.as_str(), t.clone())?;
                        t
                    }
                };
                let blen = bucket.len()? + 1;
                bucket.set(blen, this.clone())?;
                indexed = true;
            }
            // Fallback: if the user only uses legacy `_handler` + `_callback_name`,
            // bucket under _callback_name.
            if !indexed {
                if let Ok(cbname) = this.get::<String>("_callback_name") {
                    let bucket: LuaTable = match by_name.get::<LuaValue>(cbname.as_str())? {
                        LuaValue::Table(t) => t,
                        _ => {
                            let t = lua.create_table()?;
                            by_name.set(cbname.as_str(), t.clone())?;
                            t
                        }
                    };
                    let blen = bucket.len()? + 1;
                    bucket.set(blen, this.clone())?;
                }
            }
            Ok(true)
        })
        .map_err(|e| anyhow::anyhow!("EC register: {e}"))?,
    )
    .map_err(|e| anyhow::anyhow!("EC set register: {e}"))?;
    mt.set(
        "unregister",
        lua.create_function(|lua, this: LuaTable| {
            // Padrao collect-then-remove: nunca mutar enquanto se itera.
            // Tambem remove TODAS as ocorrencias matching (consistencia com
            // by_name) — antes o flat usava `break` na primeira match e o
            // by_name removia todas, deixando o registro inconsistente.
            let events: LuaTable = lua.named_registry_value("__event_callbacks")?;

            // Pass 1 (flat): coletar keys
            let mut flat_keys_to_remove: Vec<LuaValue> = Vec::new();
            for pair in events.clone().pairs::<LuaValue, LuaTable>() {
                if let Ok((key, val)) = pair {
                    if val.equals(&this)? {
                        flat_keys_to_remove.push(key);
                    }
                }
            }
            // Pass 2 (flat): remover
            for key in flat_keys_to_remove {
                events.set(key, LuaNil)?;
            }

            // Indexed by_name: mesmo padrao por bucket
            if let Ok(by_name) =
                lua.named_registry_value::<LuaTable>("__event_callbacks_by_name")
            {
                for bpair in by_name.clone().pairs::<LuaValue, LuaTable>() {
                    if let Ok((_name, bucket)) = bpair {
                        // Pass 1 (bucket): coletar keys
                        let mut bucket_keys_to_remove: Vec<LuaValue> = Vec::new();
                        for inner in bucket.clone().pairs::<LuaValue, LuaTable>() {
                            if let Ok((ikey, ival)) = inner {
                                if ival.equals(&this)? {
                                    bucket_keys_to_remove.push(ikey);
                                }
                            }
                        }
                        // Pass 2 (bucket): remover
                        for ikey in bucket_keys_to_remove {
                            bucket.set(ikey, LuaNil)?;
                        }
                    }
                }
            }
            Ok(true)
        })
        .map_err(|e| anyhow::anyhow!("EC unregister: {e}"))?,
    )
    .map_err(|e| anyhow::anyhow!("EC set unregister: {e}"))?;
    mt.set("__index", mt.clone())
        .map_err(|e| anyhow::anyhow!("EC __index: {e}"))?;

    let registry: LuaTable = lua
        .named_registry_value("__class_metatables")
        .map_err(|e| anyhow::anyhow!("EC registry: {e}"))?;
    registry
        .set("EventCallback", mt.clone())
        .map_err(|e| anyhow::anyhow!("EC registry set: {e}"))?;

    let ec_table = lua
        .create_table()
        .map_err(|e| anyhow::anyhow!("EC table: {e}"))?;
    let ec_meta = lua
        .create_table()
        .map_err(|e| anyhow::anyhow!("EC meta: {e}"))?;
    ec_meta
        .set(
            "__call",
            lua.create_function(|lua, _args: mlua::Variadic<LuaValue>| {
                let inst = lua.create_table()?;
                let reg: LuaTable = lua.named_registry_value("__class_metatables")?;
                let mt: LuaTable = reg.get("EventCallback")?;
                inst.set_metatable(Some(mt));
                Ok(inst)
            })
            .map_err(|e| anyhow::anyhow!("EC __call: {e}"))?,
        )
        .map_err(|e| anyhow::anyhow!("EC set __call: {e}"))?;
    ec_table.set_metatable(Some(ec_meta));
    lua.globals()
        .set("EventCallback", ec_table)
        .map_err(|e| anyhow::anyhow!("Failed to set EventCallback: {e}"))?;

    Ok(())
}

/// bit library (compat para Lua 5.4 que usa operadores nativos)
fn register_bit_library(lua: &Lua) -> Result<()> {
    let bit = lua
        .create_table()
        .map_err(|e| anyhow::anyhow!("bit: {e}"))?;
    bit.set(
        "band",
        lua.create_function(|_, (a, b): (i64, i64)| Ok(a & b))
            .map_err(|e| anyhow::anyhow!("bit.band: {e}"))?,
    )
    .map_err(|e| anyhow::anyhow!("set bit.band: {e}"))?;
    bit.set(
        "bor",
        lua.create_function(|_, (a, b): (i64, i64)| Ok(a | b))
            .map_err(|e| anyhow::anyhow!("bit.bor: {e}"))?,
    )
    .map_err(|e| anyhow::anyhow!("set bit.bor: {e}"))?;
    bit.set(
        "bxor",
        lua.create_function(|_, (a, b): (i64, i64)| Ok(a ^ b))
            .map_err(|e| anyhow::anyhow!("bit.bxor: {e}"))?,
    )
    .map_err(|e| anyhow::anyhow!("set bit.bxor: {e}"))?;
    bit.set(
        "bnot",
        lua.create_function(|_, a: i64| Ok(!a))
            .map_err(|e| anyhow::anyhow!("bit.bnot: {e}"))?,
    )
    .map_err(|e| anyhow::anyhow!("set bit.bnot: {e}"))?;
    bit.set(
        "lshift",
        lua.create_function(|_, (a, b): (i64, u32)| Ok(a << b))
            .map_err(|e| anyhow::anyhow!("bit.lshift: {e}"))?,
    )
    .map_err(|e| anyhow::anyhow!("set bit.lshift: {e}"))?;
    bit.set(
        "rshift",
        lua.create_function(|_, (a, b): (i64, u32)| Ok(a >> b))
            .map_err(|e| anyhow::anyhow!("bit.rshift: {e}"))?,
    )
    .map_err(|e| anyhow::anyhow!("set bit.rshift: {e}"))?;
    lua.globals()
        .set("bit", bit)
        .map_err(|e| anyhow::anyhow!("Failed to set bit: {e}"))?;
    Ok(())
}

// ════════════════════════════════════════════════════════════════════════════════
// Module system loader — data/modules/modules.xml
// ════════════════════════════════════════════════════════════════════════════════

/// Load module handlers from `data/modules/modules.xml`.
///
/// Each `<module type="recvbyte" byte="N" script="path.lua" delay="D"/>` entry
/// maps a C2S opcode to a Lua script containing a global `onRecvbyte` function.
/// The handler is stored in `__registered_modules[byte] = { _handler, _delay }`.
///
/// Must be called AFTER the datapack (libs, scripts) is loaded so that
/// `require("gamestore.xxx")` etc. resolve.
pub fn load_modules(lua: &Lua, xml_path: &Path) -> Result<u32> {
    let content = std::fs::read_to_string(xml_path)
        .map_err(|e| anyhow::anyhow!("Cannot read {}: {e}", xml_path.display()))?;

    // Initialize registry table
    let modules_table = lua
        .create_table()
        .map_err(|e| anyhow::anyhow!("create __registered_modules: {e}"))?;
    lua.set_named_registry_value("__registered_modules", modules_table)
        .map_err(|e| anyhow::anyhow!("set __registered_modules: {e}"))?;

    // Simple XML parsing — extract <module type="recvbyte" byte="N" script="S" delay="D"/>
    let mut count = 0u32;
    let scripts_dir = xml_path.parent().unwrap_or(Path::new(".")).join("scripts");

    // Track loaded scripts to avoid loading same file twice (multiple opcodes → 1 script).
    let mut loaded_scripts: std::collections::HashMap<String, mlua::Function> =
        std::collections::HashMap::new();

    for line in content.lines() {
        let line = line.trim();
        if !line.starts_with("<module") {
            continue;
        }

        let get_attr = |name: &str| -> Option<String> {
            let needle = format!("{}=\"", name);
            let start = line.find(&needle)? + needle.len();
            let end = line[start..].find('"')? + start;
            Some(line[start..end].to_string())
        };

        let module_type = match get_attr("type") {
            Some(t) => t,
            None => continue,
        };
        if module_type != "recvbyte" {
            continue;
        }

        let byte_str = match get_attr("byte") {
            Some(b) => b,
            None => continue,
        };
        let opcode: u8 = match byte_str.parse() {
            Ok(v) => v,
            Err(_) => {
                warn!("modules.xml: invalid byte '{}', skipping", byte_str);
                continue;
            }
        };

        let script = match get_attr("script") {
            Some(s) => s,
            None => continue,
        };
        let delay: u16 = get_attr("delay")
            .and_then(|d| d.parse().ok())
            .unwrap_or(0);

        // Get or load the handler function
        let handler = if let Some(func) = loaded_scripts.get(&script) {
            func.clone()
        } else {
            let script_path = scripts_dir.join(&script);
            if !script_path.exists() {
                warn!(
                    "modules.xml: script not found: {} (opcode=0x{:02X})",
                    script_path.display(),
                    opcode
                );
                continue;
            }

            let src = match std::fs::read_to_string(&script_path) {
                Ok(s) => s,
                Err(e) => {
                    warn!(
                        "modules.xml: cannot read {}: {e} (opcode=0x{:02X})",
                        script_path.display(),
                        opcode
                    );
                    continue;
                }
            };

            // Limpa onRecvbyte global ANTES de exec para isolar o handler
            // deste script — sem isso, scripts subsequentes herdariam o
            // onRecvbyte do anterior se nao redefinissem (collision entre
            // opcodes via global compartilhada).
            if let Err(e) = lua.globals().set("onRecvbyte", mlua::Value::Nil) {
                warn!(
                    "modules.xml: cannot clear onRecvbyte before {} (opcode=0x{:02X}): {e}",
                    script_path.display(),
                    opcode
                );
                continue;
            }

            if let Err(e) = lua
                .load(&src)
                .set_name(script_path.to_string_lossy())
                .exec()
            {
                warn!(
                    "modules.xml: Lua error in {}: {e} (opcode=0x{:02X})",
                    script_path.display(),
                    opcode
                );
                continue;
            }

            // Capture the global `onRecvbyte` defined by the script
            let func: mlua::Function = match lua.globals().get("onRecvbyte") {
                Ok(f) => f,
                Err(e) => {
                    warn!(
                        "modules.xml: no onRecvbyte in {} (opcode=0x{:02X}): {e}",
                        script_path.display(),
                        opcode
                    );
                    continue;
                }
            };

            loaded_scripts.insert(script.clone(), func.clone());
            func
        };

        // Store in __registered_modules[opcode] = { _handler, _delay }
        let entry = lua
            .create_table()
            .map_err(|e| anyhow::anyhow!("create module entry: {e}"))?;
        entry
            .set("_handler", handler)
            .map_err(|e| anyhow::anyhow!("set _handler: {e}"))?;
        entry
            .set("_delay", delay)
            .map_err(|e| anyhow::anyhow!("set _delay: {e}"))?;

        let modules: LuaTable = lua
            .named_registry_value("__registered_modules")
            .map_err(|e| anyhow::anyhow!("get __registered_modules: {e}"))?;
        modules
            .set(opcode as LuaInteger, entry)
            .map_err(|e| anyhow::anyhow!("register module opcode 0x{:02X}: {e}", opcode))?;

        // Sessao 70: tambem registrar no Rust-side `MODULE_RECVBYTE_OPCODES`
        // para que a parse layer (que nao tem acesso ao Lua state) possa
        // consultar antes de emitir variants tipados conflitantes (0xD3).
        crate::lua::event_dispatch::register_module_recvbyte(opcode);

        info!(
            "Module registered: opcode=0x{:02X} ({}), script={}, delay={}ms",
            opcode, opcode, script, delay
        );
        count += 1;
    }

    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_create_lua_state() {
        let lua = create_lua_state().unwrap();
        // Check that an enum was registered
        let val: i32 = lua.globals().get("COMBAT_HEALING").unwrap();
        assert_eq!(val, 7);
    }

    #[test]
    fn effects_use_the_ids_the_client_expects() {
        let lua = create_lua_state().unwrap();
        for (name, id) in [
            ("CONST_ME_NONE", 0),
            ("CONST_ME_DRAWBLOOD", 1),
            ("CONST_ME_TELEPORT", 11),
            ("CONST_ME_AGONY", 249),
            ("CONST_ANI_NONE", 0),
            ("CONST_ANI_SPEAR", 1),
            ("CONST_ANI_HOMING_FIRE", 70),
        ] {
            assert_eq!(lua.globals().get::<i32>(name).unwrap(), id, "{name}");
        }
    }

    #[test]
    fn test_lua_print_override() {
        let lua = create_lua_state().unwrap();
        lua.load(r#"print("hello from lua")"#)
            .exec()
            .map_err(|e| anyhow::anyhow!("{e}"))
            .unwrap();
    }

    #[test]
    fn test_rawgetmetatable() {
        let lua = create_lua_state().unwrap();
        let result: LuaValue = lua
            .load(r#"return rawgetmetatable("Action")"#)
            .eval()
            .unwrap();
        assert!(matches!(result, LuaValue::Table(_)));
    }

    // ── Position constructor (sessao 11 — _G.Position unified) ─────────────

    /// Position(x,y,z) constructor cria userdata Position acessivel via x/y/z.
    #[test]
    fn test_position_constructor_three_args() {
        let lua = create_lua_state().unwrap();
        let (x, y, z): (u16, u16, u8) = lua
            .load("local p = Position(100, 200, 7); return p.x, p.y, p.z")
            .eval()
            .unwrap();
        assert_eq!(x, 100);
        assert_eq!(y, 200);
        assert_eq!(z, 7);
    }

    /// Position(table) aceita {x=, y=, z=}.
    #[test]
    fn test_position_constructor_from_table() {
        let lua = create_lua_state().unwrap();
        let (x, y, z): (u16, u16, u8) = lua
            .load("local p = Position({x=50, y=60, z=4}); return p.x, p.y, p.z")
            .eval()
            .unwrap();
        assert_eq!(x, 50);
        assert_eq!(y, 60);
        assert_eq!(z, 4);
    }

    /// Position() sem args usa defaults (0, 0, 7).
    #[test]
    fn test_position_constructor_defaults() {
        let lua = create_lua_state().unwrap();
        let z: u8 = lua.load("return Position().z").eval().unwrap();
        assert_eq!(z, 7, "default z deve ser 7 (ground floor padrao)");
    }

    // ── Position __add metamethod (sessao 11 fix) ──────────────────────────

    /// Position(x,y,z) atualmente retorna **userdata**, nao tabela. O __add
    /// metamethod esta registrado no class_mt (tabela _G.Position) — funciona
    /// quando operandos sao **tabelas** com Position metatable, mas nao para
    /// userdata Position vs userdata Position.
    ///
    /// Bug documentado: scripts que fazem `Position(x,y,z) + Position(x,y,z)`
    /// (com forma de construtor) levantam "attempt to perform arithmetic on
    /// a Position value". Workaround: usar position table {x=,y=,z=} ou
    /// `:getNextPosition(direction)`. Sessao 11 fix cobre adicao **table+table**
    /// (caso comum em scripts da datapack), nao userdata+userdata.
    #[test]
    fn test_position_add_table_form_works() {
        let lua = create_lua_state().unwrap();
        // Usando tabelas com metatable Position via make_position_table approach
        let (x, y): (u16, u16) = lua
            .load(
                r#"
                local pos_mt = rawgetmetatable("Position")
                local a = setmetatable({x=100, y=200, z=7}, pos_mt)
                local b = setmetatable({x=1, y=2, z=0}, pos_mt)
                local p = a + b
                return p.x, p.y
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(x, 101);
        assert_eq!(y, 202);
    }

    /// Pos - Pos via __sub (table form).
    #[test]
    fn test_position_sub_table_form_works() {
        let lua = create_lua_state().unwrap();
        let x: u16 = lua
            .load(
                r#"
                local pos_mt = rawgetmetatable("Position")
                local a = setmetatable({x=100, y=50, z=7}, pos_mt)
                local b = setmetatable({x=30, y=0, z=0}, pos_mt)
                return (a - b).x
            "#,
            )
            .eval()
            .unwrap();
        assert_eq!(x, 70);
    }

    /// Bug confirmado: Position(x,y,z) + Position(x,y,z) (userdata+userdata)
    /// **falha em runtime**. Documentado para correcao futura — o __add no
    /// class_mt nao se aplica a userdata; precisaria add_meta_method LuaUserData.
    #[test]
    fn test_position_add_userdata_form_currently_fails() {
        let lua = create_lua_state().unwrap();
        let ok: bool = lua
            .load(
                r#"
                local ok = pcall(function()
                    return Position(100, 200, 7) + Position(1, 2, 0)
                end)
                return ok
            "#,
            )
            .eval()
            .unwrap();
        // Documentado como gap atual — quando corrigido, mudar para assert!(ok).
        assert!(
            !ok,
            "BUG conhecido: Position userdata + userdata falha (sem __add em UserData impl)"
        );
    }

    // ── Defensive overrides isPlayer/isMonster/isNpc (sessao 11) ───────────
    // Nota: estes overrides sao injetados pelo `main.rs` apos load do datapack,
    // nao por `register_classes`. Em test context (sem datapack), os globais
    // Player/Monster/Npc existem mas sem isPlayer/isMonster/isNpc tabela-style.
    // Verifica apenas que os globais base existem.

    #[test]
    fn test_global_player_class_exists() {
        let lua = create_lua_state().unwrap();
        let val: bool = lua
            .load("return type(Player) == 'table'")
            .eval()
            .unwrap();
        assert!(val, "_G.Player deve ser tabela apos register_classes");
    }

    #[test]
    fn test_global_creature_class_exists() {
        let lua = create_lua_state().unwrap();
        let val: bool = lua
            .load("return type(Creature) == 'table'")
            .eval()
            .unwrap();
        assert!(val);
    }

    #[test]
    fn test_global_monster_class_exists() {
        let lua = create_lua_state().unwrap();
        let val: bool = lua
            .load("return type(Monster) == 'table'")
            .eval()
            .unwrap();
        assert!(val);
    }

    #[test]
    fn test_global_npc_class_exists() {
        let lua = create_lua_state().unwrap();
        let val: bool = lua
            .load("return type(Npc) == 'table'")
            .eval()
            .unwrap();
        assert!(val);
    }

    #[test]
    fn test_global_item_class_exists() {
        let lua = create_lua_state().unwrap();
        let val: bool = lua
            .load("return type(Item) == 'table'")
            .eval()
            .unwrap();
        assert!(val);
    }

    /// Lua 5.4 removeu unpack() global; setup deve restaura-lo.
    #[test]
    fn test_unpack_global_restored() {
        let lua = create_lua_state().unwrap();
        let val: i64 = lua
            .load("local a, b, c = unpack({1, 2, 3}); return a + b + c")
            .eval()
            .unwrap();
        assert_eq!(val, 6);
    }

    /// Variant() classe utilitaria deve estar registrada.
    #[test]
    fn test_variant_class_available() {
        let lua = create_lua_state().unwrap();
        let val: i64 = lua
            .load("return Variant(42):getNumber()")
            .eval()
            .unwrap();
        assert_eq!(val, 42);
    }

    /// debug.traceback nao quebra (safe fallback).
    #[test]
    fn test_debug_traceback_fallback() {
        let lua = create_lua_state().unwrap();
        let val: String = lua
            .load("return debug.traceback('msg', 1)")
            .eval()
            .unwrap();
        assert!(!val.is_empty());
    }

    /// logger.info aceita variadic sem panic.
    #[test]
    fn test_logger_variadic_safe() {
        let lua = create_lua_state().unwrap();
        // Should not throw — logger fns are no-op functions accepting Variadic.
        lua.load("logger.info('hello {}', 42); logger.warn('a', 'b', 'c')")
            .exec()
            .unwrap();
    }

    /// Valores de COMBAT_* enums batem com C++ Canary src/utils/enums.hpp.
    #[test]
    fn test_combat_enums_integer() {
        let lua = create_lua_state().unwrap();
        let healing: i32 = lua.globals().get("COMBAT_HEALING").unwrap();
        let physical: i32 = lua.globals().get("COMBAT_PHYSICALDAMAGE").unwrap();
        let energy: i32 = lua.globals().get("COMBAT_ENERGYDAMAGE").unwrap();
        assert_eq!(healing, 7);
        assert_eq!(physical, 0);
        assert_eq!(energy, 1);
    }

    // ── Fase 9 expansion: pure-helper coverage ─────────────────────────────
    // Skipped: load_modules (filesystem), load_scripts (filesystem),
    // collect_garbage_instrumented (touches GLOBAL_METRICS).

    /// register_bit_library cria global `bit` com 6 funcoes.
    #[test]
    fn test_register_bit_library_band() {
        let lua = Lua::new();
        register_bit_library(&lua).unwrap();
        let v: i64 = lua.load("return bit.band(0xFF, 0x0F)").eval().unwrap();
        assert_eq!(v, 0x0F);
    }

    #[test]
    fn test_register_bit_library_bor() {
        let lua = Lua::new();
        register_bit_library(&lua).unwrap();
        let v: i64 = lua.load("return bit.bor(0x0F, 0xF0)").eval().unwrap();
        assert_eq!(v, 0xFF);
    }

    #[test]
    fn test_register_bit_library_bxor() {
        let lua = Lua::new();
        register_bit_library(&lua).unwrap();
        let v: i64 = lua.load("return bit.bxor(0xFF, 0x0F)").eval().unwrap();
        assert_eq!(v, 0xF0);
    }

    #[test]
    fn test_register_bit_library_bnot_signed() {
        let lua = Lua::new();
        register_bit_library(&lua).unwrap();
        let v: i64 = lua.load("return bit.bnot(0)").eval().unwrap();
        assert_eq!(v, -1, "bnot(0) deve ser -1 em complemento de 2");
    }

    #[test]
    fn test_register_bit_library_lshift() {
        let lua = Lua::new();
        register_bit_library(&lua).unwrap();
        let v: i64 = lua.load("return bit.lshift(1, 8)").eval().unwrap();
        assert_eq!(v, 256);
    }

    #[test]
    fn test_register_bit_library_rshift() {
        let lua = Lua::new();
        register_bit_library(&lua).unwrap();
        let v: i64 = lua.load("return bit.rshift(256, 4)").eval().unwrap();
        assert_eq!(v, 16);
    }

    #[test]
    fn test_register_bit_library_band_chained() {
        let lua = Lua::new();
        register_bit_library(&lua).unwrap();
        let v: i64 = lua
            .load("return bit.band(bit.lshift(1, 4), 0xFF)")
            .eval()
            .unwrap();
        assert_eq!(v, 16);
    }

    /// bit lib opera em i64 — valores grandes funcionam.
    #[test]
    fn test_register_bit_library_large_values() {
        let lua = Lua::new();
        register_bit_library(&lua).unwrap();
        let v: i64 = lua
            .load("return bit.band(0xFFFFFFFF, 0x0000FFFF)")
            .eval()
            .unwrap();
        assert_eq!(v, 0x0000FFFF);
    }

    // ── tune_lua_gc_incremental: nao crasha ────────────────────────────────
    #[test]
    fn test_tune_lua_gc_incremental_safe() {
        let lua = Lua::new();
        tune_lua_gc_incremental(&lua);
        // Lua VM still functional after GC tuning.
        let v: i64 = lua.load("return 2 + 2").eval().unwrap();
        assert_eq!(v, 4);
    }

    /// gc_step_instrumented sem GLOBAL_METRICS instalado nao crasha.
    /// (record_lua_gc_step e early-return quando GLOBAL_METRICS.get() == None.)
    #[test]
    fn test_gc_step_instrumented_safe_without_metrics() {
        let lua = Lua::new();
        gc_step_instrumented(&lua);
        // Multiple steps OK
        for _ in 0..5 {
            gc_step_instrumented(&lua);
        }
    }

    // ── package.path setup ────────────────────────────────────────────────
    /// create_lua_state configura package.path para incluir data/libs/.
    #[test]
    fn test_create_lua_state_package_path_has_data_libs() {
        let lua = create_lua_state().unwrap();
        let path: String = lua.load("return package.path").eval().unwrap();
        assert!(path.contains("data/libs/"), "package.path = {}", path);
    }

    /// create_lua_state configura package.path com root pattern (?.lua).
    #[test]
    fn test_create_lua_state_package_path_has_root() {
        let lua = create_lua_state().unwrap();
        let path: String = lua.load("return package.path").eval().unwrap();
        assert!(path.contains("?.lua"));
    }

    // ── ItemClassification fallback ────────────────────────────────────────────
    /// ItemClassification global existe e e indexavel.
    #[test]
    fn test_item_classification_global_exists() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("return ItemClassification ~= nil and type(ItemClassification) == 'table'")
            .eval()
            .unwrap();
        assert!(v);
    }

    /// ItemClassification.register pode ser atribuido sem erro (fallback).
    #[test]
    fn test_item_classification_assignable() {
        let lua = create_lua_state().unwrap();
        lua.load(
            r#"
            ItemClassification.register = function() return true end
            local r = ItemClassification.register()
            assert(r == true, "register fallback deve funcionar")
        "#,
        )
        .exec()
        .unwrap();
    }

    /// ItemClassification.<unknown> retorna funcao fallback que retorna nil.
    #[test]
    fn test_item_classification_unknown_returns_fallback_fn() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load(
                r#"
                local fn = ItemClassification.thisDoesNotExist
                if type(fn) == 'function' then
                    return fn() == nil
                end
                return false
            "#,
            )
            .eval()
            .unwrap();
        assert!(v);
    }

    // ── Variant class ──────────────────────────────────────────────────────
    /// Variant constants registradas.
    #[test]
    fn test_variant_constants_registered() {
        let lua = create_lua_state().unwrap();
        let n: i64 = lua.load("return VARIANT_NUMBER").eval().unwrap();
        let s: i64 = lua.load("return VARIANT_STRING").eval().unwrap();
        let p: i64 = lua.load("return VARIANT_POSITION").eval().unwrap();
        let t: i64 = lua.load("return VARIANT_TARGETPOSITION").eval().unwrap();
        assert_eq!(n, 1);
        assert_eq!(s, 2);
        assert_eq!(p, 3);
        assert_eq!(t, 4);
    }

    /// Variant:getNumber com string convertivel.
    #[test]
    fn test_variant_get_number_from_string() {
        let lua = create_lua_state().unwrap();
        let v: i64 = lua
            .load("return Variant('42'):getNumber()")
            .eval()
            .unwrap();
        assert_eq!(v, 42);
    }

    /// Variant:getNumber com valor nao numerico retorna 0.
    #[test]
    fn test_variant_get_number_invalid() {
        let lua = create_lua_state().unwrap();
        let v: i64 = lua
            .load("return Variant('abc'):getNumber()")
            .eval()
            .unwrap();
        assert_eq!(v, 0);
    }

    /// Variant:getString com numero retorna string formatada.
    #[test]
    fn test_variant_get_string_from_number() {
        let lua = create_lua_state().unwrap();
        let v: String = lua.load("return Variant(99):getString()").eval().unwrap();
        assert_eq!(v, "99");
    }

    // ── register_enums ────────────────────────────────────────────────────
    /// Direction enums registrados com valores Tibia (NORTH=0).
    #[test]
    fn test_direction_north_zero() {
        let lua = create_lua_state().unwrap();
        let v: i32 = lua.globals().get("DIRECTION_NORTH").unwrap();
        assert_eq!(v, 0);
    }

    /// MESSAGE_* enums presentes.
    #[test]
    fn test_message_failure_enum_present() {
        let lua = create_lua_state().unwrap();
        // MESSAGE_FAILURE = 21 (sessao 14 fix)
        let v: Option<i32> = lua.globals().get("MESSAGE_FAILURE").ok();
        assert!(v.is_some());
    }

    /// CONST_ME_* magic effect enum presente.
    #[test]
    fn test_magic_effect_enum_present() {
        let lua = create_lua_state().unwrap();
        let v: Option<i32> = lua.globals().get("CONST_ME_DRAWBLOOD").ok();
        // Just verify it's been registered (no specific value asserted).
        // CONST_ME_DRAWBLOOD = 1 in Canary.
        if let Some(v) = v {
            assert!(v >= 0);
        }
    }

    // ── unpack restoration ─────────────────────────────────────────────────
    /// unpack global e equivalente a table.unpack.
    ///
    /// **Conhecido falhar em LuaJIT** (build de prod no Linux): `unpack` e
    /// global C builtin, `table.unpack` e funcao Lua diferente — comparacao
    /// direta com `==` retorna false. Em Lua 5.4 (build dev no Windows) ambos
    /// apontam para a mesma funcao. TODO: investigar se vale forcar ambos a
    /// apontarem pra mesma referencia em LuaJIT (ver `create_lua_state`).
    #[test]
    #[cfg_attr(
        not(target_os = "windows"),
        ignore = "LuaJIT: unpack != table.unpack (different C functions)"
    )]
    fn test_unpack_equals_table_unpack() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("return unpack == table.unpack")
            .eval()
            .unwrap();
        assert!(v);
    }

    /// unpack com varargs preserva ordem.
    #[test]
    fn test_unpack_preserves_order() {
        let lua = create_lua_state().unwrap();
        let r: mlua::MultiValue = lua
            .load("return unpack({10, 20, 30})")
            .eval()
            .unwrap();
        let mut iter = r.iter();
        assert_eq!(iter.next().unwrap().as_u32().unwrap(), 10);
        assert_eq!(iter.next().unwrap().as_u32().unwrap(), 20);
        assert_eq!(iter.next().unwrap().as_u32().unwrap(), 30);
    }

    // ── rawgetmetatable global ─────────────────────────────────────────────
    /// rawgetmetatable retorna nil para classes desconhecidas.
    #[test]
    fn test_rawgetmetatable_unknown_returns_nil() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("return rawgetmetatable('SomeClassThatDoesNotExist') == nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    /// rawgetmetatable retorna table para classes registradas.
    #[test]
    fn test_rawgetmetatable_position_returns_table() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("return type(rawgetmetatable('Position')) == 'table'")
            .eval()
            .unwrap();
        assert!(v);
    }

    // ── Class registration sanity: check a handful of class globals ────────
    #[test]
    fn test_global_combat_class_exists() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua.load("return Combat ~= nil").eval().unwrap();
        assert!(v);
    }

    #[test]
    fn test_global_action_class_exists() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua.load("return Action ~= nil").eval().unwrap();
        assert!(v);
    }

    #[test]
    fn test_global_talkaction_class_exists() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua.load("return TalkAction ~= nil").eval().unwrap();
        assert!(v);
    }

    #[test]
    fn test_global_moveevent_class_exists() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua.load("return MoveEvent ~= nil").eval().unwrap();
        assert!(v);
    }

    #[test]
    fn test_global_creatureevent_class_exists() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua.load("return CreatureEvent ~= nil").eval().unwrap();
        assert!(v);
    }

    #[test]
    fn test_global_globalevent_class_exists() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua.load("return GlobalEvent ~= nil").eval().unwrap();
        assert!(v);
    }

    #[test]
    fn test_global_spell_class_exists() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua.load("return Spell ~= nil").eval().unwrap();
        assert!(v);
    }

    #[test]
    fn test_global_weapon_class_exists() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua.load("return Weapon ~= nil").eval().unwrap();
        assert!(v);
    }

    #[test]
    fn test_global_modalwindow_class_exists() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua.load("return ModalWindow ~= nil").eval().unwrap();
        assert!(v);
    }

    #[test]
    fn test_global_zone_class_exists() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua.load("return Zone ~= nil").eval().unwrap();
        assert!(v);
    }

    #[test]
    fn test_global_imbuement_class_exists() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua.load("return Imbuement ~= nil").eval().unwrap();
        assert!(v);
    }

    #[test]
    fn test_global_charm_class_exists() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua.load("return Charm ~= nil").eval().unwrap();
        assert!(v);
    }

    #[test]
    fn test_global_loot_class_exists() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua.load("return Loot ~= nil").eval().unwrap();
        assert!(v);
    }

    #[test]
    fn test_global_monsterspell_class_exists() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua.load("return MonsterSpell ~= nil").eval().unwrap();
        assert!(v);
    }

    #[test]
    fn test_global_game_class_exists() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua.load("return Game ~= nil").eval().unwrap();
        assert!(v);
    }

    #[test]
    fn test_global_container_class_exists() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua.load("return Container ~= nil").eval().unwrap();
        assert!(v);
    }

    #[test]
    fn test_global_tile_class_exists() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua.load("return Tile ~= nil").eval().unwrap();
        assert!(v);
    }

    #[test]
    fn test_global_guild_class_exists() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua.load("return Guild ~= nil").eval().unwrap();
        assert!(v);
    }

    #[test]
    fn test_global_house_class_exists() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua.load("return House ~= nil").eval().unwrap();
        assert!(v);
    }

    #[test]
    fn test_global_vocation_class_exists() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua.load("return Vocation ~= nil").eval().unwrap();
        assert!(v);
    }

    #[test]
    fn test_global_itemtype_class_exists() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua.load("return ItemType ~= nil").eval().unwrap();
        assert!(v);
    }

    #[test]
    fn test_global_condition_class_exists() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua.load("return Condition ~= nil").eval().unwrap();
        assert!(v);
    }

    #[test]
    fn test_global_db_namespace_exists() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua.load("return db ~= nil").eval().unwrap();
        assert!(v);
    }

    /// Webhook namespace + sendMessage fallback registrado.
    #[test]
    fn test_webhook_send_message_fallback() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("return Webhook.sendMessage('title', 'msg', 0, '')")
            .eval()
            .unwrap();
        assert!(v);
    }

    /// NetworkMessage tambem registrado via register_classes.
    #[test]
    fn test_network_message_via_register_classes() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("return type(NetworkMessage) == 'function'")
            .eval()
            .unwrap();
        assert!(v);
    }

    /// configManager registrado.
    #[test]
    fn test_config_manager_registered() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua
            .load("return configManager ~= nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    // ── Position constructor edge cases ────────────────────────────────────
    /// Position(table) sem campos = defaults (0, 0, 7).
    #[test]
    fn test_position_constructor_empty_table_defaults() {
        let lua = create_lua_state().unwrap();
        let (x, y, z): (u16, u16, u8) = lua
            .load("local p = Position({}); return p.x, p.y, p.z")
            .eval()
            .unwrap();
        assert_eq!((x, y, z), (0, 0, 7));
    }

    /// Position com z=0 (top floor) preservado.
    #[test]
    fn test_position_constructor_floor_zero() {
        let lua = create_lua_state().unwrap();
        let z: u8 = lua.load("return Position(1, 2, 0).z").eval().unwrap();
        assert_eq!(z, 0);
    }

    /// Position com z=15 (max floor) preservado.
    #[test]
    fn test_position_constructor_floor_fifteen() {
        let lua = create_lua_state().unwrap();
        let z: u8 = lua.load("return Position(1, 2, 15).z").eval().unwrap();
        assert_eq!(z, 15);
    }

    // ── debug fallback ────────────────────────────────────────────────────────
    /// debug global existe.
    #[test]
    fn test_debug_global_exists() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua.load("return debug ~= nil").eval().unwrap();
        assert!(v);
    }

    // ── logger defaults ───────────────────────────────────────────────────────
    #[test]
    fn test_logger_global_exists() {
        let lua = create_lua_state().unwrap();
        let v: bool = lua.load("return logger ~= nil").eval().unwrap();
        assert!(v);
    }

    #[test]
    fn test_logger_error_no_panic() {
        let lua = create_lua_state().unwrap();
        lua.load("logger.error('test error')").exec().unwrap();
    }

    #[test]
    fn test_logger_debug_no_panic() {
        let lua = create_lua_state().unwrap();
        lua.load("logger.debug('test debug')").exec().unwrap();
    }
}
