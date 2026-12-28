//! Config manager — reads config.lua using mlua.
//!
//! Maps to C++ `src/config/configmanager.hpp/.cpp`.
//! Loaded once at startup and stored in OnceLock.

use anyhow::{Context, Result};
use mlua::prelude::*;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{OnceLock, RwLock};

/// Global server configuration.
/// Initialized at startup and may be replaced on reload.
pub static CONFIG: OnceLock<RwLock<ServerConfig>> = OnceLock::new();

const REFERENCE_CONFIG_MANAGER_CPP: &str = include_str!("../../config/configmanager.cpp");
const REFERENCE_CONFIG_ENUMS_HPP: &str = include_str!("../../config/config_enums.hpp");

/// Keys that Crystal Server does not bind but that this project still reads.
///
/// They leave the list when stage 8 of `docs/CRYSTAL_PORT.md` replaces the Lua
/// scripts that use them.
const PROJECT_SPECS: &[ConfigSpec] = &[
    // data/global.lua and data/libs/systems/blessing.lua
    ConfigSpec {
        enum_key: "TOGGLE_SERVER_IS_RETRO",
        lua_name: "toggleServerIsRetroPVP",
        kind: ConfigValueKind::Boolean,
        default_expr: "false",
    },
    // data/scripts/creaturescripts/player/offline_training.lua
    ConfigSpec {
        enum_key: "BASE_MANA_REGEN_INTERVAL",
        lua_name: "baseManaRegenInterval",
        kind: ConfigValueKind::Integer,
        default_expr: "6000",
    },
    // Crystal keeps LOCATION in the enum without loading it from config.lua.
    ConfigSpec {
        enum_key: "LOCATION",
        lua_name: "location",
        kind: ConfigValueKind::String,
        default_expr: "\"\"",
    },
];

/// Defaults that stay different from Crystal's, as `(lua_name, default_expr)`.
///
/// The first two follow the datapack in this repository (until stage 8). The
/// next two keep an installation whose `config.lua` omits the key pointing at
/// the same database and status port. The rest are new keys that would change
/// the rules of a running server; their value is the one in Crystal's
/// `config.lua.dist`, which is also how this server behaved before them.
const PROJECT_DEFAULTS: &[(&str, &str)] = &[
    ("dataPackDirectory", "\"data-otservbr-global\""),
    ("mapName", "\"canary\""),
    ("mysqlDatabase", "\"canary\""),
    ("statusProtocolPort", "7171"),
    ("worldId", "1"),
    ("blockRespawn", "false"),
    ("halfLossExp", "false"),
    ("halfLossMagicLevel", "false"),
    ("halfLossSkill", "false"),
    ("toggleLearnSpells", "false"),
];

const DEFAULT_OTCR_FEATURES: &[u8] = &[101, 102, 103, 118];

/// Scalar config value.
#[derive(Debug, Clone, PartialEq)]
pub enum ConfigValue {
    String(String),
    Integer(i64),
    Boolean(bool),
    Float(f64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigValueKind {
    String,
    Integer,
    Boolean,
    Float,
}

/// Config metadata extracted from the Crystal Server C++.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConfigSpec {
    pub enum_key: &'static str,
    pub lua_name: &'static str,
    pub kind: ConfigValueKind,
    pub default_expr: &'static str,
}

impl ConfigSpec {
    fn default_value(&self) -> ConfigValue {
        let number = || eval_numeric_expression(self.default_expr).unwrap_or_default();
        match self.kind {
            ConfigValueKind::String => ConfigValue::String(parse_string_default(self.default_expr)),
            ConfigValueKind::Boolean => ConfigValue::Boolean(parse_bool_default(self.default_expr)),
            ConfigValueKind::Integer => ConfigValue::Integer(number().round() as i64),
            ConfigValueKind::Float => ConfigValue::Float(number()),
        }
    }
}

static CONFIG_SPECS: OnceLock<Vec<ConfigSpec>> = OnceLock::new();
static CONFIG_ENUM_KEYS: OnceLock<Vec<String>> = OnceLock::new();

/// Every config key: the ones from the Crystal Server C++ plus `PROJECT_SPECS`.
pub fn config_specs() -> &'static [ConfigSpec] {
    CONFIG_SPECS
        .get_or_init(parse_reference_config_specs)
        .as_slice()
}

/// Full enum key list: `config_enums.hpp` plus the keys only `PROJECT_SPECS` has.
pub fn config_enum_keys() -> &'static [String] {
    CONFIG_ENUM_KEYS
        .get_or_init(parse_reference_enum_keys)
        .as_slice()
}

/// Mapping used by Lua `configKeys`.
pub fn config_key_bindings() -> Vec<(String, String)> {
    let spec_by_enum = config_specs()
        .iter()
        .map(|spec| (spec.enum_key, spec.lua_name))
        .collect::<HashMap<_, _>>();

    config_enum_keys()
        .iter()
        .map(|enum_key| {
            let lua_name = spec_by_enum
                .get(enum_key.as_str())
                .copied()
                .map(str::to_string)
                .unwrap_or_else(|| fallback_lua_name_for_enum(enum_key));
            (enum_key.clone(), lua_name)
        })
        .collect()
}

fn fallback_lua_name_for_enum(enum_key: &str) -> String {
    // Audit: log when config_enums.hpp has a key that configmanager.cpp does
    // not bind to a Lua name. Helps catch typos / drift between the two C++
    // sources we mirror at compile time.
    tracing::warn!(
        target: "open_tibia_rust::config",
        "ConfigKey enum '{}' has no matching loadStringConfig/loadIntConfig/loadBoolConfig/loadFloatConfig binding; \
         falling back to placeholder '__missing_config_key__{}'. Audit configmanager.cpp / config_enums.hpp drift.",
        enum_key,
        enum_key
    );
    format!("__missing_config_key__{}", enum_key)
}

pub fn set_config(config: ServerConfig) {
    let lock = CONFIG.get_or_init(|| RwLock::new(config.clone()));
    let mut guard = lock.write().unwrap_or_else(|poisoned| {
        tracing::error!(
            target: "open_tibia_rust::config",
            "config write RwLock was poisoned; recovering by taking inner guard. \
             A previous writer panicked while holding the lock."
        );
        poisoned.into_inner()
    });
    *guard = config;
}

pub fn current_config() -> Option<ServerConfig> {
    CONFIG.get().map(|lock| {
        lock.read()
            .unwrap_or_else(|poisoned| {
                tracing::error!(
                    target: "open_tibia_rust::config",
                    "config read RwLock was poisoned; recovering by taking inner guard. \
                     A previous writer panicked while holding the lock."
                );
                poisoned.into_inner()
            })
            .clone()
    })
}

/// Read one key without cloning the whole config, falling back to the default
/// in the spec when the server has no config loaded (unit tests).
fn read_key<T>(
    key: &str,
    get: impl Fn(&ServerConfig, &str) -> Option<T>,
    from_default: impl Fn(ConfigValue) -> Option<T>,
) -> Option<T> {
    CONFIG
        .get()
        .and_then(|lock| {
            let guard = lock.read().unwrap_or_else(|poisoned| poisoned.into_inner());
            get(&guard, key)
        })
        .or_else(|| {
            config_specs()
                .iter()
                .find(|spec| spec.lua_name == key)
                .and_then(|spec| from_default(spec.default_value()))
        })
}

/// Boolean key by its `config.lua` name. Unknown keys read as `false`.
pub fn get_boolean(key: &str) -> bool {
    read_key(key, ServerConfig::get_boolean, |value| match value {
        ConfigValue::Boolean(value) => Some(value),
        _ => None,
    })
    .unwrap_or_default()
}

/// Integer key by its `config.lua` name. Unknown keys read as `0`.
pub fn get_integer(key: &str) -> i64 {
    read_key(key, ServerConfig::get_integer, |value| match value {
        ConfigValue::Integer(value) => Some(value),
        _ => None,
    })
    .unwrap_or_default()
}

/// Decimal key by its `config.lua` name. Unknown keys read as `0.0`.
pub fn get_float(key: &str) -> f64 {
    read_key(key, ServerConfig::get_number, |value| match value {
        ConfigValue::Float(value) => Some(value),
        ConfigValue::Integer(value) => Some(value as f64),
        _ => None,
    })
    .unwrap_or_default()
}

/// Same as [`get_integer`] for durations and counts: negatives read as `0`.
pub fn get_unsigned(key: &str) -> u64 {
    get_integer(key).max(0) as u64
}

/// Text key by its `config.lua` name. Unknown keys read as empty.
pub fn get_string(key: &str) -> String {
    let from_config = |config: &ServerConfig, key: &str| config.get_string(key).map(str::to_owned);
    read_key(key, from_config, |value| match value {
        ConfigValue::String(value) => Some(value),
        _ => None,
    })
    .unwrap_or_default()
}

/// World this process serves: `worldId`, the key of every per-world row in the
/// database. World 1 when the key is missing or invalid.
pub fn world_id() -> u32 {
    u32::try_from(get_integer("worldId")).unwrap_or(1).max(1)
}

/// The file the server started with (`--config`).
static PATH: OnceLock<std::path::PathBuf> = OnceLock::new();

pub fn set_path(path: &Path) {
    // Only the start of the server calls this.
    let _ = PATH.set(path.to_path_buf());
}

/// Read again the file the server started with.
pub fn reload() -> Result<ServerConfig> {
    reload_config(PATH.get().map_or(Path::new("config.lua"), |path| path))
}

pub fn reload_config(path: &Path) -> Result<ServerConfig> {
    let config = load_config(path)?;
    set_config(config.clone());
    Ok(config)
}

/// Server configuration loaded from `config.lua`.
#[derive(Debug, Clone)]
pub struct ServerConfig {
    // Commonly used strongly typed fields
    pub server_name: String,
    pub core_directory: String,
    pub data_pack_directory: String,
    pub ip: String,
    pub login_port: u16,
    pub game_port: u16,
    pub status_port: u16,
    pub max_players: u32,
    pub motd: String,
    pub world_type: String,
    pub map_name: String,
    pub map_author: String,
    pub house_rent_period: String,
    pub house_price_per_sqm: u32,
    pub mysql_host: String,
    pub mysql_user: String,
    pub mysql_pass: String,
    pub mysql_db: String,
    pub mysql_port: u16,
    pub mysql_sock: String,
    pub mysql_db_backup: bool,
    pub auth_type: String,
    pub rate_exp: f64,
    pub rate_skill: f64,
    pub rate_magic: f64,
    pub rate_loot: f64,
    pub rate_spawn: f64,
    pub free_premium: bool,
    pub protection_level: u32,
    pub death_lose_percent: f64,
    pub kicks_after_minutes: u32,
    pub max_depot_items: u32,
    pub allow_reload: bool,
    pub optimize_database: bool,
    pub old_protocol: bool,
    pub parallelism: u32,
    pub compression_level: u32,
    pub status_timeout: u32,
    pub save_interval_time: u32,
    pub save_interval_type: String,
    pub global_server_save_time: String,
    pub global_server_save_notify_duration: u32,
    pub log_level: String,
    pub default_priority: String,
    pub metrics_enable_ostream: bool,
    pub metrics_enable_prometheus: bool,
    pub metrics_prometheus_address: String,
    pub url: String,
    pub location: String,
    pub owner_name: String,
    pub owner_email: String,
    pub enabled_otc_features: Vec<u8>,
    pub disabled_otc_features: Vec<u8>,

    string_values: HashMap<String, String>,
    integer_values: HashMap<String, i64>,
    boolean_values: HashMap<String, bool>,
    float_values: HashMap<String, f64>,
    loaded_keys: HashSet<String>,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            server_name: String::new(),
            core_directory: "data".into(),
            data_pack_directory: "data-otservbr-global".into(),
            ip: "127.0.0.1".into(),
            login_port: 7171,
            game_port: 7172,
            status_port: 7171,
            max_players: 0,
            motd: String::new(),
            world_type: "pvp".into(),
            map_name: "canary".into(),
            map_author: String::new(),
            house_rent_period: "never".into(),
            house_price_per_sqm: 1000,
            mysql_host: "127.0.0.1".into(),
            mysql_user: "root".into(),
            mysql_pass: String::new(),
            mysql_db: "canary".into(),
            mysql_port: 3306,
            mysql_sock: String::new(),
            mysql_db_backup: false,
            auth_type: "password".into(),
            rate_exp: 1.0,
            rate_skill: 1.0,
            rate_magic: 1.0,
            rate_loot: 1.0,
            rate_spawn: 1.0,
            free_premium: false,
            protection_level: 1,
            death_lose_percent: -1.0,
            kicks_after_minutes: 15,
            max_depot_items: 2000,
            allow_reload: false,
            optimize_database: true,
            old_protocol: true,
            parallelism: 2,
            compression_level: 6,
            status_timeout: 5000,
            save_interval_time: 1,
            save_interval_type: String::new(),
            global_server_save_time: "06:00".into(),
            global_server_save_notify_duration: 5,
            log_level: "info".into(),
            default_priority: "high".into(),
            metrics_enable_ostream: false,
            metrics_enable_prometheus: false,
            metrics_prometheus_address: "localhost:9464".into(),
            url: String::new(),
            location: String::new(),
            owner_name: String::new(),
            owner_email: String::new(),
            enabled_otc_features: DEFAULT_OTCR_FEATURES.to_vec(),
            disabled_otc_features: Vec::new(),
            string_values: HashMap::new(),
            integer_values: HashMap::new(),
            boolean_values: HashMap::new(),
            float_values: HashMap::new(),
            loaded_keys: HashSet::new(),
        }
    }
}

impl ServerConfig {
    pub fn get_string(&self, key: &str) -> Option<&str> {
        self.string_values.get(key).map(String::as_str)
    }

    pub fn get_integer(&self, key: &str) -> Option<i64> {
        self.integer_values.get(key).copied()
    }

    pub fn get_boolean(&self, key: &str) -> Option<bool> {
        self.boolean_values.get(key).copied()
    }

    pub fn get_float(&self, key: &str) -> Option<f64> {
        self.float_values
            .get(key)
            .copied()
            .or_else(|| self.integer_values.get(key).map(|value| *value as f64))
    }

    pub fn get_number(&self, key: &str) -> Option<f64> {
        self.get_float(key)
    }

    pub fn get_value(&self, key: &str) -> Option<ConfigValue> {
        if let Some(value) = self.string_values.get(key) {
            return Some(ConfigValue::String(value.clone()));
        }
        if let Some(value) = self.integer_values.get(key) {
            return Some(ConfigValue::Integer(*value));
        }
        if let Some(value) = self.boolean_values.get(key) {
            return Some(ConfigValue::Boolean(*value));
        }
        self.float_values
            .get(key)
            .map(|value| ConfigValue::Float(*value))
    }

    pub fn get_enabled_features_otc(&self) -> &[u8] {
        &self.enabled_otc_features
    }

    pub fn get_disabled_features_otc(&self) -> &[u8] {
        &self.disabled_otc_features
    }

    fn set_string(&mut self, key: &str, value: impl Into<String>) {
        self.string_values.insert(key.to_string(), value.into());
    }

    fn set_integer(&mut self, key: &str, value: i64) {
        self.integer_values.insert(key.to_string(), value);
    }

    fn set_boolean(&mut self, key: &str, value: bool) {
        self.boolean_values.insert(key.to_string(), value);
    }

    fn set_float(&mut self, key: &str, value: f64) {
        self.float_values.insert(key.to_string(), value);
    }

    fn first_loaded_integer(&self, keys: &[&str]) -> Option<i64> {
        keys.iter()
            .find(|key| self.loaded_keys.contains(**key))
            .and_then(|key| self.get_integer(key))
    }

    fn first_loaded_string(&self, keys: &[&str]) -> Option<&str> {
        keys.iter()
            .find(|key| self.loaded_keys.contains(**key))
            .and_then(|key| self.get_string(key))
    }

    /// Resolve a port from the loaded config, clamping to the valid TCP range
    /// (1..=65535). Logs a warning if the config supplied a value outside the
    /// range so the operator can fix `config.lua`.
    fn resolve_port(&self, keys: &[&str], default: u16) -> u16 {
        let raw = self
            .first_loaded_integer(keys)
            .or_else(|| keys.iter().find_map(|k| self.get_integer(k)))
            .unwrap_or(default as i64);
        clamp_port(raw, default, keys.first().copied().unwrap_or("port"))
    }

    /// Whether `config.lua` set the key, as opposed to it holding the default.
    pub fn is_explicit(&self, key: &str) -> bool {
        self.loaded_keys.contains(key)
    }

    fn seed_defaults(&mut self) {
        for spec in config_specs() {
            match spec.default_value() {
                ConfigValue::String(value) => self.set_string(spec.lua_name, value),
                ConfigValue::Boolean(value) => self.set_boolean(spec.lua_name, value),
                ConfigValue::Integer(value) => self.set_integer(spec.lua_name, value),
                ConfigValue::Float(value) => self.set_float(spec.lua_name, value),
            }
        }
    }

    fn apply_known_fields(&mut self) {
        self.server_name = self
            .get_string("serverName")
            .unwrap_or_default()
            .to_string();
        self.core_directory = self
            .get_string("coreDirectory")
            .unwrap_or("data")
            .to_string();
        self.data_pack_directory = self
            .get_string("dataPackDirectory")
            .unwrap_or("data-otservbr-global")
            .to_string();
        self.ip = self.get_string("ip").unwrap_or("127.0.0.1").to_string();
        self.login_port = self.resolve_port(&["loginProtocolPort", "loginPort"], 7171);
        self.game_port = self.resolve_port(&["gameProtocolPort", "gamePort"], 7172);
        self.status_port = self.resolve_port(&["statusProtocolPort", "statusPort"], 7171);
        self.max_players = self.get_integer("maxPlayers").unwrap_or(0) as u32;
        self.motd = self
            .first_loaded_string(&["serverMotd", "motd"])
            .or_else(|| self.get_string("serverMotd"))
            .or_else(|| self.get_string("motd"))
            .unwrap_or_default()
            .to_string();
        self.world_type = self.get_string("worldType").unwrap_or("pvp").to_string();
        self.map_name = self.get_string("mapName").unwrap_or("canary").to_string();
        self.map_author = self
            .get_string("mapAuthor")
            .unwrap_or_default()
            .to_string();
        self.house_rent_period = self
            .get_string("houseRentPeriod")
            .unwrap_or("never")
            .to_string();
        self.house_price_per_sqm = self.get_integer("housePriceEachSQM").unwrap_or(1000) as u32;
        self.mysql_host = self
            .get_string("mysqlHost")
            .unwrap_or("127.0.0.1")
            .to_string();
        self.mysql_user = self.get_string("mysqlUser").unwrap_or("root").to_string();
        self.mysql_pass = self.get_string("mysqlPass").unwrap_or_default().to_string();
        self.mysql_db = self
            .get_string("mysqlDatabase")
            .unwrap_or("canary")
            .to_string();
        self.mysql_port = clamp_port(
            self.get_integer("mysqlPort").unwrap_or(3306),
            3306,
            "mysqlPort",
        );
        self.mysql_sock = self.get_string("mysqlSock").unwrap_or_default().to_string();
        self.mysql_db_backup = self.get_boolean("mysqlDatabaseBackup").unwrap_or(false);
        self.auth_type = self
            .get_string("authType")
            .unwrap_or("password")
            .to_string();
        self.rate_exp = self.get_number("rateExp").unwrap_or(1.0);
        self.rate_skill = self.get_number("rateSkill").unwrap_or(1.0);
        self.rate_magic = self.get_number("rateMagic").unwrap_or(1.0);
        self.rate_loot = self.get_number("rateLoot").unwrap_or(1.0);
        self.rate_spawn = self.get_number("rateSpawn").unwrap_or(1.0);
        self.free_premium = self.get_boolean("freePremium").unwrap_or(false);
        self.protection_level = self.get_integer("protectionLevel").unwrap_or(1) as u32;
        self.death_lose_percent = self.get_number("deathLosePercent").unwrap_or(-1.0);
        self.kicks_after_minutes = self
            .first_loaded_integer(&["kickIdlePlayerAfterMinutes", "kickAfterMinutes"])
            .or_else(|| self.get_integer("kickIdlePlayerAfterMinutes"))
            .or_else(|| self.get_integer("kickAfterMinutes"))
            .unwrap_or(15) as u32;
        self.max_depot_items = self
            .first_loaded_integer(&["maxDepotItems", "freeDepotLimit"])
            .or_else(|| self.get_integer("maxDepotItems"))
            .or_else(|| self.get_integer("freeDepotLimit"))
            .unwrap_or(2000) as u32;
        self.allow_reload = self.get_boolean("allowReload").unwrap_or(false);
        self.optimize_database = self
            .get_boolean("startupDatabaseOptimization")
            .unwrap_or(true);
        self.old_protocol = self.get_boolean("allowOldProtocol").unwrap_or(true);
        self.parallelism = self.get_integer("parallelism").unwrap_or(2) as u32;
        self.compression_level = self.get_integer("packetCompressionLevel").unwrap_or(6) as u32;
        self.status_timeout = self.get_integer("statusTimeout").unwrap_or(5000) as u32;
        self.save_interval_time = self.get_integer("saveIntervalTime").unwrap_or(1) as u32;
        self.save_interval_type = self
            .get_string("saveIntervalType")
            .unwrap_or_default()
            .to_string();
        self.global_server_save_time = self
            .get_string("globalServerSaveTime")
            .unwrap_or("06:00")
            .to_string();
        self.global_server_save_notify_duration = self
            .get_integer("globalServerSaveNotifyDuration")
            .unwrap_or(5) as u32;
        self.log_level = self.get_string("logLevel").unwrap_or("info").to_string();
        self.default_priority = self
            .get_string("defaultPriority")
            .unwrap_or("high")
            .to_string();
        self.metrics_enable_ostream = self.get_boolean("metricsEnableOstream").unwrap_or(false);
        self.metrics_enable_prometheus =
            self.get_boolean("metricsEnablePrometheus").unwrap_or(false);
        self.metrics_prometheus_address = self
            .get_string("metricsPrometheusAddress")
            .unwrap_or("localhost:9464")
            .to_string();
        self.url = self.get_string("url").unwrap_or_default().to_string();
        self.location = self.get_string("location").unwrap_or_default().to_string();
        self.owner_name = self.get_string("ownerName").unwrap_or_default().to_string();
        self.owner_email = self
            .get_string("ownerEmail")
            .unwrap_or_default()
            .to_string();
    }
}

/// Load config from a Lua file (config.lua).
pub fn load_config(path: &Path) -> Result<ServerConfig> {
    let lua = Lua::new();
    let globals = lua.globals();
    let base_globals = capture_global_names(&globals)
        .map_err(|e| anyhow::anyhow!("Failed to capture base Lua globals: {e}"))?;
    let content = std::fs::read_to_string(path)
        .with_context(|| format!("Failed to read config file: {}", path.display()))?;

    lua.load(&content)
        .set_name(path.display().to_string())
        .exec()
        .map_err(|e| anyhow::anyhow!("Failed to execute config.lua: {e}"))?;

    let mut config = ServerConfig::default();
    config.seed_defaults();
    load_runtime_globals(&globals, &base_globals, &mut config)
        .map_err(|e| anyhow::anyhow!("Failed to load config globals: {e}"))?;
    load_lua_otc_features(&globals, &mut config)
        .map_err(|e| anyhow::anyhow!("Failed to parse OTCRFeatures: {e}"))?;
    config.apply_known_fields();
    Ok(config)
}

fn parse_reference_config_specs() -> Vec<ConfigSpec> {
    let mut specs = Vec::new();
    let mut seen = HashSet::new();

    for raw_line in REFERENCE_CONFIG_MANAGER_CPP.lines() {
        let line = raw_line.trim();
        let kind = if line.starts_with("loadStringConfig(L,") {
            ConfigValueKind::String
        } else if line.starts_with("loadIntConfig(L,") {
            ConfigValueKind::Integer
        } else if line.starts_with("loadBoolConfig(L,") {
            ConfigValueKind::Boolean
        } else if line.starts_with("loadFloatConfig(L,") {
            ConfigValueKind::Float
        } else {
            continue;
        };

        let Some(start) = line.find('(') else {
            continue;
        };
        let Some(end) = line.rfind(')') else {
            continue;
        };

        let args = &line[start + 1..end];
        let mut parts = args.splitn(4, ',').map(str::trim);
        let _lua_state = parts.next();
        let Some(enum_key) = parts.next() else {
            continue;
        };
        let Some(lua_name) = parts.next() else {
            continue;
        };
        let Some(default_expr) = parts.next() else {
            continue;
        };

        let lua_name = lua_name.trim_matches('"');
        if !seen.insert(enum_key) {
            continue;
        }

        specs.push(ConfigSpec {
            enum_key,
            lua_name,
            kind,
            default_expr: PROJECT_DEFAULTS
                .iter()
                .find(|(name, _)| *name == lua_name)
                .map_or(default_expr.trim(), |(_, expr)| *expr),
        });
    }

    specs.extend(
        PROJECT_SPECS
            .iter()
            .copied()
            .filter(|spec| !seen.contains(spec.enum_key)),
    );
    specs
}

fn parse_reference_enum_keys() -> Vec<String> {
    let mut keys = Vec::new();
    let mut in_enum = false;

    for raw_line in REFERENCE_CONFIG_ENUMS_HPP.lines() {
        let line = raw_line.trim();
        if line.starts_with("enum ConfigKey_t") {
            in_enum = true;
            continue;
        }
        if !in_enum {
            continue;
        }
        if line.starts_with("};") {
            break;
        }
        if line.is_empty() || line.starts_with("//") {
            continue;
        }

        let candidate = line.trim_end_matches(',').trim();
        if !candidate.is_empty()
            && candidate
                .chars()
                .all(|ch| ch.is_ascii_uppercase() || ch.is_ascii_digit() || ch == '_')
        {
            keys.push(candidate.to_string());
        }
    }

    for spec in PROJECT_SPECS {
        if !keys.iter().any(|key| key == spec.enum_key) {
            keys.push(spec.enum_key.to_string());
        }
    }

    keys
}

fn capture_global_names(globals: &LuaTable) -> LuaResult<HashSet<String>> {
    let mut names = HashSet::new();
    for pair in globals.clone().pairs::<LuaValue, LuaValue>() {
        let (key, _) = pair?;
        if let LuaValue::String(name) = key {
            names.insert(name.to_string_lossy());
        }
    }
    Ok(names)
}

fn load_runtime_globals(
    globals: &LuaTable,
    base_globals: &HashSet<String>,
    config: &mut ServerConfig,
) -> LuaResult<()> {
    let spec_kinds = config_specs()
        .iter()
        .map(|spec| (spec.lua_name, spec.kind))
        .collect::<HashMap<_, _>>();

    for pair in globals.clone().pairs::<LuaValue, LuaValue>() {
        let (key, value) = pair?;
        let LuaValue::String(key) = key else {
            continue;
        };
        let key = key.to_string_lossy();
        if base_globals.contains(&key) {
            continue;
        }

        if key == "OTCRFeatures" {
            continue;
        }

        match (spec_kinds.get(key.as_str()).copied(), value) {
            (Some(ConfigValueKind::String), LuaValue::String(value)) => {
                config.set_string(&key, value.to_string_lossy());
                config.loaded_keys.insert(key);
            }
            (Some(ConfigValueKind::Boolean), LuaValue::Boolean(value)) => {
                config.set_boolean(&key, value);
                config.loaded_keys.insert(key);
            }
            (Some(ConfigValueKind::Integer), LuaValue::Integer(value)) => {
                config.set_integer(&key, value);
                config.loaded_keys.insert(key);
            }
            (Some(ConfigValueKind::Integer), LuaValue::Number(value)) => {
                let rounded = value.round() as i64;
                if (value - value.trunc()).abs() > f64::EPSILON {
                    tracing::warn!(
                        target: "open_tibia_rust::config",
                        "config key '{}' is declared as integer but config.lua \
                         supplied fractional value {}; rounded to {}. Fix config.lua to \
                         silence this warning.",
                        key,
                        value,
                        rounded
                    );
                }
                config.set_integer(&key, rounded);
                config.loaded_keys.insert(key);
            }
            (Some(ConfigValueKind::Float), LuaValue::Integer(value)) => {
                config.set_float(&key, value as f64);
                config.loaded_keys.insert(key);
            }
            (Some(ConfigValueKind::Float), LuaValue::Number(value)) => {
                config.set_float(&key, value);
                config.loaded_keys.insert(key);
            }
            (None, LuaValue::String(value)) => {
                config.set_string(&key, value.to_string_lossy());
                config.loaded_keys.insert(key);
            }
            (None, LuaValue::Boolean(value)) => {
                config.set_boolean(&key, value);
                config.loaded_keys.insert(key);
            }
            (None, LuaValue::Integer(value)) => {
                config.set_integer(&key, value);
                config.loaded_keys.insert(key);
            }
            (None, LuaValue::Number(value)) => {
                config.set_float(&key, value);
                config.loaded_keys.insert(key);
            }
            _ => {}
        }
    }

    Ok(())
}

fn load_lua_otc_features(globals: &LuaTable, config: &mut ServerConfig) -> LuaResult<()> {
    config.enabled_otc_features = DEFAULT_OTCR_FEATURES.to_vec();
    config.disabled_otc_features.clear();

    let Ok(otcr) = globals.get::<LuaValue>("OTCRFeatures") else {
        return Ok(());
    };
    let LuaValue::Table(otcr) = otcr else {
        return Ok(());
    };

    config.enabled_otc_features.clear();
    config.disabled_otc_features.clear();

    if let Ok(enable_table) = otcr.get::<LuaTable>("enableFeature") {
        for value in enable_table.sequence_values::<u8>() {
            config.enabled_otc_features.push(value?);
        }
    }

    if let Ok(disable_table) = otcr.get::<LuaTable>("disableFeature") {
        for value in disable_table.sequence_values::<u8>() {
            config.disabled_otc_features.push(value?);
        }
    }

    Ok(())
}

/// Clamp a raw config integer to a valid TCP port range (1..=65535).
///
/// If the raw value is outside the range we log a warning naming the key,
/// the original value, and the clamped value so the operator can fix
/// `config.lua`. The default is used only if clamping produces 0 (i.e. an
/// invalid 0 was loaded). Otherwise the user-supplied value is preserved
/// after clamping.
fn clamp_port(raw: i64, default: u16, key: &str) -> u16 {
    if raw < 1 || raw > 65_535 {
        let clamped = raw.clamp(1, 65_535) as u16;
        tracing::warn!(
            target: "open_tibia_rust::config",
            "config key '{}' value {} is outside valid TCP port range 1..=65535; \
             clamped to {} (default would be {}). Fix config.lua.",
            key,
            raw,
            clamped,
            default
        );
        clamped
    } else {
        raw as u16
    }
}

fn parse_string_default(default_expr: &str) -> String {
    default_expr.trim().trim_matches('"').to_string()
}

fn parse_bool_default(default_expr: &str) -> bool {
    matches!(default_expr.trim(), "true")
}

fn eval_numeric_expression(expr: &str) -> Option<f64> {
    let mut parser = NumericExprParser::new(expr);
    let value = parser.parse_expression()?;
    parser.skip_whitespace();
    if parser.is_done() {
        Some(value)
    } else {
        None
    }
}

struct NumericExprParser<'a> {
    source: String,
    pos: usize,
    _marker: std::marker::PhantomData<&'a ()>,
}

impl<'a> NumericExprParser<'a> {
    fn new(expr: &'a str) -> Self {
        let source = normalize_numeric_expression(expr);
        Self {
            source,
            pos: 0,
            _marker: std::marker::PhantomData,
        }
    }

    fn parse_expression(&mut self) -> Option<f64> {
        let mut value = self.parse_term()?;
        loop {
            self.skip_whitespace();
            match self.peek_char() {
                Some('+') => {
                    self.pos += 1;
                    value += self.parse_term()?;
                }
                Some('-') => {
                    self.pos += 1;
                    value -= self.parse_term()?;
                }
                _ => break,
            }
        }
        Some(value)
    }

    fn parse_term(&mut self) -> Option<f64> {
        let mut value = self.parse_factor()?;
        loop {
            self.skip_whitespace();
            match self.peek_char() {
                Some('*') => {
                    self.pos += 1;
                    value *= self.parse_factor()?;
                }
                Some('/') => {
                    self.pos += 1;
                    value /= self.parse_factor()?;
                }
                _ => break,
            }
        }
        Some(value)
    }

    fn parse_factor(&mut self) -> Option<f64> {
        self.skip_whitespace();
        match self.peek_char()? {
            '+' => {
                self.pos += 1;
                self.parse_factor()
            }
            '-' => {
                self.pos += 1;
                self.parse_factor().map(|value| -value)
            }
            '(' => {
                self.pos += 1;
                let value = self.parse_expression()?;
                self.skip_whitespace();
                if self.peek_char()? != ')' {
                    return None;
                }
                self.pos += 1;
                Some(value)
            }
            _ => self.parse_number(),
        }
    }

    fn parse_number(&mut self) -> Option<f64> {
        self.skip_whitespace();
        let start = self.pos;
        let mut seen_dot = false;

        while let Some(ch) = self.peek_char() {
            if ch.is_ascii_digit() {
                self.pos += 1;
                continue;
            }
            if ch == '.' && !seen_dot {
                seen_dot = true;
                self.pos += 1;
                continue;
            }
            break;
        }

        if start == self.pos {
            return None;
        }

        std::str::from_utf8(&self.source.as_bytes()[start..self.pos])
            .ok()?
            .parse::<f64>()
            .ok()
    }

    fn skip_whitespace(&mut self) {
        while let Some(ch) = self.peek_char() {
            if ch.is_ascii_whitespace() {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn peek_char(&self) -> Option<char> {
        self.source
            .as_bytes()
            .get(self.pos)
            .copied()
            .map(char::from)
    }

    fn is_done(&self) -> bool {
        self.pos >= self.source.len()
    }
}

fn normalize_numeric_expression(expr: &str) -> String {
    expr.trim()
        .trim_end_matches(';')
        .replace("Webhook::DEFAULT_DELAY_MS", "1000")
        .replace('f', "")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::sync::{Mutex, OnceLock};

    fn config_test_lock() -> &'static Mutex<()> {
        static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
        LOCK.get_or_init(|| Mutex::new(()))
    }

    #[test]
    fn test_config_specs_loaded_from_cpp() {
        let specs = config_specs();
        assert!(specs.len() > 250);
        assert!(specs
            .iter()
            .any(|spec| { spec.enum_key == "SERVER_NAME" && spec.lua_name == "serverName" }));
        assert!(specs
            .iter()
            .any(|spec| { spec.enum_key == "SERVER_MOTD" && spec.lua_name == "serverMotd" }));
        assert!(specs
            .iter()
            .any(|spec| { spec.enum_key == "LOGIN_PORT" && spec.lua_name == "loginProtocolPort" }));
    }

    #[test]
    fn test_config_enum_keys_cover_header_and_bindings_cover_missing_entries() {
        let keys = config_enum_keys();
        // 413 from Crystal's header + TOGGLE_SERVER_IS_RETRO + BASE_MANA_REGEN_INTERVAL.
        assert_eq!(keys.len(), 415);
        assert!(keys
            .iter()
            .any(|key| key == "COMBAT_CHAIN_SKILL_FORMULA_FIST"));

        let bindings = config_key_bindings();
        assert!(bindings
            .iter()
            .any(|(enum_key, lua_name)| enum_key == "SERVER_NAME" && lua_name == "serverName"));
        assert!(bindings.iter().any(|(enum_key, lua_name)| {
            enum_key == "COMBAT_CHAIN_SKILL_FORMULA_FIST"
                && lua_name == "combatChainSkillFormulaFist"
        }));
    }

    #[test]
    fn test_every_enum_key_has_a_binding_and_every_default_parses() {
        for (enum_key, lua_name) in config_key_bindings() {
            assert!(!lua_name.starts_with("__missing"), "{enum_key} sem binding");
        }
        for spec in config_specs() {
            if matches!(spec.kind, ConfigValueKind::Integer | ConfigValueKind::Float) {
                assert!(
                    eval_numeric_expression(spec.default_expr).is_some(),
                    "default de {} nao e numerico: {}",
                    spec.lua_name,
                    spec.default_expr
                );
            }
        }
    }

    #[test]
    fn test_seeded_defaults_follow_crystal_except_project_overrides() {
        let mut config = ServerConfig::default();
        config.seed_defaults();
        assert_eq!(config.get_boolean("enableMarket"), Some(true));
        assert_eq!(config.get_integer("blackSkulledDeathHealth"), Some(40));
        assert_eq!(config.get_integer("fairFightTimeRange"), Some(300_000));
        assert_eq!(config.get_float("combatChainSkillFormulaFist"), Some(1.0));
        assert_eq!(config.get_string("worldLocation"), Some("South America"));
        assert_eq!(config.get_boolean("toggleServerIsRetroPVP"), Some(false));
        assert_eq!(config.get_integer("baseManaRegenInterval"), Some(6000));
        assert_eq!(config.get_string("mysqlDatabase"), Some("canary"));
        assert_eq!(config.get_integer("statusProtocolPort"), Some(7171));
        assert_eq!(config.get_boolean("toggleLearnSpells"), Some(false));
        assert_eq!(config.get_boolean("halfLossExp"), Some(false));
        assert!(!config.is_explicit("enableMarket"));
    }

    #[test]
    fn test_global_getters_fall_back_to_spec_defaults() {
        // Keys no other test writes, so the shared CONFIG does not matter.
        assert!(get_boolean("enableMarket"));
        assert_eq!(get_integer("maxExivaWhitelist"), 100);
        assert!(!get_boolean("naoExiste"));
        assert_eq!(get_unsigned("naoExiste"), 0);
    }

    #[test]
    fn test_eval_numeric_expression_matches_cpp_defaults() {
        assert_eq!(
            eval_numeric_expression("30 * 24 * 60 * 60"),
            Some(2_592_000.0)
        );
        assert_eq!(
            eval_numeric_expression("24 * 60 * 60 * 1000"),
            Some(86_400_000.0)
        );
        assert_eq!(eval_numeric_expression("0.7f"), Some(0.7));
        assert_eq!(
            eval_numeric_expression("Webhook::DEFAULT_DELAY_MS"),
            Some(1000.0)
        );
    }

    #[test]
    fn test_load_config_reads_generic_and_explicit_values() {
        let dir = std::env::temp_dir();
        let path = dir.join("test_config.lua");
        let mut f = std::fs::File::create(&path).unwrap();
        writeln!(f, r#"serverName = "TestServer""#).unwrap();
        writeln!(f, r#"serverMotd = "Configured MOTD""#).unwrap();
        writeln!(f, r#"coreDirectory = "core-data""#).unwrap();
        writeln!(f, r#"dataPackDirectory = "game-data""#).unwrap();
        writeln!(f, r#"ip = "0.0.0.0""#).unwrap();
        writeln!(f, r#"loginPort = 7173"#).unwrap();
        writeln!(f, r#"gameProtocolPort = 7172"#).unwrap();
        writeln!(f, r#"maxPlayers = 500"#).unwrap();
        writeln!(f, r#"kickIdlePlayerAfterMinutes = 7"#).unwrap();
        writeln!(f, r#"allowReload = true"#).unwrap();
        writeln!(f, r#"packetCompressionLevel = 9"#).unwrap();
        writeln!(f, r#"logLevel = "debug""#).unwrap();
        writeln!(f, r#"rateHealthRegenSpeed = 2.5"#).unwrap();
        writeln!(
            f,
            "OTCRFeatures = {{ enableFeature = {{ 10, 11 }}, disableFeature = {{ 12 }} }}"
        )
        .unwrap();

        let config = load_config(&path).unwrap();
        assert_eq!(config.server_name, "TestServer");
        assert_eq!(config.core_directory, "core-data");
        assert_eq!(config.data_pack_directory, "game-data");
        assert_eq!(config.ip, "0.0.0.0");
        assert_eq!(config.login_port, 7173);
        assert_eq!(config.game_port, 7172);
        assert_eq!(config.max_players, 500);
        assert_eq!(config.motd, "Configured MOTD");
        assert_eq!(config.kicks_after_minutes, 7);
        assert!(config.allow_reload);
        assert_eq!(config.compression_level, 9);
        assert_eq!(config.log_level, "debug");
        assert_eq!(config.get_float("rateHealthRegenSpeed"), Some(2.5));
        assert_eq!(config.enabled_otc_features, vec![10, 11]);
        assert_eq!(config.disabled_otc_features, vec![12]);

        std::fs::remove_file(path).ok();
    }

    #[test]
    fn test_otcr_features_default_when_missing() {
        let dir = std::env::temp_dir();
        let path = dir.join("test_config_missing_otcr.lua");
        let mut f = std::fs::File::create(&path).unwrap();
        writeln!(f, r#"serverName = "TestServer""#).unwrap();

        let config = load_config(&path).unwrap();
        assert_eq!(config.enabled_otc_features, DEFAULT_OTCR_FEATURES.to_vec());
        assert!(config.disabled_otc_features.is_empty());

        std::fs::remove_file(path).ok();
    }

    #[test]
    fn test_default_config() {
        let config = ServerConfig::default();
        assert_eq!(config.login_port, 7171);
        assert_eq!(config.game_port, 7172);
    }

    #[test]
    fn test_clamp_port_in_range_returns_value() {
        assert_eq!(clamp_port(7171, 7171, "loginPort"), 7171);
        assert_eq!(clamp_port(1, 7171, "loginPort"), 1);
        assert_eq!(clamp_port(65_535, 7171, "loginPort"), 65_535);
    }

    #[test]
    fn test_clamp_port_below_range_clamps_to_one() {
        assert_eq!(clamp_port(0, 7171, "loginPort"), 1);
        assert_eq!(clamp_port(-1, 7171, "loginPort"), 1);
        assert_eq!(clamp_port(i64::MIN, 7171, "loginPort"), 1);
    }

    #[test]
    fn test_clamp_port_above_range_clamps_to_max() {
        assert_eq!(clamp_port(65_536, 7171, "loginPort"), 65_535);
        assert_eq!(clamp_port(100_000, 7171, "loginPort"), 65_535);
        assert_eq!(clamp_port(i64::MAX, 7171, "loginPort"), 65_535);
    }

    #[test]
    fn test_load_config_clamps_oversized_port() {
        let dir = std::env::temp_dir();
        let path = dir.join("test_config_clamp_port.lua");
        let mut f = std::fs::File::create(&path).unwrap();
        writeln!(f, r#"loginProtocolPort = 99999"#).unwrap();
        writeln!(f, r#"gameProtocolPort = -5"#).unwrap();
        writeln!(f, r#"statusProtocolPort = 0"#).unwrap();

        let config = load_config(&path).unwrap();
        // Oversized -> clamped to u16 max
        assert_eq!(config.login_port, 65_535);
        // Negative / zero -> clamped to 1 (not back to default)
        assert_eq!(config.game_port, 1);
        assert_eq!(config.status_port, 1);

        std::fs::remove_file(path).ok();
    }

    #[test]
    fn test_set_and_reload_global_config() {
        let _guard = config_test_lock().lock().unwrap();

        let first = ServerConfig {
            server_name: "Initial".into(),
            ..ServerConfig::default()
        };
        set_config(first);
        assert_eq!(
            current_config()
                .as_ref()
                .map(|config| config.server_name.as_str()),
            Some("Initial")
        );

        let dir = std::env::temp_dir();
        let path = dir.join("test_config_reload.lua");
        let mut f = std::fs::File::create(&path).unwrap();
        writeln!(f, r#"serverName = "Reloaded""#).unwrap();
        writeln!(f, r#"gameProtocolPort = 7999"#).unwrap();

        let config = reload_config(&path).unwrap();
        assert_eq!(config.server_name, "Reloaded");
        assert_eq!(config.game_port, 7999);
        assert_eq!(
            current_config()
                .as_ref()
                .map(|config| config.server_name.as_str()),
            Some("Reloaded")
        );

        std::fs::remove_file(path).ok();
    }
}
