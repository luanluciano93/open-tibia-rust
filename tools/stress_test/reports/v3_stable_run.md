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
| Total actions | 5250 |
| Actions / sec | 43.3 |
| Total packets | 20330 |
| Total bytes | 1248717 |
| Avg latency | 188.6 ms |
| p50 latency | 175 ms |
| p95 latency | 281 ms |
| p99 latency | 415 ms |
| Max latency | 1711 ms |

## Errors

| Kind | Count |
|------|-------|
| timeout | 2 |

## Actions by kind

| Action | Count |
|--------|-------|
| fight_mode | 287 |
| look_around | 542 |
| request_channels | 270 |
| say | 1043 |
| stop_auto_walk | 290 |
| turn | 565 |
| walk | 2253 |

## Timeline (samples: 123)

| t (s) | connected | completed | failed | actions/s | packets/s | avg lat (ms) |
|-------|-----------|-----------|--------|-----------|-----------|--------------|
| 0.0 | 0 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 1.0 | 4 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 2.0 | 7 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 3.0 | 10 | 0 | 0 | 4.0 | 6.0 | 173.7 |
| 4.0 | 13 | 0 | 0 | 4.0 | 8.0 | 179.6 |
| 5.0 | 17 | 0 | 0 | 3.0 | 3.0 | 183.0 |
| 6.0 | 20 | 0 | 0 | 10.0 | 10.0 | 174.6 |
| 7.0 | 23 | 0 | 0 | 12.0 | 13.0 | 172.4 |
| 8.0 | 26 | 0 | 0 | 13.0 | 20.0 | 186.6 |
| 9.0 | 29 | 0 | 0 | 14.0 | 10.0 | 180.6 |
| ... | ... | ... | ... | ... | ... | ... |
| 113.0 | 27 | 73 | 0 | 16.0 | 23.0 | 171.5 |
| 114.0 | 22 | 78 | 0 | 14.0 | 24.0 | 185.9 |
| 115.0 | 21 | 79 | 0 | 11.0 | 29.0 | 187.8 |
| 116.0 | 19 | 81 | 0 | 13.0 | 20.0 | 181.5 |
| 117.0 | 14 | 86 | 0 | 9.0 | 15.0 | 186.5 |
| 118.0 | 10 | 90 | 0 | 12.0 | 32.0 | 192.3 |
| 119.0 | 7 | 93 | 0 | 4.0 | 7.0 | 175.2 |
| 120.0 | 3 | 97 | 0 | 6.0 | 12.0 | 172.0 |
| 121.0 | 1 | 99 | 0 | 1.0 | 7.0 | 181.7 |
| 121.2 | 0 | 100 | 0 | 1.0 | 2.0 | 170.0 |
