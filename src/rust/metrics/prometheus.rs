//! Prometheus exporter — exposes ServerMetrics as text format on HTTP.
//!
//! Mini HTTP server (no external deps) that responds to `GET /metrics` with
//! the Prometheus text exposition format (v0.0.4). Designed for low-overhead
//! observability during stress tests and production monitoring.
//!
//! The listener runs on a dedicated tokio task; bind address comes from
//! config (default `127.0.0.1:9090`). Each request is one-shot (no
//! keep-alive) to keep the implementation small.

use std::sync::atomic::Ordering;
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tracing::{debug, info, warn};

use super::histogram::{Histogram, BUCKET_BOUNDS_US};
use super::{ServerMetrics, GLOBAL_METRICS};

const RESPONSE_HEADER: &str =
    "HTTP/1.1 200 OK\r\nContent-Type: text/plain; version=0.0.4\r\nConnection: close\r\n";
const NOT_FOUND: &str =
    "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";

pub async fn serve(bind_addr: String) -> std::io::Result<()> {
    let listener = TcpListener::bind(&bind_addr).await?;
    info!("[prometheus] /metrics exporter listening on http://{}", bind_addr);

    loop {
        let (mut stream, _peer) = match listener.accept().await {
            Ok(x) => x,
            Err(e) => {
                warn!("[prometheus] accept error: {}", e);
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                continue;
            }
        };

        tokio::spawn(async move {
            let mut buf = [0u8; 1024];
            let n = match stream.read(&mut buf).await {
                Ok(n) => n,
                Err(_) => return,
            };
            let req = String::from_utf8_lossy(&buf[..n]);
            let is_metrics = req.starts_with("GET /metrics ") || req.starts_with("GET /metrics?");

            if !is_metrics {
                let _ = stream.write_all(NOT_FOUND.as_bytes()).await;
                return;
            }

            let body = match GLOBAL_METRICS.get() {
                Some(m) => render(m),
                None => String::from("# metrics not initialized\n"),
            };
            let header = format!(
                "{}Content-Length: {}\r\n\r\n",
                RESPONSE_HEADER,
                body.len()
            );
            let _ = stream.write_all(header.as_bytes()).await;
            let _ = stream.write_all(body.as_bytes()).await;
            let _ = stream.flush().await;
            debug!("[prometheus] served {} bytes", body.len());
        });
    }
}

fn render(m: &Arc<ServerMetrics>) -> String {
    let mut out = String::with_capacity(8192);

    // ── lifetime counters / gauges ───────────────────────────────────────
    counter(&mut out, "canary_tick_total", "Total ticks since startup",
            m.tick_count.load(Ordering::Relaxed));
    gauge(&mut out, "canary_players_online", "Players currently online",
          m.players_online.load(Ordering::Relaxed));
    gauge(&mut out, "canary_creatures_active", "Active creatures (monsters/npcs)",
          m.creatures_active.load(Ordering::Relaxed));
    counter(&mut out, "canary_messages_processed_total", "Total C2S messages processed",
            m.messages_processed.load(Ordering::Relaxed));
    gauge(&mut out, "canary_uptime_seconds", "Seconds since server start",
          m.uptime_start.elapsed().as_secs());

    // ── tick-phase last/max (microseconds) ───────────────────────────────
    gauge_us(&mut out, "canary_tick_duration_us",
             "Duration of the most recent tick", m.tick_duration_us.load(Ordering::Relaxed));
    gauge_us(&mut out, "canary_tick_max_duration_us",
             "Maximum tick duration observed (lifetime)",
             m.max_tick_duration_us.load(Ordering::Relaxed));
    gauge_us(&mut out, "canary_phase_incoming_us", "Last incoming phase duration",
             m.incoming_us.load(Ordering::Relaxed));
    gauge_us(&mut out, "canary_phase_combat_us", "Last combat phase duration",
             m.combat_us.load(Ordering::Relaxed));
    gauge_us(&mut out, "canary_phase_conditions_us", "Last conditions phase duration",
             m.conditions_us.load(Ordering::Relaxed));
    gauge_us(&mut out, "canary_phase_monster_ai_us", "Last monster_ai phase duration",
             m.monster_ai_us.load(Ordering::Relaxed));
    gauge_us(&mut out, "canary_phase_scheduler_us", "Last scheduler phase duration",
             m.scheduler_us.load(Ordering::Relaxed));

    // ── TCP write counters ──────────────────────────────────────────────
    counter(&mut out, "canary_tcp_writes_total", "Total TCP writes",
            m.tcp_writes_total.load(Ordering::Relaxed));
    counter(&mut out, "canary_tcp_writes_gt_20ms_total", "TCP writes > 20ms",
            m.tcp_writes_gt_20ms.load(Ordering::Relaxed));
    counter(&mut out, "canary_tcp_writes_gt_100ms_total", "TCP writes > 100ms",
            m.tcp_writes_gt_100ms.load(Ordering::Relaxed));
    counter(&mut out, "canary_tcp_writes_gt_500ms_total", "TCP writes > 500ms",
            m.tcp_writes_gt_500ms.load(Ordering::Relaxed));
    gauge_us(&mut out, "canary_tcp_write_max_us", "Max TCP write duration",
             m.tcp_write_max_us.load(Ordering::Relaxed));

    // ── Lua GC ──────────────────────────────────────────────────────────
    gauge(&mut out, "canary_lua_memory_kb", "Lua VM memory usage (kbytes)",
          m.lua_memory_kb.load(Ordering::Relaxed));
    counter(&mut out, "canary_lua_gc_manual_total", "Manual gc_collect() calls",
            m.lua_gc_manual_count.load(Ordering::Relaxed));

    // ── tokio runtime ───────────────────────────────────────────────────
    gauge(&mut out, "canary_tokio_workers", "Tokio runtime worker count",
          m.tokio_num_workers.load(Ordering::Relaxed));
    gauge(&mut out, "canary_tokio_global_queue_depth", "Tokio global queue depth",
          m.tokio_global_queue_depth.load(Ordering::Relaxed));
    gauge(&mut out, "canary_tokio_alive_tasks", "Tokio alive tasks",
          m.tokio_num_alive_tasks.load(Ordering::Relaxed));

    // ── wall-gap counters (OS stall detection) ──────────────────────────
    counter(&mut out, "canary_tick_wall_gap_gt_100ms_total",
            "Wall gap between ticks > 100ms (suspected OS stall)",
            m.tick_wall_gap_gt_100ms.load(Ordering::Relaxed));
    counter(&mut out, "canary_tick_wall_gap_gt_1s_total",
            "Wall gap between ticks > 1s (clear OS stall)",
            m.tick_wall_gap_gt_1s.load(Ordering::Relaxed));

    // ── histograms (rendered as quantiles + sum/count) ──────────────────
    hist_summary(&mut out, "canary_tcp_write", "TCP write duration",
                 &m.tcp_write_hist);
    hist_summary(&mut out, "canary_mpsc_queue_wait", "MPSC enqueue→dequeue wait",
                 &m.mpsc_queue_wait_hist);
    hist_summary(&mut out, "canary_lua_gc_collect", "Manual Lua gc_collect duration",
                 &m.lua_gc_collect_hist);
    hist_summary(&mut out, "canary_world_msg_handle", "PlayerToWorldMessage handler duration",
                 &m.world_msg_handle_hist);
    hist_summary(&mut out, "canary_tick_wall_gap", "Wall-clock gap between ticks",
                 &m.tick_wall_gap_hist);
    hist_summary(&mut out, "canary_walk", "handle_walk duration",
                 &m.walk_hist);
    hist_summary(&mut out, "canary_teleport", "teleport_player duration",
                 &m.teleport_hist);
    hist_summary(&mut out, "canary_zone_dispatch", "zone dispatch duration",
                 &m.zone_dispatch_hist);
    hist_summary(&mut out, "canary_incoming", "process_incoming duration",
                 &m.incoming_hist);

    out
}

fn counter(out: &mut String, name: &str, help: &str, value: u64) {
    out.push_str(&format!("# HELP {name} {help}\n# TYPE {name} counter\n{name} {value}\n"));
}

fn gauge(out: &mut String, name: &str, help: &str, value: u64) {
    out.push_str(&format!("# HELP {name} {help}\n# TYPE {name} gauge\n{name} {value}\n"));
}

fn gauge_us(out: &mut String, name: &str, help: &str, value: u64) {
    // Expose as seconds (Prometheus convention: SI base units).
    let secs = value as f64 / 1_000_000.0;
    let name_secs = name.replace("_us", "_seconds");
    out.push_str(&format!(
        "# HELP {name_secs} {help}\n# TYPE {name_secs} gauge\n{name_secs} {secs}\n"
    ));
}

/// Render a Histogram as Prometheus summary-style metrics: count, sum, and
/// quantiles (0.5, 0.95, 0.99). Avoids emitting raw bucket counts (would
/// bloat the response when handler_hists has hundreds of entries).
fn hist_summary(out: &mut String, base: &str, help: &str, h: &Histogram) {
    let count = h.count();
    if count == 0 {
        return;
    }
    let mean = h.mean_us().unwrap_or(0);
    let p50 = h.percentile(0.50);
    let p95 = h.percentile(0.95);
    let p99 = h.percentile(0.99);
    let max = h.max_us();

    let _ = BUCKET_BOUNDS_US; // silence import if unused
    out.push_str(&format!(
        "# HELP {base}_seconds {help}\n# TYPE {base}_seconds summary\n",
        base = base
    ));
    out.push_str(&format!("{base}_seconds_count {count}\n"));
    out.push_str(&format!("{base}_seconds{{quantile=\"0.5\"}} {}\n", us_to_secs(p50)));
    out.push_str(&format!("{base}_seconds{{quantile=\"0.95\"}} {}\n", us_to_secs(p95)));
    out.push_str(&format!("{base}_seconds{{quantile=\"0.99\"}} {}\n", us_to_secs(p99)));
    out.push_str(&format!("{base}_seconds_mean {}\n", us_to_secs(mean)));
    out.push_str(&format!("{base}_seconds_max {}\n", us_to_secs(max)));
}

fn us_to_secs(us: u64) -> f64 {
    us as f64 / 1_000_000.0
}
