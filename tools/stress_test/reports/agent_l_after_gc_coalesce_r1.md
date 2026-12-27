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
| Total actions | 5223 |
| Actions / sec | 43.2 |
| Total packets | 22762 |
| Total bytes | 1266096 |
| Avg latency | 196.7 ms |
| p50 latency | 176 ms |
| p95 latency | 310 ms |
| p99 latency | 626 ms |
| Max latency | 1871 ms |

## Errors

| Kind | Count |
|------|-------|
| timeout | 29 |

## Actions by kind

| Action | Count |
|--------|-------|
| fight_mode | 288 |
| look_around | 540 |
| request_channels | 268 |
| say | 1031 |
| stop_auto_walk | 288 |
| turn | 566 |
| walk | 2242 |

## Timeline (samples: 122)

| t (s) | connected | completed | failed | actions/s | packets/s | avg lat (ms) |
|-------|-----------|-----------|--------|-----------|-----------|--------------|
| 0.0 | 0 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 1.0 | 4 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 2.0 | 7 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 3.0 | 10 | 0 | 0 | 3.0 | 3.0 | 192.0 |
| 4.0 | 13 | 0 | 0 | 5.0 | 4.0 | 172.5 |
| 5.0 | 16 | 0 | 0 | 3.0 | 4.0 | 174.5 |
| 6.0 | 20 | 0 | 0 | 10.0 | 12.0 | 178.2 |
| 7.0 | 23 | 0 | 0 | 11.0 | 15.0 | 185.8 |
| 8.0 | 26 | 0 | 0 | 14.0 | 27.0 | 177.8 |
| 9.0 | 29 | 0 | 0 | 12.0 | 23.0 | 189.7 |
| ... | ... | ... | ... | ... | ... | ... |
| 112.0 | 29 | 71 | 0 | 20.0 | 32.0 | 175.9 |
| 113.0 | 27 | 73 | 0 | 18.0 | 20.0 | 172.0 |
| 114.0 | 22 | 78 | 0 | 15.0 | 24.0 | 174.9 |
| 115.0 | 21 | 79 | 0 | 13.0 | 15.0 | 193.7 |
| 116.0 | 18 | 82 | 0 | 14.0 | 28.0 | 190.7 |
| 117.0 | 14 | 86 | 0 | 9.0 | 17.0 | 189.7 |
| 118.0 | 13 | 87 | 0 | 9.0 | 19.0 | 192.3 |
| 119.0 | 8 | 92 | 0 | 7.0 | 19.0 | 176.2 |
| 120.0 | 4 | 96 | 0 | 5.0 | 7.0 | 175.0 |
| 121.0 | 0 | 100 | 0 | 3.0 | 4.0 | 193.0 |
