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
| Wall time | 78.7 s |
| Bots spawned | 100 |
| Bots connected | 100 |
| Bots completed (clean) | 100 |
| Bots failed | 0 |
| Total actions | 3511 |
| Actions / sec | 44.6 |
| Total packets | 58233 |
| Total bytes | 2166232 |
| Avg latency | 298.4 ms |
| p50 latency | 192 ms |
| p95 latency | 847 ms |
| p99 latency | 1527 ms |
| Max latency | 1983 ms |

## Red Flags

- [WARN] p99 latency > 1s (1527 ms)
- [WARN] p95 latency > 500ms (847 ms)

## Errors

| Kind | Count |
|------|-------|
| timeout | 97 |

## Actions by kind

| Action | Count |
|--------|-------|
| fight_mode | 191 |
| look_around | 369 |
| request_channels | 184 |
| say | 699 |
| stop_auto_walk | 183 |
| turn | 387 |
| walk | 1498 |

## Timeline (samples: 80)

| t (s) | connected | completed | failed | actions/s | packets/s | avg lat (ms) |
|-------|-----------|-----------|--------|-----------|-----------|--------------|
| 0.0 | 0 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 1.0 | 7 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 2.0 | 13 | 0 | 0 | 1.0 | 2.0 | 167.0 |
| 3.0 | 20 | 0 | 0 | 5.0 | 7.0 | 169.8 |
| 4.0 | 26 | 0 | 0 | 8.0 | 9.0 | 176.0 |
| 5.0 | 32 | 0 | 0 | 12.0 | 15.0 | 173.7 |
| 6.0 | 38 | 0 | 0 | 19.0 | 16.0 | 179.5 |
| 7.0 | 45 | 0 | 0 | 17.0 | 18.0 | 174.6 |
| 8.0 | 51 | 0 | 0 | 27.0 | 25.0 | 181.0 |
| 9.0 | 58 | 0 | 0 | 27.0 | 28.0 | 176.2 |
| ... | ... | ... | ... | ... | ... | ... |
| 70.0 | 100 | 0 | 0 | 45.0 | 1282.0 | 384.9 |
| 71.0 | 100 | 0 | 0 | 50.0 | 1153.0 | 391.2 |
| 72.0 | 100 | 0 | 0 | 44.0 | 773.0 | 345.8 |
| 73.0 | 100 | 0 | 0 | 56.0 | 1330.0 | 367.7 |
| 74.0 | 100 | 0 | 0 | 42.0 | 1005.0 | 359.5 |
| 75.0 | 100 | 0 | 0 | 41.0 | 898.0 | 349.6 |
| 76.0 | 60 | 40 | 0 | 55.0 | 1135.0 | 351.2 |
| 77.0 | 21 | 79 | 0 | 35.0 | 1031.0 | 407.4 |
| 78.0 | 4 | 96 | 0 | 6.0 | 751.0 | 448.5 |
| 78.7 | 0 | 100 | 0 | 1.0 | 251.0 | 1378.3 |
