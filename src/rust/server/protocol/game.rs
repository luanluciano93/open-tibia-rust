//! Protocol Game — game server protocol entry point.
//!
//! Port 7172, identifier 0x00, checksum Sequence.
//! Maps to C++ `src/server/network/protocol/protocolgame.cpp`.
//!
//! Structure follows Crystal / TibiaTrace convention:
//! - protocolgame/parse.rs   → C→S packet parsing (ProtocolGame::parsePacket)
//! - protocolgame/send.rs    → S→C packet sending (ProtocolGame::send*)
//! - protocolgame/opcodes.rs → C2S/S2C opcode enums
//! - game_loop.rs            → packet dispatch loop (ProtocolGame::onRecv*)
//! - game.rs (this)          → login handler + re-exports

use crate::crypto::rsa_cipher::{RsaManager, RSA_BLOCK_SIZE};
use crate::crypto::xtea::XteaKey;
use crate::database::connection::DB_POOL;
use crate::database::{bans, queries};
use crate::network::message::NetworkMessage;
use crate::network::output::OutputMessage;
use crate::server::connection::Connection;
use crate::server::protocol::protocolgame::send::{send_disconnect, DisconnectReason};
use anyhow::{bail, Context, Result};
use std::time::Duration;
use tracing::{debug, info};

/// Hard cap on the entire game-login handshake (server-name read + challenge
/// send + login packet read + RSA decrypt + DB lookup). A well-behaved client
/// completes the dance in well under 1s; anything beyond 10s is a slowloris
/// or a stuck DB. status.rs uses 5s; game has more work (DB) so we double it.
const GAME_LOGIN_TIMEOUT: Duration = Duration::from_secs(10);

/// Protocol version where the new login layout (with version_str + asset_hash
/// + preview_state appended after `client_version`) became standard. Below
/// this we use the legacy layout which only has the fixed-size header before
/// the RSA block. `1281` ≈ Tibia 12.81, the cutoff documented in TibiaTrace
/// and in C++ `protocolgame.cpp` `parseLoginInfo`.
const LOGIN_EXTENDED_LAYOUT_MIN_PROTOCOL: u16 = 1281;

/// Older clients use other opcodes.
const MIN_PROTOCOL: u16 = 1100;

// Re-export parse + send for backward compatibility
pub use super::protocolgame::parse::{parse_packet, GamePacket};

/// Result of game login authentication.
pub struct GameLoginResult {
    pub character_name: String,
    pub account_id: u32,
    pub player_id: u32,
    pub xtea_key: XteaKey,
    pub session_key: String,
    pub client: ClientKind,
}

/// What the client says about itself in its first packet.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ClientKind {
    /// C++ `OperatingSystem_t` (`CLIENTOS_*`).
    pub system: u8,
    /// It is OTCv8, that does not know the packets of OTClient Redemption.
    pub is_otcv8: bool,
}

impl ClientKind {
    /// Any OTClient (C++ `operatingSystem >= CLIENTOS_OTCLIENT_LINUX`).
    pub fn is_otclient(self) -> bool {
        self.system >= 10
    }

    /// Whether it knows the packets of OTClient Redemption (C++ `isOTCR`).
    pub fn is_otcr(self) -> bool {
        self.is_otclient() && !self.is_otcv8
    }

    /// C++ `Player::getLostPercent`: `CLIENTOS_NEW_WINDOWS` and `CLIENTOS_NEW_MAC`.
    pub fn has_all_blessings(self) -> bool {
        matches!(self.system, 5 | 6)
    }
}

struct PendingGameLogin {
    character_name: String,
    account_descriptor: String,
    password: String,
    xtea_key: XteaKey,
    session_key: String,
    client: ClientKind,
}

/// A refusal that the client shows to the player.
#[derive(Debug, thiserror::Error)]
#[error("{message}")]
struct LoginRefused {
    message: String,
    reason: DisconnectReason,
}

fn refused(message: impl Into<String>) -> anyhow::Error {
    LoginRefused { message: message.into(), reason: DisconnectReason::Default }.into()
}

/// Handle game login — auto-detects protocol format.
///
/// New protocol (14.x+):
///   1. Client sends "ServerName\n"
///   2. Server sends challenge (0x1F)
///   3. Client sends [blockCount][seq][data with RSA]
///
/// Old protocol (OTClient/legacy):
///   1. Client sends [u16 length][u32 adler32][payload with RSA]
///   No server name prefix, no challenge.
///
/// The whole handshake (read + RSA + DB auth) is hard-capped by
/// `GAME_LOGIN_TIMEOUT` to defend against slowloris peers that open a TCP
/// connection but never finish the login dance — without this an attacker
/// could exhaust spawned tasks/DB connections by stalling indefinitely.
pub async fn handle_game_login(conn: &mut Connection, rsa: &RsaManager) -> Result<GameLoginResult> {
    match tokio::time::timeout(GAME_LOGIN_TIMEOUT, handle_game_login_inner(conn, rsa)).await {
        Ok(result) => {
            if let Some(refused) = result.as_ref().err().and_then(|e| e.downcast_ref::<LoginRefused>()) {
                let mut msg = OutputMessage::new();
                send_disconnect(&mut msg, &refused.message, refused.reason);
                conn.send_message(&mut msg).await?;
            }
            result
        }
        Err(_) => bail!(
            "game login handshake exceeded {}s — closing slow/stalled connection",
            GAME_LOGIN_TIMEOUT.as_secs()
        ),
    }
}

async fn handle_game_login_inner(
    conn: &mut Connection,
    rsa: &RsaManager,
) -> Result<GameLoginResult> {
    // Mirror Crystal's `Connection::accept` + `parseProxyIdentification`:
    //
    //   1. Send the login challenge first (C++ schedules `sendLoginChallenge`
    //      via dispatcher on accept; we do it synchronously here — the write
    //      is ~6 bytes and finishes well before the client responds).
    //   2. Read 2 bytes from the wire.
    //   3. Proxy-identification check: if `byte[1] != 0x00` AND the first 2
    //      bytes case-insensitively match the configured `serverName[0..2]`,
    //      treat the stream as proxy-prefixed; otherwise treat the 2 bytes
    //      as the start of a standard login packet (block_count header).
    //
    // The previous Rust implementation used a heuristic ("all printable
    // ASCII") which mis-classified binary login packets (e.g. those starting
    // with `0x01 0x00`) as "new protocol" / "old protocol byte-length", then
    // crashed reading checksum bytes from a 1-3 byte buffer. The C++ check
    // is far more selective because it compares against the actual server
    // name configured in `config.lua`.
    let challenge = send_challenge_legacy(conn).await?;
    debug!(
        "Login challenge sent: ts={}, random={}",
        challenge.timestamp, challenge.random
    );

    let first_data = conn.peek_or_read_raw(2).await?;
    debug!("First 2 bytes after challenge: {:02X?}", first_data);
    let first_two: [u8; 2] = [first_data[0], first_data[1]];

    // Proxy-identification check (matches C++ `parseProxyIdentification`).
    let server_name_bytes = {
        let config = crate::config::current_config().unwrap_or_default();
        config.server_name.into_bytes()
    };
    let is_proxy_id = server_name_bytes.len() >= 2
        && first_two[1] != 0x00
        && first_two[0].eq_ignore_ascii_case(&server_name_bytes[0])
        && first_two[1].eq_ignore_ascii_case(&server_name_bytes[1]);

    let mut msg = if is_proxy_id {
        // Proxy-prefixed: consume the server-name string (terminated by '\n'),
        // then read a fresh login packet (the next 6 bytes are the standard
        // [u16 blockCount][u32 headerWord] header).
        let name = conn.read_server_name_with_prefix(&first_data).await?;
        debug!("Proxy identification accepted: server_name={:?}", name);
        conn.read_first_message()
            .await?
            .ok_or_else(|| anyhow::anyhow!("Connection closed after proxy identification"))?
    } else {
        // Standard path: the 2 bytes we just peeked ARE the start of the
        // login packet header. Continue reading the remaining 4 header bytes
        // plus payload via `read_first_message_with_prefix`.
        debug!("Standard login packet (no proxy prefix)");
        conn.read_first_message_with_prefix(first_two)
            .await?
            .ok_or_else(|| anyhow::anyhow!("Connection closed before login packet"))?
    };

    let buf = msg.buffer();
    let end = buf.len().min(32);
    debug!(
        "Login packet: {} bytes, hex: {:02X?}",
        msg.remaining(),
        &buf[..end]
    );

    let login = parse_login_payload(&mut msg, conn, rsa, &challenge)?;
    finalize_login(login, conn.ipv4()).await
}

/// Parse the login payload (works for both old and new protocol formats).
fn parse_login_payload(
    msg: &mut NetworkMessage,
    conn: &mut Connection,
    rsa: &RsaManager,
    challenge: &Challenge,
) -> Result<PendingGameLogin> {
    let first_byte = msg.read_u8()?;
    debug!("First byte: 0x{:02X}", first_byte);

    let os = msg.read_u16()?;
    let protocol_version = msg.read_u16()?;
    let client_version = msg.read_u32()?;

    // ── Client version validation (C++ CLIENT_VERSION check) ──
    // Accept protocol versions 1100+ (Tibia 11.x through 15.x clients).
    // Reject ancient clients that would send incompatible opcodes.
    // The refusal waits for the XTEA key below.

    // ── Optional fields appended by Tibia 12.81+ clients ──
    // The exact layout depends on `protocol_version`, NOT on a "remaining
    // bytes > 128 + N" heuristic. The previous heuristic was fragile:
    // a legacy client whose RSA block accidentally crossed the 128-byte
    // threshold (because the trailing string lengths summed to >2) would
    // be misparsed and the RSA would land at the wrong offset.
    //
    // Crystal `protocolgame.cpp::parseLoginInfo` reads version_str +
    // asset_hash + preview_state unconditionally for the modern clients
    // it supports — we do the same gated on the protocol version.
    let (_version_str, _asset_hash, _preview_state) =
        if protocol_version >= LOGIN_EXTENDED_LAYOUT_MIN_PROTOCOL {
            let v = msg.read_string()?;
            let h = msg.read_string()?;
            let p = msg.read_u8()?;
            (v, h, p)
        } else {
            (String::new(), String::new(), 0u8)
        };

    debug!(
        "Login: first=0x{:02X}, os={}, proto={}, client={}",
        first_byte, os, protocol_version, client_version
    );

    // RSA block (128 bytes)
    if msg.remaining() < RSA_BLOCK_SIZE {
        bail!("Not enough data for RSA: {} bytes", msg.remaining());
    }
    let mut rsa_block = [0u8; RSA_BLOCK_SIZE];
    rsa_block.copy_from_slice(&msg.read_bytes(RSA_BLOCK_SIZE)?);
    rsa.decrypt(&mut rsa_block)?;

    if rsa_block[0] != 0x00 {
        bail!("RSA failed (byte0=0x{:02X})", rsa_block[0]);
    }

    let mut rsa_msg = NetworkMessage::from_bytes(rsa_block[1..].to_vec());

    // XTEA key (4 x u32)
    let xtea_key: XteaKey = [
        rsa_msg.read_u32()?,
        rsa_msg.read_u32()?,
        rsa_msg.read_u32()?,
        rsa_msg.read_u32()?,
    ];
    debug!(
        "XTEA: {:08X} {:08X} {:08X} {:08X}",
        xtea_key[0], xtea_key[1], xtea_key[2], xtea_key[3]
    );

    conn.set_xtea_key(xtea_key);

    // Credentials
    let _gm_flag = rsa_msg.read_u8()?;
    let session_key = rsa_msg.read_string()?;
    let character_name = rsa_msg.read_string()?;

    if protocol_version < MIN_PROTOCOL {
        return Err(LoginRefused {
            message: "Your client is outdated. Please update it.".into(),
            reason: DisconnectReason::Outdated,
        }
        .into());
    }
    // The answer to the challenge proves that this packet was not recorded.
    let answer = (rsa_msg.read_u32()?, rsa_msg.read_u8()?);
    if answer != (challenge.timestamp, challenge.random) {
        bail!("wrong answer to the login challenge");
    }
    let is_otcv8 = rsa_msg.read_string().is_ok_and(|name| name == "OTCv8");

    info!("Game login: character={}", character_name);

    let (account, password) = parse_session_key(&session_key);
    debug!("Auth: account={}, char={}", account, character_name);

    Ok(PendingGameLogin {
        character_name,
        account_descriptor: account,
        password,
        xtea_key,
        session_key,
        client: ClientKind { system: u8::try_from(os).unwrap_or(0), is_otcv8 },
    })
}

struct Challenge {
    timestamp: u32,
    random: u8,
}

/// Send challenge after receiving server name.
/// Only 0x1F — sent WITHOUT XTEA (first server message).
async fn send_challenge(conn: &mut Connection) -> Result<Challenge> {
    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as u32;
    let random = (timestamp & 0xFF) as u8;

    let mut msg = OutputMessage::new();
    msg.write_u8(0x1F);
    msg.write_u32(timestamp);
    msg.write_u8(random);

    conn.send_message(&mut msg).await?;

    Ok(Challenge { timestamp, random })
}

/// Legacy challenge: same payload but sent before any client data arrives
/// (same as Crystal; used by bots and old clients).
async fn send_challenge_legacy(conn: &mut Connection) -> Result<Challenge> {
    send_challenge(conn).await
}

fn parse_session_key(session_key: &str) -> (String, String) {
    let parts: Vec<&str> = session_key.splitn(2, '\n').collect();
    if parts.len() >= 2 {
        (parts[0].to_string(), parts[1].to_string())
    } else {
        (session_key.to_string(), String::new())
    }
}

async fn finalize_login(login: PendingGameLogin, ip: u32) -> Result<GameLoginResult> {
    let pool = DB_POOL
        .get()
        .context("database pool not initialized for game login")?;

    if let Some(ban) = bans::of_ip(pool, ip).await? {
        return Err(refused(ban.message("IP")));
    }

    let (found, wrong) = if crate::config::get_string("authType") == "session" {
        let found = queries::authenticate_by_session(pool, &login.session_key, &login.character_name).await?;
        (found, "Your session has expired. Please log in again.")
    } else {
        let found = queries::authenticate_session(
            pool,
            &login.account_descriptor,
            &login.password,
            &login.character_name,
        )
        .await?;
        (found, "Your email or password is not correct.")
    };
    let (account_id, player_id) = found.ok_or_else(|| refused(wrong))?;

    if bans::is_name_locked(pool, player_id).await? {
        return Err(refused("Your character has been namelocked."));
    }
    if let Some(ban) = bans::of_account(pool, account_id).await? {
        if !bans::is_exempt(pool, player_id).await? {
            return Err(refused(ban.message("account")));
        }
    }

    if crate::config::get_boolean("togglePlayerLock") {
        let timeout = crate::config::get_unsigned("playerLockTimeout").min(u32::MAX as u64) as u32;
        if let Some(reason) = queries::active_player_lock(pool, player_id, timeout).await? {
            return Err(refused(format!(
                "Your character is locked by a pending transaction ({reason})."
            )));
        }
    }

    Ok(GameLoginResult {
        character_name: login.character_name,
        account_id,
        player_id,
        xtea_key: login.xtea_key,
        session_key: login.session_key,
        client: login.client,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_session_key() {
        let (email, pass) = parse_session_key("test@email.com\nmy_password");
        assert_eq!(email, "test@email.com");
        assert_eq!(pass, "my_password");

        let (email, pass) = parse_session_key("test@email.com\npass\ntoken\n12345");
        assert_eq!(email, "test@email.com");
        assert_eq!(pass, "pass\ntoken\n12345");
    }

    /// Verify the extended-layout cutoff matches the documented protocol
    /// version (Tibia 12.81). Regression guard: if someone changes the
    /// constant, this test forces a deliberate update.
    #[test]
    fn test_extended_layout_cutoff() {
        assert_eq!(LOGIN_EXTENDED_LAYOUT_MIN_PROTOCOL, 1281);
        // Legacy version 1100 must NOT take the extended branch.
        assert!(1100u16 < LOGIN_EXTENDED_LAYOUT_MIN_PROTOCOL);
        // Modern client (e.g. 1322 = 13.22) must take it.
        assert!(1322u16 >= LOGIN_EXTENDED_LAYOUT_MIN_PROTOCOL);
    }

    /// Sanity: the login timeout is generous enough for normal handshakes
    /// (DB lookup ~50-200ms, RSA ~ms, network round trips) yet still bounded.
    #[test]
    fn test_login_timeout_bounds() {
        let secs = GAME_LOGIN_TIMEOUT.as_secs();
        assert!(secs >= 5, "timeout too short for slow DBs: {secs}s");
        assert!(secs <= 30, "timeout too lenient (slowloris risk): {secs}s");
    }
}
