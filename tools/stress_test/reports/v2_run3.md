# Stress Test Report

## Configuration

| Parameter | Value |
|-----------|-------|
| Bots | 100 |
| Duration | 90 s |
| Ramp-up | 30 s |
| Ramp-down | 15 s |
| Host:Port | 127.0.0.1:7173 |
| Login URL | http://127.0.0.1:8765/ |
| Account prefix | `stress_bot_` |

## Summary

| Metric | Value |
|--------|-------|
| Wall time | 121.4 s |
| Bots spawned | 100 |
| Bots connected | 100 |
| Bots completed (clean) | 100 |
| Bots failed | 0 |
| Total actions | 5012 |
| Actions / sec | 41.3 |
| Total packets | 20057 |
| Total bytes | 2259926 |
| Avg latency | 265.3 ms |
| p50 latency | 251 ms |
| p95 latency | 405 ms |
| p99 latency | 704 ms |
| Max latency | 2005 ms |

## Errors

| Kind | Count |
|------|-------|
| timeout | 16 |

## Actions by kind

| Action | Count |
|--------|-------|
| fight_mode | 279 |
| look_around | 515 |
| request_channels | 262 |
| say | 1000 |
| stop_auto_walk | 272 |
| turn | 540 |
| walk | 2144 |

## Timeline (samples: 123)

| t (s) | connected | completed | failed | actions/s | packets/s | avg lat (ms) |
|-------|-----------|-----------|--------|-----------|-----------|--------------|
| 0.0 | 0 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 1.0 | 4 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 2.0 | 7 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 3.0 | 10 | 0 | 0 | 3.0 | 2.0 | 257.5 |
| 4.0 | 13 | 0 | 0 | 5.0 | 4.0 | 263.0 |
| 5.0 | 16 | 0 | 0 | 4.0 | 4.0 | 228.5 |
| 6.0 | 20 | 0 | 0 | 10.0 | 8.0 | 242.7 |
| 7.0 | 23 | 0 | 0 | 8.0 | 13.0 | 249.8 |
| 8.0 | 26 | 0 | 0 | 12.0 | 22.0 | 245.7 |
| 9.0 | 29 | 0 | 0 | 14.0 | 19.0 | 232.0 |
| ... | ... | ... | ... | ... | ... | ... |
| 113.0 | 27 | 73 | 0 | 16.0 | 43.0 | 251.0 |
| 114.0 | 25 | 75 | 0 | 17.0 | 28.0 | 221.8 |
| 115.0 | 19 | 81 | 0 | 15.0 | 37.0 | 248.0 |
| 116.0 | 17 | 83 | 0 | 13.0 | 28.0 | 243.2 |
| 117.0 | 14 | 86 | 0 | 8.0 | 11.0 | 264.0 |
| 118.0 | 13 | 87 | 0 | 6.0 | 9.0 | 254.4 |
| 119.0 | 9 | 91 | 0 | 5.0 | 15.0 | 234.2 |
| 120.0 | 6 | 94 | 0 | 7.0 | 13.0 | 256.3 |
| 121.0 | 3 | 97 | 0 | 3.0 | 4.0 | 245.7 |
| 121.4 | 0 | 100 | 0 | 2.0 | 2.0 | 258.5 |
