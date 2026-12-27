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
| Wall time | 121.1 s |
| Bots spawned | 100 |
| Bots connected | 100 |
| Bots completed (clean) | 100 |
| Bots failed | 0 |
| Total actions | 5181 |
| Actions / sec | 42.8 |
| Total packets | 35161 |
| Total bytes | 2298259 |
| Avg latency | 202.9 ms |
| p50 latency | 175 ms |
| p95 latency | 328 ms |
| p99 latency | 770 ms |
| Max latency | 1863 ms |

## Errors

| Kind | Count |
|------|-------|
| timeout | 10 |

## Actions by kind

| Action | Count |
|--------|-------|
| fight_mode | 286 |
| look_around | 531 |
| request_channels | 270 |
| say | 1023 |
| stop_auto_walk | 282 |
| turn | 567 |
| walk | 2222 |

## Timeline (samples: 123)

| t (s) | connected | completed | failed | actions/s | packets/s | avg lat (ms) |
|-------|-----------|-----------|--------|-----------|-----------|--------------|
| 0.0 | 0 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 1.0 | 4 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 2.0 | 7 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 3.0 | 10 | 0 | 0 | 3.0 | 3.0 | 183.0 |
| 4.0 | 13 | 0 | 0 | 5.0 | 7.0 | 181.2 |
| 5.0 | 17 | 0 | 0 | 3.0 | 6.0 | 202.0 |
| 6.0 | 20 | 0 | 0 | 11.0 | 14.0 | 173.7 |
| 7.0 | 23 | 0 | 0 | 10.0 | 12.0 | 180.3 |
| 8.0 | 26 | 0 | 0 | 13.0 | 18.0 | 184.8 |
| 9.0 | 29 | 0 | 0 | 14.0 | 17.0 | 177.8 |
| ... | ... | ... | ... | ... | ... | ... |
| 113.0 | 26 | 74 | 0 | 13.0 | 12.0 | 184.1 |
| 114.0 | 22 | 78 | 0 | 16.0 | 22.0 | 184.4 |
| 115.0 | 20 | 80 | 0 | 10.0 | 12.0 | 179.6 |
| 116.0 | 17 | 83 | 0 | 13.0 | 16.0 | 180.2 |
| 117.0 | 13 | 87 | 0 | 12.0 | 17.0 | 186.2 |
| 118.0 | 11 | 89 | 0 | 6.0 | 13.0 | 180.2 |
| 119.0 | 8 | 92 | 0 | 7.0 | 20.0 | 167.0 |
| 120.0 | 4 | 96 | 0 | 5.0 | 10.0 | 186.4 |
| 121.0 | 1 | 99 | 0 | 4.0 | 2.0 | 196.0 |
| 121.1 | 0 | 100 | 0 | 0.0 | 1.0 | 173.0 |
