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
| Wall time | 120.3 s |
| Bots spawned | 100 |
| Bots connected | 100 |
| Bots completed (clean) | 100 |
| Bots failed | 0 |
| Total actions | 5091 |
| Actions / sec | 42.3 |
| Total packets | 45404 |
| Total bytes | 2192617 |
| Avg latency | 219.4 ms |
| p50 latency | 181 ms |
| p95 latency | 416 ms |
| p99 latency | 884 ms |
| Max latency | 1948 ms |

## Errors

| Kind | Count |
|------|-------|
| timeout | 64 |

## Actions by kind

| Action | Count |
|--------|-------|
| fight_mode | 283 |
| look_around | 530 |
| request_channels | 265 |
| say | 1012 |
| stop_auto_walk | 274 |
| turn | 557 |
| walk | 2170 |

## Timeline (samples: 122)

| t (s) | connected | completed | failed | actions/s | packets/s | avg lat (ms) |
|-------|-----------|-----------|--------|-----------|-----------|--------------|
| 0.0 | 0 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 1.0 | 4 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 2.0 | 7 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 3.0 | 10 | 0 | 0 | 3.0 | 3.0 | 191.5 |
| 4.0 | 13 | 0 | 0 | 5.0 | 8.0 | 176.8 |
| 5.0 | 17 | 0 | 0 | 4.0 | 8.0 | 180.6 |
| 6.0 | 20 | 0 | 0 | 11.0 | 16.0 | 193.3 |
| 7.0 | 23 | 0 | 0 | 9.0 | 15.0 | 175.1 |
| 8.0 | 27 | 0 | 0 | 15.0 | 16.0 | 190.7 |
| 9.0 | 30 | 0 | 0 | 13.0 | 21.0 | 187.2 |
| ... | ... | ... | ... | ... | ... | ... |
| 112.0 | 30 | 70 | 0 | 22.0 | 42.0 | 210.4 |
| 113.0 | 26 | 74 | 0 | 15.0 | 57.0 | 186.6 |
| 114.0 | 21 | 79 | 0 | 14.0 | 26.0 | 187.7 |
| 115.0 | 20 | 80 | 0 | 15.0 | 20.0 | 183.2 |
| 116.0 | 17 | 83 | 0 | 8.0 | 11.0 | 183.8 |
| 117.0 | 13 | 87 | 0 | 11.0 | 24.0 | 189.7 |
| 118.0 | 8 | 92 | 0 | 8.0 | 18.0 | 201.1 |
| 119.0 | 6 | 94 | 0 | 6.0 | 10.0 | 210.2 |
| 120.0 | 2 | 98 | 0 | 3.0 | 3.0 | 194.0 |
| 120.3 | 0 | 100 | 0 | 2.0 | 8.0 | 183.5 |
