# Stress Test Report

## Configuration

| Parameter | Value |
|-----------|-------|
| Bots | 100 |
| Duration | 60 s |
| Ramp-up | 15 s |
| Ramp-down | 15 s |
| Host:Port | 127.0.0.1:7173 |
| Login URL | http://127.0.0.1:8765/ |
| Account prefix | `stress_bot_` |

## Summary

| Metric | Value |
|--------|-------|
| Wall time | 79.2 s |
| Bots spawned | 100 |
| Bots connected | 100 |
| Bots completed (clean) | 100 |
| Bots failed | 0 |
| Total actions | 3037 |
| Actions / sec | 38.4 |
| Total packets | 82296 |
| Total bytes | 1868634 |
| Avg latency | 272.1 ms |
| p50 latency | 185 ms |
| p95 latency | 861 ms |
| p99 latency | 1696 ms |
| Max latency | 1999 ms |

## Red Flags

- [WARN] p99 latency > 1s (1696 ms)
- [WARN] p95 latency > 500ms (861 ms)

## Errors

| Kind | Count |
|------|-------|
| timeout | 526 |

## Actions by kind

| Action | Count |
|--------|-------|
| fight_mode | 161 |
| look_around | 335 |
| request_channels | 159 |
| say | 612 |
| stop_auto_walk | 157 |
| turn | 335 |
| walk | 1278 |

## Timeline (samples: 81)

| t (s) | connected | completed | failed | actions/s | packets/s | avg lat (ms) |
|-------|-----------|-----------|--------|-----------|-----------|--------------|
| 0.0 | 0 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 1.0 | 7 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 2.0 | 13 | 0 | 0 | 1.0 | 2.0 | 168.0 |
| 3.0 | 19 | 0 | 0 | 6.0 | 7.0 | 164.8 |
| 4.0 | 26 | 0 | 0 | 9.0 | 8.0 | 182.2 |
| 5.0 | 32 | 0 | 0 | 10.0 | 15.0 | 184.9 |
| 6.0 | 39 | 0 | 0 | 18.0 | 31.0 | 174.4 |
| 7.0 | 45 | 0 | 0 | 18.0 | 21.0 | 177.8 |
| 8.0 | 52 | 0 | 0 | 29.0 | 35.0 | 175.3 |
| 9.0 | 58 | 0 | 0 | 26.0 | 55.0 | 176.4 |
| ... | ... | ... | ... | ... | ... | ... |
| 71.0 | 100 | 0 | 0 | 49.0 | 1513.0 | 309.9 |
| 72.0 | 100 | 0 | 0 | 46.0 | 2824.0 | 318.5 |
| 73.0 | 100 | 0 | 0 | 48.0 | 1200.0 | 224.5 |
| 74.0 | 100 | 0 | 0 | 45.0 | 1583.0 | 366.9 |
| 75.0 | 100 | 0 | 0 | 39.0 | 1986.0 | 324.2 |
| 76.0 | 69 | 31 | 0 | 41.0 | 1359.0 | 303.4 |
| 77.0 | 26 | 74 | 0 | 37.0 | 4427.0 | 403.3 |
| 78.0 | 8 | 92 | 0 | 10.0 | 885.0 | 245.4 |
| 79.0 | 2 | 98 | 0 | 0.0 | 458.0 | 1504.0 |
| 79.2 | 0 | 100 | 0 | 0.0 | 0.0 | 0.0 |
