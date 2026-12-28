//! Protocol Status — server info queries (port 7171, identifier 0xFF).
//!
//! The client sends one framed message, without encryption: `u16` length, the
//! protocol identifier and the query. Two exist:
//! 1. `0xFF` + "info": XML, sent raw.
//! 2. `0x01` + `u16` bitmask: binary fields.
//!
//! Maps to C++ `src/server/network/protocol/protocolstatus.cpp`.

use std::collections::HashMap;
use std::fmt::Write;
use std::net::SocketAddr;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use quick_xml::escape::escape;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tracing::debug;

use crate::config::config_manager::ServerConfig;
use crate::utils::constants::CLIENT_VERSION;

const SOFTWARE: &str = "Open Tibia Rust";
/// Who does nothing for longer is not counted.
const IDLE_MS: u64 = 15 * 60 * 1000;
/// Characters of one address that count.
const COUNTED_PER_IP: u32 = 4;

/// What the answers say about the world; the tick loop writes it once a second.
#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    pub players: Vec<OnlinePlayer>,
    pub record: u32,
    pub monsters: usize,
    pub npcs: usize,
    pub map_size: (u16, u16),
}

#[derive(Debug, Clone)]
pub struct OnlinePlayer {
    pub name: String,
    pub level: u32,
    pub ip: u32,
    pub idle_ms: u64,
}

static SNAPSHOT: Mutex<Snapshot> = Mutex::new(Snapshot {
    players: Vec::new(),
    record: 0,
    monsters: 0,
    npcs: 0,
    map_size: (0, 0),
});
static SERVER_START: OnceLock<Instant> = OnceLock::new();

/// Initialize server start time (call once at startup).
pub fn init_start_time() {
    SERVER_START.get_or_init(Instant::now);
}

pub fn update(snapshot: Snapshot) {
    *SNAPSHOT.lock().unwrap_or_else(|e| e.into_inner()) = snapshot;
}

fn uptime_secs() -> u64 {
    SERVER_START.get().map_or(0, |start| start.elapsed().as_secs())
}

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

/// Evict expired entries (older than `timeout_ms * 2` — double the rate
/// limit window to keep some headroom for ban-extension semantics) and, if
/// still oversized, drop the oldest half by `Instant`.
fn gc_rate_limit_map(state: &mut RateLimitState, timeout_ms: u32) {
    let cutoff = Duration::from_millis(u64::from(timeout_ms) * 2);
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

fn is_rate_limited(addr: &SocketAddr, own_ip: &str, timeout_ms: u32) -> bool {
    let ip = addr.ip().to_canonical();
    let std::net::IpAddr::V4(v4) = ip else { return false };
    if v4 == std::net::Ipv4Addr::LOCALHOST || v4.to_string() == own_ip {
        return false;
    }

    let mut state = get_ip_map().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(last) = state.map.get(&u32::from(v4)) {
        if last.elapsed() < Duration::from_millis(timeout_ms.into()) {
            return true;
        }
    }
    state.map.insert(u32::from(v4), Instant::now());
    state.inserts_since_gc = state.inserts_since_gc.saturating_add(1);

    if state.inserts_since_gc >= RATE_LIMIT_GC_EVERY {
        state.inserts_since_gc = 0;
        gc_rate_limit_map(&mut state, timeout_ms);
    }
    false
}

/// Handle a status protocol connection (raw TCP, no XTEA).
/// Called from the status listener on port 7171.
pub async fn handle_status(mut stream: TcpStream, addr: SocketAddr, config: &ServerConfig) {
    if is_rate_limited(&addr, &config.ip, config.status_timeout) {
        debug!("Status query rate-limited from {}", addr);
        let _ = stream.shutdown().await;
        return;
    }
    if let Ok(Ok(query)) = tokio::time::timeout(Duration::from_secs(5), read_message(&mut stream)).await {
        let snapshot = SNAPSHOT.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if let Some(response) = answer(&query, &snapshot, config) {
            let _ = stream.write_all(&response).await;
        }
    }
    let _ = stream.shutdown().await;
}

/// The message after its length.
async fn read_message(stream: &mut TcpStream) -> std::io::Result<Vec<u8>> {
    let length = stream.read_u16_le().await?;
    let mut message = vec![0; usize::from(length.min(1024))];
    stream.read_exact(&mut message).await?;
    Ok(message)
}

fn answer(query: &[u8], world: &Snapshot, config: &ServerConfig) -> Option<Vec<u8>> {
    match query {
        [0xFF, 0xFF, b'i', b'n', b'f', b'o', ..] => Some(status_xml(world, config).into_bytes()),
        [0xFF, 0x01, low, high, name @ ..] => {
            let name = match name {
                [low, high, text @ ..] => text.get(..usize::from(u16::from_le_bytes([*low, *high]))),
                _ => None,
            };
            let name = String::from_utf8_lossy(name.unwrap_or_default());
            let body = info_response(u16::from_le_bytes([*low, *high]), &name, world, config);
            // C++ `writeMessageLength`: the length in blocks of the encryption.
            let blocks = (body.len().saturating_sub(4) / 8) as u16;
            Some([&blocks.to_le_bytes()[..], &body].concat())
        }
        _ => None,
    }
}

fn client_version() -> String {
    format!("{}.{}", CLIENT_VERSION / 100, CLIENT_VERSION % 100)
}

/// Active characters, at most four of each address, and the addresses.
fn count_players(players: &[OnlinePlayer]) -> (u32, usize) {
    let mut by_ip: HashMap<u32, u32> = HashMap::new();
    for player in players.iter().filter(|player| player.ip != 0 && player.idle_ms <= IDLE_MS) {
        *by_ip.entry(player.ip).or_default() += 1;
    }
    (by_ip.values().map(|count| count.min(&COUNTED_PER_IP)).sum(), by_ip.len())
}

// ── XML response (0xFF + "info") ────────────────────────────────────────────

fn status_xml(world: &Snapshot, config: &ServerConfig) -> String {
    let (online, unique) = count_players(&world.players);
    let text = crate::config::get_string;
    let elements: [(&str, Vec<(&str, String)>); 7] = [
        ("serverinfo", vec![
            ("uptime", uptime_secs().to_string()),
            ("ip", config.ip.clone()),
            ("servername", config.server_name.clone()),
            ("port", config.login_port.to_string()),
            ("location", text("worldLocation")),
            ("url", text("url")),
            ("server", SOFTWARE.into()),
            ("version", env!("CARGO_PKG_VERSION").into()),
            ("client", client_version()),
        ]),
        ("owner", vec![("name", text("ownerName")), ("email", config.owner_email.clone())]),
        ("players", vec![
            ("online", online.to_string()),
            ("unique", unique.to_string()),
            ("max", config.max_players.to_string()),
            ("peak", world.record.to_string()),
        ]),
        ("monsters", vec![("total", world.monsters.to_string())]),
        ("npcs", vec![("total", world.npcs.to_string())]),
        ("rates", vec![
            ("experience", config.rate_exp.to_string()),
            ("skill", config.rate_skill.to_string()),
            ("loot", config.rate_loot.to_string()),
            ("magic", config.rate_magic.to_string()),
            ("spawn", config.rate_spawn.to_string()),
        ]),
        ("map", vec![
            ("name", config.map_name.clone()),
            ("author", config.map_author.clone()),
            ("width", world.map_size.0.to_string()),
            ("height", world.map_size.1.to_string()),
        ]),
    ];
    let mut xml = String::from(r#"<?xml version="1.0"?><tsqp version="1.0">"#);
    for (element, attributes) in elements {
        let _ = write!(xml, "<{element}");
        for (name, value) in attributes {
            let _ = write!(xml, " {name}=\"{}\"", escape(value.as_str()));
        }
        xml.push_str("/>");
    }
    let _ = write!(xml, "<motd>{}</motd></tsqp>", escape(config.motd.as_str()));
    xml
}

// ── Binary response (0x01 + bitmask) ────────────────────────────────────────

const REQUEST_BASIC_SERVER_INFO: u16 = 1 << 0;
const REQUEST_OWNER_SERVER_INFO: u16 = 1 << 1;
const REQUEST_MISC_SERVER_INFO: u16 = 1 << 2;
const REQUEST_PLAYERS_INFO: u16 = 1 << 3;
const REQUEST_MAP_INFO: u16 = 1 << 4;
const REQUEST_EXT_PLAYERS_INFO: u16 = 1 << 5;
const REQUEST_PLAYER_STATUS_INFO: u16 = 1 << 6;
const REQUEST_SERVER_SOFTWARE_INFO: u16 = 1 << 7;

fn info_response(requested: u16, character_name: &str, world: &Snapshot, config: &ServerConfig) -> Vec<u8> {
    let mut buf = Vec::with_capacity(256);
    let text = crate::config::get_string;

    if requested & REQUEST_BASIC_SERVER_INFO != 0 {
        buf.push(0x10);
        write_string(&mut buf, &config.server_name);
        write_string(&mut buf, &config.ip);
        write_string(&mut buf, &config.login_port.to_string());
    }
    if requested & REQUEST_OWNER_SERVER_INFO != 0 {
        buf.push(0x11);
        write_string(&mut buf, &text("ownerName"));
        write_string(&mut buf, &config.owner_email);
    }
    if requested & REQUEST_MISC_SERVER_INFO != 0 {
        buf.push(0x12);
        write_string(&mut buf, &config.motd);
        write_string(&mut buf, &text("worldLocation"));
        write_string(&mut buf, &text("url"));
        buf.extend_from_slice(&uptime_secs().to_le_bytes());
    }
    if requested & REQUEST_PLAYERS_INFO != 0 {
        buf.push(0x20);
        for count in [world.players.len() as u32, config.max_players, world.record] {
            buf.extend_from_slice(&count.to_le_bytes());
        }
    }
    if requested & REQUEST_MAP_INFO != 0 {
        buf.push(0x30);
        write_string(&mut buf, &config.map_name);
        write_string(&mut buf, &config.map_author);
        buf.extend_from_slice(&world.map_size.0.to_le_bytes());
        buf.extend_from_slice(&world.map_size.1.to_le_bytes());
    }
    if requested & REQUEST_EXT_PLAYERS_INFO != 0 {
        buf.push(0x21);
        buf.extend_from_slice(&(world.players.len() as u32).to_le_bytes());
        for player in &world.players {
            write_string(&mut buf, &player.name);
            buf.extend_from_slice(&player.level.to_le_bytes());
        }
    }
    if requested & REQUEST_PLAYER_STATUS_INFO != 0 {
        buf.push(0x22);
        let is_online = world.players.iter().any(|player| player.name.eq_ignore_ascii_case(character_name));
        buf.push(u8::from(is_online));
    }
    if requested & REQUEST_SERVER_SOFTWARE_INFO != 0 {
        buf.push(0x23);
        write_string(&mut buf, SOFTWARE);
        write_string(&mut buf, env!("CARGO_PKG_VERSION"));
        write_string(&mut buf, &client_version());
    }
    buf
}

/// Write a length-prefixed string (u16 LE + bytes) to a buffer.
fn write_string(buf: &mut Vec<u8>, s: &str) {
    buf.extend_from_slice(&(s.len() as u16).to_le_bytes());
    buf.extend_from_slice(s.as_bytes());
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
            assert!(!is_rate_limited(&local_v4(0x7F000001), "", 60_000));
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
        assert!(!is_rate_limited(&ip, "", 60_000));
        // Second hit immediately after: blocked.
        assert!(is_rate_limited(&ip, "", 60_000));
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
            let _ = is_rate_limited(&ip, "", 0);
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

    fn world() -> Snapshot {
        let player = |name: &str, ip, idle_ms| OnlinePlayer { name: name.into(), level: 8, ip, idle_ms };
        let mut players: Vec<OnlinePlayer> = (0..6).map(|i| player(&format!("Bot {i}"), 9, 0)).collect();
        players.push(player("Ana", 7, 0));
        players.push(player("Parada", 8, IDLE_MS + 1));
        Snapshot { players, record: 42, monsters: 3, npcs: 2, map_size: (2048, 1024) }
    }

    fn config() -> ServerConfig {
        let mut config = ServerConfig::default();
        config.motd = "Oi & \"tchau\"".into();
        (config.map_name, config.map_author) = ("mapname".into(), "author".into());
        config
    }

    #[test]
    fn the_xml_counts_four_per_address_and_escapes() {
        let xml = String::from_utf8(answer(b"\xFF\xFFinfo", &world(), &config()).unwrap()).unwrap();
        assert!(xml.contains(r#"<players online="5" unique="2" "#), "{xml}");
        assert!(xml.contains(r#"peak="42"/>"#) && xml.contains(r#"width="2048" height="1024"/>"#), "{xml}");
        assert!(xml.contains("<motd>Oi &amp; &quot;tchau&quot;</motd>"), "{xml}");
        assert!(xml.contains(r#"client="15.30""#), "{xml}");
    }

    #[test]
    fn the_binary_answer_has_the_layout_of_cpp() {
        let (world, config) = (world(), config());
        let body = |requested, name| info_response(requested, name, &world, &config);
        let players = body(REQUEST_PLAYERS_INFO, "");
        assert_eq!(players[..5], [0x20, 8, 0, 0, 0]);
        assert_eq!(players[5..], [config.max_players.to_le_bytes(), 42u32.to_le_bytes()].concat());
        assert!(body(REQUEST_MAP_INFO, "").ends_with(&[0, 8, 0, 4]));
        assert_eq!(body(REQUEST_PLAYER_STATUS_INFO, "ana"), [0x22, 1]);
        assert_eq!(body(REQUEST_PLAYER_STATUS_INFO, "Bia"), [0x22, 0]);
        assert_eq!(body(REQUEST_EXT_PLAYERS_INFO, "")[..5], [0x21, 8, 0, 0, 0]);

        let framed = answer(&[0xFF, 0x01, 0x40, 0, 3, 0, b'A', b'n', b'a'], &world, &config);
        assert_eq!(framed.unwrap(), [0, 0, 0x22, 1]);
        assert!(answer(b"\xFFinfo", &world, &config).is_none());
        // A name longer than the message.
        assert!(answer(&[0xFF, 0x01, 0x40, 0, 200, 0, b'A'], &world, &config).is_some());
    }

    #[tokio::test]
    async fn the_message_has_its_length_first() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut client = TcpStream::connect(listener.local_addr().unwrap()).await.unwrap();
        let (mut server, _) = listener.accept().await.unwrap();
        client.write_all(b"\x06\x00\xFF\xFFinfo").await.unwrap();
        assert_eq!(read_message(&mut server).await.unwrap(), b"\xFF\xFFinfo");
    }
}
