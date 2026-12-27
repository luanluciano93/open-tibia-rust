//! test_harness — integration test framework for Canary vs Rust server.
//!
//! Record-then-replay model:
//! 1. `record` mode connects to Canary C++ (the oracle), executes a test case,
//!    captures every S→C packet, and serializes them into a `.golden` file.
//! 2. `replay` mode connects to the Rust server under test, executes the same
//!    test case, and compares every S→C packet against the golden. At the first
//!    byte-level divergence, it aborts and prints a hex dump of both sides.
//!
//! Goldens are committed to git alongside the test cases. CI runs `replay` only
//! (no Canary needed), making it cheap to gate every PR on behavior preservation.

pub mod action;
pub mod connection;
pub mod crypto;
pub mod diff;
pub mod golden;
pub mod network;
