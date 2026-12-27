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
| Total actions | 5061 |
| Actions / sec | 41.9 |
| Total packets | 53176 |
| Total bytes | 3042801 |
| Avg latency | 238.8 ms |
| p50 latency | 183 ms |
| p95 latency | 525 ms |
| p99 latency | 1055 ms |
| Max latency | 1977 ms |

## Red Flags

- [WARN] p99 latency > 1s (1055 ms)
- [WARN] p95 latency > 500ms (525 ms)

## Errors

| Kind | Count |
|------|-------|
| timeout | 50 |

## Actions by kind

| Action | Count |
|--------|-------|
| fight_mode | 283 |
| look_around | 519 |
| request_channels | 261 |
| say | 1013 |
| stop_auto_walk | 277 |
| turn | 548 |
| walk | 2160 |

## Timeline (samples: 122)

| t (s) | connected | completed | failed | actions/s | packets/s | avg lat (ms) |
|-------|-----------|-----------|--------|-----------|-----------|--------------|
| 0.0 | 0 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 1.0 | 4 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 2.0 | 7 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 3.0 | 10 | 0 | 0 | 4.0 | 6.0 | 176.7 |
| 4.0 | 13 | 0 | 0 | 4.0 | 6.0 | 178.2 |
| 5.0 | 17 | 0 | 0 | 4.0 | 6.0 | 194.0 |
| 6.0 | 20 | 0 | 0 | 10.0 | 13.0 | 185.3 |
| 7.0 | 23 | 0 | 0 | 9.0 | 11.0 | 181.4 |
| 8.0 | 26 | 0 | 0 | 15.0 | 13.0 | 180.0 |
| 9.0 | 29 | 0 | 0 | 13.0 | 18.0 | 177.8 |
| ... | ... | ... | ... | ... | ... | ... |
| 112.0 | 30 | 70 | 0 | 23.0 | 24.0 | 184.1 |
| 113.0 | 28 | 72 | 0 | 13.0 | 111.0 | 208.4 |
| 114.0 | 23 | 77 | 0 | 23.0 | 63.0 | 174.6 |
| 115.0 | 23 | 77 | 0 | 8.0 | 18.0 | 186.3 |
| 116.0 | 18 | 82 | 0 | 14.0 | 55.0 | 194.2 |
| 117.0 | 15 | 85 | 0 | 11.0 | 38.0 | 213.8 |
| 118.0 | 11 | 89 | 0 | 6.0 | 10.0 | 171.8 |
| 119.0 | 7 | 93 | 0 | 10.0 | 14.0 | 196.8 |
| 120.0 | 5 | 95 | 0 | 5.0 | 40.0 | 306.2 |
| 120.7 | 0 | 100 | 0 | 2.0 | 24.0 | 300.2 |
