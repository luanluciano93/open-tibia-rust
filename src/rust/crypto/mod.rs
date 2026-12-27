//! Cryptography and security.
//!
//! XTEA encryption (128-bit, 32 rounds), RSA key exchange, Argon2 password hashing.
//! Maps to C++ `src/security/`.

pub mod argon;
pub mod checksum;
pub mod rsa_cipher;
pub mod xtea;

pub use checksum::adler32_checksum;
pub use rsa_cipher::{RsaManager, RSA_BLOCK_SIZE};
pub use xtea::{Xtea, XteaKey};
