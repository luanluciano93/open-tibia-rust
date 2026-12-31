#![allow(dead_code)]
//! stress_test — spawns N concurrent bots against the Rust server and
//! collects latency / throughput / stability metrics.
//!
//! Usage:
//!   stress_test --bots 100 --duration 120 --ramp-up 30
//!
//! Seed the DB once before running (see scripts/seed_stress_bots.sql):
//!   mysql -u root -p crystalserver < tools/stress_test/scripts/seed_stress_bots.sql

use std::path::PathBuf;
use std::time::Duration;

use anyhow::Result;
use clap::Parser;
use tokio::sync::{mpsc, watch};

mod bot;
mod connection;
mod crypto;
mod metrics;
mod network;
mod report;

use crate::bot::{run_bot, BotConfig};
use crate::connection::ServerConfig;
use crate::metrics::{Aggregator, ReportConfig};

#[derive(Parser, Debug, Clone)]
#[command(
    name = "stress_test",
    about = "Stress test harness — simulates N concurrent bots"
)]
struct Args {
    /// Game server host
    #[arg(long, default_value = "127.0.0.1")]
    host: String,

    /// Game server TCP port
    #[arg(long, default_value_t = 7173)]
    port: u16,

    /// HTTP login endpoint (Znote AAC logintoken.php)
    #[arg(long, default_value = "http://127.0.0.1/logintoken.php")]
    login_url: String,

    /// Number of concurrent bots
    #[arg(long, default_value_t = 50)]
    bots: u32,

    /// Total duration of the steady state phase (seconds, not counting ramp-up)
    #[arg(long, default_value_t = 60)]
    duration: u64,

    /// Ramp-up duration (seconds). Bots spawn gradually over this window.
    #[arg(long, default_value_t = 30)]
    ramp_up: u64,

    /// Ramp-down duration (seconds). Bots stay online but newer bots get
    /// shorter sessions so they drop off gradually.
    #[arg(long, default_value_t = 15)]
    ramp_down: u64,

    /// Account prefix. Chars are `<prefix><NNN>` where NNN = zero-padded bot id.
    #[arg(long, default_value = "stress_bot_")]
    account_prefix: String,

    /// Shared password for all bots.
    #[arg(long, default_value = "test")]
    password: String,

    /// Starting id (1-based). Bot IDs range [start_id, start_id + bots).
    #[arg(long, default_value_t = 1)]
    start_id: u32,

    /// Output path prefix (writes .json and .md).
    #[arg(long, default_value = "stress_report")]
    output: PathBuf,

    /// Minimum think time between actions (ms).
    #[arg(long, default_value_t = 500)]
    min_think_ms: u64,

    /// Maximum think time between actions (ms).
    #[arg(long, default_value_t = 2500)]
    max_think_ms: u64,

    /// Quiet window for draining response packets (ms).
    #[arg(long, default_value_t = 150)]
    drain_quiet_ms: u64,

    /// Sample interval for the timeline (ms).
    #[arg(long, default_value_t = 1000)]
    sample_ms: u64,

    /// Server name prefix sent before handshake (must match config.lua serverName).
    #[arg(long, default_value = "Crystal")]
    server_name: String,

    /// Single-bot probe mode: forces bots=1, ramp_up=0, ramp_down=0.
    /// Kept for backwards compat — probe measurement is now always used.
    #[arg(long, default_value_t = false)]
    single_bot: bool,

    /// Use legacy drain mode: waits for `drain_quiet_ms` of silence after
    /// each action. Under high bot counts this causes spurious drain timeouts
    /// because broadcasts from other bots prevent silence. Default (false)
    /// uses probe mode: latency = time-to-first-packet, then swallow burst
    /// with a short 20ms window.
    #[arg(long, default_value_t = false)]
    legacy_drain: bool,

    /// Max time (ms) to wait for the first response packet after sending an
    /// action. After the first packet arrives, remaining packets in the burst
    /// are swallowed with a tiny 20ms quiet window — but they don't affect
    /// the recorded latency.
    #[arg(long, default_value_t = 1000)]
    probe_timeout_ms: u64,

    /// Cast the area spells of a knight instead of talking: for bots placed among
    /// monsters by `scripts/scatter_bots.py`.
    #[arg(long, default_value_t = false)]
    hunt: bool,

    /// The bots always do the same for the same number. Compare two servers over
    /// several numbers: one alone is a single match, played again and again.
    #[arg(long, default_value_t = 0)]
    seed: u64,
}

#[tokio::main(flavor = "multi_thread", worker_threads = 8)]
async fn main() -> Result<()> {
    // tracing init (env RUST_LOG overrides default)
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("stress_test=info,warn"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .compact()
        .init();

    let mut args = Args::parse();

    // Single-bot mode overrides: 1 bot, no ramp.
    if args.single_bot {
        args.bots = 1;
        args.ramp_up = 0;
        args.ramp_down = 0;
        tracing::info!(
            "single-bot mode: bots=1, ramp_up=0, ramp_down=0, probe_timeout={}ms",
            args.probe_timeout_ms
        );
    }

    if args.legacy_drain {
        tracing::info!(
            "legacy drain mode: quiet_window={}ms, timeout=2s (may cause spurious timeouts under high bot count)",
            args.drain_quiet_ms
        );
    }

    tracing::info!(
        "starting stress test: bots={} duration={}s ramp_up={}s target={}:{}",
        args.bots,
        args.duration,
        args.ramp_up,
        args.host,
        args.port,
    );

    // Cancellation channel for Ctrl+C
    let (cancel_tx, cancel_rx) = watch::channel(false);
    let cancel_tx_sig = cancel_tx.clone();
    ctrlc::set_handler(move || {
        tracing::warn!("Ctrl+C — cancelling all bots");
        let _ = cancel_tx_sig.send(true);
    })
    .expect("install Ctrl+C handler");

    // Metrics mpsc
    let (ev_tx, ev_rx) = mpsc::unbounded_channel();

    // Aggregator task
    let agg_cfg = ReportConfig {
        n_bots: args.bots,
        duration_s: args.duration,
        ramp_up_s: args.ramp_up,
        ramp_down_s: args.ramp_down,
        host: args.host.clone(),
        port: args.port,
        login_url: args.login_url.clone(),
        account_prefix: args.account_prefix.clone(),
    };
    let aggregator = Aggregator::new(agg_cfg);
    let sample_interval = Duration::from_millis(args.sample_ms);
    let agg_handle = tokio::spawn(aggregator.run(ev_rx, sample_interval));

    // Shared ServerConfig template
    let server_template = ServerConfig {
        label: "bot".to_string(),
        login_url: args.login_url.clone(),
        game_host: args.host.clone(),
        game_port: args.port,
        server_name: format!("{}\n", args.server_name),
        ..Default::default()
    };

    // Spawn bots over the ramp-up window.
    let ramp_up_ms = args.ramp_up.saturating_mul(1000);
    let spawn_delay_ms = if args.bots > 0 {
        ramp_up_ms / args.bots as u64
    } else {
        0
    };

    let mut handles = Vec::with_capacity(args.bots as usize);
    let total_duration = Duration::from_secs(args.duration + args.ramp_down);

    for i in 0..args.bots {
        let bot_id = args.start_id + i;
        let account_name = format!("{}{:03}", args.account_prefix, bot_id);
        let character_name = account_name.clone();

        // Earlier bots live longer so the server shoulders the full concurrent
        // load during steady state; bots spawned in the last portion live
        // proportionally less (ramp-down).
        let bot_duration = if args.ramp_down > 0 && i >= args.bots.saturating_sub((args.ramp_down as f64 / spawn_delay_ms.max(1) as f64 * 1000.0) as u32) {
            total_duration.saturating_sub(Duration::from_millis(spawn_delay_ms * i as u64))
        } else {
            total_duration
        };

        let bot_cfg = BotConfig {
            id: bot_id,
            account_name,
            password: args.password.clone(),
            character_name,
            server: server_template.clone(),
            duration: bot_duration,
            min_think_ms: args.min_think_ms,
            max_think_ms: args.max_think_ms,
            drain_quiet_ms: args.drain_quiet_ms,
            probe_mode: !args.legacy_drain,
            probe_timeout_ms: args.probe_timeout_ms,
            hunt: args.hunt,
            seed: args.seed,
        };

        let tx = ev_tx.clone();
        let cancel = cancel_rx.clone();
        let handle = tokio::spawn(async move {
            run_bot(bot_cfg, tx, cancel).await;
        });
        handles.push(handle);

        if spawn_delay_ms > 0 && i + 1 < args.bots {
            tokio::time::sleep(Duration::from_millis(spawn_delay_ms)).await;
        }

        if *cancel_rx.borrow() {
            tracing::warn!("cancel during ramp-up, stopping spawn loop");
            break;
        }
    }

    tracing::info!("all {} bots spawned; waiting for completion", handles.len());

    // Wait for all bots to finish.
    for h in handles {
        let _ = h.await;
    }

    // Drop our ev_tx so the aggregator can exit.
    drop(ev_tx);

    let report = agg_handle.await.expect("aggregator task panicked");

    // Print + write report.
    let (json_path, md_path) = report::write_report(&report, &args.output)?;
    tracing::info!("wrote report: {:?} / {:?}", json_path, md_path);

    // Short console summary.
    println!("\n─── Summary ───");
    println!("Bots spawned/connected/completed/failed: {}/{}/{}/{}",
        report.summary.bots_spawned,
        report.summary.bots_connected,
        report.summary.bots_completed,
        report.summary.bots_failed);
    println!("Total actions: {} ({:.1}/s)",
        report.summary.total_actions, report.summary.actions_per_sec);
    println!("Latency avg/p50/p95/p99/max: {:.1}/{:.0}/{:.0}/{:.0}/{} ms",
        report.summary.avg_latency_ms,
        report.summary.p50_latency_ms,
        report.summary.p95_latency_ms,
        report.summary.p99_latency_ms,
        report.summary.max_latency_ms);
    if !report.summary.errors.is_empty() {
        println!("Errors: {:?}", report.summary.errors);
    }

    Ok(())
}
