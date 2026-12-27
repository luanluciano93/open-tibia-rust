//! Open Tibia Rust — Open Tibia Server engine library.
//!
//! This crate contains all game server logic, organized into modules
//! that map to the original C++ Canary server architecture.

pub mod combat;
pub mod config;
pub mod creatures;
pub mod crypto;
pub mod database;
pub mod enums;
pub mod game;
pub mod io;
pub mod items;
pub mod lua;
pub mod metrics;
pub mod network;
pub mod protobuf;
pub mod server;
pub mod utils;
pub mod world;
