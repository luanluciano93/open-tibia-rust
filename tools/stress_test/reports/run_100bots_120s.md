# Stress Test Report

## Configuration

| Parameter | Value |
|-----------|-------|
| Bots | 100 |
| Duration | 120 s |
| Ramp-up | 30 s |
| Ramp-down | 15 s |
| Host:Port | 127.0.0.1:7173 |
| Login URL | http://127.0.0.1:8765/ |
| Account prefix | `stress_bot_` |

## Summary

| Metric | Value |
|--------|-------|
| Wall time | 95.0 s |
| Bots spawned | 100 |
| Bots connected | 100 |
| Bots completed (clean) | 0 |
| Bots failed | 100 |
| Total actions | 3050 |
| Actions / sec | 32.1 |
| Total packets | 155623 |
| Total bytes | 3140148 |
| Avg latency | 527.8 ms |
| p50 latency | 380 ms |
| p95 latency | 1417 ms |
| p99 latency | 1777 ms |
| Max latency | 2008 ms |

## Red Flags

- [WARN] 100 bot(s) failed (100.0% failure rate)
- [WARN] p99 latency > 1s (1777 ms)
- [WARN] p95 latency > 500ms (1417 ms)

## Errors

| Kind | Count |
|------|-------|
| actionsend | 171 |
| tcpdisconnect | 100 |
| timeout | 60 |

## Actions by kind

| Action | Count |
|--------|-------|
| fight_mode | 176 |
| look_around | 342 |
| request_channels | 171 |
| say | 639 |
| stop_auto_walk | 166 |
| turn | 180 |
| walk | 1376 |

## Timeline (samples: 97)

| t (s) | connected | completed | failed | actions/s | packets/s | avg lat (ms) |
|-------|-----------|-----------|--------|-----------|-----------|--------------|
| 0.0 | 0 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 1.0 | 4 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 2.0 | 7 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 3.0 | 10 | 0 | 0 | 2.0 | 4.0 | 166.0 |
| 4.0 | 13 | 0 | 0 | 5.0 | 21.0 | 192.0 |
| 5.0 | 17 | 0 | 0 | 3.0 | 16.0 | 262.7 |
| 6.0 | 20 | 0 | 0 | 3.0 | 31.0 | 211.6 |
| 7.0 | 23 | 0 | 0 | 8.0 | 51.0 | 214.6 |
| 8.0 | 26 | 0 | 0 | 4.0 | 45.0 | 195.2 |
| 9.0 | 30 | 0 | 0 | 6.0 | 58.0 | 195.2 |
| ... | ... | ... | ... | ... | ... | ... |
| 87.0 | 100 | 0 | 0 | 39.0 | 716.0 | 340.5 |
| 88.0 | 100 | 0 | 0 | 46.0 | 1030.0 | 449.6 |
| 89.0 | 100 | 0 | 0 | 31.0 | 5631.0 | 862.3 |
| 90.0 | 100 | 0 | 0 | 42.0 | 666.0 | 258.1 |
| 91.0 | 100 | 0 | 0 | 61.0 | 960.0 | 413.5 |
| 92.0 | 28 | 0 | 72 | 3.0 | 352.0 | 466.5 |
| 93.0 | 9 | 0 | 91 | 0.0 | 0.0 | 0.0 |
| 94.0 | 3 | 0 | 97 | 0.0 | 0.0 | 0.0 |
| 95.0 | 1 | 0 | 99 | 0.0 | 0.0 | 0.0 |
| 95.0 | 0 | 0 | 100 | 0.0 | 0.0 | 0.0 |
