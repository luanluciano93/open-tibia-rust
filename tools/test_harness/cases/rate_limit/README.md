# Rate limiter cases

Boundary tests for the connection-level packet rate limiter in
`src/rust/server/connection.rs`.

## Budget

`MAX_PACKETS_PER_SECOND = 100` (raised 25 → 100 in session 12, commit
`9b46c9f`). Formula for elapsed-window accounting is the C++-derived
`max(1, elapsed + 1)`, which tolerates short bursts up to ~26 pps
without penalty and enforces the hard ceiling on sustained load.

After successful login, `conn.reset_rate_limit()` is called once
(session 10) so the login packets themselves do not count against the
first-second budget.

## Cases

| # | File | What it covers |
|---|------|----------------|
| 01 | `01_walk_spam_100pps.yaml` | Exactly 100 walk packets in one burst — all must be accepted. |
| 02 | `02_walk_spam_200pps.yaml` | 2× the ceiling — tests that Rust throttles/disconnects the same way Canary does. |
| 03 | `03_say_spam.yaml` | 50 local `say` packets — confirms chat path respects the connection limiter AND Rust matches any Canary-side chat cooldown. |
| 04 | `04_attack_spam.yaml` | 50 alternating attack/cancel — exercises frequent state-change packets without being deduplicated. |
| 05 | `05_rate_reset_login.yaml` | 40-walk burst immediately after bootstrap — regression test for the `reset_rate_limit()` on login fix. |

## How to expand

Any new opcode that is user-driven and can realistically be spammed is a
candidate. Follow this template:

1. Pick a representative action and send 50–100 copies with no `wait`
   between them.
2. Add a terminal `ping` + short wait so the golden has an easy sentinel
   for "connection still alive".
3. Document in the YAML description which code path the test probes and
   what the failure mode would look like (extra/missing S2C packets,
   early EOF, panic).
4. If the test relies on seeded inventory, document it here per-case
   under a "Per-case dependencies" section (see `combat/_README.md`).

## What the goldens verify

The test harness captures every S2C packet Canary sends in response.
For rate-limiter tests the meaningful signal is:

- **Same number of accepted packets** on both servers (e.g. count of
  0x6D moves after a walk burst).
- **Same terminal state** — both disconnect, or both survive.
- **Same error opcode** if an error is produced (0xB4 CancelWalk, 0x14
  disconnect-reason, etc.).

A divergence means either the budget was changed on the Rust side, the
`max(1, elapsed + 1)` formula regressed, or `reset_rate_limit()` is no
longer being called where it should.
