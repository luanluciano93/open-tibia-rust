# Stress Test Report

## Configuration

| Parameter | Value |
|-----------|-------|
| Bots | 100 |
| Duration | 60 s |
| Ramp-up | 15 s |
| Ramp-down | 15 s |
| Host:Port | 127.0.0.1:7173 |
| Login URL | http://127.0.0.1:8765/ |
| Account prefix | `stress_bot_` |

## Summary

| Metric | Value |
|--------|-------|
| Wall time | 78.1 s |
| Bots spawned | 100 |
| Bots connected | 100 |
| Bots completed (clean) | 100 |
| Bots failed | 0 |
| Total actions | 3477 |
| Actions / sec | 44.5 |
| Total packets | 51037 |
| Total bytes | 1803139 |
| Avg latency | 264.1 ms |
| p50 latency | 182 ms |
| p95 latency | 755 ms |
| p99 latency | 1499 ms |
| Max latency | 1932 ms |

## Red Flags

- [WARN] p99 latency > 1s (1499 ms)
- [WARN] p95 latency > 500ms (755 ms)

## Errors

| Kind | Count |
|------|-------|
| timeout | 107 |

## Actions by kind

| Action | Count |
|--------|-------|
| fight_mode | 194 |
| look_around | 367 |
| request_channels | 183 |
| say | 702 |
| stop_auto_walk | 182 |
| turn | 376 |
| walk | 1473 |

## Timeline (samples: 80)

| t (s) | connected | completed | failed | actions/s | packets/s | avg lat (ms) |
|-------|-----------|-----------|--------|-----------|-----------|--------------|
| 0.0 | 0 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 1.0 | 7 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 2.0 | 13 | 0 | 0 | 1.0 | 0.0 | 0.0 |
| 3.0 | 20 | 0 | 0 | 6.0 | 7.0 | 170.9 |
| 4.0 | 26 | 0 | 0 | 9.0 | 7.0 | 182.8 |
| 5.0 | 32 | 0 | 0 | 11.0 | 27.0 | 196.1 |
| 6.0 | 39 | 0 | 0 | 17.0 | 43.0 | 183.3 |
| 7.0 | 45 | 0 | 0 | 17.0 | 41.0 | 189.4 |
| 8.0 | 52 | 0 | 0 | 28.0 | 38.0 | 176.6 |
| 9.0 | 58 | 0 | 0 | 28.0 | 31.0 | 185.3 |
| ... | ... | ... | ... | ... | ... | ... |
| 70.0 | 100 | 0 | 0 | 42.0 | 608.0 | 268.6 |
| 71.0 | 100 | 0 | 0 | 51.0 | 516.0 | 235.7 |
| 72.0 | 100 | 0 | 0 | 57.0 | 488.0 | 272.4 |
| 73.0 | 100 | 0 | 0 | 44.0 | 576.0 | 261.2 |
| 74.0 | 100 | 0 | 0 | 48.0 | 304.0 | 193.0 |
| 75.0 | 100 | 0 | 0 | 44.0 | 627.0 | 265.3 |
| 76.0 | 53 | 47 | 0 | 55.0 | 1113.0 | 311.4 |
| 77.0 | 17 | 83 | 0 | 24.0 | 372.0 | 257.3 |
| 78.0 | 1 | 99 | 0 | 9.0 | 1127.0 | 695.8 |
| 78.1 | 0 | 100 | 0 | 0.0 | 0.0 | 0.0 |
