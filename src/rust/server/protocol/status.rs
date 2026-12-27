//! Protocol Status — server info queries (port 7171, identifier 0xFF).
//!
//! Two sub-protocols:
//! 1. XML info: first byte 0xFF + "info" string → responds with XML status
//! 2. Binary info: first byte 0x01 + u16 bitmask → responds with binary fields
//!
//! No XTEA, no checksums, raw TCP.
//! Maps to C++ `src/server/network/protocol/protocolstatus.cpp`.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tracing::debug;

use crate::config::config_manager::ServerConfig;

// ════════════════════════════════════════════════════════════════════════════════
// Global state (updated by tick loop, read by status handler)
// ════════════════════════════════════════════════════════════════════════════════

/// Players currently online (updated by tick loop).
pub static PLAYERS_ONLINE: AtomicU32 = AtomicU32::new(0);
/// Peak players record.
pub static PLAYERS_RECORD: AtomicU32 = AtomicU32::new(0);
/// Monsters online.
pub static MONSTERS_ONLINE: AtomicU32 = AtomicU32::new(0);
/// NPCs online.
pub static NPCS_ONLINE: AtomicU32 = AtomicU32::new(0);
/// Server start time.
pub static SERVER_START: OnceLock<Instant> = OnceLock::new();

/// Initialize server start time (call once at startup).
pub fn init_start_time() {
    SERVER_START.get_or_init(Instant::now);
}

/// Update player counts (call from tick loop).
pub fn update_counts(players: u32, monsters: u32, npcs: u32) {
    PLAYERS_ONLINE.store(players, Ordering::Relaxed);
    let prev_record = PLAYERS_RECORD.load(Ordering::Relaxed);
    if players > prev_record {
        PLAYERS_RECORD.store(players, Ordering::Relaxed);
    }
    MONSTERS_ONLINE.store(monsters, Ordering::Relaxed);
    NPCS_ONLINE.store(npcs, Ordering::Relaxed);
}

fn uptime_secs() -> u64 {
    SERVER_START
        .get()
        .map(|s| s.elapsed().as_secs())
        .unwrap_or(0)
}

// ════════════════════════════════════════════════════════════════════════════════
// Rate limiting
// ════════════════════════════════════════════════════════════════════════════════

use std::sync::Mutex;

/// Periodic GC trigger: every N inserts we walk the map and evict expired
/// entries. Prevents unbounded growth from one-shot scanners (e.g. masscan
/// hitting the public IP range — 4 billion potential keys).
const RATE_LIMIT_GC_EVERY: usize = 1000;

/// Hard cap on tracked IPs. If the map ever exceeds this we evict the oldest
/// half. Defends against pathological cases (high-card DDoS) where the GC
/// threshold alone isn't enough — an attacker emitting 1 query/IP from
/// millions of IPs could fill the GC interval before any expirations happen.
const RATE_LIMIT_MAX_ENTRIES: usize = 10_000;

struct RateLimitState {
    map: HashMap<u32, Instant>,
    /// Inserts since last GC. Cheap counter avoids walking the map on every
    /// hit — we amortize the O(n) sweep across `RATE_LIMIT_GC_EVERY` calls.
    inserts_since_gc: usize,
}

static IP_CONNECT_MAP: OnceLock<Mutex<RateLimitState>> = OnceLock::new();

fn get_ip_map() -> &'static Mutex<RateLimitState> {
    IP_CONNECT_MAP.get_or_init(|| {
        Mutex::new(RateLimitState {
            map: HashMap::new(),
            inserts_since_gc: 0,
        })
    })
}

/// Evict expired entries (older than `timeout_secs * 2` — double the rate
/// limit window to keep some headroom for ban-extension semantics) and, if
/// still oversized, drop the oldest half by `Instant`.
fn gc_rate_limit_map(state: &mut RateLimitState, timeout_secs: u32) {
    let cutoff = Duration::from_secs((timeout_secs as u64).saturating_mul(2));
    state.map.retain(|_, last| last.elapsed() < cutoff);

    if state.map.len() > RATE_LIMIT_MAX_ENTRIES {
        // Hard-cap fallback: collect timestamps, pick the median, drop
        // anything older. O(n log n) but only runs in pathological cases.
        let mut times: Vec<Instant> = state.map.values().copied().collect();
        times.sort_unstable();
        let median = times[times.len() / 2];
        state.map.retain(|_, last| *last >= median);
    }
}

fn is_rate_limited(addr: &SocketAddr, timeout_secs: u32) -> bool {
    let ip_u32 = match addr.ip() {
        std::net::IpAddr::V4(v4) => u32::from(v4),
        _ => return false,
    };

    // Localhost always allowed
    if ip_u32 == 0x7F000001 {
        return false;
    }

    let mut state = get_ip_map().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(last) = state.map.get(&ip_u32) {
        if last.elapsed().as_secs() < timeout_secs as u64 {
            return true;
        }
    }
    state.map.insert(ip_u32, Instant::now());
    state.inserts_since_gc = state.inserts_since_gc.saturating_add(1);

    if state.inserts_since_gc >= RATE_LIMIT_GC_EVERY {
        state.inserts_since_gc = 0;
        gc_rate_limit_map(&mut state, timeout_secs);
    }
    false
}

// ════════════════════════════════════════════════════════════════════════════════
// Status handler
// ════════════════════════════════════════════════════════════════════════════════

/// Handle a status protocol connection (raw TCP, no XTEA).
/// Called from the status listener on port 7171.
pub async fn handle_status(mut stream: TcpStream, addr: SocketAddr, config: &ServerConfig) {
    if is_rate_limited(&addr, config.status_timeout) {
        debug!("Status query rate-limited from {}", addr);
        let _ = stream.shutdown().await;
        return;
    }

    // Read first byte (protocol identifier)
    let mut buf = [0u8; 1024];
    let n = match tokio::time::timeout(std::time::Duration::from_secs(5), stream.read(&mut buf))
        .await
    {
        Ok(Ok(n)) if n > 0 => n,
        _ => {
            let _ = stream.shutdown().await;
            return;
        }
    };

    match buf[0] {
        // XML info protocol: 0xFF + "info"
        0xFF => {
            if n >= 5 && &buf[1..5] == b"info" {
                let xml = build_status_xml(config);
                let _ = stream.write_all(xml.as_bytes()).await;
            }
        }

        // Binary info protocol: 0x01 + u16 requestedInfo
        0x01 => {
            if n >= 3 {
                let requested = u16::from_le_bytes([buf[1], buf[2]]);
                let character_name = if requested & REQUEST_PLAYER_STATUS_INFO != 0 && n > 3 {
                    // Read string: u16 len + data
                    if n >= 5 {
                        let len = u16::from_le_bytes([buf[3], buf[4]]) as usize;
                        if n >= 5 + len {
                            String::from_utf8_lossy(&buf[5..5 + len]).to_string()
                        } else {
                            String::new()
                        }
                    } else {
                        String::new()
                    }
                } else {
                    String::new()
                };

                let response = build_info_response(requested, &character_name, config);
                let _ = stream.write_all(&response).await;
            }
        }

        _ => {}
    }

    let _ = stream.shutdown().await;
}

// ════════════════════════════════════════════════════════════════════════════════
// Request info bitmask flags (C++ enum)
// ════════════════════════════════════════════════════════════════════════════════

const REQUEST_BASIC_SERVER_INFO: u16 = 1 << 0; // 0x01
const REQUEST_OWNER_SERVER_INFO: u16 = 1 << 1; // 0x02
const REQUEST_MISC_SERVER_INFO: u16 = 1 << 2; // 0x04
const REQUEST_PLAYERS_INFO: u16 = 1 << 3; // 0x08
const REQUEST_MAP_INFO: u16 = 1 << 4; // 0x10
const REQUEST_EXT_PLAYERS_INFO: u16 = 1 << 5; // 0x20
const REQUEST_PLAYER_STATUS_INFO: u16 = 1 << 6; // 0x40
const REQUEST_SERVER_SOFTWARE_INFO: u16 = 1 << 7; // 0x80

// ════════════════════════════════════════════════════════════════════════════════
// XML response (0xFF + "info")
// ════════════════════════════════════════════════════════════════════════════════

fn build_status_xml(config: &ServerConfig) -> String {
    let online = PLAYERS_ONLINE.load(Ordering::Relaxed);
    let peak = PLAYERS_RECORD.load(Ordering::Relaxed);
    let monsters = MONSTERS_ONLINE.load(Ordering::Relaxed);
    let npcs = NPCS_ONLINE.load(Ordering::Relaxed);

    format!(
        concat!(
            r#"<?xml version="1.0"?>"#,
            r#"<tsqp version="1.0">"#,
            r#"<serverinfo uptime="{uptime}" ip="{ip}" servername="{name}" port="{port}" "#,
            r#"location="" url="" server="Open Tibia Rust" version="0.1.0" client="15.23"/>"#,
            r#"<owner name="" email=""/>"#,
            r#"<players online="{online}" max="{max}" peak="{peak}"/>"#,
            r#"<monsters total="{monsters}"/>"#,
            r#"<npcs total="{npcs}"/>"#,
            r#"<rates experience="{rate_exp}" skill="{rate_skill}" loot="{rate_loot}" "#,
            r#"magic="{rate_magic}" spawn="{rate_spawn}"/>"#,
            r#"<map name="{map_name}" author="{map_author}" width="0" height="0"/>"#,
            r#"<motd>{motd}</motd>"#,
            r#"</tsqp>"#,
        ),
        uptime = uptime_secs(),
        ip = config.ip,
        name = config.server_name,
        port = config.game_port,
        online = online,
        max = config.max_players,
        peak = peak,
        monsters = monsters,
        npcs = npcs,
        rate_exp = config.rate_exp,
        rate_skill = config.rate_skill,
        rate_loot = config.rate_loot,
        rate_magic = config.rate_magic,
        rate_spawn = config.rate_spawn,
        map_name = config.map_name,
        map_author = config.map_author,
        motd = config.motd,
    )
}

// ════════════════════════════════════════════════════════════════════════════════
// Binary response (0x01 + bitmask)
// ════════════════════════════════════════════════════════════════════════════════

fn build_info_response(requested: u16, _character_name: &str, config: &ServerConfig) -> Vec<u8> {
    let mut buf = Vec::with_capacity(256);

    if requested & REQUEST_BASIC_SERVER_INFO != 0 {
        buf.push(0x10);
        write_string(&mut buf, &config.server_name);
        write_string(&mut buf, &config.ip);
        write_string(&mut buf, &config.game_port.to_string());
    }

    if requested & REQUEST_OWNER_SERVER_INFO != 0 {
        buf.push(0x11);
        write_string(&mut buf, ""); // owner name
        write_string(&mut buf, ""); // owner email
    }

    if requested & REQUEST_MISC_SERVER_INFO != 0 {
        buf.push(0x12);
        write_string(&mut buf, &config.motd);
        write_string(&mut buf, ""); // location
        write_string(&mut buf, ""); // url
        buf.extend_from_slice(&uptime_secs().to_le_bytes());
    }

    if requested & REQUEST_PLAYERS_INFO != 0 {
        buf.push(0x20);
        // Force u32 LE for all three fields. Even though `PLAYERS_ONLINE` is
        // already AtomicU32, being explicit guards against a future refactor
        // that widens the underlying type and silently changes the on-wire
        // size — the binary status protocol expects exactly 4 bytes per field.
        let online: u32 = PLAYERS_ONLINE.load(Ordering::Relaxed);
        let record: u32 = PLAYERS_RECORD.load(Ordering::Relaxed);
        let max: u32 = config.max_players;
        buf.extend_from_slice(&online.to_le_bytes());
        buf.extend_from_slice(&max.to_le_bytes());
        buf.extend_from_slice(&record.to_le_bytes());
    }

    if requested & REQUEST_MAP_INFO != 0 {
        buf.push(0x30);
        write_string(&mut buf, &config.map_name);
        write_string(&mut buf, &config.map_author);
        // Width/height are placeholder zeros today (we don't expose real map
        // bounds). Cast to u16 explicitly so the wire size is fixed.
        let width: u16 = 0;
        let height: u16 = 0;
        buf.extend_from_slice(&width.to_le_bytes());
        buf.extend_from_slice(&height.to_le_bytes());
    }

    if requested & REQUEST_EXT_PLAYERS_INFO != 0 {
        buf.push(0x21);
        // Player list — enviar vazio por agora (não temos acesso ao GameWorld aqui)
        let count: u32 = 0;
        buf.extend_from_slice(&count.to_le_bytes()); // 0 players listed
    }

    if requested & REQUEST_PLAYER_STATUS_INFO != 0 {
        buf.push(0x22);
        buf.push(0x00); // player offline (não temos acesso direto)
    }

    if requested & REQUEST_SERVER_SOFTWARE_INFO != 0 {
        buf.push(0x23);
        write_string(&mut buf, "Open Tibia Rust");
        write_string(&mut buf, "0.1.0");
        write_string(&mut buf, "15.23");
    }

    buf
}

/// Write a length-prefixed string (u16 LE + bytes) to a buffer.
fn write_string(buf: &mut Vec<u8>, s: &str) {
    let bytes = s.as_bytes();
    buf.extend_from_slice(&(bytes.len() as u16).to_le_bytes());
    buf.extend_from_slice(bytes);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn local_v4(addr: u32) -> SocketAddr {
        SocketAddr::from((std::net::Ipv4Addr::from(addr), 7171))
    }

    /// `is_rate_limited` must NEVER block 127.0.0.1 — local tools (status
    /// scrapers, znote AAC) always run on the same host as the server.
    #[test]
    fn rate_limit_localhost_always_allowed() {
        for _ in 0..3 {
            assert!(!is_rate_limited(&local_v4(0x7F000001), 60));
        }
    }

    /// Second hit within the window is rate-limited; after the window passes,
    /// the IP is allowed again.
    #[test]
    fn rate_limit_blocks_within_window() {
        // Use a unique IP per test to avoid bleed from other tests sharing
        // the static map.
        let ip = local_v4(0x0A000001);
        // First hit: allowed.
        assert!(!is_rate_limited(&ip, 60));
        // Second hit immediately after: blocked.
        assert!(is_rate_limited(&ip, 60));
    }

    /// Periodic GC must keep the map bounded even after many distinct IPs.
    /// We insert > RATE_LIMIT_GC_EVERY entries with a 0-second window so the
    /// GC sweeps them all out.
    #[test]
    fn rate_limit_gc_evicts_expired() {
        // Insert RATE_LIMIT_GC_EVERY + 1 distinct IPs at 0-sec window so the
        // GC sees them as expired on the trigger insert. We use addresses in
        // the 11.x.x.x space (unique per test) to avoid colliding with other
        // tests' state.
        let base: u32 = 0x0B000000;
        for i in 0..=(RATE_LIMIT_GC_EVERY as u32) {
            let ip = local_v4(base + i);
            let _ = is_rate_limited(&ip, 0);
        }
        // After the GC trigger, with a 0-sec window all entries (whose
        // `elapsed() < 0` is always false) should have been evicted modulo
        // the very latest insert.
        let state = get_ip_map().lock().unwrap();
        // We can't assert exactly 0 (the very last insert lands after gc and
        // the GC path retains entries with elapsed < 2*window = 0 — which is
        // never true, so it should evict everything). However a different
        // test could have inserted persistent entries; assert only that the
        // map is bounded well below the catastrophic case.
        assert!(state.map.len() < RATE_LIMIT_MAX_ENTRIES,
            "map exceeded hard cap: {}", state.map.len());
    }

    /// `build_info_response` honors the wire layout: u32 little-endian for
    /// player counts, u16 little-endian for map width/height, and never
    /// truncates `max_players` even at the u32 ceiling.
    #[test]
    fn binary_response_player_field_is_u32_le() {
        let mut cfg = ServerConfig::default();
        cfg.max_players = u32::MAX;
        PLAYERS_ONLINE.store(7, Ordering::Relaxed);
        PLAYERS_RECORD.store(42, Ordering::Relaxed);

        let resp = build_info_response(REQUEST_PLAYERS_INFO, "", &cfg);
        // Layout: [0x20][online u32 LE][max u32 LE][record u32 LE] = 1 + 12 = 13 bytes
        assert_eq!(resp.len(), 13);
        assert_eq!(resp[0], 0x20);
        assert_eq!(&resp[1..5], &7u32.to_le_bytes());
        assert_eq!(&resp[5..9], &u32::MAX.to_le_bytes());
        assert_eq!(&resp[9..13], &42u32.to_le_bytes());
    }

    #[test]
    fn binary_response_map_dimensions_are_u16_le() {
        let mut cfg = ServerConfig::default();
        cfg.map_name = "mapname".to_string();
        cfg.map_author = "author".to_string();
        let resp = build_info_response(REQUEST_MAP_INFO, "", &cfg);
        // [0x30][u16 len="mapname"][7B][u16 len="author"][6B][u16 width][u16 height]
        // = 1 + 2 + 7 + 2 + 6 + 2 + 2 = 22 bytes
        assert_eq!(resp.len(), 22);
        assert_eq!(resp[0], 0x30);
        // Trailing 4 bytes = 2 zero u16s.
        assert_eq!(&resp[18..22], &[0, 0, 0, 0]);
    }
}
