//! Single-server Tibia protocol connection (HTTP login + TCP handshake + read/write).
//!
//! Based on holybaiak-bot-stress bot.rs. Simplified — no TUI, no metrics, no retry.
//! Just enough to connect, log in, send actions, and capture all S→C packets.

use std::io;
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use flate2::read::DeflateDecoder;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

use crate::crypto::rsa::RsaEncryptor;
use crate::crypto::xtea;
use crate::crypto::adler32;
use crate::network::message::OutputMessage;

/// A packet received from the server. Already decrypted/decompressed.
/// The first byte is the opcode; remaining bytes are the payload.
#[derive(Debug, Clone)]
pub struct ServerPacket {
    pub bytes: Vec<u8>,
    pub recv_instant_ms: u64,
}

impl ServerPacket {
    pub fn opcode(&self) -> u8 {
        if self.bytes.is_empty() {
            0
        } else {
            self.bytes[0]
        }
    }
}

/// Configuration for connecting to a single Tibia server.
#[derive(Debug, Clone)]
pub struct ServerConfig {
    pub label: String, // "canary" or "rust" — for logging
    pub login_url: String, // e.g. http://127.0.0.1/login.php
    pub game_host: String, // override if not in HTTP response
    pub game_port: u16,
    pub account_name: String,
    pub password: String,
    pub character_name: String,
    pub protocol_version: u16,
    pub client_version: u32,
    pub client_version_string: String,
    /// Proxy identification prefix sent before the challenge. Canary reads this
    /// optionally via `parseProxyIdentification`, Rust requires it (it's how it
    /// distinguishes the "new protocol" path that sends the challenge).
    /// Must match `serverName` in config.lua + trailing `\n`.
    pub server_name: String,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            label: String::new(),
            login_url: "http://127.0.0.1/logintoken.php".to_string(),
            game_host: "127.0.0.1".to_string(),
            game_port: 7173,
            account_name: String::new(),
            password: String::new(),
            character_name: String::new(),
            // Tibia 15.25 — MUST match Crystal `core.hpp::CLIENT_VERSION` exactly.
            // If clientVersion != CLIENT_VERSION, `protocolgame.cpp:908` disconnects.
            // version ≥ 1334 skips the legacy `datRevision` u16 field.
            protocol_version: 1525,
            client_version: 1525,
            client_version_string: "15.25".to_string(),
            server_name: "OTServBR-Global\n".to_string(),
        }
    }
}

/// Response from the HTTP login endpoint.
#[derive(Debug)]
struct LoginResponse {
    session_key: String,
    character_name: String,
    game_host: String,
    game_port: u16,
}

/// An established game connection.
/// Owns the TcpStream + XTEA key + sequence counters.
pub struct Connection {
    pub label: String,
    stream: TcpStream,
    xtea_key: [u32; 4],
    client_seq: u32,
    server_seq: u32,
    first_message: bool,
    t0_ms: u64,
}

impl Connection {
    /// Full login flow: HTTP login → TCP connect → send game login packet → return connection.
    /// The connection is ready to read server packets.
    pub async fn connect(cfg: &ServerConfig) -> Result<Self> {
        tracing::info!("[{}] logging in via HTTP: {}", cfg.label, cfg.login_url);
        let login = http_login(cfg).await.context("http_login")?;
        tracing::info!(
            "[{}] login OK: character={} game={}:{}",
            cfg.label,
            login.character_name,
            login.game_host,
            login.game_port
        );

        // Prefer server-specified game host/port, fall back to config override
        let host = if !cfg.game_host.is_empty() {
            cfg.game_host.clone()
        } else {
            login.game_host
        };
        let port = if cfg.game_port != 0 {
            cfg.game_port
        } else {
            login.game_port
        };

        tracing::info!("[{}] connecting TCP {}:{}", cfg.label, host, port);
        // Retry with backoff on transient OS errors. WSAENOBUFS on Windows
        // (signalled as ErrorKind::Other with raw_os_error == 10055) appears
        // when too many sockets accumulate in TIME_WAIT after rapid
        // connect/close cycles in the chained cross-val. ConnectionRefused
        // is also retried in case the listener briefly stops accepting
        // (e.g. during a save burst). Other errors abort immediately.
        let mut stream = {
            let mut last_err: Option<anyhow::Error> = None;
            let mut got = None;
            for attempt in 0..5u32 {
                match TcpStream::connect((host.as_str(), port)).await {
                    Ok(s) => { got = Some(s); break; }
                    Err(e) => {
                        let retryable = matches!(
                            e.raw_os_error(),
                            Some(10055) | Some(10061) | Some(11) | Some(99) | Some(105)
                        );
                        if !retryable || attempt == 4 {
                            return Err(anyhow::Error::new(e))
                                .with_context(|| format!("TCP connect to {}:{}", host, port));
                        }
                        let backoff = Duration::from_millis(100 * (1u64 << attempt));
                        tracing::warn!(
                            "[{}] TCP connect attempt {} failed ({}), retrying in {}ms",
                            cfg.label, attempt + 1, e, backoff.as_millis()
                        );
                        last_err = Some(anyhow::Error::new(e));
                        tokio::time::sleep(backoff).await;
                    }
                }
            }
            got.ok_or_else(|| last_err.unwrap_or_else(|| anyhow!("TCP connect retries exhausted")))?
        };
        stream.set_nodelay(true)?;

        // Send proxy identification prefix (server name + \n). Canary reads this
        // optionally via parseProxyIdentification — if first byte matches the
        // server name, it consumes the whole prefix before reading the login
        // packet. Rust's handle_game_login REQUIRES this prefix: it reads 2 bytes
        // first and only sends the challenge if they look like printable ASCII.
        if !cfg.server_name.is_empty() {
            stream
                .write_all(cfg.server_name.as_bytes())
                .await
                .context("send server name prefix")?;
            stream.flush().await?;
        }

        // Random XTEA key
        let xtea_key: [u32; 4] = [
            rand::random(),
            rand::random(),
            rand::random(),
            rand::random(),
        ];

        // Read server challenge (0x1F + u32 timestamp + u8 random)
        let (timestamp, random_byte) = read_challenge(&mut stream)
            .await
            .context("read challenge")?;
        tracing::debug!(
            "[{}] challenge received: ts={} rand={}",
            cfg.label,
            timestamp,
            random_byte
        );

        // Send game login packet
        send_game_login(
            &mut stream,
            cfg,
            &xtea_key,
            &login.session_key,
            &login.character_name,
            timestamp,
            random_byte,
        )
        .await
        .context("send game login")?;

        Ok(Self {
            label: cfg.label.clone(),
            stream,
            xtea_key,
            client_seq: 0,
            server_seq: 0,
            first_message: true,
            t0_ms: now_ms(),
        })
    }

    /// Read the next server packet. Blocks until a full packet arrives or the connection closes.
    pub async fn recv_packet(&mut self) -> Result<ServerPacket> {
        loop {
            // Header: [u16 blockCount]
            let mut header = [0u8; 2];
            self.stream.read_exact(&mut header).await?;
            let block_count = u16::from_le_bytes(header) as usize;

            // Body: [u32 seq_or_checksum][blockCount * 8 bytes encrypted]
            let body_size = 4 + block_count * 8;
            let mut body = vec![0u8; body_size];
            self.stream.read_exact(&mut body).await?;

            let seq_or_checksum = u32::from_le_bytes([body[0], body[1], body[2], body[3]]);

            if self.first_message {
                self.first_message = false;
            } else if seq_or_checksum == 0 {
                // Connection ping — skip
                continue;
            } else {
                self.server_seq = (self.server_seq + 1) & 0x7FFFFFFF;
            }

            let encrypted = &mut body[4..];
            if encrypted.is_empty() || encrypted.len() % 8 != 0 {
                continue;
            }
            xtea::decrypt(encrypted, &self.xtea_key);

            let padding_size = encrypted[0] as usize;
            let inner_end = encrypted.len().saturating_sub(padding_size);
            if inner_end <= 1 {
                continue;
            }
            let payload = &encrypted[1..inner_end];

            let compressed = (seq_or_checksum & 0x80000000) != 0;
            let bytes = if compressed {
                decompress(payload).context("zlib decompress")?
            } else {
                payload.to_vec()
            };

            if bytes.is_empty() {
                continue;
            }

            return Ok(ServerPacket {
                bytes,
                recv_instant_ms: now_ms() - self.t0_ms,
            });
        }
    }

    /// Read packets until `timeout` elapses with no new packet. Returns all packets received.
    /// Used to drain the "burst" of packets a server sends in response to a single action.
    pub async fn drain_packets(&mut self, quiet_window: Duration) -> Result<Vec<ServerPacket>> {
        // Safety net: absolute max drain time prevents infinite loops when
        // monsters or other server-side AI generate continuous packets that
        // keep resetting the quiet_window timer (e.g. rats walking every
        // 350ms while quiet_window is 400ms). 10s is generous enough for
        // any legitimate burst but prevents the 45s process timeout.
        let max_drain = Duration::from_secs(10);
        let deadline = tokio::time::Instant::now() + max_drain;

        let mut packets = Vec::new();
        loop {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                tracing::warn!(
                    "drain_packets: max_drain_duration ({}s) exceeded with {} packets collected — breaking",
                    max_drain.as_secs(),
                    packets.len()
                );
                break;
            }
            let wait = quiet_window.min(remaining);
            match tokio::time::timeout(wait, self.recv_packet()).await {
                Ok(Ok(pkt)) => packets.push(pkt),
                Ok(Err(e)) if is_fatal_io(&e) => return Err(e),
                Ok(Err(_)) => break,
                Err(_) => break, // quiet window elapsed or deadline hit
            }
        }
        Ok(packets)
    }

    /// Send a raw action to the server. The bytes should be the unencrypted payload
    /// (opcode + fields). This function wraps in the block format + XTEA encrypt.
    pub async fn send_raw(&mut self, payload: &[u8]) -> Result<()> {
        // Build block: [u8 paddingSize][payload][padding]
        let total_with_pad = 1 + payload.len();
        let padding = (8 - (total_with_pad % 8)) % 8;
        let padded_len = total_with_pad + padding;

        let mut block = vec![0u8; padded_len];
        block[0] = padding as u8;
        block[1..1 + payload.len()].copy_from_slice(payload);

        // XTEA encrypt
        xtea::encrypt(&mut block, &self.xtea_key);

        // Wire: [u16 blockCount][u32 seq][encrypted block]
        let block_count = (padded_len / 8) as u16;
        self.client_seq = (self.client_seq + 1) & 0x7FFFFFFF;
        let seq = self.client_seq;

        let mut wire = Vec::with_capacity(2 + 4 + padded_len);
        wire.extend_from_slice(&block_count.to_le_bytes());
        wire.extend_from_slice(&seq.to_le_bytes());
        wire.extend_from_slice(&block);

        self.stream.write_all(&wire).await?;
        self.stream.flush().await?;
        Ok(())
    }
}

// =============================================================================
// HTTP login
// =============================================================================

async fn http_login(cfg: &ServerConfig) -> Result<LoginResponse> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()?;

    let payload = serde_json::json!({
        "type": "login",
        "email": cfg.account_name,
        "password": cfg.password,
        "stayloggedin": true,
    });

    // IMPORTANT: Znote AAC's logintoken.php requires User-Agent == "Mozilla/5.0"
    // (exact match) to dispatch into the JSON webservice handler. Any other
    // value returns the HTML login page (and our JSON parse fails).
    let resp = client
        .post(&cfg.login_url)
        .header("Content-Type", "application/json")
        .header("User-Agent", "Mozilla/5.0")
        .json(&payload)
        .send()
        .await?;

    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        bail!("HTTP login {}: {}", status, body);
    }

    let json: serde_json::Value = resp.json().await?;

    if let Some(err) = json.get("errorMessage").and_then(|v| v.as_str()) {
        bail!("login error: {}", err);
    }
    if let Some(err) = json.get("error").and_then(|v| v.as_str()) {
        bail!("login error: {}", err);
    }

    let session_key = json
        .get("session")
        .and_then(|s| s.get("sessionkey").or_else(|| s.get("key")))
        .and_then(|v| v.as_str())
        .map(String::from)
        .unwrap_or_else(|| format!("{}\n{}", cfg.account_name, cfg.password));

    let character_name = if !cfg.character_name.is_empty() {
        cfg.character_name.clone()
    } else {
        json.get("playdata")
            .and_then(|pd| pd.get("characters"))
            .and_then(|c| c.as_array())
            .and_then(|a| a.first())
            .and_then(|ch| {
                ch.get("name")
                    .or_else(|| ch.get("worldplayer"))
                    .and_then(|v| v.as_str())
            })
            .map(String::from)
            .ok_or_else(|| anyhow!("no character in login response"))?
    };

    let (game_host, game_port) = if !cfg.game_host.is_empty() && cfg.game_port != 0 {
        (cfg.game_host.clone(), cfg.game_port)
    } else {
        json.get("playdata")
            .and_then(|pd| pd.get("worlds"))
            .and_then(|w| w.as_array())
            .and_then(|arr| arr.first())
            .map(|world| {
                let host = world
                    .get("externaladdress")
                    .or_else(|| world.get("ip"))
                    .or_else(|| world.get("host"))
                    .and_then(|v| v.as_str())
                    .unwrap_or(&cfg.game_host)
                    .to_string();
                let port = world
                    .get("externalport")
                    .or_else(|| world.get("port"))
                    .or_else(|| world.get("gameport"))
                    .and_then(|v| v.as_u64())
                    .unwrap_or(cfg.game_port as u64) as u16;
                (host, port)
            })
            .unwrap_or((cfg.game_host.clone(), cfg.game_port))
    };

    Ok(LoginResponse {
        session_key,
        character_name,
        game_host,
        game_port,
    })
}

// =============================================================================
// Challenge read + game login packet
// =============================================================================

async fn read_challenge(stream: &mut TcpStream) -> Result<(u32, u8)> {
    // Read [u16 blockCount][u32 checksum][block]
    let mut header = [0u8; 2];
    stream.read_exact(&mut header).await?;
    let block_count = u16::from_le_bytes(header) as usize;
    let body_size = 4 + block_count * 8;
    let mut body = vec![0u8; body_size];
    stream.read_exact(&mut body).await?;

    // Challenge packet is unencrypted. Payload starts at body[4+1..] (skip checksum + padding byte).
    // Format after padding byte: [u8 opcode=0x1F][u32 timestamp][u8 random]
    if body.len() < 4 + 1 + 6 {
        bail!("challenge packet too short: {} bytes", body.len());
    }
    let padding_size = body[4] as usize;
    let inner_end = body.len().saturating_sub(padding_size);
    let payload = &body[5..inner_end];

    if payload.len() < 6 || payload[0] != 0x1F {
        bail!(
            "unexpected challenge packet: first bytes = {:?}",
            &payload[..payload.len().min(8)]
        );
    }
    let timestamp = u32::from_le_bytes([payload[1], payload[2], payload[3], payload[4]]);
    let random_byte = payload[5];
    Ok((timestamp, random_byte))
}

async fn send_game_login(
    stream: &mut TcpStream,
    cfg: &ServerConfig,
    xtea_key: &[u32; 4],
    session_key: &str,
    character_name: &str,
    timestamp: u32,
    random_byte: u8,
) -> Result<()> {
    let rsa = RsaEncryptor::new();

    let mut rsa_plain = [0u8; 128];
    let mut pos = 0;

    rsa_plain[pos] = 0x00;
    pos += 1;
    for &k in xtea_key {
        rsa_plain[pos..pos + 4].copy_from_slice(&k.to_le_bytes());
        pos += 4;
    }
    rsa_plain[pos] = 0; // gamemaster flag
    pos += 1;

    // Session key
    let sk = session_key.as_bytes();
    rsa_plain[pos..pos + 2].copy_from_slice(&(sk.len() as u16).to_le_bytes());
    pos += 2;
    rsa_plain[pos..pos + sk.len()].copy_from_slice(sk);
    pos += sk.len();

    // Character name
    let cn = character_name.as_bytes();
    rsa_plain[pos..pos + 2].copy_from_slice(&(cn.len() as u16).to_le_bytes());
    pos += 2;
    rsa_plain[pos..pos + cn.len()].copy_from_slice(cn);
    pos += cn.len();

    // Challenge
    rsa_plain[pos..pos + 4].copy_from_slice(&timestamp.to_le_bytes());
    pos += 4;
    rsa_plain[pos] = random_byte;

    let rsa_encrypted = rsa.encrypt(&rsa_plain);

    // Inner payload
    let mut inner = OutputMessage::new();
    inner.add_u8(0x0A); // CLIENT_PENDING_GAME
    inner.add_u16(2); // OS: Windows
    inner.add_u16(cfg.protocol_version);
    inner.add_u32(cfg.client_version);
    inner.add_string(&cfg.client_version_string);
    inner.add_string(""); // Asset hash
    inner.add_u8(0); // Preview state
    inner.add_bytes(&rsa_encrypted);

    let inner_bytes = inner.into_bytes();

    // Wrap: [u16 blockCount][u32 checksum][u8 paddingSize][payload][padding]
    let total_with_pad = 1 + inner_bytes.len();
    let padding = (8 - (total_with_pad % 8)) % 8;
    let padded_len = total_with_pad + padding;

    let mut block = vec![0u8; padded_len];
    block[0] = padding as u8;
    block[1..1 + inner_bytes.len()].copy_from_slice(&inner_bytes);

    let block_count = (padded_len / 8) as u16;
    let checksum = adler32(&block);

    let mut wire = Vec::with_capacity(2 + 4 + padded_len);
    wire.extend_from_slice(&block_count.to_le_bytes());
    wire.extend_from_slice(&checksum.to_le_bytes());
    wire.extend_from_slice(&block);

    stream.write_all(&wire).await?;
    stream.flush().await?;
    Ok(())
}

// =============================================================================
// Helpers
// =============================================================================

fn decompress(data: &[u8]) -> Result<Vec<u8>> {
    use std::io::Read;
    let mut decoder = DeflateDecoder::new(data);
    let mut buf = Vec::with_capacity(data.len() * 4);
    decoder
        .read_to_end(&mut buf)
        .context("zlib decompress")?;
    Ok(buf)
}

fn is_fatal_io(err: &anyhow::Error) -> bool {
    err.downcast_ref::<io::Error>()
        .map(|e| {
            !matches!(
                e.kind(),
                io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
            )
        })
        .unwrap_or(true)
}

fn now_ms() -> u64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}
