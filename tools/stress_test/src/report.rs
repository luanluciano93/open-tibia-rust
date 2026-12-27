//! Report rendering. Takes the aggregator's final `Report` and produces:
//!   - `<prefix>.json` — full machine-readable dump with timeline
//!   - `<prefix>.md`   — human-friendly summary with red flags highlighted

use std::fmt::Write;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::metrics::Report;

pub fn write_report(report: &Report, output_prefix: &Path) -> Result<(PathBuf, PathBuf)> {
    let json_path = with_ext(output_prefix, "json");
    let md_path = with_ext(output_prefix, "md");

    let json = serde_json::to_string_pretty(report).context("serialize report JSON")?;
    fs::write(&json_path, json).with_context(|| format!("write {:?}", json_path))?;

    let md = render_markdown(report);
    fs::write(&md_path, md).with_context(|| format!("write {:?}", md_path))?;

    Ok((json_path, md_path))
}

fn with_ext(prefix: &Path, ext: &str) -> PathBuf {
    let mut p = prefix.to_path_buf();
    p.set_extension(ext);
    p
}

fn render_markdown(r: &Report) -> String {
    let mut s = String::new();
    let _ = writeln!(s, "# Stress Test Report");
    let _ = writeln!(s);
    let _ = writeln!(s, "## Configuration");
    let _ = writeln!(s);
    let _ = writeln!(s, "| Parameter | Value |");
    let _ = writeln!(s, "|-----------|-------|");
    let _ = writeln!(s, "| Bots | {} |", r.config.n_bots);
    let _ = writeln!(s, "| Duration | {} s |", r.config.duration_s);
    let _ = writeln!(s, "| Ramp-up | {} s |", r.config.ramp_up_s);
    let _ = writeln!(s, "| Ramp-down | {} s |", r.config.ramp_down_s);
    let _ = writeln!(s, "| Host:Port | {}:{} |", r.config.host, r.config.port);
    let _ = writeln!(s, "| Login URL | {} |", r.config.login_url);
    let _ = writeln!(s, "| Account prefix | `{}` |", r.config.account_prefix);
    let _ = writeln!(s);

    let sum = &r.summary;
    let _ = writeln!(s, "## Summary");
    let _ = writeln!(s);
    let _ = writeln!(s, "| Metric | Value |");
    let _ = writeln!(s, "|--------|-------|");
    let _ = writeln!(s, "| Wall time | {:.1} s |", sum.wall_time_s);
    let _ = writeln!(s, "| Bots spawned | {} |", sum.bots_spawned);
    let _ = writeln!(s, "| Bots connected | {} |", sum.bots_connected);
    let _ = writeln!(s, "| Bots completed (clean) | {} |", sum.bots_completed);
    let _ = writeln!(s, "| Bots failed | {} |", sum.bots_failed);
    let _ = writeln!(s, "| Total actions | {} |", sum.total_actions);
    let _ = writeln!(s, "| Actions / sec | {:.1} |", sum.actions_per_sec);
    let _ = writeln!(s, "| Total packets | {} |", sum.total_packets);
    let _ = writeln!(s, "| Total bytes | {} |", sum.total_bytes);
    let _ = writeln!(s, "| Avg latency | {:.1} ms |", sum.avg_latency_ms);
    let _ = writeln!(s, "| p50 latency | {:.0} ms |", sum.p50_latency_ms);
    let _ = writeln!(s, "| p95 latency | {:.0} ms |", sum.p95_latency_ms);
    let _ = writeln!(s, "| p99 latency | {:.0} ms |", sum.p99_latency_ms);
    let _ = writeln!(s, "| Max latency | {} ms |", sum.max_latency_ms);
    let _ = writeln!(s);

    // Red flags
    let mut flags: Vec<String> = Vec::new();
    if sum.bots_failed > 0 {
        flags.push(format!(
            "{} bot(s) failed ({:.1}% failure rate)",
            sum.bots_failed,
            100.0 * sum.bots_failed as f64 / sum.bots_spawned.max(1) as f64
        ));
    }
    if sum.p99_latency_ms > 1000.0 {
        flags.push(format!("p99 latency > 1s ({:.0} ms)", sum.p99_latency_ms));
    }
    if sum.p95_latency_ms > 500.0 {
        flags.push(format!("p95 latency > 500ms ({:.0} ms)", sum.p95_latency_ms));
    }
    if sum.bots_connected < sum.bots_spawned {
        let lost = sum.bots_spawned - sum.bots_connected;
        flags.push(format!("{} bot(s) never connected", lost));
    }
    if !flags.is_empty() {
        let _ = writeln!(s, "## Red Flags");
        let _ = writeln!(s);
        for f in &flags {
            let _ = writeln!(s, "- [WARN] {}", f);
        }
        let _ = writeln!(s);
    }

    if !sum.errors.is_empty() {
        let _ = writeln!(s, "## Errors");
        let _ = writeln!(s);
        let _ = writeln!(s, "| Kind | Count |");
        let _ = writeln!(s, "|------|-------|");
        for (k, v) in &sum.errors {
            let _ = writeln!(s, "| {} | {} |", k, v);
        }
        let _ = writeln!(s);
    }

    if !sum.actions_by_kind.is_empty() {
        let _ = writeln!(s, "## Actions by kind");
        let _ = writeln!(s);
        let _ = writeln!(s, "| Action | Count |");
        let _ = writeln!(s, "|--------|-------|");
        for (k, v) in &sum.actions_by_kind {
            let _ = writeln!(s, "| {} | {} |", k, v);
        }
        let _ = writeln!(s);
    }

    // Timeline preview — first/last 10
    let _ = writeln!(s, "## Timeline (samples: {})", r.timeline.len());
    let _ = writeln!(s);
    let _ = writeln!(
        s,
        "| t (s) | connected | completed | failed | actions/s | packets/s | avg lat (ms) |"
    );
    let _ = writeln!(
        s,
        "|-------|-----------|-----------|--------|-----------|-----------|--------------|"
    );
    let show: Vec<_> = if r.timeline.len() <= 20 {
        r.timeline.iter().collect()
    } else {
        let first: Vec<_> = r.timeline.iter().take(10).collect();
        let last: Vec<_> = r.timeline.iter().rev().take(10).collect::<Vec<_>>();
        let mut v = first;
        v.push(&MARKER);
        v.extend(last.into_iter().rev());
        v
    };
    for ts in &show {
        if std::ptr::eq(*ts, &MARKER) {
            let _ = writeln!(s, "| ... | ... | ... | ... | ... | ... | ... |");
            continue;
        }
        let _ = writeln!(
            s,
            "| {:.1} | {} | {} | {} | {:.1} | {:.1} | {:.1} |",
            ts.t_ms as f64 / 1000.0,
            ts.bots_connected,
            ts.bots_completed,
            ts.bots_failed,
            ts.actions_per_sec,
            ts.packets_per_sec,
            ts.avg_latency_ms,
        );
    }
    s
}

// Sentinel for timeline truncation marker (pointer equality used above).
static MARKER: crate::metrics::TimelineSample = crate::metrics::TimelineSample {
    t_ms: 0,
    bots_connected: 0,
    bots_completed: 0,
    bots_failed: 0,
    actions_per_sec: 0.0,
    packets_per_sec: 0.0,
    avg_latency_ms: 0.0,
};
