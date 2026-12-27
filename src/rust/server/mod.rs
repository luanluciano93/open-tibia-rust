//! Network server and connection management.
//!
//! TCP listener (tokio), per-client connections, and protocol dispatch.
//! Maps to C++ `src/server/`.

pub mod connection;
pub mod protocol;
pub mod tcp_listener;
