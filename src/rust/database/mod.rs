//! Database layer (async MySQL via sqlx).
//!
//! Connection pool, models, and queries.
//! Maps to C++ `src/database/`.

pub mod appearance;
pub mod bans;
pub mod connection;
pub mod guilds;
pub mod deaths;
pub mod highscores;
pub mod maintenance;
pub mod migrations;
pub mod models;
pub mod progress;
pub mod queries;
pub mod retry;
pub mod socials;
#[cfg(test)]
mod schema_tests;
pub mod task_board;
pub mod worlds;

pub use connection::{init_pool, DB_POOL};
pub use retry::{with_deadlock_retry, with_deadlock_retry_anyhow};
