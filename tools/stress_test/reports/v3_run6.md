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
| Wall time | 121.4 s |
| Bots spawned | 100 |
| Bots connected | 100 |
| Bots completed (clean) | 100 |
| Bots failed | 0 |
| Total actions | 5208 |
| Actions / sec | 42.9 |
| Total packets | 24483 |
| Total bytes | 1679051 |
| Avg latency | 192.7 ms |
| p50 latency | 175 ms |
| p95 latency | 298 ms |
| p99 latency | 436 ms |
| Max latency | 1921 ms |

## Errors

| Kind | Count |
|------|-------|
| timeout | 11 |

## Actions by kind

| Action | Count |
|--------|-------|
| fight_mode | 289 |
| look_around | 536 |
| request_channels | 270 |
| say | 1036 |
| stop_auto_walk | 283 |
| turn | 569 |
| walk | 2225 |

## Timeline (samples: 123)

| t (s) | connected | completed | failed | actions/s | packets/s | avg lat (ms) |
|-------|-----------|-----------|--------|-----------|-----------|--------------|
| 0.0 | 0 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 1.0 | 4 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 2.0 | 7 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 3.0 | 10 | 0 | 0 | 4.0 | 5.0 | 187.3 |
| 4.0 | 13 | 0 | 0 | 4.0 | 10.0 | 177.6 |
| 5.0 | 17 | 0 | 0 | 4.0 | 7.0 | 177.3 |
| 6.0 | 20 | 0 | 0 | 10.0 | 16.0 | 219.1 |
| 7.0 | 23 | 0 | 0 | 10.0 | 16.0 | 180.8 |
| 8.0 | 26 | 0 | 0 | 13.0 | 26.0 | 182.2 |
| 9.0 | 30 | 0 | 0 | 16.0 | 21.0 | 204.2 |
| ... | ... | ... | ... | ... | ... | ... |
| 113.0 | 27 | 73 | 0 | 13.0 | 25.0 | 175.7 |
| 114.0 | 23 | 77 | 0 | 18.0 | 24.0 | 185.3 |
| 115.0 | 20 | 80 | 0 | 9.0 | 14.0 | 170.1 |
| 116.0 | 18 | 82 | 0 | 15.0 | 16.0 | 186.8 |
| 117.0 | 15 | 85 | 0 | 9.0 | 16.0 | 200.9 |
| 118.0 | 12 | 88 | 0 | 8.0 | 16.0 | 178.9 |
| 119.0 | 9 | 91 | 0 | 5.0 | 6.0 | 188.0 |
| 120.0 | 3 | 97 | 0 | 8.0 | 23.0 | 191.6 |
| 121.0 | 1 | 99 | 0 | 2.0 | 2.0 | 189.0 |
| 121.4 | 0 | 100 | 0 | 1.0 | 2.0 | 237.0 |
