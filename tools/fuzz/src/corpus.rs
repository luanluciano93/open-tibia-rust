//! On-disk corpus management.
//!
//! Layout (relative to `--corpus-dir`):
//!
//! ```text
//! corpus/
//!   seeds/       — hand-curated or imported valid packets (load-only)
//!   crashes/     — inputs that caused a panic on the server (write)
//!   timeouts/    — inputs that made the server unresponsive for > --timeout (write)
//! ```
//!
//! Each saved input is `<millis>_<opcode>_<hash>.bin` — raw payload bytes —
//! plus a `.json` sidecar with metadata (mode, rng seed, iteration number,
//! server stderr tail if captured).

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::generator::Mode;

/// Reason an input was saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveReason {
    Crash,
    Timeout,
}

impl SaveReason {
    fn dir_name(self) -> &'static str {
        match self {
            SaveReason::Crash => "crashes",
            SaveReason::Timeout => "timeouts",
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CrashMetadata {
    pub mode: String,
    pub rng_seed: u64,
    pub iteration: u64,
    pub opcode: u8,
    pub len: usize,
    pub reason: String,
    /// Tail of the server's stderr at the time of the report, if available.
    pub server_stderr_tail: Option<String>,
}

/// Load every `.bin` file under `seeds/` as a raw payload (opcode + body).
pub fn load_seeds(corpus_dir: &Path) -> Result<Vec<Vec<u8>>> {
    let seeds_dir = corpus_dir.join("seeds");
    if !seeds_dir.exists() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for entry in fs::read_dir(&seeds_dir)
        .with_context(|| format!("reading seeds dir {}", seeds_dir.display()))?
    {
        let entry = entry?;
        let path = entry.path();
        if path.extension().and_then(|s| s.to_str()) != Some("bin") {
            continue;
        }
        let bytes = fs::read(&path)
            .with_context(|| format!("reading seed {}", path.display()))?;
        if !bytes.is_empty() {
            out.push(bytes);
        }
    }
    Ok(out)
}

/// Persist an interesting input plus its metadata sidecar.
pub fn save_input(
    corpus_dir: &Path,
    reason: SaveReason,
    payload: &[u8],
    meta: CrashMetadata,
) -> Result<PathBuf> {
    let dir = corpus_dir.join(reason.dir_name());
    fs::create_dir_all(&dir)
        .with_context(|| format!("creating {}", dir.display()))?;

    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let opcode = payload.first().copied().unwrap_or(0);
    let short_hash = simple_hash(payload);
    let stem = format!("{now_ms:013}_{opcode:02x}_{short_hash:08x}");

    let bin_path = dir.join(format!("{stem}.bin"));
    let json_path = dir.join(format!("{stem}.json"));
    fs::write(&bin_path, payload)
        .with_context(|| format!("writing {}", bin_path.display()))?;
    fs::write(&json_path, serde_json::to_vec_pretty(&meta)?)
        .with_context(|| format!("writing {}", json_path.display()))?;
    Ok(bin_path)
}

/// Cheap, non-cryptographic hash for file-name uniqueness.
/// (FNV-1a 32-bit — no extra deps.)
fn simple_hash(data: &[u8]) -> u32 {
    let mut h: u32 = 0x811c9dc5;
    for &b in data {
        h ^= b as u32;
        h = h.wrapping_mul(0x01000193);
    }
    h
}

/// Helper: convert a [`Mode`] to the string we store in metadata.
pub fn mode_str(m: Mode) -> &'static str {
    match m {
        Mode::Dumb => "dumb",
        Mode::Opcode => "opcode",
        Mode::Mutation => "mutation",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_is_stable() {
        assert_eq!(simple_hash(b"hello"), simple_hash(b"hello"));
        assert_ne!(simple_hash(b"hello"), simple_hash(b"world"));
    }

    #[test]
    fn save_and_load_roundtrip() {
        let tmp = std::env::temp_dir().join(format!(
            "open_tibia_rust_fuzz_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(tmp.join("seeds")).unwrap();
        fs::write(tmp.join("seeds/one.bin"), b"\x1E\x00\x11").unwrap();

        let loaded = load_seeds(&tmp).unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0], b"\x1E\x00\x11");

        let meta = CrashMetadata {
            mode: "dumb".into(),
            rng_seed: 123,
            iteration: 42,
            opcode: 0x1E,
            len: 3,
            reason: "panic".into(),
            server_stderr_tail: None,
        };
        let path = save_input(&tmp, SaveReason::Crash, &[0x1E, 0, 0x11], meta).unwrap();
        assert!(path.exists());

        fs::remove_dir_all(&tmp).ok();
    }
}
