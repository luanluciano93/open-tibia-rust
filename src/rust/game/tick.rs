//! Game tick loop — heartbeat de 50ms.
//!
//! GameWorld vive aqui (ownership direto, sem Arc/Mutex).
//! Usa rayon para sistemas de jogo paralelos e tokio channels para I/O.

use crate::game::game::GameWorld;
use crate::game::scheduler::Scheduler;
use crate::metrics::ServerMetrics;
use crate::utils::constants::SERVER_BEAT;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use tracing::{info, warn};

/// Roda o tick loop do jogo.
/// GameWorld e owned por esta thread — sem Arc/Mutex.
/// Conexoes comunicam via channels definidos em GameWorld.
pub fn run_tick_loop(
    mut world: GameWorld,
    scheduler: Arc<Mutex<Scheduler>>,
    metrics: Arc<ServerMetrics>,
    mut shutdown_rx: mpsc::Receiver<()>,
) {
    let tick_duration = Duration::from_millis(SERVER_BEAT as u64);
    let mut tick_count: u64 = 0;

    // Wall-clock gap between consecutive ticks: if this jumps to 1s+ while
    // every other phase stays low, the OS paused our process (AV scan,
    // pagefile swap, disk flush, etc). `None` on the very first tick.
    let mut last_tick_end: Option<Instant> = None;

    // Per-player wall-clock millis of the last imbuement decay tick. Used so
    // that decay duration shrinks by REAL elapsed seconds, not the number of
    // 20-tick boundaries we hit (which under-counts whenever ticks overrun).
    // Players are removed lazily when they no longer exist in `world.players`
    // (cleanup loop runs every 6000 ticks alongside the other periodic
    // memory-cleanup work below).
    let mut last_imbuement_decay_ms: HashMap<crate::utils::definitions::CreatureId, u64> =
        HashMap::new();

    // Drift-free tick scheduling: we anchor each iteration to a wall-clock
    // deadline computed from `loop_start + tick_count * SERVER_BEAT` rather
    // than just sleeping `budget - elapsed`. If a tick overruns we don't
    // try to "catch up" by busy-running the next ones — instead we advance
    // `tick_count` to skip the missed ticks (server beat is a heartbeat,
    // not a precise timer).
    let loop_start = Instant::now();

    info!("Game tick loop started ({}ms interval)", SERVER_BEAT);

    // Registrar runtime bindings com acesso ao mundo (uma vez, na tick thread)
    if let Some(ref lua) = world.lua {
        if let Err(e) = crate::lua::runtime_bindings::register_runtime_bindings(lua) {
            tracing::warn!("Failed to register runtime Lua bindings: {}", e);
        }
    }

    // ── GlobalEvent onStartup dispatch (uma vez) ──
    {
        // Temporarily take lua out to avoid borrow conflict with set_world(&mut world)
        let lua_opt = world.lua.take();
        crate::lua::world_bridge::set_world(&mut world);
        if let Some(ref lua) = lua_opt {
            crate::lua::event_dispatch::dispatch_global_event(lua, "startup");
            info!("GlobalEvent onStartup dispatched");
        }
        crate::lua::world_bridge::clear_world();
        world.lua = lua_opt;
    }

    loop {
        let tick_start = Instant::now();

        // ── Wall-clock gap detection ─────────────────────────────────
        // Measure the gap between the end of the previous tick and the
        // start of this one. In steady state this equals our sleep at
        // the bottom of the loop (~45ms). A huge spike here with all
        // other phases low means the OS paused us — NO Rust code ran.
        if let Some(prev_end) = last_tick_end {
            let wall_gap = tick_start.saturating_duration_since(prev_end);
            let wall_gap_us = wall_gap.as_micros() as u64;
            metrics.record_tick_wall_gap(wall_gap_us);
            // Budget is ~45ms sleep. Warn beyond 100ms (2× budget).
            if wall_gap >= Duration::from_millis(100) {
                warn!(
                    "TICK WALL GAP: {}ms between ticks (prev_end→tick_start) — \
                     NO Rust code ran during this window. Suspect OS stall \
                     (AV scan, pagefile, disk flush, scheduler preemption).",
                    wall_gap.as_millis()
                );
            }
        }

        // Verificar sinal de shutdown (non-blocking)
        if shutdown_rx.try_recv().is_ok() {
            info!("Game tick loop received shutdown signal");
            break;
        }

        // Setar world pointer para Lua callbacks terem acesso
        crate::lua::world_bridge::set_world(&mut world);

        // ── Phase 1: Processar mensagens dos jogadores ─────────────
        let t_incoming = Instant::now();
        world.process_incoming();
        crate::game::combat_system::process_script_damage(&mut world);
        let incoming_elapsed = t_incoming.elapsed();
        metrics.record_phase_us("incoming", incoming_elapsed.as_micros() as u64);
        metrics.record_incoming(incoming_elapsed.as_micros() as u64);
        // `process_incoming` dispatches C2S handlers — many of which call
        // `handle.block_on(sqlx::...)` synchronously (VIP add/remove, market
        // offers, depot lookups). A MySQL stall of 13s here would freeze the
        // tick thread with no per-handler visibility. Warn so we can identify
        // the next time it happens.
        if incoming_elapsed >= Duration::from_millis(100) {
            warn!(
                "INCOMING SLOW: process_incoming took {}ms at tick {} — \
                 suspect sync DB call (block_on) in a C2S handler",
                incoming_elapsed.as_millis(),
                tick_count
            );
        }

        // ── Phase 2: Sistemas de jogo (combate, AI, decay) ───────────
        // Combate — processa ataques tick-based
        let t_combat = Instant::now();
        crate::game::combat_system::process_combat(&mut world);
        crate::game::combat_system::process_script_damage(&mut world);
        let combat_elapsed = t_combat.elapsed();
        metrics.record_phase_us("combat", combat_elapsed.as_micros() as u64);
        let t_cond = Instant::now();
        crate::game::condition_system::process_conditions(&mut world);
        let cond_elapsed = t_cond.elapsed();
        metrics.record_phase_us("conditions", cond_elapsed.as_micros() as u64);

        // Drain pending combat/condition queues to prevent OOM.
        // These queues are populated by process_combat/process_conditions above.
        // In production, the events are already processed inline — the queues
        // exist for the test framework but leak memory if never drained.
        let _ = crate::combat::drain_pending_damage();
        let _ = crate::combat::drain_pending_death();
        let _ = crate::combat::drain_pending_respawn();
        let _ = crate::combat::drain_condition_ticks();

        // Autowalk queue processing — per-creature walk delay (C++ addEventWalk pattern)
        let t_autowalk = Instant::now();
        process_autowalk(&mut world, tick_count);
        let autowalk_elapsed = t_autowalk.elapsed();
        metrics.record_autowalk(autowalk_elapsed.as_micros() as u64);

        // Chase mode — players with chase_mode follow their attack target
        let t_chase = Instant::now();
        process_chase_mode(&mut world, tick_count);
        let chase_elapsed = t_chase.elapsed();
        metrics.record_chase_mode(chase_elapsed.as_micros() as u64);

        // Monster AI — think loop com pathfinding (a cada 20 ticks = 1s)
        let t_ai = Instant::now();
        crate::game::monster_ai::process_monster_ai(&mut world);
        let ai_elapsed = t_ai.elapsed();
        metrics.record_phase_us("monster_ai", ai_elapsed.as_micros() as u64);
        // NPC conversation timeouts (a cada 60 ticks = 3s)
        if tick_count % 60 == 0 {
            crate::game::npc_system::process_npc_timeouts(&mut world.npc_system, tick_count);
        }

        let t_decay = Instant::now();
        if tick_count % 5 == 0 {
            crate::game::decay_system::process_decay(&mut world);
        }
        let decay_elapsed = t_decay.elapsed();

        // World light + Tibia time broadcast (every 200 ticks = 10 seconds)
        if tick_count % 200 == 0 {
            // Tibia time: 1 real second = 1 tibia minute
            let now_secs = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();
            let tibia_minutes = (now_secs % 1440) as u16;
            let tibia_hour = tibia_minutes / 60;

            // Light level: day (06:00-18:00) = 215, night = 40
            let light_level = if tibia_hour >= 6 && tibia_hour < 18 {
                215u8
            } else {
                40u8
            };

            world.broadcast_to_all(crate::game::game::WorldToPlayerMessage::WorldLight {
                level: light_level,
                color: 215,
            });
            world.broadcast_to_all(crate::game::game::WorldToPlayerMessage::TibiaTime {
                hours: tibia_hour as u8,
                minutes: (tibia_minutes % 60) as u8,
            });
        }

        // Imbuement duration decay — every second (20 ticks) for equipped items.
        // C++ Imbuement::canDecayImbuement (imbuements.cpp:475-499):
        //   - Player em PZ → nao decai (anti-troll de stationary depot grinding)
        //   - Items em backpack nao decaem (Rust ja: loop so itera inventory
        //     equipados; container interno NAO entra)
        //   - Aggressive imbuements (damage/leech/crit/skillboost): decaem
        //     APENAS se player tem CONDITION_INFIGHT — implementado via
        //     `Imbuement.aggressive` (sessao atual). Non-aggressive (Speed,
        //     Capacity, Paralysis Deflection) decaem fora de PZ
        //     independentemente de combate.
        let t_imbu = Instant::now();
        if tick_count % 20 == 0 {
            use crate::game::condition_system::ConditionType;
            // Snapshot per-player flags: PZ + InFight. Both are read off the
            // creature/map; doing it in one pass avoids re-locking the map
            // inside the mutating loop below.
            let mut in_pz_players: std::collections::HashSet<crate::utils::definitions::CreatureId> =
                std::collections::HashSet::new();
            let mut in_fight_players: std::collections::HashSet<crate::utils::definitions::CreatureId> =
                std::collections::HashSet::new();
            {
                let map_guard = world.map.read();
                for (id, _) in world.players.iter() {
                    if let Some(creature) = world.creatures.get(id) {
                        if let Some(tile) = map_guard.get_tile(&creature.position) {
                            if tile.flags.protection_zone {
                                in_pz_players.insert(*id);
                            }
                        }
                        if creature.has_active_condition(ConditionType::InFight) {
                            in_fight_players.insert(*id);
                        }
                    }
                }
            };

            // Drift-resistant decay: shrink durations by REAL elapsed seconds
            // since the last decay step, not by the fixed `1` per 20-tick
            // boundary. If the tick thread stalls for several seconds (Lua
            // GC pause, save burst, OS preemption), the next decay tick will
            // observe the full elapsed wall-clock time and consume that many
            // duration seconds — so a 4h imbuement actually expires at 4h
            // wall-clock instead of 4h+drift.
            let now_ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0);

            for (player_id, player) in world.players.iter_mut() {
                // Skip decay para players em PZ — refresh last_decay so the
                // post-PZ tick doesn't suddenly burn the entire PZ duration.
                if in_pz_players.contains(player_id) {
                    last_imbuement_decay_ms.insert(*player_id, now_ms);
                    continue;
                }
                let prev_ms = *last_imbuement_decay_ms
                    .entry(*player_id)
                    .or_insert(now_ms);
                let elapsed_secs = if now_ms > prev_ms {
                    ((now_ms - prev_ms) / 1000) as u32
                } else {
                    0
                };
                if elapsed_secs == 0 {
                    continue; // Less than 1s since last decay — wait.
                }
                last_imbuement_decay_ms.insert(*player_id, now_ms);

                let in_fight = in_fight_players.contains(player_id);
                for slot_item in player.inventory.iter_mut().flatten() {
                    for imbu in slot_item.imbuements.iter_mut() {
                        if let Some((id, ref mut dur)) = imbu {
                            // Look up the imbuement to decide if its category
                            // is aggressive. Missing definitions fall back to
                            // "decay normally" (back-compat with decay registry).
                            let is_aggressive =
                                crate::game::imbuement_system::get_imbuement(*id)
                                    .map(|im| im.aggressive)
                                    .unwrap_or(false);
                            // Aggressive imbuements only decay during combat.
                            if is_aggressive && !in_fight {
                                continue;
                            }
                            if *dur > 0 {
                                *dur = dur.saturating_sub(elapsed_secs);
                                if *dur == 0 {
                                    *imbu = None; // Imbuement expired
                                }
                            }
                        }
                    }
                }
            }
        }
        let imbu_elapsed = t_imbu.elapsed();

        // ── Anti-flood MessageBuffer decay ──────────────────────────────
        // C++ Player::onThink: `MessageBufferTicks += interval; if (>=1500)
        // { MessageBufferTicks = 0; addMessageBuffer(); }`. Server beat is
        // 50ms, so 1500ms = 30 ticks. Per player counter; runs every tick.
        for player in world.players.values_mut() {
            player.message_buffer_ticks = player.message_buffer_ticks.saturating_add(50);
            if player.message_buffer_ticks >= 1500 {
                player.message_buffer_ticks = 0;
                player.message_buffer_decrement();
            }
        }

        // GlobalEvent onThink / onTime / onPeriodChange dispatch — every
        // 1 second (20 ticks). Each handler is filtered individually:
        //
        // * onThink: honors per-handler `_interval` (ms). Default 0 = fire
        //   every tick window. Tracks `_last_run_ms` in registry to avoid
        //   over-firing. Mirrors C++ `GlobalEvents::execute(GLOBALEVENT_THINK)`
        //   which compares each event's `interval` against `now - lastExecution`.
        //
        // * onTime: fires when the Tibia clock crosses a `_time_str` (HH:MM)
        //   boundary, exactly once per match. Mirrors C++
        //   `GlobalEvents::execute(GLOBALEVENT_TIMER)`.
        //
        // * onPeriodChange: fires when the world period (day/night) flips.
        //   Mirrors C++ light-period transition broadcasts.
        let t_think = Instant::now();
        let think_fired = tick_count % 20 == 0;
        if think_fired {
            if let Some(ref lua) = world.lua {
                dispatch_global_think_with_interval(lua);
                dispatch_global_time(lua);
                dispatch_global_period_change(lua);
            }
        }
        let think_elapsed = t_think.elapsed();
        if think_fired {
            metrics.record_lua_global_think(think_elapsed.as_micros() as u64);
            if think_elapsed >= Duration::from_millis(20) {
                warn!(
                    "GLOBAL THINK SLOW: onThink dispatch took {}ms at tick {} — \
                     suspect heavy Lua handler (raids, custom onThink script)",
                    think_elapsed.as_millis(),
                    tick_count
                );
            }
        }

        // Soul recovery — 1 soul per 2 minutes (2400 ticks) up to max 200
        if tick_count % 2400 == 0 {
            for player in world.players.values_mut() {
                if player.soul < 200 {
                    player.soul += 1;
                }
            }
        }

        // Auto-save all players every 10 minutes (12000 ticks at 50ms)
        let t_autosave_block = Instant::now();
        if tick_count % 12000 == 0 && tick_count > 0 {
            // ── GlobalEvent onSave dispatch ──
            let save_start = Instant::now();
            if let Some(ref lua) = world.lua {
                crate::lua::event_dispatch::dispatch_global_event(lua, "save");
            }
            let save_elapsed = save_start.elapsed();
            if save_elapsed > Duration::from_millis(5) {
                warn!(
                    "Autosave: GlobalEvent onSave took {}ms",
                    save_elapsed.as_millis()
                );
            }

            let player_count = world.players.len();
            if player_count > 0 {
                info!("Auto-saving {} players...", player_count);
                // Build runtime snapshots under the tick thread (cheap clone of
                // a few scalar fields per player), then dispatch async DB
                // writes to tokio. The tick thread is NEVER blocked by SQL.
                let snap_start = Instant::now();
                let mut snapshots: Vec<crate::database::queries::PlayerRuntimeSave> =
                    Vec::with_capacity(player_count);
                let player_ids: Vec<u32> = world.players.keys().copied().collect();
                for &pid in &player_ids {
                    let (Some(player), Some(creature)) = (
                        world.players.get(&pid),
                        world.creatures.get(&pid),
                    ) else {
                        continue;
                    };
                    snapshots.push(build_player_runtime_save(player, creature));
                }
                let snap_elapsed = snap_start.elapsed();
                if snap_elapsed > Duration::from_millis(20) {
                    warn!(
                        "Autosave: building {} runtime snapshots took {}ms",
                        snapshots.len(),
                        snap_elapsed.as_millis()
                    );
                }

                // Fire-and-forget DB writes. Each save runs concurrently on
                // tokio with deadlock retry; the tick loop returns to its
                // 50ms heartbeat immediately.
                if let (Some(pool), Some(handle)) = (
                    crate::database::DB_POOL.get().cloned(),
                    crate::database::connection::TOKIO_HANDLE.get(),
                ) {
                    let snapshot_count = snapshots.len();
                    for snap in snapshots {
                        let pool = pool.clone();
                        handle.spawn(async move {
                            let player_id = snap.id;
                            let result = crate::database::with_deadlock_retry_anyhow(|| {
                                let pool = pool.clone();
                                let snap = snap.clone();
                                async move {
                                    crate::database::queries::save_player_runtime(&pool, &snap)
                                        .await
                                }
                            })
                            .await;
                            if let Err(e) = result {
                                warn!(
                                    "Autosave failed for player id={}: {}",
                                    player_id, e
                                );
                            }
                        });
                    }
                    info!(
                        "Auto-save dispatched {} async DB writes (tick thread NOT blocked)",
                        snapshot_count
                    );
                } else {
                    warn!("Autosave: DB pool or tokio handle unavailable — skipping");
                }
            }

            // Autosave: fire-and-forget — DB write runs on a tokio task so the
            // tick thread never blocks. Snapshot is cheap (collect rows under
            // map read lock); the expensive DELETE+INSERT happens async.
            // See `persist_house_tile_store` for the blocking variant used on
            // shutdown (where we need to wait for the write to complete).
            spawn_persist_house_tile_store(&world, "autosave");
        }
        let autosave_block_elapsed = t_autosave_block.elapsed();
        if autosave_block_elapsed > Duration::from_millis(20) {
            warn!(
                "Autosave block at tick {} took {}ms total",
                tick_count,
                autosave_block_elapsed.as_millis()
            );
        }

        // Lua GC strategy after instrumentation (session Agent L):
        //   - `tune_lua_gc_incremental` (main.rs) switches the VM to
        //     incremental mode with pause=100, step_mul=200, step_size=13.
        //     In this mode the VM keeps up with allocations on its own,
        //     AND we drive an explicit incremental step every 100 ticks
        //     below (~0.5-1.5 ms per step, invisible to clients).
        //   - The 10-minute full `gc_collect` was dropped: measured at
        //     66-286 ms tick pause while freeing only ~170 KiB after
        //     10 min of uptime. That stop-the-world landed on the tick
        //     thread and was the prime suspect for the stress-test 2 s
        //     outliers.
        //
        // If memory ever grows unbounded, a full cycle is still available
        // via `collect_garbage_instrumented` — can be wired to a talkaction
        // or reintroduced on a longer cadence.
        let t_gc = Instant::now();
        if tick_count % 100 == 50 && tick_count > 0 {
            if let Some(ref lua) = world.lua {
                crate::lua::environment::gc_step_instrumented(&**lua);
            }
        }
        let gc_elapsed = t_gc.elapsed();
        if gc_elapsed > Duration::from_millis(10) {
            warn!("Lua GC step took {}ms at tick {}", gc_elapsed.as_millis(), tick_count);
        }

        // Periodic memory cleanup — shrink over-allocated collections
        // every 5 minutes (6000 ticks) to reclaim memory from peak usage.
        if tick_count % 6000 == 4500 && tick_count > 0 {
            world.respawn_queue.shrink_to(world.respawn_queue.len().max(64));
            world.corpse_decay_queue.shrink_to(world.corpse_decay_queue.len().max(64));

            // Remove empty position entries (leftover from creatures that moved away)
            world.positions.retain(|_, ids| !ids.is_empty());

            // Remove stale empty channel entries
            world.channels.retain(|_, members| !members.is_empty());

            // Drop imbuement-decay timestamps for players that logged out.
            last_imbuement_decay_ms.retain(|pid, _| world.players.contains_key(pid));
        }

        // Cleanup expired market offers every 60 minutes (72000 ticks at 50ms)
        if tick_count % 72000 == 36000 && tick_count > 0 {
            world.cleanup_expired_market_offers();
        }

        // House rent check every 10 minutes (12000 ticks), offset from auto-save
        let t_rent = Instant::now();
        if tick_count % 12000 == 6000 && tick_count > 0 {
            let current_time = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs() as u32;
            let actions = world.house_system.process_rent_check(current_time);
            for action in actions {
                match action {
                    crate::game::house_system::HouseAction::RentPaid { house_id, owner_guid, amount } => {
                        // Debit rent from owner's bank balance
                        if let Some(player) = world.players.values_mut().find(|p| p.id == owner_guid) {
                            if player.balance >= amount as u64 {
                                player.balance -= amount as u64;
                                info!("House {} rent paid: {} gold from player {}", house_id, amount, player.name);
                            }
                        }
                    }
                    crate::game::house_system::HouseAction::HouseLost { house_id, old_owner } => {
                        warn!("House {} lost by player {} (evicted)", house_id, old_owner);
                    }
                    _ => {}
                }
            }
        }
        let rent_elapsed = t_rent.elapsed();
        if rent_elapsed > Duration::from_millis(20) {
            warn!(
                "House rent check took {}ms at tick {}",
                rent_elapsed.as_millis(),
                tick_count
            );
        }

        // ── Phase 3: Eventos agendados (single-threaded) ───────────
        // Recovery from PoisonError: if a previous scheduler.tick() panicked
        // (in a path NOT caught by scheduler::tick's catch_unwind — e.g. an
        // internal data structure invariant violation), the Mutex stays
        // poisoned and `.unwrap()` would call abort(), producing the opaque
        // SIGABRT we saw in soak-v10. Instead, we recover the inner guard via
        // into_inner() and log loudly. Subsequent ticks continue working.
        let t_sched = Instant::now();
        {
            let mut sched = match scheduler.lock() {
                Ok(g) => g,
                Err(poisoned) => {
                    tracing::error!(
                        "Scheduler Mutex was POISONED by a prior panic — recovering inner state. \
                         Some scheduled events may have been dropped."
                    );
                    poisoned.into_inner()
                }
            };
            sched.tick();
        }
        let sched_elapsed = t_sched.elapsed();
        metrics.record_phase_us("scheduler", sched_elapsed.as_micros() as u64);

        // ── Phase 4: Execucao de scripts Lua (single-threaded) ─────
        let t_lua = Instant::now();
        if let Some(ref lua) = world.lua {
            // 4a) Global events onThink — a cada 20 ticks (1s)
            if tick_count % 20 == 0 {
                execute_global_think_events(lua, tick_count);
            }

            // 4b) Scheduled events (addEvent) — verificar expirados
            execute_scheduled_events(lua, tick_count);
        }
        let lua_elapsed = t_lua.elapsed();
        metrics.record_phase_us("lua_dispatch", lua_elapsed.as_micros() as u64);

        // Limpar world pointer após processamento
        crate::lua::world_bridge::clear_world();

        // ── Phase 5: Flush — mensagens ja foram enviadas via channels ──

        // ── Phase 6: Metricas ──────────────────────────────────────
        let elapsed = tick_start.elapsed();
        metrics.record_tick(elapsed);
        tick_count += 1;
        world.tick_count = tick_count;

        if elapsed > tick_duration {
            use std::sync::atomic::Ordering;
            // Log the actual per-phase elapsed for THIS tick (not the global
            // atomic max), so that stress runs can identify which phase caused
            // the overrun. Threshold of >budget (50ms) catches the long tail.
            warn!(
                "Tick {} took {}ms (budget: {}ms) — OVERRUN | incoming={}us combat={}us cond={}us ai={}us sched={}us lua={}us autowalk={}us chase={}us decay={}us imbu={}us think={}us gc={}us rent={}us autosave={}us msgs={} creatures={} players={}",
                tick_count,
                elapsed.as_millis(),
                SERVER_BEAT,
                incoming_elapsed.as_micros(),
                combat_elapsed.as_micros(),
                cond_elapsed.as_micros(),
                ai_elapsed.as_micros(),
                sched_elapsed.as_micros(),
                lua_elapsed.as_micros(),
                autowalk_elapsed.as_micros(),
                chase_elapsed.as_micros(),
                decay_elapsed.as_micros(),
                imbu_elapsed.as_micros(),
                think_elapsed.as_micros(),
                gc_elapsed.as_micros(),
                rent_elapsed.as_micros(),
                autosave_block_elapsed.as_micros(),
                metrics.messages_processed.load(Ordering::Relaxed),
                world.creatures.len(),
                world.player_count(),
            );
        }

        // Atualizar contadores globais para status protocol (a cada 20 ticks = 1s)
        if tick_count % 20 == 0 {
            let real_player_count = world.player_count();
            crate::server::protocol::status::update_counts(
                real_player_count as u32,
                world.monsters.len() as u32,
                world.npcs.len() as u32,
            );
            // ── players_online gauge: store real count, eliminating drift ──
            // Previous design used fetch_add/fetch_sub in register/unregister
            // paths. Edge cases (double unregister via duplicate-login path
            // where creatures.remove returned None) leaked the increment,
            // accumulating drift over hours (observed in soak-v19: 1007 vs
            // 400 real). Store-based sync from the authoritative source
            // (player_count() filters by `online=true`) makes the gauge
            // self-correcting.
            if let Some(m) = crate::metrics::GLOBAL_METRICS.get() {
                m.players_online
                    .store(real_player_count as u64, std::sync::atomic::Ordering::Relaxed);
            }
        }

        // Log stats a cada 1200 ticks (60 segundos)
        if tick_count % 1200 == 0 {
            use std::sync::atomic::Ordering;
            info!(
                "Tick #{}: {}ms avg, {} players online, {} creatures, uptime: {}s",
                tick_count,
                metrics.avg_tick_ms(),
                world.player_count(),
                world.creatures.len(),
                metrics.uptime().as_secs()
            );
            info!(
                "  Phase MAX (us): incoming={} combat={} cond={} ai={} sched={} lua={}",
                metrics.incoming_max_us.load(Ordering::Relaxed),
                metrics.combat_max_us.load(Ordering::Relaxed),
                metrics.conditions_max_us.load(Ordering::Relaxed),
                metrics.monster_ai_max_us.load(Ordering::Relaxed),
                metrics.scheduler_max_us.load(Ordering::Relaxed),
                metrics.lua_dispatch_max_us.load(Ordering::Relaxed),
            );
            let tcp_total = metrics.tcp_writes_total.load(Ordering::Relaxed);
            info!(
                "  TCP writes: total={} >20ms={} >100ms={} >500ms={} max={}us",
                tcp_total,
                metrics.tcp_writes_gt_20ms.load(Ordering::Relaxed),
                metrics.tcp_writes_gt_100ms.load(Ordering::Relaxed),
                metrics.tcp_writes_gt_500ms.load(Ordering::Relaxed),
                metrics.tcp_write_max_us.load(Ordering::Relaxed),
            );
        }

        // ── Phase 7: Drift-resistant scheduling ────────────────────
        // Anchor the next wakeup to `loop_start + tick_count * SERVER_BEAT`
        // so cumulative drift stays bounded. If we overran by more than 2x
        // the budget, fast-forward `tick_count` to skip the missed beats —
        // the heartbeat is meant to fire every 50ms, not to "catch up" by
        // bunching ticks together (which would only make the next tick
        // heavier and cascade the lag).
        let now = Instant::now();
        let next_deadline = loop_start + tick_duration * (tick_count as u32);
        if now > next_deadline + tick_duration {
            // Behind by more than 1 full tick — figure out how many beats
            // we should skip so the next deadline is in the future.
            let behind = now.duration_since(next_deadline);
            let skipped = (behind.as_millis() / SERVER_BEAT as u128) as u64;
            if skipped > 0 {
                tick_count = tick_count.saturating_add(skipped);
                world.tick_count = tick_count;
                warn!(
                    "Tick scheduler behind by {}ms — fast-forwarding {} ticks to recover",
                    behind.as_millis(),
                    skipped
                );
            }
        } else {
            let sleep_time = next_deadline.saturating_duration_since(now);
            if !sleep_time.is_zero() {
                std::thread::sleep(sleep_time);
            }
        }

        // Stamp wall-clock end-of-tick for next iteration's gap detection.
        // Placed AFTER the sleep so the recorded gap equals real idle time
        // (i.e. if the OS preempts us during sleep for 13s, the next
        // iteration will observe a 13s gap even though `sleep_time` was
        // only ~45ms).
        last_tick_end = Some(Instant::now());
    }

    // ── GlobalEvent onShutdown dispatch ──
    {
        let lua_opt = world.lua.take();
        crate::lua::world_bridge::set_world(&mut world);
        if let Some(ref lua) = lua_opt {
            crate::lua::event_dispatch::dispatch_global_event(lua, "shutdown");
            info!("GlobalEvent onShutdown dispatched");
        }
        crate::lua::world_bridge::clear_world();
        world.lua = lua_opt;
    }

    // ── Persist online players synchronously before exit ────────────
    // We are already on the shutdown path; blocking the tick thread is OK
    // and required so the process doesn't exit before DB writes complete.
    // Use the same runtime-save shim as the periodic autosave — the connection
    // tasks may still issue the full save_player_all on logout, but if the
    // process is killed (Ctrl+C, watchdog) we want at least the runtime
    // fields persisted so progress isn't lost.
    if let (Some(pool), Some(handle)) = (
        crate::database::DB_POOL.get(),
        crate::database::connection::TOKIO_HANDLE.get(),
    ) {
        let player_ids: Vec<u32> = world.players.keys().copied().collect();
        let player_count = player_ids.len();
        if player_count > 0 {
            info!("Shutdown: saving {} online players synchronously...", player_count);
            let mut snapshots: Vec<crate::database::queries::PlayerRuntimeSave> =
                Vec::with_capacity(player_count);
            for pid in &player_ids {
                if let (Some(player), Some(creature)) = (
                    world.players.get(pid),
                    world.creatures.get(pid),
                ) {
                    snapshots.push(build_player_runtime_save(player, creature));
                }
            }
            let mut saved = 0usize;
            let mut failed = 0usize;
            for snap in &snapshots {
                let pid = snap.id;
                let res = handle.block_on(async {
                    crate::database::queries::save_player_runtime(pool, snap).await
                });
                match res {
                    Ok(()) => saved += 1,
                    Err(e) => {
                        failed += 1;
                        warn!("Shutdown save failed for player id={}: {}", pid, e);
                    }
                }
            }
            info!(
                "Shutdown player save complete: {} saved, {} failed",
                saved, failed
            );
        }
    } else {
        warn!("Shutdown: DB pool or tokio handle unavailable — skipping player save");
    }

    persist_house_tile_store(&world, "shutdown");

    info!("Game tick loop stopped after {} ticks", tick_count);
}

/// Process autowalk queue: check per-creature walk delay before stepping.
/// Maps to C++ Creature::addEventWalk / onCreatureWalk pattern —
/// each creature can only step when getWalkDelay() <= 0.
fn process_autowalk(world: &mut crate::game::game::GameWorld, tick_count: u64) {
    // Collect candidates: players with queued directions whose walk delay has expired
    let walkers: Vec<(u32, crate::utils::definitions::Direction)> = world
        .players
        .iter()
        .filter(|(_, p)| !p.walk_queue.is_empty())
        .filter_map(|(&pid, _p)| {
            let creature = world.creatures.get(&pid)?;
            let map_guard = world.map.read();
            let ground_speed =
                crate::game::movement::get_ground_speed(&*map_guard, &creature.position);
            drop(map_guard);
            if creature.get_walk_delay(tick_count, ground_speed, None) > 0 {
                return None; // Still on cooldown — skip this tick
            }
            Some(pid)
        })
        .collect::<Vec<_>>()
        .into_iter()
        .filter_map(|pid| {
            world
                .players
                .get_mut(&pid)
                .and_then(|p| p.walk_queue.pop_front().map(|dir| (pid, dir)))
        })
        .collect();

    for (player_id, direction) in walkers {
        // Validate tile using full check_player_walk (block_solid, block_path,
        // creature cap, floor-change) — same validation as handle_walk uses.
        // The old code only checked tile.ground.is_some() with unwrap_or(true),
        // which allowed walking through walls/BLOCKSOLID tiles.
        let walkable = if let Some(creature) = world.creatures.get(&player_id) {
            let map_guard = world.map.read();
            crate::game::movement::check_player_walk(&map_guard, &creature.position, direction)
                .is_ok()
        } else {
            false
        };

        if walkable {
            world.handle_walk(player_id, direction);
        } else {
            // Cancel autowalk — tile blocked
            if let Some(p) = world.players.get_mut(&player_id) {
                p.walk_queue.clear();
            }
            if let Some(creature) = world.creatures.get(&player_id) {
                let dir = creature.direction as u8;
                world.send_to_player(
                    player_id,
                    crate::game::game::WorldToPlayerMessage::CancelWalk { direction: dir },
                );
            }
        }
    }
}

/// Process chase mode: players with chase_mode ON walk toward their attack target.
/// Checks per-creature walk delay before stepping (C++ getWalkDelay pattern).
fn process_chase_mode(world: &mut crate::game::game::GameWorld, tick_count: u64) {
    let chase_pairs: Vec<(u32, u32)> = world
        .players
        .iter()
        .filter(|(_, p)| p.chase_mode)
        .filter_map(|(&pid, _)| {
            let creature = world.creatures.get(&pid)?;
            // Check walk delay before considering chase
            let map_guard = world.map.read();
            let ground_speed =
                crate::game::movement::get_ground_speed(&*map_guard, &creature.position);
            drop(map_guard);
            if creature.get_walk_delay(tick_count, ground_speed, None) > 0 {
                return None; // Still on cooldown
            }
            creature.attack_target.map(|t| (pid, t))
        })
        .collect();

    for (player_id, target_id) in chase_pairs {
        let (player_pos, target_pos) = match (
            world.creatures.get(&player_id).map(|c| c.position),
            world.creatures.get(&target_id).map(|c| c.position),
        ) {
            (Some(pp), Some(tp)) => (pp, tp),
            _ => continue,
        };

        // Only chase if on same floor and not adjacent
        if player_pos.z != target_pos.z {
            continue;
        }
        let dist = player_pos.distance_to(&target_pos);
        if dist <= 1 {
            continue; // Already adjacent
        }

        // Simple one-step chase: move toward target
        let dx = (target_pos.x as i32) - (player_pos.x as i32);
        let dy = (target_pos.y as i32) - (player_pos.y as i32);
        let direction = if dx.abs() > dy.abs() {
            if dx > 0 {
                crate::utils::definitions::Direction::East
            } else {
                crate::utils::definitions::Direction::West
            }
        } else if dy > 0 {
            crate::utils::definitions::Direction::South
        } else {
            crate::utils::definitions::Direction::North
        };

        world.handle_walk(player_id, direction);
    }
}

/// Executa global events do tipo onThink.
fn execute_global_think_events(lua: &mlua::Lua, tick_count: u64) {
    let events: mlua::Result<mlua::Table> = lua.named_registry_value("__global_events");
    let events = match events {
        Ok(t) => t,
        Err(_) => return,
    };

    let interval_ms = tick_count * 50; // tempo total em ms

    // Snapshot the entries BEFORE invoking any handler.
    //
    // Iterating `events.pairs()` while a handler mutates the table (e.g.
    // unregisters itself, calls stopEvent, or registers a sibling event)
    // causes `lua_next` to see an invalid key, which calls `luaG_runerror`
    // → `luaD_throw` → `abort()` because pairs() runs outside any pcall.
    // The panic hook is bypassed (SIGABRT with no Rust panic logged). See
    // coredump backtrace in soak v14 (SIGABRT in game-tick, 14/05/2026).
    let entries: Vec<(mlua::Integer, mlua::Table)> = events
        .pairs::<mlua::Integer, mlua::Table>()
        .filter_map(Result::ok)
        .collect();

    for (_idx, event) in entries {
        let event_type: String = event.get("_event_type").unwrap_or_default();
        if event_type != "think" {
            continue;
        }
        // Verificar intervalo customizado
        let interval: u32 = event.get("_interval").unwrap_or(1000);
        let interval_ticks = (interval / 50).max(1) as u64;
        if tick_count % interval_ticks != 0 {
            continue;
        }
        if let Ok(handler) = event.get::<mlua::Function>("_handler") {
            if let Err(e) = handler.call::<()>(interval_ms) {
                tracing::trace!("GlobalEvent onThink error: {}", e);
            }
        }
    }
}

/// Executa scheduled events (addEvent).
/// Usa timestamps absolutos em ms (não depende de tick_count).
fn execute_scheduled_events(lua: &mlua::Lua, _tick_count: u64) {
    let events: mlua::Result<mlua::Table> = lua.named_registry_value("__scheduled_events");
    let cancelled: mlua::Result<mlua::Table> = lua.named_registry_value("__cancelled_events");

    let events = match events {
        Ok(t) => t,
        Err(_) => return,
    };
    let cancelled = cancelled.ok();

    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;

    let mut to_remove: Vec<mlua::Integer> = Vec::new();

    // Snapshot first — callbacks may register new addEvents or cancel siblings
    // mid-loop, and `lua_next` aborts the process on unprotected error if the
    // current key disappears from the iterated table. See coredump rationale
    // in `execute_global_think_events` above.
    let entries: Vec<(mlua::Integer, mlua::Table)> = events
        .pairs::<mlua::Integer, mlua::Table>()
        .filter_map(Result::ok)
        .collect();

    for (id, event) in entries {
        // Check if cancelled
        if let Some(ref c) = cancelled {
            if c.get::<bool>(id).unwrap_or(false) {
                to_remove.push(id);
                continue;
            }
        }

        // Verificar se já expirou (comparação por timestamp absoluto em ms)
        let fire_at_ms: u64 = match event.get("_fire_at_ms") {
            Ok(v) => v,
            Err(_) => {
                // Evento legado sem _fire_at_ms — remover
                to_remove.push(id);
                continue;
            }
        };

        if now_ms >= fire_at_ms {
            if let Ok(callback) = event.get::<mlua::Function>("_callback") {
                let args: mlua::Result<mlua::Table> = event.get("_args");
                if let Ok(args_table) = args {
                    // Collect args
                    let mut call_args = Vec::new();
                    for i in 1..=args_table.len().unwrap_or(0) {
                        if let Ok(v) = args_table.get::<mlua::Value>(i) {
                            call_args.push(v);
                        }
                    }
                    if let Err(e) = callback.call::<()>(mlua::MultiValue::from_vec(call_args)) {
                        tracing::warn!("addEvent callback error (id={}): {}", id, e);
                    }
                } else if let Err(e) = callback.call::<()>(()) {
                    tracing::warn!("addEvent callback error (id={}): {}", id, e);
                }
            } else {
                tracing::warn!("addEvent id={}: no _callback found in event table", id);
            }
            to_remove.push(id);
        }
    }

    // Limpar eventos executados/cancelados
    for id in &to_remove {
        let _ = events.set(*id, mlua::Nil);
        if let Some(ref c) = cancelled {
            let _ = c.set(*id, mlua::Nil);
        }
    }
}

/// Blocking variant — snapshot rows and `block_on` the DB write.
///
/// Used on shutdown, where blocking the tick thread for 2–3 seconds is fine
/// because the server is going down anyway. Do NOT call this from the
/// periodic autosave path — use [`spawn_persist_house_tile_store`] instead.
fn persist_house_tile_store(world: &GameWorld, reason: &str) {
    let Some(pool) = crate::database::DB_POOL.get() else {
        return;
    };
    let Some(handle) = crate::database::connection::TOKIO_HANDLE.get() else {
        return;
    };

    let rows = {
        let map_guard = world.map.read();
        crate::io::map_serialize::collect_house_tile_store_rows(&*map_guard)
    };
    let bytes = rows.iter().map(|(_, data)| data.len()).sum::<usize>();

    match handle.block_on(crate::database::queries::replace_all_tile_store_rows(
        pool, &rows,
    )) {
        Ok(()) => info!(
            "House tile store {} complete: {} rows ({} bytes)",
            reason,
            rows.len(),
            bytes
        ),
        Err(e) => warn!(
            "Failed to persist house tile store during {}: {}",
            reason, e
        ),
    }
}

/// Fire-and-forget variant — snapshot rows on the tick thread and spawn a
/// tokio task that performs the DB write asynchronously. The snapshot itself
/// takes a short map read lock (cheap — just walks tiles with `house_id`),
/// while the expensive DELETE+INSERT transaction runs off the tick thread.
///
/// This is the hot path for the 10-minute autosave with 300+ players, where
/// a synchronous `block_on` was freezing the tick loop for ~3s per cycle.
fn spawn_persist_house_tile_store(world: &GameWorld, reason: &'static str) {
    let Some(pool) = crate::database::DB_POOL.get().cloned() else {
        return;
    };
    let Some(handle) = crate::database::connection::TOKIO_HANDLE.get() else {
        return;
    };

    let lock_start = Instant::now();
    let map_guard = world.map.read();
    let lock_elapsed = lock_start.elapsed();

    let collect_start = Instant::now();
    let rows = crate::io::map_serialize::collect_house_tile_store_rows(&*map_guard);
    let collect_elapsed = collect_start.elapsed();
    drop(map_guard);

    let snapshot_elapsed = lock_start.elapsed();
    let row_count = rows.len();
    let bytes = rows.iter().map(|(_, data)| data.len()).sum::<usize>();

    // Record snapshot duration so the dumper can report p50/p95/p99 across
    // successive autosaves (explains 66-96ms variance: lock acquire jitter,
    // cache warmth, row count drift).
    if let Some(metrics) = crate::metrics::GLOBAL_METRICS.get() {
        metrics.record_autosave_snapshot(snapshot_elapsed.as_micros() as u64);
    }

    // Promote to warn when the snapshot phase blocks the tick thread for
    // >20ms — that's half the 50ms budget. At that point it becomes the
    // prime suspect for any observed tick overrun.
    if snapshot_elapsed >= Duration::from_millis(20) {
        warn!(
            "House tile store {} snapshot SLOW: {} rows ({} bytes) in {}ms (lock_acquire={}ms, collect={}ms) — tick thread blocked",
            reason,
            row_count,
            bytes,
            snapshot_elapsed.as_millis(),
            lock_elapsed.as_millis(),
            collect_elapsed.as_millis()
        );
    } else {
        info!(
            "House tile store {} snapshot ready: {} rows ({} bytes) in {}ms (lock={}ms, collect={}ms) — dispatching async write",
            reason,
            row_count,
            bytes,
            snapshot_elapsed.as_millis(),
            lock_elapsed.as_millis(),
            collect_elapsed.as_millis()
        );
    }

    handle.spawn(async move {
        let write_start = Instant::now();
        match crate::database::queries::replace_all_tile_store_rows(&pool, &rows).await {
            Ok(()) => info!(
                "House tile store {} complete: {} rows ({} bytes) in {}ms (async)",
                reason,
                row_count,
                bytes,
                write_start.elapsed().as_millis()
            ),
            Err(e) => warn!(
                "Failed to persist house tile store during {} (async): {}",
                reason, e
            ),
        }
    });
}

/// Build a runtime DB save snapshot from the in-memory `Player` + `Creature`.
///
/// This is the snapshot used by the periodic autosave path and the synchronous
/// shutdown save. It only captures fields that live in the runtime structs —
/// DB-only fields (lastip, xpboost_value, prey_wildcard, task_points,
/// boss_points, randomize_mount, isreward, forge_dust_level) are NOT touched
/// by the corresponding UPDATE so the existing DB values are preserved.
fn build_player_runtime_save(
    player: &crate::creatures::player::player::Player,
    creature: &crate::creatures::creature::Creature,
) -> crate::database::queries::PlayerRuntimeSave {
    use crate::database::queries::PlayerRuntimeSave;

    // Validate looktype: bogus values (0 / huge) get clamped to a sensible
    // default. Mirrors the same guard in game_loop.rs's logout save.
    let looktype = creature.outfit.look_type as i32;
    let safe_looktype = if (1..=10000).contains(&looktype) {
        looktype
    } else {
        128 // Default citizen male; preserves char from being un-renderable
    };

    PlayerRuntimeSave {
        id: player.id as i32,
        group_id: player.group_id as i32,
        vocation: player.vocation as i32,
        health: creature.health,
        healthmax: creature.health_max,
        mana: creature.mana,
        manamax: creature.mana_max,
        experience: player.experience as i64,
        level: player.level as i32,
        maglevel: player.magic_level as i32,
        manaspent: player.magic_level_tries,
        soul: player.soul,
        stamina: player.stamina,
        blessings: player.blessings.len().min(i8::MAX as usize) as i8,
        blessings1: player.blessing_count(1) as i8,
        blessings2: player.blessing_count(2) as i8,
        blessings3: player.blessing_count(3) as i8,
        blessings4: player.blessing_count(4) as i8,
        blessings5: player.blessing_count(5) as i8,
        blessings6: player.blessing_count(6) as i8,
        blessings7: player.blessing_count(7) as i8,
        blessings8: player.blessing_count(8) as i8,
        lookbody: creature.outfit.look_body as i32,
        lookfeet: creature.outfit.look_feet as i32,
        lookhead: creature.outfit.look_head as i32,
        looklegs: creature.outfit.look_legs as i32,
        looktype: safe_looktype,
        lookaddons: creature.outfit.look_addons as i32,
        lookmounthead: creature.outfit.look_mount_head as i32,
        lookmountbody: creature.outfit.look_mount_body as i32,
        lookmountlegs: creature.outfit.look_mount_legs as i32,
        lookmountfeet: creature.outfit.look_mount_feet as i32,
        lookfamiliarstype: player.active_familiar as i32,
        posx: creature.position.x as i32,
        posy: creature.position.y as i32,
        posz: creature.position.z as i32,
        cap: player.capacity as i32,
        sex: player.sex as i32,
        pronoun: player.pronoun as i32,
        town_id: player.town_id as i32,
        balance: player.balance,
        skull: player.skull as i32,
        skulltime: player.skull_time as i64,
        // C++ Canary stores ms in-memory, DB in seconds.
        offlinetraining_time: (player.offline_training_time / 1000)
            .min(u16::MAX as u32) as u16,
        offlinetraining_skill: player.offline_training_skill as i32,
        manashield: creature.mana_shield,
        max_manashield: creature.max_mana_shield,
        forge_dusts: player.forge.dust,
        skills: [
            (player.skills[0].level as u32, player.skills[0].tries),
            (player.skills[1].level as u32, player.skills[1].tries),
            (player.skills[2].level as u32, player.skills[2].tries),
            (player.skills[3].level as u32, player.skills[3].tries),
            (player.skills[4].level as u32, player.skills[4].tries),
            (player.skills[5].level as u32, player.skills[5].tries),
            (player.skills[6].level as u32, player.skills[6].tries),
        ],
        crit_leech_skills: [
            (player.skills[7].level as u32, player.skills[7].tries),
            (player.skills[8].level as u32, player.skills[8].tries),
            (player.skills[9].level as u32, player.skills[9].tries),
            (player.skills[10].level as u32, player.skills[10].tries),
            (player.skills[11].level as u32, player.skills[11].tries),
            (player.skills[12].level as u32, player.skills[12].tries),
        ],
    }
}

// ════════════════════════════════════════════════════════════════════════
// Pure tick helpers (Sessao 9c) — extracted constants from the inline tick
// scheduling logic above. These are intentionally tiny + pure so they can be
// unit-tested without needing a full GameWorld.
//
// Server beat = SERVER_BEAT (50ms) → 20 ticks/second.
// All cadences below are derived from that base.
// ════════════════════════════════════════════════════════════════════════

/// 1 second worth of ticks at the standard 50ms beat.
pub const TICKS_PER_SECOND: u64 = 1000 / SERVER_BEAT as u64;
/// Auto-save fires every 10 minutes.
pub const AUTOSAVE_TICK_INTERVAL: u64 = 10 * 60 * TICKS_PER_SECOND;
/// Decay system processes a bucket every 5 ticks (250ms — matches DECAY_BUCKET 4).
pub const DECAY_TICK_INTERVAL: u64 = 5;
/// World light + Tibia time broadcast every 200 ticks (10 seconds).
pub const WORLD_LIGHT_TICK_INTERVAL: u64 = 200;
/// Soul recovery: +1 soul per 2 minutes.
pub const SOUL_REGEN_TICK_INTERVAL: u64 = 2 * 60 * TICKS_PER_SECOND;

/// Whether `tick` is on a 1-second boundary (every 20 ticks).
#[inline]
pub fn is_one_second_tick(tick: u64) -> bool {
    tick % TICKS_PER_SECOND == 0
}

/// Whether `tick` should process the decay buckets (every 5 ticks).
#[inline]
pub fn is_decay_tick(tick: u64) -> bool {
    tick % DECAY_TICK_INTERVAL == 0
}

/// Whether `tick` triggers the periodic auto-save burst.
/// Auto-save NEVER fires on tick 0 (cold-start guard).
#[inline]
pub fn is_autosave_tick(tick: u64) -> bool {
    tick > 0 && tick % AUTOSAVE_TICK_INTERVAL == 0
}

/// Bucket index used by the decay scheduler for a given tick.
/// 4 buckets cycling every DECAY_TICK_INTERVAL — total cycle = 4 * 5 = 20 ticks.
#[inline]
pub fn decay_bucket_for(tick: u64) -> usize {
    ((tick / DECAY_TICK_INTERVAL) % 4) as usize
}

/// Convert a wall-clock millisecond budget into the equivalent number of
/// 50ms server beats (rounded down, with a minimum of 1).
#[inline]
pub fn ms_to_ticks(ms: u64) -> u64 {
    (ms / SERVER_BEAT as u64).max(1)
}

// ════════════════════════════════════════════════════════════════════════════
// GlobalEvent dispatch helpers — interval-aware think + time + period change
// ════════════════════════════════════════════════════════════════════════════

/// Wall-clock now in milliseconds since UNIX_EPOCH.
fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Tibia clock derived from wall-clock seconds (1 real second = 1 tibia minute,
/// matching the broadcast loop above). Returns `(hour, minute)` in 24h form.
fn current_tibia_clock() -> (u8, u8) {
    let now_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let tibia_minutes = (now_secs % 1440) as u16;
    let h = (tibia_minutes / 60) as u8;
    let m = (tibia_minutes % 60) as u8;
    (h, m)
}

/// Map a Tibia hour to a coarse period identifier matching the C++ `LightInfo`
/// transitions: 0=night, 1=morning, 2=day, 3=evening. Used so onPeriodChange
/// fires once per crossing rather than every tick.
fn current_world_period() -> u8 {
    let (h, _) = current_tibia_clock();
    match h {
        0..=4 => 0,   // night
        5..=7 => 1,   // morning (sunrise)
        8..=17 => 2,  // day
        _ => 3,       // evening (sunset / dusk)
    }
}

/// Dispatch GlobalEvent onThink handlers, honoring per-handler `_interval` (ms)
/// and stamping `_last_run_ms` so handlers don't over-fire. Mirrors C++
/// `GlobalEvent::executeEvent` skipping when `now - last_execution < interval`.
fn dispatch_global_think_with_interval(lua: &mlua::Lua) {
    use mlua::prelude::*;

    let by_type: LuaTable = match lua.named_registry_value("__global_events_by_type") {
        Ok(t) => t,
        Err(_) => return,
    };
    let bucket: LuaTable = match by_type.get::<LuaValue>("think") {
        Ok(LuaValue::Table(t)) => t,
        _ => return,
    };

    let now = now_ms();

    // Snapshot — see `execute_global_think_events` for SIGABRT rationale.
    let entries: Vec<(LuaInteger, LuaTable)> = bucket
        .pairs::<LuaInteger, LuaTable>()
        .filter_map(Result::ok)
        .collect();

    for (_idx, event) in entries {
        let interval_ms: u64 = event.get::<LuaValue>("_interval")
            .ok()
            .and_then(|v| match v {
                LuaValue::Integer(n) if n > 0 => Some(n as u64),
                LuaValue::Number(n) if n > 0.0 => Some(n as u64),
                _ => None,
            })
            .unwrap_or(0);

        let last_run: u64 = event
            .get::<LuaValue>("_last_run_ms")
            .ok()
            .and_then(|v| match v {
                LuaValue::Integer(n) => Some(n as u64),
                LuaValue::Number(n) => Some(n as u64),
                _ => None,
            })
            .unwrap_or(0);

        // interval == 0 → fire every think tick (default behavior); otherwise
        // skip until enough wall-clock has elapsed since the last fire.
        if interval_ms > 0 && now.saturating_sub(last_run) < interval_ms {
            continue;
        }

        let _ = event.set("_last_run_ms", now as i64);

        if let Ok(handler) = event.get::<LuaFunction>("_handler") {
            if let Err(e) = handler.call::<()>(()) {
                tracing::error!("GlobalEvent think Lua error: {e:?}");
            }
        }
    }
}

/// Dispatch GlobalEvent onTime handlers when the Tibia clock crosses the
/// configured `_time_str` (HH:MM). Each handler stamps `_last_fire_minute_key`
/// to ensure it fires at most once per day per crossing.
fn dispatch_global_time(lua: &mlua::Lua) {
    use mlua::prelude::*;

    let by_type: LuaTable = match lua.named_registry_value("__global_events_by_type") {
        Ok(t) => t,
        Err(_) => return,
    };
    let bucket: LuaTable = match by_type.get::<LuaValue>("time") {
        Ok(LuaValue::Table(t)) => t,
        _ => return,
    };

    let (cur_h, cur_m) = current_tibia_clock();
    // Use day-boundary minute as the "fired" sentinel so we re-fire next Tibia
    // day automatically. minute_key = day_index * 10000 + hh*100 + mm.
    let now_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let day_index = (now_secs / 86400) as i64;
    let fire_key = day_index * 10000 + (cur_h as i64) * 100 + cur_m as i64;

    // Snapshot — see `execute_global_think_events` for SIGABRT rationale.
    let entries: Vec<(LuaInteger, LuaTable)> = bucket
        .pairs::<LuaInteger, LuaTable>()
        .filter_map(Result::ok)
        .collect();

    for (_idx, event) in entries {
        // Resolve target hh:mm — first from "_time_str" ("HH:MM"), else from
        // "_time_minutes" (minutes-since-midnight legacy form).
        let (target_h, target_m) = if let Ok(s) = event.get::<String>("_time_str") {
            match parse_hhmm(&s) {
                Some(t) => t,
                None => continue,
            }
        } else if let Ok(n) = event.get::<i64>("_time_minutes") {
            if n < 0 || n >= 1440 {
                continue;
            }
            ((n / 60) as u8, (n % 60) as u8)
        } else {
            continue;
        };

        if target_h != cur_h || target_m != cur_m {
            continue;
        }

        let last_key = event
            .get::<LuaValue>("_last_fire_minute_key")
            .ok()
            .and_then(|v| match v {
                LuaValue::Integer(n) => Some(n),
                LuaValue::Number(n) => Some(n as i64),
                _ => None,
            })
            .unwrap_or(-1);

        if last_key == fire_key {
            continue; // already fired this Tibia minute
        }
        let _ = event.set("_last_fire_minute_key", fire_key);

        if let Ok(handler) = event.get::<LuaFunction>("_handler") {
            if let Err(e) = handler.call::<()>(()) {
                tracing::error!("GlobalEvent time Lua error: {e:?}");
            }
        }
    }
}

/// Parse "HH:MM" → (h, m). Returns None on malformed input.
fn parse_hhmm(s: &str) -> Option<(u8, u8)> {
    let mut it = s.split(':');
    let h: u8 = it.next()?.trim().parse().ok()?;
    let m: u8 = it.next()?.trim().parse().ok()?;
    if h >= 24 || m >= 60 {
        return None;
    }
    Some((h, m))
}

/// Dispatch GlobalEvent onPeriodChange handlers when the world period transitions
/// (night/morning/day/evening). The previous period is cached in the registry so
/// we only fire on the actual flip — not every think tick. Mirrors the C++
/// behavior of broadcasting `LightInfo` only when its values change.
fn dispatch_global_period_change(lua: &mlua::Lua) {
    use mlua::prelude::*;

    let by_type: LuaTable = match lua.named_registry_value("__global_events_by_type") {
        Ok(t) => t,
        Err(_) => return,
    };
    let bucket: LuaTable = match by_type.get::<LuaValue>("periodchange") {
        Ok(LuaValue::Table(t)) => t,
        _ => return,
    };

    let cur = current_world_period() as i64;
    let prev: i64 = lua
        .named_registry_value::<LuaValue>("__global_events_last_period")
        .ok()
        .and_then(|v| match v {
            LuaValue::Integer(n) => Some(n),
            LuaValue::Number(n) => Some(n as i64),
            _ => None,
        })
        .unwrap_or(-1);

    if prev == cur {
        return; // no transition — skip dispatch entirely
    }

    let _ = lua.set_named_registry_value("__global_events_last_period", cur);

    // Snapshot — see `execute_global_think_events` for SIGABRT rationale.
    let entries: Vec<(LuaInteger, LuaTable)> = bucket
        .pairs::<LuaInteger, LuaTable>()
        .filter_map(Result::ok)
        .collect();

    for (_idx, event) in entries {
        if let Ok(handler) = event.get::<LuaFunction>("_handler") {
            // Pass current period as the only argument (matches C++
            // `globalevent.onPeriodChange(lightInfo)` shape — a single int).
            if let Err(e) = handler.call::<()>(cur as i64) {
                tracing::error!("GlobalEvent periodchange Lua error: {e:?}");
            }
        }
    }
    // NOTE: onRecord (new server-record dispatch) is event-driven, not tick-
    // driven — the right place to fire it is `register_player` when a new
    // online player count exceeds the previous record. Tracked as a TODO for
    // a future iteration since it requires plumbing through GameWorld state
    // rather than simple tick polling.
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_constants_match_design_doc() {
        // SERVER_BEAT = 50ms means 20 ticks/sec
        assert_eq!(SERVER_BEAT, 50);
        assert_eq!(TICKS_PER_SECOND, 20);
        // 10 min auto-save = 12000 ticks
        assert_eq!(AUTOSAVE_TICK_INTERVAL, 12_000);
        // World light cadence
        assert_eq!(WORLD_LIGHT_TICK_INTERVAL, 200);
        // Soul regen — 2 min = 120s = 2400 ticks
        assert_eq!(SOUL_REGEN_TICK_INTERVAL, 2_400);
    }

    #[test]
    fn test_is_one_second_tick() {
        assert!(is_one_second_tick(0));
        assert!(is_one_second_tick(20));
        assert!(is_one_second_tick(40));
        assert!(!is_one_second_tick(1));
        assert!(!is_one_second_tick(19));
        assert!(!is_one_second_tick(21));
    }

    #[test]
    fn test_is_decay_tick_every_five() {
        assert!(is_decay_tick(0));
        assert!(is_decay_tick(5));
        assert!(is_decay_tick(10));
        assert!(!is_decay_tick(1));
        assert!(!is_decay_tick(4));
        assert!(!is_decay_tick(6));
    }

    #[test]
    fn test_is_autosave_tick_skips_zero() {
        // Cold-start: must NOT autosave at tick 0 (otherwise server-up triggers
        // a useless save before any state change).
        assert!(!is_autosave_tick(0));
        assert!(is_autosave_tick(AUTOSAVE_TICK_INTERVAL));
        assert!(is_autosave_tick(2 * AUTOSAVE_TICK_INTERVAL));
        assert!(!is_autosave_tick(AUTOSAVE_TICK_INTERVAL - 1));
        assert!(!is_autosave_tick(AUTOSAVE_TICK_INTERVAL + 1));
    }

    #[test]
    fn test_decay_bucket_cycle_4_buckets() {
        // Buckets advance every DECAY_TICK_INTERVAL ticks, wrapping mod 4.
        assert_eq!(decay_bucket_for(0), 0);
        assert_eq!(decay_bucket_for(5), 1);
        assert_eq!(decay_bucket_for(10), 2);
        assert_eq!(decay_bucket_for(15), 3);
        assert_eq!(decay_bucket_for(20), 0); // wrapped
        assert_eq!(decay_bucket_for(40), 0);
    }

    #[test]
    fn test_ms_to_ticks_basic_conversion() {
        assert_eq!(ms_to_ticks(0), 1); // floor of 0 with .max(1)
        assert_eq!(ms_to_ticks(50), 1);
        assert_eq!(ms_to_ticks(100), 2);
        assert_eq!(ms_to_ticks(1_000), 20);
        assert_eq!(ms_to_ticks(60_000), 1200);
    }

    #[test]
    fn test_ms_to_ticks_floors_below_beat() {
        // Anything below SERVER_BEAT rounds down but is clamped to >= 1
        assert_eq!(ms_to_ticks(1), 1);
        assert_eq!(ms_to_ticks(49), 1);
    }
}
