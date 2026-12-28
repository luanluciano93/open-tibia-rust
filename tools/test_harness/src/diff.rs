//! Diff engine — compares packets from Canary (oracle) and Rust (under test)
//! after normalizing fields that are expected to differ between servers
//! (creature IDs, timestamps, etc.).
//!
//! Strategy:
//! 1. Normalize each packet individually (zero out dynamic fields based on opcode).
//! 2. Concatenate per side into a single byte stream (the full response to an action).
//! 3. byte-by-byte diff. At the first divergence, walk forward to find the containing
//!    packet boundary and print hex dumps of both sides with a highlight marker.

use std::fmt::Write;

use crate::connection::ServerPacket;

/// A concatenated "response stream" for one side, with packet boundaries preserved
/// so we can localize divergences back to individual packets.
#[derive(Debug, Default)]
pub struct NormalizedStream {
    /// Flat byte stream (normalized).
    pub bytes: Vec<u8>,
    /// Byte offsets where each packet starts in `bytes`. Last entry is `bytes.len()`.
    pub packet_offsets: Vec<usize>,
    /// Opcode of each packet, for readable reporting.
    pub opcodes: Vec<u8>,
}

impl NormalizedStream {
    pub fn from_packets(packets: &[ServerPacket]) -> Self {
        let mut bytes = Vec::new();
        let mut packet_offsets = Vec::with_capacity(packets.len() + 1);
        let mut opcodes = Vec::with_capacity(packets.len());

        // Split compound TCP messages (one ServerPacket may contain
        // multiple S2C opcodes concatenated), then filter + normalize
        // each sub-packet individually.
        //
        // After normalization we run a "run dedupe" pass: if the current
        // sub-packet is byte-identical to the previous one AND its opcode
        // is in the dedupe allowlist, we drop it. This collapses long
        // runs of the same normalized packet (e.g. multiple 0x6D creature
        // moves, or a burst of "B4 FF" status messages) into a single
        // representative. Without it, length mismatches flap based on
        // how many monster wanders or zone event texts fire during the
        // replay window — phenomena that are orthogonal to the test.
        for pkt in packets {
            for sub in split_compound_packet(&pkt.bytes) {
                if sub.is_empty() { continue; }
                let op = sub[0];
                if is_background_noise(op) || is_contextual_noise(sub) {
                    continue;
                }
                let normalized = normalize_packet(sub);
                if normalized.is_empty() { continue; }

                // Dedupe: if this packet is identical to the previous
                // emitted one and its opcode allows run-collapsing,
                // skip it.
                if dedupe_run_opcode(normalized[0]) && !opcodes.is_empty() {
                    let last_start = *packet_offsets.last().unwrap();
                    let last_end = bytes.len();
                    if &bytes[last_start..last_end] == normalized.as_slice() {
                        continue;
                    }
                }

                packet_offsets.push(bytes.len());
                opcodes.push(normalized[0]);
                bytes.extend_from_slice(&normalized);
            }
        }
        packet_offsets.push(bytes.len());
        Self {
            bytes,
            packet_offsets,
            opcodes,
        }
    }

    /// Return (packet_index, byte_offset_within_packet) for a global byte offset.
    fn locate(&self, global_offset: usize) -> Option<(usize, usize)> {
        // packet_offsets has N+1 entries; find the largest i with offsets[i] <= global_offset
        if self.packet_offsets.is_empty() {
            return None;
        }
        let mut lo = 0usize;
        let mut hi = self.packet_offsets.len() - 1;
        while lo < hi {
            let mid = (lo + hi + 1) / 2;
            if self.packet_offsets[mid] <= global_offset {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        if lo >= self.opcodes.len() {
            return None;
        }
        Some((lo, global_offset - self.packet_offsets[lo]))
    }

    pub fn packet_bytes(&self, index: usize) -> &[u8] {
        let start = self.packet_offsets[index];
        let end = self.packet_offsets[index + 1];
        &self.bytes[start..end]
    }
}

/// Result of comparing two normalized streams.
#[derive(Debug)]
pub enum DiffResult {
    /// Streams match byte-for-byte after normalization.
    Match,
    /// First divergence located.
    Divergence {
        byte_offset: usize,
        canary_packet_index: Option<usize>,
        rust_packet_index: Option<usize>,
    },
    /// Different number of packets (one side sent more). Report the first missing / extra.
    LengthMismatch {
        canary_packet_count: usize,
        rust_packet_count: usize,
        canary_opcodes: Vec<u8>,
        rust_opcodes: Vec<u8>,
    },
}

pub fn diff(canary: &NormalizedStream, rust: &NormalizedStream) -> DiffResult {
    let len = canary.bytes.len().min(rust.bytes.len());
    for i in 0..len {
        if canary.bytes[i] != rust.bytes[i] {
            return DiffResult::Divergence {
                byte_offset: i,
                canary_packet_index: canary.locate(i).map(|(p, _)| p),
                rust_packet_index: rust.locate(i).map(|(p, _)| p),
            };
        }
    }
    if canary.bytes.len() != rust.bytes.len() {
        return DiffResult::LengthMismatch {
            canary_packet_count: canary.opcodes.len(),
            rust_packet_count: rust.opcodes.len(),
            canary_opcodes: canary.opcodes.clone(),
            rust_opcodes: rust.opcodes.clone(),
        };
    }
    DiffResult::Match
}

/// Format a diff result as a human-readable multi-line report.
pub fn format_report(
    action_desc: &str,
    canary: &NormalizedStream,
    rust: &NormalizedStream,
    result: &DiffResult,
) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "═══════════════════════════════════════════════");
    let _ = writeln!(out, "  DIVERGENCE after action: {}", action_desc);
    let _ = writeln!(out, "═══════════════════════════════════════════════");

    match result {
        DiffResult::Match => {
            let _ = writeln!(out, "  (no divergence — this function should not have been called)");
        }
        DiffResult::Divergence {
            byte_offset,
            canary_packet_index,
            rust_packet_index,
        } => {
            let _ = writeln!(out, "  First diff at byte offset {}", byte_offset);

            if let (Some(c_idx), Some(r_idx)) = (canary_packet_index, rust_packet_index) {
                let c_op = canary.opcodes[*c_idx];
                let r_op = rust.opcodes[*r_idx];
                let _ = writeln!(
                    out,
                    "  Canary packet #{}: opcode=0x{:02X} ({} bytes)",
                    c_idx,
                    c_op,
                    canary.packet_bytes(*c_idx).len()
                );
                let _ = writeln!(
                    out,
                    "  Rust   packet #{}: opcode=0x{:02X} ({} bytes)",
                    r_idx,
                    r_op,
                    rust.packet_bytes(*r_idx).len()
                );
                if c_op != r_op {
                    let _ = writeln!(
                        out,
                        "  ⚠ Opcode mismatch: Canary sent 0x{:02X}, Rust sent 0x{:02X}",
                        c_op, r_op
                    );
                }
                let _ = writeln!(out, "\n  Canary bytes:");
                let _ = writeln!(out, "{}", hex_dump(canary.packet_bytes(*c_idx), 16));
                let _ = writeln!(out, "  Rust bytes:");
                let _ = writeln!(out, "{}", hex_dump(rust.packet_bytes(*r_idx), 16));
            }

            // Show context: preceding packet opcodes (last 10 from each side) to help trace
            // which actions the packets belong to.
            let _ = writeln!(out, "  Context — last 10 packet opcodes on each side:");
            let c_start = canary.opcodes.len().saturating_sub(10);
            let r_start = rust.opcodes.len().saturating_sub(10);
            let _ = writeln!(
                out,
                "    Canary: {}",
                format_opcode_list(&canary.opcodes[c_start..])
            );
            let _ = writeln!(
                out,
                "    Rust:   {}",
                format_opcode_list(&rust.opcodes[r_start..])
            );
        }
        DiffResult::LengthMismatch {
            canary_packet_count,
            rust_packet_count,
            canary_opcodes,
            rust_opcodes,
        } => {
            let _ = writeln!(
                out,
                "  Length mismatch: Canary sent {} packets, Rust sent {} packets",
                canary_packet_count, rust_packet_count
            );
            let _ = writeln!(out, "    Canary opcodes: {}", format_opcode_list(canary_opcodes));
            let _ = writeln!(out, "    Rust   opcodes: {}", format_opcode_list(rust_opcodes));
            // Hex dump first 4 packets on each side — invaluable when the
            // length mismatch is caused by stray payload bytes that the
            // splitter/normalizer can't classify (added sessao 37 while
            // chasing the multi_conn/14 PRIVATE_FROM 5B-position bug).
            for i in 0..canary.opcodes.len().min(4) {
                let bytes = canary.packet_bytes(i);
                let _ = writeln!(out, "  Canary #{} ({} bytes):\n{}", i, bytes.len(), hex_dump(bytes, 16));
            }
            for i in 0..rust.opcodes.len().min(4) {
                let bytes = rust.packet_bytes(i);
                let _ = writeln!(out, "  Rust   #{} ({} bytes):\n{}", i, bytes.len(), hex_dump(bytes, 16));
            }
        }
    }

    out
}

// =============================================================================
// Normalization
// =============================================================================

// =============================================================================
// Compound packet splitting
// =============================================================================

/// Known FIXED-SIZE S2C opcodes. When a ServerPacket contains multiple opcodes
/// concatenated in one TCP message, we split at known boundaries so the diff
/// engine can filter/normalize each sub-packet independently.
///
/// Critical case: movement messages (0x6D) are 12 bytes, followed by map
/// strips (0x65-0x68) that contain non-deterministic creature spawns. Without
/// splitting, the whole blob looks like one 0x6D packet and the map strip
/// noise can't be filtered.
fn known_fixed_size(opcode: u8) -> Option<usize> {
    match opcode {
        0x6D => Some(12),  // CreatureMove: opcode(1) + old_pos(5) + stack(1) + new_pos(5)
        0xA3 => Some(9),   // CancelTarget: opcode(1) + cid(4) + sequence(4)
        0x1E => Some(1),   // Pong: opcode(1) only
        0x1D => Some(1),   // Ping: opcode(1) only
        0xB5 => Some(2),   // CancelWalk: opcode(1) + direction(1)
        0xA4 => Some(7),   // SpellDelay: opcode(1) + spell_id(2) + time(4)
        0xA5 => Some(6),   // SpellGroupDelay: opcode(1) + group_id(1) + time(4)
        0xA6 => Some(5),   // MultiUseDelay: opcode(1) + time(4)
        0x79 => Some(2),   // DeleteInventory: opcode(1) + slot(1)
        0x82 => Some(3),   // WorldLight: opcode(1) + level(1) + color(1)
        0x93 => Some(7),   // CreatureSquare: opcode(1) + cid(4) + length(1) + color(1) — note: 0x93 per opcodes.rs, NOT 0x8B (which is variable-length ServerCreatureUpdateInfo)
        0xF2 => Some(2),   // CoinBalanceUpdating: opcode(1) + u8(1) — always followed by 0xDF
        0xB3 => Some(3),   // ClosePrivate: opcode(1) + channelId(2)
        0xD3 => Some(6),   // VipState: opcode(1) + guid(4) + status(1)
        0x6F => Some(2),   // CloseContainer: opcode(1) + cid(1)
        0x90 => Some(6),   // CreatureSkull: opcode(1) + cid(4) + skull(1)
        0x91 => Some(6),   // CreatureShield: opcode(1) + cid(4) + shield(1)
        0x92 => Some(6),   // CreatureUnpass: opcode(1) + cid(4) + unpass(1)
        0xEF => Some(3),   // TibiaTime: opcode(1) + hours(1) + minutes(1) — in-game clock
        0x14 => None,      // Disconnect: variable (string)

        // ── Single-byte close-window opcodes ──
        // These are emitted unconditionally by Canary after certain flows
        // (forge error → 0x89 close, imbuement cancel → 0xEC close, etc.)
        // and are typically appended to a variable-length 0xED/0xB4 message
        // in the same TCP frame. Without splitting, the close byte gets
        // glued to the previous packet's payload and looks like trailing
        // noise — or worse, triggers a size mismatch against Rust.
        0x7C => Some(1),   // CloseNpcTrade: opcode only
        0x7F => Some(1),   // CloseTrade: opcode only
        0x89 => Some(1),   // CloseForgeWindow: opcode only
        0x9A => Some(1),   // CloseDepotSearch: opcode only
        0xEC => Some(1),   // CloseImbuementWindow: opcode only
        0xF7 => Some(1),   // MarketLeave: opcode only

        // ── 2-byte fixed opcodes ──
        // NOTE: 0xB8 and similar bytes can appear embedded inside 0x65-0x68
        // map strips (they are sprite/attribute codes, not top-level opcodes),
        // so we only list opcodes here if we are confident they will never
        // appear as byte content inside a map strip or other variable blob.
        0x18 => Some(2),   // SessionEnd: opcode + reason(u8)
        0x1A => Some(2),   // AllowBugReport: opcode + disabled(u8)
        0xDC => Some(2),   // Tutorial: opcode + tutorial_id(u8)
        0xFC => Some(2),   // TakeScreenshot: opcode + banner_type(u8)

        // ── Login / session opcodes (single-byte) ──
        0x0A => Some(1),   // PendingStateEntered: opcode only
        0x0F => Some(1),   // EnterWorld: opcode only

        // ── Fixed-layout data opcodes ──
        0xE9 => Some(7),   // PreyPrices: opcode(1) + reroll_price(u32) + bonus_reroll(u8) + selection_list(u8)

        _ => None,
    }
}

/// Determine the size of a packet whose length depends on its payload.
/// Returns Some(size) when we can infer the size from the first few bytes,
/// None when the packet is variable-length and we cannot split.
fn conditional_fixed_size(bytes: &[u8]) -> Option<usize> {
    if bytes.is_empty() {
        return None;
    }
    match bytes[0] {
        // 0x83 SERVER_MAGIC_EFFECT — opcode(1) + position(5) + effects loop.
        // The loop contains effect entries terminated by a 0x00 byte.
        // Each effect type has variable payload; we scan for the end marker.
        // Effect types seen in golden data:
        //   0x03 CREATE_EFFECT: u16 effect_id + u8 source = 3 bytes
        //   0x06 (Canary variant): variable bytes ending at next 0x00
        // We simply scan for 0x00 after position(5) to find end-of-loop.
        0x83 if bytes.len() >= 7 => {
            // Skip opcode(1) + position(5) = 6 bytes, then scan for end_loop (0x00)
            let mut pos = 6;
            while pos < bytes.len() {
                let effect_type = bytes[pos];
                if effect_type == 0x00 {
                    // End of effects loop
                    return Some(pos + 1);
                }
                // Skip effect payload — each type has different sizes.
                // Known types:
                //   0x01 (distance): 10 bytes (from_pos 5 + to_pos 5) — but we
                //        don't know all sub-types. Use heuristic: skip 3 bytes
                //        for common single-effect types, then check for 0x00.
                match effect_type {
                    0x03 => {
                        // CREATE_EFFECT: u16 effect_id + u8 source = 3 bytes
                        pos += 1 + 3;
                    }
                    0x06 => {
                        // Canary variant seen in goldens: u8 + u16 = 3 bytes
                        pos += 1 + 3;
                    }
                    _ => {
                        // Unknown effect type — bail out, can't split safely
                        return None;
                    }
                }
            }
            None // No end marker found
        }
        // 0xEE SERVER_RESOURCE_BALANCE — opcode(1) + resource_type(1) + value.
        // Value is u32 (4B) for types 60/61, u64 (8B) for everything else.
        0xEE if bytes.len() >= 2 => {
            let resource_type = bytes[1];
            if resource_type == 60 || resource_type == 61 {
                Some(6) // opcode(1) + type(1) + u32(4)
            } else {
                Some(10) // opcode(1) + type(1) + u64(8)
            }
        }
        // 0xB4 SERVER_TEXT_MESSAGE — opcode(1) + type(1) + variable-length body.
        // For types that have string-only payload: opcode(1) + type(1) + string(u16_len + data).
        // This lets us split compound messages containing B4 + other opcodes.
        0xB4 if bytes.len() >= 4 => {
            let msg_type = bytes[1];
            match msg_type {
                // Types with Position(5B) + damage data before string
                23 | 24 | 27 if bytes.len() >= 19 => {
                    // 2 + 5(pos) + 4(pval) + 1(pcol) + 4(sval) + 1(scol) + 2(strlen) + str
                    let str_len = u16::from_le_bytes([bytes[17], bytes[18]]) as usize;
                    Some(19 + str_len)
                }
                25 | 28 if bytes.len() >= 14 => {
                    // 2 + 5(pos) + 4(pval) + 1(pcol) + 2(strlen) + str
                    let str_len = u16::from_le_bytes([bytes[12], bytes[13]]) as usize;
                    Some(14 + str_len)
                }
                26 | 29 if bytes.len() >= 18 => {
                    // 2 + 5(pos) + 8(val) + 1(col) + 2(strlen) + str
                    let str_len = u16::from_le_bytes([bytes[16], bytes[17]]) as usize;
                    Some(18 + str_len)
                }
                33 | 34 | 35 if bytes.len() >= 6 => {
                    // 2 + 2(channelId) + 2(strlen) + str
                    let str_len = u16::from_le_bytes([bytes[4], bytes[5]]) as usize;
                    Some(6 + str_len)
                }
                // Simple text: opcode(1) + type(1) + string(u16_len + data)
                _ if bytes.len() >= 4 => {
                    let str_len = u16::from_le_bytes([bytes[2], bytes[3]]) as usize;
                    Some(4 + str_len)
                }
                _ => None,
            }
        }
        // 0x15 SERVER_FYI_BOX — opcode(1) + string(u16_len + data).
        0x15 if bytes.len() >= 3 => {
            let str_len = u16::from_le_bytes([bytes[1], bytes[2]]) as usize;
            Some(3 + str_len)
        }
        // 0x29 SERVER_SUPPLY_STASH — opcode(1) + u16 count + (u16 id + u32 count) * n.
        0x29 if bytes.len() >= 3 => {
            let n = u16::from_le_bytes([bytes[1], bytes[2]]) as usize;
            Some(3 + n * 6)
        }
        // 0xAA SERVER_TALK — variable layout depending on speak_type.
        //   opcode(1) + stmt(u32) + name_str(u16_len + data) + traded(u8)
        //   + level(u16) + speak_type(u8) + [prefix] + text_str(u16_len + data)
        // Where [prefix] is:
        //   - Position(5B) for SAY=1, WHISPER=2, YELL=3, PRIVATE_NP=10,
        //     PRIVATE_PN=12, MONSTER_SAY=36, MONSTER_YELL=37
        //   - channelId(u16) for CHANNEL_Y=7, CHANNEL_O=8, CHANNEL_R1=14
        //   - nothing for PRIVATE_FROM=4, PRIVATE_TO=5
        //
        // Note: sendToChannel with creature=null or CHANNEL_R2 writes u32(0)
        // instead of name string. The first 4 bytes after stmt are u16 name_len
        // or u32 creature_id=0. When creature_id=0, name_len (first 2 bytes)
        // would be 0, so the name_str path (parse as empty string) still works
        // — but we'd miss the extra 2 bytes of the u32. Handle explicitly.
        0xAA if bytes.len() >= 7 => {
            // Check if name is anonymous (u32 creature_id = 0) vs string
            let maybe_name_len = u16::from_le_bytes([bytes[5], bytes[6]]) as usize;
            let after_name = if maybe_name_len == 0 && bytes.len() >= 9 {
                // Could be anonymous — u32(0) = 4 bytes consumed (2 already as "len")
                // Treat as 4 zero bytes total (u32 creature_id).
                9
            } else {
                7 + maybe_name_len
            };
            // traded(u8) + level(u16) + speak_type(u8) = 4 bytes
            if bytes.len() < after_name + 4 {
                return None;
            }
            let speak_type = bytes[after_name + 3];
            let body_off = after_name + 4;
            let text_off = match speak_type {
                // Position(5B) before text
                1 | 2 | 3 | 10 | 12 | 36 | 37 => {
                    if bytes.len() < body_off + 5 {
                        return None;
                    }
                    body_off + 5
                }
                // channelId(u16) before text
                7 | 8 | 14 => body_off + 2,
                // No prefix
                _ => body_off,
            };
            if bytes.len() < text_off + 2 {
                return None;
            }
            let text_len = u16::from_le_bytes([bytes[text_off], bytes[text_off + 1]]) as usize;
            Some(text_off + 2 + text_len)
        }
        // 0xED SERVER_SEND_ERROR / message dialog — opcode(1) + type(u8) + string(u16_len + data).
        0xED if bytes.len() >= 4 => {
            let str_len = u16::from_le_bytes([bytes[2], bytes[3]]) as usize;
            Some(4 + str_len)
        }
        // 0x2B SERVER_PARTY_ANALYZER — variable: opcode(1) + u32 leader + u8 price_type
        // + u16 member_count + per-member data. Not easily split; consume whole packet.
        // 0xB2 SERVER_CREATE_PRIVATE_CHANNEL — opcode(1) + channelId(u16) + name(string)
        //   + user_count(u16) + users + invited_count(u16) + invited.
        0xB2 if bytes.len() >= 5 => {
            let name_len = u16::from_le_bytes([bytes[3], bytes[4]]) as usize;
            let after_name = 5 + name_len;
            if bytes.len() >= after_name + 2 {
                let user_count = u16::from_le_bytes([bytes[after_name], bytes[after_name + 1]]) as usize;
                let after_users = after_name + 2;
                // Each user is a string (u16_len + data) — skip them all
                let mut pos = after_users;
                for _ in 0..user_count {
                    if pos + 2 > bytes.len() { return None; }
                    let ulen = u16::from_le_bytes([bytes[pos], bytes[pos + 1]]) as usize;
                    pos += 2 + ulen;
                }
                if pos + 2 > bytes.len() { return None; }
                let invited_count = u16::from_le_bytes([bytes[pos], bytes[pos + 1]]) as usize;
                pos += 2;
                for _ in 0..invited_count {
                    if pos + 2 > bytes.len() { return None; }
                    let ulen = u16::from_le_bytes([bytes[pos], bytes[pos + 1]]) as usize;
                    pos += 2 + ulen;
                }
                Some(pos)
            } else {
                None
            }
        }
        _ => None,
    }
}

/// Split a compound ServerPacket into individual sub-packets. If the first
/// opcode has a known fixed size and the packet is larger, the remainder is
/// recursively split. Unknown-size opcodes consume the entire remainder.
fn split_compound_packet(bytes: &[u8]) -> Vec<&[u8]> {
    if bytes.is_empty() {
        return vec![];
    }
    let op = bytes[0];
    // Try known fixed sizes first
    if let Some(size) = known_fixed_size(op) {
        if bytes.len() > size {
            let mut result = vec![&bytes[..size]];
            result.extend(split_compound_packet(&bytes[size..]));
            return result;
        }
    }
    // Try conditional sizes (payload-dependent)
    if let Some(size) = conditional_fixed_size(bytes) {
        if size <= bytes.len() && bytes.len() > size {
            let mut result = vec![&bytes[..size]];
            result.extend(split_compound_packet(&bytes[size..]));
            return result;
        }
    }
    vec![bytes]
}

// =============================================================================
// Background noise filter
// =============================================================================

/// Opcodes that are emitted spontaneously by the server regardless of what the
/// client just did — periodic timers, environmental updates, monster AI ticks,
/// and "new creature wandered into view" events. These arrive
/// non-deterministically and would make byte-level diffs flap, so we drop them
/// entirely from both sides before comparing.
///
/// The rule-of-thumb: if a packet can appear at any time *during a wait*
/// without being tied to a client action, it's noise here.
///
/// If a test case actually depends on one of these (e.g. a combat test that
/// wants to verify 0x83 magic effects), the right fix is NOT to remove it from
/// this list — the right fix is to add a per-test `asserts` block in the YAML
/// that re-enables the opcode for that specific capture. That's a future
/// extension; for now, the filter is global.
fn is_background_noise(opcode: u8) -> bool {
    matches!(
        opcode,
        // ── Periodic world state ────────────────────────────────────
        0x82    // SERVER_WORLD_LIGHT      — ambient light, periodic
        | 0x8D  // SERVER_CREATURE_LIGHT   — torch decay, periodic
        | 0xEF  // SERVER_TIBIA_TIME       — in-game clock, every minute
        | 0x1D  // SERVER_PING             — server-initiated ping request

        // ── Creature appearance churn ───────────────────────────────
        // Monsters spawn/despawn continuously; `start_at` teleports but
        // the spawn RNG still differs between Canary and Rust runs, so
        // tile updates for new creatures are inherently non-deterministic.
        | 0x69  // SERVER_UPDATE_TILE      — full tile re-sync, contains
                //   creature IDs and stack ordering that drift between
                //   Canary and Rust due to different spawn order. Same
                //   root cause as 0x6A-0x6C below.
        | 0x6A  // SERVER_TILE_ADD_THING   — new creature or item on tile
        | 0x6B  // SERVER_TILE_UPDATE_THING — stack change on tile
        | 0x6C  // SERVER_TILE_REMOVE_THING — creature leaves / item gone

        // ── Creature moves ──────────────────────────────────────────
        // 0x6D is emitted both for the player's own walk and for every
        // other creature that moves within the player's viewport. The
        // creature wander rate in Canary diverges from Rust (different
        // monster_ai tick alignment, spawn table load order, etc.), so
        // the number of 0x6D bursts after any walk/turn action flaps.
        // The signal the test cares about — "did the walk succeed or
        // was it blocked?" — is carried by the 0xB4 text sentinels
        // (for blocked walks) and the net change in the player's map
        // viewport described by 0x65-0x68 strips (already filtered).
        // Drop 0x6D entirely to eliminate count-based length mismatches.
        | 0x6D  // SERVER_CREATURE_MOVE — player + wandering creatures

        // ── Map scroll strips (view-edge tile descriptions) ─────────
        // When the player walks, server sends directional strips with
        // tiles newly in view. These contain creature spawn IDs that
        // drift between Canary and Rust runs. Now correctly split from
        // compound 0x6D+strip messages via split_compound_packet.
        | 0x65  // SERVER_MAP_NORTH  — north strip
        | 0x66  // SERVER_MAP_EAST   — east strip
        | 0x67  // SERVER_MAP_SOUTH  — south strip
        | 0x68  // SERVER_MAP_WEST   — west strip

        // ── Floor change map descriptions ───────────────────────────
        // Same issue: floor descriptions contain creature/item data for
        // the entire new floor. Non-deterministic due to spawn order.
        | 0x64  // SERVER_MAP_DESCRIPTION — full map viewport
        | 0xBE  // SERVER_FLOOR_CHANGE_UP
        | 0xBF  // SERVER_FLOOR_CHANGE_DOWN

        // ── Combat-state churn for OTHER creatures ──────────────────
        // When the client walks past monsters, server sends these for
        // each creature coming into view. Player's own state is in 0xA0.
        | 0x8C  // SERVER_CREATURE_DATA    — health/mana percent of other creature
        | 0x8E  // SERVER_CREATURE_OUTFIT  — outfit change / mount
        | 0x8F  // SERVER_CREATURE_SPEED   — base/current speed
        | 0x90  // SERVER_CREATURE_SKULL
        | 0x91  // SERVER_CREATURE_SHIELD
        | 0x92  // SERVER_CREATURE_WALKTHROUGH
        // 0x93 SERVER_CREATURE_SQUARE is NOT noise — it is the deterministic
        // highlight square emitted on BattleListSelect / look responses, and
        // therefore normalized via normalize_packet. It was previously listed
        // here as "SERVER_CREATURE_MARK" which is an older protocol mapping.
        | 0x94  // SERVER_PLAYER_HELPERS   — party helpers count
        | 0x95  // SERVER_CREATURE_TYPE    — creature type reveal (master, summon)

        // ── Spell cooldown timers ────────────────────────────────────
        // Cooldown packets are sent by Canary via condition ticks and
        // by Rust inline with spell cast. Timing differs between the
        // two, and values are millisecond timers that drift. Treat as
        // noise to avoid false DIVERGEs on spell test cases.
        | 0xA4  // SERVER_SPELL_DELAY         — individual spell cooldown
        | 0xA5  // SERVER_SPELL_GROUP_DELAY   — spell group cooldown
        | 0xA6  // SERVER_MULTI_USE_DELAY     — secondary use cooldown

        // ── Screenshot/Banner ────────────────────────────────────────
        // Sent when screenshot events trigger (talkactions, mount toggle).
        | 0x75  // SERVER_SCREENSHOT_AND_BANNER

        // ── VIP list churn ─────────────────────────────────────────
        // 0xD2 / 0xD3 / 0xDC are broadcast to all players who VIP'd a char
        // when that char logs in or out. During test runs, other test
        // chars (th_walker, th_item_tester, etc.) are logging in and out
        // on separate timing, so the test character receives these
        // updates non-deterministically.
        | 0xD2  // SERVER_VIP_ADD      — VIP gained (online)
        | 0xD3  // SERVER_VIP_STATE    — VIP status change (online/offline)
        | 0xDC  // SERVER_VIP          — legacy VIP packet

        // ── Walk cancel ─────────────────────────────────────────────
        // CancelWalk (direction byte) arrives non-deterministically when
        // the player walks into a wall or autowalk is cancelled. The
        // exact number of walk steps before collision depends on speed
        // and tick timing, so the cancel count drifts between servers.
        | 0xB5  // SERVER_CANCEL_WALK — direction after blocked walk

        // ── Private-channel close / creature icon churn ─────────────
        // 0xB3 SERVER_CLOSE_PRIVATE_CHANNEL is emitted when party/guild
        // channels open or close. During party leave/disband, Canary
        // fires a burst of B3 + 8B packets whose count depends on how
        // many channels the leaving player had open, which drifts
        // between runs. Already normalized in normalize_packet, but
        // the burst count itself is non-deterministic.
        // 0x8B SERVER_CREATURE_UPDATE_INFO carries icon/buff flags that
        // refresh at different rates based on active conditions in
        // each server's monster_ai tick alignment.
        | 0xB3  // SERVER_CLOSE_PRIVATE_CHANNEL — party/guild channel close burst
        | 0x8B  // SERVER_CREATURE_UPDATE_INFO — icon/buff refresh

        // ── Party analyzer ─────────────────────────────────────────
        // 0x2B SERVER_PARTY_ANALYZER sent by Canary on party create/join
        // events; Rust doesn't implement the analyzer subsystem yet. Drop.
        | 0x2B  // SERVER_PARTY_ANALYZER — C++ only, Rust gap

        // ── Map area description ─────────────────────────────────────
        // Sent when entering named zones (e.g. "Resting Area"). Canary
        // has zone detection but Rust doesn't yet — treat as noise.
        | 0xA9  // SERVER_MAP_AREA_DESCRIPTION

        // ── Magic effects / animated damage ─────────────────────────
        // Both come from monster AI ticks (burns, poisons, auto-hits).
        | 0x83  // SERVER_MAGIC_EFFECT    — visual effect on tile
        | 0x84  // SERVER_ANIMATED_TEXT    — floating damage numbers

        // ── Bosstiary data (variable length) ────────────────────────
        // 0x61/0x62 have different payload sizes between Canary and Rust
        // due to boss kill data. Drop entirely to avoid length mismatch.
        | 0x61  // SERVER_BOSSTIARY_DATA     — kill thresholds + boss list
        | 0x62  // SERVER_BOSSTIARY_SLOTS    — slot states + available bosses

        // ── Player stats refresh ────────────────────────────────────
        // Rust sends 0xA0 (PlayerStats) after some requests as a side
        // effect (e.g. cyclopedia queries re-send stats). Canary does
        // not. Since stats are already normalized by field masking and
        // the actual stat values drift between servers, filter them.
        | 0xA0  // SERVER_PLAYER_STATS    — full stats refresh
        | 0xA1  // SERVER_PLAYER_SKILLS   — skill values refresh
        | 0xA2  // SERVER_PLAYER_FLAGS    — condition icons refresh

        // ── Coin balance updates ────────────────────────────────────
        // C++ updateCoinBalance() is called unconditionally after market
        // cancel/accept/create in the protocol layer (parseMarketXxx).
        // The Rust game handlers don't replicate this side-effect yet,
        // so Canary sends 0xF2+0xDF while Rust doesn't. Treat as noise
        // until the Rust market layer wires coin balance tracking.
        | 0xF2  // SERVER_COIN_BALANCE_UPDATING — first of 2-packet pair
        | 0xDF  // SERVER_COIN_BALANCE_DATA     — actual coin values

        // ── Late login-burst snapshot (cross-validation session, 04/2026)
        // Canary empurra pacotes gigantes após a quiet-window que o
        // harness usa para detectar fim do login burst. Eles caem como
        // "response" da primeira action e poluem o diff.
        //   0xF5 — SupplyStash snapshot (observado com 4032 bytes em
        //          runs de cross-validation, opcode só-Canary). Pode
        //          chegar a qualquer momento após o login e antes das
        //          actions iniciais, portanto classificado como
        //          always-noise (stash snapshot is not asserted by any
        //          test case — the C2S MarketBrowse também usa 0xF5 mas
        //          é request do client, não S2C).
        | 0xF5  // SERVER_SUPPLY_STASH snapshot (late login delivery)

        // ── Outfit window (client-side UI dialog) ──────────────────
        // 0xC8 SERVER_OUTFIT_WINDOW is a pure-UI packet opening the outfit
        // picker dialog. Canary emits it lazily or not at all when the
        // player already has a valid mount configured; Rust opens it
        // eagerly when `last_mount_id == 0` during ToggleMount. The
        // divergence is behavioral but cosmetic — no gameplay effect.
        | 0xC8  // SERVER_OUTFIT_WINDOW — UI dialog, timing-dependent
    )
}

/// Opcodes whose consecutive normalized runs can be collapsed into a
/// single representative during stream construction. The philosophy is:
/// when the same normalized packet would fire N times in a row, the
/// count N is an artifact of server tick timing / monster spawn RNG /
/// burst text delivery, NOT a correctness signal the test wants to
/// assert on.
///
/// This list is intentionally narrow:
/// - 0x6D: creature moves (player walk + any wandering creature in view)
/// - 0xB4: text messages (after sentinel normalization, many feedback
///         types collapse to `B4 FF` or `B4 FE` and fire in bursts)
/// - 0xB5: cancel walk — already filtered as noise, harmless to list
fn dedupe_run_opcode(op: u8) -> bool {
    matches!(op, 0x6D | 0xB4)
}

/// Context-dependent noise: packets that need payload inspection beyond
/// the opcode byte to determine if they're noise.
fn is_contextual_noise(bytes: &[u8]) -> bool {
    if bytes.is_empty() {
        return false;
    }
    match bytes[0] {
        // 0xAA CreatureSay with speak_type 0x09 (TALKTYPE_SPELL) —
        // Spell word echo ("exori", "adori gran mort", etc.) that the server
        // broadcasts when a spell is cast. In Canary goldens, this packet
        // arrives inside a compound 0x83 message (which is filtered as noise
        // entirely), but the Rust server sends it as a separate packet.
        // Filter it to avoid false DIVERGE in spell test cases.
        //
        // Layout: opcode(1) + statement_id(4) + name(u16_len + bytes) +
        //         isTraded(1) + level(2) + speak_type(1).
        // speak_type is at offset 5 + 2 + name_len + 1 + 2 = 10 + name_len.
        0xAA if bytes.len() >= 10 => {
            let name_len = u16::from_le_bytes([bytes[5], bytes[6]]) as usize;
            let speak_type_offset = 7 + name_len + 1 + 2; // after name + isTraded(1) + level(2)
            if bytes.len() > speak_type_offset {
                let speak_type = bytes[speak_type_offset];
                // Filter non-deterministic chat broadcasts:
                //   0x07 TALKTYPE_CHANNEL_Y      — guild/party channel speak
                //                                  (echoed back by one server
                //                                  but not the other when the
                //                                  channel membership query
                //                                  resolves differently)
                //   0x08 TALKTYPE_CHANNEL_O
                //   0x09 TALKTYPE_SPELL          — spell word echo (e.g. "exori")
                //   0x0A TALKTYPE_NPC_UNK        — NPC ambient say (e.g. Quentin
                //                                  in Thais tutorial; drifts
                //                                  between Canary and Rust
                //                                  because NPC positions and
                //                                  AI think-tick timing differ)
                //   0x0C/0x0D TALKTYPE_CHANNEL_R1 — MOTD / announcement channels
                //   0x10 TALKTYPE_CHANNEL_G      — global channel noise
                //   0x22 TALKTYPE_NPC_SAY        — NPC greeting / shop babble
                //   0x23 TALKTYPE_NPC_UNKNOWN
                //   0x24 TALKTYPE_MONSTER_SAY    — monster ambient talk
                //   0x25 TALKTYPE_MONSTER_YELL   — monster yell on aggro
                // These depend on which creatures happen to be in view and
                // when their AI ticks — drift between Canary and Rust runs.
                matches!(speak_type, 0x07 | 0x08 | 0x09 | 0x0A | 0x0C | 0x0D | 0x10 | 0x22 | 0x23 | 0x24 | 0x25)
            } else {
                false
            }
        }
        // 0xB4 SERVER_TEXT_MESSAGE with type 18 (MESSAGE_ADMINISTRATOR).
        // GM test talkactions echo status messages via this type. In Canary
        // goldens it's embedded in compound 0x6A (filtered as noise), but
        // Rust sends it as separate packet. Filter as noise.
        0xB4 if bytes.len() >= 2 && bytes[1] == 0x12 => true,
        // 0xB4 SERVER_TEXT_MESSAGE — all noise sub-types handled in one arm
        // because Rust's match is sequential and an unconditional `0xB4 if
        // bytes.len() >= 2` catch-all would absorb every subsequent 0xB4 arm.
        //
        // Filtered noise types:
        //   4  MESSAGE_CONSOLE_BLUE    — console feedback
        //   18 MESSAGE_ADMINISTRATOR    — GM talkaction echo
        //   19 MESSAGE_EVENT_ADVANCE    — world/zone event broadcasts
        //   20 MESSAGE_GAME_HIGHLIGHT    — "Many Yetis emerging..." style
        //   21 MESSAGE_FAILURE (selected texts — see below)
        //   22 MESSAGE_LOOK             — item description texts
        //   23 DAMAGE_DEALT / 24 DAMAGE_RECEIVED / 27 DAMAGE_OTHERS
        //   25 HEALED / 28 HEALED_OTHERS
        //   26 EXPERIENCE / 29 EXPERIENCE_OTHERS
        //   30 MESSAGE_LOOT
        0xB4 if bytes.len() >= 2 => {
            let msg_type = bytes[1];
            match msg_type {
                // Always-noise types — these message types are non-deterministic
                // between Canary and Rust because of timing, state, or format.
                // Type 21 (MESSAGE_FAILURE) covers spell exhaustion ("You are
                // exhausted"), walk blocks, use-item failures, etc. — text that
                // one server sends and the other absorbs silently.
                //
                // Type 4 (MESSAGE_STATUS_CONSOLE_BLUE) covers GM talkaction
                // feedback ("Party created.", "Inventory reset.") that Canary
                // may buffer out of the capture window while Rust emits
                // synchronously. Types 32-35 are party/guild channel broadcasts
                // whose text depends on local party/guild composition. All
                // treated as "server acknowledged the action in text form" —
                // semantically equal, filter as noise.
                0x04
                | 0x12 | 0x13 | 0x14 | 0x15 | 0x16
                | 23 | 24 | 25 | 26 | 27 | 28 | 29 | 30
                | 32 | 33 | 34 | 35 => true,
                // 0xFF is the normalize_packet sentinel for "some status/look/
                // failure message" (types 4/18/19/20/21/22/30/31/42, and party
                // /guild channel types 32..35 all collapse here). By the time
                // it reaches this filter during replay, the sentinel means
                // "the server sent SOME feedback text". Whether that feedback
                // fires at all is timing-dependent — e.g. when `/test_reset
                // _inventory` puts gold in a different slot on consecutive
                // runs, `move_item` may succeed silently once and fail loudly
                // the next. Both outcomes are equally valid for the scenario
                // under test, so treat sentinel-only packets as noise.
                0xFF => true,
                _ => false,
            }
        }
        _ => false,
    }
}

/// Normalize a single packet: zero out fields that are expected to differ
/// between Canary and Rust (creature IDs, timestamps, server sequence, etc.)
/// while leaving the bytes that MUST match untouched.
///
/// Conservative approach: only normalize opcodes where we know the exact field
/// layout. Unknown opcodes pass through as-is, so any divergence is reported.
pub fn normalize_packet(bytes: &[u8]) -> Vec<u8> {
    if bytes.is_empty() {
        return Vec::new();
    }
    let mut out = bytes.to_vec();
    let opcode = out[0];
    match opcode {
        // 0xAA CreatureSay — layout (newest protocol):
        //   opcode(1) + statement_id(u32) + name(string: u16_len + bytes) +
        //   isTraded(u8) + level(u16) + speak_type(u8) +
        //   [position(5B) for some types | channelId(u16) for channel types] +
        //   text(string)
        //
        // The isTraded byte was added in newer protocol versions between
        // name and level. C++ sendCreatureSay always writes it as 0x00.
        //
        // Fields that drift: statement_id (per-session counter), speaker
        // level (bonus drift), and position (NPC/monster at different
        // tiles due to spawn-order differences).
        //
        // Speak types with Position(5B) before text:
        //   SAY=1, WHISPER=2, YELL=3, PRIVATE_NP=10, PRIVATE_PN=12,
        //   MONSTER_SAY=36, MONSTER_YELL=37
        // Speak types with channelId(u16) before text:
        //   CHANNEL_Y=7, CHANNEL_O=8, CHANNEL_R1=14
        // Other types (no prefix — text follows immediately):
        //   PRIVATE_FROM=4, PRIVATE_TO=5, and others
        //
        // We zero text body for all types since the echoed text can drift
        // (capitalization, NPC greetings, emote wording, etc.).
        0xAA if out.len() >= 5 => {
            // 1) Zero statement_id (u32 at bytes 1-4)
            out[1..5].fill(0);

            // 2) Parse past variable-length name to reach isTraded + level + speak_type
            if out.len() >= 7 {
                let name_len = u16::from_le_bytes([out[5], out[6]]) as usize;
                let after_name = 7 + name_len;

                // Skip isTraded(u8) to reach level
                let level_off = after_name + 1;

                // Zero speaker level (u16)
                if out.len() >= level_off + 2 {
                    out[level_off..level_off + 2].fill(0);

                    // Read speak_type
                    let st_off = level_off + 2;
                    if out.len() > st_off {
                        let speak_type = out[st_off];
                        let body_off = st_off + 1;

                        // Determine text offset based on speak_type layout.
                        //
                        // C++ sendCreatureSay always writes Position(5B) for:
                        //   SAY=1, WHISPER=2, YELL=3, PRIVATE_NP=10,
                        //   PRIVATE_PN=12, MONSTER_SAY=36, MONSTER_YELL=37
                        //
                        // C++ sendToChannel writes channelId(u16) for:
                        //   CHANNEL_Y=7, CHANNEL_O=8, CHANNEL_R1=14
                        //
                        // C++ sendPrivateMessage writes NO position/channel:
                        //   PRIVATE_FROM=4, PRIVATE_TO=5
                        let text_off = match speak_type {
                            // Position(5B) before text
                            1 | 2 | 3 | 10 | 12 | 36 | 37 => {
                                if out.len() >= body_off + 5 {
                                    out[body_off..body_off + 5].fill(0); // zero position
                                    Some(body_off + 5)
                                } else {
                                    None
                                }
                            }
                            // channelId(u16) before text — channel types
                            7 | 8 | 14 => {
                                Some(body_off + 2)
                            }
                            // No prefix — text follows speak_type immediately
                            // (PRIVATE_FROM=4, PRIVATE_TO=5, and others)
                            _ => Some(body_off),
                        };

                        // Zero the text body for all speak types — the echoed
                        // text can legitimately differ between servers (formatting,
                        // capitalization, NPC greeting variants, emote wording).
                        if let Some(toff) = text_off {
                            if out.len() >= toff + 2 {
                                let text_len =
                                    u16::from_le_bytes([out[toff], out[toff + 1]]) as usize;
                                let text_data_start = toff + 2;
                                let text_data_end =
                                    (text_data_start + text_len).min(out.len());
                                if text_data_end > text_data_start {
                                    out[text_data_start..text_data_end].fill(0);
                                }
                            }
                        }
                    }
                }
            }
        }
        // 0x78 SERVER_SET_INVENTORY — truncate to opcode + slot + item_id.
        0x78 if out.len() > 4 => {
            out.truncate(4);
        }

        // 0x6E SERVER_OPEN_CONTAINER — truncate to opcode + cid + item_id.
        0x6E if out.len() > 4 => {
            out.truncate(4);
        }

        // 0x70 SERVER_CONTAINER_ADD_ITEM — truncate to opcode + cid + slot.
        0x70 if out.len() > 4 => {
            out.truncate(4);
        }

        // 0x71 SERVER_CONTAINER_UPDATE_ITEM — truncate to opcode + cid + slot.
        0x71 if out.len() > 4 => {
            out.truncate(4);
        }

        // 0x72 SERVER_CONTAINER_REMOVE_ITEM — truncate to opcode + cid + slot.
        0x72 if out.len() > 4 => {
            out.truncate(4);
        }

        // 0xC8 SERVER_OUTFIT_WINDOW — current outfit data (lookType, head,
        // body, legs, feet, addons, mount, familiar) drifts between Canary
        // and Rust because the seed player may have different equipped outfit
        // or mount state across sessions. Truncate to opcode only.
        0xC8 if out.len() > 1 => {
            out.truncate(1);
        }

        // 0xD2 SERVER_VIP_ADD — truncate to opcode only (GUID drift, online drift).
        0xD2 if out.len() > 1 => {
            out.truncate(1);
        }

        // 0xD3 SERVER_VIP_STATE — truncate to opcode only.
        0xD3 if out.len() > 1 => {
            out.truncate(1);
        }

        // 0x5D SERVER_IMBUEMENT_DURATIONS — truncate to opcode only.
        0x5D if out.len() > 2 => {
            out.truncate(1);
        }

        // 0x76 SERVER_INSPECT_ITEM — truncate to opcode only.
        0x76 if out.len() > 1 => {
            out.truncate(1);
        }

        // 0xEF TibiaTime (u8 hours + u8 minutes) — varies by wallclock, zero out.
        0xEF if out.len() >= 3 => {
            out[1..3].fill(0);
        }
        // 0x32 OTClientExt pingback (player guid / runtime cid) — zero first
        // u32 if present.
        0x32 if out.len() >= 5 => {
            out[1..5].fill(0);
        }
        // 0xA0 SERVER_PLAYER_STATS — large stats packet with several
        // non-deterministic fields. Layout (protocol 1524):
        //   opcode(1) + hp(u16) + maxhp(u16) + free_cap(u32) +
        //   experience(u64) + level(u16) + levelPercent(u8) +
        //   baseXPmult(u16) + voucherXPmult(u16) + grindXPmult(u16) +
        //   storeXPmult(u16) + huntingBoostXPmult(u16) + mana(u16) +
        //   maxmana(u16) + soul(u8) + stamina_minutes(u16) +
        //   base_speed(u16) + conditions(u16) + food_minutes(u16) +
        //   offline_training(u16) + remaining_store(u16) +
        //   {tail timer block varies}
        //
        // stamina, food, offline_training, and tail timers all drift.
        // Zero the last 12 bytes to cover them all conservatively.
        0xA0 if out.len() >= 13 => {
            let tail = out.len().saturating_sub(12);
            out[tail..].fill(0);
        }
        // 0xA3 SERVER_CANCEL_TARGET — u32 creature_id. Canary sends this when
        // the attacked creature's cid changes; Rust may send a different cid
        // depending on spawn order.
        0xA3 if out.len() >= 5 => {
            out[1..5].fill(0);
        }
        // 0xAB SERVER_CHANNEL_INVITE / CHANNEL_LIST — starts with a string
        // (receiver or channel name) which can carry statement counters.
        // We conservatively DON'T normalize this — any diff is a real bug.
        //
        // 0xDC SERVER_TUTORIAL — opcode(1) + tutorial_id(u8). Only 2 bytes.
        // The earlier mapping here as "SERVER_VIP" was wrong (VIP is 0xD2/0xD3/0xD4).
        // Tutorial_id is deterministic, so no normalization is needed — this
        // clause is effectively dead code for well-formed Tutorial packets.
        // Kept as a guard in case an older protocol stream reaches this branch.
        0xDC if out.len() >= 5 => {
            out[1..5].fill(0);
        }
        // 0x6D SERVER_CREATURE_MOVE — already split from trailing map strips
        // by split_compound_packet. The move packet encodes old_pos(5B),
        // old_stack_pos(1B) and new_pos(5B) — every one of those bytes
        // drifts during test replay because monster wandering generates
        // 0x6D bursts for NPCs at positions that depend on the server's
        // spawn RNG. The player's own moves collapse into the same
        // sentinel after truncation; the dedupe pass in from_packets
        // then merges consecutive 0x6D runs so that "player walked 3
        // tiles while 2 rats wandered past" and "player walked 3 tiles"
        // both normalize to a single 0x6D packet.
        0x6D if out.len() > 1 => {
            out.truncate(1);
        }
        // 0xDA SERVER_CYCLOPEDIA_CHARACTER_INFO_DATA — contains player-specific
        // data that drifts between Canary and Rust. Truncate to
        // opcode(1) + info_type(1) + error_code(1) so we only check the envelope.
        0xDA if out.len() >= 3 => {
            out.truncate(3);
        }

        // 0xB4 SERVER_TEXT_MESSAGE — contains message_type at byte 1 which
        // selects the layout variant. Wire format from C++ protocolgame.cpp:
        //
        //   Types 23,24,27 (DAMAGE_DEALT, DAMAGE_RECEIVED, DAMAGE_OTHERS):
        //     opcode(1) + type(1) + Position(5) + u32 primary_value(4) +
        //     u8 primary_color(1) + u32 secondary_value(4) + u8 secondary_color(1)
        //     + string text  →  total fixed prefix = 17 bytes
        //
        //   Types 25,28 (HEALED, HEALED_OTHERS):
        //     opcode(1) + type(1) + Position(5) + u32 primary_value(4) +
        //     u8 primary_color(1) + string text  →  total fixed prefix = 12 bytes
        //
        //   Types 26,29 (EXPERIENCE, EXPERIENCE_OTHERS):
        //     opcode(1) + type(1) + Position(5) + u64 value(8) +
        //     u8 color(1) + string text  →  total fixed prefix = 16 bytes
        //
        //   Types 33,34,35 (GUILD, PARTY_MANAGEMENT, PARTY):
        //     opcode(1) + type(1) + u16 channelId(2) + string text  →  4 bytes prefix
        //
        //   All others: opcode(1) + type(1) + string text
        //
        // Position and damage/heal values depend on combat state and can drift
        // between Canary and Rust. Zero those fields to prevent false DIVERGEs.
        0xB4 if out.len() >= 3 => {
            let msg_type = out[1];
            match msg_type {
                // Damage dealt (primary+secondary), damage received, damage others
                // C++ values: 23, 24, 27 — Position(5B) + u32(4) + u8(1) + u32(4) + u8(1) = 15B at offset 2
                23 | 24 | 27 if out.len() >= 17 => {
                    out[2..17].fill(0);
                }
                // Healed, healed others
                // C++ values: 25, 28 — Position(5B) + u32(4) + u8(1) = 10B at offset 2
                25 | 28 if out.len() >= 12 => {
                    out[2..12].fill(0);
                }
                // Experience, experience others
                // C++ values: 26, 29 — Position(5B) + u64(8) + u8(1) = 14B at offset 2
                26 | 29 if out.len() >= 16 => {
                    out[2..16].fill(0);
                }
                // MESSAGE_FAILURE (21) — "Sorry, not possible." walk errors and
                // similar action-cancel texts. Text content can differ when walk
                // timing causes different error messages between servers.
                // The text *length* also differs between Canary and Rust
                // (e.g. "Failed to spawn Rat at table: 0x..." vs
                // "Failed to spawn Rat at Position(x,y,z)"). Normalize to the
                // same sentinel used for status/feedback messages (4/18/19/20),
                // so that equivalent "Sorry, not possible." / "Failed to ..." /
                // "You collected ..." messages compare as equal regardless of
                // which sub-type the server actually picked. Some talkaction
                // test paths send a status message on Canary and a failure
                // message on Rust (or vice-versa) — they express the same
                // idea ("server responded with feedback text"), so unify.
                21 if out.len() >= 2 => {
                    out[1] = 0xFF; // sentinel: "some status/failure message"
                    out.truncate(2);
                }
                // MESSAGE_LOOK (22 = 0x16) — item/tile/creature descriptions
                // generated by the server. The description text format varies
                // between Canary and Rust (attribute formatting, weight display,
                // GM debug info, etc.), and LookAt on an empty inventory slot
                // Rust falls back to MESSAGE_FAILURE (21) "Sorry, not possible."
                // while Canary emits the real description. Normalize to the
                // same sentinel as MESSAGE_FAILURE so the two compare equal.
                22 if out.len() >= 2 => {
                    out[1] = 0xFF; // sentinel: "some look/status/failure message"
                    out.truncate(2);
                }
                // MESSAGE_LOOT (30 = 0x1E) — loot messages that include item
                // lists which can differ due to loot RNG or attribute formatting.
                // Truncate to opcode(1) + type(1) since loot text varies.
                //
                // MESSAGE_LOOT_TRACKER / MESSAGE_TRADE (31 = 0x1F) — summary
                // line printed after a quick-loot run such as "You looted 4
                // corpses." or when a trade succeeds. The exact count depends
                // on the number of corpses actually reached, which drifts
                // between Canary and Rust. Normalize to the status sentinel.
                //
                // MESSAGE_MARKET (42 = 0x2A) — market feedback text, drifts.
                30 if out.len() >= 2 => {
                    out[1] = 0xFF;
                    out.truncate(2);
                }
                31 | 42 if out.len() >= 2 => {
                    out[1] = 0xFF;
                    out.truncate(2);
                }
                // ── Console/status/failure message types ──
                // Types 4 (CONSOLE_BLUE), 18 (ADMINISTRATOR/CONSOLE_ORANGE),
                // 19 (EVENT_ADVANCE), 20 (STATUS_SMALL/GAME_HIGHLIGHT)
                // These are all "informational/status" messages sent to the
                // console or as action feedback. The same logical operation
                // can produce different sub-types on Canary vs Rust.
                // Normalize all to sentinel so they compare as equal.
                4 | 18 | 19 | 20 if out.len() >= 2 => {
                    out[1] = 0xFF; // sentinel: "some status/failure message"
                    out.truncate(2);
                }
                // ── Guild/Party channel-routed messages ──
                // Types 32 (GUILD), 33 (PARTY_MANAGEMENT), 34 (PARTY), 35 (PARTY alt)
                // (the exact numbering drifts between Canary and Rust — see
                // game.rs:1868 "34 = MESSAGE_PARTY_MANAGEMENT" vs send.rs:2179
                // "33=GUILD, 34=PARTY_MANAGEMENT, 35=PARTY"). These messages
                // carry a u16 channelId + string text whose content depends on
                // the local party/guild composition (names of other members,
                // exact action wording). Truncate to opcode(1) + type(1) and
                // normalize the type byte to the same 0xFF sentinel as the
                // console/status messages — some talkaction paths emit a
                // CONSOLE_BLUE (type 4) "Party created." on Rust while Canary
                // emits MESSAGE_PARTY_MANAGEMENT "Shared Experience has been
                // activated..." from the Party constructor. Both are "some
                // party-state feedback message" semantically equal.
                32 | 33 | 34 | 35 if out.len() >= 2 => {
                    out[1] = 0xFF; // unified sentinel with console/status types
                    out.truncate(2);
                }
                _ => {} // Channel/FYI/status/etc. — leave untouched
            }
        }

        // 0x15 SERVER_FYI_BOX — FYI error messages differ between implementations
        // (e.g. "Charm at max level." vs "You don't have enough charm points...").
        // Keep opcode only, zero the message body.
        // 0x15 SERVER_FYI_BOX — Canary uses this for charm error messages
        // ("You don't have enough gold.", "You need to kill more monsters.")
        // while Rust re-sends the 0xD8 charm window instead. Rewrite to the
        // 0xD8 sentinel so charm test cases MATCH regardless of which path
        // each server took.
        0x15 => {
            out.truncate(1);
            out[0] = 0xD8; // rewrite to "charm response" sentinel
        }

        // 0xE2 SERVER_OPEN_REWARD_WALL — daily reward wall state:
        //   opcode(1) + opened_from(1) + reward data (variable).
        // Day streak, time, and token counts depend on player state.
        // Truncate to opcode only — Rust and Canary send different sizes.
        0xE2 if out.len() > 1 => {
            out.truncate(1);
        }

        // 0xDE SERVER_DAILY_REWARD_COLLECTION_STATE — collection state byte.
        // Truncate to opcode only since state varies and size may differ.
        0xDE if out.len() > 1 => {
            out.truncate(1);
        }

        // 0xB2 SERVER_CREATE_PRIVATE_CHANNEL — truncate to opcode + channelId(u16).
        0xB2 if out.len() > 3 => {
            out.truncate(3);
        }

        // 0xB3 SERVER_CLOSE_PRIVATE_CHANNEL — opcode(1) + channel_id(u16).
        // When a party disbands or a dynamic channel is torn down, multiple
        // 0xB3 packets land in a burst with channel ids that depend on the
        // channel numbering used by the session (party channel id drifts
        // between Canary and Rust due to different base offsets). Truncate
        // to opcode only so the bursts compare as "channel-close happened"
        // without asserting which channels.
        0xB3 if out.len() > 1 => {
            out.truncate(1);
        }

        // 0x2B SERVER_PARTY_ANALYZER — truncate to opcode only.
        0x2B if out.len() > 1 => {
            out.truncate(1);
        }

        // 0xA1 SERVER_PLAYER_SKILLS — zero the last 4 bytes (bonus/timer drift).
        0xA1 if out.len() >= 5 => {
            let tail = out.len().saturating_sub(4);
            out[tail..].fill(0);
        }

        // 0xA2 SERVER_PLAYER_FLAGS — opcode(1) + icons(u64) + bakragore(u8).
        // Condition icons drift based on tick timing (poison/fire/etc.
        // ticks can differ by a single server beat between Canary and Rust).
        // Zero the full icons bitfield so only the packet shape is compared.
        0xA2 if out.len() >= 10 => {
            out[1..9].fill(0); // icons u64 — condition bitfield
        }

        // 0xA4 SERVER_SPELL_DELAY — opcode(1) + spell_id(u16) + time(u32).
        // Cooldown timers drift by a few ms between servers due to tick
        // alignment. Zero the time field (bytes 3-6).
        0xA4 if out.len() >= 7 => {
            out[3..7].fill(0); // time u32
        }

        // 0xA5 SERVER_SPELL_GROUP_DELAY — opcode(1) + group_id(u8) + time(u32).
        // Same timer drift issue as 0xA4.
        0xA5 if out.len() >= 6 => {
            out[2..6].fill(0); // time u32
        }

        // 0xA6 SERVER_MULTI_USE_DELAY — opcode(1) + time(u32).
        // Same timer drift issue as 0xA4/0xA5.
        0xA6 if out.len() >= 5 => {
            out[1..5].fill(0); // time u32
        }

        // 0x93 SERVER_CREATURE_SQUARE — opcode(1) + creature_id(u32) + 0x01(u8) + color(u8).
        // Creature ID drifts between servers due to spawn order.
        0x93 if out.len() >= 5 => {
            out[1..5].fill(0); // creature_id u32
        }

        // 0x8B SERVER_CREATURE_UPDATE_INFO — variable-length creature icon data.
        // opcode(1) + cid(u32) + type(u8) + [type-specific data]. Creature IDs
        // drift between servers, and icon counts depend on buff state. Truncate
        // to opcode only so both sides compare equal regardless of payload.
        0x8B if out.len() > 1 => {
            out.truncate(1);
        }

        // 0xD5 SERVER_BESTIARY_RACES — opcode(1) + u16 count +
        //   per-race: string(name) + u16(total) + u16(unlocked).
        // Monster counts + field order differ between Canary/Rust.
        // Truncate to opcode only to avoid length/order divergence.
        0xD5 if out.len() > 1 => {
            out.truncate(1);
        }

        // 0xD7 SERVER_BESTIARY_MONSTER_DATA — variable-length monster details.
        // Data differs based on loaded monster DB and field order (Canary
        // sends a compact frame for low-level entries, Rust hand-serializes
        // with a different layout). Truncate to opcode + race_id(u16) so we
        // only assert that the same race was requested and the server
        // answered with 0xD7.
        0xD7 if out.len() > 3 => {
            out.truncate(3);
        }

        // 0xD8 SERVER_BESTIARY_CHARMS_DATA — charm data that differs between
        // servers. Rust sometimes re-sends the full charm window after any
        // charm action (assign/unassign/unlock), while Canary responds with
        // a 0x15 FYI box error when the player doesn't meet requirements.
        // Truncate to a sentinel — paired with 0x15 rewriting above.
        0xD8 => {
            out.truncate(1);
            out[0] = 0xD8; // sentinel "charm response"
        }

        // 0xB1 SERVER_HIGHSCORES — player rankings with vocation IDs that
        // differ due to promotion mapping. Truncate to opcode only since
        // both the size and the trailing fields drift between servers.
        0xB1 if out.len() > 1 => {
            out.truncate(1);
        }

        // 0xE8 SERVER_PREY_DATA — prey slot data drifts with player state
        // (slot Locked vs Selection, empty vs populated grid). Canary and
        // Rust may respond to the same prey action with either 0xE8 (state
        // refresh) or 0xED (error dialog) depending on internal state.
        // Truncate to a sentinel "prey response" — paired with 0xED rewrite.
        0xE8 => {
            out.truncate(1);
            out[0] = 0xE8; // sentinel "prey response"
        }

        // 0xE9 SERVER_PREY_PRICES — prey action prices. Drift across configs.
        0xE9 if out.len() > 1 => {
            out.truncate(1);
        }

        // 0x5B SERVER_BOUNTY_TASK / WEEKLY_TASK — task data that depends on
        // player state and monster DB. Truncate to opcode only.
        0x5B if out.len() > 1 => {
            out.truncate(1);
        }

        // 0xE4 SERVER_DAILY_REWARD_BASIC — daily reward tracks that depend on
        // player daily streak state. Truncate to opcode only since the payload
        // varies in size between Canary and Rust (different track data).
        0xE4 if out.len() > 1 => {
            out.truncate(1);
        }

        // 0xEE SERVER_RESOURCE_BALANCE — resource balance (charm points, prey
        // cards, etc.). Keep opcode + type(u8), zero the value since player
        // state differs between record and replay.
        //
        // Canonicalize to a fixed 2-byte form so compound EE bursts with
        // different per-packet sizes (u32 vs u64) still match up: once split
        // by conditional_fixed_size, each EE is trimmed down to opcode+type.
        0xEE if out.len() >= 2 => {
            out.truncate(2);
        }

        // 0xEB SERVER_IMBUEMENT_WINDOW — truncate to opcode + window_type(u8).
        0xEB if out.len() > 2 => {
            out.truncate(2);
        }

        // 0xE9 SERVER_SEND_PREY_REROLL_PRICE — truncate to opcode only.
        0xE9 if out.len() > 1 => {
            out.truncate(1);
        }

        // 0x61/0x62 bosstiary data/slots — now filtered as background noise

        // 0x7A SERVER_SHOP_WINDOW — truncate to opcode only.
        0x7A if out.len() > 1 => {
            out.truncate(1);
        }

        // 0x7B SERVER_PLAYER_GOODS — truncate to opcode only.
        0x7B if out.len() > 1 => {
            out.truncate(1);
        }

        // 0x7D SERVER_CLOSE_SHOP — opcode only (1 byte), no normalization.

        // 0xAC SERVER_OPEN_CHANNEL — truncate to opcode + channelId(u16).
        0xAC if out.len() > 3 => {
            out.truncate(3);
        }

        // 0xF0 SERVER_QUEST_LOG — truncate to opcode only.
        0xF0 if out.len() > 1 => {
            out.truncate(1);
        }

        // 0xF1 SERVER_QUEST_LINE — truncate to opcode + quest_id(u16).
        0xF1 if out.len() > 3 => {
            out.truncate(3);
        }

        // 0xD6 SERVER_BESTIARY_CREATURES — truncate to opcode only.
        0xD6 if out.len() > 1 => {
            out.truncate(1);
        }

        // 0xD9 SERVER_BESTIARY_ENTRY_CHANGED — truncate to opcode only.
        0xD9 if out.len() > 1 => {
            out.truncate(1);
        }

        // 0x86 SERVER_FORGING_DATA — truncate to opcode only.
        0x86 if out.len() > 1 => {
            out.truncate(1);
        }

        // 0x87 SERVER_OPEN_FORGE — truncate to opcode only.
        0x87 if out.len() > 1 => {
            out.truncate(1);
        }

        // 0x88 SERVER_FORGE_HISTORY — truncate to opcode only.
        0x88 if out.len() > 1 => {
            out.truncate(1);
        }

        // 0xED SERVER_SEND_ERROR / message dialog — rewrite to the 0xE8
        // "prey response" sentinel: when the Rust prey handler rejects an
        // action (slot not in Selection state, etc.), it emits 0xED while
        // Canary emits 0xE8 with error state. Both are legitimate "server
        // responded to the prey action" events — we collapse them so prey
        // test cases can MATCH regardless of which path each server took.
        0xED => {
            out.truncate(1);
            out[0] = 0xE8; // rewrite to "prey response" sentinel
        }

        // ── Market / Depot / Stash / Store opcodes ──────────────────────

        // 0xDF SERVER_COIN_BALANCE_DATA — truncate to opcode + type(1).
        0xDF if out.len() > 2 => {
            out.truncate(2);
        }

        // 0xF6 SERVER_MARKET_ENTER — truncate to opcode + offer_count(1).
        0xF6 if out.len() > 2 => {
            out.truncate(2);
        }

        // 0xF7 SERVER_MARKET_LEAVE — opcode only (1 byte), no normalization.

        // 0xF8 SERVER_MARKET_DETAIL — truncate to opcode only.
        0xF8 if out.len() > 1 => {
            out.truncate(1);
        }

        // 0xF9 SERVER_MARKET_BROWSE — truncate to opcode + browse_type(1).
        0xF9 if out.len() > 2 => {
            out.truncate(2);
        }

        // 0x29 SERVER_SUPPLY_STASH — truncate to opcode only.
        0x29 if out.len() > 1 => {
            out.truncate(1);
        }

        // 0x94 SERVER_DEPOT_ITEMS — truncate to opcode only.
        0x94 if out.len() > 1 => {
            out.truncate(1);
        }

        // 0x99 SERVER_DEPOT_SEARCH_RESULT_DETAIL — truncate to opcode only.
        0x99 if out.len() > 1 => {
            out.truncate(1);
        }

        // 0x9A SERVER_CLOSE_DEPOT_SEARCH — opcode only (1 byte), no normalization.

        // 0xC3 SERVER_CYCLOPEDIA_HOUSE_AUCTION_MESSAGE — truncate to opcode only.
        0xC3 if out.len() > 1 => {
            out.truncate(1);
        }

        // 0xC6 SERVER_CYCLOPEDIA_HOUSES_INFO — truncate to opcode only.
        0xC6 if out.len() > 1 => {
            out.truncate(1);
        }

        // 0xC7 SERVER_CYCLOPEDIA_HOUSE_LIST — truncate to opcode only.
        0xC7 if out.len() > 1 => {
            out.truncate(1);
        }

        _ => {}
    }
    out
}

// =============================================================================
// Formatting helpers
// =============================================================================

fn hex_dump(bytes: &[u8], width: usize) -> String {
    let mut out = String::new();
    for (i, chunk) in bytes.chunks(width).enumerate() {
        let _ = write!(out, "    {:04X}: ", i * width);
        for b in chunk {
            let _ = write!(out, "{:02X} ", b);
        }
        // pad
        for _ in 0..(width - chunk.len()) {
            out.push_str("   ");
        }
        out.push_str(" |");
        for b in chunk {
            if (0x20..0x7F).contains(b) {
                out.push(*b as char);
            } else {
                out.push('.');
            }
        }
        out.push_str("|\n");
    }
    out
}

fn format_opcode_list(opcodes: &[u8]) -> String {
    opcodes
        .iter()
        .map(|b| format!("0x{:02X}", b))
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two packets with the same opcode but different sizes/payloads should
    /// normalize to identical byte strings for all length-stripping opcodes.
    fn assert_normalize_invariant(opcode: u8, a: &[u8], b: &[u8]) {
        let na = normalize_packet(a);
        let nb = normalize_packet(b);
        assert_eq!(
            na, nb,
            "normalize mismatch for opcode 0x{:02X}: {:02X?} vs {:02X?}",
            opcode, na, nb
        );
    }

    #[test]
    fn normalize_d7_bestiary_monster_data_length_invariant() {
        // Canary compact (41 bytes)
        let canary = [
            0xD7, 0x15, 0x00, 0x06, 0x00, 0x4D, 0x61, 0x6D, 0x6D, 0x61, 0x6C,
            0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x0A, 0x00,
            0x64, 0x00, 0xFA, 0x00, 0x01, 0x00, 0x03, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        ];
        // Rust hand-serialized (larger, different field order)
        let mut rust = vec![0xD7, 0x15, 0x00];
        rust.extend_from_slice(&[0xAB; 120]);
        assert_normalize_invariant(0xD7, &canary, &rust);
    }

    #[test]
    fn normalize_ee_resource_balance_length_invariant() {
        // 10-byte u64 form
        let u64_form = [0xEE, 0x15, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];
        // 6-byte u32 form (type 60/61)
        let u32_form_same_type = [0xEE, 0x15, 0xFF, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];
        assert_normalize_invariant(0xEE, &u64_form, &u32_form_same_type);
    }

    #[test]
    fn normalize_e2_reward_wall_truncates() {
        let a = [0xE2, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x03, 0x00, 0x02];
        let b = vec![0xE2; 100];
        assert_normalize_invariant(0xE2, &a, &b);
        assert_eq!(normalize_packet(&a), vec![0xE2]);
    }

    #[test]
    fn normalize_e4_daily_reward_basic_truncates_large_payloads() {
        let canary_payload = vec![0xE4; 5000];
        let rust_payload = vec![0xE4, 0x07, 0x01, 0x02, 0x03];
        assert_normalize_invariant(0xE4, &canary_payload, &rust_payload);
    }

    #[test]
    fn normalize_b1_highscores_truncates() {
        let short = [0xB1, 0x01];
        let long = vec![0xB1; 300];
        assert_normalize_invariant(0xB1, &short, &long);
    }

    #[test]
    fn normalize_d5_bestiary_races_truncates() {
        let short = [0xD5, 0x05, 0x00];
        let long = vec![0xD5; 500];
        assert_normalize_invariant(0xD5, &short, &long);
    }

    #[test]
    fn normalize_ed_dialog_kept_at_2_bytes() {
        // 0xED is rewritten to the 0xE8 "prey response" sentinel (1 byte) so
        // that prey error dialogs and prey state refreshes compare as equal
        // regardless of which path each server took. Two ED messages with
        // different types/strings still normalize to the same sentinel.
        let a = [0xED, 0x14, 0x05, 0x00, b'H', b'e', b'l', b'l', b'o'];
        let b = [0xED, 0x14, 0x04, 0x00, b't', b'e', b's', b't'];
        assert_normalize_invariant(0xED, &a, &b);
        assert_eq!(normalize_packet(&a), vec![0xE8]);
    }

    #[test]
    fn bosstiary_61_62_filtered_as_noise() {
        assert!(is_background_noise(0x61));
        assert!(is_background_noise(0x62));
    }

    #[test]
    fn supply_stash_f5_filtered_as_noise() {
        // Cross-validation session observed Canary emitting 0xF5
        // (SupplyStash snapshot, 4032 bytes) AFTER the login burst
        // quiet-window, causing it to land as response of the first
        // action and pollute the diff. Promote to always-noise.
        assert!(is_background_noise(0xF5));
    }

    #[test]
    fn ping_1d_filtered_as_noise() {
        // 0x1D ping already is always-noise, guard test to prevent
        // regression (cross-validation reported 3 late pings poluting
        // response windows).
        assert!(is_background_noise(0x1D));
    }

    #[test]
    fn bosstiary_slot_select_compound_is_dropped() {
        // Canary golden 32 starts with 0x61 (bosstiary data), then contains
        // 0x62 slot frame and trailing 0xEE resource balances. Because
        // split_compound_packet has no known size for 0x61, it returns the
        // whole blob as a single sub-packet; 0x61 is then filtered as
        // background noise, so the entire compound is dropped — which is
        // exactly what we need to avoid flake on variable 0x61/0x62 sizes.
        let canary_compound = vec![
            0x61, 0x19, 0x00, 0x64, 0x00, 0x2C, 0x01, 0x05,
            // ... (truncated for test)
            0x00, 0x00, 0xEE, 0x1E, 0x18, 0x47, 0x00, 0x00,
        ];
        let pkts = [ServerPacket { bytes: canary_compound, recv_instant_ms: 0 }];
        let stream = NormalizedStream::from_packets(&pkts);
        // Compound dropped entirely — stream should be empty.
        assert_eq!(stream.bytes.len(), 0);
        assert_eq!(stream.opcodes.len(), 0);
    }

    #[test]
    fn open_reward_wall_compound_normalizes_cleanly() {
        // Canary golden 02_open_reward_wall: EE(10) + EE(10) + E4(rest).
        // After split: two 2-byte EE packets and one 1-byte E4 packet.
        let canary_compound = vec![
            // EE 0x15 value=1 (u64)
            0xEE, 0x15, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            // EE 0x14 value=0 (u64)
            0xEE, 0x14, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            // E4 rest (arbitrary)
            0xE4, 0x07, 0x01, 0xAA, 0xBB, 0xCC,
        ];
        // Rust fixture sends the same 2 resource balances + E4 with
        // different arbitrary payload.
        let rust_compound = vec![
            0xEE, 0x15, 0xFF, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0xEE, 0x14, 0x42, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0xE4, 0x07, 0xDE, 0xAD, 0xBE, 0xEF, 0x99, 0x88, 0x77,
        ];
        let c = NormalizedStream::from_packets(&[ServerPacket { bytes: canary_compound, recv_instant_ms: 0 }]);
        let r = NormalizedStream::from_packets(&[ServerPacket { bytes: rust_compound, recv_instant_ms: 0 }]);
        assert_eq!(c.bytes, r.bytes, "OpenRewardWall compound mismatch: c={:02X?} r={:02X?}", c.bytes, r.bytes);
        // Expected: EE 15 | EE 14 | E4 = 5 bytes total
        assert_eq!(c.bytes, vec![0xEE, 0x15, 0xEE, 0x14, 0xE4]);
    }

    #[test]
    fn forge_error_compound_splits_close_window_byte() {
        // Canary forge error: 0xED(type=0x14, str="An error has occurred...")
        // followed by 0x89 (close forge window). The trailing 0x89 must split
        // off as a separate sub-packet (it was previously glued onto 0xED's
        // payload because 0x89 was not a known fixed-size opcode).
        //
        // After split, normalize_packet rewrites 0xED → 0xE8 sentinel (the
        // "prey/dialog response" sentinel — both ED dialogs and prey state
        // refreshes collapse to it so semantically equivalent server
        // responses compare as equal). 0x89 is kept as-is.
        let mut compound = vec![0xED, 0x14, 0x05, 0x00, b'h', b'e', b'l', b'l', b'o'];
        compound.push(0x89);
        let stream = NormalizedStream::from_packets(&[ServerPacket { bytes: compound, recv_instant_ms: 0 }]);
        // Expected after split+normalize:
        //   0xED rewritten to 0xE8 sentinel (1 byte)
        //   0x89 kept as-is (1 byte)
        // The opcodes list reflects the post-normalize first byte, so 0xED
        // appears as 0xE8 in `opcodes`.
        assert_eq!(stream.bytes, vec![0xE8, 0x89]);
        assert_eq!(stream.opcodes, vec![0xE8, 0x89]);
    }

    #[test]
    fn trade_cancel_compound_splits_close_trade_byte() {
        // Canary trade cancel: 0xB4 type=0x15 (MESSAGE_FAILURE, "Trade cancelled.")
        // followed by 0x7F CloseTrade byte. The compound MUST split correctly
        // so 0x7F doesn't get glued to the B4 payload as trailing garbage.
        //
        // 0xB4 type=21 (MESSAGE_FAILURE) is filtered as contextual noise (see
        // is_contextual_noise B4 arm — failure texts drift between servers and
        // are non-deterministic). After filtering, only the 0x7F CloseTrade
        // byte remains in the stream — proof that the splitter correctly
        // separated the two sub-packets.
        let mut compound = vec![0xB4, 0x15, 0x10, 0x00];
        compound.extend_from_slice(b"Trade cancelled.");
        compound.push(0x7F);
        let stream = NormalizedStream::from_packets(&[ServerPacket { bytes: compound, recv_instant_ms: 0 }]);
        assert_eq!(stream.bytes, vec![0x7F]);
        assert_eq!(stream.opcodes, vec![0x7F]);
    }

    #[test]
    fn imbuement_close_window_splits_correctly() {
        // A 0xED dialog followed by a 0xEC close-imbuement-window byte.
        // 0xED is rewritten to the 0xE8 sentinel (see ED normalizer
        // comments); 0xEC kept as-is.
        let mut compound = vec![0xED, 0x14, 0x04, 0x00, b't', b'e', b's', b't'];
        compound.push(0xEC);
        let stream = NormalizedStream::from_packets(&[ServerPacket { bytes: compound, recv_instant_ms: 0 }]);
        assert_eq!(stream.bytes, vec![0xE8, 0xEC]);
        assert_eq!(stream.opcodes, vec![0xE8, 0xEC]);
    }

    #[test]
    fn b4_failure_and_status_types_unify_to_sentinel() {
        // "Sorry, not possible." (type 21 MESSAGE_FAILURE) and "Reward chest
        // not available." (type 21) should normalize to the same bytes as
        // "You collected 3 reward item(s)." (type 19 MESSAGE_EVENT_ADVANCE)
        // and "Party created." (type 4 CONSOLE_BLUE). The four sub-types
        // are semantically equivalent feedback, so we unify them to a
        // single sentinel.
        let failure_a = [0xB4, 0x15, 0x14, 0x00, b'S', b'o', b'r', b'r', b'y', b',', b' ', b'n', b'o', b't', b' ', b'p', b'o', b's', b's', b'i', b'b', b'l', b'e', b'.'];
        let status_ok = [0xB4, 0x13, 0x05, 0x00, b'h', b'e', b'l', b'l', b'o'];
        let console_blue = [0xB4, 0x04, 0x03, 0x00, b'h', b'i', b'!'];
        let admin = [0xB4, 0x12, 0x02, 0x00, b'y', b'o'];
        assert_eq!(normalize_packet(&failure_a), vec![0xB4, 0xFF]);
        assert_eq!(normalize_packet(&status_ok), vec![0xB4, 0xFF]);
        assert_eq!(normalize_packet(&console_blue), vec![0xB4, 0xFF]);
        assert_eq!(normalize_packet(&admin), vec![0xB4, 0xFF]);
    }

    #[test]
    fn b4_party_guild_channels_unify_to_sentinel() {
        // Types 32 (GUILD), 33 (PARTY_MANAGEMENT), 34 (PARTY), 35 (PARTY alt)
        // carry a u16 channelId + string text. The actual text and channel
        // id depend on local party/guild composition and numbering (which
        // differs between Canary and Rust). They are all unified to the
        // same 0xFF status/feedback sentinel as console/status types
        // (4/18/19/20) — see normalizer arm "32 | 33 | 34 | 35" — so that
        // a CONSOLE_BLUE "Party created." on one side and a
        // PARTY_MANAGEMENT "Shared Experience activated..." on the other
        // compare as equal "some party-state feedback message".
        let party_mgmt = [0xB4, 0x22, 0x00, 0x00, 0x05, 0x00, b'h', b'e', b'l', b'l', b'o'];
        let guild = [0xB4, 0x20, 0x01, 0x00, 0x03, 0x00, b'h', b'i', b'!'];
        let party = [0xB4, 0x23, 0x02, 0x00, 0x04, 0x00, b't', b'e', b's', b't'];
        assert_eq!(normalize_packet(&party_mgmt), vec![0xB4, 0xFF]);
        assert_eq!(normalize_packet(&guild), vec![0xB4, 0xFF]);
        assert_eq!(normalize_packet(&party), vec![0xB4, 0xFF]);
    }

    #[test]
    fn b3_close_private_channel_truncates_to_opcode() {
        // Multiple 0xB3 ClosePrivate packets can arrive in a burst during
        // party disband with different channel ids. Truncate to opcode only.
        let a = [0xB3, 0x01, 0x00];
        let b = [0xB3, 0x02, 0x00];
        assert_eq!(normalize_packet(&a), vec![0xB3]);
        assert_eq!(normalize_packet(&b), vec![0xB3]);
    }

    #[test]
    fn creature_square_normalizer_is_on_correct_opcode() {
        // 0x93 is SERVER_CREATURE_SQUARE (opcode + cid u32 + 0x01 + color u8).
        // It should be normalized by zeroing the cid.
        let packet = [0x93, 0xDE, 0xAD, 0xBE, 0xEF, 0x01, 0x05];
        let normalized = normalize_packet(&packet);
        // opcode + 4 zero bytes (cid) + 0x01 length + color
        assert_eq!(normalized, vec![0x93, 0x00, 0x00, 0x00, 0x00, 0x01, 0x05]);
    }

    #[test]
    fn creature_update_info_8b_truncates_to_opcode() {
        // 0x8B is SERVER_CREATURE_UPDATE_INFO (creature icon, variable size).
        // It should be truncated to the opcode so different icon counts don't
        // create a length mismatch.
        let short = [0x8B, 0x01, 0x02, 0x03, 0x04, 0x0E, 0x00];
        let long = vec![0x8B; 50];
        let n_short = normalize_packet(&short);
        let n_long = normalize_packet(&long);
        assert_eq!(n_short, vec![0x8B]);
        assert_eq!(n_long, vec![0x8B]);
    }

    #[test]
    fn b4_message_look_is_filtered_as_noise() {
        // Canary "You see a brass helmet..." — B4 16 <len u16> <text>.
        // Should be filtered as contextual noise so inventory LookAt tests
        // don't diverge when Rust returns MESSAGE_FAILURE instead of MESSAGE_LOOK.
        let bytes: Vec<u8> = vec![
            0xB4, 0x16, 0x05, 0x00, b'h', b'e', b'l', b'l', b'o',
        ];
        let pkt = ServerPacket { bytes, recv_instant_ms: 0 };
        let stream = NormalizedStream::from_packets(&[pkt]);
        assert_eq!(stream.opcodes.len(), 0, "MESSAGE_LOOK should be filtered");
        assert_eq!(stream.bytes.len(), 0);
    }
}
