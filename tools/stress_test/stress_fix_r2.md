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
| Wall time | 79.2 s |
| Bots spawned | 100 |
| Bots connected | 100 |
| Bots completed (clean) | 100 |
| Bots failed | 0 |
| Total actions | 3282 |
| Actions / sec | 41.5 |
| Total packets | 50184 |
| Total bytes | 1242096 |
| Avg latency | 247.3 ms |
| p50 latency | 183 ms |
| p95 latency | 629 ms |
| p99 latency | 1346 ms |
| Max latency | 1974 ms |

## Red Flags

- [WARN] p99 latency > 1s (1346 ms)
- [WARN] p95 latency > 500ms (629 ms)

## Errors

| Kind | Count |
|------|-------|
| timeout | 367 |

## Actions by kind

| Action | Count |
|--------|-------|
| fight_mode | 179 |
| look_around | 347 |
| request_channels | 176 |
| say | 667 |
| stop_auto_walk | 170 |
| turn | 357 |
| walk | 1386 |

## Timeline (samples: 81)

| t (s) | connected | completed | failed | actions/s | packets/s | avg lat (ms) |
|-------|-----------|-----------|--------|-----------|-----------|--------------|
| 0.0 | 0 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 1.0 | 7 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 2.0 | 13 | 0 | 0 | 1.0 | 0.0 | 0.0 |
| 3.0 | 19 | 0 | 0 | 6.0 | 8.0 | 181.7 |
| 4.0 | 26 | 0 | 0 | 9.0 | 5.0 | 172.2 |
| 5.0 | 32 | 0 | 0 | 11.0 | 16.0 | 185.1 |
| 6.0 | 39 | 0 | 0 | 18.0 | 28.0 | 182.4 |
| 7.0 | 45 | 0 | 0 | 16.0 | 19.0 | 182.9 |
| 8.0 | 51 | 0 | 0 | 27.0 | 32.0 | 182.3 |
| 9.0 | 58 | 0 | 0 | 28.0 | 98.0 | 192.5 |
| ... | ... | ... | ... | ... | ... | ... |
| 71.0 | 100 | 0 | 0 | 46.0 | 302.0 | 227.8 |
| 72.0 | 100 | 0 | 0 | 47.0 | 2973.0 | 338.9 |
| 73.0 | 100 | 0 | 0 | 51.0 | 682.0 | 244.0 |
| 74.0 | 100 | 0 | 0 | 49.0 | 903.0 | 217.8 |
| 75.0 | 100 | 0 | 0 | 42.0 | 441.0 | 204.9 |
| 76.0 | 72 | 28 | 0 | 52.0 | 426.0 | 203.9 |
| 77.0 | 25 | 75 | 0 | 32.0 | 809.0 | 355.1 |
| 78.0 | 12 | 88 | 0 | 8.0 | 289.0 | 419.9 |
| 79.0 | 4 | 96 | 0 | 0.0 | 36.0 | 363.0 |
| 79.2 | 0 | 100 | 0 | 0.0 | 1459.0 | 1840.0 |
