# progression cases

Spec-first YAML cases for the three "progression modal" subsystems of the
Rust Tibia server: **Wheel of Destiny**, **Forge**, and **Imbuements**.
These are the most complex stateful modals in the protocol and each has
its own history of bit-exact byte-level regressions (see
session 9 audit + session 10 wheel packet rewrite).

## Current harness gap

As with `combat/`, these YAMLs assume future `action.rs` support for new
variants. At time of authoring (2026-04-11) the harness knows nothing
about these opcodes — the variants described below must be added to
`tools/test_harness/src/action.rs` before `cargo build --release` can
even parse these files.

| New action type       | Opcode | Source of truth in parse.rs |
|-----------------------|--------|-----------------------------|
| `wheel_open`          | 0x61   | parse.rs:781                |
| `wheel_save_points`   | 0x62   | parse.rs:785                |
| `wheel_gem`           | 0xE7   | parse.rs:1641               |
| `forge_enter`         | 0xBF   | parse.rs:1307               |
| `forge_browse_history`| 0xC0   | parse.rs:1338               |
| `imbuement_window`    | 0xB2   | parse.rs:1260               |
| `apply_imbuement`     | 0xD5   | parse.rs:1516               |
| `clear_imbuement`     | 0xD6   | parse.rs:1525               |

### Opcode correction

The planning brief loosely labeled Wheel opcodes as 0x5E/0x5F and the
gem reveal as 0xC0. The REAL opcodes are:

| Brief said | Actual | Packet                  |
|------------|--------|-------------------------|
| 0x5E       | 0x61   | CLIENT_OPEN_WHEEL       |
| 0x5F       | 0x62   | CLIENT_SAVE_WHEEL       |
| 0xC0       | 0xE7   | CLIENT_WHEEL_GEM_ACTION |

0x5F in the current parser is `BountyTaskAction` (parse.rs:765), and
0xC0 is `ForgeBrowseHistory` (parse.rs:1338). The YAMLs in this
directory use the actual opcodes.

## Covered C2S opcodes

```
0x61  CLIENT_OPEN_WHEEL            01_wheel_open, 02, 03, 04, 05
0x62  CLIENT_SAVE_WHEEL            02_wheel_save_points, 03_wheel_reset
0xE7  CLIENT_WHEEL_GEM_ACTION      04_wheel_gem_reveal, 05_wheel_gem_activate
0xBF  CLIENT_FORGE_ENTER           11, 12, 13, 14
0xC0  CLIENT_FORGE_BROWSE_HISTORY  10_forge_open_browser
0xB2  CLIENT_IMBUEMENT_WINDOW      20, 21, 22
0xD5  CLIENT_APPLY_IMBUEMENT       21_imbuement_apply
0xD6  CLIENT_CLEAR_IMBUEMENT       22_imbuement_clear
```

Total: **8 distinct C2S opcodes** across 12 YAML cases.

## Seed character requirements

Both `th_combat` and `th_item_tester` are seeded at level 100 (see
`scripts/seed_test_db.sql:110, 146`). That's above the wheel unlock
(50) but below the forge unlock (250). The tables below list the exact
prerequisites for each case.

### Wheel of Destiny (character: `th_combat`)

| Case | Level req | State req                                          |
|------|-----------|----------------------------------------------------|
| 01   | 50+ ✅ 100 | none                                               |
| 02   | 50+ ✅ 100 | at least 8 wheel points unspent (50 at level 100)  |
| 03   | 50+ ✅ 100 | wheel previously has some spent points (run 02)   |
| 04   | 50+ ✅ 100 | charm points > 0 to afford gem reveal cost        |
| 05   | 50+ ✅ 100 | at least one revealed gem with a known UUID       |

### Forge (character: `th_item_tester`)

| Case | Level req     | State req                                                    |
|------|---------------|--------------------------------------------------------------|
| 10   | any           | nothing — empty history is still a valid record              |
| 11   | 250 ⚠️  100   | 2x item 2514 (mastermind shield), dust ≥ 150, 1 exalted core |
| 12   | 250 ⚠️  100   | 1x 2514 tier 2, 1x 2514 tier 0, dust ≥ 400                   |
| 13   | 250 ⚠️  100   | 2x 2514 + convergence unlock + higher dust cost              |
| 14   | 250 ⚠️  100   | some dust (2), some slivers (3), dust buffer (4)             |

Because the seed level is 100, forge cases 11–14 will record the
"level too low" rejection path unless the seed is bumped or a
`/test_forge_unlock` talkaction is added.

### Imbuements (character: `th_item_tester`)

| Case | State req                                                         |
|------|-------------------------------------------------------------------|
| 20   | Giant sword (7424) equipped in CONST_SLOT_LEFT (slot 6)           |
| 21   | Case 20's window still cached + reagents for imbuement id 11      |
| 22   | Slot 0 of the weapon is already imbued (run 21 first)             |

Imbuements have no player-level gate — vocation 4 (knight) with a
one-handed sword can apply any non-elite imbuement.

## Required test talkactions

These don't exist yet. Add them before recording the goldens:

| Talkaction                                    | Purpose                                            |
|----------------------------------------------|----------------------------------------------------|
| `/test_wheel_charms <n>`                      | Set player charm points to `n` for gem reveal cost |
| `/test_give_gem <affinity> <quality> <uuid>`  | Insert a deterministic gem into `wheel.revealed_gems` |
| `/test_rng_seed <n>`                          | Seed the wheel gem RNG so reveal output is reproducible |
| `/test_forge_unlock [convergent]`             | Bypass level 250 forge gate + optional convergent flag |
| `/test_give_forgeable <item_id> <count> [tier=N]` | Create forgeable items at a specific tier          |
| `/test_give_imbuable`                         | Equip giant sword 7424 in CONST_SLOT_LEFT          |
| `/test_give_imbuable_mats <imbuement_id>`     | Stock inventory with an imbuement recipe's reagents |
| `/test_give_imbuable_imbued <slot> <id>`      | Pre-imbue the equipped weapon for the clear case   |
| `/test_wheel_cid`                             | Print `th_combat`'s current cid so case 01 can be patched before recording |

## Items referenced in the YAMLs

| ID    | Name                 | Used in             | Why                                    |
|-------|----------------------|---------------------|----------------------------------------|
| 2514  | Mastermind Shield    | 11, 12, 13          | Has upgradeClassification > 0, forgeable |
| 7424  | Giant Sword          | 20, 21, 22          | Imbuable weapon, fits CONST_SLOT_LEFT   |
| 37109 | Exalted Core         | 11 (reagent)        | Required when reduce_tier_loss = true   |
| —     | charms               | 04                  | Gem reveal currency                     |

## Recording workflow

1. Stop Rust, start Canary C++ (same DB + port 7173).
2. Add all `/test_*` talkactions to the Canary Lua datapack first —
   the harness currently has no way to bootstrap test state mid-case.
3. Add the new `action.rs` variants (see PATCH PROPOSAL in this dir's
   upstream conversation — or copy the sketch from the session notes).
4. `cd tools/test_harness && cargo build --release`
5. Before each `record` call, precondition the character via a
   talkaction run. Then:
   ```
   ./scripts/run.sh record cases/progression/01_wheel_open.yaml
   ```
6. Commit both the YAML and the golden together.

## Normalization notes

When recording goldens, expect these fields to need diff normalization
in `src/diff.rs::normalize_packet` (existing normalizer list):

- **Wheel gem UUIDs** — randomly generated at reveal time. Either seed
  the RNG or normalize the uuid bytes in the gem reveal S2C packet.
- **Forge RNG** — fusion success rolls are RNG-driven; same treatment.
- **Imbuement cost** — fixed per recipe, should not need normalization.
