//! Byte-sequence generators for the three supported fuzz modes.
//!
//! All generators return a **payload** — the decrypted/decompressed body that
//! starts with the opcode. The TCP sender (see `main.rs`) wraps it with the
//! outer framing (length + checksum + XTEA + optional zlib).
//!
//! ## Modes
//!
//! * [`Mode::Dumb`] — fully random bytes, 1..=2048 length. Server is expected
//!   to drop the connection with an "invalid opcode" / "truncated" error. No
//!   panics allowed.
//! * [`Mode::Opcode`] — picks a random valid C2S opcode from [`C2S_OPCODES`]
//!   and appends 0..N random bytes. Hits the real parser dispatch table.
//! * [`Mode::Mutation`] — takes a seed from the corpus and flips/drops/dupes
//!   a few bytes. Best for finding near-valid-but-off inputs (the class of
//!   bug that caused the 0xEE byte shift in session 10).

use rand::rngs::SmallRng;
use rand::seq::SliceRandom;
use rand::Rng;

/// Which generation strategy to use for this input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Random bytes, no structure. Stresses the outer framing + opcode table.
    Dumb,
    /// Valid opcode + random payload. Stresses the per-opcode parsers.
    Opcode,
    /// Bit-level mutation of a known-good input from the corpus.
    Mutation,
}

impl std::str::FromStr for Mode {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_ascii_lowercase().as_str() {
            "dumb" => Ok(Mode::Dumb),
            "opcode" => Ok(Mode::Opcode),
            "mutation" | "mutate" => Ok(Mode::Mutation),
            _ => Err(format!(
                "unknown fuzz mode {s:?}; expected dumb|opcode|mutation"
            )),
        }
    }
}

/// Canary C2S opcodes that the server actually dispatches.
///
/// Pulled from `src/rust/server/parse.rs`. This is intentionally a flat array
/// rather than a generated enum — we want to include *every* byte the parser
/// has a branch for, including rarely-used ones, because those are the ones
/// most likely to have off-by-one length bugs.
pub const C2S_OPCODES: &[u8] = &[
    0x0A, // GameEnter / login
    0x0F, // LogoutRequest
    0x14, // Logout
    0x1D, // PingBack
    0x1E, // Ping
    0x28, // StashWithdraw
    0x29, // RetrieveDepotSearch
    0x2E, // client options (15.30)
    0x32, // ClientCheck
    0x64, 0x65, 0x66, 0x67, 0x68, 0x69, // walk N/NE/E/SE/S/SW
    0x6A, 0x6B, // walk W/NW
    0x6F, 0x70, 0x71, 0x72, // turn
    0x73, // EquipObject
    0x77, // HotkeyEquip
    0x78, 0x79, 0x7A, // move thing, lookat trade, accept trade
    0x7B, 0x7C, 0x7D, 0x7E, // close/look trade/use item/use on
    0x7F, 0x80, 0x81, 0x82, 0x83, 0x84, 0x85, 0x87, // misc item ops
    0x88, 0x89, 0x8A, 0x8B, 0x8C, 0x8D, 0x8E, 0x8F, // npc/battlelist/lookat/quickloot
    0x90, 0x91, 0x92, // loot filter/action
    0x96, 0x97, 0x98, // talk/channel list/open channel
    0x99, 0x9A, 0x9B, 0x9C, 0x9D, 0x9E, // channel/private/party
    0xA0, 0xA1, 0xA2, 0xA3, 0xA4, 0xA5, 0xA6, 0xA7, // combat modes/attack/follow/invite
    0xA8, 0xA9, 0xAA, 0xAB, 0xAC, 0xAD, // party/chat
    0xB1, 0xB2, 0xB3, 0xB4, 0xB5, // cyclopedia
    0xBE, 0xBF, // stop autowalk / retry
    0xC2, // boss difficulty (15.30)
    0xC7, 0xC9, 0xCA, 0xCB, 0xCC, 0xCD, 0xCE, 0xCF, // tile update / outfit
    0xD2, 0xD3, 0xD4, 0xD5, // vip add/remove/edit/imbuement
    0xDB, // map donation (15.30)
    0xDC, 0xDD, 0xDE, // bestiary
    0xE1, 0xE2, 0xE3, 0xE4, 0xE5, 0xE6, 0xE7, 0xE8, // mounting/cyclopedia
    0xE9, 0xEA, 0xEB, 0xEC, 0xED, 0xEE, 0xEF, // market/modal/prey
    0xF0, 0xF1, 0xF2, 0xF3, 0xF4, 0xF5, 0xF6, 0xF7, // quest log / market
    0xF8, 0xF9, // market
    0xFA, 0xFB, 0xFC, 0xFD, 0xFE, // store (module-dispatched)
];

/// Generate a payload (opcode + body) for the given mode.
pub fn generate(mode: Mode, seeds: &[Vec<u8>], rng: &mut SmallRng) -> Vec<u8> {
    match mode {
        Mode::Dumb => gen_dumb(rng),
        Mode::Opcode => gen_opcode(rng),
        Mode::Mutation => gen_mutation(seeds, rng),
    }
}

fn gen_dumb(rng: &mut SmallRng) -> Vec<u8> {
    // Favor small-to-medium lengths — that's where real parser bugs hide.
    // Occasionally emit a giant buffer to exercise allocation paths.
    let len = match rng.gen_range(0..100) {
        0..=79 => rng.gen_range(1..=128),
        80..=94 => rng.gen_range(128..=512),
        95..=98 => rng.gen_range(512..=2048),
        _ => rng.gen_range(2048..=8192),
    };
    let mut buf = vec![0u8; len];
    rng.fill(&mut buf[..]);
    buf
}

fn gen_opcode(rng: &mut SmallRng) -> Vec<u8> {
    let opcode = *C2S_OPCODES.choose(rng).unwrap_or(&0x1E);
    // Length distribution: 0..=256, heavy on small values since most opcodes
    // have small bodies. 0 is critical — reveals "reads past end of buffer".
    let body_len = match rng.gen_range(0..100) {
        0..=9 => 0usize,
        10..=69 => rng.gen_range(1..=32),
        70..=94 => rng.gen_range(32..=128),
        _ => rng.gen_range(128..=1024),
    };
    let mut buf = Vec::with_capacity(1 + body_len);
    buf.push(opcode);
    for _ in 0..body_len {
        buf.push(rng.gen());
    }
    buf
}

fn gen_mutation(seeds: &[Vec<u8>], rng: &mut SmallRng) -> Vec<u8> {
    // If we have no seeds yet, fall back to opcode mode — anything is better
    // than doing nothing.
    let Some(base) = seeds.choose(rng) else {
        return gen_opcode(rng);
    };
    if base.is_empty() {
        return gen_opcode(rng);
    }

    let mut buf = base.clone();
    let mutations = rng.gen_range(1..=4);
    for _ in 0..mutations {
        apply_mutation(&mut buf, rng);
    }
    buf
}

fn apply_mutation(buf: &mut Vec<u8>, rng: &mut SmallRng) {
    if buf.is_empty() {
        buf.push(rng.gen());
        return;
    }
    let idx = rng.gen_range(0..buf.len());
    match rng.gen_range(0..7) {
        0 => {
            // Bit flip
            let bit = 1u8 << rng.gen_range(0..8);
            buf[idx] ^= bit;
        }
        1 => {
            // Byte replace
            buf[idx] = rng.gen();
        }
        2 => {
            // Remove byte
            buf.remove(idx);
        }
        3 => {
            // Duplicate byte
            buf.insert(idx, buf[idx]);
        }
        4 => {
            // Swap with neighbor
            if idx + 1 < buf.len() {
                buf.swap(idx, idx + 1);
            }
        }
        5 => {
            // Insert random byte
            buf.insert(idx, rng.gen());
        }
        _ => {
            // Interesting value injection — boundary bytes that trip off-by-ones.
            const INTERESTING: &[u8] = &[
                0x00, 0x01, 0x7F, 0x80, 0xFE, 0xFF,
            ];
            buf[idx] = *INTERESTING.choose(rng).unwrap();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::SeedableRng;

    #[test]
    fn dumb_produces_nonempty() {
        let mut rng = SmallRng::seed_from_u64(42);
        let out = gen_dumb(&mut rng);
        assert!(!out.is_empty());
    }

    #[test]
    fn opcode_always_starts_with_valid_opcode() {
        let mut rng = SmallRng::seed_from_u64(42);
        for _ in 0..1000 {
            let out = gen_opcode(&mut rng);
            assert!(!out.is_empty());
            assert!(C2S_OPCODES.contains(&out[0]), "opcode {:#x} not in table", out[0]);
        }
    }

    #[test]
    fn mutation_without_seeds_falls_back() {
        let mut rng = SmallRng::seed_from_u64(42);
        let out = gen_mutation(&[], &mut rng);
        assert!(!out.is_empty());
    }

    #[test]
    fn mutation_changes_input() {
        let mut rng = SmallRng::seed_from_u64(42);
        let seeds = vec![vec![0x1E, 0x00, 0x11, 0x22, 0x33, 0x44, 0x55]];
        // Across many iterations at least one should differ. We don't require
        // every single one to differ (remove+insert of same byte is rare but
        // possible).
        let base = &seeds[0];
        let mut saw_diff = false;
        for _ in 0..100 {
            let out = gen_mutation(&seeds, &mut rng);
            if &out != base {
                saw_diff = true;
                break;
            }
        }
        assert!(saw_diff);
    }
}
