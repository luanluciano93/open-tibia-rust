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
| Wall time | 121.5 s |
| Bots spawned | 100 |
| Bots connected | 100 |
| Bots completed (clean) | 100 |
| Bots failed | 0 |
| Total actions | 4764 |
| Actions / sec | 39.2 |
| Total packets | 28436 |
| Total bytes | 3541768 |
| Avg latency | 318.9 ms |
| p50 latency | 252 ms |
| p95 latency | 738 ms |
| p99 latency | 1367 ms |
| Max latency | 1996 ms |

## Red Flags

- [WARN] p99 latency > 1s (1367 ms)
- [WARN] p95 latency > 500ms (738 ms)

## Errors

| Kind | Count |
|------|-------|
| timeout | 75 |

## Actions by kind

| Action | Count |
|--------|-------|
| fight_mode | 263 |
| look_around | 489 |
| request_channels | 243 |
| say | 947 |
| stop_auto_walk | 258 |
| turn | 516 |
| walk | 2048 |

## Timeline (samples: 123)

| t (s) | connected | completed | failed | actions/s | packets/s | avg lat (ms) |
|-------|-----------|-----------|--------|-----------|-----------|--------------|
| 0.0 | 0 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 1.0 | 4 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 2.0 | 7 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 3.0 | 10 | 0 | 0 | 3.0 | 2.0 | 254.0 |
| 4.0 | 13 | 0 | 0 | 4.0 | 5.0 | 244.0 |
| 5.0 | 17 | 0 | 0 | 5.0 | 9.0 | 211.0 |
| 6.0 | 20 | 0 | 0 | 9.0 | 16.0 | 232.0 |
| 7.0 | 23 | 0 | 0 | 10.0 | 10.0 | 234.6 |
| 8.0 | 26 | 0 | 0 | 13.0 | 18.0 | 255.7 |
| 9.0 | 29 | 0 | 0 | 12.0 | 18.0 | 248.2 |
| ... | ... | ... | ... | ... | ... | ... |
| 113.0 | 27 | 73 | 0 | 13.0 | 22.0 | 243.6 |
| 114.0 | 22 | 78 | 0 | 17.0 | 17.0 | 224.7 |
| 115.0 | 21 | 79 | 0 | 15.0 | 25.0 | 246.2 |
| 116.0 | 16 | 84 | 0 | 11.0 | 30.0 | 252.8 |
| 117.0 | 14 | 86 | 0 | 10.0 | 14.0 | 233.3 |
| 118.0 | 13 | 87 | 0 | 7.0 | 9.0 | 242.2 |
| 119.0 | 10 | 90 | 0 | 6.0 | 9.0 | 247.3 |
| 120.0 | 6 | 94 | 0 | 6.0 | 8.0 | 255.0 |
| 121.0 | 2 | 98 | 0 | 4.0 | 5.0 | 258.8 |
| 121.5 | 0 | 100 | 0 | 1.0 | 1.0 | 252.0 |
