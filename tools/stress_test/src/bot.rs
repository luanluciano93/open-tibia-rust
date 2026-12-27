//! Bot state machine. One tokio task per bot.
//!
//! INIT → LOGIN → (loop: IDLE → ACTION) → LOGOUT → DONE
//!
//! Every bot picks a weighted-random action each tick, serializes it via
//! test_harness's `Action::to_payload()`, sends it through its `Connection`,
//! then drains any response packets (with a short quiet window) to measure
//! latency. All events flow back to the aggregator through the metrics mpsc.

use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use rand::rngs::SmallRng;
use rand::{Rng, SeedableRng};
use tokio::sync::{mpsc, watch};
use tokio::time::timeout;

use test_harness::action::{Action, Direction};
use test_harness::connection::{Connection, ServerConfig};

use crate::metrics::{BotEvent, ErrorKind, FinishReason};

#[derive(Debug, Clone)]
pub struct BotConfig {
    pub id: u32,
    pub account_name: String,
    pub password: String,
    pub character_name: String,
    pub server: ServerConfig,
    /// How long this bot should stay online executing actions.
    pub duration: Duration,
    /// Minimum think time between actions.
    pub min_think_ms: u64,
    /// Maximum think time between actions.
    pub max_think_ms: u64,
    /// Quiet window for draining response packets after each action.
    pub drain_quiet_ms: u64,
    /// Probe mode (single-bot): measure latency as time-to-first-packet
    /// instead of accumulating drain_quiet_ms into every measurement.
    pub probe_mode: bool,
    /// Max wait (ms) for first response packet in probe mode.
    pub probe_timeout_ms: u64,
}

/// Weighted action kinds — keep it small and safe.
/// Weights sum to 100. Only actions that don't mutate persistent state in
/// ways we can't undo (no trading, no imbuements, no forge) — we want the
/// stress to focus on the protocol and the game loop, not to ruin the DB.
const WEIGHTS: &[(ActionKind, u32)] = &[
    (ActionKind::Walk, 40),
    (ActionKind::Say, 20),
    (ActionKind::Turn, 10),
    (ActionKind::LookAround, 10),
    (ActionKind::RequestChannels, 5),
    (ActionKind::StopAutoWalk, 5),
    (ActionKind::FightModeToggle, 5),
    (ActionKind::Idle, 5),
];

#[derive(Debug, Clone, Copy)]
enum ActionKind {
    Walk,
    Say,
    Turn,
    LookAround,
    RequestChannels,
    StopAutoWalk,
    FightModeToggle,
    Idle,
}

impl ActionKind {
    fn name(self) -> &'static str {
        match self {
            ActionKind::Walk => "walk",
            ActionKind::Say => "say",
            ActionKind::Turn => "turn",
            ActionKind::LookAround => "look_around",
            ActionKind::RequestChannels => "request_channels",
            ActionKind::StopAutoWalk => "stop_auto_walk",
            ActionKind::FightModeToggle => "fight_mode",
            ActionKind::Idle => "idle",
        }
    }
}

/// Pick a weighted-random action kind.
fn pick_kind(rng: &mut SmallRng) -> ActionKind {
    let total: u32 = WEIGHTS.iter().map(|(_, w)| *w).sum();
    let mut roll = rng.gen_range(0..total);
    for (kind, w) in WEIGHTS {
        if roll < *w {
            return *kind;
        }
        roll -= *w;
    }
    ActionKind::Walk
}

/// Random direction including diagonals — valid for Walk (0x65-0x68+).
fn random_direction(rng: &mut SmallRng) -> Direction {
    match rng.gen_range(0..8) {
        0 => Direction::North,
        1 => Direction::East,
        2 => Direction::South,
        3 => Direction::West,
        4 => Direction::NorthEast,
        5 => Direction::SouthEast,
        6 => Direction::SouthWest,
        _ => Direction::NorthWest,
    }
}

/// Random cardinal direction only — required for Turn (0x6F) which rejects
/// diagonals at the protocol level.
fn random_cardinal(rng: &mut SmallRng) -> Direction {
    match rng.gen_range(0..4) {
        0 => Direction::North,
        1 => Direction::East,
        2 => Direction::South,
        _ => Direction::West,
    }
}

/// Build a concrete Action from a kind + RNG.
fn build_action(kind: ActionKind, rng: &mut SmallRng) -> Option<Action> {
    match kind {
        ActionKind::Walk => Some(Action::Walk { dir: random_direction(rng) }),
        ActionKind::Turn => Some(Action::Turn { dir: random_cardinal(rng) }),
        ActionKind::Say => {
            // Short, benign messages. Never trigger chat commands (`/`).
            let msgs = [
                "hello", "hi there", "nice day", "test", "ok",
                "just walking", "lorem ipsum", "...", "yo", "greetings",
            ];
            let text = msgs[rng.gen_range(0..msgs.len())].to_string();
            Some(Action::Say {
                channel: None,
                target: None,
                text,
            })
        }
        ActionKind::LookAround => {
            // LookAt a non-existent tile — server responds with a message or
            // silently no-ops, either way it's harmless bandwidth.
            Some(Action::LookAt {
                pos: [0, 0, 7],
                sprite_id: 0,
                stack_pos: 0,
            })
        }
        ActionKind::RequestChannels => Some(Action::RequestChannels),
        ActionKind::StopAutoWalk => Some(Action::StopAutoWalk),
        ActionKind::FightModeToggle => {
            let fight = rng.gen_range(1..=3);
            let chase = rng.gen_range(0..=1);
            Some(Action::FightMode {
                fight_mode: fight,
                chase_mode: chase,
                secure_mode: 1,
            })
        }
        ActionKind::Idle => None, // no action, just wait
    }
}

/// Main bot entrypoint — runs until `duration` elapses or `cancel` fires.
pub async fn run_bot(
    cfg: BotConfig,
    tx: mpsc::UnboundedSender<BotEvent>,
    mut cancel: watch::Receiver<bool>,
) {
    let bot_id = cfg.id;
    let _ = tx.send(BotEvent::Spawned { bot_id });

    let started = Instant::now();
    let mut total_actions: u64 = 0;

    // Phase 1: login
    let conn = match do_login(&cfg, &mut cancel).await {
        Ok(conn) => {
            let _ = tx.send(BotEvent::Connected { bot_id });
            conn
        }
        Err(e) => {
            let _ = tx.send(BotEvent::Error {
                bot_id,
                kind: ErrorKind::LoginFail,
                detail: format!("{:#}", e),
            });
            let _ = tx.send(BotEvent::Finished {
                bot_id,
                reason: FinishReason::LoginFailed,
                total_actions: 0,
                online_ms: started.elapsed().as_millis() as u64,
            });
            return;
        }
    };

    // Phase 2: action loop
    let mut rng = SmallRng::seed_from_u64(bot_id as u64 ^ 0xA5A5_5A5A);
    let mut conn = conn;

    let deadline = started + cfg.duration;
    let drain_quiet = Duration::from_millis(cfg.drain_quiet_ms);

    // Drain the initial login burst before starting action loop. The server
    // sends a LOT of packets after login (map chunks, inventory, skills,
    // etc.) — we don't want those counted as action latency.
    match conn.drain_packets(Duration::from_millis(500)).await {
        Ok(_burst) => {}
        Err(e) => {
            let _ = tx.send(BotEvent::Error {
                bot_id,
                kind: ErrorKind::TcpDisconnect,
                detail: format!("login burst drain: {:#}", e),
            });
            let _ = tx.send(BotEvent::Finished {
                bot_id,
                reason: FinishReason::Disconnected,
                total_actions: 0,
                online_ms: started.elapsed().as_millis() as u64,
            });
            return;
        }
    }

    let mut disconnected = false;

    while Instant::now() < deadline {
        // Cancellation check (Ctrl+C)
        if *cancel.borrow() {
            let _ = tx.send(BotEvent::Finished {
                bot_id,
                reason: FinishReason::Cancelled,
                total_actions,
                online_ms: started.elapsed().as_millis() as u64,
            });
            return;
        }

        // Think time
        let think_ms = rng.gen_range(cfg.min_think_ms..=cfg.max_think_ms);
        tokio::time::sleep(Duration::from_millis(think_ms)).await;

        // Pick + build action
        let kind = pick_kind(&mut rng);
        let action = match build_action(kind, &mut rng) {
            Some(a) => a,
            None => continue, // idle
        };

        let payload = match action.to_payload() {
            Ok(Some(bytes)) => bytes,
            Ok(None) => continue,
            Err(e) => {
                let _ = tx.send(BotEvent::Error {
                    bot_id,
                    kind: ErrorKind::ActionSend,
                    detail: format!("to_payload: {:#}", e),
                });
                continue;
            }
        };

        let sent_at = Instant::now();
        if let Err(e) = conn.send_raw(&payload).await {
            let _ = tx.send(BotEvent::Error {
                bot_id,
                kind: ErrorKind::TcpDisconnect,
                detail: format!("send_raw: {:#}", e),
            });
            disconnected = true;
            break;
        }

        let kind_name = kind.name();
        let _ = tx.send(BotEvent::ActionSent { bot_id, kind: kind_name });
        total_actions += 1;

        // Two measurement modes:
        // - probe (single-bot): wait for the FIRST packet only; record
        //   latency = (now - sent_at) at that instant. Then swallow the
        //   remainder of the burst with a tiny 20ms quiet window so the
        //   socket is clean before the next action. This isolates server
        //   compute time from cross-bot interference.
        // - default (multi-bot): drain with quiet_window; latency is
        //   (now - sent_at) AFTER the quiet window expires, which inflates
        //   measurements when other bots' broadcasts (creature_move, chat)
        //   keep arriving on this socket.
        if cfg.probe_mode {
            let probe_to = Duration::from_millis(cfg.probe_timeout_ms);
            match timeout(probe_to, conn.recv_packet()).await {
                Ok(Ok(pkt)) => {
                    let latency = sent_at.elapsed().as_millis() as u64;
                    let mut total_bytes = pkt.bytes.len() as u64;
                    let mut count: u32 = 1;
                    // Swallow remainder of burst with tiny quiet window so
                    // the next action starts on a clean socket. Doesn't
                    // affect the recorded latency.
                    if let Ok(rest) = conn.drain_packets(Duration::from_millis(20)).await {
                        for p in &rest {
                            total_bytes += p.bytes.len() as u64;
                        }
                        count += rest.len() as u32;
                    }
                    let _ = tx.send(BotEvent::ActionResponse {
                        bot_id,
                        latency_ms: latency,
                        packet_count: count,
                        bytes: total_bytes,
                    });
                }
                Ok(Err(e)) => {
                    let _ = tx.send(BotEvent::Error {
                        bot_id,
                        kind: ErrorKind::TcpDisconnect,
                        detail: format!("probe recv: {:#}", e),
                    });
                    disconnected = true;
                    break;
                }
                Err(_) => {
                    // No response within probe timeout — normal for silent
                    // actions like Walk that may not echo a packet back.
                }
            }
        } else {
            // Drain response packets for this action — capped by drain_quiet.
            // We measure latency as (first_packet_ms - sent_at).
            let drain_result = timeout(
                Duration::from_secs(2),
                conn.drain_packets(drain_quiet),
            )
            .await;

            match drain_result {
                Ok(Ok(pkts)) if !pkts.is_empty() => {
                    let latency = sent_at.elapsed().as_millis() as u64;
                    let bytes: u64 = pkts.iter().map(|p| p.bytes.len() as u64).sum();
                    let _ = tx.send(BotEvent::ActionResponse {
                        bot_id,
                        latency_ms: latency,
                        packet_count: pkts.len() as u32,
                        bytes,
                    });
                }
                Ok(Ok(_empty)) => {
                    // No packets in quiet window — normal for silent actions
                    // like Walk when the server batches. Don't record latency.
                }
                Ok(Err(e)) => {
                    let _ = tx.send(BotEvent::Error {
                        bot_id,
                        kind: ErrorKind::TcpDisconnect,
                        detail: format!("drain: {:#}", e),
                    });
                    disconnected = true;
                    break;
                }
                Err(_) => {
                    let _ = tx.send(BotEvent::Error {
                        bot_id,
                        kind: ErrorKind::Timeout,
                        detail: "drain > 2s".to_string(),
                    });
                    // don't break — timeout on drain is survivable
                }
            }
        }
    }

    // Phase 3: logout. Best-effort, no 0x14 LOGOUT packet needed — just drop
    // the connection. The server's `unregister_player` handles cleanup.
    drop(conn);

    let reason = if disconnected {
        FinishReason::Disconnected
    } else {
        FinishReason::Clean
    };
    let _ = tx.send(BotEvent::Finished {
        bot_id,
        reason,
        total_actions,
        online_ms: started.elapsed().as_millis() as u64,
    });
}

async fn do_login(
    cfg: &BotConfig,
    cancel: &mut watch::Receiver<bool>,
) -> Result<Connection> {
    // Build the per-bot server config by cloning the shared template and
    // overlaying account/character/password.
    let mut server = cfg.server.clone();
    server.account_name = cfg.account_name.clone();
    server.password = cfg.password.clone();
    server.character_name = cfg.character_name.clone();
    server.label = format!("bot-{:03}", cfg.id);

    // Enforce a hard login timeout to surface hangs.
    let login_fut = Connection::connect(&server);
    tokio::select! {
        biased;
        _ = cancel.changed() => {
            anyhow::bail!("cancelled during login");
        }
        res = timeout(Duration::from_secs(15), login_fut) => {
            let conn = res.context("login timeout (>15s)")??;
            Ok(conn)
        }
    }
}
