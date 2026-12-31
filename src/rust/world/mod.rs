//! Game world representation.
//!
//! Map loading (OTBM format), tiles, houses, towns, pathfinding (A*),
//! and spectator visibility management.
//! Maps to C++ `src/map/`.

pub mod ground_items;
pub mod house;
pub mod map;
pub mod pathfinding;
pub mod tile;
mod tile_store;

pub use house::House;
pub use map::Map;
pub use tile::Tile;
