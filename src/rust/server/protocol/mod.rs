//! Protocol implementations.
//!
//! Three protocols: Login (0x01), Game (0x00), Status (0xFF).
//! Handles XTEA encryption, checksums, and compression.
//! Maps to C++ `src/server/network/protocol/`.
//!
//! Structure follows Canary C++ convention:
//! - game.rs          → Login handler (ProtocolGame::onRecvFirstMessage)
//! - protocolgame/    → Game protocol (parse, send, opcodes)
//!   - opcodes.rs     → C2S (ClientOpcodes) e S2C (ServerOpcodes) enums
//!   - parse.rs       → C→S packet parsing (ProtocolGame::parsePacket)
//!   - send.rs        → S→C packet sending (ProtocolGame::send*)
//! - game_loop.rs     → Packet dispatch loop
//! - login.rs         → HTTP login protocol
//! - status.rs        → Status protocol

pub mod character_load;
pub mod game;
pub mod game_loop;
pub mod login;
pub mod protocolgame;
pub mod status;

// Re-exports para compatibilidade — codigo existente usa estes paths
pub use game::{parse_packet, GamePacket};
pub use protocolgame::opcodes::{ClientOpcodes, ServerOpcodes};
pub use protocolgame::parse::parse_packet as parse_game_packet;
