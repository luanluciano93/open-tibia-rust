# Stress Test Report

## Configuration

| Parameter | Value |
|-----------|-------|
| Bots | 50 |
| Duration | 60 s |
| Ramp-up | 15 s |
| Ramp-down | 10 s |
| Host:Port | 127.0.0.1:7173 |
| Login URL | http://127.0.0.1:8765/ |
| Account prefix | `stress_bot_` |

## Summary

| Metric | Value |
|--------|-------|
| Wall time | 76.1 s |
| Bots spawned | 50 |
| Bots connected | 50 |
| Bots completed (clean) | 50 |
| Bots failed | 0 |
| Total actions | 1412 |
| Actions / sec | 18.5 |
| Total packets | 54380 |
| Total bytes | 1171142 |
| Avg latency | 420.5 ms |
| p50 latency | 327 ms |
| p95 latency | 1007 ms |
| p99 latency | 1536 ms |
| Max latency | 1916 ms |

## Red Flags

- [WARN] p99 latency > 1s (1536 ms)
- [WARN] p95 latency > 500ms (1007 ms)

## Errors

| Kind | Count |
|------|-------|
| actionsend | 76 |
| timeout | 4 |

## Actions by kind

| Action | Count |
|--------|-------|
| fight_mode | 69 |
| look_around | 159 |
| request_channels | 86 |
| say | 325 |
| stop_auto_walk | 72 |
| turn | 87 |
| walk | 614 |

## Timeline (samples: 78)

| t (s) | connected | completed | failed | actions/s | packets/s | avg lat (ms) |
|-------|-----------|-----------|--------|-----------|-----------|--------------|
| 0.0 | 0 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 1.0 | 4 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 2.0 | 7 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 3.0 | 10 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 4.0 | 13 | 0 | 0 | 1.0 | 4.0 | 183.0 |
| 5.0 | 17 | 0 | 0 | 4.0 | 21.0 | 190.0 |
| 6.0 | 20 | 0 | 0 | 4.0 | 61.0 | 314.8 |
| 7.0 | 23 | 0 | 0 | 6.0 | 55.0 | 231.6 |
| 8.0 | 26 | 0 | 0 | 5.0 | 105.0 | 235.9 |
| 9.0 | 30 | 0 | 0 | 5.0 | 18.0 | 224.0 |
| ... | ... | ... | ... | ... | ... | ... |
| 68.0 | 50 | 0 | 0 | 24.0 | 373.0 | 360.0 |
| 69.0 | 50 | 0 | 0 | 22.0 | 1934.0 | 654.5 |
| 70.0 | 50 | 0 | 0 | 23.0 | 479.0 | 285.2 |
| 71.0 | 33 | 17 | 0 | 26.0 | 952.0 | 426.1 |
| 72.0 | 15 | 35 | 0 | 15.0 | 1114.0 | 392.5 |
| 73.0 | 10 | 40 | 0 | 9.0 | 438.0 | 255.4 |
| 74.0 | 7 | 43 | 0 | 5.0 | 71.0 | 212.7 |
| 75.0 | 4 | 46 | 0 | 4.0 | 27.0 | 199.8 |
| 76.0 | 1 | 49 | 0 | 4.0 | 28.0 | 177.0 |
| 76.1 | 0 | 50 | 0 | 0.0 | 6.0 | 166.0 |
