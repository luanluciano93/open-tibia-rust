//! Database layer (async MySQL via sqlx).
//!
//! Connection pool, models, and queries.
//! Maps to C++ `src/database/`.

pub mod connection;
pub mod models;
pub mod queries;
pub mod retry;

pub use connection::{init_pool, DB_POOL};
pub use retry::{with_deadlock_retry, with_deadlock_retry_anyhow};
