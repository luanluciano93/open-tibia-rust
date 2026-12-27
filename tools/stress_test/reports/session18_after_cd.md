# Stress Test Report

## Configuration

| Parameter | Value |
|-----------|-------|
| Bots | 100 |
| Duration | 60 s |
| Ramp-up | 20 s |
| Ramp-down | 15 s |
| Host:Port | 127.0.0.1:7173 |
| Login URL | http://127.0.0.1:8765/ |
| Account prefix | `stress_bot_` |

## Summary

| Metric | Value |
|--------|-------|
| Wall time | 81.4 s |
| Bots spawned | 100 |
| Bots connected | 100 |
| Bots completed (clean) | 100 |
| Bots failed | 0 |
| Total actions | 3709 |
| Actions / sec | 45.6 |
| Total packets | 9675 |
| Total bytes | 629500 |
| Avg latency | 182.7 ms |
| p50 latency | 175 ms |
| p95 latency | 251 ms |
| p99 latency | 321 ms |
| Max latency | 1957 ms |

## Errors

| Kind | Count |
|------|-------|
| timeout | 11 |

## Actions by kind

| Action | Count |
|--------|-------|
| fight_mode | 203 |
| look_around | 383 |
| request_channels | 193 |
| say | 736 |
| stop_auto_walk | 195 |
| turn | 407 |
| walk | 1592 |

## Timeline (samples: 83)

| t (s) | connected | completed | failed | actions/s | packets/s | avg lat (ms) |
|-------|-----------|-----------|--------|-----------|-----------|--------------|
| 0.0 | 0 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 1.0 | 5 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 2.0 | 10 | 0 | 0 | 1.0 | 0.0 | 0.0 |
| 3.0 | 15 | 0 | 0 | 4.0 | 4.0 | 186.2 |
| 4.0 | 20 | 0 | 0 | 5.0 | 6.0 | 176.5 |
| 5.0 | 25 | 0 | 0 | 11.0 | 33.0 | 170.4 |
| 6.0 | 29 | 0 | 0 | 15.0 | 13.0 | 188.1 |
| 7.0 | 34 | 0 | 0 | 15.0 | 41.0 | 189.1 |
| 8.0 | 39 | 0 | 0 | 16.0 | 26.0 | 181.9 |
| 9.0 | 44 | 0 | 0 | 20.0 | 124.0 | 199.9 |
| ... | ... | ... | ... | ... | ... | ... |
| 73.0 | 100 | 0 | 0 | 55.0 | 93.0 | 172.3 |
| 74.0 | 100 | 0 | 0 | 55.0 | 161.0 | 196.1 |
| 75.0 | 100 | 0 | 0 | 52.0 | 89.0 | 180.4 |
| 76.0 | 76 | 24 | 0 | 59.0 | 108.0 | 184.8 |
| 77.0 | 43 | 57 | 0 | 40.0 | 156.0 | 222.9 |
| 78.0 | 15 | 85 | 0 | 29.0 | 173.0 | 188.9 |
| 79.0 | 8 | 92 | 0 | 9.0 | 30.0 | 193.1 |
| 80.0 | 5 | 95 | 0 | 3.0 | 4.0 | 176.7 |
| 81.0 | 3 | 97 | 0 | 3.0 | 2.0 | 164.5 |
| 81.4 | 0 | 100 | 0 | 2.0 | 4.0 | 175.5 |
