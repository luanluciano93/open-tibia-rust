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
| Total actions | 5231 |
| Actions / sec | 43.3 |
| Total packets | 25687 |
| Total bytes | 1715758 |
| Avg latency | 195.7 ms |
| p50 latency | 175 ms |
| p95 latency | 297 ms |
| p99 latency | 569 ms |
| Max latency | 2006 ms |

## Errors

| Kind | Count |
|------|-------|
| timeout | 2 |

## Actions by kind

| Action | Count |
|--------|-------|
| fight_mode | 290 |
| look_around | 538 |
| request_channels | 272 |
| say | 1033 |
| stop_auto_walk | 288 |
| turn | 569 |
| walk | 2241 |

## Timeline (samples: 122)

| t (s) | connected | completed | failed | actions/s | packets/s | avg lat (ms) |
|-------|-----------|-----------|--------|-----------|-----------|--------------|
| 0.0 | 0 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 1.0 | 4 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 2.0 | 7 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 3.0 | 10 | 0 | 0 | 4.0 | 4.0 | 196.5 |
| 4.0 | 13 | 0 | 0 | 4.0 | 10.0 | 175.5 |
| 5.0 | 17 | 0 | 0 | 4.0 | 2.0 | 202.0 |
| 6.0 | 20 | 0 | 0 | 9.0 | 10.0 | 185.8 |
| 7.0 | 23 | 0 | 0 | 10.0 | 8.0 | 188.4 |
| 8.0 | 26 | 0 | 0 | 14.0 | 20.0 | 178.9 |
| 9.0 | 29 | 0 | 0 | 16.0 | 18.0 | 192.7 |
| ... | ... | ... | ... | ... | ... | ... |
| 112.0 | 30 | 70 | 0 | 25.0 | 57.0 | 177.2 |
| 113.0 | 25 | 75 | 0 | 15.0 | 26.0 | 180.5 |
| 114.0 | 22 | 78 | 0 | 19.0 | 21.0 | 186.8 |
| 115.0 | 20 | 80 | 0 | 8.0 | 18.0 | 180.2 |
| 116.0 | 15 | 85 | 0 | 14.0 | 19.0 | 183.7 |
| 117.0 | 14 | 86 | 0 | 9.0 | 13.0 | 181.8 |
| 118.0 | 13 | 87 | 0 | 8.0 | 10.0 | 173.9 |
| 119.0 | 8 | 92 | 0 | 6.0 | 12.0 | 191.5 |
| 120.0 | 2 | 98 | 0 | 6.0 | 14.0 | 186.1 |
| 120.7 | 0 | 100 | 0 | 2.0 | 4.0 | 187.5 |
