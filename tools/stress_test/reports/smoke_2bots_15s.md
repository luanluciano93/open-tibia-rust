# Stress Test Report

## Configuration

| Parameter | Value |
|-----------|-------|
| Bots | 2 |
| Duration | 15 s |
| Ramp-up | 3 s |
| Ramp-down | 2 s |
| Host:Port | 127.0.0.1:7173 |
| Login URL | http://127.0.0.1:8765/ |
| Account prefix | `stress_bot_` |

## Summary

| Metric | Value |
|--------|-------|
| Wall time | 18.3 s |
| Bots spawned | 2 |
| Bots connected | 2 |
| Bots completed (clean) | 2 |
| Bots failed | 0 |
| Total actions | 14 |
| Actions / sec | 0.8 |
| Total packets | 62 |
| Total bytes | 4203 |
| Avg latency | 194.1 ms |
| p50 latency | 199 ms |
| p95 latency | 217 ms |
| p99 latency | 218 ms |
| Max latency | 218 ms |

## Errors

| Kind | Count |
|------|-------|
| actionsend | 2 |

## Actions by kind

| Action | Count |
|--------|-------|
| say | 1 |
| turn | 3 |
| walk | 10 |

## Timeline (samples: 20)

| t (s) | connected | completed | failed | actions/s | packets/s | avg lat (ms) |
|-------|-----------|-----------|--------|-----------|-----------|--------------|
| 0.0 | 0 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 1.0 | 1 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 2.0 | 2 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 3.0 | 2 | 0 | 0 | 1.0 | 4.0 | 182.0 |
| 4.0 | 2 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 5.0 | 2 | 0 | 0 | 1.0 | 2.0 | 217.0 |
| 6.0 | 2 | 0 | 0 | 1.0 | 1.0 | 200.0 |
| 7.0 | 2 | 0 | 0 | 1.0 | 11.0 | 211.0 |
| 8.0 | 2 | 0 | 0 | 1.0 | 5.0 | 167.0 |
| 9.0 | 2 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 10.0 | 2 | 0 | 0 | 2.0 | 10.0 | 185.5 |
| 11.0 | 2 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 12.0 | 2 | 0 | 0 | 2.0 | 6.0 | 201.5 |
| 13.0 | 2 | 0 | 0 | 1.0 | 1.0 | 200.0 |
| 14.0 | 2 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 15.0 | 2 | 0 | 0 | 1.0 | 7.0 | 167.0 |
| 16.0 | 2 | 0 | 0 | 0.0 | 0.0 | 0.0 |
| 17.0 | 2 | 0 | 0 | 1.0 | 2.0 | 218.0 |
| 18.0 | 1 | 1 | 0 | 1.0 | 7.0 | 184.0 |
| 18.3 | 0 | 2 | 0 | 1.0 | 6.0 | 198.0 |
