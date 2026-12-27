# test_harness — Implementation Roadmap

The goal is a **100% automated regression test suite** that:
- Covers every ACTION, MOVEMENT, ITEM, CREATURESCRIPT, MONSTER, and C↔S opcode
- Records expected behavior from Canary C++ (the oracle)
- Replays against Rust and reports any byte-level divergence
- Can run on every commit in seconds/minutes

Total scope: **~2-3 weeks of work**. Split into 7 sessions, each leaving the harness usable at a higher level.

---

## Session 1 — Foundations ✅ DONE

**Goal:** Get the record→replay loop working end-to-end with 5 manual cases.

- [x] Extract network/crypto/OutputMessage from holybaiak-bot-stress
- [x] Implement single-server `Connection` (HTTP login + TCP + XTEA + RSA)
- [x] `record` subcommand: connect, execute YAML script, save `.golden`
- [x] `replay` subcommand: connect, execute YAML script, diff against golden
- [x] Golden format (bincode + optional `.golden.json` debug view)
- [x] Packet normalization for non-determinism (statement_id, tibia time)
- [x] Seed SQL: `th_testbot` account + 5 GM chars at fixed positions
- [x] 5 manual cases: ping, walk_north, walk_cardinal, open_door, look_around
- [x] `cargo check` passes

**Usable now:** given both Canary and Rust running, you can record and replay the 5 cases.

**Still pending for Session 1:**
- End-to-end dry run (requires you to have Canary C++ running)
- Seed script validation on both DBs

---

## Session 2 — Expand manual cases + document bugs

**Goal:** Every bug we've hit so far becomes a regression test.

- [ ] Add action types: `attack`, `cancel_attack`, `follow`, `open_container`, `close_container`, `move_item`, `drop_item`, `equip_hotkey`, `cast_spell`, `npc_greet`, `npc_say`, `login`, `logout`
- [ ] Cases for each bug already discovered (session 10, 11, 12 history):
  - Door crash (session 12) — already in `04_open_door.yaml`
  - Ladder going down instead of up (session 11)
  - Offline training stub panics (session 12)
  - `findTileItemIndex` stack_pos bug
  - `item:transform` across top/down boundary
  - Missing 0xC1 / 0x2E opcode handlers
  - InventoryImbuements 0x5D
  - BestiaryOverview 0xD6
- [ ] Setup talkaction `/test_setup` that accepts JSON and resets char state
  (so we can run cases that mutate state without reseeding the DB)
- [ ] `run_all.sh` script that iterates all cases and exits non-zero if any diverges
- [ ] Replay pipeline in the main `cargo test` of the open-tibia-rust crate
  (via a `tests/integration/test_harness.rs` that shells out)

**Entregável:** run `./tools/test_harness/run_all.sh` and see N/M passing. Each bug we fixed becomes a case that would fail without the fix.

---

## Session 3 — Item tests generator (~14k cases)

**Goal:** Auto-generate test cases from `data/items/items.xml` to cover every item.

- [ ] `generators/items.rs`: reads items.xml and emits YAML test cases
  - `use_on_ground` for every `type="container"/"ladder"/"door"/regular`
  - `move_to_inventory` for stackable items
  - `equip/unequip` for wearable slots (head/armor/legs/boots/weapon/shield/etc.)
  - `transform` for items with `transformTo > 0`
  - `drop` + `pickup` round trip
- [ ] Cases generated into `cases/generated/items/` (git-ignored, re-runnable)
- [ ] `record_all_items.sh` iterates against Canary and generates ~14k goldens
- [ ] Goldens bucketed by category in `goldens/items/` with hash suffixes to avoid
  14k files in one directory
- [ ] Parallelism: record 8 cases at once (each on a different seed char)

**Entregável:** ~14k regression tests covering every item in the game. Any change to AddItem, ItemType parsing, or transform logic gets caught by this.

---

## Session 4 — Monster + spell + action script generators

**Goal:** Cover the other 3 big data sources.

- [ ] `generators/monsters.rs`: for each monster in `data-otservbr-global/monster/`
  - Spawn the monster via talkaction `/test_spawn <race>`
  - Melee kill it, capture packets (takes_damage, dies, loot, xp gain)
  - Validate 0x8C/0x8D health updates, 0x83 attack effects, corpse appearance
- [ ] `generators/spells.rs`: for each spell in `data/scripts/spells/`
  - Teleport to safe position, ensure cooldown clear
  - Cast the spell (instant or rune)
  - Validate mana drain, cooldown 0xA4/0xA5, effect packets
- [ ] `generators/actions.rs`: scan `data/scripts/actions/*.lua`, extract `:id(...)` calls
  - For each registered action item, generate "use this item from inventory" case
- [ ] Bucketing: `goldens/monsters/<first_letter>/<race>.golden`, etc.

**Entregável:** ~3-5k more cases. Total coverage ~20k.

---

## Session 5 — State validation (beyond packets)

**Goal:** Not just "does the server send the right packets" but "does it reach the right state".

- [ ] Setup talkaction `/test_snapshot` that returns the player's full state as JSON
  (HP, mana, XP, level, capacity, skills, inventory, storage, cooldowns, position)
- [ ] Extend `Golden` to capture before/after state snapshots for each action
- [ ] `replay` diffs state in addition to packets
- [ ] Report format includes state diff: "Canary HP=450, Rust HP=440 (diff -10)"

**Entregável:** catches state regressions that don't produce different packets
(e.g. XP gain off-by-one, inventory slot mixed up, storage variable wrong).

---

## Session 6 — Interaction testing (multi-player, NPC)

**Goal:** Two or more actors in the same test case.

- [ ] Framework supports N connections per case, coordinated via async ordering
- [ ] Cases: player1 trades with player2, party invite/accept/leave, guild actions
- [ ] NPC cases: greet → ask about quest → buy → sell → leave
- [ ] Channels: join, write, invite, leave

**Entregável:** covers multi-player protocol paths that can't be tested with 1 connection.

---

## Session 7 — Auto-fuzz exploration

**Goal:** Discover cases we didn't think of.

- [ ] Random action generator that respects the current world state (e.g. don't
  attack if no creatures visible, don't use item if no item found)
- [ ] Runs against Canary for N minutes, recording all packets
- [ ] Replays against Rust and reports divergences
- [ ] When a divergence is found, distills the sequence into a minimal YAML case
  and commits it as a new regression test automatically

**Entregável:** the harness grows on its own — finding bugs we didn't predict.

---

## Open questions

- **Determinism of loot/combat RNG:** need `/test_set_seed` talkaction that fixes
  the PRNG for the current thread. Without this, combat tests will flap.
- **Decay timers:** need `/test_pause_scheduler` or similar to freeze world time
  during test execution, otherwise decay/regen interfere.
- **Monster AI:** similarly non-deterministic. Either disable via talkaction or
  kill monsters in one shot before they act.
- **Golden size:** 20k × ~1-10KB = 20-200 MB in git. May need `git-lfs` or compressed storage.
- **Parallel replay:** can we run 8 replay connections at once against a single
  Rust server? Need to verify it handles multiple test chars cleanly.

---

## How to contribute a new case

1. Identify the scenario (ideally, a bug you just fixed)
2. Add a YAML to `cases/NN_my_case.yaml`
3. Add new actions to `src/action.rs::Action` if needed
4. Run `test_harness record` against Canary to capture the golden
5. Commit both the YAML and the `.golden`
6. Verify `test_harness replay` against Rust passes
7. Open a PR — CI runs the replay automatically
