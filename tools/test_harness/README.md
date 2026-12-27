# test_harness

Integration test framework for the Rust Tibia server rewrite. Records golden packet traces from Canary C++ (the reference implementation) and replays them against the Rust server to catch any behavioral or protocol regression.

## ⚠ Regra primordial — MATCH ≠ behavioral correctness

Toda verificação deste harness DEVE ser configurada para que **TODAS as
condições propostas no caso sejam efetivamente exercidas**. Caso
contrário, um MATCH é falso positivo e o caso precisa ser **promovido**
até produzir um match real.

Concretamente:

1. **Char no estado certo** — `start_at` cobre só posição. Para qualquer
   coisa além disso (level, vocação, inventário, depot, party, store
   coins, monster spawnado, etc.), use talkactions de test
   (`/test_teleport`, `/test_give_*`, `/test_unlock_*`, etc.) ou
   pré-popule o seed SQL antes do record.
2. **Servidor no estado certo** — daily reset, world light, weather,
   server save: tudo que afeta a resposta tem que estar pinned via
   talkaction ou normalizado em `diff.rs`.
3. **MATCH coincidente é proibido** — se Rust responde vazio por NÃO
   implementar e Canary responde vazio porque o módulo Lua não
   disparou (sem player válido / sem coin / etc.), isso conta como
   FAIL para fins de revisão. O caso tem que ser refeito.

A lista de casos com MATCH coincidente conhecido vive em
`SCOREBOARD.md` na seção "Casos atuais com MATCH coincidente". Quando
adicionar um caso novo, certifique-se que ele força ambos os servidores
a um caminho NÃO-vazio antes de marcar como pronto.



## Why record-then-replay

Canary C++ is battle-tested against the real Cipsoft client — **any byte sequence Canary produces is known-good**. Our Rust server must produce the exact same bytes in the same situation. If it diverges, that divergence will (eventually) crash the real client.

## Key property: Canary and Rust never run at the same time

This is the whole point of record-then-replay: **the golden file is the oracle, not a running Canary**. Once recorded, the golden sits on disk as a regular file. Replay only needs the Rust server.

Consequences — everything stays simple:

| Resource | Decision |
|----------|----------|
| **Game TCP port** | Same for both: **7173** |
| **HTTP login port** | Same: **80** (or whatever Znote uses) |
| **MySQL database** | **Same DB** — one seed, one snapshot |
| **Znote AAC install** | **One install** — shared between both servers |
| **config.lua** | Two files, but only one server is up at a time |

The `run.sh` helper script kills the other server before starting the one you need, so you can't accidentally have both up at once.

## Workflow

1. **Record** (rare — once per test case, or when you update to a new Canary version):
   ```
   # Start Canary C++ pointing at shared DB + port 7173
   # Run:
   ./scripts/run.sh record cases/04_open_door.yaml
   # → produces goldens/04_open_door.golden
   # → commits the golden
   ```

2. **Replay** (frequent — every commit, CI, dev loop):
   ```
   # Start Rust server (kill Canary first if running)
   # Run:
   ./scripts/run.sh replay cases/04_open_door.yaml
   # → reads the golden from disk
   # → connects to Rust, executes actions, diffs responses
   # → exit 0 = match, exit 2 = divergence with hex dump
   ```

The `.golden` files are committed to git. CI only needs the Rust server running — no Canary required at test time.

## Layout

```
tools/test_harness/
├── Cargo.toml
├── README.md                       (this file)
├── ROADMAP.md                      (5-session implementation plan)
├── src/
│   ├── main.rs                     (CLI: record + replay subcommands)
│   ├── lib.rs                      (module exports)
│   ├── connection.rs               (HTTP login + TCP + XTEA + RSA)
│   ├── action.rs                   (Action enum + YAML Script parser)
│   ├── golden.rs                   (bincode format + JSON debug view)
│   ├── diff.rs                     (NormalizedStream + normalizer + report)
│   ├── crypto/                     (xtea, rsa, adler32 — from holybaiak-bot-stress)
│   └── network/message.rs          (OutputMessage/InputMessage buffers)
├── scripts/
│   └── seed_test_db.sql            (creates th_* test accounts/chars)
├── cases/                          (YAML test cases — commit these)
│   ├── 01_ping.yaml
│   ├── 02_walk_north.yaml
│   ├── 03_walk_cardinal.yaml
│   ├── 04_open_door.yaml
│   └── 05_look_around.yaml
└── goldens/                        (bincode golden files — commit these)
```

## Setup (one-time)

### 1. Seed test accounts/chars

Both servers share the same DB (they never run simultaneously), so you only
seed once:

```bash
mysql -u root -p <your_db_name> < tools/test_harness/scripts/seed_test_db.sql
```

This creates one account (`th_testbot@test.local` / password `test`) with 5 GM
characters (`th_walker`, `th_door_user`, `th_item_tester`, `th_chatter`,
`th_combat`) at fixed positions in the Thais temple area. The password is
SHA1-hashed for Canary compatibility — if your Rust server uses Argon2, it
should accept the SHA1 as a fallback or you'll need to adjust the seed.

### 2. Configure both servers to use the SAME port + DB

- **Canary C++** `config.lua`: `mysqlDatabase = "canary"`, `gameProtocolPort = 7173`
- **Rust server** `config.lua`: same DB name, same port

Since only one is up at a time, this is safe.

### 3. Make `run.sh` find your Canary binary

Set the `CANARY_BIN` environment variable (once, in your shell profile):

```bash
export CANARY_BIN=/c/canary-cpp/build/canary.exe
export CANARY_CONFIG=/c/canary-cpp/config.lua
```

`run.sh` uses this to auto-start/stop Canary when you call `record`. If you
prefer to start Canary manually, leave `CANARY_BIN` unset — `run.sh` will
assume Canary is already running on port 7173.

## Usage

### Build

```bash
cd tools/test_harness
cargo build --release
```

### The easy way — use `run.sh`

```bash
# Record all cases against Canary (needs CANARY_BIN set, or Canary pre-started)
./scripts/run.sh record-all

# Replay all cases against Rust (auto-starts Rust if RUST_BIN is built)
./scripts/run.sh replay-all

# One case at a time
./scripts/run.sh record cases/04_open_door.yaml
./scripts/run.sh replay cases/04_open_door.yaml
```

`run.sh` handles killing the other server before starting the one you need, so
you don't have to worry about port conflicts.

### The manual way — direct binary

If you prefer to start servers yourself:

```bash
# 1. Kill Rust, start Canary manually
taskkill //F //IM open-tibia-rust.exe 2>/dev/null
# (start Canary pointing at the shared DB + port 7173)

# 2. Record
./target/release/test_harness.exe record \
  --script cases/01_ping.yaml \
  --output goldens/01_ping.golden \
  --json-debug \
  --login-url http://127.0.0.1/login.php \
  --game-port 7173 \
  --account th_testbot@test.local \
  --password test

# 3. Kill Canary, start Rust
# (start Rust pointing at the same DB + port 7173)

# 4. Replay
./target/release/test_harness.exe replay \
  --script cases/01_ping.yaml \
  --golden goldens/01_ping.golden \
  --login-url http://127.0.0.1/login.php \
  --game-port 7173 \
  --account th_testbot@test.local \
  --password test
```

Exit code 0 = all match. Exit code 2 = at least one divergence (with hex dump).

### Sample output — match

```
INFO record: script=walk_north actions=3
INFO connecting to 127.0.0.1:7175
INFO connected. draining login burst...
INFO login burst: 47 packets
INFO [000] Wait(500 ms)
INFO [001] Walk(North)
INFO        captured 3 packets
INFO [002] Wait(400 ms)
INFO saved golden: goldens/02_walk_north.golden
```

### Sample output — divergence

```
INFO [001] UseItem(pos=[32365,32208,7], sprite=5107, stack=1)
ERROR ═══════════════════════════════════════════════
  DIVERGENCE after action: UseItem(pos=[32365,32208,7], sprite=5107, stack=1)
═══════════════════════════════════════════════
  First diff at byte offset 6
  Canary packet #0: opcode=0x6A (14 bytes)
  Rust   packet #0: opcode=0x6B (9 bytes)
  ⚠ Opcode mismatch: Canary sent 0x6A, Rust sent 0x6B
  ...
```

## Writing new test cases

1. Add a YAML file to `cases/`:
   ```yaml
   name: my_test
   description: |
     What this case does, and what bug it would catch.
   character: th_walker         # which seed char to use (optional)
   actions:
     - type: wait
       ms: 500
     - type: walk
       dir: north
   ```

2. Record against Canary:
   ```bash
   test_harness record --script cases/NN_my_test.yaml --output goldens/NN_my_test.golden ...
   ```

3. Commit both the YAML and the golden.

4. The next CI run will replay against Rust.

### Available actions

See `src/action.rs::Action`. Current set:

- `wait { ms }` — pause, no packet
- `ping` — 0x1D
- `walk { dir }` — 0x65-0x68, 0x6A-0x6D
- `turn { dir }` — 0x6F-0x72
- `use_item { pos, sprite_id, stack_pos }` — 0x82
- `look_at { pos, sprite_id, stack_pos }` — 0x8C
- `say { channel, text }` — 0x96

Sessions 2-4 will add: attack, cast spell, move item, open container, trade, NPC dialogue.

## Retry-once for known-flakey cases

`scripts/replay_all.py` keeps a small allowlist `RETRY_ONCE` of cases that
are known to be infra-flakey (session bleedthrough, socket pool reuse, Lua
GC pauses landing inside the `quiet_ms=400` window, monster AI ticks
emitting ambient 0xAA SAY near `start_at`, etc.) rather than protocol-buggy.
These cases pass cleanly when run isolated but DIVERGE roughly 1 in ~400
runs when chained in a full replay.

For **only** those cases, if the first attempt is not `MATCH`, the script
runs them a second time and promotes the best result using
`MATCH > DIVERGE > ERROR`. Every other case keeps its original behavior —
zero retry, one attempt, result reported as-is.

Current `RETRY_ONCE` allowlist (sessão 31, edit `replay_all.py` to change):

- `negative/13_attack_invincible_creature.yaml`
- `party_guild/11_shared_exp_toggle_combat.yaml`
- `combat/03_follow_creature.yaml`
- `boss_quest/03_bestiary_kill_count.yaml`
- `boss_quest/05_quest_chest_open.yaml`

### Flags

```bash
# Default: retry enabled for the allowlist above
python3 scripts/replay_all.py

# CI mode: expose raw flakiness, no retries at all
python3 scripts/replay_all.py --no-retry

# Target one or more cases by prefix (category or path prefix)
python3 scripts/replay_all.py --only negative/13,combat/03
```

Terminal output example when a retry fires:

```
[ 217/ 392] negative/13_attack_invincible_creature.yaml: DIVERGE on attempt 1 — retrying (flakey case)
[ 217/ 392] negative/13_attack_invincible_creature.yaml: MATCH (retry: DIVERGE -> MATCH)
```

The final report (`crossval_full_report.md`) gains a **Retried cases**
table with one row per retried case showing both attempts and the
promoted result, and the JSON summary gets `retry_count` plus
`retried_cases` entries so CI can surface retry frequency as a proxy
for infra stability over time.

Adding a new case to `RETRY_ONCE` is a policy decision: only do it when
you have independent evidence (isolated repro passes, stress flakiness
< 1%) that it's infra and not a real protocol divergence. Otherwise
fix the underlying bug.

## Normalization

Some packet fields legitimately differ between Canary and Rust (server-side IDs assigned at runtime, wallclock timestamps, statement counters). The normalizer in `src/diff.rs::normalize_packet` zeros them before comparing.

Currently normalized:
- `0xAA CreatureSay` — statement_id (u32) at offset 1-4
- `0xEF TibiaTime` — hours+minutes at offset 1-2

When Sessions 2-4 surface new false positives, add them to `normalize_packet()` with a comment explaining why.

## See also

- **[ROADMAP.md](ROADMAP.md)** — 5-session implementation plan (what's done, what's next)
- `cases/` — test cases (grow as bugs are found)
- `goldens/` — recorded oracle responses (commit alongside cases)
- `../../src/rust/` — the Rust server under test
