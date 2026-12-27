//! Metrics aggregation for the stress test.
//!
//! Bots report individual events (action sent, packet received, error, disconnect)
//! through an mpsc channel to a single aggregator task. The aggregator owns the
//! authoritative state and produces a timeline sample every `sample_interval`.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use serde::Serialize;
use tokio::sync::mpsc;

/// Event emitted by a bot task — sent through an mpsc to the aggregator.
#[derive(Debug, Clone)]
pub enum BotEvent {
    /// Bot started the login flow.
    Spawned { bot_id: u32 },
    /// HTTP + TCP handshake completed, player is in game.
    Connected { bot_id: u32 },
    /// Bot sent an action of type `kind`.
    ActionSent { bot_id: u32, kind: &'static str },
    /// Bot received one or more server packets after the last action.
    /// `latency_ms` = time between action send and first response packet.
    /// `packet_count` = number of packets received in the burst.
    /// `bytes` = total bytes of payload received.
    ActionResponse {
        bot_id: u32,
        latency_ms: u64,
        packet_count: u32,
        bytes: u64,
    },
    /// Bot encountered an error of the given kind.
    Error {
        bot_id: u32,
        kind: ErrorKind,
        detail: String,
    },
    /// Bot finished (clean logout) or died (error). `reason` = why.
    Finished {
        bot_id: u32,
        reason: FinishReason,
        total_actions: u64,
        online_ms: u64,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorKind {
    LoginFail,
    TcpDisconnect,
    Timeout,
    ActionSend,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FinishReason {
    /// Normal completion (duration elapsed + clean logout).
    Clean,
    /// Connection died before ramp-down.
    Disconnected,
    /// Login never succeeded.
    LoginFailed,
    /// Ctrl+C / cancelled.
    Cancelled,
}

/// Snapshot of the current run, captured periodically into the timeline and
/// used to produce the final summary.
#[derive(Debug, Clone, Default, Serialize)]
pub struct TimelineSample {
    /// ms since start of the stress test
    pub t_ms: u64,
    pub bots_connected: u32,
    pub bots_completed: u32,
    pub bots_failed: u32,
    pub actions_per_sec: f64,
    pub packets_per_sec: f64,
    /// average latency across all responses received in this sample window
    pub avg_latency_ms: f64,
}

/// Final aggregated report — serialized to JSON / markdown at the end.
#[derive(Debug, Clone, Serialize)]
pub struct Report {
    pub config: ReportConfig,
    pub summary: ReportSummary,
    pub timeline: Vec<TimelineSample>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ReportConfig {
    pub n_bots: u32,
    pub duration_s: u64,
    pub ramp_up_s: u64,
    pub ramp_down_s: u64,
    pub host: String,
    pub port: u16,
    pub login_url: String,
    pub account_prefix: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct ReportSummary {
    pub bots_spawned: u32,
    pub bots_connected: u32,
    pub bots_completed: u32,
    pub bots_failed: u32,
    pub total_actions: u64,
    pub total_packets: u64,
    pub total_bytes: u64,
    pub actions_per_sec: f64,
    pub avg_latency_ms: f64,
    pub p50_latency_ms: f64,
    pub p95_latency_ms: f64,
    pub p99_latency_ms: f64,
    pub max_latency_ms: u64,
    pub errors: BTreeMap<String, u64>,
    pub actions_by_kind: BTreeMap<String, u64>,
    pub wall_time_s: f64,
}

/// Aggregator state — lives in a single tokio task and owns the authoritative
/// counters. Bots push events through an mpsc; the aggregator consumes them.
pub struct Aggregator {
    start: Instant,
    config: ReportConfig,

    // Running counters
    bots_spawned: u32,
    bots_connected: u32,
    bots_completed: u32,
    bots_failed: u32,
    total_actions: u64,
    total_packets: u64,
    total_bytes: u64,
    errors: BTreeMap<String, u64>,
    actions_by_kind: BTreeMap<String, u64>,

    // Latencies (collected all, then computed percentiles at the end)
    // Note: keeping all samples bounded by total_actions. For 300 bots x 5 min x 1 action/s = 90k samples = ~720KB at u64. Fine.
    latencies_ms: Vec<u64>,

    // Windowed stats (reset each sample_interval)
    window_actions: u64,
    window_packets: u64,
    window_latency_sum_ms: u128,
    window_latency_count: u64,

    timeline: Vec<TimelineSample>,
}

impl Aggregator {
    pub fn new(config: ReportConfig) -> Self {
        Self {
            start: Instant::now(),
            config,
            bots_spawned: 0,
            bots_connected: 0,
            bots_completed: 0,
            bots_failed: 0,
            total_actions: 0,
            total_packets: 0,
            total_bytes: 0,
            errors: BTreeMap::new(),
            actions_by_kind: BTreeMap::new(),
            latencies_ms: Vec::with_capacity(4096),
            window_actions: 0,
            window_packets: 0,
            window_latency_sum_ms: 0,
            window_latency_count: 0,
            timeline: Vec::new(),
        }
    }

    /// Run the aggregator. Exits when `rx` is closed (all bot senders dropped).
    pub async fn run(
        mut self,
        mut rx: mpsc::UnboundedReceiver<BotEvent>,
        sample_interval: Duration,
    ) -> Report {
        let mut ticker = tokio::time::interval(sample_interval);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

        loop {
            tokio::select! {
                biased;
                maybe = rx.recv() => {
                    match maybe {
                        Some(ev) => self.handle_event(ev),
                        None => break, // all producers dropped
                    }
                }
                _ = ticker.tick() => {
                    self.sample(sample_interval);
                }
            }
        }

        // Final sample after all bots done.
        self.sample(sample_interval);

        self.finish()
    }

    fn handle_event(&mut self, ev: BotEvent) {
        match ev {
            BotEvent::Spawned { .. } => {
                self.bots_spawned += 1;
            }
            BotEvent::Connected { .. } => {
                self.bots_connected += 1;
            }
            BotEvent::ActionSent { kind, .. } => {
                self.total_actions += 1;
                self.window_actions += 1;
                *self.actions_by_kind.entry(kind.to_string()).or_insert(0) += 1;
            }
            BotEvent::ActionResponse {
                latency_ms,
                packet_count,
                bytes,
                ..
            } => {
                self.total_packets += packet_count as u64;
                self.window_packets += packet_count as u64;
                self.total_bytes += bytes;
                self.latencies_ms.push(latency_ms);
                self.window_latency_sum_ms += latency_ms as u128;
                self.window_latency_count += 1;
            }
            BotEvent::Error { kind, detail, bot_id } => {
                let key = format!("{:?}", kind).to_lowercase();
                *self.errors.entry(key).or_insert(0) += 1;
                tracing::warn!("bot {} error [{:?}]: {}", bot_id, kind, detail);
            }
            BotEvent::Finished { reason, .. } => match reason {
                FinishReason::Clean => self.bots_completed += 1,
                _ => self.bots_failed += 1,
            },
        }
    }

    fn sample(&mut self, interval: Duration) {
        let dt_s = interval.as_secs_f64().max(0.001);
        let avg_latency = if self.window_latency_count > 0 {
            self.window_latency_sum_ms as f64 / self.window_latency_count as f64
        } else {
            0.0
        };
        let sample = TimelineSample {
            t_ms: self.start.elapsed().as_millis() as u64,
            bots_connected: self.bots_connected.saturating_sub(self.bots_completed + self.bots_failed),
            bots_completed: self.bots_completed,
            bots_failed: self.bots_failed,
            actions_per_sec: self.window_actions as f64 / dt_s,
            packets_per_sec: self.window_packets as f64 / dt_s,
            avg_latency_ms: avg_latency,
        };
        self.timeline.push(sample);
        // reset window
        self.window_actions = 0;
        self.window_packets = 0;
        self.window_latency_sum_ms = 0;
        self.window_latency_count = 0;
    }

    fn finish(self) -> Report {
        let wall_time_s = self.start.elapsed().as_secs_f64().max(0.001);
        let mut lats = self.latencies_ms.clone();
        lats.sort_unstable();
        let avg_latency_ms = if !lats.is_empty() {
            lats.iter().copied().sum::<u64>() as f64 / lats.len() as f64
        } else {
            0.0
        };
        let pct = |p: f64| -> f64 {
            if lats.is_empty() {
                return 0.0;
            }
            let idx = ((lats.len() as f64 - 1.0) * p).round() as usize;
            lats[idx.min(lats.len() - 1)] as f64
        };
        let summary = ReportSummary {
            bots_spawned: self.bots_spawned,
            bots_connected: self.bots_connected,
            bots_completed: self.bots_completed,
            bots_failed: self.bots_failed,
            total_actions: self.total_actions,
            total_packets: self.total_packets,
            total_bytes: self.total_bytes,
            actions_per_sec: self.total_actions as f64 / wall_time_s,
            avg_latency_ms,
            p50_latency_ms: pct(0.50),
            p95_latency_ms: pct(0.95),
            p99_latency_ms: pct(0.99),
            max_latency_ms: lats.last().copied().unwrap_or(0),
            errors: self.errors,
            actions_by_kind: self.actions_by_kind,
            wall_time_s,
        };
        Report {
            config: self.config,
            summary,
            timeline: self.timeline,
        }
    }
}
