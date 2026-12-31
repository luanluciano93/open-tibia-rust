# stress_test

Stress-test harness for the Open Tibia Rust server. Simulates N concurrent bot
players executing weighted-random actions while collecting latency, throughput
and stability metrics. Produces a JSON timeline + a markdown summary.

## What it does

- One `tokio::task` per bot
- Per-bot state machine: `LOGIN → loop(IDLE → random action) → LOGOUT`
- Weighted random actions (walk 40%, say 20%, turn 10%, look 10%, channels 5%,
  stop_auto_walk 5%, fight_mode 5%, idle 5%)
- Its own `Connection` (HTTP login + TCP + XTEA + zlib), in `src/connection.rs`
- Single-task `Aggregator` consumes bot events via mpsc and emits a timeline
  sample every 1s (configurable)
- Output: `<prefix>.json` (full dump) + `<prefix>.md` (human-readable)

## Prerequisites

1. **Build the server** and start it listening on `7173` with HTTP login on
   port 80 (or override via CLI flags).
2. **Seed the DB** with the bot accounts:
   ```bash
   mysql -u root -p crystalserver < tools/stress_test/scripts/seed_stress_bots.sql
   ```
   This creates 300 accounts/chars `stress_bot_001..stress_bot_300`, all
   knights level 50, password `test`, scattered around Thais temple.
   Edit the `CALL seed_stress_bots(300);` line to change the count.
3. **Build the stress_test binary**:
   ```bash
   cd tools/stress_test
   cargo build --release
   ```

## Running

```bash
# Quick smoke test (1 bot, 30s)
./target/release/stress_test --bots 1 --duration 30 --ramp-up 0

# Full run (100 bots, 2 min steady state)
./target/release/stress_test \
    --bots 100 \
    --duration 120 \
    --ramp-up 30 \
    --output /tmp/stress_100bots

# Or use the wrapper script
BOTS=100 DURATION=120 ./scripts/run_stress.sh

# Bots spread among the monsters of the map, casting area spells
python3 scripts/scatter_bots.py ../../data-global/world/world-monster.xml 200 \
    | mysql -u root -p crystalserver
./target/release/stress_test --bots 200 --duration 60 --hunt
```

`scatter_bots.py` changes the level, health and place of the `stress_bot_*`
characters: use it only on a test database. It takes a seed after the count.

To compare two servers, play each of several seeds on both. The same seed is the same
match, so repeating it says little about the others.

### CLI flags

| Flag | Default | Description |
|------|---------|-------------|
| `--host` | `127.0.0.1` | Game server host |
| `--port` | `7173` | Game server TCP port |
| `--login-url` | `http://127.0.0.1/logintoken.php` | Znote AAC login endpoint |
| `--bots` | `50` | Number of concurrent bots |
| `--duration` | `60` | Steady-state duration (seconds) |
| `--ramp-up` | `30` | Time window to spawn all bots gradually |
| `--ramp-down` | `15` | Tail of the run where newer bots get shorter sessions |
| `--account-prefix` | `stress_bot_` | Chars named `<prefix>NNN` (3-digit padded) |
| `--password` | `test` | Shared password |
| `--start-id` | `1` | First bot id (useful for distributed runs) |
| `--min-think-ms` | `500` | Min wait between actions |
| `--max-think-ms` | `2500` | Max wait between actions |
| `--drain-quiet-ms` | `150` | Quiet window for response packet drain |
| `--sample-ms` | `1000` | Timeline sample interval |
| `--hunt` | off | Say attack spells instead of small talk |
| `--seed` | 0 | Which actions the bots choose; the same number repeats them |
| `--output` | `stress_report` | Path prefix for `.json` / `.md` |
| `--server-name` | `Crystal` | Handshake prefix (must match config.lua) |

### Ctrl+C

Graceful cancellation: Ctrl+C triggers a `watch` channel that every bot
observes. Bots drop their connection and report `FinishReason::Cancelled`.
The aggregator still writes a partial report on the way out.

## Report output

**`stress_report.json`** — full machine-readable dump:

```json
{
  "config": { "n_bots": 100, "duration_s": 120, ... },
  "summary": {
    "bots_spawned": 100,
    "bots_completed": 98,
    "bots_failed": 2,
    "avg_latency_ms": 42.1,
    "p50_latency_ms": 35,
    "p95_latency_ms": 150,
    "p99_latency_ms": 380,
    "max_latency_ms": 820,
    "total_actions": 45200,
    "actions_per_sec": 376.7,
    "errors": { "tcp_disconnect": 2 },
    "actions_by_kind": { "walk": 18100, "say": 9150, ... }
  },
  "timeline": [
    { "t_ms": 1000, "bots_connected": 2, "actions_per_sec": 0.5, ... },
    ...
  ]
}
```

**`stress_report.md`** — visual summary with red flags highlighted
(`p99 > 1s`, `bots_failed > 0`, `bots_connected < spawned`, etc.).

## Design notes

### Why `group_id=1` (not GM) in the seed?

Stress testing should exercise the real rate limiter, walking speed checks
and all the paths that a production player hits. GMs bypass most of these,
so they'd give a false clean bill of health.

### Why does the bot drain response packets synchronously?

Latency = `sent_at → drain_packets(quiet_window) first byte`. Draining on
the same task as the action loop keeps the bot's think time realistic
(can't send action 2 until you've read action 1's response), which matches
real client behavior. If the drain takes >2s we record a Timeout error and
keep going.

### Why weighted-random instead of scripted?

The goal is to spread load across many game systems without manually
authoring a trace. Random walking hits pathfinding + tile updates + creature
broadcasts; random say hits chat + channel routing; fight_mode toggles hit
combat state. The weights are deliberately biased toward cheap, safe actions
so the test doesn't melt the DB or leave junk state behind.

## Caveats / findings

### Smoke test (no server)

Quick smoke test executed against `127.0.0.1:7173` with no game server
running but HTTP login (port 80) answering 404:

```
Bots spawned/connected/completed/failed: 2/0/0/2
Errors: {"loginfail": 2}
Wall time: 1.0 s — report generated cleanly
```

Both bots failed at the HTTP login step (nginx 404 because Znote AAC
wasn't wired to `/logintoken.php`), the aggregator drained all events,
`.json` + `.md` reports were produced with the "Red Flags" section
flagging the 100% failure rate. Graceful path works.

### Findings against the actual server

To seed the DB use the Python script (no MySQL client needed —
auto-detects credentials from `config.lua`):

```bash
python3 tools/stress_test/scripts/seed_bots.py --count 300
```

Then run the harness. Stored reports live under `tools/stress_test/reports/`.

#### Run 1 — 2026-04-17 (smoke 2 bots / 15s)

- **Config:** bots=2 duration=15s ramp_up=3s ramp_down=2s
- **Result:** 2/2 connected, 2/2 completed, 0 failed
- **Latency:** avg=194ms p95=217ms p99=218ms max=218ms
- **Throughput:** 14 actions (0.8/s)
- **Errors:** `actionsend`=2 (bot-side bug — see below)
- Server and mock-login behaved correctly.

#### Run 2 — 2026-04-17 (10 bots / 30s)

- **Config:** bots=10 duration=30s ramp_up=5s ramp_down=3s
- **Result:** 10/10 connected, 10/10 completed, 0 failed
- **Latency:** avg=212ms p95=350ms p99=439ms max=549ms
- **Throughput:** 155 actions (4.4/s)
- **Errors:** `actionsend`=15
- Stable under moderate load.

#### Run 3 — 2026-04-17 (50 bots / 60s)

- **Config:** bots=50 duration=60s ramp_up=15s ramp_down=10s
- **Result:** 50/50 connected, 50/50 completed, 0 failed
- **Latency:** avg=420ms p95=**1007ms** p99=**1536ms** max=1916ms
- **Throughput:** 1412 actions (18.5/s), 54.4k packets, 1.1 MB
- **Errors:** `actionsend`=76, `timeout`=4
- **Red flag:** p95>500ms and p99>1s — game loop is queueing under 50
  simultaneous players. Investigate the broadcast path / tile update
  fan-out in `src/rust/server/game_loop.rs`.

#### Run 4 — 2026-04-17 (100 bots / 120s) — **SERVER CRASH**

- **Config:** bots=100 duration=120s ramp_up=30s ramp_down=15s
- **Result:** 100/100 connected, 0 completed, **100 failed**
- **Latency:** avg=528ms p95=1417ms p99=1777ms max=2008ms
- **Throughput:** 3050 actions (32.1/s), 155.6k packets, 3.1 MB
- **Errors:** `tcpdisconnect`=100, `actionsend`=171, `timeout`=60
- **CRITICAL BUG:** after ~91s of steady state the Rust server process
  (`open-tibia-rust.exe`, PID 7260) **died / stopped listening** on 7173.
  Timeline shows bots fine up to t=91s (61 actions/s sustained), then
  t=92s → 28 remaining, t=95s → 0 remaining. All 100 bots got
  `os error 10054` ("connection forcibly closed by remote host").
  `netstat` after the run confirmed nothing listening on 7173.
  - **Hypothesis 1:** panic somewhere in the broadcast path — 100
    players within spawn scatter area (thais temple 32359..32374 x
    32235..32254 x floor 7) may have triggered a fan-out that overflows
    a buffer or deadlocks a Mutex.
  - **Hypothesis 2:** the concurrent Cipsoft client session held by the
    user at the same time may have contributed; but the crash happened
    during steady state, not at ramp.
  - **Next step:** re-run with server in foreground + `RUST_LOG=debug`
    to capture the panic / stack trace. Also run with fewer bots on a
    clean server (no human client) to rule out the cross-session factor.

### Known bot-side limitations (not server bugs)

- `actionsend` errors with message `Turn only supports cardinal
  directions (N/E/S/W)` come from `bot.rs` randomly picking diagonal
  directions; `Action::Turn` payload encoder rejects them. These do not
  hit the wire, so they don't stress the server, but they inflate the
  `actionsend` error counter. Fix is in
  `tools/stress_test/src/bot.rs` (out-of-scope for this doc) — clamp
  `random_direction()` to cardinals.

## Pendências

- Actions lidas-mas-não-enviadas: não temos bindings aqui para `attack
  monster` ou `cast spell` porque precisariam de um creature_id real. O
  bot atualmente só envia ações sem alvo; para testar combate seria
  preciso capturar os IDs dos monstros do `login burst` (0xB0/0x6A) e
  guardá-los no bot state.
- O `server_name` prefix é hard-coded para `Crystal\n` — se o seu
  `config.lua` usa outro `serverName`, passe via `--server-name`.
- Rate limiter: um bot faz ~0.4–2 ações/s (think time 500–2500ms). Para
  simular um player muito ativo, abaixe `--min-think-ms`/`--max-think-ms`;
  para muito AFK, aumente-os. Não abaixe abaixo do `MAX_PACKETS_PER_SECOND`
  (atualmente 100 no server), senão a conexão é killada.
- Bots não desequipam itens, não trocam vocação, não viajam entre cidades —
  tudo o que fazem é ficar no entorno da posição inicial. Isso é **de
  propósito**: queremos stress do protocolo + game loop, não exploração
  de corner cases de gameplay.
