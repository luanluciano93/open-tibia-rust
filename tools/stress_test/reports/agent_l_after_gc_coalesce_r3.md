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
| Wall time | 121.8 s |
| Bots spawned | 100 |
| Bots connected | 100 |
| Bots completed (clean) | 100 |
| Bots failed | 0 |
| Total actions | 5152 |
| Actions / sec | 42.3 |
| Total packets | 29986 |
| Total bytes | 1484534 |
| Avg latency | 208.0 ms |
| p50 latency | 177 ms |
| p95 latency | 342 ms |
| p99 latency | 904 ms |
| Max latency | 1985 ms |

## Errors

| Kind | Count |
|------|-------|
| timeout | 31 |

## Actions by kind

| Action | Count |
|--------|-------|
| fight_mode | 285 |
| look_around | 535 |
| request_channels | 260 |
| say | 1010 |
| stop_auto_walk | 281 |
| turn | 557 |
| walk | 2224 |

## Timeline (samples: 123)

| t (s) | connected | completed | failed | actions/s | packets/s | avg lat (ms) |
|-------|-----------|-----------|--------|-----------|-----------|--------------|
| 0.0 | 0 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 1.0 | 4 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 2.0 | 7 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 3.0 | 10 | 0 | 0 | 4.0 | 5.0 | 165.7 |
| 4.0 | 13 | 0 | 0 | 4.0 | 7.0 | 180.4 |
| 5.0 | 17 | 0 | 0 | 4.0 | 3.0 | 204.0 |
| 6.0 | 20 | 0 | 0 | 11.0 | 10.0 | 182.7 |
| 7.0 | 23 | 0 | 0 | 10.0 | 8.0 | 181.0 |
| 8.0 | 26 | 0 | 0 | 13.0 | 22.0 | 192.1 |
| 9.0 | 29 | 0 | 0 | 12.0 | 16.0 | 182.1 |
| ... | ... | ... | ... | ... | ... | ... |
| 113.0 | 25 | 75 | 0 | 18.0 | 33.0 | 179.6 |
| 114.0 | 23 | 77 | 0 | 11.0 | 15.0 | 185.6 |
| 115.0 | 21 | 79 | 0 | 13.0 | 19.0 | 188.8 |
| 116.0 | 16 | 84 | 0 | 14.0 | 19.0 | 191.1 |
| 117.0 | 14 | 86 | 0 | 8.0 | 12.0 | 189.4 |
| 118.0 | 10 | 90 | 0 | 10.0 | 12.0 | 181.0 |
| 119.0 | 7 | 93 | 0 | 5.0 | 5.0 | 174.2 |
| 120.0 | 4 | 96 | 0 | 5.0 | 11.0 | 177.0 |
| 121.0 | 1 | 99 | 0 | 3.0 | 7.0 | 188.0 |
| 121.8 | 0 | 100 | 0 | 1.0 | 3.0 | 203.0 |
