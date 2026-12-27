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
| Wall time | 121.2 s |
| Bots spawned | 100 |
| Bots connected | 100 |
| Bots completed (clean) | 100 |
| Bots failed | 0 |
| Total actions | 4930 |
| Actions / sec | 40.7 |
| Total packets | 28189 |
| Total bytes | 2901508 |
| Avg latency | 288.2 ms |
| p50 latency | 252 ms |
| p95 latency | 518 ms |
| p99 latency | 887 ms |
| Max latency | 1915 ms |

## Red Flags

- [WARN] p95 latency > 500ms (518 ms)

## Errors

| Kind | Count |
|------|-------|
| timeout | 50 |

## Actions by kind

| Action | Count |
|--------|-------|
| fight_mode | 276 |
| look_around | 505 |
| request_channels | 251 |
| say | 988 |
| stop_auto_walk | 273 |
| turn | 532 |
| walk | 2105 |

## Timeline (samples: 123)

| t (s) | connected | completed | failed | actions/s | packets/s | avg lat (ms) |
|-------|-----------|-----------|--------|-----------|-----------|--------------|
| 0.0 | 0 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 1.0 | 4 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 2.0 | 7 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 3.0 | 10 | 0 | 0 | 3.0 | 3.0 | 259.0 |
| 4.0 | 13 | 0 | 0 | 5.0 | 4.0 | 234.8 |
| 5.0 | 16 | 0 | 0 | 4.0 | 6.0 | 232.2 |
| 6.0 | 20 | 0 | 0 | 9.0 | 11.0 | 241.3 |
| 7.0 | 23 | 0 | 0 | 10.0 | 9.0 | 244.0 |
| 8.0 | 26 | 0 | 0 | 12.0 | 16.0 | 242.1 |
| 9.0 | 29 | 0 | 0 | 14.0 | 19.0 | 244.5 |
| ... | ... | ... | ... | ... | ... | ... |
| 113.0 | 26 | 74 | 0 | 16.0 | 43.0 | 231.5 |
| 114.0 | 22 | 78 | 0 | 15.0 | 33.0 | 217.1 |
| 115.0 | 20 | 80 | 0 | 14.0 | 24.0 | 246.9 |
| 116.0 | 18 | 82 | 0 | 13.0 | 26.0 | 250.5 |
| 117.0 | 17 | 83 | 0 | 12.0 | 19.0 | 263.5 |
| 118.0 | 14 | 86 | 0 | 5.0 | 13.0 | 252.9 |
| 119.0 | 8 | 92 | 0 | 8.0 | 14.0 | 244.9 |
| 120.0 | 6 | 94 | 0 | 6.0 | 7.0 | 242.2 |
| 121.0 | 2 | 98 | 0 | 2.0 | 10.0 | 303.2 |
| 121.2 | 0 | 100 | 0 | 1.0 | 1.0 | 158.0 |
