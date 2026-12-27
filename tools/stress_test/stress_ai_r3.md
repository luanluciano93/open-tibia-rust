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
| Wall time | 79.5 s |
| Bots spawned | 100 |
| Bots connected | 100 |
| Bots completed (clean) | 100 |
| Bots failed | 0 |
| Total actions | 3430 |
| Actions / sec | 43.1 |
| Total packets | 51017 |
| Total bytes | 1667707 |
| Avg latency | 252.5 ms |
| p50 latency | 182 ms |
| p95 latency | 680 ms |
| p99 latency | 1517 ms |
| Max latency | 1990 ms |

## Red Flags

- [WARN] p99 latency > 1s (1517 ms)
- [WARN] p95 latency > 500ms (680 ms)

## Errors

| Kind | Count |
|------|-------|
| timeout | 187 |

## Actions by kind

| Action | Count |
|--------|-------|
| fight_mode | 187 |
| look_around | 361 |
| request_channels | 182 |
| say | 685 |
| stop_auto_walk | 177 |
| turn | 381 |
| walk | 1457 |

## Timeline (samples: 81)

| t (s) | connected | completed | failed | actions/s | packets/s | avg lat (ms) |
|-------|-----------|-----------|--------|-----------|-----------|--------------|
| 0.0 | 0 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 1.0 | 7 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 2.0 | 13 | 0 | 0 | 1.0 | 1.0 | 165.0 |
| 3.0 | 19 | 0 | 0 | 6.0 | 7.0 | 169.7 |
| 4.0 | 25 | 0 | 0 | 9.0 | 6.0 | 187.4 |
| 5.0 | 32 | 0 | 0 | 10.0 | 13.0 | 176.6 |
| 6.0 | 38 | 0 | 0 | 19.0 | 20.0 | 176.6 |
| 7.0 | 44 | 0 | 0 | 14.0 | 22.0 | 175.6 |
| 8.0 | 50 | 0 | 0 | 29.0 | 76.0 | 182.5 |
| 9.0 | 57 | 0 | 0 | 27.0 | 54.0 | 184.9 |
| ... | ... | ... | ... | ... | ... | ... |
| 71.0 | 100 | 0 | 0 | 52.0 | 634.0 | 230.0 |
| 72.0 | 100 | 0 | 0 | 39.0 | 262.0 | 205.3 |
| 73.0 | 100 | 0 | 0 | 56.0 | 1001.0 | 287.5 |
| 74.0 | 100 | 0 | 0 | 50.0 | 787.0 | 250.1 |
| 75.0 | 100 | 0 | 0 | 43.0 | 922.0 | 244.3 |
| 76.0 | 64 | 36 | 0 | 52.0 | 1087.0 | 282.3 |
| 77.0 | 25 | 75 | 0 | 29.0 | 953.0 | 358.9 |
| 78.0 | 7 | 93 | 0 | 12.0 | 693.0 | 373.6 |
| 79.0 | 2 | 98 | 0 | 0.0 | 239.0 | 1517.0 |
| 79.5 | 0 | 100 | 0 | 0.0 | 0.0 | 0.0 |
