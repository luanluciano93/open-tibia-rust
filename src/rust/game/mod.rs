//! Core game loop and event scheduling.
//!
//! Game tick (50ms), dispatcher, event scheduler, save manager.
//! Uses rayon for parallel game systems within each tick.
//! Maps to C++ `src/game/`.

pub mod advanced_systems;
pub mod bank_system;
pub mod chat_constants;
pub mod combat_formulas;
pub mod combat_system;
pub mod combat_validation;
pub mod condition;
pub mod condition_system;
pub mod decay_system;
pub mod discovery;
pub mod echo_warden;
pub mod game;
pub mod guild_system;
pub mod house_system;
pub mod imbuement_system;
pub mod item_system;
pub mod kv_store;
pub mod market;
pub mod monster_ai;
pub mod movement;
pub mod npc_system;
pub mod scheduler;
pub mod spatial_index;
pub mod spell_cast;
pub mod spell_registry;
pub mod stance_system;
pub mod socials;
pub mod stash;
pub mod team_finder;
pub mod tick;
pub mod world_clock;

pub use game::{GameWorld, PlayerToWorldMessage, SendLua, WorldToPlayerMessage};
pub use house_system::{House, HouseSystem, Town, GUEST_LIST, SUBOWNER_LIST};
pub use scheduler::Scheduler;
