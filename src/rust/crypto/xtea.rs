//! XTEA (Extended Tiny Encryption Algorithm).
//!
//! 128-bit key, 32 rounds. Used for encrypting/decrypting game protocol
//! messages. Maps to C++ `src/server/network/protocol/protocol.cpp`.
//!
//! ## Delta constant note
//!
//! Standard XTEA uses the golden-ratio constant `0x9E3779B9` and
//! `sum += DELTA` per round during encrypt (with `sum -= DELTA` per round
//! during decrypt, starting from `sum = 32 * 0x9E3779B9 = 0xC6EF3720`).
//!
//! Tibia's Canary C++ implementation expresses the same algorithm with the
//! two's-complement negation `0x61C88647` (= `-0x9E3779B9 mod 2^32`) and
//! flips the signs of the per-round updates: `sum -= DELTA` during encrypt,
//! `sum += DELTA` during decrypt. The two formulations are mathematically
//! identical (`32 * 0x61C88647 = -0xC6EF3720 = 0x39_10C8E0` mod 2^32, and
//! the decrypt sum schedule still terminates at zero after 32 rounds), but
//! we keep the Canary form so byte-for-byte interop with the reference
//! C++ server is preserved.
//!
//! `0x61C88647 + 0x9E3779B9 == 0x100000000`, i.e. they are additive inverses
//! modulo 2^32.

/// XTEA key: four 32-bit unsigned integers (128 bits total).
pub type XteaKey = [u32; 4];

/// Negated golden-ratio constant. `DELTA == 0u32.wrapping_sub(0x9E3779B9)`.
/// See module-level docs for why we use the negated form (Canary parity).
const DELTA: u32 = 0x61C88647;
const ROUNDS: usize = 32;

/// Pre-computed round keys for faster encrypt/decrypt.
struct RoundKeys {
    encrypt: [[u32; 2]; ROUNDS],
    decrypt: [[u32; 2]; ROUNDS],
}

impl RoundKeys {
    fn new(key: &XteaKey) -> Self {
        let mut encrypt = [[0u32; 2]; ROUNDS];
        let mut decrypt = [[0u32; 2]; ROUNDS];

        // Encrypt round-key schedule. With Canary's negated delta the sum
        // starts at 0 and decreases (wrapping) by `DELTA` each round,
        // mirroring `sum -= 0x61C88647` in the reference C++.
        let mut sum: u32 = 0;
        for i in 0..ROUNDS {
            encrypt[i][0] = sum.wrapping_add(key[(sum & 3) as usize]);
            sum = sum.wrapping_sub(DELTA);
            encrypt[i][1] = sum.wrapping_add(key[((sum >> 11) & 3) as usize]);
        }

        // Decrypt round-key schedule. Starts at `0xC6EF3720`
        // (= `32 * 0x9E3779B9`, the value standard XTEA's encrypt-sum
        // reaches after all rounds) and increases by `DELTA` each round.
        // After 32 rounds the sum wraps back to 0.
        sum = 0xC6EF3720;
        for i in 0..ROUNDS {
            decrypt[i][0] = sum.wrapping_add(key[((sum >> 11) & 3) as usize]);
            sum = sum.wrapping_add(DELTA);
            decrypt[i][1] = sum.wrapping_add(key[(sum & 3) as usize]);
        }

        Self { encrypt, decrypt }
    }
}

/// XTEA cipher with pre-cached round keys.
pub struct Xtea {
    round_keys: RoundKeys,
}

impl Xtea {
    pub fn new(key: &XteaKey) -> Self {
        Self {
            round_keys: RoundKeys::new(key),
        }
    }

    /// Encrypt data in-place. Data length MUST be a multiple of 8.
    pub fn encrypt(&self, data: &mut [u8]) {
        assert!(
            data.len().is_multiple_of(8),
            "XTEA encrypt: data length must be multiple of 8, got {}",
            data.len()
        );

        for block in data.chunks_exact_mut(8) {
            let mut v0 = u32::from_le_bytes([block[0], block[1], block[2], block[3]]);
            let mut v1 = u32::from_le_bytes([block[4], block[5], block[6], block[7]]);

            for i in 0..ROUNDS {
                v0 = v0.wrapping_add(
                    ((v1 << 4) ^ (v1 >> 5)).wrapping_add(v1) ^ self.round_keys.encrypt[i][0],
                );
                v1 = v1.wrapping_add(
                    ((v0 << 4) ^ (v0 >> 5)).wrapping_add(v0) ^ self.round_keys.encrypt[i][1],
                );
            }

            block[..4].copy_from_slice(&v0.to_le_bytes());
            block[4..].copy_from_slice(&v1.to_le_bytes());
        }
    }

    /// Decrypt data in-place. Data length MUST be a multiple of 8.
    pub fn decrypt(&self, data: &mut [u8]) {
        assert!(
            data.len().is_multiple_of(8),
            "XTEA decrypt: data length must be multiple of 8, got {}",
            data.len()
        );

        for block in data.chunks_exact_mut(8) {
            let mut v0 = u32::from_le_bytes([block[0], block[1], block[2], block[3]]);
            let mut v1 = u32::from_le_bytes([block[4], block[5], block[6], block[7]]);

            for i in 0..ROUNDS {
                v1 = v1.wrapping_sub(
                    ((v0 << 4) ^ (v0 >> 5)).wrapping_add(v0) ^ self.round_keys.decrypt[i][0],
                );
                v0 = v0.wrapping_sub(
                    ((v1 << 4) ^ (v1 >> 5)).wrapping_add(v1) ^ self.round_keys.decrypt[i][1],
                );
            }

            block[..4].copy_from_slice(&v0.to_le_bytes());
            block[4..].copy_from_slice(&v1.to_le_bytes());
        }
    }

    /// Calculate the padding needed for a payload of given length.
    /// Returns (padded_length, padding_amount).
    pub fn padding_for(payload_len: usize) -> (usize, u8) {
        let padding_amount = (8 - ((payload_len + 1) % 8)) % 8;
        let padded_len = 1 + payload_len + padding_amount; // 1 byte for padding indicator
        (padded_len, padding_amount as u8)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_encrypt_decrypt_roundtrip() {
        let key: XteaKey = [0x12345678, 0x9ABCDEF0, 0x13579BDF, 0x2468ACE0];
        let xtea = Xtea::new(&key);

        let original = b"Hello Tibia World!!!1234";
        let mut data = original.to_vec();

        // Pad to multiple of 8
        while data.len() % 8 != 0 {
            data.push(0);
        }

        let plaintext = data.clone();
        xtea.encrypt(&mut data);

        // Must be different after encryption
        assert_ne!(data, plaintext);

        xtea.decrypt(&mut data);

        // Must match original after decryption
        assert_eq!(data, plaintext);
    }

    #[test]
    fn test_encrypt_decrypt_empty_block() {
        let key: XteaKey = [0, 0, 0, 0];
        let xtea = Xtea::new(&key);

        let mut data = [0u8; 8];
        let original = data;

        xtea.encrypt(&mut data);
        xtea.decrypt(&mut data);
        assert_eq!(data, original);
    }

    #[test]
    fn test_encrypt_decrypt_multiple_blocks() {
        let key: XteaKey = [0xDEADBEEF, 0xCAFEBABE, 0x01020304, 0xF0E0D0C0];
        let xtea = Xtea::new(&key);

        let mut data = vec![0xAA; 64]; // 8 blocks
        let original = data.clone();

        xtea.encrypt(&mut data);
        assert_ne!(data, original);

        xtea.decrypt(&mut data);
        assert_eq!(data, original);
    }

    #[test]
    fn test_padding_calculation() {
        // payload=0 → pad=7, total=8
        assert_eq!(Xtea::padding_for(0), (8, 7));
        // payload=7 → pad=0, total=8
        assert_eq!(Xtea::padding_for(7), (8, 0));
        // payload=8 → pad=7, total=16
        assert_eq!(Xtea::padding_for(8), (16, 7));
        // payload=1 → pad=6, total=8
        assert_eq!(Xtea::padding_for(1), (8, 6));
    }

    #[test]
    #[should_panic(expected = "multiple of 8")]
    fn test_encrypt_non_aligned_panics() {
        let key: XteaKey = [0; 4];
        let xtea = Xtea::new(&key);
        let mut data = vec![0u8; 7];
        xtea.encrypt(&mut data);
    }

    // ── Fase 4 (sessao 34b): bateria adicional ──

    #[test]
    #[should_panic(expected = "multiple of 8")]
    fn test_decrypt_non_aligned_panics() {
        let key: XteaKey = [0; 4];
        let xtea = Xtea::new(&key);
        let mut data = vec![0u8; 9];
        xtea.decrypt(&mut data);
    }

    #[test]
    fn test_xtea_zero_key_zero_data_changes() {
        // Mesmo com key zero, XTEA produz output != input para data zero
        let key: XteaKey = [0; 4];
        let xtea = Xtea::new(&key);
        let mut data = [0u8; 8];
        xtea.encrypt(&mut data);
        // XTEA com key zero ainda produz valor nao-zero apos 32 rounds
        assert_ne!(data, [0u8; 8]);
        xtea.decrypt(&mut data);
        assert_eq!(data, [0u8; 8]);
    }

    #[test]
    fn test_xtea_all_ones_data() {
        let key: XteaKey = [0xDEADBEEF, 0xCAFEBABE, 0x12345678, 0xABCDEF00];
        let xtea = Xtea::new(&key);
        let mut data = [0xFFu8; 16];
        let original = data;
        xtea.encrypt(&mut data);
        assert_ne!(data, original);
        xtea.decrypt(&mut data);
        assert_eq!(data, original);
    }

    #[test]
    fn test_xtea_different_keys_different_output() {
        let plain = [1u8, 2, 3, 4, 5, 6, 7, 8];
        let key_a: XteaKey = [1, 0, 0, 0];
        let key_b: XteaKey = [2, 0, 0, 0];

        let mut data_a = plain;
        let mut data_b = plain;
        Xtea::new(&key_a).encrypt(&mut data_a);
        Xtea::new(&key_b).encrypt(&mut data_b);
        assert_ne!(data_a, data_b);
    }

    #[test]
    fn test_xtea_block_independence() {
        // Cada bloco de 8 bytes e cifrado independentemente (ECB-like)
        let key: XteaKey = [0x11, 0x22, 0x33, 0x44];
        let xtea = Xtea::new(&key);
        let mut block_a = [0xAAu8; 8];
        let mut block_b = [0xAAu8; 8];
        xtea.encrypt(&mut block_a);
        xtea.encrypt(&mut block_b);
        assert_eq!(block_a, block_b, "Mesmos bloco+key devem produzir mesmo output");
    }

    /// Crypto audit: document the delta-constant invariant in code so the
    /// docstring claims are checked at test time.
    #[test]
    fn test_xtea_delta_is_negated_golden_ratio() {
        const STANDARD_DELTA: u32 = 0x9E3779B9;
        // Negated golden-ratio constant.
        assert_eq!(DELTA, 0u32.wrapping_sub(STANDARD_DELTA));
        // Sum-after-32-rounds equivalence: `32 * 0x9E3779B9 = 0xC6EF3720`.
        assert_eq!(STANDARD_DELTA.wrapping_mul(32), 0xC6EF3720);
        // The two constants are additive inverses modulo 2^32.
        assert_eq!(DELTA.wrapping_add(STANDARD_DELTA), 0);
    }

    #[test]
    fn test_xtea_padding_for_alignment_invariant() {
        // (1 + payload + padding) deve ser multiplo de 8 em todos os tamanhos
        for payload in 0..=64usize {
            let (padded_len, padding) = Xtea::padding_for(payload);
            assert_eq!(padded_len % 8, 0, "payload={} padded_len={}", payload, padded_len);
            assert_eq!(padded_len, 1 + payload + padding as usize);
            assert!(padding < 8);
        }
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

        /// Property fundamental: encrypt(decrypt) e identidade para qualquer
        /// data alinhado em 8 + qualquer key.
        #[test]
        fn prop_xtea_encrypt_decrypt_roundtrip(
            k0 in any::<u32>(),
            k1 in any::<u32>(),
            k2 in any::<u32>(),
            k3 in any::<u32>(),
            blocks in 1usize..=8,
            seed_byte in any::<u8>(),
        ) {
            let key: XteaKey = [k0, k1, k2, k3];
            let xtea = Xtea::new(&key);
            let mut data = vec![seed_byte; blocks * 8];
            // Variacao por byte para evitar todos identicos
            for (i, b) in data.iter_mut().enumerate() {
                *b = b.wrapping_add(i as u8);
            }
            let original = data.clone();
            xtea.encrypt(&mut data);
            xtea.decrypt(&mut data);
            prop_assert_eq!(data, original);
        }

        /// Property: padding_for sempre produz comprimento alinhado em 8.
        #[test]
        fn prop_xtea_padding_for_alignment(payload_len in 0usize..=8192) {
            let (padded, pad_amount) = Xtea::padding_for(payload_len);
            prop_assert_eq!(padded % 8, 0);
            prop_assert_eq!(padded, 1 + payload_len + pad_amount as usize);
            prop_assert!(pad_amount < 8);
        }

        /// Property: encrypt e deterministico para mesma key+data.
        #[test]
        fn prop_xtea_encrypt_deterministic(
            k0 in any::<u32>(),
            k1 in any::<u32>(),
            blocks in 1usize..=4,
            seed in any::<u64>(),
        ) {
            let key: XteaKey = [k0, k1, k0 ^ k1, k0.wrapping_add(k1)];
            let xtea = Xtea::new(&key);
            let mut a = Vec::with_capacity(blocks * 8);
            let mut s = seed;
            for _ in 0..blocks {
                a.extend_from_slice(&s.to_le_bytes());
                s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            }
            let mut b = a.clone();
            xtea.encrypt(&mut a);
            xtea.encrypt(&mut b);
            prop_assert_eq!(a, b);
        }
    }
}
