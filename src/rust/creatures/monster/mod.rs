//! Monster entity and monster type definitions.
//!
//! Maps to C++ `src/creatures/monsters/`.

pub mod monster;
pub mod spell;

pub use monster::{Monster, MonsterType, MONSTER_TYPES};
