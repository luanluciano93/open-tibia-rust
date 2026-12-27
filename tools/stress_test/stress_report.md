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
| Wall time | 78.2 s |
| Bots spawned | 100 |
| Bots connected | 100 |
| Bots completed (clean) | 100 |
| Bots failed | 0 |
| Total actions | 3772 |
| Actions / sec | 48.2 |
| Total packets | 19808 |
| Total bytes | 920344 |
| Avg latency | 208.0 ms |
| p50 latency | 178 ms |
| p95 latency | 383 ms |
| p99 latency | 749 ms |
| Max latency | 1874 ms |

## Errors

| Kind | Count |
|------|-------|
| timeout | 9 |

## Actions by kind

| Action | Count |
|--------|-------|
| fight_mode | 202 |
| look_around | 393 |
| request_channels | 195 |
| say | 757 |
| stop_auto_walk | 200 |
| turn | 414 |
| walk | 1611 |

## Timeline (samples: 80)

| t (s) | connected | completed | failed | actions/s | packets/s | avg lat (ms) |
|-------|-----------|-----------|--------|-----------|-----------|--------------|
| 0.0 | 0 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 1.0 | 7 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 2.0 | 13 | 0 | 0 | 1.0 | 0.0 | 0.0 |
| 3.0 | 19 | 0 | 0 | 6.0 | 9.0 | 177.2 |
| 4.0 | 25 | 0 | 0 | 7.0 | 19.0 | 213.0 |
| 5.0 | 32 | 0 | 0 | 13.0 | 28.0 | 172.5 |
| 6.0 | 38 | 0 | 0 | 18.0 | 23.0 | 175.5 |
| 7.0 | 44 | 0 | 0 | 14.0 | 20.0 | 175.3 |
| 8.0 | 50 | 0 | 0 | 27.0 | 29.0 | 176.9 |
| 9.0 | 57 | 0 | 0 | 27.0 | 33.0 | 178.5 |
| ... | ... | ... | ... | ... | ... | ... |
| 70.0 | 100 | 0 | 0 | 48.0 | 158.0 | 189.8 |
| 71.0 | 100 | 0 | 0 | 59.0 | 306.0 | 207.8 |
| 72.0 | 100 | 0 | 0 | 48.0 | 136.0 | 182.6 |
| 73.0 | 100 | 0 | 0 | 64.0 | 246.0 | 204.2 |
| 74.0 | 100 | 0 | 0 | 49.0 | 180.0 | 192.5 |
| 75.0 | 100 | 0 | 0 | 47.0 | 267.0 | 205.0 |
| 76.0 | 64 | 36 | 0 | 57.0 | 177.0 | 179.7 |
| 77.0 | 18 | 82 | 0 | 41.0 | 398.0 | 244.5 |
| 78.0 | 2 | 98 | 0 | 12.0 | 123.0 | 196.9 |
| 78.2 | 0 | 100 | 0 | 0.0 | 59.0 | 1670.0 |
