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
| Total actions | 5235 |
| Actions / sec | 43.3 |
| Total packets | 21462 |
| Total bytes | 1661760 |
| Avg latency | 187.8 ms |
| p50 latency | 174 ms |
| p95 latency | 281 ms |
| p99 latency | 392 ms |
| Max latency | 1368 ms |

## Errors

| Kind | Count |
|------|-------|
| timeout | 13 |

## Actions by kind

| Action | Count |
|--------|-------|
| fight_mode | 291 |
| look_around | 540 |
| request_channels | 269 |
| say | 1039 |
| stop_auto_walk | 286 |
| turn | 572 |
| walk | 2238 |

## Timeline (samples: 123)

| t (s) | connected | completed | failed | actions/s | packets/s | avg lat (ms) |
|-------|-----------|-----------|--------|-----------|-----------|--------------|
| 0.0 | 0 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 1.0 | 4 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 2.0 | 7 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 3.0 | 10 | 0 | 0 | 3.0 | 4.0 | 194.3 |
| 4.0 | 13 | 0 | 0 | 5.0 | 8.0 | 201.0 |
| 5.0 | 17 | 0 | 0 | 4.0 | 2.0 | 181.5 |
| 6.0 | 20 | 0 | 0 | 9.0 | 13.0 | 196.9 |
| 7.0 | 23 | 0 | 0 | 11.0 | 11.0 | 180.9 |
| 8.0 | 26 | 0 | 0 | 13.0 | 19.0 | 202.1 |
| 9.0 | 29 | 0 | 0 | 14.0 | 26.0 | 177.5 |
| ... | ... | ... | ... | ... | ... | ... |
| 113.0 | 27 | 73 | 0 | 16.0 | 20.0 | 180.1 |
| 114.0 | 22 | 78 | 0 | 16.0 | 19.0 | 175.7 |
| 115.0 | 21 | 79 | 0 | 12.0 | 19.0 | 182.8 |
| 116.0 | 19 | 81 | 0 | 12.0 | 21.0 | 191.7 |
| 117.0 | 14 | 86 | 0 | 10.0 | 12.0 | 190.9 |
| 118.0 | 10 | 90 | 0 | 10.0 | 14.0 | 191.4 |
| 119.0 | 8 | 92 | 0 | 5.0 | 10.0 | 182.3 |
| 120.0 | 5 | 95 | 0 | 7.0 | 9.0 | 172.2 |
| 121.0 | 1 | 99 | 0 | 3.0 | 7.0 | 184.0 |
| 121.0 | 0 | 100 | 0 | 0.0 | 2.0 | 187.0 |
