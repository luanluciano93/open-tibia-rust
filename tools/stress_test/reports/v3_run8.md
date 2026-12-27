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
| Total actions | 5219 |
| Actions / sec | 43.1 |
| Total packets | 24478 |
| Total bytes | 1720571 |
| Avg latency | 192.4 ms |
| p50 latency | 175 ms |
| p95 latency | 290 ms |
| p99 latency | 422 ms |
| Max latency | 1981 ms |

## Errors

| Kind | Count |
|------|-------|
| timeout | 13 |

## Actions by kind

| Action | Count |
|--------|-------|
| fight_mode | 290 |
| look_around | 535 |
| request_channels | 270 |
| say | 1039 |
| stop_auto_walk | 286 |
| turn | 571 |
| walk | 2228 |

## Timeline (samples: 122)

| t (s) | connected | completed | failed | actions/s | packets/s | avg lat (ms) |
|-------|-----------|-----------|--------|-----------|-----------|--------------|
| 0.0 | 0 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 1.0 | 4 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 2.0 | 7 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 3.0 | 10 | 0 | 0 | 3.0 | 3.0 | 189.0 |
| 4.0 | 13 | 0 | 0 | 5.0 | 7.0 | 184.2 |
| 5.0 | 16 | 0 | 0 | 4.0 | 5.0 | 184.5 |
| 6.0 | 20 | 0 | 0 | 10.0 | 9.0 | 182.7 |
| 7.0 | 23 | 0 | 0 | 10.0 | 7.0 | 169.4 |
| 8.0 | 26 | 0 | 0 | 14.0 | 29.0 | 187.9 |
| 9.0 | 29 | 0 | 0 | 13.0 | 25.0 | 187.5 |
| ... | ... | ... | ... | ... | ... | ... |
| 112.0 | 30 | 70 | 0 | 18.0 | 30.0 | 189.7 |
| 113.0 | 27 | 73 | 0 | 19.0 | 17.0 | 181.1 |
| 114.0 | 23 | 77 | 0 | 13.0 | 18.0 | 199.9 |
| 115.0 | 20 | 80 | 0 | 13.0 | 17.0 | 186.5 |
| 116.0 | 18 | 82 | 0 | 14.0 | 20.0 | 200.4 |
| 117.0 | 13 | 87 | 0 | 8.0 | 13.0 | 199.2 |
| 118.0 | 12 | 88 | 0 | 9.0 | 8.0 | 178.0 |
| 119.0 | 8 | 92 | 0 | 6.0 | 16.0 | 178.1 |
| 120.0 | 5 | 95 | 0 | 6.0 | 9.0 | 183.2 |
| 121.0 | 0 | 100 | 0 | 4.0 | 11.0 | 210.2 |
