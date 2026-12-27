# Multi-connection test_harness cases

Cases in this folder exercise interactions between 2+ simultaneously
logged-in characters. They use the multi-actor YAML grammar documented
in [`tools/test_harness/MULTI_CONN.md`](../../MULTI_CONN.md).

Unlike single-conn cases, the YAMLs here declare an `actors:` list at
the top and tag each action with `actor: <id>`.

## Case index

| # | File | Category | Status |
|---|------|----------|--------|
| 01 | `01_party_invite_real.yaml` | Party (demo) | RECORDED, MATCH |
| 02 | `02_party_join_leave_rejoin.yaml` | Party | RECORDED, 1 DIVERGE (re-invite path) |
| 03 | `03_party_shared_exp_combat.yaml` | Party + Combat | RECORDED, MATCH (sessao 37b) |
| 04 | `04_party_leader_leaves_transfer.yaml` | Party | RECORDED, MATCH |
| 05 | `05_party_kick_member.yaml` | Party | RECORDED, MATCH |
| 06 | `06_party_disband_idempotent.yaml` | Party | RECORDED, MATCH |
| 07 | `07_trade_request_accept.yaml` | Trade P2P | RECORDED, MATCH (sessao 37b) |
| 08 | `08_trade_request_cancel.yaml` | Trade P2P | RECORDED, MATCH (sessao 37b) |
| 09 | `09_trade_out_of_range.yaml` | Trade P2P | RECORDED, MATCH (sessao 37b) |
| 10 | `10_trade_timeout.yaml` | Trade P2P | RECORDED, MATCH (sessao 37b) |
| 11 | `11_guild_invite_accept.yaml` | Guild | RECORDED, MATCH (sessao 37b — test_guild.lua + guild seed) |
| 12 | `12_guild_leader_promote.yaml` | Guild | RECORDED, MATCH (sessao 37b — test_guild.lua) |
| 13 | `13_guild_war_declare.yaml` | Guild | RECORDED, MATCH (sessao 37b — test_guild.lua DB war flow) |
| 14 | `14_private_message_exchange.yaml` | Chat | RECORDED, MATCH (sessao 37 re-record com 0x05 PRIVATE_TO) |
| 15 | `15_channel_broadcast.yaml` | Chat | PARTIAL (CreatePrivateChannel rejected by Canary; 65535 placeholder) |
| 16 | `16_pvp_attack_nonparty.yaml` | PVP | RECORDED, 2 DIVERGES (PVP state sync edge) |

**Phase 2 result (sessao 37b)**: 14/16 goldens RECORDED + replay MATCH vs
Rust (01-14, 16). Remaining: 02 (1 DIVERGE re-invite), 15 (PARTIAL —
needs harness `last_channel_id` tracking).

**Pre-requisitos novos da fase 2**:
- `data/scripts/talkactions/gm/test_guild.lua` — talkactions
  `/invite_to_guild`, `/join_guild`, `/kick_from_guild`,
  `/promote_guild_member`, `/demote_guild_member`,
  `/declare_guild_war`, `/accept_guild_war`, `/cancel_guild_war`
  (deve existir em ambos datapacks: Rust e Canary).
- `tools/test_harness/scripts/seed_test_db.sql` — seeda guild 100
  (TH Test Alpha, leader=th_walker) e guild 101 (TH Test Beta,
  leader=th_combat).
- `tools/test_harness/scripts/reseed_quick.py` — restaura test chars
  + guild seed via pymysql; usar quando seed SQL completo nao puder
  rodar via mysql client.

**READY** = runs end-to-end once goldens are recorded against Canary.
**PARTIAL** = structural YAML is valid but requires a prep talkaction,
a specific seed state, or a runtime id that the harness cannot resolve
yet. Goldens will still record, but they may capture MESSAGE_FAILURE
paths instead of the happy path.
**BLOCKED** = the test documents an intent the server cannot be driven
to today. Kept in-tree as placeholders so they flip to PARTIAL/READY as
soon as the underlying gap closes.

## Recording goldens

Phase 1 recording was done on sessao 32b (see `plan.md` section
"Multi-conn Fase 1 — sessao 32b"). Goldens for 7 cases live under
`tools/test_harness/goldens-canary-full/multi_conn/`.

To re-record against Canary (e.g. after gameplay changes):

```bash
cd tools/test_harness
cargo build --release
# Canary running on 7173, chars seeded via scripts/seed_test_db.sql.
./target/release/test_harness.exe record \
  --script cases/multi_conn/<case>.yaml \
  --output goldens-canary-full/multi_conn/<case>.golden \
  --server-label canary \
  --login-url http://192.168.56.1/logintoken.php \
  --game-port 7173 \
  --account th_testbot@test.local \
  --password test
```

## Known caveats

### Creature-id resolution (implemented sessao 32b)
`party_invite`, `party_join`, `trade_request`, `attack`, and
`look_in_battle_list` all need the target's runtime `creature_id`.
The harness now resolves sentinel values at bootstrap via the
`/test_whoami` talkaction (present in both Canary C++ and Rust
datapacks). Sentinel map:

- `900001` — cid of the 1st declared actor
- `900002` — cid of the 2nd declared actor
- `900003` — cid of the 3rd declared actor (rare)
- `900100` — cid of a monster spawned via `/test_spawn_rat_near`

### Character seeding
All cases assume the following test-account seeds exist in the DB:

| Character | Account | Password | Role |
|-----------|---------|----------|------|
| `th_walker` | `th_testbot@test.local` | `test` | generic walker / party leader |
| `th_combat` | `th_combat@test.local` | `test` | combat-ready (high HP, weapon) |
| `th_item_tester` | `th_item_tester@test.local` | `test` | has tradeable items in inventory |
| `th_chatter` | `th_chatter@test.local` | `test` | chat / channel scenarios |
| `th_hunter` | `th_hunter@test.local` | `test` | hunt / party member |

If any of these chars are missing, the affected cases will fail to
record (login timeout). Add them via the seed script in
`tools/test_harness/scripts/` before running the suite.

### Some cases depend on world config
- Case 10 (trade timeout) needs `TRADE_TIMEOUT` lowered to something
  reasonable (≤ 10s) for the test run.
- Case 16 (PVP attack) behaves differently on PVP vs non-PVP world
  types. The golden will diverge if you record against one config and
  replay against another.
- Case 03 (shared-exp combat) requires a spawnable monster via a
  talkaction or pre-placed spawn near `start_at`.

### Guild flow cases (11-13) need test talkactions
Canary does not expose a C2S opcode for guild invite/accept/promote
in the default talkaction set. The cases drive the flow through
hypothetical `/invite_to_guild` / `/join_guild` / `/promote_guild_member`
talkactions that do not ship with the base datapack. Until those are
authored (or first-class `GuildInvite` / `GuildPromote` actions are
added to `action.rs`), these cases only capture the failure path.

### Channel-id is server-allocated
In case 15, the private-channel id shown as `65535` is a placeholder.
Canary assigns a dynamic id (the OTX range starts at 10000) when a
player creates a private channel — the actual value must be plugged
in from the 0xAD server-ack before the later 0x98/0x99 actions can
hit it. This requires parse-time state the harness does not model
yet; the YAML is authored assuming a future `last_channel_id` variable.

## Action reference used by these cases

All actions referenced below are defined in
`tools/test_harness/src/action.rs`:

- `say` (0x96) — with `channel: "private"` + `target:` for PMs, or
  numeric `channel:` for channel messages.
- `create_private_channel` (0xAA), `channel_invite` (0xAB),
  `channel_exclude` (0xAC), `request_channels` (0x97),
  `join_channel` (0x98), `leave_channel` (0x99).
- `party_invite` (0xA3), `party_join` (0xA4), `party_revoke` (0xA5),
  `party_pass_leadership` (0xA6), `party_leave` (0xA7),
  `party_share_experience` (0xA8), `disband_party` (0xA9).
- `trade_request` (0x7D), `trade_look` (0x7E), `trade_accept` (0x7F),
  `trade_cancel` (0x80).
- `guild_message` (0x9B), `edit_guild_message` (0x9C).
- `attack` (0xA1), `follow` (0xA2), `fight_mode` (0xA0).
- `auto_walk` (0x64).

## Future work

- Add `drain` action to explicitly flush a per-actor socket mid-script
  (see MULTI_CONN.md "Future work").
- Add `resolve_creature_id` pre-step that replaces sentinel ids with
  the real value looked up from the target actor's login burst.
- Add first-class `GuildInvite` / `GuildAccept` / `GuildPromote` /
  `GuildDeclareWar` actions to unblock cases 11–13.
- Barrier syncs for truly parallel actions (today all steps run
  sequentially even across actors).
