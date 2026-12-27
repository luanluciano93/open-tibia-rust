//! Network message for reading incoming packets.
//!
//! Binary format with little-endian encoding.
//! Maps to C++ `src/server/network/message/networkmessage.hpp`.

use crate::utils::constants::NETWORKMESSAGE_MAXSIZE;
use crate::utils::definitions::Position;
use anyhow::{bail, Result};

// ── CP-1252 (Windows-1252 / Tibia client) codec helpers ──────────────────
//
// The Tibia client encodes/decodes strings as CP-1252 (a superset of Latin-1).
// CP-1252 differs from ISO-8859-1 only in the 0x80..=0x9F range. Codepoints
// in 0x00..=0x7F and 0xA0..=0xFF map identically to Unicode. The 0x80..=0x9F
// range maps to a small set of typographic characters (Euro, smart quotes,
// dashes, etc.).
//
// These helpers convert between Rust UTF-8 strings and on-the-wire CP-1252
// bytes. Characters not representable in CP-1252 are replaced by '?' (0x3F).

/// Map CP-1252 0x80..=0x9F bytes to their Unicode codepoints.
/// Bytes 0x81, 0x8D, 0x8F, 0x90, 0x9D are unmapped in the standard and
/// pass through as the same numeric codepoint (typical Windows behavior).
const CP1252_HIGH: [char; 32] = [
    '\u{20AC}', '\u{0081}', '\u{201A}', '\u{0192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}',
    '\u{02C6}', '\u{2030}', '\u{0160}', '\u{2039}', '\u{0152}', '\u{008D}', '\u{017D}', '\u{008F}',
    '\u{0090}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}', '\u{2014}',
    '\u{02DC}', '\u{2122}', '\u{0161}', '\u{203A}', '\u{0153}', '\u{009D}', '\u{017E}', '\u{0178}',
];

/// Decode a CP-1252-encoded byte slice into a Rust UTF-8 String.
/// Always succeeds — every byte has a defined Unicode codepoint.
pub fn decode_cp1252(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len());
    for &b in bytes {
        let c = match b {
            0x00..=0x7F => b as char,
            0x80..=0x9F => CP1252_HIGH[(b - 0x80) as usize],
            0xA0..=0xFF => b as char, // ISO-8859-1 identity in this range
        };
        s.push(c);
    }
    s
}

/// Encode a Rust UTF-8 string as CP-1252 bytes.
/// Codepoints not representable in CP-1252 become '?' (0x3F).
pub fn encode_cp1252(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len());
    for c in s.chars() {
        let code = c as u32;
        let byte: u8 = match code {
            0x00..=0x7F => code as u8,
            0xA0..=0xFF => code as u8,
            // Map back well-known CP-1252 high-range glyphs.
            0x20AC => 0x80, // Euro
            0x201A => 0x82,
            0x0192 => 0x83,
            0x201E => 0x84,
            0x2026 => 0x85,
            0x2020 => 0x86,
            0x2021 => 0x87,
            0x02C6 => 0x88,
            0x2030 => 0x89,
            0x0160 => 0x8A,
            0x2039 => 0x8B,
            0x0152 => 0x8C,
            0x017D => 0x8E,
            0x2018 => 0x91,
            0x2019 => 0x92,
            0x201C => 0x93,
            0x201D => 0x94,
            0x2022 => 0x95,
            0x2013 => 0x96,
            0x2014 => 0x97,
            0x02DC => 0x98,
            0x2122 => 0x99,
            0x0161 => 0x9A,
            0x203A => 0x9B,
            0x0153 => 0x9C,
            0x017E => 0x9E,
            0x0178 => 0x9F,
            // Pass-through for the few unassigned CP-1252 slots that map
            // to identity Unicode (0x81, 0x8D, 0x8F, 0x90, 0x9D).
            0x0081 => 0x81,
            0x008D => 0x8D,
            0x008F => 0x8F,
            0x0090 => 0x90,
            0x009D => 0x9D,
            _ => b'?', // unrepresentable
        };
        out.push(byte);
    }
    out
}

/// Incoming network message (read-only buffer).
pub struct NetworkMessage {
    buffer: Vec<u8>,
    position: usize,
    length: usize,
}

impl NetworkMessage {
    /// Create from raw bytes.
    pub fn from_bytes(data: Vec<u8>) -> Self {
        let length = data.len();
        Self {
            buffer: data,
            position: 0,
            length,
        }
    }

    /// Create empty message with pre-allocated capacity.
    pub fn new() -> Self {
        Self {
            buffer: vec![0u8; NETWORKMESSAGE_MAXSIZE],
            position: 0,
            length: 0,
        }
    }

    /// Remaining bytes available to read.
    pub fn remaining(&self) -> usize {
        self.length.saturating_sub(self.position)
    }

    /// Current read position.
    pub fn position(&self) -> usize {
        self.position
    }

    /// Total length of data.
    pub fn length(&self) -> usize {
        self.length
    }

    /// Set length (after receiving raw data).
    pub fn set_length(&mut self, len: usize) {
        self.length = len;
    }

    /// Reset read position.
    pub fn reset(&mut self) {
        self.position = 0;
    }

    /// Skip N bytes. Returns an error if the resulting position would land
    /// past the end of valid data (defense against malformed packets).
    pub fn skip(&mut self, n: usize) -> Result<()> {
        match self.position.checked_add(n) {
            Some(p) if p <= self.length => {
                self.position = p;
                Ok(())
            }
            _ => bail!(
                "NetworkMessage: skip past end (pos={}, n={}, length={})",
                self.position,
                n,
                self.length
            ),
        }
    }

    /// Get a mutable reference to the internal buffer.
    pub fn buffer_mut(&mut self) -> &mut Vec<u8> {
        &mut self.buffer
    }

    /// Get a reference to the internal buffer.
    pub fn buffer(&self) -> &[u8] {
        &self.buffer[..self.length]
    }

    /// Get a mutable slice for the payload area.
    pub fn payload_mut(&mut self) -> &mut [u8] {
        &mut self.buffer[..self.length]
    }

    // ── Read primitives ─────────────────────────────────────────────

    pub fn read_u8(&mut self) -> Result<u8> {
        if self.position >= self.length {
            bail!("NetworkMessage: read_u8 past end");
        }
        let val = self.buffer[self.position];
        self.position += 1;
        Ok(val)
    }

    pub fn read_u16(&mut self) -> Result<u16> {
        if self.position + 2 > self.length {
            bail!("NetworkMessage: read_u16 past end");
        }
        let val = u16::from_le_bytes([self.buffer[self.position], self.buffer[self.position + 1]]);
        self.position += 2;
        Ok(val)
    }

    pub fn read_u32(&mut self) -> Result<u32> {
        if self.position + 4 > self.length {
            bail!("NetworkMessage: read_u32 past end");
        }
        let val = u32::from_le_bytes([
            self.buffer[self.position],
            self.buffer[self.position + 1],
            self.buffer[self.position + 2],
            self.buffer[self.position + 3],
        ]);
        self.position += 4;
        Ok(val)
    }

    pub fn read_u64(&mut self) -> Result<u64> {
        if self.position + 8 > self.length {
            bail!("NetworkMessage: read_u64 past end");
        }
        let val = u64::from_le_bytes([
            self.buffer[self.position],
            self.buffer[self.position + 1],
            self.buffer[self.position + 2],
            self.buffer[self.position + 3],
            self.buffer[self.position + 4],
            self.buffer[self.position + 5],
            self.buffer[self.position + 6],
            self.buffer[self.position + 7],
        ]);
        self.position += 8;
        Ok(val)
    }

    /// Read a length-prefixed string. Bytes are interpreted as CP-1252
    /// (the encoding the Tibia client uses on the wire) and converted to a
    /// Rust UTF-8 String.
    pub fn read_string(&mut self) -> Result<String> {
        let len = self.read_u16()? as usize;
        if self.position + len > self.length {
            bail!("NetworkMessage: read_string past end (len={})", len);
        }
        let bytes = &self.buffer[self.position..self.position + len];
        // The Tibia client encodes strings as Windows-1252 (CP-1252).
        // Mapping any byte to a UTF-8 string preserves all characters
        // (no replacement chars). 0x00-0x7F is ASCII identical, 0xA0-0xFF
        // matches ISO-8859-1 / Unicode codepoints, and 0x80-0x9F maps via
        // the CP-1252 table.
        let s = decode_cp1252(bytes);
        self.position += len;
        Ok(s)
    }

    pub fn read_bytes(&mut self, len: usize) -> Result<Vec<u8>> {
        if self.position + len > self.length {
            bail!("NetworkMessage: read_bytes past end (len={})", len);
        }
        let data = self.buffer[self.position..self.position + len].to_vec();
        self.position += len;
        Ok(data)
    }

    pub fn read_position(&mut self) -> Result<Position> {
        let x = self.read_u16()?;
        let y = self.read_u16()?;
        let z = self.read_u8()?;
        // Tibia maps are limited to 16 floors (z ∈ [0, 15]). A value > 15
        // is malformed and would otherwise be silently accepted. Mirrors
        // C++ Canary `MAP_MAX_LAYERS = 16` constraint at the protocol layer.
        if z > 15 {
            bail!("NetworkMessage: read_position invalid z={} (max 15)", z);
        }
        Ok(Position::new(x, y, z))
    }

    /// Read a double encoded as `precision: u8 + scaled: u32 LE`.
    /// Decoding: `value = (scaled - 0x7FFFFFFF) / 10^precision`.
    /// Maps to C++ `NetworkMessage::getDouble`.
    pub fn read_double(&mut self) -> Result<f64> {
        let precision = self.read_u8()?;
        let scaled = self.read_u32()?;
        let raw = scaled as i64 - 0x7FFF_FFFF_i64;
        let divisor = 10f64.powi(precision as i32);
        Ok(raw as f64 / divisor)
    }
}

impl Default for NetworkMessage {
    fn default() -> Self {
        Self::new()
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_read_primitives() {
        let data = vec![
            0x42, // u8 = 0x42
            0x34, 0x12, // u16 = 0x1234
            0x78, 0x56, 0x34, 0x12, // u32 = 0x12345678
        ];
        let mut msg = NetworkMessage::from_bytes(data);
        assert_eq!(msg.read_u8().unwrap(), 0x42);
        assert_eq!(msg.read_u16().unwrap(), 0x1234);
        assert_eq!(msg.read_u32().unwrap(), 0x12345678);
    }

    #[test]
    fn test_read_string() {
        let mut data = vec![0x05, 0x00]; // length = 5
        data.extend_from_slice(b"Hello");
        let mut msg = NetworkMessage::from_bytes(data);
        assert_eq!(msg.read_string().unwrap(), "Hello");
    }

    #[test]
    fn test_read_position() {
        let data = vec![
            0x64, 0x00, // x = 100
            0xC8, 0x00, // y = 200
            0x07, // z = 7
        ];
        let mut msg = NetworkMessage::from_bytes(data);
        let pos = msg.read_position().unwrap();
        assert_eq!(pos, Position::new(100, 200, 7));
    }

    #[test]
    fn test_read_past_end_fails() {
        let msg_data = vec![0x01];
        let mut msg = NetworkMessage::from_bytes(msg_data);
        assert!(msg.read_u8().is_ok());
        assert!(msg.read_u8().is_err());
    }

    // ── Fase 4 (sessao 34b): bateria adicional de leitura ──

    #[test]
    fn test_read_u8_advances_position() {
        let mut msg = NetworkMessage::from_bytes(vec![0xAA, 0xBB]);
        assert_eq!(msg.position(), 0);
        let _ = msg.read_u8().unwrap();
        assert_eq!(msg.position(), 1);
        let _ = msg.read_u8().unwrap();
        assert_eq!(msg.position(), 2);
    }

    #[test]
    fn test_read_u16_little_endian() {
        let mut msg = NetworkMessage::from_bytes(vec![0xFE, 0xCA]);
        assert_eq!(msg.read_u16().unwrap(), 0xCAFE);
    }

    #[test]
    fn test_read_u32_little_endian() {
        let mut msg = NetworkMessage::from_bytes(vec![0xEF, 0xBE, 0xAD, 0xDE]);
        assert_eq!(msg.read_u32().unwrap(), 0xDEADBEEF);
    }

    #[test]
    fn test_read_u64_little_endian() {
        let mut msg = NetworkMessage::from_bytes(vec![0x08, 0x07, 0x06, 0x05, 0x04, 0x03, 0x02, 0x01]);
        assert_eq!(msg.read_u64().unwrap(), 0x0102030405060708);
    }

    #[test]
    fn test_read_u32_max() {
        let mut msg = NetworkMessage::from_bytes(vec![0xFF, 0xFF, 0xFF, 0xFF]);
        assert_eq!(msg.read_u32().unwrap(), u32::MAX);
    }

    #[test]
    fn test_remaining_decreases_on_read() {
        let mut msg = NetworkMessage::from_bytes(vec![0x01, 0x02, 0x03, 0x04]);
        assert_eq!(msg.remaining(), 4);
        let _ = msg.read_u8().unwrap();
        assert_eq!(msg.remaining(), 3);
        let _ = msg.read_u16().unwrap();
        assert_eq!(msg.remaining(), 1);
    }

    #[test]
    fn test_skip_advances_position() {
        let mut msg = NetworkMessage::from_bytes(vec![0xAA, 0xBB, 0xCC, 0xDD]);
        msg.skip(2).unwrap();
        assert_eq!(msg.position(), 2);
        assert_eq!(msg.read_u8().unwrap(), 0xCC);
    }

    #[test]
    fn test_reset_returns_to_zero() {
        let mut msg = NetworkMessage::from_bytes(vec![0x01, 0x02, 0x03]);
        let _ = msg.read_u16().unwrap();
        assert_eq!(msg.position(), 2);
        msg.reset();
        assert_eq!(msg.position(), 0);
        assert_eq!(msg.read_u8().unwrap(), 0x01);
    }

    #[test]
    fn test_read_string_empty() {
        // length = 0
        let mut msg = NetworkMessage::from_bytes(vec![0x00, 0x00]);
        assert_eq!(msg.read_string().unwrap(), "");
    }

    #[test]
    fn test_read_string_past_end_fails() {
        // length = 10 mas so 5 bytes disponiveis
        let mut data = vec![0x0A, 0x00];
        data.extend_from_slice(b"Hello");
        let mut msg = NetworkMessage::from_bytes(data);
        assert!(msg.read_string().is_err());
    }

    #[test]
    fn test_read_bytes_exact() {
        let mut msg = NetworkMessage::from_bytes(vec![0xAA, 0xBB, 0xCC, 0xDD]);
        let chunk = msg.read_bytes(3).unwrap();
        assert_eq!(chunk, vec![0xAA, 0xBB, 0xCC]);
        assert_eq!(msg.position(), 3);
    }

    #[test]
    fn test_read_bytes_past_end_fails() {
        let mut msg = NetworkMessage::from_bytes(vec![0x01, 0x02]);
        assert!(msg.read_bytes(5).is_err());
    }

    #[test]
    fn test_read_u16_past_end_fails() {
        let mut msg = NetworkMessage::from_bytes(vec![0x01]);
        assert!(msg.read_u16().is_err());
    }

    #[test]
    fn test_read_u32_past_end_fails() {
        let mut msg = NetworkMessage::from_bytes(vec![0x01, 0x02, 0x03]);
        assert!(msg.read_u32().is_err());
    }

    #[test]
    fn test_read_u64_past_end_fails() {
        let mut msg = NetworkMessage::from_bytes(vec![0; 7]);
        assert!(msg.read_u64().is_err());
    }

    #[test]
    fn test_read_position_layout() {
        let mut msg = NetworkMessage::from_bytes(vec![0xBB, 0xAA, 0xDD, 0xCC, 0x07]);
        let pos = msg.read_position().unwrap();
        assert_eq!(pos, Position::new(0xAABB, 0xCCDD, 0x07));
    }

    #[test]
    fn test_remaining_at_end_is_zero() {
        let mut msg = NetworkMessage::from_bytes(vec![0x01]);
        let _ = msg.read_u8().unwrap();
        assert_eq!(msg.remaining(), 0);
    }

    #[test]
    fn test_set_length_truncates_view() {
        let mut msg = NetworkMessage::from_bytes(vec![0x01, 0x02, 0x03, 0x04]);
        msg.set_length(2);
        assert_eq!(msg.remaining(), 2);
        assert!(msg.read_u32().is_err());
    }

    // ════════════════════════════════════════════════════════════════════════
    // Property-based tests (Fase 8a — sessao 35a)
    // ════════════════════════════════════════════════════════════════════════

    use proptest::prelude::*;

    proptest! {
        #![proptest_config(ProptestConfig {
            cases: 256,
            max_shrink_iters: 64,
            .. ProptestConfig::default()
        })]

        /// Property: NetworkMessage::read_* nunca panica para qualquer
        /// sequencia de operacoes em qualquer buffer.
        #[test]
        fn prop_network_message_reads_never_panic(
            data in proptest::collection::vec(any::<u8>(), 0..512),
            ops in proptest::collection::vec(0u8..7, 1..64),
        ) {
            let mut msg = NetworkMessage::from_bytes(data);
            for op in ops {
                match op {
                    0 => { let _ = msg.read_u8(); }
                    1 => { let _ = msg.read_u16(); }
                    2 => { let _ = msg.read_u32(); }
                    3 => { let _ = msg.read_u64(); }
                    4 => { let _ = msg.read_string(); }
                    5 => { let _ = msg.read_position(); }
                    _ => { let _ = msg.read_bytes(8); }
                }
            }
        }

        /// Property: read_string nunca aceita length > buffer remaining.
        /// Para qualquer length declarado e qualquer payload, o resultado
        /// deve ser Err se length > bytes disponiveis.
        #[test]
        fn prop_network_message_read_string_bounded(
            len in any::<u16>(),
            payload in proptest::collection::vec(any::<u8>(), 0..256),
        ) {
            let mut buf = Vec::with_capacity(2 + payload.len());
            buf.extend_from_slice(&len.to_le_bytes());
            buf.extend_from_slice(&payload);
            let mut msg = NetworkMessage::from_bytes(buf);
            let result = msg.read_string();
            if (len as usize) > payload.len() {
                prop_assert!(result.is_err(),
                    "len={} > payload={} deve falhar", len, payload.len());
            } else {
                prop_assert!(result.is_ok(),
                    "len={} <= payload={} deve passar", len, payload.len());
            }
        }
    }

    // ════════════════════════════════════════════════════════════════════════
    // Fase 9k — extended NetworkMessage tests
    // ════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_new_message_starts_empty() {
        let msg = NetworkMessage::new();
        assert_eq!(msg.position(), 0);
        assert_eq!(msg.length(), 0);
        assert_eq!(msg.remaining(), 0);
    }

    #[test]
    fn test_default_constructor_equivalent_to_new() {
        let m1 = NetworkMessage::new();
        let m2 = NetworkMessage::default();
        assert_eq!(m1.length(), m2.length());
        assert_eq!(m1.position(), m2.position());
    }

    #[test]
    fn test_from_bytes_preserves_length() {
        let data = vec![1, 2, 3, 4, 5];
        let msg = NetworkMessage::from_bytes(data);
        assert_eq!(msg.length(), 5);
        assert_eq!(msg.remaining(), 5);
    }

    #[test]
    fn test_from_bytes_empty_input() {
        let msg = NetworkMessage::from_bytes(vec![]);
        assert_eq!(msg.length(), 0);
        assert_eq!(msg.remaining(), 0);
    }

    #[test]
    fn test_buffer_returns_data_slice() {
        let data = vec![0xAA, 0xBB, 0xCC];
        let msg = NetworkMessage::from_bytes(data);
        assert_eq!(msg.buffer(), &[0xAA, 0xBB, 0xCC]);
    }

    #[test]
    fn test_set_length_grows_view() {
        // from_bytes sets length to data.len(); shrinking and re-growing should work.
        let mut msg = NetworkMessage::from_bytes(vec![1, 2, 3, 4]);
        msg.set_length(2);
        assert_eq!(msg.remaining(), 2);
        msg.set_length(4);
        assert_eq!(msg.remaining(), 4);
    }

    #[test]
    fn test_skip_zero_no_op() {
        let mut msg = NetworkMessage::from_bytes(vec![0xAA]);
        msg.skip(0).unwrap();
        assert_eq!(msg.position(), 0);
        assert_eq!(msg.read_u8().unwrap(), 0xAA);
    }

    #[test]
    fn test_read_u8_zero() {
        let mut msg = NetworkMessage::from_bytes(vec![0x00]);
        assert_eq!(msg.read_u8().unwrap(), 0);
    }

    #[test]
    fn test_read_u8_max() {
        let mut msg = NetworkMessage::from_bytes(vec![0xFF]);
        assert_eq!(msg.read_u8().unwrap(), 0xFF);
    }

    #[test]
    fn test_read_u16_min_max() {
        let mut msg = NetworkMessage::from_bytes(vec![0, 0, 0xFF, 0xFF]);
        assert_eq!(msg.read_u16().unwrap(), 0);
        assert_eq!(msg.read_u16().unwrap(), u16::MAX);
    }

    #[test]
    fn test_read_u64_zero_and_max() {
        let mut data = vec![0u8; 8];
        data.extend_from_slice(&[0xFF; 8]);
        let mut msg = NetworkMessage::from_bytes(data);
        assert_eq!(msg.read_u64().unwrap(), 0);
        assert_eq!(msg.read_u64().unwrap(), u64::MAX);
    }

    #[test]
    fn test_read_bytes_zero_length() {
        let mut msg = NetworkMessage::from_bytes(vec![0xAA, 0xBB]);
        let chunk = msg.read_bytes(0).unwrap();
        assert!(chunk.is_empty());
        assert_eq!(msg.position(), 0);
    }

    #[test]
    fn test_read_bytes_full_buffer() {
        let mut msg = NetworkMessage::from_bytes(vec![1, 2, 3]);
        let chunk = msg.read_bytes(3).unwrap();
        assert_eq!(chunk, vec![1, 2, 3]);
        assert_eq!(msg.remaining(), 0);
    }

    #[test]
    fn test_read_string_cp1252_high_bytes() {
        // length=2, two CP-1252 bytes that are NOT valid UTF-8 standalone.
        // 0xFF in CP-1252 = ÿ (U+00FF), 0xFE = þ (U+00FE). With the lossless
        // CP-1252 decoder, these survive the roundtrip without replacement.
        let mut data = vec![0x02, 0x00];
        data.extend_from_slice(&[0xFF, 0xFE]);
        let mut msg = NetworkMessage::from_bytes(data);
        let s = msg.read_string().unwrap();
        assert_eq!(s, "ÿþ");
        // No replacement chars introduced.
        assert!(!s.contains('\u{FFFD}'));
    }

    #[test]
    fn test_read_string_cp1252_portuguese_chars() {
        // Common Portuguese diacritics that the Tibia client sends raw
        // (CP-1252): ç=0xE7, ã=0xE3, é=0xE9, á=0xE1, õ=0xF5.
        // Player name "ação" is a typical case.
        let payload = [0xE7, 0xE3, 0xE9, 0xE1, 0xF5];
        let mut data = vec![payload.len() as u8, 0x00];
        data.extend_from_slice(&payload);
        let mut msg = NetworkMessage::from_bytes(data);
        let s = msg.read_string().unwrap();
        assert_eq!(s, "çãéáõ");
    }

    #[test]
    fn test_read_string_cp1252_high_punct_block() {
        // Smart quotes and bullet from the 0x80-0x9F block.
        // 0x91='  0x92='  0x95=•  0x80=€
        let payload = [0x91, 0x92, 0x95, 0x80];
        let mut data = vec![payload.len() as u8, 0x00];
        data.extend_from_slice(&payload);
        let mut msg = NetworkMessage::from_bytes(data);
        let s = msg.read_string().unwrap();
        assert_eq!(s, "\u{2018}\u{2019}\u{2022}\u{20AC}");
    }

    #[test]
    fn test_cp1252_roundtrip_ascii() {
        let s = "Hello, World!";
        assert_eq!(decode_cp1252(s.as_bytes()), s);
        assert_eq!(encode_cp1252(s), s.as_bytes());
    }

    #[test]
    fn test_cp1252_roundtrip_high_bytes() {
        // Round-trip every byte 0x80..=0xFF through decode→encode.
        // Unassigned slots (0x81, 0x8D, 0x8F, 0x90, 0x9D) pass through as
        // U+0081/U+008D/U+008F/U+0090/U+009D and round-trip to themselves
        // (matching Windows CP-1252 behavior); they do NOT become '?'.
        let bytes: Vec<u8> = (0x80..=0xFFu8).collect();
        let s = decode_cp1252(&bytes);
        let back = encode_cp1252(&s);
        for (orig, round) in bytes.iter().zip(back.iter()) {
            assert_eq!(orig, round, "byte 0x{:02X} did not roundtrip", orig);
        }
    }

    #[test]
    fn test_encode_cp1252_unsupported_to_question_mark() {
        // Emoji and CJK fall outside CP-1252; they become '?'.
        assert_eq!(encode_cp1252("a\u{1F600}b"), b"a?b");
        assert_eq!(encode_cp1252("中"), b"?");
    }

    #[test]
    fn test_read_string_with_embedded_zero_byte() {
        let mut data = vec![0x03, 0x00];
        data.extend_from_slice(b"a\0b");
        let mut msg = NetworkMessage::from_bytes(data);
        let s = msg.read_string().unwrap();
        assert_eq!(s, "a\0b");
    }

    #[test]
    fn test_position_zero_pos() {
        let mut msg = NetworkMessage::from_bytes(vec![0, 0, 0, 0, 7]);
        let pos = msg.read_position().unwrap();
        assert_eq!(pos, Position::new(0, 0, 7));
    }

    #[test]
    fn test_position_max_xy() {
        let mut data = Vec::new();
        data.extend_from_slice(&u16::MAX.to_le_bytes());
        data.extend_from_slice(&u16::MAX.to_le_bytes());
        data.push(0);
        let mut msg = NetworkMessage::from_bytes(data);
        let pos = msg.read_position().unwrap();
        assert_eq!(pos.x, u16::MAX);
        assert_eq!(pos.y, u16::MAX);
    }

    #[test]
    fn test_position_partial_buffer_fails() {
        // Only 4 bytes — read_position needs 5.
        let mut msg = NetworkMessage::from_bytes(vec![0, 0, 0, 0]);
        assert!(msg.read_position().is_err());
    }

    #[test]
    fn test_payload_mut_returns_data_slice_only() {
        let mut msg = NetworkMessage::from_bytes(vec![1, 2, 3]);
        let p = msg.payload_mut();
        assert_eq!(p.len(), 3);
    }

    #[test]
    fn test_buffer_mut_returns_full_internal_buffer() {
        let mut msg = NetworkMessage::new();
        let b = msg.buffer_mut();
        assert!(b.len() > 100, "internal buffer should be large");
    }

    #[test]
    fn test_skip_then_read_u8() {
        let mut msg = NetworkMessage::from_bytes(vec![0xAA, 0xBB, 0xCC, 0xDD]);
        msg.skip(3).unwrap();
        assert_eq!(msg.read_u8().unwrap(), 0xDD);
    }

    #[test]
    fn test_read_then_reset_then_read_again() {
        let mut msg = NetworkMessage::from_bytes(vec![0x11, 0x22]);
        assert_eq!(msg.read_u8().unwrap(), 0x11);
        assert_eq!(msg.read_u8().unwrap(), 0x22);
        msg.reset();
        assert_eq!(msg.read_u8().unwrap(), 0x11);
    }

    #[test]
    fn test_remaining_overflow_clamps_zero_after_skip_past() {
        let mut msg = NetworkMessage::from_bytes(vec![0xAA]);
        // skip past end now returns Err and does NOT advance position.
        assert!(msg.skip(100).is_err());
        // remaining is unchanged after a refused skip.
        assert_eq!(msg.remaining(), 1);
    }

    #[test]
    fn test_read_after_skip_past_end_fails() {
        let mut msg = NetworkMessage::from_bytes(vec![0xAA]);
        // skip(10) > remaining(1) — refused, position untouched.
        assert!(msg.skip(10).is_err());
        // The single byte is still readable.
        assert_eq!(msg.read_u8().unwrap(), 0xAA);
    }

    #[test]
    fn test_skip_to_exact_end_succeeds() {
        let mut msg = NetworkMessage::from_bytes(vec![0xAA, 0xBB]);
        msg.skip(2).unwrap();
        assert_eq!(msg.remaining(), 0);
    }

    #[test]
    fn test_skip_one_past_end_fails() {
        let mut msg = NetworkMessage::from_bytes(vec![0xAA, 0xBB]);
        assert!(msg.skip(3).is_err());
    }

    #[test]
    fn test_skip_overflow_checked_add_handled() {
        let mut msg = NetworkMessage::from_bytes(vec![0xAA]);
        // n = usize::MAX would panic on raw addition; checked_add catches it.
        assert!(msg.skip(usize::MAX).is_err());
    }

    #[test]
    fn test_chained_reads_u8_u16_u32_u64() {
        let mut data = Vec::new();
        data.push(0x11);
        data.extend_from_slice(&0x2233u16.to_le_bytes());
        data.extend_from_slice(&0x44556677u32.to_le_bytes());
        data.extend_from_slice(&0x8899AABBCCDDEEFFu64.to_le_bytes());
        let mut msg = NetworkMessage::from_bytes(data);
        assert_eq!(msg.read_u8().unwrap(), 0x11);
        assert_eq!(msg.read_u16().unwrap(), 0x2233);
        assert_eq!(msg.read_u32().unwrap(), 0x44556677);
        assert_eq!(msg.read_u64().unwrap(), 0x8899AABBCCDDEEFF);
    }

    #[test]
    fn test_string_followed_by_int_round_trip_layout() {
        // Format: [u16 len]["hi"][u32 0xDEADBEEF]
        let mut data = vec![0x02, 0x00, b'h', b'i'];
        data.extend_from_slice(&0xDEADBEEFu32.to_le_bytes());
        let mut msg = NetworkMessage::from_bytes(data);
        assert_eq!(msg.read_string().unwrap(), "hi");
        assert_eq!(msg.read_u32().unwrap(), 0xDEADBEEF);
    }

    #[test]
    fn test_set_length_to_zero_disallows_reads() {
        let mut msg = NetworkMessage::from_bytes(vec![1, 2, 3]);
        msg.set_length(0);
        assert_eq!(msg.remaining(), 0);
        assert!(msg.read_u8().is_err());
    }

    #[test]
    fn test_read_u32_value_layout() {
        // 4 bytes 0x01 0x02 0x03 0x04 LE → 0x04030201.
        let mut msg = NetworkMessage::from_bytes(vec![0x01, 0x02, 0x03, 0x04]);
        assert_eq!(msg.read_u32().unwrap(), 0x04030201);
    }

    #[test]
    fn test_read_u64_value_layout() {
        let mut msg = NetworkMessage::from_bytes(vec![1, 2, 3, 4, 5, 6, 7, 8]);
        assert_eq!(msg.read_u64().unwrap(), 0x0807060504030201);
    }

    // ════════════════════════════════════════════════════════════════════════
    // Audit fixes (network audit) — z bounds, read_double, CP-1252 codec
    // ════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_read_position_z_15_is_max_valid() {
        let mut msg = NetworkMessage::from_bytes(vec![0x01, 0x00, 0x02, 0x00, 0x0F]);
        let pos = msg.read_position().unwrap();
        assert_eq!(pos.z, 15);
    }

    #[test]
    fn test_read_position_z_16_is_invalid() {
        // Tibia maps cap at 16 floors (z 0..=15). z=16 must be rejected.
        let mut msg = NetworkMessage::from_bytes(vec![0x01, 0x00, 0x02, 0x00, 0x10]);
        assert!(msg.read_position().is_err());
    }

    #[test]
    fn test_read_position_z_max_byte_is_invalid() {
        let mut msg = NetworkMessage::from_bytes(vec![0x01, 0x00, 0x02, 0x00, 0xFF]);
        assert!(msg.read_position().is_err());
    }

    #[test]
    fn test_read_double_round_trip_precision_2() {
        // [precision=2][scaled=2147483961 = 314 + 0x7FFFFFFF]
        let scaled = 2_147_483_961u32.to_le_bytes();
        let mut data = vec![2u8];
        data.extend_from_slice(&scaled);
        let mut msg = NetworkMessage::from_bytes(data);
        let v = msg.read_double().unwrap();
        assert!((v - 3.14).abs() < 0.01);
    }

    #[test]
    fn test_read_double_zero_value() {
        // value=0 → scaled = 0x7FFFFFFF
        let scaled = 0x7FFF_FFFFu32.to_le_bytes();
        let mut data = vec![3u8];
        data.extend_from_slice(&scaled);
        let mut msg = NetworkMessage::from_bytes(data);
        let v = msg.read_double().unwrap();
        assert_eq!(v, 0.0);
    }

    #[test]
    fn test_read_double_past_end_fails() {
        // Only 4 bytes — read_double needs 5 (1 prec + 4 scaled).
        let mut msg = NetworkMessage::from_bytes(vec![0, 0, 0, 0]);
        assert!(msg.read_double().is_err());
    }

    #[test]
    fn test_read_double_negative_value() {
        // value = -1.0 with precision 2 → scaled = -100 + 0x7FFFFFFF = 0x7FFFFF9B
        let scaled = (0x7FFF_FFFFu32.wrapping_sub(100)).to_le_bytes();
        let mut data = vec![2u8];
        data.extend_from_slice(&scaled);
        let mut msg = NetworkMessage::from_bytes(data);
        let v = msg.read_double().unwrap();
        assert!((v - (-1.0)).abs() < 0.001);
    }

    #[test]
    fn test_read_string_cp1252_decoded() {
        // 0xE7 in CP-1252 = ç. UTF-8 lossy decode would have produced replacement chars.
        let mut data = vec![0x03, 0x00]; // length=3
        data.extend_from_slice(&[0x63, 0xE7, 0x6F]); // c, ç, o → "cço"
        let mut msg = NetworkMessage::from_bytes(data);
        let s = msg.read_string().unwrap();
        assert_eq!(s, "cço");
    }

    #[test]
    fn test_read_string_cp1252_high_range() {
        // 0xC5=Å, 0xDF=ß, 0xC6=Æ
        let mut data = vec![0x03, 0x00];
        data.extend_from_slice(&[0xC5, 0xDF, 0xC6]);
        let mut msg = NetworkMessage::from_bytes(data);
        assert_eq!(msg.read_string().unwrap(), "ÅßÆ");
    }

    #[test]
    fn test_read_string_cp1252_smart_quote() {
        // 0x91 in CP-1252 = U+2018 ('left single quote').
        let mut data = vec![0x01, 0x00, 0x91];
        let mut msg = NetworkMessage::from_bytes(data);
        let s = msg.read_string().unwrap();
        assert_eq!(s, "\u{2018}");
    }

    #[test]
    fn test_decode_cp1252_pure_ascii() {
        let s = decode_cp1252(b"hello");
        assert_eq!(s, "hello");
    }

    #[test]
    fn test_decode_cp1252_full_byte_range_no_panic() {
        let all: Vec<u8> = (0u8..=0xFFu8).collect();
        let s = decode_cp1252(&all);
        // All 256 codepoints map to *something*; the result has 256 chars.
        assert_eq!(s.chars().count(), 256);
    }

    #[test]
    fn test_encode_cp1252_round_trip_lossless_byte_range() {
        // For any byte b, decode→encode must yield b again.
        for b in 0u8..=0xFFu8 {
            let s = decode_cp1252(&[b]);
            let back = encode_cp1252(&s);
            assert_eq!(back, vec![b], "round-trip failed at byte 0x{:02X}", b);
        }
    }

    #[test]
    fn test_encode_cp1252_unrepresentable_becomes_question_mark() {
        // Emoji 😀 (U+1F600) has no CP-1252 mapping.
        let bytes = encode_cp1252("a😀b");
        assert_eq!(bytes, vec![b'a', b'?', b'b']);
    }
}
