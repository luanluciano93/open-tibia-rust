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
| Total actions | 5133 |
| Actions / sec | 42.4 |
| Total packets | 47338 |
| Total bytes | 2639298 |
| Avg latency | 233.0 ms |
| p50 latency | 182 ms |
| p95 latency | 528 ms |
| p99 latency | 1037 ms |
| Max latency | 1917 ms |

## Red Flags

- [WARN] p99 latency > 1s (1037 ms)
- [WARN] p95 latency > 500ms (528 ms)

## Errors

| Kind | Count |
|------|-------|
| timeout | 16 |

## Actions by kind

| Action | Count |
|--------|-------|
| fight_mode | 285 |
| look_around | 531 |
| request_channels | 263 |
| say | 1009 |
| stop_auto_walk | 281 |
| turn | 562 |
| walk | 2202 |

## Timeline (samples: 122)

| t (s) | connected | completed | failed | actions/s | packets/s | avg lat (ms) |
|-------|-----------|-----------|--------|-----------|-----------|--------------|
| 0.0 | 0 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 1.0 | 4 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 2.0 | 7 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 3.0 | 10 | 0 | 0 | 4.0 | 3.0 | 179.3 |
| 4.0 | 13 | 0 | 0 | 4.0 | 6.0 | 174.4 |
| 5.0 | 17 | 0 | 0 | 4.0 | 4.0 | 201.0 |
| 6.0 | 20 | 0 | 0 | 11.0 | 11.0 | 179.1 |
| 7.0 | 23 | 0 | 0 | 9.0 | 9.0 | 191.5 |
| 8.0 | 26 | 0 | 0 | 15.0 | 16.0 | 180.5 |
| 9.0 | 29 | 0 | 0 | 13.0 | 8.0 | 185.2 |
| ... | ... | ... | ... | ... | ... | ... |
| 112.0 | 30 | 70 | 0 | 25.0 | 42.0 | 183.5 |
| 113.0 | 26 | 74 | 0 | 21.0 | 38.0 | 180.2 |
| 114.0 | 23 | 77 | 0 | 11.0 | 26.0 | 178.5 |
| 115.0 | 21 | 79 | 0 | 15.0 | 19.0 | 181.8 |
| 116.0 | 17 | 83 | 0 | 9.0 | 19.0 | 184.5 |
| 117.0 | 15 | 85 | 0 | 10.0 | 13.0 | 177.7 |
| 118.0 | 9 | 91 | 0 | 11.0 | 12.0 | 174.0 |
| 119.0 | 8 | 92 | 0 | 4.0 | 4.0 | 173.0 |
| 120.0 | 4 | 96 | 0 | 7.0 | 14.0 | 213.8 |
| 121.0 | 0 | 100 | 0 | 3.0 | 8.0 | 165.0 |
