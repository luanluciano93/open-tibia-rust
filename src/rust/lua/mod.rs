//! Lua scripting engine.
//!
//! LuaJIT environment via mlua. Registers 39 classes, 1,307 methods,
//! 1,609 enums. Loads and executes 5,414 Lua scripts.
//! Maps to C++ `src/lua/`.

pub mod combat_events;
pub mod creature_bindings;
pub mod creature_events;
#[cfg(test)]
mod char_bazaar_tests;
#[cfg(test)]
mod creature_tests;
pub mod bank_bindings;
pub mod carry_bindings;
pub mod constants;
pub mod datapack;
pub mod environment;
pub mod event_dispatch;
pub(crate) mod event_index;
mod logger;
pub mod events;
pub mod events_xml;
pub mod functions;
mod held_items;
pub mod item_requests;
mod tile_ref;
#[macro_use]
pub mod macros;
pub mod monster_bindings;
pub mod monster_events;
pub mod monster_type_bindings;
pub mod npc_bindings;
pub(crate) mod player_bindings;
pub mod player_requests;
mod task_board_bindings;
pub mod refs;
pub mod reload;
pub mod runtime_bindings;
pub mod world_bridge;
mod webhook;

pub use environment::{create_lua_state, load_modules, load_scripts, Folder, Loaded};
pub use events::EventManager;
