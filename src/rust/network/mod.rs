//! Network message types.
//!
//! `NetworkMessage` for reading incoming packets and `OutputMessage` for
//! writing outgoing packets. Binary format with little-endian encoding.
//! Maps to C++ `src/server/network/message/`.

pub mod message;
pub mod output;

pub use message::NetworkMessage;
pub use output::OutputMessage;
