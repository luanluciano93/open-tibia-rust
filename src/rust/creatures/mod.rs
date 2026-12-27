//! Living entities — creatures, players, monsters, NPCs.
//!
//! Uses ID-based references instead of shared pointers to prevent
//! memory leaks and circular references.
//! Maps to C++ `src/creatures/`.

pub mod creature;
pub mod monster;
pub mod npc;
pub mod player;

pub use creature::Creature;
