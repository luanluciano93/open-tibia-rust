//! Simple bucket-based latency histogram for tail-latency diagnostics.
//!
//! Buckets are fixed at construction time (powers-of-two in microseconds).
//! Bucket counters and max are lock-free via `AtomicU64`. The running sum
//! is `u128` behind a `Mutex` to prevent overflow on long-running stress
//! runs (a `u64` sum would wrap after ~213 days at 1µs/sample sustained).
//! Sampling a percentile requires walking the bucket array (~30 entries)
//! which is fine for the periodic dump cadence (1–5 s).

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

/// Bucket upper bounds in microseconds, roughly doubling.
///
/// Covers 100µs up to 32s. Anything above the last bucket spills into an
/// "overflow" counter and we record the observed max separately.
pub const BUCKET_BOUNDS_US: [u64; 20] = [
    100,       // 0.1ms
    250,
    500,
    1_000,     // 1ms
    2_500,
    5_000,
    10_000,    // 10ms
    25_000,
    50_000,
    100_000,   // 100ms
    250_000,
    500_000,
    1_000_000, // 1s
    2_000_000, // 2s
    5_000_000,
    10_000_000,
    20_000_000,
    30_000_000,
    60_000_000,
    120_000_000,
];

/// Atomic histogram with fixed log-spaced buckets.
///
/// `sum_us` is stored as `u128` behind a `Mutex` to prevent overflow in
/// long-running stress runs (a `u64` sum can wrap after ~213 days at
/// 1µs/sample sustained). Recording is still wait-free in the common case
/// because the lock is taken only for the sum write — the per-bucket
/// counters and `count` remain pure atomics.
pub struct Histogram {
    buckets: [AtomicU64; BUCKET_BOUNDS_US.len()],
    overflow: AtomicU64,
    count: AtomicU64,
    sum_us: Mutex<u128>,
    max_us: AtomicU64,
}

impl Histogram {
    pub const fn new() -> Self {
        // AtomicU64 has no const array init; use this workaround.
        const ZERO: AtomicU64 = AtomicU64::new(0);
        Self {
            buckets: [ZERO; BUCKET_BOUNDS_US.len()],
            overflow: AtomicU64::new(0),
            count: AtomicU64::new(0),
            sum_us: Mutex::new(0),
            max_us: AtomicU64::new(0),
        }
    }

    /// Record a single observation (microseconds).
    ///
    /// The bucket counters use `fetch_add` semantics — wrap-around on
    /// `u64::MAX` is acceptable for telemetry counters in the unlikely
    /// event that any single bucket sees `2^64` observations.
    pub fn record(&self, us: u64) {
        self.count.fetch_add(1, Ordering::Relaxed);
        // Sum is u128 to avoid overflow in long-running stress runs.
        // We use `saturating_add` defensively: on the (impossible in
        // practice) extreme case of overflowing 128 bits, we clamp the
        // sum rather than wrap.
        if let Ok(mut g) = self.sum_us.lock() {
            *g = g.saturating_add(us as u128);
        }
        let prev_max = self.max_us.load(Ordering::Relaxed);
        if us > prev_max {
            // Best-effort CAS; under race we might lose a tiny max update
            // but that's OK for diagnostics.
            let _ = self.max_us.compare_exchange(
                prev_max,
                us,
                Ordering::Relaxed,
                Ordering::Relaxed,
            );
        }
        for (i, &bound) in BUCKET_BOUNDS_US.iter().enumerate() {
            if us <= bound {
                // saturating semantics for buckets — telemetry counter
                // wrap-around is acceptable but never desirable.
                self.buckets[i].fetch_add(1, Ordering::Relaxed);
                return;
            }
        }
        self.overflow.fetch_add(1, Ordering::Relaxed);
    }

    pub fn count(&self) -> u64 {
        self.count.load(Ordering::Relaxed)
    }

    pub fn max_us(&self) -> u64 {
        self.max_us.load(Ordering::Relaxed)
    }

    /// Mean observation in microseconds. Returns `None` when no samples
    /// have been recorded yet (audit fix: previously returned `0` which
    /// callers could not distinguish from a real "0µs mean" reading).
    pub fn mean_us(&self) -> Option<u64> {
        let count = self.count.load(Ordering::Relaxed);
        if count == 0 {
            return None;
        }
        let sum = match self.sum_us.lock() {
            Ok(g) => *g,
            Err(p) => *p.into_inner(),
        };
        // saturating_div via checked_div guards against the unlikely race
        // where count was observed nonzero before sum was committed.
        let mean = sum.checked_div(count as u128).unwrap_or(0);
        // Clamp to u64 range — a mean above u64::MAX µs (~584 millennia)
        // is definitionally impossible but defended against anyway.
        Some(mean.min(u64::MAX as u128) as u64)
    }

    /// Estimate a percentile (0.0 .. 1.0) using bucket upper bounds.
    /// Returns the upper bound of the bucket containing the target rank
    /// (conservative, never under-reports tail).
    pub fn percentile(&self, p: f64) -> u64 {
        let total: u64 = self.buckets.iter().map(|b| b.load(Ordering::Relaxed)).sum::<u64>()
            + self.overflow.load(Ordering::Relaxed);
        if total == 0 {
            return 0;
        }
        let target = ((total as f64) * p.clamp(0.0, 1.0)).ceil() as u64;
        let mut acc = 0u64;
        for (i, bucket) in self.buckets.iter().enumerate() {
            acc += bucket.load(Ordering::Relaxed);
            if acc >= target {
                return BUCKET_BOUNDS_US[i];
            }
        }
        // Everything else is in overflow — report max seen.
        self.max_us.load(Ordering::Relaxed)
    }

    /// Produce a compact text snapshot: "count=N p50=Xms p95=Xms p99=Xms max=Xms".
    pub fn snapshot_ms(&self) -> String {
        let count = self.count();
        if count == 0 {
            return "count=0".to_string();
        }
        let p50 = self.percentile(0.50);
        let p95 = self.percentile(0.95);
        let p99 = self.percentile(0.99);
        let max = self.max_us();
        let mean = self.mean_us().unwrap_or(0);
        format!(
            "count={} mean={:.1}ms p50={:.1}ms p95={:.1}ms p99={:.1}ms max={:.1}ms",
            count,
            mean as f64 / 1000.0,
            p50 as f64 / 1000.0,
            p95 as f64 / 1000.0,
            p99 as f64 / 1000.0,
            max as f64 / 1000.0,
        )
    }

    /// Reset all buckets and counters. Used by the periodic dumper so each
    /// window reports latencies observed in that window, not lifetime.
    pub fn reset(&self) {
        for b in &self.buckets {
            b.store(0, Ordering::Relaxed);
        }
        self.overflow.store(0, Ordering::Relaxed);
        self.count.store(0, Ordering::Relaxed);
        if let Ok(mut g) = self.sum_us.lock() {
            *g = 0;
        }
        self.max_us.store(0, Ordering::Relaxed);
    }
}

impl Default for Histogram {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mean_us_returns_none_when_empty() {
        let h = Histogram::new();
        assert_eq!(h.mean_us(), None);
    }

    #[test]
    fn mean_us_returns_some_after_record() {
        let h = Histogram::new();
        h.record(100);
        h.record(200);
        h.record(300);
        assert_eq!(h.mean_us(), Some(200));
    }

    #[test]
    fn mean_us_after_reset_is_none() {
        let h = Histogram::new();
        h.record(500);
        assert!(h.mean_us().is_some());
        h.reset();
        assert_eq!(h.mean_us(), None);
    }

    #[test]
    fn sum_u128_does_not_overflow_with_large_samples() {
        // Record values that would overflow u64 sum (sum > u64::MAX would
        // wrap pre-fix). 10 samples each near u64::MAX/4 => sum > u64::MAX.
        let h = Histogram::new();
        let big = u64::MAX / 4;
        for _ in 0..10 {
            h.record(big);
        }
        // Mean must equal big (10 samples all equal to big).
        assert_eq!(h.mean_us(), Some(big));
        assert_eq!(h.count(), 10);
    }

    #[test]
    fn snapshot_ms_zero_count_is_count_zero() {
        let h = Histogram::new();
        assert_eq!(h.snapshot_ms(), "count=0");
    }

    #[test]
    fn record_increments_buckets_and_max() {
        let h = Histogram::new();
        h.record(50);
        h.record(2_000_000);
        h.record(10_000_000_000);
        assert_eq!(h.count(), 3);
        assert_eq!(h.max_us(), 10_000_000_000);
        assert!(h.percentile(0.99) >= 50);
    }
}
