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
| Wall time | 120.7 s |
| Bots spawned | 100 |
| Bots connected | 100 |
| Bots completed (clean) | 100 |
| Bots failed | 0 |
| Total actions | 5130 |
| Actions / sec | 42.5 |
| Total packets | 33010 |
| Total bytes | 1626205 |
| Avg latency | 218.9 ms |
| p50 latency | 178 ms |
| p95 latency | 436 ms |
| p99 latency | 1091 ms |
| Max latency | 1987 ms |

## Red Flags

- [WARN] p99 latency > 1s (1091 ms)

## Errors

| Kind | Count |
|------|-------|
| timeout | 18 |

## Actions by kind

| Action | Count |
|--------|-------|
| fight_mode | 285 |
| look_around | 532 |
| request_channels | 266 |
| say | 1009 |
| stop_auto_walk | 284 |
| turn | 560 |
| walk | 2194 |

## Timeline (samples: 122)

| t (s) | connected | completed | failed | actions/s | packets/s | avg lat (ms) |
|-------|-----------|-----------|--------|-----------|-----------|--------------|
| 0.0 | 0 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 1.0 | 4 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 2.0 | 7 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 3.0 | 10 | 0 | 0 | 3.0 | 3.0 | 186.7 |
| 4.0 | 13 | 0 | 0 | 5.0 | 5.0 | 177.2 |
| 5.0 | 17 | 0 | 0 | 3.0 | 2.0 | 186.5 |
| 6.0 | 20 | 0 | 0 | 11.0 | 10.0 | 186.1 |
| 7.0 | 23 | 0 | 0 | 10.0 | 11.0 | 183.8 |
| 8.0 | 26 | 0 | 0 | 14.0 | 13.0 | 177.0 |
| 9.0 | 29 | 0 | 0 | 13.0 | 34.0 | 196.6 |
| ... | ... | ... | ... | ... | ... | ... |
| 112.0 | 29 | 71 | 0 | 26.0 | 33.0 | 181.4 |
| 113.0 | 25 | 75 | 0 | 16.0 | 18.0 | 185.7 |
| 114.0 | 23 | 77 | 0 | 16.0 | 20.0 | 175.3 |
| 115.0 | 19 | 81 | 0 | 11.0 | 19.0 | 175.2 |
| 116.0 | 17 | 83 | 0 | 13.0 | 18.0 | 179.7 |
| 117.0 | 13 | 87 | 0 | 8.0 | 16.0 | 187.4 |
| 118.0 | 10 | 90 | 0 | 8.0 | 12.0 | 198.4 |
| 119.0 | 6 | 94 | 0 | 5.0 | 11.0 | 190.5 |
| 120.0 | 3 | 97 | 0 | 5.0 | 12.0 | 171.5 |
| 120.7 | 0 | 100 | 0 | 3.0 | 2.0 | 194.5 |
