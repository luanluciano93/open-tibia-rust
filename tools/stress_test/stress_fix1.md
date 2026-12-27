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
| Wall time | 78.4 s |
| Bots spawned | 100 |
| Bots connected | 100 |
| Bots completed (clean) | 100 |
| Bots failed | 0 |
| Total actions | 3320 |
| Actions / sec | 42.3 |
| Total packets | 104658 |
| Total bytes | 2581169 |
| Avg latency | 276.2 ms |
| p50 latency | 184 ms |
| p95 latency | 863 ms |
| p99 latency | 1565 ms |
| Max latency | 1993 ms |

## Red Flags

- [WARN] p99 latency > 1s (1565 ms)
- [WARN] p95 latency > 500ms (863 ms)

## Errors

| Kind | Count |
|------|-------|
| timeout | 247 |

## Actions by kind

| Action | Count |
|--------|-------|
| fight_mode | 188 |
| look_around | 348 |
| request_channels | 171 |
| say | 668 |
| stop_auto_walk | 178 |
| turn | 362 |
| walk | 1405 |

## Timeline (samples: 80)

| t (s) | connected | completed | failed | actions/s | packets/s | avg lat (ms) |
|-------|-----------|-----------|--------|-----------|-----------|--------------|
| 0.0 | 0 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 1.0 | 7 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 2.0 | 13 | 0 | 0 | 1.0 | 0.0 | 0.0 |
| 3.0 | 20 | 0 | 0 | 5.0 | 12.0 | 208.2 |
| 4.0 | 26 | 0 | 0 | 9.0 | 14.0 | 176.2 |
| 5.0 | 32 | 0 | 0 | 12.0 | 18.0 | 174.3 |
| 6.0 | 38 | 0 | 0 | 19.0 | 17.0 | 176.7 |
| 7.0 | 45 | 0 | 0 | 15.0 | 18.0 | 185.9 |
| 8.0 | 51 | 0 | 0 | 27.0 | 39.0 | 171.8 |
| 9.0 | 57 | 0 | 0 | 28.0 | 34.0 | 186.9 |
| ... | ... | ... | ... | ... | ... | ... |
| 70.0 | 100 | 0 | 0 | 43.0 | 470.0 | 209.5 |
| 71.0 | 100 | 0 | 0 | 48.0 | 929.0 | 298.6 |
| 72.0 | 100 | 0 | 0 | 42.0 | 2570.0 | 329.8 |
| 73.0 | 100 | 0 | 0 | 33.0 | 2132.0 | 412.1 |
| 74.0 | 100 | 0 | 0 | 53.0 | 1734.0 | 247.3 |
| 75.0 | 100 | 0 | 0 | 49.0 | 1952.0 | 304.7 |
| 76.0 | 58 | 42 | 0 | 54.0 | 2117.0 | 291.3 |
| 77.0 | 18 | 82 | 0 | 24.0 | 2697.0 | 288.8 |
| 78.0 | 4 | 96 | 0 | 8.0 | 587.0 | 448.9 |
| 78.4 | 0 | 100 | 0 | 0.0 | 243.0 | 705.3 |
