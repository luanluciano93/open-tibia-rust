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
| Wall time | 78.7 s |
| Bots spawned | 100 |
| Bots connected | 100 |
| Bots completed (clean) | 100 |
| Bots failed | 0 |
| Total actions | 3744 |
| Actions / sec | 47.6 |
| Total packets | 22960 |
| Total bytes | 1006093 |
| Avg latency | 212.2 ms |
| p50 latency | 179 ms |
| p95 latency | 404 ms |
| p99 latency | 755 ms |
| Max latency | 1874 ms |

## Errors

| Kind | Count |
|------|-------|
| timeout | 21 |

## Actions by kind

| Action | Count |
|--------|-------|
| fight_mode | 204 |
| look_around | 387 |
| request_channels | 194 |
| say | 743 |
| stop_auto_walk | 200 |
| turn | 411 |
| walk | 1605 |

## Timeline (samples: 80)

| t (s) | connected | completed | failed | actions/s | packets/s | avg lat (ms) |
|-------|-----------|-----------|--------|-----------|-----------|--------------|
| 0.0 | 0 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 1.0 | 7 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 2.0 | 13 | 0 | 0 | 1.0 | 0.0 | 0.0 |
| 3.0 | 19 | 0 | 0 | 6.0 | 7.0 | 167.5 |
| 4.0 | 26 | 0 | 0 | 9.0 | 5.0 | 182.4 |
| 5.0 | 32 | 0 | 0 | 9.0 | 29.0 | 177.2 |
| 6.0 | 38 | 0 | 0 | 20.0 | 25.0 | 174.7 |
| 7.0 | 44 | 0 | 0 | 15.0 | 21.0 | 182.4 |
| 8.0 | 51 | 0 | 0 | 29.0 | 30.0 | 180.7 |
| 9.0 | 57 | 0 | 0 | 27.0 | 31.0 | 176.7 |
| ... | ... | ... | ... | ... | ... | ... |
| 70.0 | 100 | 0 | 0 | 50.0 | 586.0 | 258.5 |
| 71.0 | 100 | 0 | 0 | 48.0 | 390.0 | 227.7 |
| 72.0 | 100 | 0 | 0 | 59.0 | 560.0 | 220.6 |
| 73.0 | 100 | 0 | 0 | 48.0 | 735.0 | 219.9 |
| 74.0 | 100 | 0 | 0 | 55.0 | 260.0 | 212.6 |
| 75.0 | 100 | 0 | 0 | 48.0 | 661.0 | 258.2 |
| 76.0 | 71 | 29 | 0 | 61.0 | 566.0 | 259.3 |
| 77.0 | 26 | 74 | 0 | 34.0 | 741.0 | 260.6 |
| 78.0 | 1 | 99 | 0 | 13.0 | 397.0 | 298.4 |
| 78.7 | 0 | 100 | 0 | 0.0 | 0.0 | 0.0 |
