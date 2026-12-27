//! Game world representation.
//!
//! Map loading (OTBM format), tiles, houses, towns, pathfinding (A*),
//! and spectator visibility management.
//! Maps to C++ `src/map/`.

pub mod house;
pub mod map;
pub mod pathfinding;
pub mod tile;

pub use house::House;
pub use map::Map;
pub use tile::Tile;
