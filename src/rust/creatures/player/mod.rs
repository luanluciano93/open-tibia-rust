//! Player entity and related systems.
//!
//! Skills, vocations, inventory, components.
//! Maps to C++ `src/creatures/players/`.

pub mod bestiary;
pub mod carried;
pub mod carry_add;
pub mod combat_state;
pub mod equip_rules;
mod held_item;
pub mod hotkey_equip;
pub mod exiva;
pub mod forge;
pub mod groups;
pub mod guild;
pub mod party;
pub mod player;
pub mod prey;
pub mod progress;
pub mod regeneration;
pub mod stance;
pub mod stats;
pub mod systems;
pub mod wheel;
mod wheel_bonus;
pub mod wheel_gems;
pub mod wheel_points;

pub use player::Player;
