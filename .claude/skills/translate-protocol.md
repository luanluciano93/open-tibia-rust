---
name: translate-protocol
description: Translate a C++ protocol handler to Rust with tokio, preserving exact binary protocol compatibility
user_invocable: true
---

# Translate Protocol Handler to Rust

## Instructions

When translating protocol code from C++ to Rust:

### 1. Read the source
- Read the C++ protocol file (e.g., `src/server/network/protocol/protocolgame.cpp`)
- Read `docs/protocol.md` for the full protocol specification
- Read the NetworkMessage class for read/write primitives

### 2. Message reading (NetworkMessage → Rust)

**C++ → Rust mapping:**
```
msg.getByte()          → msg.read_u8()
msg.get<uint16_t>()    → msg.read_u16_le()
msg.get<uint32_t>()    → msg.read_u32_le()
msg.get<uint64_t>()    → msg.read_u64_le()
msg.getString()        → msg.read_string()
msg.getPosition()      → msg.read_position()  // x: u16, y: u16, z: u8
msg.getDouble()        → msg.read_f64_le()
```

### 3. Message writing (OutputMessage → Rust)

**C++ → Rust mapping:**
```
msg.addByte(v)         → msg.write_u8(v)
msg.add<uint16_t>(v)   → msg.write_u16_le(v)
msg.add<uint32_t>(v)   → msg.write_u32_le(v)
msg.add<uint64_t>(v)   → msg.write_u64_le(v)
msg.addString(s)       → msg.write_string(s)  // u16 len + bytes
msg.addPosition(p)     → msg.write_position(p) // u16 x + u16 y + u8 z
msg.addDouble(v)       → msg.write_f64_le(v)
```

### 4. Packet parsing pattern
```rust
async fn parse_packet(&mut self, opcode: u8, msg: &mut NetworkMessage) -> Result<()> {
    match opcode {
        0x14 => self.handle_logout().await,
        0x1E => self.handle_ping().await,
        0x64 => self.handle_auto_walk(msg).await,
        0x65 => self.handle_move(Direction::North).await,
        // ... all opcodes from docs/protocol.md
        _ => {
            tracing::warn!("Unknown opcode: {:#04x}", opcode);
            Ok(())
        }
    }
}
```

### 5. Critical: byte-exact compatibility
- All integers are little-endian
- Strings are prefixed with u16 length
- Position is (u16 x, u16 y, u8 z)
- XTEA block alignment must be 8-byte
- Checksum calculation must match exactly (Adler32 or sequence)
- Compression: raw deflate with window bits -15

### 6. XTEA implementation
- Copy the exact algorithm from docs/protocol.md
- Delta constant: 0x61C88647
- 32 rounds per 8-byte block
- Test with known plaintext/ciphertext pairs from C++ server

### 7. Use tokio for async I/O
```rust
use tokio::net::TcpStream;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

async fn read_message(stream: &mut TcpStream) -> Result<NetworkMessage> {
    let mut header = [0u8; 2];
    stream.read_exact(&mut header).await?;
    let len = u16::from_le_bytes(header) as usize;
    let mut body = vec![0u8; len];
    stream.read_exact(&mut body).await?;
    Ok(NetworkMessage::from(body))
}
```

### 8. Verify
- Connect with OTClient and verify login flow works
- Check that packet captures match between C++ and Rust servers
- Test XTEA encrypt → decrypt round-trip
