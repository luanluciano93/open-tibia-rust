//! Player entity and related systems.
//!
//! Skills, vocations, inventory, components.
//! Maps to C++ `src/creatures/players/`.

pub mod bestiary;
pub mod carried;
pub mod forge;
pub mod guild;
pub mod party;
pub mod player;
pub mod prey;
pub mod stance;
pub mod systems;
pub mod wheel;

pub use player::Player;
