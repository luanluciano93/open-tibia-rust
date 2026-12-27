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
| Total actions | 4830 |
| Actions / sec | 40.0 |
| Total packets | 68723 |
| Total bytes | 2659220 |
| Avg latency | 276.1 ms |
| p50 latency | 191 ms |
| p95 latency | 746 ms |
| p99 latency | 1313 ms |
| Max latency | 2001 ms |

## Red Flags

- [WARN] p99 latency > 1s (1313 ms)
- [WARN] p95 latency > 500ms (746 ms)

## Errors

| Kind | Count |
|------|-------|
| timeout | 146 |

## Actions by kind

| Action | Count |
|--------|-------|
| fight_mode | 271 |
| look_around | 495 |
| request_channels | 244 |
| say | 971 |
| stop_auto_walk | 260 |
| turn | 531 |
| walk | 2058 |

## Timeline (samples: 122)

| t (s) | connected | completed | failed | actions/s | packets/s | avg lat (ms) |
|-------|-----------|-----------|--------|-----------|-----------|--------------|
| 0.0 | 0 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 1.0 | 4 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 2.0 | 7 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 3.0 | 10 | 0 | 0 | 3.0 | 4.0 | 197.0 |
| 4.0 | 13 | 0 | 0 | 5.0 | 5.0 | 176.8 |
| 5.0 | 17 | 0 | 0 | 4.0 | 4.0 | 176.3 |
| 6.0 | 20 | 0 | 0 | 10.0 | 43.0 | 211.0 |
| 7.0 | 23 | 0 | 0 | 8.0 | 52.0 | 202.2 |
| 8.0 | 26 | 0 | 0 | 12.0 | 107.0 | 193.3 |
| 9.0 | 30 | 0 | 0 | 15.0 | 35.0 | 182.8 |
| ... | ... | ... | ... | ... | ... | ... |
| 112.0 | 31 | 69 | 0 | 23.0 | 39.0 | 190.4 |
| 113.0 | 27 | 73 | 0 | 11.0 | 19.0 | 180.6 |
| 114.0 | 23 | 77 | 0 | 15.0 | 31.0 | 179.7 |
| 115.0 | 20 | 80 | 0 | 11.0 | 35.0 | 216.6 |
| 116.0 | 17 | 83 | 0 | 13.0 | 24.0 | 182.6 |
| 117.0 | 13 | 87 | 0 | 10.0 | 29.0 | 183.6 |
| 118.0 | 12 | 88 | 0 | 7.0 | 12.0 | 197.2 |
| 119.0 | 8 | 92 | 0 | 5.0 | 19.0 | 187.0 |
| 120.0 | 5 | 95 | 0 | 6.0 | 10.0 | 225.0 |
| 120.7 | 0 | 100 | 0 | 3.0 | 32.0 | 285.4 |
