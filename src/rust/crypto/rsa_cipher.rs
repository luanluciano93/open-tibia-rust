//! RSA key exchange for the Tibia protocol.
//!
//! 1024-bit RSA used to securely exchange the XTEA key during login.
//! The client encrypts 128 bytes with the server's public key.
//! The server decrypts with the private key to extract the XTEA key.
//!
//! Maps to C++ `src/security/rsa.cpp`.
//!
//! ## Padding modes
//!
//! - [`RsaManager::decrypt`]: **raw RSA** (no padding validation). This is
//!   what the Tibia protocol uses — the client constructs a fixed 128-byte
//!   plaintext layout `[0x00 checksum][XTEA key 16 bytes][...]` and sends
//!   `m^e mod n`. The server simply decrypts to bytes. **The previous
//!   implementation could panic via `copy_from_slice` if the bignum's
//!   `to_bytes_be()` ever returned more than `RSA_BLOCK_SIZE` bytes** (a
//!   pathological input where `m == n - 1` and the modulus is very close to
//!   `2^1024`). This is now an explicit `Err` instead of a panic.
//!
//! - [`RsaManager::decrypt_pkcs1_v15`]: **strict PKCS#1 v1.5 type-2 padding
//!   validation**. Not used by the Tibia protocol, but exposed for callers
//!   that need it (e.g. interop with non-Tibia tools). Validation is
//!   constant-time to avoid Bleichenbacher-style padding oracles.

use rsa::traits::{PrivateKeyParts, PublicKeyParts};
use rsa::{BigUint, RsaPrivateKey};
use subtle::{Choice, ConstantTimeEq};

/// RSA block size (1024 bits = 128 bytes).
pub const RSA_BLOCK_SIZE: usize = 128;

/// Minimum number of random non-zero padding bytes required by PKCS#1 v1.5.
const PKCS1_V15_MIN_PADDING: usize = 8;

/// RSA manager for decrypting login packets.
pub struct RsaManager {
    private_key: RsaPrivateKey,
}

impl RsaManager {
    /// Create RSA manager from p and q prime strings (decimal).
    pub fn from_primes(p_str: &str, q_str: &str) -> anyhow::Result<Self> {
        let p = BigUint::parse_bytes(p_str.as_bytes(), 10)
            .ok_or_else(|| anyhow::anyhow!("Invalid RSA prime p"))?;
        let q = BigUint::parse_bytes(q_str.as_bytes(), 10)
            .ok_or_else(|| anyhow::anyhow!("Invalid RSA prime q"))?;

        let n = &p * &q;
        let e = BigUint::from(65537u32);

        let p_minus_1 = &p - BigUint::from(1u32);
        let q_minus_1 = &q - BigUint::from(1u32);
        let phi = &p_minus_1 * &q_minus_1;
        let d = mod_inverse(&e, &phi)
            .ok_or_else(|| anyhow::anyhow!("Failed to compute RSA private exponent"))?;

        let key = RsaPrivateKey::from_components(n, e, d, vec![p, q])?;

        Ok(Self { private_key: key })
    }

    /// Create RSA manager with the default key, the one Crystal uses without `key.pem`.
    pub fn with_default_key() -> anyhow::Result<Self> {
        Self::from_primes(
            "14299623962416399520070177382898895550795403345466153217470516082934737582776038882967213386204600674145392845853859217990626450972452084065728686565928113",
            "7630979195970404721891201847792002125535401292779123937207447574596692788513647179235335529307251350570728407373705564708871762033017096809910315212884101",
        )
    }

    /// Load RSA private key from PEM file.
    pub fn from_pem_file(path: &str) -> anyhow::Result<Self> {
        let pem_data = std::fs::read_to_string(path)?;
        let private_key = rsa::pkcs1::DecodeRsaPrivateKey::from_pkcs1_pem(&pem_data)?;
        Ok(Self { private_key })
    }

    /// Decrypt a 128-byte RSA block in-place (raw/no padding).
    ///
    /// Performs `plaintext = ciphertext^d mod n`. This is the path used by
    /// the Tibia protocol: the client wraps a known plaintext layout in raw
    /// RSA without PKCS#1 padding.
    ///
    /// ## Safety / robustness
    ///
    /// `to_bytes_be()` returns the minimal big-endian representation. For a
    /// well-formed input where `0 <= m < n < 2^1024`, that representation is
    /// at most 128 bytes. Pathological cases where the result somehow
    /// exceeds 128 bytes would have caused a panic in the previous
    /// implementation; we now return an explicit `Err` instead so a
    /// malformed packet cannot crash the listener.
    pub fn decrypt(&self, data: &mut [u8; RSA_BLOCK_SIZE]) -> anyhow::Result<()> {
        let c = BigUint::from_bytes_be(data);

        let d = self.private_key.d();
        let n = self.private_key.n();
        let m = c.modpow(d, n);

        // Write result back with left-padding of zeros.
        let result = m.to_bytes_be();
        if result.len() > RSA_BLOCK_SIZE {
            anyhow::bail!(
                "RSA decrypt produced {} bytes, exceeds RSA_BLOCK_SIZE ({}); \
                 input was not a valid ciphertext for this modulus",
                result.len(),
                RSA_BLOCK_SIZE
            );
        }

        data.fill(0);
        let offset = RSA_BLOCK_SIZE - result.len();
        data[offset..offset + result.len()].copy_from_slice(&result);

        Ok(())
    }

    /// Decrypt a 128-byte RSA block and validate PKCS#1 v1.5 type-2 padding.
    ///
    /// On success returns the recovered plaintext (without the padding
    /// header). On any padding error returns a generic `Err` — the error
    /// message does NOT distinguish between the different failure modes,
    /// because doing so would expose a Bleichenbacher padding oracle.
    /// Validation is performed in constant time over the whole 128-byte
    /// buffer for the same reason.
    ///
    /// PKCS#1 v1.5 type-2 layout (encryption block):
    ///
    /// ```text
    ///   00 02 PS PS PS ... PS 00 D D D ...
    ///   |  |  |              |  |
    ///   |  |  |              |  +--- plaintext D
    ///   |  |  |              +--- separator (0x00)
    ///   |  |  +--- random padding (>= 8 non-zero bytes)
    ///   |  +--- block type 02 (encryption)
    ///   +--- leading zero
    /// ```
    ///
    /// Not used by the Tibia protocol (which is raw RSA); provided for
    /// interop with tools that produce PKCS#1-padded ciphertexts.
    pub fn decrypt_pkcs1_v15(
        &self,
        data: &mut [u8; RSA_BLOCK_SIZE],
    ) -> anyhow::Result<Vec<u8>> {
        // First, do the raw decrypt (this includes the bounds-check fix).
        self.decrypt(data)?;

        // Reference: see Crystal `src/security/rsa.cpp` (`decrypt`) for
        // the layout the Tibia protocol uses; PKCS#1 v1.5 specifically is
        // RFC 8017 §7.2.2.
        //
        // We compute every check on the whole buffer and combine the
        // results with `&` on `Choice` so the runtime does not depend on
        // where (or whether) padding is malformed.

        // Byte 0 must be 0x00.
        let mut ok: Choice = data[0].ct_eq(&0x00);
        // Byte 1 must be 0x02 (block type 2 = encryption).
        ok &= data[1].ct_eq(&0x02);

        // Find the first 0x00 at index >= 2 in constant time, and require
        // that it appears no earlier than index 2 + PKCS1_V15_MIN_PADDING
        // (so we have >= 8 random non-zero padding bytes).
        //
        // We walk every byte and track:
        //   - found:     have we seen a 0x00 in PS region yet
        //   - separator: index where the 0x00 was seen (0 if not yet)
        let mut found = Choice::from(0u8);
        let mut separator_idx: u32 = 0;
        for (i, &b) in data.iter().enumerate().skip(2) {
            let is_zero: Choice = b.ct_eq(&0x00);
            // First time we see a zero, lock in the index.
            let take = is_zero & !found;
            // Branchless conditional select: separator_idx = take ? i : separator_idx
            let take_u8: u8 = take.unwrap_u8();
            let mask = u32::from(take_u8).wrapping_neg(); // 0xFFFFFFFF or 0x00000000
            separator_idx = (separator_idx & !mask) | ((i as u32) & mask);
            found |= is_zero;
        }
        ok &= found;

        // Separator must be at index >= 10 (1 + 1 + >=8 padding).
        // Compute (separator_idx >= 10) in constant time.
        let min_sep = (2 + PKCS1_V15_MIN_PADDING) as u32; // 10
        // separator_idx - min_sep doesn't underflow when separator_idx >= min_sep.
        // Use arithmetic on u32: the high bit of (separator_idx - min_sep) tells us
        // whether separator_idx < min_sep.
        let diff = separator_idx.wrapping_sub(min_sep);
        let underflowed: Choice = Choice::from(((diff >> 31) & 1) as u8);
        ok &= !underflowed;

        if ok.unwrap_u8() == 0 {
            // Generic error — do NOT leak which check failed.
            anyhow::bail!("Invalid PKCS#1 v1.5 padding");
        }

        // Now extract plaintext after the separator. (We can branch here
        // because at this point validation succeeded; the timing of the
        // extraction does not feed an oracle.)
        let pt_start = (separator_idx as usize) + 1;
        Ok(data[pt_start..].to_vec())
    }

    /// Get the public key modulus (n) for client distribution.
    pub fn modulus_hex(&self) -> String {
        self.private_key.n().to_str_radix(16)
    }
}

/// Extended Euclidean algorithm for modular inverse.
fn mod_inverse(a: &BigUint, m: &BigUint) -> Option<BigUint> {
    use num_bigint_dig::BigInt;
    use num_traits::{One, Zero};

    let a_int = BigInt::from(a.clone());
    let m_int = BigInt::from(m.clone());

    let mut old_r = a_int.clone();
    let mut r = m_int.clone();
    let mut old_s = BigInt::one();
    let mut s = BigInt::zero();

    while !r.is_zero() {
        let quotient = &old_r / &r;
        let temp_r = r.clone();
        r = &old_r - &quotient * &r;
        old_r = temp_r;
        let temp_s = s.clone();
        s = &old_s - &quotient * &s;
        old_s = temp_s;
    }

    if old_r > BigInt::one() {
        return None;
    }

    if old_s < BigInt::zero() {
        old_s += m_int;
    }

    old_s.to_biguint()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_default_key_loads() {
        let rsa = RsaManager::with_default_key();
        assert!(rsa.is_ok());
    }

    #[test]
    fn test_modulus_not_empty() {
        let rsa = RsaManager::with_default_key().unwrap();
        let hex = rsa.modulus_hex();
        assert!(!hex.is_empty());
    }

    #[test]
    fn test_decrypt_zeros() {
        let rsa = RsaManager::with_default_key().unwrap();
        let mut data = [0u8; RSA_BLOCK_SIZE];
        let result = rsa.decrypt(&mut data);
        assert!(result.is_ok());
    }

    // ── Fase 4 (sessao 34b): bateria adicional ──

    #[test]
    fn test_rsa_block_size_constant() {
        // Tibia protocol usa RSA 1024-bit = 128 bytes
        assert_eq!(RSA_BLOCK_SIZE, 128);
    }

    #[test]
    fn test_rsa_modulus_hex_is_long_enough() {
        // RSA 1024-bit → modulus tem ate 256 chars hex
        let rsa = RsaManager::with_default_key().unwrap();
        let hex = rsa.modulus_hex();
        assert!(hex.len() >= 250, "modulus hex inesperadamente curto: {}", hex.len());
        assert!(hex.len() <= 256, "modulus hex inesperadamente longo: {}", hex.len());
        // Deve ser hex valido
        assert!(hex.chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn test_rsa_invalid_primes_fail() {
        let result = RsaManager::from_primes("not-a-number", "also-not");
        assert!(result.is_err());
    }

    // ── Sessao 34d (Fase 6): roundtrip encrypt-decrypt simetrico ──
    //
    // O encrypt RSA so e usado pelo client em producao (server apenas
    // decrypts). Para validar a primitive, criamos um helper de teste
    // que faz encrypt usando a mesma chave publica (n, e=65537) e
    // verificamos que decrypt recupera o plaintext original.

    use rsa::traits::PublicKeyParts;

    /// Helper de teste: encripta `plaintext` usando a chave publica
    /// derivada do `RsaManager`. Equivalente a `c = m^e mod n` (raw
    /// RSA, sem padding — igual ao client Tibia).
    fn rsa_encrypt_with_pubkey(rsa: &RsaManager, plaintext: &[u8; RSA_BLOCK_SIZE]) -> [u8; RSA_BLOCK_SIZE] {
        let m = BigUint::from_bytes_be(plaintext);
        let e = rsa.private_key.e();
        let n = rsa.private_key.n();
        let c = m.modpow(e, n);
        let bytes = c.to_bytes_be();
        let mut out = [0u8; RSA_BLOCK_SIZE];
        let offset = RSA_BLOCK_SIZE.saturating_sub(bytes.len());
        out[offset..offset + bytes.len()].copy_from_slice(&bytes);
        out
    }

    #[test]
    fn test_rsa_roundtrip_xtea_key_payload() {
        // Simula payload de login real: 1 byte XTEA flag + 16 bytes XTEA
        // key + zeros padding ate 128 bytes.
        let rsa = RsaManager::with_default_key().unwrap();
        let mut plaintext = [0u8; RSA_BLOCK_SIZE];
        // Bytes diferentes em posicoes diferentes para verificar layout
        plaintext[0] = 0x01;
        for i in 1..=16 {
            plaintext[i] = i as u8 * 7; // XTEA key chunk
        }
        // Encrypt com pubkey, depois decrypt com privkey
        let mut ciphertext = rsa_encrypt_with_pubkey(&rsa, &plaintext);
        rsa.decrypt(&mut ciphertext).unwrap();
        // Deve recuperar o plaintext original byte-a-byte
        assert_eq!(&ciphertext[..], &plaintext[..]);
    }

    #[test]
    fn test_rsa_roundtrip_small_payload_left_padded_with_zeros() {
        // Plaintext muito pequeno — o decrypt deve left-pad com zeros
        // ate atingir 128 bytes (preserva endianness do C++).
        let rsa = RsaManager::with_default_key().unwrap();
        let mut plaintext = [0u8; RSA_BLOCK_SIZE];
        // Apenas o ultimo byte e diferente de zero
        plaintext[RSA_BLOCK_SIZE - 1] = 0x42;
        let mut ciphertext = rsa_encrypt_with_pubkey(&rsa, &plaintext);
        rsa.decrypt(&mut ciphertext).unwrap();
        assert_eq!(&ciphertext[..], &plaintext[..]);
    }

    #[test]
    fn test_rsa_roundtrip_high_bit_payload() {
        // Plaintext com high bit set no primeiro byte — verifica que o
        // BigUint nao trata o byte como signed.
        let rsa = RsaManager::with_default_key().unwrap();
        let mut plaintext = [0u8; RSA_BLOCK_SIZE];
        // Iniciar com 0x7F (high bit nao setado) para garantir m < n
        // — RSA raw exige m < modulus, e n inicia com bit ~1024.
        plaintext[0] = 0x7F;
        for i in 1..RSA_BLOCK_SIZE {
            plaintext[i] = (i as u8).wrapping_mul(13);
        }
        let mut ciphertext = rsa_encrypt_with_pubkey(&rsa, &plaintext);
        rsa.decrypt(&mut ciphertext).unwrap();
        assert_eq!(&ciphertext[..], &plaintext[..]);
    }

    #[test]
    fn test_rsa_decrypt_does_not_change_buffer_size() {
        // Defesa: decrypt deve sempre escrever exatamente RSA_BLOCK_SIZE
        // bytes (in-place no slice). Nao deve panicar com input "lixo".
        let rsa = RsaManager::with_default_key().unwrap();
        let mut data = [0xFFu8; RSA_BLOCK_SIZE];
        // Garantir que o byte mais significativo nao excede n
        data[0] = 0x00;
        let result = rsa.decrypt(&mut data);
        assert!(result.is_ok());
        assert_eq!(data.len(), RSA_BLOCK_SIZE);
    }

    // ── Crypto audit (security fixes) ──

    /// Build a valid PKCS#1 v1.5 type-2 padded plaintext with the given
    /// inner message, then encrypt it with the public key. Used to exercise
    /// the validation path.
    fn build_pkcs1_v15_ciphertext(
        rsa: &RsaManager,
        message: &[u8],
        // If `Some(idx)`, override one byte for negative tests.
        corruption: Option<(usize, u8)>,
    ) -> [u8; RSA_BLOCK_SIZE] {
        assert!(message.len() <= RSA_BLOCK_SIZE - 11);
        let mut plaintext = [0u8; RSA_BLOCK_SIZE];
        plaintext[0] = 0x00;
        plaintext[1] = 0x02;
        let pad_len = RSA_BLOCK_SIZE - message.len() - 3;
        // Fill PS with arbitrary non-zero bytes (deterministic for tests).
        for (i, slot) in plaintext[2..2 + pad_len].iter_mut().enumerate() {
            *slot = ((i as u8) ^ 0xA5).max(1); // never 0
            if *slot == 0 {
                *slot = 0xA5;
            }
        }
        plaintext[2 + pad_len] = 0x00; // separator
        plaintext[3 + pad_len..].copy_from_slice(message);

        if let Some((idx, val)) = corruption {
            plaintext[idx] = val;
        }
        rsa_encrypt_with_pubkey(rsa, &plaintext)
    }

    #[test]
    fn test_pkcs1_v15_valid_padding_recovers_plaintext() {
        let rsa = RsaManager::with_default_key().unwrap();
        let message = b"hello, world";
        let mut ct = build_pkcs1_v15_ciphertext(&rsa, message, None);
        let pt = rsa.decrypt_pkcs1_v15(&mut ct).expect("valid padding");
        assert_eq!(pt.as_slice(), message);
    }

    #[test]
    fn test_pkcs1_v15_rejects_bad_first_byte() {
        let rsa = RsaManager::with_default_key().unwrap();
        let message = b"x";
        // Corrupt byte 0 (must be 0x00).
        let mut ct = build_pkcs1_v15_ciphertext(&rsa, message, Some((0, 0x01)));
        assert!(rsa.decrypt_pkcs1_v15(&mut ct).is_err());
    }

    #[test]
    fn test_pkcs1_v15_rejects_bad_block_type() {
        let rsa = RsaManager::with_default_key().unwrap();
        let message = b"x";
        // Corrupt byte 1 (must be 0x02).
        let mut ct = build_pkcs1_v15_ciphertext(&rsa, message, Some((1, 0x01)));
        assert!(rsa.decrypt_pkcs1_v15(&mut ct).is_err());
    }

    #[test]
    fn test_pkcs1_v15_rejects_short_padding() {
        let rsa = RsaManager::with_default_key().unwrap();
        let message = b"x";
        // Force the separator (0x00) to appear at index 5 — short PS.
        let mut ct = build_pkcs1_v15_ciphertext(&rsa, message, Some((5, 0x00)));
        assert!(rsa.decrypt_pkcs1_v15(&mut ct).is_err());
    }

    #[test]
    fn test_pkcs1_v15_rejects_no_separator() {
        // Build a ciphertext where the plaintext has 00 02 then all-0xFF
        // (no zero separator anywhere). decrypt_pkcs1_v15 must reject.
        let rsa = RsaManager::with_default_key().unwrap();
        let mut plaintext = [0xFFu8; RSA_BLOCK_SIZE];
        plaintext[0] = 0x00;
        plaintext[1] = 0x02;
        // Ensure m < n: clear top bit of the first non-header byte. The
        // modulus has bit 1023 set; plaintext must be lexicographically
        // smaller. With plaintext[0]=0x00 we already have a leading zero
        // byte so m < 2^1016 << n.
        let mut ct = rsa_encrypt_with_pubkey(&rsa, &plaintext);
        assert!(rsa.decrypt_pkcs1_v15(&mut ct).is_err());
    }

    #[test]
    fn test_decrypt_does_not_panic_on_arbitrary_input() {
        // Defense-in-depth: even pathological input must not panic.
        // The bounds check converts the hypothetical "result longer than
        // RSA_BLOCK_SIZE" case from a panic to an Err.
        let rsa = RsaManager::with_default_key().unwrap();
        for seed in [0u8, 0x55, 0xAA, 0xFF] {
            let mut data = [seed; RSA_BLOCK_SIZE];
            // Force m < n by clearing top bit (defensive).
            data[0] &= 0x7F;
            let _ = rsa.decrypt(&mut data); // Result, must not panic.
        }
    }
}
