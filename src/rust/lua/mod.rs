//! Lua scripting engine.
//!
//! LuaJIT environment via mlua. Registers 39 classes, 1,307 methods,
//! 1,609 enums. Loads and executes 5,414 Lua scripts.
//! Maps to C++ `src/lua/`.

pub mod environment;
pub mod event_dispatch;
pub mod events;
pub mod functions;
#[macro_use]
pub mod macros;
pub mod refs;
pub mod runtime_bindings;
pub mod world_bridge;

pub use environment::{create_lua_state, load_modules, load_scripts};
pub use events::EventManager;
