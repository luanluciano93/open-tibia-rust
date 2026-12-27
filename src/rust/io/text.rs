//! Text decoding helpers for OTBM and on-disk map serialization.
//!
//! Tibia text fields (signs, books, NPC speech, OTBM strings) are stored in
//! CP-1252 (Windows-1252), not UTF-8. The canonical implementation lives in
//! `network::message`; this module is a thin re-export so call sites in
//! `io/otbm.rs` and `io/map_serialize.rs` keep their existing
//! `crate::io::text::decode_cp1252` imports working without a second copy of
//! the codec drifting from the network-side encoder.
//!
//! Why a re-export instead of a delete: the io audit agent ran in a worktree
//! that did not yet have the network agent's CP-1252 helpers, so it created
//! a private decoder. Now that both worktrees are merged the canonical
//! `network::message::decode_cp1252` round-trips every CP-1252 byte
//! (including the unassigned 0x81/0x8D/0x8F/0x90/0x9D slots) and is shared
//! by both layers.

pub use crate::network::message::decode_cp1252;

#[cfg(test)]
mod tests {
    use super::decode_cp1252;

    #[test]
    fn re_export_decodes_ascii() {
        assert_eq!(decode_cp1252(b"abc"), "abc");
    }

    #[test]
    fn re_export_handles_high_punctuation() {
        // 0x80 = Euro sign, 0x99 = trademark — both in the CP-1252 high block.
        assert_eq!(decode_cp1252(&[0x80]), "\u{20AC}");
        assert_eq!(decode_cp1252(&[0x99]), "\u{2122}");
    }

    #[test]
    fn re_export_passes_through_latin1_range() {
        // 0xE9 = é, 0xFF = ÿ — identity in the 0xA0..=0xFF block.
        assert_eq!(decode_cp1252(&[0xE9]), "é");
        assert_eq!(decode_cp1252(&[0xFF]), "ÿ");
    }
}
