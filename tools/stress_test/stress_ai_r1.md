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
| Wall time | 79.0 s |
| Bots spawned | 100 |
| Bots connected | 100 |
| Bots completed (clean) | 100 |
| Bots failed | 0 |
| Total actions | 3345 |
| Actions / sec | 42.3 |
| Total packets | 71325 |
| Total bytes | 2150887 |
| Avg latency | 283.6 ms |
| p50 latency | 186 ms |
| p95 latency | 861 ms |
| p99 latency | 1579 ms |
| Max latency | 2003 ms |

## Red Flags

- [WARN] p99 latency > 1s (1579 ms)
- [WARN] p95 latency > 500ms (861 ms)

## Errors

| Kind | Count |
|------|-------|
| timeout | 209 |

## Actions by kind

| Action | Count |
|--------|-------|
| fight_mode | 184 |
| look_around | 361 |
| request_channels | 176 |
| say | 677 |
| stop_auto_walk | 176 |
| turn | 360 |
| walk | 1411 |

## Timeline (samples: 81)

| t (s) | connected | completed | failed | actions/s | packets/s | avg lat (ms) |
|-------|-----------|-----------|--------|-----------|-----------|--------------|
| 0.0 | 0 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 1.0 | 7 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 2.0 | 13 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 3.0 | 19 | 0 | 0 | 7.0 | 9.0 | 174.4 |
| 4.0 | 26 | 0 | 0 | 8.0 | 12.0 | 194.8 |
| 5.0 | 32 | 0 | 0 | 10.0 | 25.0 | 179.2 |
| 6.0 | 38 | 0 | 0 | 20.0 | 31.0 | 176.2 |
| 7.0 | 45 | 0 | 0 | 16.0 | 19.0 | 178.6 |
| 8.0 | 51 | 0 | 0 | 29.0 | 33.0 | 172.8 |
| 9.0 | 57 | 0 | 0 | 26.0 | 35.0 | 173.7 |
| ... | ... | ... | ... | ... | ... | ... |
| 71.0 | 100 | 0 | 0 | 42.0 | 1149.0 | 329.9 |
| 72.0 | 100 | 0 | 0 | 51.0 | 1418.0 | 322.3 |
| 73.0 | 100 | 0 | 0 | 54.0 | 674.0 | 269.9 |
| 74.0 | 100 | 0 | 0 | 46.0 | 1936.0 | 395.5 |
| 75.0 | 100 | 0 | 0 | 43.0 | 431.0 | 215.4 |
| 76.0 | 61 | 39 | 0 | 55.0 | 1315.0 | 289.1 |
| 77.0 | 18 | 82 | 0 | 26.0 | 1703.0 | 490.7 |
| 78.0 | 4 | 96 | 0 | 11.0 | 135.0 | 214.8 |
| 79.0 | 1 | 99 | 0 | 0.0 | 295.0 | 1572.5 |
| 79.0 | 0 | 100 | 0 | 0.0 | 0.0 | 0.0 |
