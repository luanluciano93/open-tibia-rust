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
| Wall time | 120.8 s |
| Bots spawned | 100 |
| Bots connected | 100 |
| Bots completed (clean) | 100 |
| Bots failed | 0 |
| Total actions | 5263 |
| Actions / sec | 43.6 |
| Total packets | 20491 |
| Total bytes | 1517393 |
| Avg latency | 189.7 ms |
| p50 latency | 175 ms |
| p95 latency | 284 ms |
| p99 latency | 377 ms |
| Max latency | 1959 ms |

## Actions by kind

| Action | Count |
|--------|-------|
| fight_mode | 291 |
| look_around | 545 |
| request_channels | 275 |
| say | 1041 |
| stop_auto_walk | 288 |
| turn | 573 |
| walk | 2250 |

## Timeline (samples: 122)

| t (s) | connected | completed | failed | actions/s | packets/s | avg lat (ms) |
|-------|-----------|-----------|--------|-----------|-----------|--------------|
| 0.0 | 0 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 1.0 | 4 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 2.0 | 7 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 3.0 | 10 | 0 | 0 | 2.0 | 3.0 | 172.5 |
| 4.0 | 13 | 0 | 0 | 6.0 | 6.0 | 175.4 |
| 5.0 | 17 | 0 | 0 | 4.0 | 5.0 | 167.6 |
| 6.0 | 20 | 0 | 0 | 11.0 | 12.0 | 175.4 |
| 7.0 | 23 | 0 | 0 | 9.0 | 23.0 | 185.8 |
| 8.0 | 26 | 0 | 0 | 14.0 | 31.0 | 175.8 |
| 9.0 | 30 | 0 | 0 | 13.0 | 19.0 | 180.0 |
| ... | ... | ... | ... | ... | ... | ... |
| 112.0 | 30 | 70 | 0 | 23.0 | 38.0 | 180.5 |
| 113.0 | 27 | 73 | 0 | 13.0 | 25.0 | 177.0 |
| 114.0 | 22 | 78 | 0 | 22.0 | 36.0 | 196.3 |
| 115.0 | 21 | 79 | 0 | 7.0 | 17.0 | 195.6 |
| 116.0 | 20 | 80 | 0 | 15.0 | 28.0 | 201.9 |
| 117.0 | 13 | 87 | 0 | 8.0 | 19.0 | 187.7 |
| 118.0 | 11 | 89 | 0 | 11.0 | 26.0 | 192.0 |
| 119.0 | 8 | 92 | 0 | 5.0 | 4.0 | 173.7 |
| 120.0 | 4 | 96 | 0 | 6.0 | 11.0 | 184.6 |
| 120.8 | 0 | 100 | 0 | 2.0 | 3.0 | 177.3 |
