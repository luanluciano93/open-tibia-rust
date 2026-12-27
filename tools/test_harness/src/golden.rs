//! Golden file format — serialized record of a test case execution.
//!
//! A golden captures:
//! - The script name and the version of the server that produced it
//! - For each action: the action description + the normalized packets the
//!   server sent in response
//!
//! Format is versioned (bincode magic + u32 version) so we can evolve without
//! silently breaking old goldens.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};

use crate::connection::ServerPacket;

pub const GOLDEN_MAGIC: [u8; 8] = *b"TIBIAGLD";
/// Current writer version. V2 adds per-action `actor` string and per-actor
/// login burst. Readers still accept V1 (legacy single-conn goldens) and
/// transparently upgrade by filling `actor = ""` everywhere.
pub const GOLDEN_VERSION: u32 = 2;
/// Legacy version produced before multi-connection support was added.
pub const GOLDEN_VERSION_V1: u32 = 1;

/// A single action's recorded outcome: the action description + normalized
/// packet bytes the server sent in response.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GoldenActionRecord {
    /// Action index within the script (for error reporting).
    pub index: u32,
    /// Human-readable description of the action (e.g. "Walk(West)").
    pub description: String,
    /// Id of the actor that ran this action. Empty string means legacy
    /// single-connection golden — replay treats `""` as equivalent to
    /// `DEFAULT_ACTOR_ID` ("default") so legacy goldens still match.
    #[serde(default)]
    pub actor: String,
    /// Raw payload bytes that were sent C→S (opcode + fields), for debugging.
    pub sent_payload: Vec<u8>,
    /// Normalized S→C packets returned in response (opcode + payload, already
    /// normalized — IDs/timestamps zeroed).
    pub response_packets: Vec<GoldenPacket>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GoldenPacket {
    /// First byte of the packet (opcode) — cached for fast filtering.
    pub opcode: u8,
    /// Full packet bytes, normalized.
    pub bytes: Vec<u8>,
}

impl From<&ServerPacket> for GoldenPacket {
    fn from(pkt: &ServerPacket) -> Self {
        Self {
            opcode: pkt.opcode(),
            bytes: crate::diff::normalize_packet(&pkt.bytes),
        }
    }
}

/// Root structure of a golden file (writer version — V2).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Golden {
    pub version: u32,
    /// Name of the YAML script that produced this golden.
    pub script_name: String,
    /// Server label that produced it (typically "canary").
    pub recorded_against: String,
    /// Timestamp (unix seconds) when the golden was recorded, for drift detection.
    pub recorded_at: u64,
    /// Optional notes / comments about the recording environment.
    pub notes: String,
    /// Login burst packets for the first actor (or the single actor in legacy
    /// mode) — kept as a top-level field for backward-compatible tooling.
    pub login_burst: Vec<GoldenPacket>,
    /// Per-actor login bursts — one entry per declared actor. Empty in
    /// legacy (single-conn) goldens. Not diffed during replay (same reason
    /// as `login_burst`: dynamic stats / known-creature assignments).
    pub login_burst_by_actor: Vec<ActorLoginBurst>,
    /// Per-action records, in script order.
    pub actions: Vec<GoldenActionRecord>,
}

/// Login burst captured for a single actor.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActorLoginBurst {
    pub actor: String,
    pub packets: Vec<GoldenPacket>,
}

// --------------------------------------------------------------------------
// V1 compat structures (read-only — we never write V1 anymore).
// --------------------------------------------------------------------------

#[derive(Debug, Clone, Deserialize)]
#[allow(dead_code)] // `version` is read via bincode deserialization; the peek
                    // happens on the raw bytes in `load()`.
struct GoldenV1 {
    version: u32,
    script_name: String,
    recorded_against: String,
    recorded_at: u64,
    notes: String,
    login_burst: Vec<GoldenPacket>,
    actions: Vec<GoldenActionRecordV1>,
}

#[derive(Debug, Clone, Deserialize)]
struct GoldenActionRecordV1 {
    index: u32,
    description: String,
    sent_payload: Vec<u8>,
    response_packets: Vec<GoldenPacket>,
}

impl From<GoldenV1> for Golden {
    fn from(v1: GoldenV1) -> Self {
        Self {
            // Re-stamp version so downstream code reasons about V2 shape
            // even if the source bytes were V1.
            version: GOLDEN_VERSION,
            script_name: v1.script_name,
            recorded_against: v1.recorded_against,
            recorded_at: v1.recorded_at,
            notes: v1.notes,
            login_burst: v1.login_burst,
            login_burst_by_actor: Vec::new(),
            actions: v1
                .actions
                .into_iter()
                .map(|a| GoldenActionRecord {
                    index: a.index,
                    description: a.description,
                    actor: String::new(), // legacy: treated as DEFAULT_ACTOR_ID
                    sent_payload: a.sent_payload,
                    response_packets: a.response_packets,
                })
                .collect(),
        }
    }
}

impl Golden {
    pub fn new(script_name: &str, recorded_against: &str) -> Self {
        Self {
            version: GOLDEN_VERSION,
            script_name: script_name.to_string(),
            recorded_against: recorded_against.to_string(),
            recorded_at: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0),
            notes: String::new(),
            login_burst: Vec::new(),
            login_burst_by_actor: Vec::new(),
            actions: Vec::new(),
        }
    }

    /// Write the golden to disk as `[magic (8)][bincode-encoded Golden]`.
    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).context("creating golden directory")?;
        }
        let mut buf = GOLDEN_MAGIC.to_vec();
        let encoded = bincode::serialize(self).context("bincode encode golden")?;
        buf.extend_from_slice(&encoded);
        fs::write(path, buf).with_context(|| format!("writing golden {}", path.display()))?;
        Ok(())
    }

    /// Load a golden from disk. Transparently upgrades V1 (legacy
    /// single-connection) goldens to V2 shape in memory.
    pub fn load(path: &Path) -> Result<Self> {
        let bytes = fs::read(path).with_context(|| format!("reading golden {}", path.display()))?;
        if bytes.len() < GOLDEN_MAGIC.len() {
            return Err(anyhow!("golden file too short: {}", path.display()));
        }
        if bytes[..GOLDEN_MAGIC.len()] != GOLDEN_MAGIC {
            return Err(anyhow!("golden file missing magic: {}", path.display()));
        }
        let payload = &bytes[GOLDEN_MAGIC.len()..];
        // Peek the version u32 from the first 4 bytes of the bincode payload.
        // This is the first field of `Golden` (and `GoldenV1`), so its on-wire
        // position is identical in both layouts.
        if payload.len() < 4 {
            return Err(anyhow!("golden payload too short: {}", path.display()));
        }
        let version = u32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]);
        match version {
            GOLDEN_VERSION => {
                let golden: Golden =
                    bincode::deserialize(payload).context("bincode decode golden v2")?;
                Ok(golden)
            }
            GOLDEN_VERSION_V1 => {
                let v1: GoldenV1 =
                    bincode::deserialize(payload).context("bincode decode golden v1 (legacy)")?;
                Ok(v1.into())
            }
            other => Err(anyhow!(
                "golden version mismatch: expected {} or {}, got {} ({})",
                GOLDEN_VERSION,
                GOLDEN_VERSION_V1,
                other,
                path.display()
            )),
        }
    }

    /// Write a JSON debug view alongside the .golden file for human inspection.
    /// Emits `<path>.json` with the same content (without raw bytes — those are
    /// rendered as hex strings).
    pub fn save_json_debug(&self, path: &Path) -> Result<()> {
        let debug = GoldenDebugView::from(self);
        let json = serde_json::to_string_pretty(&debug).context("json serialize debug view")?;
        let debug_path: PathBuf = {
            let mut p = path.to_path_buf();
            let ext = p.extension().map(|e| e.to_os_string());
            if let Some(e) = ext {
                p.set_extension(format!("{}.json", e.to_string_lossy()));
            } else {
                p.set_extension("json");
            }
            p
        };
        fs::write(&debug_path, json)
            .with_context(|| format!("writing debug json {}", debug_path.display()))?;
        Ok(())
    }
}

#[derive(Debug, Serialize)]
struct GoldenDebugView<'a> {
    version: u32,
    script_name: &'a str,
    recorded_against: &'a str,
    recorded_at: u64,
    notes: &'a str,
    login_burst_count: usize,
    actions: Vec<ActionDebugView<'a>>,
}

#[derive(Debug, Serialize)]
struct ActionDebugView<'a> {
    index: u32,
    #[serde(skip_serializing_if = "str::is_empty")]
    actor: &'a str,
    description: &'a str,
    sent_payload_hex: String,
    response_packets: Vec<PacketDebugView>,
}

#[derive(Debug, Serialize)]
struct PacketDebugView {
    opcode: String,
    len: usize,
    hex: String,
}

impl<'a> From<&'a Golden> for GoldenDebugView<'a> {
    fn from(g: &'a Golden) -> Self {
        Self {
            version: g.version,
            script_name: &g.script_name,
            recorded_against: &g.recorded_against,
            recorded_at: g.recorded_at,
            notes: &g.notes,
            login_burst_count: g.login_burst.len(),
            actions: g
                .actions
                .iter()
                .map(|a| ActionDebugView {
                    index: a.index,
                    actor: &a.actor,
                    description: &a.description,
                    sent_payload_hex: hex_encode(&a.sent_payload),
                    response_packets: a
                        .response_packets
                        .iter()
                        .map(|p| PacketDebugView {
                            opcode: format!("0x{:02X}", p.opcode),
                            len: p.bytes.len(),
                            hex: hex_encode(&p.bytes),
                        })
                        .collect(),
                })
                .collect(),
        }
    }
}

fn hex_encode(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 3);
    for (i, b) in bytes.iter().enumerate() {
        if i > 0 && i % 16 == 0 {
            s.push('\n');
        } else if i > 0 {
            s.push(' ');
        }
        s.push_str(&format!("{:02X}", b));
    }
    s
}
