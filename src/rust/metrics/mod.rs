//! Server metrics and monitoring.
//!
//! Tracks tick duration, player count, memory usage, Lua GC pauses,
//! TCP write latency distribution, mpsc queue depth, and more.
//! Maps to C++ `src/lib/metrics/`.
//!
//! Fine-grained diagnostics for the 100-bot stress test: 16 timeouts still
//! observed with variance 0-13 between runs. Histograms below are the
//! primary tool for narrowing down the root cause — Lua GC vs write-path
//! vs mpsc saturation vs tokio worker starvation.

pub mod histogram;
pub mod prometheus;

use histogram::Histogram;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

/// Global handle to ServerMetrics, initialized once at startup.
/// Allows any module to record phase timings without plumbing
/// the Arc<ServerMetrics> through every call site.
pub static GLOBAL_METRICS: OnceLock<Arc<ServerMetrics>> = OnceLock::new();

/// Global server metrics.
pub struct ServerMetrics {
    pub tick_count: AtomicU64,
    pub tick_duration_us: AtomicU64,
    pub max_tick_duration_us: AtomicU64,
    pub players_online: AtomicU64,
    pub creatures_active: AtomicU64,
    pub uptime_start: Instant,
    // Per-phase timings (microseconds, last tick)
    pub incoming_us: AtomicU64,
    pub combat_us: AtomicU64,
    pub conditions_us: AtomicU64,
    pub monster_ai_us: AtomicU64,
    pub scheduler_us: AtomicU64,
    pub messages_processed: AtomicU64,
    // ── TCP write latency buckets (per write to any client) ──
    // Sampled; incremented by connection tasks. Useful to detect long tails in
    // the S2C send path under stress (100+ concurrent bots).
    pub tcp_writes_total: AtomicU64,
    pub tcp_writes_gt_20ms: AtomicU64,
    pub tcp_writes_gt_100ms: AtomicU64,
    pub tcp_writes_gt_500ms: AtomicU64,
    pub tcp_write_max_us: AtomicU64,
    // ── Per-tick phase MAX (us) — stays sticky until reset, unlike the
    // last-tick values above which overwrite every tick. Useful to diagnose
    // which phase is contributing to tail latency.
    pub incoming_max_us: AtomicU64,
    pub combat_max_us: AtomicU64,
    pub conditions_max_us: AtomicU64,
    pub monster_ai_max_us: AtomicU64,
    pub scheduler_max_us: AtomicU64,
    pub lua_dispatch_max_us: AtomicU64,

    // ═══════════════════════════════════════════════════════════════════════
    // Fine-grained histograms — stress test tail-latency diagnostics.
    // Resetados a cada dump (janela móvel), exceto counters lifetime abaixo.
    // ═══════════════════════════════════════════════════════════════════════

    /// Tempo total de `conn.send_message(...)` por write (XTEA + zlib +
    /// write_all + flush). Um p99 alto aqui indica saturação do buffer do
    /// kernel TCP ou stall no syscall de escrita.
    pub tcp_write_hist: Histogram,
    /// Tamanho do frame emitido (bytes pós-compressão/padding).
    pub tcp_write_bytes_hist: Histogram,
    /// Intervalo entre dois writes consecutivos para o MESMO player. Gap
    /// >= 150ms é o quiet window que o stress bot usa para drenar.
    pub tcp_write_gap_hist: Histogram,
    /// Número de mensagens coalesced em um único write (game_loop.rs).
    pub tcp_write_batch_hist: Histogram,
    /// Tempo que a PRIMEIRA `WorldToPlayerMessage` de um write batch
    /// ficou no mpsc channel antes de ser drenada. Picos > 50ms mostram
    /// back-pressure real.
    pub mpsc_queue_wait_hist: Histogram,
    /// Contador de writes onde o gap foi >= 150ms (silent window). O
    /// stress bot define `drain-quiet-ms=150`, então este é o sinal
    /// direto do drain conseguir silêncio.
    pub silent_periods_150ms: AtomicU64,
    pub silent_periods_total_writes: AtomicU64,

    /// Duração de cada `lua.gc_collect()` (manual, via tick.rs).
    /// Um p99 alto aqui é o smoking gun para stop-the-world pauses
    /// afetando todo o tick thread.
    pub lua_gc_collect_hist: Histogram,
    /// Duração de cada `lua.gc_step()` (incremental).
    pub lua_gc_step_hist: Histogram,
    /// Memória Lua em kbytes (snapshot periódico, não histograma).
    pub lua_memory_kb: AtomicU64,
    /// Contador lifetime de GCs manuais disparados.
    pub lua_gc_manual_count: AtomicU64,

    /// Distribuição de tempo de handle de cada `PlayerToWorldMessage`
    /// pelo tick thread. Contador lifetime separado.
    pub world_msg_handle_hist: Histogram,
    pub world_msg_count: AtomicU64,

    /// Tokio runtime snapshot (lido periodicamente no dumper).
    pub tokio_num_workers: AtomicU64,
    pub tokio_global_queue_depth: AtomicU64,
    pub tokio_num_alive_tasks: AtomicU64,
    pub tokio_workers_busy_estimate: AtomicU64,

    // ═══════════════════════════════════════════════════════════════════════
    // Freeze diagnostics (sessão AS3) — caça aos 13s+ freezes sem origem.
    // Os timers abaixo separam tempo Rust (instrumentado) de tempo OS-level
    // (gap entre ticks em que NENHUM código Rust rodou).
    // ═══════════════════════════════════════════════════════════════════════

    /// Gap entre `tick_end` anterior e `tick_start` atual. Se este valor é
    /// alto e todos os outros histogramas estão baixos, o processo foi
    /// pausado pelo OS (AV scan, pagefile swap, disk flush, GC freeze do
    /// MSVCRT, etc). Budget esperado: ~50ms (tick_duration - tick_work).
    pub tick_wall_gap_hist: Histogram,
    /// Lifetime counter de wall-gaps > 100ms (suspeita OS stall).
    pub tick_wall_gap_gt_100ms: AtomicU64,
    /// Lifetime counter de wall-gaps > 1s (OS stall óbvio).
    pub tick_wall_gap_gt_1s: AtomicU64,

    /// Duração de cada callback executado em `Scheduler::tick()`. Um p99
    /// alto aqui mostra que um addEvent está bloqueando o tick thread.
    pub scheduler_callback_hist: Histogram,
    /// Lifetime counter de callbacks > 20ms.
    pub scheduler_callback_gt_20ms: AtomicU64,

    /// Duração do `dispatch_global_event("think")` quando dispara (a cada
    /// 20 ticks). Se um onThink Lua rodar 13s isso fica aparente aqui.
    pub lua_global_think_hist: Histogram,

    /// Duração do snapshot de autosave (lock do map + collect rows) — a
    /// parte síncrona no tick thread. O DB write é async.
    pub autosave_snapshot_hist: Histogram,

    /// Duração de `process_incoming()` — todos os handlers C2S, inclusive
    /// os que chamam `handle.block_on(sqlx::...)`. Se MySQL estolar, é aqui
    /// que aparece.
    pub incoming_hist: Histogram,

    // ═══════════════════════════════════════════════════════════════════════
    // Sessao 19b — hot-path histograms (movement + zone dispatch).
    // Stress test sessao 19 mostrou regressao p95 251->383ms, p99 321->749ms
    // apos commits 38e833b (CreatureAppear flood) + cda58aa (zone dispatch).
    // ═══════════════════════════════════════════════════════════════════════

    /// Duracao total de `handle_walk` (do recebimento ao fim dos broadcasts).
    pub walk_hist: Histogram,
    /// Duracao total de `teleport_player` (inclui CreatureAppear flood).
    pub teleport_hist: Histogram,
    /// Duracao de `dispatch_zone_transitions` (Lua callbacks + 2 map reads).
    pub zone_dispatch_hist: Histogram,
    /// Duracao de `get_creatures_in_range` (clone de creatures p/ broadcasts).
    pub creatures_in_range_hist: Histogram,

    /// Per-handler latency histograms, keyed by `PlayerToWorldMessage` variant
    /// name. Populated lazily on first observation. Lock-free via DashMap;
    /// each entry is its own Histogram with internal AtomicU64s. Sessao 43
    /// added this to root-cause `incoming` p99 regression.
    pub handler_hists: dashmap::DashMap<&'static str, Histogram>,

    // ═══════════════════════════════════════════════════════════════════════
    // Sessao 44 — combat sub-phase histograms (caca aos 88ms combat OVERRUNs).
    // process_combat tem 3 paths: monster_attack, player_attack, simple_creature.
    // Snapshot inicial coleta candidates de combat_active. Cada bucket abaixo
    // mede tempo agregado por tick de cada path.
    // ═══════════════════════════════════════════════════════════════════════
    /// Tempo total do snapshot inicial em process_combat (collect candidates).
    pub combat_snapshot_hist: Histogram,
    /// Tempo agregado de process_monster_attacks por tick.
    pub combat_monster_hist: Histogram,
    /// Tempo agregado de process_player_attack por tick.
    pub combat_player_hist: Histogram,
    /// Tempo agregado do path "simple creature attack" (else branch) por tick.
    pub combat_simple_hist: Histogram,
    /// Numero de candidatos processados por tick (HashSet size).
    pub combat_candidates_hist: Histogram,

    /// Tempo de process_chase_mode por tick.
    pub chase_mode_hist: Histogram,
    /// Tempo de process_autowalk por tick.
    pub autowalk_hist: Histogram,
}

impl ServerMetrics {
    pub fn new() -> Self {
        Self {
            tick_count: AtomicU64::new(0),
            tick_duration_us: AtomicU64::new(0),
            max_tick_duration_us: AtomicU64::new(0),
            players_online: AtomicU64::new(0),
            creatures_active: AtomicU64::new(0),
            uptime_start: Instant::now(),
            incoming_us: AtomicU64::new(0),
            combat_us: AtomicU64::new(0),
            conditions_us: AtomicU64::new(0),
            monster_ai_us: AtomicU64::new(0),
            scheduler_us: AtomicU64::new(0),
            messages_processed: AtomicU64::new(0),
            tcp_writes_total: AtomicU64::new(0),
            tcp_writes_gt_20ms: AtomicU64::new(0),
            tcp_writes_gt_100ms: AtomicU64::new(0),
            tcp_writes_gt_500ms: AtomicU64::new(0),
            tcp_write_max_us: AtomicU64::new(0),
            incoming_max_us: AtomicU64::new(0),
            combat_max_us: AtomicU64::new(0),
            conditions_max_us: AtomicU64::new(0),
            monster_ai_max_us: AtomicU64::new(0),
            scheduler_max_us: AtomicU64::new(0),
            lua_dispatch_max_us: AtomicU64::new(0),

            tcp_write_hist: Histogram::new(),
            tcp_write_bytes_hist: Histogram::new(),
            tcp_write_gap_hist: Histogram::new(),
            tcp_write_batch_hist: Histogram::new(),
            mpsc_queue_wait_hist: Histogram::new(),
            silent_periods_150ms: AtomicU64::new(0),
            silent_periods_total_writes: AtomicU64::new(0),

            lua_gc_collect_hist: Histogram::new(),
            lua_gc_step_hist: Histogram::new(),
            lua_memory_kb: AtomicU64::new(0),
            lua_gc_manual_count: AtomicU64::new(0),

            world_msg_handle_hist: Histogram::new(),
            world_msg_count: AtomicU64::new(0),

            tokio_num_workers: AtomicU64::new(0),
            tokio_global_queue_depth: AtomicU64::new(0),
            tokio_num_alive_tasks: AtomicU64::new(0),
            tokio_workers_busy_estimate: AtomicU64::new(0),

            tick_wall_gap_hist: Histogram::new(),
            tick_wall_gap_gt_100ms: AtomicU64::new(0),
            tick_wall_gap_gt_1s: AtomicU64::new(0),
            scheduler_callback_hist: Histogram::new(),
            scheduler_callback_gt_20ms: AtomicU64::new(0),
            lua_global_think_hist: Histogram::new(),
            autosave_snapshot_hist: Histogram::new(),
            incoming_hist: Histogram::new(),
            walk_hist: Histogram::new(),
            teleport_hist: Histogram::new(),
            zone_dispatch_hist: Histogram::new(),
            creatures_in_range_hist: Histogram::new(),
            handler_hists: dashmap::DashMap::new(),

            combat_snapshot_hist: Histogram::new(),
            combat_monster_hist: Histogram::new(),
            combat_player_hist: Histogram::new(),
            combat_simple_hist: Histogram::new(),
            combat_candidates_hist: Histogram::new(),
            chase_mode_hist: Histogram::new(),
            autowalk_hist: Histogram::new(),
        }
    }

    /// Record per-handler timing for a `PlayerToWorldMessage` variant.
    /// Sessao 43 — used by `process_incoming` to find tail-latency offenders.
    pub fn record_handler_time(&self, name: &'static str, us: u64) {
        // Fast path: entry exists.
        if let Some(h) = self.handler_hists.get(name) {
            h.record(us);
            return;
        }
        // Slow path: insert. `or_insert_with` is atomic via DashMap.
        let entry = self.handler_hists.entry(name).or_insert_with(Histogram::new);
        entry.record(us);
    }

    pub fn record_combat_snapshot(&self, us: u64) {
        self.combat_snapshot_hist.record(us);
    }
    pub fn record_combat_monster(&self, us: u64) {
        self.combat_monster_hist.record(us);
    }
    pub fn record_combat_player(&self, us: u64) {
        self.combat_player_hist.record(us);
    }
    pub fn record_combat_simple(&self, us: u64) {
        self.combat_simple_hist.record(us);
    }
    pub fn record_combat_candidates(&self, n: u64) {
        self.combat_candidates_hist.record(n);
    }
    pub fn record_chase_mode(&self, us: u64) {
        self.chase_mode_hist.record(us);
    }
    pub fn record_autowalk(&self, us: u64) {
        self.autowalk_hist.record(us);
    }

    pub fn record_walk(&self, us: u64) {
        self.walk_hist.record(us);
    }
    pub fn record_teleport(&self, us: u64) {
        self.teleport_hist.record(us);
    }
    pub fn record_zone_dispatch(&self, us: u64) {
        self.zone_dispatch_hist.record(us);
    }
    pub fn record_creatures_in_range(&self, us: u64) {
        self.creatures_in_range_hist.record(us);
    }

    /// Record a wall-clock gap between two consecutive ticks. If Rust code
    /// took 3ms and the next tick starts 13s later, the OS paused us.
    pub fn record_tick_wall_gap(&self, us: u64) {
        self.tick_wall_gap_hist.record(us);
        if us > 100_000 {
            self.tick_wall_gap_gt_100ms.fetch_add(1, Ordering::Relaxed);
        }
        if us > 1_000_000 {
            self.tick_wall_gap_gt_1s.fetch_add(1, Ordering::Relaxed);
        }
    }

    pub fn record_scheduler_callback(&self, us: u64) {
        self.scheduler_callback_hist.record(us);
        if us > 20_000 {
            self.scheduler_callback_gt_20ms
                .fetch_add(1, Ordering::Relaxed);
        }
    }

    pub fn record_lua_global_think(&self, us: u64) {
        self.lua_global_think_hist.record(us);
    }

    pub fn record_autosave_snapshot(&self, us: u64) {
        self.autosave_snapshot_hist.record(us);
    }

    pub fn record_incoming(&self, us: u64) {
        self.incoming_hist.record(us);
    }

    pub fn record_tick(&self, duration: Duration) {
        self.tick_count.fetch_add(1, Ordering::Relaxed);
        let us = duration.as_micros() as u64;
        self.tick_duration_us.store(us, Ordering::Relaxed);

        let max = self.max_tick_duration_us.load(Ordering::Relaxed);
        if us > max {
            self.max_tick_duration_us.store(us, Ordering::Relaxed);
        }
    }

    pub fn uptime(&self) -> Duration {
        self.uptime_start.elapsed()
    }

    pub fn avg_tick_ms(&self) -> f64 {
        let us = self.tick_duration_us.load(Ordering::Relaxed);
        us as f64 / 1000.0
    }

    pub fn record_phase_us(&self, phase: &str, us: u64) {
        let (last, max) = match phase {
            "incoming" => (&self.incoming_us, &self.incoming_max_us),
            "combat" => (&self.combat_us, &self.combat_max_us),
            "conditions" => (&self.conditions_us, &self.conditions_max_us),
            "monster_ai" => (&self.monster_ai_us, &self.monster_ai_max_us),
            "scheduler" => (&self.scheduler_us, &self.scheduler_max_us),
            "lua_dispatch" => {
                let prev = self.lua_dispatch_max_us.load(Ordering::Relaxed);
                if us > prev {
                    self.lua_dispatch_max_us.store(us, Ordering::Relaxed);
                }
                return;
            }
            _ => return,
        };
        last.store(us, Ordering::Relaxed);
        let prev = max.load(Ordering::Relaxed);
        if us > prev {
            max.store(us, Ordering::Relaxed);
        }
    }

    pub fn record_messages(&self, count: u64) {
        // Cumulative counter (lifetime). Each tick adds the number of C2S
        // messages drained during process_incoming. Was previously `store`,
        // which overwrote each tick — caller usage is per-tick batch count,
        // and Prometheus needs a monotonically-increasing total.
        self.messages_processed.fetch_add(count, Ordering::Relaxed);
    }

    /// Record a TCP write latency sample from a connection task.
    /// Called from connection.rs after each `send_message` call.
    pub fn record_tcp_write(&self, elapsed: Duration) {
        let us = elapsed.as_micros() as u64;
        self.tcp_writes_total.fetch_add(1, Ordering::Relaxed);
        self.tcp_write_hist.record(us);
        if us > 20_000 {
            self.tcp_writes_gt_20ms.fetch_add(1, Ordering::Relaxed);
        }
        if us > 100_000 {
            self.tcp_writes_gt_100ms.fetch_add(1, Ordering::Relaxed);
        }
        if us > 500_000 {
            self.tcp_writes_gt_500ms.fetch_add(1, Ordering::Relaxed);
        }
        let prev_max = self.tcp_write_max_us.load(Ordering::Relaxed);
        if us > prev_max {
            self.tcp_write_max_us.store(us, Ordering::Relaxed);
        }
    }

    pub fn record_tcp_write_bytes(&self, bytes: u64) {
        self.tcp_write_bytes_hist.record(bytes);
    }

    pub fn record_tcp_write_gap(&self, gap_us: u64) {
        self.tcp_write_gap_hist.record(gap_us);
        self.silent_periods_total_writes
            .fetch_add(1, Ordering::Relaxed);
        if gap_us >= 150_000 {
            self.silent_periods_150ms.fetch_add(1, Ordering::Relaxed);
        }
    }

    pub fn record_tcp_write_batch(&self, batch_count: u64) {
        self.tcp_write_batch_hist.record(batch_count);
    }

    pub fn record_mpsc_wait(&self, wait_us: u64) {
        self.mpsc_queue_wait_hist.record(wait_us);
    }

    pub fn record_lua_gc_collect(&self, us: u64) {
        self.lua_gc_collect_hist.record(us);
        self.lua_gc_manual_count.fetch_add(1, Ordering::Relaxed);
    }

    pub fn record_lua_gc_step(&self, us: u64) {
        self.lua_gc_step_hist.record(us);
    }

    pub fn set_lua_memory_kb(&self, kb: u64) {
        self.lua_memory_kb.store(kb, Ordering::Relaxed);
    }

    pub fn record_world_msg_handle(&self, us: u64) {
        self.world_msg_handle_hist.record(us);
        self.world_msg_count.fetch_add(1, Ordering::Relaxed);
    }

    pub fn set_tokio_stats(
        &self,
        workers: u64,
        global_queue_depth: u64,
        alive_tasks: u64,
        workers_busy: u64,
    ) {
        self.tokio_num_workers.store(workers, Ordering::Relaxed);
        self.tokio_global_queue_depth
            .store(global_queue_depth, Ordering::Relaxed);
        self.tokio_num_alive_tasks
            .store(alive_tasks, Ordering::Relaxed);
        self.tokio_workers_busy_estimate
            .store(workers_busy, Ordering::Relaxed);
    }

    /// Dump all histograms to the log and reset windowed histograms.
    pub fn dump_and_reset(&self) {
        let tick_last_ms = self.tick_duration_us.load(Ordering::Relaxed) / 1000;
        let tick_max_ms = self.max_tick_duration_us.load(Ordering::Relaxed) / 1000;
        let lua_mem = self.lua_memory_kb.load(Ordering::Relaxed);
        let gc_count = self.lua_gc_manual_count.load(Ordering::Relaxed);
        let silent = self.silent_periods_150ms.load(Ordering::Relaxed);
        let silent_total = self.silent_periods_total_writes.load(Ordering::Relaxed);
        let silent_ratio = if silent_total == 0 {
            0.0
        } else {
            silent as f64 * 100.0 / silent_total as f64
        };

        tracing::info!(
            target: "open_tibia_rust::metrics",
            "[metrics] uptime={}s tick_last={}ms tick_max={}ms players={} \
             lua_mem={}kb gc_manual_total={} silent_150ms={}/{} ({:.1}%) \
             busy_est={} workers={} alive_tasks={} global_q={}",
            self.uptime().as_secs(),
            tick_last_ms,
            tick_max_ms,
            self.players_online.load(Ordering::Relaxed),
            lua_mem,
            gc_count,
            silent,
            silent_total,
            silent_ratio,
            self.tokio_workers_busy_estimate.load(Ordering::Relaxed),
            self.tokio_num_workers.load(Ordering::Relaxed),
            self.tokio_num_alive_tasks.load(Ordering::Relaxed),
            self.tokio_global_queue_depth.load(Ordering::Relaxed),
        );
        tracing::info!(target: "open_tibia_rust::metrics", "[metrics] tcp_write   : {}", self.tcp_write_hist.snapshot_ms());
        tracing::info!(target: "open_tibia_rust::metrics", "[metrics] tcp_gap     : {}", self.tcp_write_gap_hist.snapshot_ms());
        tracing::info!(target: "open_tibia_rust::metrics", "[metrics] tcp_bytes   : {}", self.tcp_write_bytes_hist.snapshot_ms());
        tracing::info!(target: "open_tibia_rust::metrics", "[metrics] tcp_batch   : {}", self.tcp_write_batch_hist.snapshot_ms());
        tracing::info!(target: "open_tibia_rust::metrics", "[metrics] mpsc_wait   : {}", self.mpsc_queue_wait_hist.snapshot_ms());
        tracing::info!(target: "open_tibia_rust::metrics", "[metrics] lua_gc_coll : {}", self.lua_gc_collect_hist.snapshot_ms());
        tracing::info!(target: "open_tibia_rust::metrics", "[metrics] lua_gc_step : {}", self.lua_gc_step_hist.snapshot_ms());
        tracing::info!(target: "open_tibia_rust::metrics", "[metrics] world_msg   : {}", self.world_msg_handle_hist.snapshot_ms());
        // Freeze diagnostics — tick_wall_gap is the smoking gun for OS stalls.
        let wall_gt_100 = self.tick_wall_gap_gt_100ms.load(Ordering::Relaxed);
        let wall_gt_1s = self.tick_wall_gap_gt_1s.load(Ordering::Relaxed);
        let sched_gt_20 = self.scheduler_callback_gt_20ms.load(Ordering::Relaxed);
        tracing::info!(
            target: "open_tibia_rust::metrics",
            "[metrics] tick_gap    : {} (lifetime >100ms={} >1s={})",
            self.tick_wall_gap_hist.snapshot_ms(),
            wall_gt_100,
            wall_gt_1s,
        );
        tracing::info!(
            target: "open_tibia_rust::metrics",
            "[metrics] sched_cb    : {} (lifetime >20ms={})",
            self.scheduler_callback_hist.snapshot_ms(),
            sched_gt_20,
        );
        tracing::info!(target: "open_tibia_rust::metrics", "[metrics] lua_think   : {}", self.lua_global_think_hist.snapshot_ms());
        tracing::info!(target: "open_tibia_rust::metrics", "[metrics] autosave_sn : {}", self.autosave_snapshot_hist.snapshot_ms());
        tracing::info!(target: "open_tibia_rust::metrics", "[metrics] incoming    : {}", self.incoming_hist.snapshot_ms());
        tracing::info!(target: "open_tibia_rust::metrics", "[metrics] walk        : {}", self.walk_hist.snapshot_ms());
        tracing::info!(target: "open_tibia_rust::metrics", "[metrics] teleport    : {}", self.teleport_hist.snapshot_ms());
        tracing::info!(target: "open_tibia_rust::metrics", "[metrics] zone_disp   : {}", self.zone_dispatch_hist.snapshot_ms());
        tracing::info!(target: "open_tibia_rust::metrics", "[metrics] creat_range : {}", self.creatures_in_range_hist.snapshot_ms());
        tracing::info!(target: "open_tibia_rust::metrics", "[metrics] cb_snap     : {}", self.combat_snapshot_hist.snapshot_ms());
        tracing::info!(target: "open_tibia_rust::metrics", "[metrics] cb_monster  : {}", self.combat_monster_hist.snapshot_ms());
        tracing::info!(target: "open_tibia_rust::metrics", "[metrics] cb_player   : {}", self.combat_player_hist.snapshot_ms());
        tracing::info!(target: "open_tibia_rust::metrics", "[metrics] cb_simple   : {}", self.combat_simple_hist.snapshot_ms());
        tracing::info!(target: "open_tibia_rust::metrics", "[metrics] cb_cands    : {}", self.combat_candidates_hist.snapshot_ms());
        tracing::info!(target: "open_tibia_rust::metrics", "[metrics] chase_mode  : {}", self.chase_mode_hist.snapshot_ms());
        tracing::info!(target: "open_tibia_rust::metrics", "[metrics] autowalk    : {}", self.autowalk_hist.snapshot_ms());

        // Per-handler dump: top 10 by p99 in window. Filters out empty windows
        // and handlers with count<5 (noise). Sessao 43 instrumentation.
        let mut entries: Vec<(&'static str, u64, u64, u64, u64, u64)> = self
            .handler_hists
            .iter()
            .filter(|e| e.value().count() >= 5)
            .map(|e| {
                let h = e.value();
                (
                    *e.key(),
                    h.count(),
                    h.mean_us().unwrap_or(0),
                    h.percentile(0.50),
                    h.percentile(0.95),
                    h.percentile(0.99),
                )
            })
            .collect();
        entries.sort_by(|a, b| b.5.cmp(&a.5));
        tracing::info!(target: "open_tibia_rust::metrics", "[metrics] === per-handler top 10 by p99 (window) ===");
        for (name, count, mean_us, p50, p95, p99) in entries.iter().take(10) {
            tracing::info!(
                target: "open_tibia_rust::metrics",
                "[metrics] handler {:>26} count={} mean={:.2}ms p50={:.2}ms p95={:.2}ms p99={:.2}ms",
                name,
                count,
                *mean_us as f64 / 1000.0,
                *p50 as f64 / 1000.0,
                *p95 as f64 / 1000.0,
                *p99 as f64 / 1000.0,
            );
        }
        // Reset all per-handler histograms after dump (windowed view).
        for entry in self.handler_hists.iter() {
            entry.value().reset();
        }

        // Force flush — when stdout is a pipe/file it is block-buffered and
        // metrics dumps won't reach disk until the buffer fills (can take
        // minutes in stress runs). Periodic flush keeps the log usable.
        use std::io::Write;
        let _ = std::io::stdout().flush();

        // Reset per-window histograms. Lifetime counters stay.
        self.tcp_write_hist.reset();
        self.tcp_write_gap_hist.reset();
        self.tcp_write_bytes_hist.reset();
        self.tcp_write_batch_hist.reset();
        self.mpsc_queue_wait_hist.reset();
        self.lua_gc_collect_hist.reset();
        self.lua_gc_step_hist.reset();
        self.world_msg_handle_hist.reset();
        self.silent_periods_150ms.store(0, Ordering::Relaxed);
        self.silent_periods_total_writes.store(0, Ordering::Relaxed);
        self.tick_wall_gap_hist.reset();
        self.scheduler_callback_hist.reset();
        self.lua_global_think_hist.reset();
        self.autosave_snapshot_hist.reset();
        self.incoming_hist.reset();
        self.walk_hist.reset();
        self.teleport_hist.reset();
        self.zone_dispatch_hist.reset();
        self.creatures_in_range_hist.reset();
        self.combat_snapshot_hist.reset();
        self.combat_monster_hist.reset();
        self.combat_player_hist.reset();
        self.combat_simple_hist.reset();
        self.combat_candidates_hist.reset();
        self.chase_mode_hist.reset();
        self.autowalk_hist.reset();
    }
}

impl Default for ServerMetrics {
    fn default() -> Self {
        Self::new()
    }
}

/// Spawn a periodic dumper task. Called from `main.rs` at startup.
/// Prints a compact snapshot every `interval` and resets windowed histograms.
pub fn spawn_dumper(metrics: Arc<ServerMetrics>, interval: Duration) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(interval);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        // Skip the first immediate tick so we don't dump empty stats on startup.
        ticker.tick().await;
        loop {
            ticker.tick().await;

            // Snapshot tokio runtime stats. Per-worker local queue depth is
            // gated behind `tokio_unstable` cfg; on stable tokio we report
            // only `num_workers`, `num_alive_tasks`, and `global_queue_depth`.
            if let Ok(handle) = tokio::runtime::Handle::try_current() {
                let m = handle.metrics();
                let workers = m.num_workers() as u64;
                let alive = m.num_alive_tasks() as u64;
                let global_q = m.global_queue_depth() as u64;
                // Without tokio_unstable, "busy estimate" == global queue
                // depth (the only queue pressure signal available). A
                // persistent non-zero global_q under stress means the
                // runtime cannot keep up with scheduled tasks.
                metrics.set_tokio_stats(workers, global_q, alive, global_q);
            }

            metrics.dump_and_reset();
        }
    })
}
