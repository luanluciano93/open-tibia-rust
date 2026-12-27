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
| Wall time | 79.8 s |
| Bots spawned | 100 |
| Bots connected | 100 |
| Bots completed (clean) | 100 |
| Bots failed | 0 |
| Total actions | 3187 |
| Actions / sec | 39.9 |
| Total packets | 78526 |
| Total bytes | 1963975 |
| Avg latency | 281.1 ms |
| p50 latency | 188 ms |
| p95 latency | 832 ms |
| p99 latency | 1681 ms |
| Max latency | 2002 ms |

## Red Flags

- [WARN] p99 latency > 1s (1681 ms)
- [WARN] p95 latency > 500ms (832 ms)

## Errors

| Kind | Count |
|------|-------|
| timeout | 396 |

## Actions by kind

| Action | Count |
|--------|-------|
| fight_mode | 175 |
| look_around | 344 |
| request_channels | 166 |
| say | 620 |
| stop_auto_walk | 173 |
| turn | 357 |
| walk | 1352 |

## Timeline (samples: 81)

| t (s) | connected | completed | failed | actions/s | packets/s | avg lat (ms) |
|-------|-----------|-----------|--------|-----------|-----------|--------------|
| 0.0 | 0 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 1.0 | 7 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 2.0 | 13 | 0 | 0 | 1.0 | 0.0 | 0.0 |
| 3.0 | 19 | 0 | 0 | 6.0 | 8.0 | 178.9 |
| 4.0 | 26 | 0 | 0 | 9.0 | 6.0 | 176.4 |
| 5.0 | 32 | 0 | 0 | 11.0 | 13.0 | 178.8 |
| 6.0 | 38 | 0 | 0 | 18.0 | 21.0 | 189.8 |
| 7.0 | 45 | 0 | 0 | 15.0 | 20.0 | 181.0 |
| 8.0 | 51 | 0 | 0 | 28.0 | 32.0 | 180.9 |
| 9.0 | 57 | 0 | 0 | 27.0 | 31.0 | 183.2 |
| ... | ... | ... | ... | ... | ... | ... |
| 71.0 | 100 | 0 | 0 | 48.0 | 700.0 | 256.2 |
| 72.0 | 100 | 0 | 0 | 39.0 | 1804.0 | 324.1 |
| 73.0 | 100 | 0 | 0 | 45.0 | 376.0 | 220.9 |
| 74.0 | 100 | 0 | 0 | 45.0 | 385.0 | 238.7 |
| 75.0 | 100 | 0 | 0 | 36.0 | 1106.0 | 362.5 |
| 76.0 | 61 | 39 | 0 | 57.0 | 1814.0 | 256.7 |
| 77.0 | 23 | 77 | 0 | 27.0 | 1091.0 | 238.8 |
| 78.0 | 5 | 95 | 0 | 12.0 | 772.0 | 416.1 |
| 79.0 | 2 | 98 | 0 | 0.0 | 0.0 | 0.0 |
| 79.8 | 0 | 100 | 0 | 0.0 | 0.0 | 0.0 |
