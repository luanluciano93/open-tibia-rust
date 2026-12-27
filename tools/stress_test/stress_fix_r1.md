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
| Wall time | 79.1 s |
| Bots spawned | 100 |
| Bots connected | 100 |
| Bots completed (clean) | 100 |
| Bots failed | 0 |
| Total actions | 3407 |
| Actions / sec | 43.1 |
| Total packets | 95153 |
| Total bytes | 2357275 |
| Avg latency | 237.8 ms |
| p50 latency | 179 ms |
| p95 latency | 562 ms |
| p99 latency | 1420 ms |
| Max latency | 1991 ms |

## Red Flags

- [WARN] p99 latency > 1s (1420 ms)
- [WARN] p95 latency > 500ms (562 ms)

## Errors

| Kind | Count |
|------|-------|
| timeout | 275 |

## Actions by kind

| Action | Count |
|--------|-------|
| fight_mode | 184 |
| look_around | 359 |
| request_channels | 177 |
| say | 688 |
| stop_auto_walk | 178 |
| turn | 370 |
| walk | 1451 |

## Timeline (samples: 81)

| t (s) | connected | completed | failed | actions/s | packets/s | avg lat (ms) |
|-------|-----------|-----------|--------|-----------|-----------|--------------|
| 0.0 | 0 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 1.0 | 7 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 2.0 | 13 | 0 | 0 | 1.0 | 0.0 | 0.0 |
| 3.0 | 19 | 0 | 0 | 6.0 | 12.0 | 188.4 |
| 4.0 | 26 | 0 | 0 | 8.0 | 7.0 | 202.6 |
| 5.0 | 32 | 0 | 0 | 12.0 | 16.0 | 188.2 |
| 6.0 | 38 | 0 | 0 | 18.0 | 21.0 | 183.5 |
| 7.0 | 44 | 0 | 0 | 15.0 | 21.0 | 182.9 |
| 8.0 | 51 | 0 | 0 | 27.0 | 77.0 | 176.3 |
| 9.0 | 57 | 0 | 0 | 28.0 | 162.0 | 190.8 |
| ... | ... | ... | ... | ... | ... | ... |
| 71.0 | 100 | 0 | 0 | 41.0 | 98.0 | 197.5 |
| 72.0 | 100 | 0 | 0 | 50.0 | 532.0 | 258.6 |
| 73.0 | 100 | 0 | 0 | 59.0 | 1705.0 | 275.0 |
| 74.0 | 100 | 0 | 0 | 46.0 | 3166.0 | 247.2 |
| 75.0 | 100 | 0 | 0 | 51.0 | 140.0 | 185.5 |
| 76.0 | 71 | 29 | 0 | 47.0 | 141.0 | 189.5 |
| 77.0 | 24 | 76 | 0 | 28.0 | 831.0 | 371.3 |
| 78.0 | 6 | 94 | 0 | 13.0 | 121.0 | 239.6 |
| 79.0 | 3 | 97 | 0 | 0.0 | 0.0 | 0.0 |
| 79.1 | 0 | 100 | 0 | 0.0 | 0.0 | 0.0 |
