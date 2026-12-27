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
| Wall time | 79.4 s |
| Bots spawned | 100 |
| Bots connected | 100 |
| Bots completed (clean) | 100 |
| Bots failed | 0 |
| Total actions | 3434 |
| Actions / sec | 43.3 |
| Total packets | 62380 |
| Total bytes | 2233159 |
| Avg latency | 315.7 ms |
| p50 latency | 196 ms |
| p95 latency | 933 ms |
| p99 latency | 1580 ms |
| Max latency | 1996 ms |

## Red Flags

- [WARN] p99 latency > 1s (1580 ms)
- [WARN] p95 latency > 500ms (933 ms)

## Errors

| Kind | Count |
|------|-------|
| timeout | 150 |

## Actions by kind

| Action | Count |
|--------|-------|
| fight_mode | 187 |
| look_around | 359 |
| request_channels | 183 |
| say | 681 |
| stop_auto_walk | 179 |
| turn | 377 |
| walk | 1468 |

## Timeline (samples: 81)

| t (s) | connected | completed | failed | actions/s | packets/s | avg lat (ms) |
|-------|-----------|-----------|--------|-----------|-----------|--------------|
| 0.0 | 0 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 1.0 | 7 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 2.0 | 13 | 0 | 0 | 1.0 | 0.0 | 0.0 |
| 3.0 | 19 | 0 | 0 | 6.0 | 6.0 | 178.5 |
| 4.0 | 26 | 0 | 0 | 9.0 | 7.0 | 185.4 |
| 5.0 | 32 | 0 | 0 | 11.0 | 8.0 | 180.4 |
| 6.0 | 38 | 0 | 0 | 18.0 | 20.0 | 181.4 |
| 7.0 | 45 | 0 | 0 | 17.0 | 19.0 | 189.3 |
| 8.0 | 51 | 0 | 0 | 28.0 | 31.0 | 177.5 |
| 9.0 | 57 | 0 | 0 | 26.0 | 40.0 | 187.1 |
| ... | ... | ... | ... | ... | ... | ... |
| 71.0 | 100 | 0 | 0 | 50.0 | 957.0 | 397.5 |
| 72.0 | 100 | 0 | 0 | 41.0 | 1243.0 | 321.4 |
| 73.0 | 100 | 0 | 0 | 46.0 | 657.0 | 326.4 |
| 74.0 | 100 | 0 | 0 | 47.0 | 988.0 | 311.3 |
| 75.0 | 100 | 0 | 0 | 46.0 | 1297.0 | 527.1 |
| 76.0 | 63 | 37 | 0 | 44.0 | 732.0 | 294.3 |
| 77.0 | 24 | 76 | 0 | 31.0 | 930.0 | 467.3 |
| 78.0 | 5 | 95 | 0 | 9.0 | 839.0 | 599.6 |
| 79.0 | 1 | 99 | 0 | 0.0 | 160.0 | 1562.0 |
| 79.4 | 0 | 100 | 0 | 0.0 | 0.0 | 0.0 |
