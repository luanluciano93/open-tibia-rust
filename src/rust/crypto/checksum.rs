//! Adler-32 checksum.
//!
//! Used for login protocol packet verification.
//! Maps to C++ `src/utils/tools.cpp` adlerChecksum().

const ADLER_MOD: u32 = 65521;

/// Compute Adler-32 checksum matching the C++ Canary implementation.
pub fn adler32_checksum(data: &[u8]) -> u32 {
    let mut a: u32 = 1;
    let mut b: u32 = 0;
    let mut remaining = data.len();
    let mut offset = 0;

    while remaining > 0 {
        // Process in chunks of 5552 to prevent overflow
        let chunk = remaining.min(5552);
        remaining -= chunk;

        for i in 0..chunk {
            a += data[offset + i] as u32;
            b += a;
        }
        offset += chunk;

        a %= ADLER_MOD;
        b %= ADLER_MOD;
    }

    (b << 16) | a
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_adler32_empty() {
        // Adler-32 of empty data = (0 << 16) | 1 = 1
        assert_eq!(adler32_checksum(&[]), 1);
    }

    #[test]
    fn test_adler32_known_value() {
        // Adler-32 of "Wikipedia" = 0x11E60398
        let data = b"Wikipedia";
        assert_eq!(adler32_checksum(data), 0x11E6_0398);
    }

    #[test]
    fn test_adler32_single_byte() {
        // a = 1 + byte, b = 1 + a
        let data = [0x01];
        let a = 1u32 + 1;
        let b = 0u32 + a;
        assert_eq!(adler32_checksum(&data), (b << 16) | a);
    }

    #[test]
    fn test_adler32_large_data() {
        // Should handle data larger than 5552 bytes without overflow
        let data = vec![0xFF; 10_000];
        let result = adler32_checksum(&data);
        assert!(result > 0);
    }

    // ── Fase 4 (sessao 34b): bateria adicional ──

    #[test]
    fn test_adler32_deterministic() {
        let data = b"the quick brown fox jumps over the lazy dog";
        let a = adler32_checksum(data);
        let b = adler32_checksum(data);
        assert_eq!(a, b);
    }

    #[test]
    fn test_adler32_different_data_different_checksum() {
        let a = adler32_checksum(b"hello");
        let b = adler32_checksum(b"world");
        assert_ne!(a, b);
    }

    #[test]
    fn test_adler32_chunk_boundary_5552() {
        // Boundary do chunk interno (5552 bytes)
        let data = vec![0x55u8; 5552];
        let result = adler32_checksum(&data);
        // Apenas verifica que nao panica e retorna valor consistente
        assert_eq!(result, adler32_checksum(&data));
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

        /// Property: adler32 e deterministico para qualquer input.
        #[test]
        fn prop_adler32_deterministic(data in proptest::collection::vec(any::<u8>(), 0..8192)) {
            let a = adler32_checksum(&data);
            let b = adler32_checksum(&data);
            prop_assert_eq!(a, b);
        }

        /// Property: adler32 nunca panica nem overflowa para inputs grandes.
        /// Inclui o boundary do chunk interno (5552).
        #[test]
        fn prop_adler32_no_panic_large(
            len in 0usize..=20_000,
            fill in any::<u8>(),
        ) {
            let data = vec![fill; len];
            let _ = adler32_checksum(&data);
        }
    }
}
