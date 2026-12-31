//! Output message for writing outgoing packets.
//!
//! Maps to C++ `src/server/network/message/outputmessage.hpp`.

use crate::network::message::encode_cp1252;
use crate::utils::constants::{INITIAL_BUFFER_POSITION, MAX_BODY_LENGTH, NETWORKMESSAGE_MAXSIZE};
use crate::utils::definitions::Position;

/// Outgoing network message (write buffer).
/// Holds up to 65500 bytes, as in Crystal, and grows as needed: most messages
/// are small. Writes beyond the limit are dropped and set the overflow flag.
pub struct OutputMessage {
    buffer: Vec<u8>,
    position: usize,
    header_position: usize,
    overflow: bool,
    /// What each written field is and which line wrote it, for the test harness.
    #[cfg(feature = "packet-trace")]
    fields: Vec<TracedField>,
}

/// Offset, size, kind (`n` number, `s` string, `b` bytes) and source line.
#[cfg(feature = "packet-trace")]
type TracedField = (usize, usize, char, &'static std::panic::Location<'static>);

/// Packets written before their turn comes, to be appended to another message.
#[derive(Debug, Clone, Default)]
pub struct RawPacket {
    bytes: Vec<u8>,
    #[cfg(feature = "packet-trace")]
    fields: Vec<TracedField>,
}

impl std::ops::Deref for RawPacket {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        &self.bytes
    }
}

impl From<Vec<u8>> for RawPacket {
    #[cfg_attr(feature = "packet-trace", track_caller)]
    fn from(bytes: Vec<u8>) -> Self {
        Self {
            #[cfg(feature = "packet-trace")]
            fields: vec![(0, bytes.len(), 'b', std::panic::Location::caller())],
            bytes,
        }
    }
}

/// Size of the buffer of a new message.
const FIRST_SIZE: usize = 256;

impl OutputMessage {
    pub fn new() -> Self {
        let buffer = vec![0u8; FIRST_SIZE];
        Self {
            buffer,
            position: INITIAL_BUFFER_POSITION,
            header_position: INITIAL_BUFFER_POSITION,
            overflow: false,
            #[cfg(feature = "packet-trace")]
            fields: Vec::new(),
        }
    }

    /// Returns true if any write was dropped due to buffer full.
    pub fn has_overflow(&self) -> bool {
        self.overflow
    }

    /// Current write position (= payload length so far).
    pub fn length(&self) -> usize {
        self.position - self.header_position
    }

    /// Total bytes written including header area.
    pub fn position(&self) -> usize {
        self.position
    }

    /// Reset to initial state. Clears the overflow flag so the message can
    /// be safely returned to a pool and re-used.
    pub fn reset(&mut self) {
        self.position = INITIAL_BUFFER_POSITION;
        self.header_position = INITIAL_BUFFER_POSITION;
        self.overflow = false;
        #[cfg(feature = "packet-trace")]
        self.fields.clear();
    }

    /// Appends the message to the trace of the client connected from `port`.
    /// The test harness reads it from `PACKET_TRACE_DIR`.
    #[cfg(feature = "packet-trace")]
    pub fn write_trace(&self, port: u16) {
        use std::io::Write;
        let Some(directory) = std::env::var_os("PACKET_TRACE_DIR") else {
            return;
        };
        let bytes: String = self.as_bytes().iter().map(|byte| format!("{byte:02x}")).collect();
        let fields: Vec<_> = self
            .fields
            .iter()
            .map(|&(start, size, kind, place)| {
                (start - self.header_position, size, kind, place.line(), place.file())
            })
            .collect();
        let line = serde_json::json!({ "h": bytes, "f": fields });
        let file = std::path::Path::new(&directory).join(format!("{port}.jsonl"));
        let written = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(file)
            .and_then(|mut file| writeln!(file, "{line}"));
        if let Err(error) = written {
            tracing::error!("packet trace: {error}");
        }
    }

    /// Get the complete message as bytes (header + payload).
    pub fn as_bytes(&self) -> &[u8] {
        &self.buffer[self.header_position..self.position]
    }

    /// Get the buffer slice from a given start to current position.
    pub fn slice_from(&self, start: usize) -> &[u8] {
        &self.buffer[start..self.position]
    }

    /// Write header bytes before the payload (for length prefix, checksum).
    pub fn write_header_u16(&mut self, value: u16) {
        if self.header_position >= 2 {
            self.header_position -= 2;
            let bytes = value.to_le_bytes();
            self.buffer[self.header_position] = bytes[0];
            self.buffer[self.header_position + 1] = bytes[1];
        }
    }

    pub fn write_header_u32(&mut self, value: u32) {
        if self.header_position >= 4 {
            self.header_position -= 4;
            let bytes = value.to_le_bytes();
            self.buffer[self.header_position..self.header_position + 4].copy_from_slice(&bytes);
        }
    }

    /// Check if there's room to write N more bytes.
    pub fn can_write(&self, n: usize) -> bool {
        self.position + n <= NETWORKMESSAGE_MAXSIZE
    }

    /// Bytes that can still be written.
    pub fn space_left(&self) -> usize {
        NETWORKMESSAGE_MAXSIZE.saturating_sub(self.position)
    }

    /// Make room for `n` more bytes; past the limit it sets the overflow flag.
    fn reserve(&mut self, n: usize) -> bool {
        if !self.can_write(n) {
            self.overflow = true;
            return false;
        }
        let end = self.position + n;
        if end > self.buffer.len() {
            let size = end.max(self.buffer.len() * 2).min(NETWORKMESSAGE_MAXSIZE);
            self.buffer.resize(size, 0);
        }
        true
    }

    // ── Write primitives (bounded — drops writes on overflow) ──────

    #[cfg(feature = "packet-trace")]
    #[track_caller]
    fn trace(&mut self, size: usize, kind: char) {
        let place = std::panic::Location::caller();
        self.fields.push((self.position, size, kind, place));
    }

    #[cfg_attr(feature = "packet-trace", track_caller)]
    pub fn write_u8(&mut self, value: u8) {
        if !self.reserve(1) {
            return;
        }
        #[cfg(feature = "packet-trace")]
        self.trace(1, 'n');
        self.buffer[self.position] = value;
        self.position += 1;
    }

    #[cfg_attr(feature = "packet-trace", track_caller)]
    pub fn write_u16(&mut self, value: u16) {
        if !self.reserve(2) {
            return;
        }
        #[cfg(feature = "packet-trace")]
        self.trace(2, 'n');
        let bytes = value.to_le_bytes();
        self.buffer[self.position..self.position + 2].copy_from_slice(&bytes);
        self.position += 2;
    }

    #[cfg_attr(feature = "packet-trace", track_caller)]
    pub fn write_u32(&mut self, value: u32) {
        if !self.reserve(4) {
            return;
        }
        #[cfg(feature = "packet-trace")]
        self.trace(4, 'n');
        let bytes = value.to_le_bytes();
        self.buffer[self.position..self.position + 4].copy_from_slice(&bytes);
        self.position += 4;
    }

    #[cfg_attr(feature = "packet-trace", track_caller)]
    pub fn write_u64(&mut self, value: u64) {
        if !self.reserve(8) {
            return;
        }
        #[cfg(feature = "packet-trace")]
        self.trace(8, 'n');
        let bytes = value.to_le_bytes();
        self.buffer[self.position..self.position + 8].copy_from_slice(&bytes);
        self.position += 8;
    }

    /// Write a length-prefixed string.
    ///
    /// The Rust `&str` (UTF-8) is converted to CP-1252 (the encoding the Tibia
    /// client expects on the wire). The length prefix and payload are sized
    /// against the *encoded* byte count, NOT `s.len()` (which is the UTF-8
    /// length and may differ for non-ASCII text such as "ção").
    ///
    /// Strings whose encoded length exceeds `MAX_BODY_LENGTH - 2` are dropped
    /// (overflow flag set) — protocol packets above that size cannot be safely
    /// framed even with no other payload.
    #[cfg_attr(feature = "packet-trace", track_caller)]
    pub fn write_string(&mut self, s: &str) {
        let encoded = encode_cp1252(s);
        let enc_len = encoded.len();

        // Hard upper bound: protocol body cannot exceed MAX_BODY_LENGTH and
        // a single string still needs 2 bytes for the length prefix.
        if enc_len > MAX_BODY_LENGTH.saturating_sub(2) {
            self.overflow = true;
            return;
        }
        // Buffer-level bound check (fits in the remaining buffer space).
        if !self.reserve(2 + enc_len) {
            return;
        }
        #[cfg(feature = "packet-trace")]
        self.trace(2 + enc_len, 's');
        let len = (enc_len as u16).to_le_bytes();
        self.buffer[self.position..self.position + 2].copy_from_slice(&len);
        self.position += 2;
        self.buffer[self.position..self.position + enc_len].copy_from_slice(&encoded);
        self.position += enc_len;
    }

    #[cfg_attr(feature = "packet-trace", track_caller)]
    pub fn write_bytes(&mut self, data: &[u8]) {
        if !self.reserve(data.len()) {
            return;
        }
        #[cfg(feature = "packet-trace")]
        self.trace(data.len(), 'b');
        self.buffer[self.position..self.position + data.len()].copy_from_slice(data);
        self.position += data.len();
    }

    pub fn to_raw(&self) -> RawPacket {
        RawPacket {
            bytes: self.as_bytes().to_vec(),
            #[cfg(feature = "packet-trace")]
            fields: self
                .fields
                .iter()
                .map(|&(start, size, kind, place)| (start - self.header_position, size, kind, place))
                .collect(),
        }
    }

    pub fn write_raw(&mut self, packet: &RawPacket) {
        if !self.reserve(packet.len()) {
            return;
        }
        #[cfg(feature = "packet-trace")]
        self.fields.extend(
            packet.fields.iter().map(|&(start, size, kind, place)| (self.position + start, size, kind, place)),
        );
        self.buffer[self.position..self.position + packet.len()].copy_from_slice(packet);
        self.position += packet.len();
    }

    #[cfg_attr(feature = "packet-trace", track_caller)]
    pub fn write_position(&mut self, pos: &Position) {
        self.write_u16(pos.x);
        self.write_u16(pos.y);
        self.write_u8(pos.z);
    }

    /// Write a double as `precision: u8 + scaled: u32 LE`.
    /// Encoding: `scaled = (value * 10^precision) + 0x7FFFFFFF`.
    /// Maps to C++ `NetworkMessage::addDouble`.
    #[cfg_attr(feature = "packet-trace", track_caller)]
    pub fn write_double(&mut self, value: f64, precision: u8) {
        self.write_u8(precision);
        let scaled = (value * 10f64.powi(precision as i32)) as i64 + 0x7FFF_FFFF_i64;
        self.write_u32(scaled as u32);
    }

    /// Pad the message to a multiple of 8 bytes for XTEA.
    /// Returns the padding amount written.
    pub fn pad_for_xtea(&mut self) -> u8 {
        let payload_len = self.length();
        let padding = (8 - ((payload_len + 1) % 8)) % 8;

        // Shift everything right by 1 to make room for padding byte
        // Actually: prepend padding byte to payload
        // The padding byte goes BEFORE the payload for XTEA
        // We write padding zeros at the end instead (simpler approach matching protocol)
        for _ in 0..padding {
            self.write_u8(0x33); // Crystal uses 0x33 as padding fill
        }

        padding as u8
    }
}

impl Default for OutputMessage {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_write_and_read_back() {
        let mut msg = OutputMessage::new();
        msg.write_u8(0x42);
        msg.write_u16(0x1234);
        msg.write_u32(0xDEADBEEF);
        msg.write_string("Hi");

        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 0x42);
        assert_eq!(u16::from_le_bytes([bytes[1], bytes[2]]), 0x1234);
        assert_eq!(
            u32::from_le_bytes([bytes[3], bytes[4], bytes[5], bytes[6]]),
            0xDEADBEEF
        );
        // String: 2 bytes length + "Hi"
        assert_eq!(u16::from_le_bytes([bytes[7], bytes[8]]), 2);
        assert_eq!(&bytes[9..11], b"Hi");
    }

    #[test]
    fn test_write_position() {
        let mut msg = OutputMessage::new();
        msg.write_position(&Position::new(100, 200, 7));

        let bytes = msg.as_bytes();
        assert_eq!(u16::from_le_bytes([bytes[0], bytes[1]]), 100);
        assert_eq!(u16::from_le_bytes([bytes[2], bytes[3]]), 200);
        assert_eq!(bytes[4], 7);
    }

    #[test]
    fn test_header_write() {
        let mut msg = OutputMessage::new();
        msg.write_u8(0xFF);
        let payload_len = msg.length() as u16;
        msg.write_header_u16(payload_len);
        // Header should be before the payload
        assert!(msg.header_position < msg.position());
    }

    #[test]
    fn test_new_message_empty() {
        let msg = OutputMessage::new();
        assert_eq!(msg.length(), 0);
        assert!(!msg.has_overflow());
        assert!(msg.as_bytes().is_empty());
    }

    #[test]
    fn test_write_u64() {
        let mut msg = OutputMessage::new();
        msg.write_u64(0x0102030405060708);
        let bytes = msg.as_bytes();
        assert_eq!(bytes.len(), 8);
        assert_eq!(
            u64::from_le_bytes(bytes[0..8].try_into().unwrap()),
            0x0102030405060708
        );
    }

    #[test]
    fn test_write_bytes() {
        let mut msg = OutputMessage::new();
        let payload = [0xAA, 0xBB, 0xCC, 0xDD];
        msg.write_bytes(&payload);
        assert_eq!(msg.as_bytes(), &payload);
    }

    #[test]
    fn test_write_string_empty() {
        let mut msg = OutputMessage::new();
        msg.write_string("");
        let bytes = msg.as_bytes();
        // 2 bytes de length = 0, sem payload
        assert_eq!(bytes.len(), 2);
        assert_eq!(u16::from_le_bytes([bytes[0], bytes[1]]), 0);
    }

    #[test]
    fn test_reset() {
        let mut msg = OutputMessage::new();
        msg.write_u32(0x12345678);
        assert_eq!(msg.length(), 4);
        msg.reset();
        assert_eq!(msg.length(), 0);
        assert!(msg.as_bytes().is_empty());
    }

    #[test]
    fn test_can_write_and_space_left() {
        let msg = OutputMessage::new();
        let space = msg.space_left();
        assert!(space > 0);
        assert!(msg.can_write(1));
        assert!(msg.can_write(space));
        assert!(!msg.can_write(space + 1));
    }

    #[test]
    fn test_overflow_u8() {
        let mut msg = OutputMessage::new();
        assert!(!msg.has_overflow());
        // Preenche o buffer ate o limite
        let space = msg.space_left();
        msg.write_bytes(&vec![0u8; space]);
        assert!(!msg.has_overflow());
        // Proximo write deve causar overflow
        msg.write_u8(0xFF);
        assert!(msg.has_overflow());
    }

    #[test]
    fn test_overflow_u16() {
        let mut msg = OutputMessage::new();
        let space = msg.space_left();
        msg.write_bytes(&vec![0u8; space - 1]); // sobra 1 byte
        msg.write_u16(0x1234); // precisa de 2 bytes, vai dar overflow
        assert!(msg.has_overflow());
    }

    #[test]
    fn test_overflow_string() {
        let mut msg = OutputMessage::new();
        let space = msg.space_left();
        msg.write_bytes(&vec![0u8; space - 2]); // sobra 2 bytes
        msg.write_string("AB"); // precisa 2 (len) + 2 (data) = 4
        assert!(msg.has_overflow());
    }

    #[test]
    fn test_write_header_u32() {
        let mut msg = OutputMessage::new();
        msg.write_u8(0xAA);
        msg.write_u8(0xBB);
        msg.write_header_u32(0xDEADBEEF);
        let bytes = msg.as_bytes();
        // Header u32 vem antes do payload
        assert_eq!(bytes.len(), 6); // 4 header + 2 payload
        assert_eq!(
            u32::from_le_bytes(bytes[0..4].try_into().unwrap()),
            0xDEADBEEF
        );
        assert_eq!(bytes[4], 0xAA);
        assert_eq!(bytes[5], 0xBB);
    }

    #[test]
    fn test_pad_for_xtea_alignment() {
        let mut msg = OutputMessage::new();
        // Escreve 3 bytes de payload
        msg.write_u8(0x01);
        msg.write_u8(0x02);
        msg.write_u8(0x03);
        let padding = msg.pad_for_xtea();
        // payload+1 (padding byte conta) deve ser multiplo de 8
        // 3 bytes + padding => (3+1+padding) % 8 == 0 => padding = 4
        let total = msg.length();
        assert_eq!(
            (total + 1) % 8,
            0,
            "Apos padding, (length+1) deve ser multiplo de 8, total={}, padding={}",
            total,
            padding
        );
    }

    #[test]
    fn test_pad_for_xtea_already_aligned() {
        let mut msg = OutputMessage::new();
        // 7 bytes de payload: (7+1) % 8 == 0, nao precisa de padding
        for _ in 0..7 {
            msg.write_u8(0x00);
        }
        let padding = msg.pad_for_xtea();
        assert_eq!(padding, 0);
        assert_eq!(msg.length(), 7);
    }

    #[test]
    fn test_length_tracks_writes() {
        let mut msg = OutputMessage::new();
        assert_eq!(msg.length(), 0);
        msg.write_u8(0x01);
        assert_eq!(msg.length(), 1);
        msg.write_u16(0x0203);
        assert_eq!(msg.length(), 3);
        msg.write_u32(0x04050607);
        assert_eq!(msg.length(), 7);
        msg.write_u64(0x08090A0B0C0D0E0F);
        assert_eq!(msg.length(), 15);
        msg.write_string("abc");
        assert_eq!(msg.length(), 20); // 15 + 2 (len) + 3 (data)
    }

    #[test]
    fn test_slice_from() {
        let mut msg = OutputMessage::new();
        msg.write_u8(0xAA);
        msg.write_u8(0xBB);
        msg.write_u8(0xCC);
        let start = msg.position() - 2;
        let slice = msg.slice_from(start);
        assert_eq!(slice, &[0xBB, 0xCC]);
    }

    #[test]
    fn test_write_position_boundary() {
        let mut msg = OutputMessage::new();
        msg.write_position(&Position::new(u16::MAX, u16::MAX, 15));
        let bytes = msg.as_bytes();
        assert_eq!(u16::from_le_bytes([bytes[0], bytes[1]]), u16::MAX);
        assert_eq!(u16::from_le_bytes([bytes[2], bytes[3]]), u16::MAX);
        assert_eq!(bytes[4], 15);
    }

    #[test]
    fn test_default_same_as_new() {
        let msg1 = OutputMessage::new();
        let msg2 = OutputMessage::default();
        assert_eq!(msg1.length(), msg2.length());
        assert_eq!(msg1.position(), msg2.position());
    }

    // ── Fase 4 (sessao 34b): bateria adicional de byte serialization ──

    #[test]
    fn test_write_u8_little_endian_byte_order() {
        let mut msg = OutputMessage::new();
        msg.write_u8(0x42);
        assert_eq!(msg.as_bytes(), &[0x42]);
    }

    #[test]
    fn test_write_u16_little_endian_byte_order() {
        let mut msg = OutputMessage::new();
        msg.write_u16(0xCAFE);
        assert_eq!(msg.as_bytes(), &[0xFE, 0xCA]);
    }

    #[test]
    fn test_write_u32_little_endian_byte_order() {
        let mut msg = OutputMessage::new();
        msg.write_u32(0xDEADBEEF);
        assert_eq!(msg.as_bytes(), &[0xEF, 0xBE, 0xAD, 0xDE]);
    }

    #[test]
    fn test_write_u64_little_endian_byte_order() {
        let mut msg = OutputMessage::new();
        msg.write_u64(0x0102030405060708);
        assert_eq!(
            msg.as_bytes(),
            &[0x08, 0x07, 0x06, 0x05, 0x04, 0x03, 0x02, 0x01]
        );
    }

    #[test]
    fn test_write_u8_max() {
        let mut msg = OutputMessage::new();
        msg.write_u8(u8::MAX);
        assert_eq!(msg.as_bytes(), &[0xFF]);
    }

    #[test]
    fn test_write_u32_max() {
        let mut msg = OutputMessage::new();
        msg.write_u32(u32::MAX);
        assert_eq!(msg.as_bytes(), &[0xFF, 0xFF, 0xFF, 0xFF]);
    }

    #[test]
    fn test_write_u64_max() {
        let mut msg = OutputMessage::new();
        msg.write_u64(u64::MAX);
        assert_eq!(msg.as_bytes(), &[0xFF; 8]);
    }

    #[test]
    fn test_write_u32_zero() {
        let mut msg = OutputMessage::new();
        msg.write_u32(0);
        assert_eq!(msg.as_bytes(), &[0, 0, 0, 0]);
    }

    #[test]
    fn test_write_string_layout() {
        // String com length-prefix u16 + bytes UTF-8
        let mut msg = OutputMessage::new();
        msg.write_string("ABC");
        let bytes = msg.as_bytes();
        // [len_lo][len_hi][A][B][C]
        assert_eq!(bytes, &[0x03, 0x00, b'A', b'B', b'C']);
    }

    #[test]
    fn test_write_string_utf8_multibyte() {
        // "ção" = ç(0xE7) ã(0xE3) o(0x6F) in CP-1252 = 3 bytes.
        // The wire length must be the CP-1252 byte count, NOT the UTF-8 byte
        // count of the source &str (which is 5 — ç and ã are 2 bytes each in
        // UTF-8). The Tibia client reads bytes and treats them as CP-1252.
        let mut msg = OutputMessage::new();
        msg.write_string("ção");
        let bytes = msg.as_bytes();
        let len = u16::from_le_bytes([bytes[0], bytes[1]]);
        assert_eq!(len as usize, 3, "wire length must be CP-1252 byte count");
        assert_eq!(&bytes[2..], &[0xE7, 0xE3, 0x6F]);
    }

    #[test]
    fn test_write_position_layout() {
        let mut msg = OutputMessage::new();
        msg.write_position(&Position::new(0xAABB, 0xCCDD, 0x07));
        // x:u16 LE + y:u16 LE + z:u8
        assert_eq!(msg.as_bytes(), &[0xBB, 0xAA, 0xDD, 0xCC, 0x07]);
    }

    #[test]
    fn test_write_position_zero() {
        let mut msg = OutputMessage::new();
        msg.write_position(&Position::new(0, 0, 0));
        assert_eq!(msg.as_bytes(), &[0, 0, 0, 0, 0]);
    }

    #[test]
    fn test_overflow_does_not_advance_position() {
        let mut msg = OutputMessage::new();
        let space = msg.space_left();
        msg.write_bytes(&vec![0u8; space]);
        let len_before = msg.length();
        msg.write_u32(0xDEADBEEF); // overflow
        assert!(msg.has_overflow());
        // O write em overflow deve ser dropado, length nao avanca
        assert_eq!(msg.length(), len_before);
    }

    #[test]
    fn test_write_header_u16_layout() {
        let mut msg = OutputMessage::new();
        msg.write_u8(0xAA);
        msg.write_header_u16(0x1234);
        let bytes = msg.as_bytes();
        // [hdr_lo][hdr_hi][payload]
        assert_eq!(bytes, &[0x34, 0x12, 0xAA]);
    }

    #[test]
    fn test_write_bytes_empty() {
        let mut msg = OutputMessage::new();
        msg.write_bytes(&[]);
        assert_eq!(msg.length(), 0);
        assert!(!msg.has_overflow());
    }

    #[test]
    fn test_write_mixed_then_full_byte_layout() {
        // Snapshot byte-a-byte de uma sequencia mista
        let mut msg = OutputMessage::new();
        msg.write_u8(0x01); // 1
        msg.write_u16(0x0203); // 2 3
        msg.write_u32(0x04050607); // 4 5 6 7
        msg.write_string("X"); // len(2) + "X"
        let expected = vec![
            0x01, 0x03, 0x02, 0x07, 0x06, 0x05, 0x04, 0x01, 0x00, b'X',
        ];
        assert_eq!(msg.as_bytes(), expected.as_slice());
    }

    // ════════════════════════════════════════════════════════════════════════
    // Fase 9k — extended write tests
    // ════════════════════════════════════════════════════════════════════════

    #[test]
    fn test_write_u16_min() {
        let mut msg = OutputMessage::new();
        msg.write_u16(u16::MIN);
        assert_eq!(msg.as_bytes(), &[0, 0]);
    }

    #[test]
    fn test_write_u16_max() {
        let mut msg = OutputMessage::new();
        msg.write_u16(u16::MAX);
        assert_eq!(msg.as_bytes(), &[0xFF, 0xFF]);
    }

    #[test]
    fn test_write_u64_zero_layout() {
        let mut msg = OutputMessage::new();
        msg.write_u64(0);
        assert_eq!(msg.as_bytes(), &[0u8; 8]);
    }

    #[test]
    fn test_write_u8_zero_layout() {
        let mut msg = OutputMessage::new();
        msg.write_u8(0);
        assert_eq!(msg.as_bytes(), &[0]);
    }

    #[test]
    fn test_write_string_one_char() {
        let mut msg = OutputMessage::new();
        msg.write_string("A");
        assert_eq!(msg.as_bytes(), &[0x01, 0x00, b'A']);
    }

    #[test]
    fn test_write_string_max_ascii() {
        let mut msg = OutputMessage::new();
        let s = "z".repeat(1024);
        msg.write_string(&s);
        // length prefix
        let bytes = msg.as_bytes();
        let len = u16::from_le_bytes([bytes[0], bytes[1]]);
        assert_eq!(len as usize, 1024);
        assert_eq!(&bytes[2..2 + 1024], s.as_bytes());
    }

    #[test]
    fn test_write_string_with_newline_and_tab() {
        let mut msg = OutputMessage::new();
        msg.write_string("a\nb\tc");
        let bytes = msg.as_bytes();
        let len = u16::from_le_bytes([bytes[0], bytes[1]]);
        assert_eq!(len as usize, 5);
        assert_eq!(&bytes[2..7], b"a\nb\tc");
    }

    #[test]
    fn test_write_position_z_max() {
        let mut msg = OutputMessage::new();
        msg.write_position(&Position::new(1, 2, u8::MAX));
        let bytes = msg.as_bytes();
        assert_eq!(bytes[4], u8::MAX);
    }

    #[test]
    fn test_write_bytes_single_byte() {
        let mut msg = OutputMessage::new();
        msg.write_bytes(&[0x77]);
        assert_eq!(msg.as_bytes(), &[0x77]);
        assert_eq!(msg.length(), 1);
    }

    #[test]
    fn test_write_bytes_consecutive_appends() {
        let mut msg = OutputMessage::new();
        msg.write_bytes(&[0xAA, 0xBB]);
        msg.write_bytes(&[0xCC, 0xDD]);
        assert_eq!(msg.as_bytes(), &[0xAA, 0xBB, 0xCC, 0xDD]);
    }

    #[test]
    fn test_can_write_zero_always_true() {
        let msg = OutputMessage::new();
        assert!(msg.can_write(0));
    }

    #[test]
    fn test_space_left_decreases_with_writes() {
        let mut msg = OutputMessage::new();
        let initial = msg.space_left();
        msg.write_u8(0);
        assert_eq!(msg.space_left(), initial - 1);
        msg.write_u32(0);
        assert_eq!(msg.space_left(), initial - 5);
    }

    #[test]
    fn test_reset_clears_overflow_flag() {
        // Audit fix: reset() now clears the overflow flag so an OutputMessage
        // can be returned to a pool and reused safely without leaking state.
        let mut msg = OutputMessage::new();
        let space = msg.space_left();
        msg.write_bytes(&vec![0u8; space]);
        msg.write_u8(0xFF);
        assert!(msg.has_overflow());
        msg.reset();
        assert!(!msg.has_overflow(), "reset must clear the overflow flag");
        assert_eq!(msg.length(), 0);
        // After reset the buffer is fully usable again.
        msg.write_u8(0x42);
        assert_eq!(msg.as_bytes(), &[0x42]);
        assert!(!msg.has_overflow());
    }

    #[test]
    fn test_overflow_u64_at_buffer_edge() {
        let mut msg = OutputMessage::new();
        let space = msg.space_left();
        msg.write_bytes(&vec![0u8; space - 7]);
        msg.write_u64(0); // needs 8 bytes
        assert!(msg.has_overflow());
    }

    #[test]
    fn test_overflow_position_at_buffer_edge() {
        let mut msg = OutputMessage::new();
        let space = msg.space_left();
        // Position is 5 bytes (u16+u16+u8) — leave 4 → first u16 fits but 2nd hits overflow.
        msg.write_bytes(&vec![0u8; space - 4]);
        msg.write_position(&Position::new(1, 2, 7));
        // At least one of the writes should overflow.
        assert!(msg.has_overflow());
    }

    #[test]
    fn test_overflow_bytes_chunk_too_large() {
        let mut msg = OutputMessage::new();
        let space = msg.space_left();
        let chunk = vec![0xAB; space + 10];
        msg.write_bytes(&chunk);
        assert!(msg.has_overflow());
        // Length stays at 0 because overflow drops the entire write.
        assert_eq!(msg.length(), 0);
    }

    #[test]
    fn test_write_header_u16_writes_into_initial_position_area() {
        let mut msg = OutputMessage::new();
        msg.write_u8(0xAA);
        let pos_before_header = msg.position();
        msg.write_header_u16(0x1234);
        // position() represents end of payload; header is prepended in front, so position unchanged.
        assert_eq!(msg.position(), pos_before_header);
        // Length should grow by 2 (the header is now part of as_bytes).
        let bytes = msg.as_bytes();
        assert_eq!(bytes.len(), 3); // 2 header + 1 payload
    }

    #[test]
    fn test_write_multiple_headers_stacked() {
        let mut msg = OutputMessage::new();
        msg.write_u8(0xFF);
        msg.write_header_u16(0x1234);
        msg.write_header_u16(0x5678);
        let bytes = msg.as_bytes();
        // Second header is written further to the left, so it appears first.
        assert_eq!(bytes[0], 0x78);
        assert_eq!(bytes[1], 0x56);
        assert_eq!(bytes[2], 0x34);
        assert_eq!(bytes[3], 0x12);
        assert_eq!(bytes[4], 0xFF);
    }

    #[test]
    fn test_write_header_u32_then_more_payload() {
        let mut msg = OutputMessage::new();
        msg.write_u8(0xAA);
        msg.write_header_u32(0xCAFEBABE);
        msg.write_u8(0xBB);
        let bytes = msg.as_bytes();
        // header(4) + payload(2)
        assert_eq!(bytes.len(), 6);
        assert_eq!(u32::from_le_bytes(bytes[0..4].try_into().unwrap()), 0xCAFEBABE);
        assert_eq!(bytes[4], 0xAA);
        assert_eq!(bytes[5], 0xBB);
    }

    #[test]
    fn test_pad_for_xtea_at_zero_length() {
        // Empty payload — padding count: (8 - ((0+1)%8))%8 = 7.
        let mut msg = OutputMessage::new();
        let pad = msg.pad_for_xtea();
        assert_eq!(pad, 7);
        assert_eq!(msg.length(), 7);
    }

    #[test]
    fn test_pad_for_xtea_byte_value_is_0x33() {
        let mut msg = OutputMessage::new();
        msg.write_u8(0x01);
        let _ = msg.pad_for_xtea();
        let bytes = msg.as_bytes();
        // The first byte should be the actual payload, the rest 0x33s.
        assert_eq!(bytes[0], 0x01);
        for &b in &bytes[1..] {
            assert_eq!(b, 0x33);
        }
    }

    #[test]
    fn test_pad_for_xtea_keeps_alignment_after_arbitrary_payloads() {
        for payload_len in 0..16 {
            let mut msg = OutputMessage::new();
            for _ in 0..payload_len {
                msg.write_u8(0xAB);
            }
            let _pad = msg.pad_for_xtea();
            let total = msg.length();
            assert_eq!((total + 1) % 8, 0,
                "payload_len={} total={} → (total+1)%8={}",
                payload_len, total, (total + 1) % 8);
        }
    }

    #[test]
    fn the_buffer_grows_up_to_the_limit() {
        let mut msg = OutputMessage::new();
        let room = msg.space_left();
        for index in 0..room {
            msg.write_u8(index as u8);
        }
        assert!(!msg.has_overflow());
        assert_eq!(msg.length(), room);
        assert!(msg.as_bytes().iter().enumerate().all(|(index, byte)| *byte == index as u8));
        msg.write_u8(1);
        assert!(msg.has_overflow());
        assert_eq!(msg.length(), room);
    }

    #[test]
    fn test_position_grows_monotonically() {
        let mut msg = OutputMessage::new();
        let p0 = msg.position();
        msg.write_u8(0);
        let p1 = msg.position();
        msg.write_u32(0);
        let p2 = msg.position();
        assert!(p1 > p0);
        assert!(p2 > p1);
    }

    #[test]
    fn test_write_string_with_zero_byte_inside() {
        // Strings can legally contain \0 (UTF-8 NUL) — the length prefix handles it.
        let mut msg = OutputMessage::new();
        msg.write_string("a\0b");
        let bytes = msg.as_bytes();
        let len = u16::from_le_bytes([bytes[0], bytes[1]]);
        assert_eq!(len, 3);
        assert_eq!(&bytes[2..5], b"a\0b");
    }

    #[test]
    fn test_overflow_string_zero_bytes_remaining() {
        let mut msg = OutputMessage::new();
        let space = msg.space_left();
        msg.write_bytes(&vec![0u8; space]);
        msg.write_string("x");
        assert!(msg.has_overflow());
    }

    #[test]
    fn test_slice_from_zero_length() {
        let mut msg = OutputMessage::new();
        msg.write_u8(0xAA);
        let s = msg.slice_from(msg.position());
        assert!(s.is_empty());
    }

    #[test]
    fn test_slice_from_full_payload() {
        let mut msg = OutputMessage::new();
        msg.write_u32(0xDEADBEEF);
        let start = msg.position() - 4;
        let s = msg.slice_from(start);
        assert_eq!(s.len(), 4);
    }

    #[test]
    fn test_default_constructor_no_overflow() {
        let msg = OutputMessage::default();
        assert!(!msg.has_overflow());
        assert_eq!(msg.length(), 0);
    }

    #[test]
    fn test_repeated_write_u8_byte_sequence() {
        let mut msg = OutputMessage::new();
        for i in 0..16u8 {
            msg.write_u8(i);
        }
        let bytes = msg.as_bytes();
        for i in 0..16 {
            assert_eq!(bytes[i], i as u8);
        }
    }

    // ════════════════════════════════════════════════════════════════════════
    // Audit fixes (network audit) — CP-1252 string codec, write_double, caps
    // ════════════════════════════════════════════════════════════════════════

    use crate::network::message::{decode_cp1252, encode_cp1252, NetworkMessage};

    #[test]
    fn test_write_string_cp1252_accented_round_trip() {
        // "ção" should round-trip through write→read.
        let mut msg = OutputMessage::new();
        msg.write_string("ção");
        let raw = msg.as_bytes().to_vec();
        let mut nm = NetworkMessage::from_bytes(raw);
        let s = nm.read_string().unwrap();
        assert_eq!(s, "ção");
    }

    #[test]
    fn test_write_string_cp1252_jose_round_trip() {
        let mut msg = OutputMessage::new();
        msg.write_string("José");
        let raw = msg.as_bytes().to_vec();
        let mut nm = NetworkMessage::from_bytes(raw);
        let s = nm.read_string().unwrap();
        assert_eq!(s, "José");
    }

    #[test]
    fn test_write_string_cp1252_high_range_glyphs() {
        // ÅßÆ are all in 0xC5/0xDF/0xC6 — pure ISO-8859-1 identity range.
        let mut msg = OutputMessage::new();
        msg.write_string("ÅßÆ");
        let raw = msg.as_bytes().to_vec();
        let len = u16::from_le_bytes([raw[0], raw[1]]);
        assert_eq!(len, 3, "Å, ß, Æ each encode as 1 CP-1252 byte");
        assert_eq!(&raw[2..], &[0xC5, 0xDF, 0xC6]);
        let mut nm = NetworkMessage::from_bytes(raw);
        assert_eq!(nm.read_string().unwrap(), "ÅßÆ");
    }

    #[test]
    fn test_write_string_uses_encoded_length_not_utf8_length() {
        // Critical: the wire length prefix must be the CP-1252 length.
        // For "café" UTF-8 is 5 bytes but CP-1252 is 4 bytes.
        let mut msg = OutputMessage::new();
        msg.write_string("café");
        let bytes = msg.as_bytes();
        let len = u16::from_le_bytes([bytes[0], bytes[1]]);
        assert_eq!(len, 4);
        assert_eq!(&bytes[2..], &[b'c', b'a', b'f', 0xE9]);
    }

    #[test]
    fn test_write_string_unrepresentable_chars_become_question_mark() {
        // Emoji has no CP-1252 mapping; should fall back to '?'.
        let mut msg = OutputMessage::new();
        msg.write_string("a\u{1F600}b");
        let bytes = msg.as_bytes();
        let len = u16::from_le_bytes([bytes[0], bytes[1]]);
        assert_eq!(len, 3);
        assert_eq!(&bytes[2..], &[b'a', b'?', b'b']);
    }

    #[test]
    fn test_encode_cp1252_round_trip_full_range() {
        // Every CP-1252 byte should decode then re-encode back to itself.
        let all_bytes: Vec<u8> = (0u8..=0xFFu8).collect();
        let s = decode_cp1252(&all_bytes);
        let back = encode_cp1252(&s);
        assert_eq!(back, all_bytes, "CP-1252 byte→str→byte must be identity");
    }

    #[test]
    fn test_write_string_length_cap_overflow() {
        // A string longer than MAX_BODY_LENGTH-2 must be dropped with overflow set.
        let huge = "A".repeat(MAX_BODY_LENGTH); // > MAX_BODY_LENGTH-2
        let mut msg = OutputMessage::new();
        msg.write_string(&huge);
        assert!(
            msg.has_overflow(),
            "string > MAX_BODY_LENGTH-2 must trigger overflow"
        );
        // Length must NOT advance — the entire write was dropped.
        assert_eq!(msg.length(), 0);
    }

    #[test]
    fn test_write_string_at_exact_length_cap_succeeds() {
        // A string of exactly MAX_BODY_LENGTH-2 bytes is the largest legal one.
        let max = "A".repeat(MAX_BODY_LENGTH - 2);
        let mut msg = OutputMessage::new();
        msg.write_string(&max);
        assert!(!msg.has_overflow());
        assert_eq!(msg.length(), MAX_BODY_LENGTH);
    }

    // ── write_double / read_double round-trip ──────────────────────────────

    #[test]
    fn test_write_double_layout_precision_2() {
        let mut msg = OutputMessage::new();
        msg.write_double(3.14, 2);
        // Layout: [precision: u8][scaled: u32 LE]
        assert_eq!(msg.length(), 5);
        let bytes = msg.as_bytes();
        assert_eq!(bytes[0], 2);
        let scaled = u32::from_le_bytes([bytes[1], bytes[2], bytes[3], bytes[4]]);
        // (3.14 * 100) + 0x7FFFFFFF = 314 + 2147483647 = 2147483961
        assert_eq!(scaled, 2_147_483_961u32);
    }

    #[test]
    fn test_double_round_trip_precision_0_through_6() {
        // Use values exactly representable at each precision to avoid float drift.
        let cases: [(f64, u8); 7] = [
            (42.0, 0),
            (1.5, 1),
            (3.14, 2),
            (2.718, 3),
            (1.4142, 4),
            (0.57721, 5),
            (1.234567, 6),
        ];
        for (value, precision) in cases {
            let mut out = OutputMessage::new();
            out.write_double(value, precision);
            let raw = out.as_bytes().to_vec();
            let mut nm = NetworkMessage::from_bytes(raw);
            let decoded = nm.read_double().unwrap();
            // Tolerance: 1 unit at the chosen precision. The C++ encoding
            // uses truncation (`as i64`), which can round down by up to one
            // unit when `value * 10^precision` is not exactly representable
            // in IEEE-754 (e.g. `1.4142 * 10^4 = 14141.9999…` → 14141).
            let tol = 1.0f64 * 10f64.powi(-(precision as i32));
            assert!(
                (decoded - value).abs() <= tol,
                "round-trip drift: prec={}, expected={}, got={}",
                precision,
                value,
                decoded
            );
        }
    }

    #[test]
    fn test_double_negative_round_trip() {
        let mut out = OutputMessage::new();
        out.write_double(-12.34, 2);
        let raw = out.as_bytes().to_vec();
        let mut nm = NetworkMessage::from_bytes(raw);
        let decoded = nm.read_double().unwrap();
        assert!((decoded - (-12.34)).abs() < 0.01);
    }

    #[test]
    fn test_double_zero_round_trip() {
        let mut out = OutputMessage::new();
        out.write_double(0.0, 4);
        let raw = out.as_bytes().to_vec();
        let mut nm = NetworkMessage::from_bytes(raw);
        let decoded = nm.read_double().unwrap();
        assert_eq!(decoded, 0.0);
    }

    #[test]
    fn test_write_double_overflow_at_buffer_edge() {
        let mut msg = OutputMessage::new();
        let space = msg.space_left();
        msg.write_bytes(&vec![0u8; space - 4]); // only 4 bytes left — double needs 5
        msg.write_double(1.0, 2);
        assert!(msg.has_overflow());
    }

    // ════════════════════════════════════════════════════════════════════════
    // Property-based tests (Fase 9k extension)
    // ════════════════════════════════════════════════════════════════════════
    use proptest::prelude::*;

    proptest! {
        #![proptest_config(ProptestConfig {
            cases: 256,
            max_shrink_iters: 64,
            .. ProptestConfig::default()
        })]

        /// Property: writing then reading back any u8 returns the same byte.
        #[test]
        fn prop_write_u8_round_trip(value in any::<u8>()) {
            let mut msg = OutputMessage::new();
            msg.write_u8(value);
            prop_assert_eq!(msg.as_bytes(), &[value][..]);
        }

        /// Property: u16/u32/u64 writes are little-endian and consume exact bytes.
        #[test]
        fn prop_write_u16_le(value in any::<u16>()) {
            let mut msg = OutputMessage::new();
            msg.write_u16(value);
            prop_assert_eq!(msg.length(), 2);
            prop_assert_eq!(msg.as_bytes(), &value.to_le_bytes()[..]);
        }

        #[test]
        fn prop_write_u32_le(value in any::<u32>()) {
            let mut msg = OutputMessage::new();
            msg.write_u32(value);
            prop_assert_eq!(msg.length(), 4);
            prop_assert_eq!(msg.as_bytes(), &value.to_le_bytes()[..]);
        }

        #[test]
        fn prop_write_u64_le(value in any::<u64>()) {
            let mut msg = OutputMessage::new();
            msg.write_u64(value);
            prop_assert_eq!(msg.length(), 8);
            prop_assert_eq!(msg.as_bytes(), &value.to_le_bytes()[..]);
        }

        /// Property: write_string layout is [len: u16 LE][bytes].
        #[test]
        fn prop_write_string_layout(s in "[a-zA-Z0-9]{0,200}") {
            let mut msg = OutputMessage::new();
            msg.write_string(&s);
            let bytes = msg.as_bytes();
            let len = u16::from_le_bytes([bytes[0], bytes[1]]);
            prop_assert_eq!(len as usize, s.len());
            prop_assert_eq!(&bytes[2..], s.as_bytes());
        }

        /// Property: pad_for_xtea always brings (length + 1) to a multiple of 8.
        #[test]
        fn prop_pad_for_xtea_aligns(payload_len in 0usize..512) {
            let mut msg = OutputMessage::new();
            for _ in 0..payload_len {
                msg.write_u8(0);
            }
            let _ = msg.pad_for_xtea();
            prop_assert_eq!((msg.length() + 1) % 8, 0);
        }

        /// Property: any sequence of bounded writes never panics.
        #[test]
        fn prop_writes_never_panic(
            ops in proptest::collection::vec(0u8..6, 1..32)
        ) {
            let mut msg = OutputMessage::new();
            for op in ops {
                match op {
                    0 => msg.write_u8(0xAB),
                    1 => msg.write_u16(0x1234),
                    2 => msg.write_u32(0xDEADBEEF),
                    3 => msg.write_u64(0xCAFEBABE_DEADBEEF),
                    4 => msg.write_string("test"),
                    _ => msg.write_position(&Position::new(1, 2, 7)),
                }
            }
        }
    }
}
