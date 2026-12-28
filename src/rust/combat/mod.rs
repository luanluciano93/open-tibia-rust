//! Shapes and dice of the combat. Maps to C++ `src/creatures/combat/`.
//!
//! What a cast does is in `game/cast.rs`, and each hit in `game/hit.rs`.

pub mod area;
pub mod random;

pub use random::{normal_random, uniform_random};
