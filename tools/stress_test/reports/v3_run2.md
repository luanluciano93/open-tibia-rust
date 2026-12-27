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
| Wall time | 121.0 s |
| Bots spawned | 100 |
| Bots connected | 100 |
| Bots completed (clean) | 100 |
| Bots failed | 0 |
| Total actions | 5244 |
| Actions / sec | 43.4 |
| Total packets | 21113 |
| Total bytes | 1364176 |
| Avg latency | 191.0 ms |
| p50 latency | 175 ms |
| p95 latency | 296 ms |
| p99 latency | 456 ms |
| Max latency | 1876 ms |

## Errors

| Kind | Count |
|------|-------|
| timeout | 1 |

## Actions by kind

| Action | Count |
|--------|-------|
| fight_mode | 290 |
| look_around | 542 |
| request_channels | 272 |
| say | 1037 |
| stop_auto_walk | 287 |
| turn | 569 |
| walk | 2247 |

## Timeline (samples: 122)

| t (s) | connected | completed | failed | actions/s | packets/s | avg lat (ms) |
|-------|-----------|-----------|--------|-----------|-----------|--------------|
| 0.0 | 0 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 1.0 | 4 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 2.0 | 7 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 3.0 | 10 | 0 | 0 | 4.0 | 5.0 | 173.0 |
| 4.0 | 13 | 0 | 0 | 3.0 | 5.0 | 174.2 |
| 5.0 | 16 | 0 | 0 | 4.0 | 3.0 | 179.7 |
| 6.0 | 20 | 0 | 0 | 12.0 | 15.0 | 188.9 |
| 7.0 | 23 | 0 | 0 | 9.0 | 17.0 | 190.8 |
| 8.0 | 26 | 0 | 0 | 14.0 | 26.0 | 180.5 |
| 9.0 | 29 | 0 | 0 | 12.0 | 26.0 | 189.2 |
| ... | ... | ... | ... | ... | ... | ... |
| 112.0 | 28 | 72 | 0 | 27.0 | 34.0 | 185.2 |
| 113.0 | 26 | 74 | 0 | 15.0 | 48.0 | 205.9 |
| 114.0 | 24 | 76 | 0 | 15.0 | 45.0 | 205.7 |
| 115.0 | 21 | 79 | 0 | 8.0 | 52.0 | 198.5 |
| 116.0 | 19 | 81 | 0 | 16.0 | 63.0 | 176.4 |
| 117.0 | 14 | 86 | 0 | 13.0 | 49.0 | 198.6 |
| 118.0 | 13 | 87 | 0 | 4.0 | 19.0 | 268.0 |
| 119.0 | 7 | 93 | 0 | 7.0 | 45.0 | 196.0 |
| 120.0 | 3 | 97 | 0 | 6.0 | 44.0 | 243.6 |
| 121.0 | 0 | 100 | 0 | 2.0 | 25.0 | 205.0 |
