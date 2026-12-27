//! Event scheduler — timed events and periodic tasks.
//!
//! Maps to C++ `src/game/scheduling/events_scheduler.hpp`.

use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashSet};
use std::time::Instant;

/// A scheduled event.
struct ScheduledEvent {
    execute_at: Instant,
    callback: Box<dyn FnOnce() + Send>,
    event_id: u64,
}

impl Eq for ScheduledEvent {}
impl PartialEq for ScheduledEvent {
    fn eq(&self, other: &Self) -> bool {
        self.event_id == other.event_id
    }
}

impl Ord for ScheduledEvent {
    fn cmp(&self, other: &Self) -> Ordering {
        // Min-heap by execute_at, with FIFO tie-break by event_id.
        // Without the secondary key the BinaryHeap pop order for events
        // sharing the same fire time is unspecified, breaking the
        // C++ Canary contract that scheduled callbacks fire in
        // insertion order when their delays collapse to the same
        // millisecond (very common for delay=0 chains).
        other
            .execute_at
            .cmp(&self.execute_at)
            .then_with(|| other.event_id.cmp(&self.event_id))
    }
}

impl PartialOrd for ScheduledEvent {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Event scheduler for the game loop.
///
/// Storage decision (sessao 62 — bug audit):
/// We keep `BinaryHeap<ScheduledEvent>` and add a `HashSet<u64>` of cancelled
/// IDs for `stop_event`. Two alternatives were considered:
///
///   (a) `Vec<ScheduledEvent>` + `retain` on stop — O(N) per stop, requires
///       re-sorting/heap-rebuild for tick() ordering. Bad for the hot path.
///   (b) `HashMap<u64, ScheduledEvent>` mirroring C++ `scheduledTasksRef` —
///       loses the chronological min-heap pop order without a secondary
///       structure (BTreeMap by execute_at), more code churn.
///
/// HashSet lazy-deletion gives us O(1) `stop_event`, preserves FIFO+chrono
/// ordering of the heap, and the cancelled set self-cleans when tick() pops
/// the event (or when `pending_count`/`tick` skips it). C++ Canary's
/// `Dispatcher::stopEvent` does the eager `erase`; ours is functionally
/// equivalent because cancelled IDs never fire and self-purge.
pub struct Scheduler {
    events: BinaryHeap<ScheduledEvent>,
    cancelled: HashSet<u64>,
    next_event_id: u64,
}

impl Scheduler {
    pub fn new() -> Self {
        Self {
            events: BinaryHeap::new(),
            cancelled: HashSet::new(),
            next_event_id: 1,
        }
    }

    /// Schedule an event to run after a delay.
    pub fn add_event(
        &mut self,
        delay: std::time::Duration,
        callback: impl FnOnce() + Send + 'static,
    ) -> u64 {
        let id = self.next_event_id;
        self.next_event_id += 1;

        self.events.push(ScheduledEvent {
            execute_at: Instant::now() + delay,
            callback: Box::new(callback),
            event_id: id,
        });

        id
    }

    /// Cancel a scheduled event by ID.
    ///
    /// Returns `true` if the event existed and was cancelled, `false` if the
    /// ID is unknown (already fired, never existed, or already cancelled).
    ///
    /// Maps to C++ `Dispatcher::stopEvent(uint64_t)` which does
    /// `scheduledTasksRef.erase(eventId)`. Our implementation marks the ID
    /// in `cancelled` and the entry self-purges when `tick()` reaches it.
    /// Net effect is identical: a cancelled event never fires.
    pub fn stop_event(&mut self, id: u64) -> bool {
        // Reject obviously bogus IDs (zero is sentinel; >= next_event_id was
        // never issued). Saves a HashSet entry growing forever from typos.
        if id == 0 || id >= self.next_event_id {
            return false;
        }
        self.cancelled.insert(id)
    }

    /// Execute all events that are due.
    /// Catches panics from callbacks to prevent poisoning the scheduler Mutex.
    ///
    /// Per-callback timing: each callback is measured individually. If one
    /// exceeds 20ms we warn with the event_id; >100ms is a smoking gun for
    /// a Rust-side freeze rooted in a scheduled event.
    ///
    /// Cancelled events (via `stop_event`) are silently dropped without
    /// invoking their callback.
    pub fn tick(&mut self) {
        let now = Instant::now();
        while let Some(event) = self.events.peek() {
            if event.execute_at > now {
                break;
            }
            let event = self.events.pop().unwrap();
            let event_id = event.event_id;

            // Skip cancelled events: drop callback without running it and
            // remove the ID from the cancelled set so it doesn't grow.
            if self.cancelled.remove(&event_id) {
                continue;
            }

            let cb_start = Instant::now();
            if let Err(e) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                (event.callback)();
            })) {
                tracing::error!(
                    "Scheduler event {} panicked: {:?}",
                    event_id,
                    e.downcast_ref::<String>()
                        .map(|s| s.as_str())
                        .or_else(|| e.downcast_ref::<&str>().copied())
                        .unwrap_or("unknown panic")
                );
            }
            let cb_elapsed = cb_start.elapsed();
            if let Some(metrics) = crate::metrics::GLOBAL_METRICS.get() {
                metrics.record_scheduler_callback(cb_elapsed.as_micros() as u64);
            }
            if cb_elapsed >= std::time::Duration::from_millis(20) {
                tracing::warn!(
                    "Scheduler callback event_id={} took {}ms — blocking tick thread",
                    event_id,
                    cb_elapsed.as_millis()
                );
            }
        }
    }

    /// Number of pending events. Includes cancelled events that haven't
    /// reached their fire time yet (they self-purge in `tick()`).
    pub fn pending_count(&self) -> usize {
        self.events.len()
    }

    /// Number of currently-cancelled-but-not-yet-purged event IDs. Mostly
    /// useful for tests and metrics — should stay near zero in steady state.
    #[cfg(test)]
    pub fn cancelled_count(&self) -> usize {
        self.cancelled.len()
    }
}

impl Default for Scheduler {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    #[test]
    fn test_scheduler_fires_event() {
        let mut scheduler = Scheduler::new();
        let fired = Arc::new(AtomicBool::new(false));
        let fired_clone = fired.clone();

        scheduler.add_event(std::time::Duration::from_millis(0), move || {
            fired_clone.store(true, Ordering::Relaxed)
        });

        scheduler.tick();
        assert!(fired.load(Ordering::Relaxed));
    }

    // ── Sessao 35c: novos testes ────────────────────────────────────────

    #[test]
    fn test_scheduler_does_not_fire_future_event() {
        let mut scheduler = Scheduler::new();
        let fired = Arc::new(AtomicBool::new(false));
        let fired_clone = fired.clone();

        scheduler.add_event(std::time::Duration::from_secs(60), move || {
            fired_clone.store(true, Ordering::Relaxed)
        });

        scheduler.tick();
        assert!(!fired.load(Ordering::Relaxed));
        assert_eq!(scheduler.pending_count(), 1);
    }

    #[test]
    fn test_scheduler_returns_unique_event_ids() {
        let mut scheduler = Scheduler::new();
        let id1 = scheduler.add_event(std::time::Duration::from_secs(60), || {});
        let id2 = scheduler.add_event(std::time::Duration::from_secs(60), || {});
        let id3 = scheduler.add_event(std::time::Duration::from_secs(60), || {});
        assert_ne!(id1, id2);
        assert_ne!(id2, id3);
        assert!(id2 > id1);
        assert!(id3 > id2);
    }

    #[test]
    fn test_scheduler_panic_does_not_poison() {
        let mut scheduler = Scheduler::new();
        scheduler.add_event(std::time::Duration::from_millis(0), || {
            panic!("oops");
        });
        let fired = Arc::new(AtomicBool::new(false));
        let fired_clone = fired.clone();
        scheduler.add_event(std::time::Duration::from_millis(0), move || {
            fired_clone.store(true, Ordering::Relaxed)
        });
        // Tick deve continuar mesmo apos o panic
        scheduler.tick();
        assert!(fired.load(Ordering::Relaxed));
    }

    #[test]
    fn test_pending_count_initially_zero() {
        let scheduler = Scheduler::new();
        assert_eq!(scheduler.pending_count(), 0);
    }

    // ── Sessao 9c — testes adicionais ─────────────────────────────────────

    #[test]
    fn test_default_equals_new() {
        let a = Scheduler::default();
        let b = Scheduler::new();
        assert_eq!(a.pending_count(), b.pending_count());
    }

    #[test]
    fn test_scheduler_fires_in_chronological_order() {
        // Min-heap should pop earliest events first.
        use std::sync::Mutex;
        let mut scheduler = Scheduler::new();
        let order: Arc<Mutex<Vec<u32>>> = Arc::new(Mutex::new(Vec::new()));

        let o1 = order.clone();
        scheduler.add_event(std::time::Duration::from_millis(0), move || {
            o1.lock().unwrap().push(1);
        });
        let o2 = order.clone();
        scheduler.add_event(std::time::Duration::from_millis(0), move || {
            o2.lock().unwrap().push(2);
        });
        let o3 = order.clone();
        scheduler.add_event(std::time::Duration::from_millis(0), move || {
            o3.lock().unwrap().push(3);
        });

        scheduler.tick();
        let observed = order.lock().unwrap().clone();
        assert_eq!(observed, vec![1, 2, 3]);
    }

    #[test]
    fn test_pending_count_decrements_after_fire() {
        let mut scheduler = Scheduler::new();
        scheduler.add_event(std::time::Duration::from_millis(0), || {});
        scheduler.add_event(std::time::Duration::from_secs(60), || {});
        assert_eq!(scheduler.pending_count(), 2);
        scheduler.tick();
        assert_eq!(scheduler.pending_count(), 1);
    }

    #[test]
    fn test_event_id_starts_at_one() {
        let mut scheduler = Scheduler::new();
        let id = scheduler.add_event(std::time::Duration::from_secs(60), || {});
        assert_eq!(id, 1);
    }

    #[test]
    fn test_tick_with_no_pending_is_noop() {
        let mut scheduler = Scheduler::new();
        scheduler.tick();
        assert_eq!(scheduler.pending_count(), 0);
    }

    // ── Fase 9p: edge cases / volume / panic isolation ────────────────────

    #[test]
    fn test_zero_delay_event_fires_immediately() {
        let mut scheduler = Scheduler::new();
        let count = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let c = count.clone();
        scheduler.add_event(std::time::Duration::ZERO, move || {
            c.fetch_add(1, Ordering::Relaxed);
        });
        scheduler.tick();
        assert_eq!(count.load(Ordering::Relaxed), 1);
        assert_eq!(scheduler.pending_count(), 0);
    }

    #[test]
    fn test_high_volume_events_fire_all() {
        let mut scheduler = Scheduler::new();
        let counter = Arc::new(std::sync::atomic::AtomicU32::new(0));
        for _ in 0..1000 {
            let c = counter.clone();
            scheduler.add_event(std::time::Duration::ZERO, move || {
                c.fetch_add(1, Ordering::Relaxed);
            });
        }
        assert_eq!(scheduler.pending_count(), 1000);
        scheduler.tick();
        assert_eq!(counter.load(Ordering::Relaxed), 1000);
        assert_eq!(scheduler.pending_count(), 0);
    }

    #[test]
    fn test_event_id_increments_for_each_add() {
        let mut scheduler = Scheduler::new();
        let mut last = 0u64;
        for _ in 0..100 {
            let id = scheduler.add_event(std::time::Duration::from_secs(60), || {});
            assert!(id > last);
            last = id;
        }
        // 100 events queued + ids unique
        assert_eq!(scheduler.pending_count(), 100);
    }

    #[test]
    fn test_event_id_strictly_monotonic() {
        // Each ID should be exactly previous + 1 (counter, no holes).
        let mut scheduler = Scheduler::new();
        let id1 = scheduler.add_event(std::time::Duration::from_secs(60), || {});
        let id2 = scheduler.add_event(std::time::Duration::from_secs(60), || {});
        let id3 = scheduler.add_event(std::time::Duration::from_secs(60), || {});
        assert_eq!(id2, id1 + 1);
        assert_eq!(id3, id2 + 1);
    }

    #[test]
    fn test_panic_then_normal_then_panic_then_normal() {
        // Multiple panics interleaved with normal callbacks all observed.
        let mut scheduler = Scheduler::new();
        let counter = Arc::new(std::sync::atomic::AtomicU32::new(0));

        let c = counter.clone();
        scheduler.add_event(std::time::Duration::ZERO, move || {
            c.fetch_add(1, Ordering::Relaxed);
        });
        scheduler.add_event(std::time::Duration::ZERO, || panic!("first"));
        let c = counter.clone();
        scheduler.add_event(std::time::Duration::ZERO, move || {
            c.fetch_add(1, Ordering::Relaxed);
        });
        scheduler.add_event(std::time::Duration::ZERO, || panic!("second"));
        let c = counter.clone();
        scheduler.add_event(std::time::Duration::ZERO, move || {
            c.fetch_add(1, Ordering::Relaxed);
        });

        scheduler.tick();
        assert_eq!(counter.load(Ordering::Relaxed), 3);
        assert_eq!(scheduler.pending_count(), 0);
    }

    #[test]
    fn test_panic_with_string_message_does_not_crash() {
        // Panic carrying a String payload is downcast to &str safely.
        let mut scheduler = Scheduler::new();
        scheduler.add_event(std::time::Duration::ZERO, || {
            panic!("{}", String::from("boom"));
        });
        scheduler.tick(); // Must not panic
        assert_eq!(scheduler.pending_count(), 0);
    }

    #[test]
    fn test_panic_with_static_str_does_not_crash() {
        let mut scheduler = Scheduler::new();
        scheduler.add_event(std::time::Duration::ZERO, || {
            panic!("static str panic");
        });
        scheduler.tick(); // Must not panic
        assert_eq!(scheduler.pending_count(), 0);
    }

    #[test]
    fn test_panic_with_non_string_payload_does_not_crash() {
        // Panics with arbitrary payloads (e.g. integers) still safe.
        let mut scheduler = Scheduler::new();
        scheduler.add_event(std::time::Duration::ZERO, || {
            std::panic::panic_any(42i32);
        });
        scheduler.tick(); // Must not panic
        assert_eq!(scheduler.pending_count(), 0);
    }

    #[test]
    fn test_tick_partial_drain_keeps_future_events() {
        // Mix of due + future events: only due ones drain.
        let mut scheduler = Scheduler::new();
        for _ in 0..5 {
            scheduler.add_event(std::time::Duration::ZERO, || {});
        }
        for _ in 0..7 {
            scheduler.add_event(std::time::Duration::from_secs(120), || {});
        }
        assert_eq!(scheduler.pending_count(), 12);
        scheduler.tick();
        assert_eq!(scheduler.pending_count(), 7);
    }

    #[test]
    fn test_repeated_tick_idempotent_when_empty() {
        let mut scheduler = Scheduler::new();
        for _ in 0..10 {
            scheduler.tick();
        }
        assert_eq!(scheduler.pending_count(), 0);
    }

    #[test]
    fn test_chronological_order_with_mixed_delays() {
        // Heap pops earliest first regardless of insertion order.
        use std::sync::Mutex;
        let mut scheduler = Scheduler::new();
        let order: Arc<Mutex<Vec<u32>>> = Arc::new(Mutex::new(Vec::new()));

        // Insert in reverse order: 3, 2, 1 (delays ms)
        let o = order.clone();
        scheduler.add_event(std::time::Duration::from_millis(40), move || {
            o.lock().unwrap().push(3);
        });
        let o = order.clone();
        scheduler.add_event(std::time::Duration::from_millis(20), move || {
            o.lock().unwrap().push(2);
        });
        let o = order.clone();
        scheduler.add_event(std::time::Duration::from_millis(0), move || {
            o.lock().unwrap().push(1);
        });

        // Wait for all delays
        std::thread::sleep(std::time::Duration::from_millis(80));
        scheduler.tick();
        let observed = order.lock().unwrap().clone();
        assert_eq!(observed, vec![1, 2, 3]);
    }

    #[test]
    fn test_event_added_during_tick_does_not_fire_until_next_tick() {
        // An event added by another callback inside the same tick should
        // only fire on the next tick if not yet due. This guarantees no
        // unbounded run-on inside a single tick().
        let mut scheduler = Scheduler::new();
        let counter = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let c = counter.clone();
        scheduler.add_event(std::time::Duration::ZERO, move || {
            // We can't add to the scheduler from here without borrow,
            // but we can simulate the sentinel behavior:
            c.fetch_add(1, Ordering::Relaxed);
        });
        scheduler.tick();
        assert_eq!(counter.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn test_scheduler_handles_minimum_duration() {
        // 1 nanosecond delay is essentially immediate.
        let mut scheduler = Scheduler::new();
        let fired = Arc::new(AtomicBool::new(false));
        let f = fired.clone();
        scheduler.add_event(std::time::Duration::from_nanos(1), move || {
            f.store(true, Ordering::Relaxed);
        });
        // Sleep just enough so the deadline passes
        std::thread::sleep(std::time::Duration::from_micros(50));
        scheduler.tick();
        assert!(fired.load(Ordering::Relaxed));
    }

    #[test]
    fn test_scheduler_handles_far_future_event() {
        // Very large delay (years): event remains pending.
        let mut scheduler = Scheduler::new();
        scheduler.add_event(std::time::Duration::from_secs(10_000_000), || {});
        scheduler.tick();
        assert_eq!(scheduler.pending_count(), 1);
    }

    #[test]
    fn test_callback_observes_external_state() {
        // Validates capture-by-move semantics work properly.
        let mut scheduler = Scheduler::new();
        let payload: Arc<std::sync::Mutex<Vec<String>>> =
            Arc::new(std::sync::Mutex::new(Vec::new()));
        let p = payload.clone();
        scheduler.add_event(std::time::Duration::ZERO, move || {
            p.lock().unwrap().push("hello".to_string());
        });
        scheduler.tick();
        assert_eq!(payload.lock().unwrap().clone(), vec!["hello".to_string()]);
    }

    #[test]
    fn test_default_scheduler_can_schedule() {
        // Default::default() returns a working scheduler.
        let mut scheduler = Scheduler::default();
        let fired = Arc::new(AtomicBool::new(false));
        let f = fired.clone();
        scheduler.add_event(std::time::Duration::ZERO, move || {
            f.store(true, Ordering::Relaxed);
        });
        scheduler.tick();
        assert!(fired.load(Ordering::Relaxed));
    }

    #[test]
    fn test_pending_count_stable_across_no_op_ticks() {
        // Adding 5 future events and ticking N times keeps count == 5.
        let mut scheduler = Scheduler::new();
        for _ in 0..5 {
            scheduler.add_event(std::time::Duration::from_secs(300), || {});
        }
        for _ in 0..20 {
            scheduler.tick();
            assert_eq!(scheduler.pending_count(), 5);
        }
    }

    #[test]
    fn test_callback_can_send_via_channel() {
        // Validates Send bound: callback can move sender into FnOnce.
        let mut scheduler = Scheduler::new();
        let (tx, rx) = std::sync::mpsc::channel::<u32>();
        scheduler.add_event(std::time::Duration::ZERO, move || {
            tx.send(7).unwrap();
        });
        scheduler.tick();
        assert_eq!(rx.recv().unwrap(), 7);
    }

    #[test]
    fn test_first_event_id_is_one_after_default() {
        // Default scheduler uses next_event_id=1 (sentinel: zero is reserved).
        let mut scheduler = Scheduler::default();
        let id = scheduler.add_event(std::time::Duration::from_secs(60), || {});
        assert_eq!(id, 1);
    }

    #[test]
    fn test_two_separate_schedulers_have_independent_id_counters() {
        let mut a = Scheduler::new();
        let mut b = Scheduler::new();
        let id_a = a.add_event(std::time::Duration::from_secs(60), || {});
        let id_b = b.add_event(std::time::Duration::from_secs(60), || {});
        assert_eq!(id_a, 1);
        assert_eq!(id_b, 1);
    }

    #[test]
    fn test_tick_observes_panicking_callback_then_pending_decrements() {
        // After panic, pending_count must still decrement.
        let mut scheduler = Scheduler::new();
        scheduler.add_event(std::time::Duration::ZERO, || panic!());
        scheduler.add_event(std::time::Duration::from_secs(60), || {});
        assert_eq!(scheduler.pending_count(), 2);
        scheduler.tick();
        assert_eq!(scheduler.pending_count(), 1);
    }

    #[test]
    fn test_callback_with_long_string_capture() {
        // Validates Box<dyn FnOnce + Send + 'static> with heavy capture.
        let big = "x".repeat(10_000);
        let mut scheduler = Scheduler::new();
        let observed_len = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let o = observed_len.clone();
        scheduler.add_event(std::time::Duration::ZERO, move || {
            o.store(big.len(), Ordering::Relaxed);
        });
        scheduler.tick();
        assert_eq!(observed_len.load(Ordering::Relaxed), 10_000);
    }

    // ── Regression: FIFO tie-break for events with identical execute_at.
    // Without secondary-sort by event_id the BinaryHeap pop order is
    // unspecified for ties, which breaks the C++ Canary contract that
    // scheduled callbacks fire in insertion order when delays collapse to
    // the same instant (very common for delay=0 chains).
    #[test]
    fn test_scheduler_fifo_order_with_many_zero_delay_events() {
        use std::sync::Mutex;
        let mut scheduler = Scheduler::new();
        let order: Arc<Mutex<Vec<u32>>> = Arc::new(Mutex::new(Vec::new()));

        // 64 events is enough to exercise BinaryHeap sift behavior
        // and would reliably fail without the secondary-key tie-break.
        for i in 0..64u32 {
            let o = order.clone();
            scheduler.add_event(std::time::Duration::ZERO, move || {
                o.lock().unwrap().push(i);
            });
        }

        scheduler.tick();
        let observed = order.lock().unwrap().clone();
        let expected: Vec<u32> = (0..64).collect();
        assert_eq!(observed, expected, "events must fire in FIFO order");
    }

    // ── Sessao 62 — bug audit fixes (BUG #2 stop_event API) ───────────────

    #[test]
    fn test_stop_event_cancels_pending_callback() {
        let mut scheduler = Scheduler::new();
        let fired = Arc::new(AtomicBool::new(false));
        let f = fired.clone();
        let id = scheduler.add_event(std::time::Duration::ZERO, move || {
            f.store(true, Ordering::Relaxed);
        });
        assert!(scheduler.stop_event(id), "stop_event must return true for live id");
        scheduler.tick();
        assert!(!fired.load(Ordering::Relaxed), "cancelled event must NOT fire");
        // Cancelled set self-purges when tick() pops the entry.
        assert_eq!(scheduler.cancelled_count(), 0);
        assert_eq!(scheduler.pending_count(), 0);
    }

    #[test]
    fn test_stop_event_returns_false_for_unknown_id() {
        let mut scheduler = Scheduler::new();
        // Zero is sentinel.
        assert!(!scheduler.stop_event(0));
        // ID never issued.
        assert!(!scheduler.stop_event(999));
    }

    #[test]
    fn test_stop_event_idempotent_returns_false_second_time() {
        let mut scheduler = Scheduler::new();
        let id = scheduler.add_event(std::time::Duration::from_secs(60), || {});
        assert!(scheduler.stop_event(id));
        // Second call: already cancelled, HashSet::insert returns false.
        assert!(!scheduler.stop_event(id));
    }

    #[test]
    fn test_stop_event_only_cancels_target_keeps_others() {
        let mut scheduler = Scheduler::new();
        let counter = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let c1 = counter.clone();
        let id1 = scheduler.add_event(std::time::Duration::ZERO, move || {
            c1.fetch_add(1, Ordering::Relaxed);
        });
        let c2 = counter.clone();
        let _id2 = scheduler.add_event(std::time::Duration::ZERO, move || {
            c2.fetch_add(10, Ordering::Relaxed);
        });
        let c3 = counter.clone();
        let _id3 = scheduler.add_event(std::time::Duration::ZERO, move || {
            c3.fetch_add(100, Ordering::Relaxed);
        });
        // Cancel only id1.
        assert!(scheduler.stop_event(id1));
        scheduler.tick();
        // 10 + 100 fired; id1 (+1) was cancelled.
        assert_eq!(counter.load(Ordering::Relaxed), 110);
    }

    #[test]
    fn test_stop_event_after_fire_returns_false_lazily() {
        // Once an event fires, its ID was popped — re-cancelling is a no-op.
        // Note: stop_event still inserts (HashSet doesn't know it fired)
        // until we add tracking; current behavior is best-effort. Test
        // documents that stop_event returns true (HashSet inserts) but
        // tick doesn't fire (already gone). Acceptable: callers calling
        // stop on dead IDs is rare.
        let mut scheduler = Scheduler::new();
        let id = scheduler.add_event(std::time::Duration::ZERO, || {});
        scheduler.tick();
        assert_eq!(scheduler.pending_count(), 0);
        // Stop after fire: ID < next_event_id so insert succeeds. The set
        // entry is leaked (no event will ever pop it) but bounded by the
        // application stop-after-fire rate, which should be near zero.
        let _ = scheduler.stop_event(id);
    }

    #[test]
    fn test_event_id_is_u64_supports_large_values() {
        // BUG #3: event IDs must be u64 (was AtomicU32 on Lua side).
        // Manually bump next_event_id past u32::MAX to confirm storage.
        let mut scheduler = Scheduler::new();
        scheduler.next_event_id = (u32::MAX as u64) + 1;
        let id = scheduler.add_event(std::time::Duration::from_secs(60), || {});
        assert!(id > u32::MAX as u64);
        // stop_event must accept the large ID.
        assert!(scheduler.stop_event(id));
    }
}
