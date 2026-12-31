//! Server configuration.
//!
//! Parses config.lua using mlua and provides a global read-only ServerConfig.
//! Maps to C++ `src/config/`.

pub mod config_manager;

pub use config_manager::{
    config_enum_keys, config_key_bindings, config_specs, current_config, get_boolean, get_float, get_integer,
    get_string, get_unsigned, load_config, reload, reload_config, set_config, set_path, with_config, world_id, ConfigSpec, ConfigValue,
    ConfigValueKind, ServerConfig, CONFIG,
};
