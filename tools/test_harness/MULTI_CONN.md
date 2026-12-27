# Multi-connection support in test_harness

Starting with this change, a single YAML case can drive **multiple
simultaneous TCP connections** (one per character). This unlocks
multi-character scenarios that were previously impossible:

- Party invite / join / leave / kick flows
- Trade request / accept / cancel between two players
- Private channel messaging across two clients
- Guild war / dueling between characters
- Any test where two chars must interact with each other

## Backward compatibility (hard requirement)

The 259 legacy single-connection YAMLs **continue to work unchanged**.
If a case omits `actors:` at the top level, the harness falls into the
legacy path: a single implicit actor named `default` is built from the
top-level `character:` field and the CLI `--character/--account/--password`
flags, and every action runs against that one connection.

New cases opt in by declaring `actors:` — and from then on they MUST tag
every action with `actor: <id>` (a single un-tagged action with multi
actors declared is a hard error, caught at parse time).

## YAML grammar

### Legacy form (unchanged)

```yaml
name: ping
character: th_walker
actions:
  - type: wait
    ms: 200
  - type: ping
```

### New multi-connection form

```yaml
name: party_invite_real
description: |
  Leader invites invitee to party. Both characters logged in.

actors:
  - id: leader
    character: th_walker
    # account/password optional — fall back to CLI flags
  - id: invitee
    character: th_hunter
    account: th_hunter@test.local
    password: test

# An action without `actor:` runs on the FIRST actor (leader).
actions:
  - actor: leader
    type: say
    channel: 0
    text: "ready"

  - actor: invitee
    type: say
    channel: 0
    text: "ok"

  # Global wait — no actor needed (no packet is sent).
  - type: wait
    ms: 300

  - actor: leader
    type: party_invite
    creature_id: 900002   # invitee's creature_id (runtime placeholder)

  - actor: invitee
    type: party_join
    creature_id: 900001   # leader's creature_id

  - actor: leader
    type: party_leave
```

### Field reference

| Field                      | Legacy | Multi | Meaning                                                     |
|----------------------------|--------|-------|-------------------------------------------------------------|
| top-level `character:`     | yes    | no    | Single character to log in                                  |
| top-level `actors:`        | no     | yes   | List of `{ id, character, account?, password? }`            |
| per-action `actor:`        | no     | yes   | Which actor runs this action (defaults to first)            |
| `- type: wait`             | yes    | yes   | No packet sent; runs globally (actor field ignored)         |

If `actors:` is present and any action is missing `actor:`, that
action runs on the first declared actor (stable order of appearance).
Explicit `actor: <id>` is strongly recommended for clarity.

## Semantics

1. **Connection setup.** On record/replay, the harness logs in each
   declared actor in parallel (HTTP login + TCP handshake + challenge)
   before any action runs. Each connection keeps its own XTEA key,
   session key, sequence counter, and TCP stream.
2. **Login burst.** Each actor's login burst is drained independently
   and stored per-actor in `golden.login_burst_by_actor`. The legacy
   `golden.login_burst` is kept as a mirror of the first actor's burst
   for backward compatibility with older tools.
3. **Action dispatch.** For each step:
   - If `action == Wait`, sleep globally (no actor needed).
   - Otherwise, look up the connection for `action.actor` (default:
     first actor), send the payload, drain response packets from
     **that** connection only.
4. **Side-channel traffic.** Packets that arrive on actor B while
   actor A's action is executing are **not lost** — they stay queued
   in the OS socket buffer and are drained next time actor B drives
   an action (or is explicitly drained via a new `Drain` action,
   future work). For strict ordering tests, interleave short
   `wait` steps + per-actor `drain` actions.
5. **Golden format.** Each `GoldenActionRecord` gains an `actor`
   field. Replay matches actions by `(actor, description)` pairs —
   two actors can emit actions with the same description without
   colliding.

## Implementation pointers

Core files touched:

| File             | Change                                                             |
|------------------|--------------------------------------------------------------------|
| `action.rs`      | New `ScriptStep { actor, action }`, `ActorSpec`. `Script.actions` becomes `Vec<ScriptStep>`. |
| `connection.rs`  | Unchanged. `Connection` was already self-contained.                |
| `main.rs`        | New `ConnectionPool` (`HashMap<String, Connection>`). Record/replay iterate over it. |
| `golden.rs`      | `GoldenActionRecord.actor: String`, `Golden.login_burst_by_actor: Vec<(String, Vec<GoldenPacket>)>` (with serde default for BC). |

Legacy goldens continue to load because the new fields are added with
`#[serde(default)]`. A legacy golden record ends up with `actor = ""`,
and legacy replay matches the same way: every action gets
`actor = "default"` at runtime, and `""` is treated as equal to
`"default"` during matching.

## Demo case

`cases/multi_conn/01_party_invite_real.yaml` exercises the happy path:
two chars log in, leader invites invitee, invitee joins, leader leaves.

Record it against Canary:

```bash
cd tools/test_harness
cargo build --release
./scripts/record_multi_conn_demo.sh
```

## Future work

- **`drain` action**: explicitly flush a specific actor's socket
  (useful for side-channel assertion points).
- **`trade_request` / `trade_accept` / `trade_cancel`**: opcodes
  0x7D/0x7E/0x7F are not yet modelled in `Action`. Add them when the
  first trade test is authored.
- **Creature-id resolution**: today the tests hardcode `creature_id`
  or use a single-target placeholder (900001). A proper multi-actor
  suite needs name→cid lookup from each actor's login burst.
- **Parallel replay** (not just record): drive per-actor actions in
  parallel when the YAML marks a "barrier" synchronization point.
  Currently everything is sequential.
