# Stress Test Report

## Configuration

| Parameter | Value |
|-----------|-------|
| Bots | 10 |
| Duration | 30 s |
| Ramp-up | 5 s |
| Ramp-down | 3 s |
| Host:Port | 127.0.0.1:7173 |
| Login URL | http://127.0.0.1:8765/ |
| Account prefix | `stress_bot_` |

## Summary

| Metric | Value |
|--------|-------|
| Wall time | 35.6 s |
| Bots spawned | 10 |
| Bots connected | 10 |
| Bots completed (clean) | 10 |
| Bots failed | 0 |
| Total actions | 155 |
| Actions / sec | 4.4 |
| Total packets | 1724 |
| Total bytes | 51956 |
| Avg latency | 211.9 ms |
| p50 latency | 184 ms |
| p95 latency | 350 ms |
| p99 latency | 439 ms |
| Max latency | 549 ms |

## Errors

| Kind | Count |
|------|-------|
| actionsend | 15 |

## Actions by kind

| Action | Count |
|--------|-------|
| fight_mode | 14 |
| look_around | 21 |
| request_channels | 8 |
| say | 24 |
| stop_auto_walk | 5 |
| turn | 11 |
| walk | 72 |

## Timeline (samples: 37)

| t (s) | connected | completed | failed | actions/s | packets/s | avg lat (ms) |
|-------|-----------|-----------|--------|-----------|-----------|--------------|
| 0.0 | 0 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 1.0 | 2 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 2.0 | 4 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 3.0 | 6 | 0 | 0 | 2.0 | 6.0 | 266.0 |
| 4.0 | 8 | 0 | 0 | 1.0 | 12.0 | 213.0 |
| 5.0 | 10 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 6.0 | 10 | 0 | 0 | 7.0 | 45.0 | 179.0 |
| 7.0 | 10 | 0 | 0 | 4.0 | 28.0 | 217.5 |
| 8.0 | 10 | 0 | 0 | 4.0 | 76.0 | 220.8 |
| 9.0 | 10 | 0 | 0 | 7.0 | 83.0 | 211.0 |
| ... | ... | ... | ... | ... | ... | ... |
| 27.0 | 10 | 0 | 0 | 5.0 | 57.0 | 169.8 |
| 28.0 | 10 | 0 | 0 | 7.0 | 61.0 | 190.1 |
| 29.0 | 10 | 0 | 0 | 5.0 | 38.0 | 187.2 |
| 30.0 | 10 | 0 | 0 | 6.0 | 41.0 | 172.8 |
| 31.0 | 10 | 0 | 0 | 6.0 | 113.0 | 212.4 |
| 32.0 | 10 | 0 | 0 | 5.0 | 75.0 | 206.4 |
| 33.0 | 10 | 0 | 0 | 4.0 | 53.0 | 195.8 |
| 34.0 | 6 | 4 | 0 | 4.0 | 37.0 | 244.8 |
| 35.0 | 3 | 7 | 0 | 4.0 | 43.0 | 177.0 |
| 35.6 | 0 | 10 | 0 | 2.0 | 53.0 | 245.3 |
