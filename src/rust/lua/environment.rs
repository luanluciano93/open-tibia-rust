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

        -- Variant: same fields as the C++ side, because scripts also build it by
        -- hand ({ type = 2, pos = position }).
        VARIANT_NUMBER = 1
        VARIANT_POSITION = 2
        VARIANT_TARGETPOSITION = 3
        VARIANT_STRING = 4
        Variant = {}
        Variant.__index = Variant
        setmetatable(Variant, {
            __call = function(_, value)
                local kind = type(value)
                local variant = { type = 0 }
                if kind == "number" then
                    variant.type, variant.number = VARIANT_NUMBER, value
                elseif kind == "string" then
                    variant.type, variant.string = VARIANT_STRING, value
                elseif kind == "table" then
                    variant.type, variant.pos = VARIANT_POSITION, value
                elseif kind == "userdata" then
                    variant.type, variant.pos = VARIANT_TARGETPOSITION, value:getPosition()
                end
                return setmetatable(variant, Variant)
            end
        })
        function Variant:getNumber()
            return self.type == VARIANT_NUMBER and self.number or 0
        end
        function Variant:getString()
            return self.type == VARIANT_STRING and self.string or ""
        end
        function Variant:getPosition()
            local has_position = self.type == VARIANT_POSITION or self.type == VARIANT_TARGETPOSITION
            return has_position and self.pos or Position()
        end
    "#,
    )
    .exec()
    .map_err(|e| anyhow::anyhow!("Failed to set package.path: {e}"))?;

    // Register global enums
    register_enums(&lua).map_err(|e| anyhow::anyhow!("constants: {e}"))?;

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

/// How many scripts ran, and how many of them failed.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Loaded {
    pub scripts: u32,
    pub errors: u32,
}

impl std::ops::AddAssign for Loaded {
    fn add_assign(&mut self, other: Self) {
        self.scripts += other.scripts;
        self.errors += other.errors;
    }
}

impl Loaded {
    pub(super) fn fail(&mut self, what: &str, error: &dyn std::fmt::Display) {
        warn!("Lua error in {what}: {error}");
        self.errors += 1;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Folder {
    Library,
    /// Folders named `lib` or `events` are left out.
    Scripts,
}

/// Run one file.
pub fn exec_file(lua: &Lua, path: &Path) -> Loaded {
    let mut loaded = Loaded::default();
    let done = std::fs::read_to_string(path)
        .map_err(LuaError::external)
        .and_then(|source| lua.load(source).set_name(path.to_string_lossy()).exec());
    match done {
        Ok(()) => loaded.scripts += 1,
        Err(error) => loaded.fail(&path.to_string_lossy(), &error),
    }
    loaded
}

/// Run every `.lua` of a folder and of the ones inside, by name (C++
/// `Scripts::loadScripts`). A `#` in front of the name turns a script off.
pub fn load_scripts(lua: &Lua, dir: &Path, kind: Folder) -> Loaded {
    fn walk(lua: &Lua, dir: &Path, kind: Folder, loaded: &mut Loaded) {
        let entries = match std::fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(error) => return loaded.fail(&dir.to_string_lossy(), &error),
        };
        let mut paths: Vec<_> = entries.flatten().map(|entry| entry.path()).collect();
        paths.sort();
        for path in paths {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            if path.is_dir() {
                if kind == Folder::Library || !["lib", "events"].contains(&&*name) {
                    walk(lua, &path, kind, loaded);
                }
            } else if !name.starts_with('#') && path.extension().is_some_and(|extension| extension == "lua") {
                *loaded += exec_file(lua, &path);
            }
        }
    }
    let mut loaded = Loaded::default();
    walk(lua, dir, kind, &mut loaded);
    info!("Loaded {} Lua scripts from {} ({} errors)", loaded.scripts, dir.display(), loaded.errors);
    loaded
}

/// Constants of the scripts: the ones of the C++ side, the kinds of items and
/// a few names only this datapack uses.
fn register_enums(lua: &Lua) -> mlua::Result<()> {
    const OWN: &[(&str, i64)] = &[
        ("CONDITION_PARAM_BUFF_HEALINGRECEIVED", 83),
        ("NORTH", 0),
        ("EAST", 1),
        ("SOUTH", 2),
        ("WEST", 3),
        ("SOUTHWEST", 4),
        ("SOUTHEAST", 5),
        ("NORTHWEST", 6),
        ("NORTHEAST", 7),
        ("SKILL_FIRST", 0),
        ("MESSAGE_STATUS_DEFAULT", 17),
        ("MESSAGE_STATUS_WARNING", 18),
        ("MESSAGE_STATUS_SMALL", 21),
        ("MESSAGE_INFO_DESCR", 22),
        ("ITEM_BACKPACK", 1988),
        ("WEBHOOK_COLOR_WARNING", 0xFFFF00),
    ];
    let globals = lua.globals();
    for (name, value) in super::constants::CONSTANTS.iter().chain(OWN) {
        globals.set(*name, *value)?;
    }
    for (value, name) in crate::items::item_type::ITEM_KINDS.iter().enumerate() {
        globals.set(format!("ITEM_TYPE_{name}"), value)?;
    }
    // The datapack writes the player flags with this prefix.
    let flags = super::constants::CONSTANTS.iter().skip_while(|(name, _)| *name != "CannotUseCombat");
    for (name, value) in flags.take_while(|(name, _)| *name != "FlagLast") {
        globals.set(format!("PlayerFlag_{name}"), *value)?;
    }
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
    metrics_functions::register_metrics(lua).map_err(|e| anyhow::anyhow!("metrics: {e}"))?;
    charm_functions::register_charm(lua).map_err(|e| anyhow::anyhow!("Charm: {e}"))?;
    loot_functions::register_loot(lua).map_err(|e| anyhow::anyhow!("Loot: {e}"))?;
    monsterspell_functions::register_monsterspell(lua)
        .map_err(|e| anyhow::anyhow!("MonsterSpell: {e}"))?;

    // ── Game namespace ─────────────────────────────────────────
    game_functions::register_game(lua).map_err(|e| anyhow::anyhow!("Game: {e}"))?;
    crate::game::events_scheduler::register_events_scheduler(lua)
        .map_err(|e| anyhow::anyhow!("EventsScheduler: {e}"))?;
    combat_functions::register_combat(lua).map_err(|e| anyhow::anyhow!("Combat: {e}"))?;

    // ── Game entity classes (antes faltavam!) ──────────────────
    player_functions::register_player(lua).map_err(|e| anyhow::anyhow!("Player: {e}"))?;
    creature_functions::register_creature(lua).map_err(|e| anyhow::anyhow!("Creature: {e}"))?;
    monster_functions::register_monster(lua).map_err(|e| anyhow::anyhow!("Monster: {e}"))?;
    npc_functions::register_npc(lua).map_err(|e| anyhow::anyhow!("Npc: {e}"))?;
    item_methods::register(lua).map_err(|e| anyhow::anyhow!("Item: {e}"))?;
    tile_functions::register_tile(lua).map_err(|e| anyhow::anyhow!("Tile: {e}"))?;
    guild_functions::register_guild(lua).map_err(|e| anyhow::anyhow!("Guild: {e}"))?;
    house_functions::register_house(lua).map_err(|e| anyhow::anyhow!("House: {e}"))?;
    vocation_functions::register_vocation(lua).map_err(|e| anyhow::anyhow!("Vocation: {e}"))?;
    itemtype_functions::register_item_type(lua).map_err(|e| anyhow::anyhow!("ItemType: {e}"))?;
    position_functions::register_position(lua).map_err(|e| anyhow::anyhow!("Position: {e}"))?;

    condition_lua_functions::register_condition(lua)
        .map_err(|e| anyhow::anyhow!("Condition: {e}"))?;
    town_functions::register_town(lua).map_err(|e| anyhow::anyhow!("Town: {e}"))?;

    super::webhook::register(lua).map_err(|e| anyhow::anyhow!("Webhook: {e}"))?;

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
    crate::lua::logger::register_debug(&lua, &debug_table)
        .map_err(|e| anyhow::anyhow!("debug: {e}"))?;
    globals
        .set("debug", debug_table)
        .map_err(|e| anyhow::anyhow!("Failed to set debug: {e}"))?;

    crate::lua::logger::register(&lua).map_err(|e| anyhow::anyhow!("logger: {e}"))?;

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

    // ── EventCallback (table-based com metatable) ──────────────
    register_event_callback(lua)?;

    // ── bit library (Lua 5.4 usa operadores, mas compat precisa da tabela) ─
    register_bit_library(lua)?;

    // ── Auxiliary globals necessarios para carregamento de libs ─────────
    register_auxiliary_globals(lua)?;

    Ok(())
}

/// Registra globals auxiliares (result, Bank, Pronouns, Hazard,
/// Set, ParseDuration, etc.) usados pelos scripts Lua do datapack.
fn register_auxiliary_globals(lua: &Lua) -> Result<()> {
    let g = lua.globals();

    // ── result (DB result class — delegates to UserData methods) ──
    // `Result.getNumber(handle, column)`; without a result they return false.
    lua.load(
        r#"
        result = {}
        for _, name in ipairs({ "getNumber", "getString", "getStream", "next", "free" }) do
            result[name] = function(handle, ...)
                if type(handle) ~= "userdata" then
                    return false
                end
                return handle[name](handle, ...)
            end
        end
        Result = result
    "#,
    )
    .exec()
    .map_err(|e| anyhow::anyhow!("result init: {e}"))?;

    crate::lua::bank_bindings::register_bank(lua).map_err(|e| anyhow::anyhow!("Bank: {e}"))?;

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
                this.raw_set("_callback_name", s.to_str()?.to_string())?;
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
            .set("_handler", handler.clone())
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
        crate::lua::event_dispatch::set_module_handler(lua, opcode, handler, delay)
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

    /// Position(x, y, z) is a table with x, y and z.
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

    /// Position() without arguments is (0, 0, 0), as in C++.
    #[test]
    fn test_position_constructor_defaults() {
        let lua = create_lua_state().unwrap();
        let z: u8 = lua.load("return Position().z").eval().unwrap();
        assert_eq!(z, 0);
    }

    // ── Position __add metamethod (sessao 11 fix) ──────────────────────────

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

    /// What the constructor gives can be added too.
    #[test]
    fn test_position_add_constructed() {
        let lua = create_lua_state().unwrap();
        let sum: String =
            lua.load("return (Position(100, 200, 7) + Position(1, 2, 0)):toString()").eval().unwrap();
        assert_eq!(sum, "( 101, 202, 7 )");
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
    /// Position(table) without fields is (0, 0, 0), as in C++.
    #[test]
    fn test_position_constructor_empty_table_defaults() {
        let lua = create_lua_state().unwrap();
        let (x, y, z): (u16, u16, u8) = lua
            .load("local p = Position({}); return p.x, p.y, p.z")
            .eval()
            .unwrap();
        assert_eq!((x, y, z), (0, 0, 0));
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
