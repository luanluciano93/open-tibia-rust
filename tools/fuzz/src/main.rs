//! open_tibia_rust_fuzz — protocol fuzzer for the Open Tibia Rust server.
//!
//! Sends randomized / mutated C2S packets at the game TCP port and watches
//! for panics, hangs, or inconsistent responses. Interesting inputs are
//! persisted under `--corpus-dir` so they can be minimized and replayed.
//!
//! **Important:** this tool attacks the **raw parser layer** — it sends
//! packets *without* a valid login (there is no HTTP/RSA/XTEA key negotiation
//! here). That is deliberate: we want to stress the framing + opcode
//! dispatcher, which runs *before* login is complete. The user's real
//! production server MUST NOT be used as a target — point this at a
//! dedicated fuzz instance on `127.0.0.1:7173`.
//!
//! See `FUZZ.md` for the full methodology, oracles, and how to triage a
//! crash file.

mod corpus;
mod generator;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use clap::Parser;
use rand::{Rng, SeedableRng};
use rand::rngs::SmallRng;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::timeout;
use tracing::{debug, info, warn};

use crate::corpus::{save_input, CrashMetadata, SaveReason};
use crate::generator::{generate, Mode};

/// CLI arguments.
#[derive(Debug, Parser)]
#[command(
    name = "open_tibia_rust_fuzz",
    about = "Protocol fuzzer for the Open Tibia Rust server — sends malformed C2S packets and watches for panics / hangs.",
    long_about = None,
)]
struct Args {
    /// Target host (a dedicated fuzz instance — NEVER production).
    #[arg(long, default_value = "127.0.0.1")]
    host: String,

    /// Target TCP port. Default is Canary's game port (7173).
    #[arg(long, default_value_t = 7173)]
    port: u16,

    /// How many fuzz inputs to send before stopping. Use 0 for unlimited
    /// (run until Ctrl+C).
    #[arg(long, default_value_t = 10_000)]
    iterations: u64,

    /// Fuzz strategy: `dumb` | `opcode` | `mutation` | `mix` (all three,
    /// round-robin).
    #[arg(long, default_value = "mix")]
    mode: String,

    /// Root corpus directory. Loads seeds from `<dir>/seeds/` and saves
    /// interesting findings to `<dir>/crashes/` and `<dir>/timeouts/`.
    #[arg(long, default_value = "tools/fuzz/corpus")]
    corpus_dir: PathBuf,

    /// Deterministic PRNG seed. Set for reproducible runs.
    #[arg(long, default_value_t = 0xCA_FE_BA_BE_DE_AD_BE_EF_u64)]
    seed: u64,

    /// Per-input timeout (ms). If the server does not react within this
    /// window, the input is saved under `timeouts/` and the connection is
    /// dropped.
    #[arg(long, default_value_t = 5000)]
    timeout_ms: u64,

    /// Verify (do not send); print each generated payload in hex then exit.
    /// Useful for unit-testing the generators without a server.
    #[arg(long)]
    dry_run: bool,

    /// Maximum concurrent fuzz connections. 1 is safest during triage;
    /// higher values expose race conditions in the server's accept loop.
    #[arg(long, default_value_t = 1)]
    concurrency: usize,
}

fn parse_modes(s: &str) -> Result<Vec<Mode>> {
    if s.eq_ignore_ascii_case("mix") {
        Ok(vec![Mode::Dumb, Mode::Opcode, Mode::Mutation])
    } else {
        let m: Mode = s.parse().map_err(anyhow::Error::msg)?;
        Ok(vec![m])
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    // RUST_LOG overrides; default to info to avoid drowning the user.
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info".into()),
        )
        .with_target(false)
        .init();

    let args = Args::parse();
    let modes = parse_modes(&args.mode)?;

    info!(
        "open_tibia_rust_fuzz ready — target={}:{} mode={} iterations={} seed={:#x} timeout={}ms conc={}",
        args.host, args.port, args.mode, args.iterations, args.seed, args.timeout_ms, args.concurrency
    );

    // Load seeds (read-only path — we never delete).
    let seeds = corpus::load_seeds(&args.corpus_dir)
        .with_context(|| format!("loading seeds from {}", args.corpus_dir.display()))?;
    info!("loaded {} seed inputs from {}", seeds.len(), args.corpus_dir.display());

    if args.dry_run {
        return run_dry(&args, &modes, &seeds);
    }

    // Shared stop flag for Ctrl+C + counters for the final report.
    let stop = Arc::new(AtomicBool::new(false));
    let sent = Arc::new(AtomicU64::new(0));
    let timeouts_seen = Arc::new(AtomicU64::new(0));
    let errors_seen = Arc::new(AtomicU64::new(0));

    {
        let stop = stop.clone();
        let _ = ctrlc::set_handler(move || {
            warn!("Ctrl+C received — finishing in-flight inputs then exiting…");
            stop.store(true, Ordering::SeqCst);
        });
    }

    let started = Instant::now();
    let max = if args.iterations == 0 { u64::MAX } else { args.iterations };

    // Spawn concurrent workers. Each worker owns its RNG seeded deterministically
    // from the base seed so re-runs reproduce the same inputs.
    let mut handles = Vec::new();
    for worker_id in 0..args.concurrency.max(1) {
        let args = Arc::new(args.clone());
        let modes = modes.clone();
        let seeds = seeds.clone();
        let stop = stop.clone();
        let sent = sent.clone();
        let timeouts_seen = timeouts_seen.clone();
        let errors_seen = errors_seen.clone();
        let worker_seed = args.seed.wrapping_add(worker_id as u64 * 0x9E37_79B9_7F4A_7C15);

        handles.push(tokio::spawn(async move {
            worker_loop(
                worker_id,
                worker_seed,
                args,
                modes,
                seeds,
                stop,
                sent,
                timeouts_seen,
                errors_seen,
                max,
            )
            .await
        }));
    }

    for h in handles {
        if let Err(e) = h.await {
            warn!("worker panicked: {e}");
        }
    }

    let elapsed = started.elapsed();
    let sent_n = sent.load(Ordering::Relaxed);
    let to_n = timeouts_seen.load(Ordering::Relaxed);
    let err_n = errors_seen.load(Ordering::Relaxed);
    info!(
        "done — sent={} timeouts={} errors={} elapsed={:.1}s rate={:.0}/s",
        sent_n,
        to_n,
        err_n,
        elapsed.as_secs_f64(),
        sent_n as f64 / elapsed.as_secs_f64().max(0.001)
    );
    Ok(())
}

fn run_dry(args: &Args, modes: &[Mode], seeds: &[Vec<u8>]) -> Result<()> {
    let mut rng = SmallRng::seed_from_u64(args.seed);
    for i in 0..args.iterations.min(20) {
        let mode = modes[(i as usize) % modes.len()];
        let payload = generate(mode, seeds, &mut rng);
        println!(
            "#{i:04} mode={:<8} len={:04} opcode={:#04x}  {}",
            corpus::mode_str(mode),
            payload.len(),
            payload.first().copied().unwrap_or(0),
            hex::encode(&payload[..payload.len().min(48)])
        );
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn worker_loop(
    worker_id: usize,
    worker_seed: u64,
    args: Arc<Args>,
    modes: Vec<Mode>,
    seeds: Vec<Vec<u8>>,
    stop: Arc<AtomicBool>,
    sent: Arc<AtomicU64>,
    timeouts_seen: Arc<AtomicU64>,
    errors_seen: Arc<AtomicU64>,
    max: u64,
) {
    let mut rng = SmallRng::seed_from_u64(worker_seed);
    let timeout_dur = Duration::from_millis(args.timeout_ms);

    loop {
        if stop.load(Ordering::SeqCst) {
            break;
        }
        let iter = sent.fetch_add(1, Ordering::Relaxed);
        if iter >= max {
            // Pushed over the limit — undo and stop.
            sent.fetch_sub(1, Ordering::Relaxed);
            break;
        }

        let mode = modes[rng.gen_range(0..modes.len())];
        let payload = generate(mode, &seeds, &mut rng);

        match send_one(&args.host, args.port, &payload, timeout_dur).await {
            SendOutcome::ServerResponded | SendOutcome::ServerClosed => {
                // Both are normal for a fuzzer: either the server replied
                // (likely an error packet) or dropped us. Neither is a bug.
                debug!(worker_id, iter, opcode = payload.first().copied().unwrap_or(0), "ok");
            }
            SendOutcome::Timeout => {
                timeouts_seen.fetch_add(1, Ordering::Relaxed);
                warn!(worker_id, iter, "timeout waiting for server — saving input");
                let meta = CrashMetadata {
                    mode: corpus::mode_str(mode).into(),
                    rng_seed: worker_seed,
                    iteration: iter,
                    opcode: payload.first().copied().unwrap_or(0),
                    len: payload.len(),
                    reason: "timeout".into(),
                    server_stderr_tail: None,
                };
                if let Err(e) = save_input(&args.corpus_dir, SaveReason::Timeout, &payload, meta) {
                    warn!("save failed: {e}");
                }
                // After a timeout, probe the server. If the probe also fails,
                // the server is likely dead — mark as crash.
                if !probe_server(&args.host, args.port).await {
                    warn!("server unresponsive after timeout — classifying as crash");
                    let meta = CrashMetadata {
                        mode: corpus::mode_str(mode).into(),
                        rng_seed: worker_seed,
                        iteration: iter,
                        opcode: payload.first().copied().unwrap_or(0),
                        len: payload.len(),
                        reason: "server_dead_after_timeout".into(),
                        server_stderr_tail: None,
                    };
                    let _ = save_input(&args.corpus_dir, SaveReason::Crash, &payload, meta);
                    stop.store(true, Ordering::SeqCst);
                    break;
                }
            }
            SendOutcome::ConnectFailed(err) => {
                errors_seen.fetch_add(1, Ordering::Relaxed);
                // If connect fails repeatedly → server is down → record &
                // abort so the operator notices.
                warn!(worker_id, iter, "connect failed: {err}");
                let meta = CrashMetadata {
                    mode: corpus::mode_str(mode).into(),
                    rng_seed: worker_seed,
                    iteration: iter,
                    opcode: payload.first().copied().unwrap_or(0),
                    len: payload.len(),
                    reason: format!("connect_failed: {err}"),
                    server_stderr_tail: None,
                };
                let _ = save_input(&args.corpus_dir, SaveReason::Crash, &payload, meta);
                stop.store(true, Ordering::SeqCst);
                break;
            }
        }
    }
}

#[derive(Debug)]
enum SendOutcome {
    /// Server responded with at least 1 byte, then we closed.
    ServerResponded,
    /// Server closed cleanly before responding. Normal for invalid framing.
    ServerClosed,
    /// Neither response nor close within the timeout.
    Timeout,
    /// TCP connect itself failed.
    ConnectFailed(String),
}

/// Send one fuzz payload, wait briefly for a response, then disconnect.
///
/// The payload is prefixed with a u16 little-endian length header so the
/// server's outer framing layer has *something* to parse. We deliberately
/// skip XTEA/zlib here — many real bugs live in the pre-crypto framing code,
/// and doing proper crypto would require a login handshake which is out of
/// scope for a parser fuzzer.
async fn send_one(host: &str, port: u16, payload: &[u8], timeout_dur: Duration) -> SendOutcome {
    let connect = TcpStream::connect((host, port));
    let stream = match timeout(Duration::from_secs(2), connect).await {
        Ok(Ok(s)) => s,
        Ok(Err(e)) => return SendOutcome::ConnectFailed(e.to_string()),
        Err(_) => return SendOutcome::ConnectFailed("connect timeout".into()),
    };

    // Build a framed packet: [len u16 LE][payload...]
    // If the payload is absurdly long (> u16::MAX), truncate the *header* to
    // test how the server handles a mismatched advertised length vs actual
    // bytes on the wire — another real-world bug class.
    let len = payload.len().min(u16::MAX as usize) as u16;
    let mut framed = Vec::with_capacity(2 + payload.len());
    framed.extend_from_slice(&len.to_le_bytes());
    framed.extend_from_slice(payload);

    let fut = async move {
        let mut s = stream;
        if let Err(e) = s.write_all(&framed).await {
            return SendOutcome::ConnectFailed(format!("write: {e}"));
        }
        // Drain anything the server sends back (cap to 64 KiB to avoid
        // runaway if the server floods us).
        let mut buf = [0u8; 8192];
        let mut total = 0usize;
        loop {
            match s.read(&mut buf).await {
                Ok(0) => {
                    return if total > 0 {
                        SendOutcome::ServerResponded
                    } else {
                        SendOutcome::ServerClosed
                    };
                }
                Ok(n) => {
                    total += n;
                    if total >= 65_536 {
                        return SendOutcome::ServerResponded;
                    }
                }
                Err(_) => {
                    return if total > 0 {
                        SendOutcome::ServerResponded
                    } else {
                        SendOutcome::ServerClosed
                    };
                }
            }
        }
    };

    match timeout(timeout_dur, fut).await {
        Ok(outcome) => outcome,
        Err(_) => SendOutcome::Timeout,
    }
}

/// Cheap liveness probe: can we still open a TCP connection? No payload sent.
/// Returns true if the server accepts the connection within 1 second.
async fn probe_server(host: &str, port: u16) -> bool {
    matches!(
        timeout(Duration::from_secs(1), TcpStream::connect((host, port))).await,
        Ok(Ok(_))
    )
}

// Args needs Clone so we can share it with workers via Arc.
impl Clone for Args {
    fn clone(&self) -> Self {
        Self {
            host: self.host.clone(),
            port: self.port,
            iterations: self.iterations,
            mode: self.mode.clone(),
            corpus_dir: self.corpus_dir.clone(),
            seed: self.seed,
            timeout_ms: self.timeout_ms,
            dry_run: self.dry_run,
            concurrency: self.concurrency,
        }
    }
}
