# prey_hunting cases

Spec-first test harness YAMLs for the three end-game **farm progression**
panels none of the previous 10 batches covered:

1. **Prey** — 3-slot monster bonus system (0xEB `ClientPreyAction`).
2. **Task Hunting** — weekly monster-kill tasks (**server-only in Canary
   C++**, no C2S opcode — see AMBIGUOUS section below).
3. **Charms** — passive/offensive runes assigned to bestiary races
   (0xE4 `ClientCyclopediaBuyCharm`, extends the existing
   `BestiaryBuyCharm` variant).

All files live inside `tools/test_harness/cases/prey_hunting/`. They
intentionally DO NOT touch `tools/test_harness/src/action.rs`. The
existing `BestiaryBuyCharm` variant already covers the 0xE4 payloads; a
new `PreyAction` variant has to land before recording Prey goldens. See
the "action.rs patch proposal" section at the bottom.

## Character

All cases use `th_combat` — level 100 Knight (vocation 4), GM group 6,
seeded at `32373, 32241, 7` (Thais temple area). Every YAML pins
`start_at: [32369, 32241, 7]` to eliminate state drift between the
record-side Canary run and the replay-side Rust run (the seed position
is 4 tiles east of this pin; the test_harness teleports before sending
actions).

`th_combat` is the right fit because:
- Level 100 → over the threshold for higher bestiary kill gates (most
  Major charms assign against Mammals at <100 kills).
- Knight → has a fixed base vocation (4) the Prey bonus table and Task
  Hunting reward scaler both key off.
- GM flag (`group_id >= 2`) bypasses premium-gated prey slots 2–3 on
  the Rust side — on Canary the slots are still `PreyDataState_Locked`
  unless the account is premium, so several of the "unlock" / "gold
  reroll" cases fall into AMBIGUOUS territory below.
- Zero prior prey rolls / task kills / charm unlocks in the seed, so
  the `Selection` grid and reroll cooldowns are deterministic.

## Seed defaults for th_combat

| Field | Value | Source |
|-------|-------|--------|
| Prey slot 0 | `PreyDataState_Inactive` (free, unlocked) | `src/rust/creatures/player/prey.rs:68-73` |
| Prey slot 1 | `PreyDataState_Locked` (premium gate) | `prey.rs:75-78` |
| Prey slot 2 | `PreyDataState_Locked` (premium + charm expansion) | `prey.rs:80-83` |
| bonus_reroll_count | 0 | `prey.rs:86` |
| preyCards | 0 (resource_t = 0x0A) | seed_test_db.sql does not seed this |
| taskHuntingPoints | 0 (resource_t = 0x32) | seed_test_db.sql does not seed this |
| charmPoints | 0 | `PlayerBestiary::default()` |
| active_charms | `{}` | `bestiary.rs:85` |
| unlocked_runes | bitmask 0 | `PlayerBestiary::default()` |

## Opcode coverage (C2S)

| Opcode | Name                       | Files                               |
|--------|----------------------------|-------------------------------------|
| 0xE4   | ClientCyclopediaBuyCharm   | 30, 31, 32 (action=0, 1, 2)         |
| 0xE5   | ClientCyclopediaCharacterInfo | 33 (info_type=2 COMBATSTATS proxy) |
| 0xEB   | ClientPreyAction           | 03, 04, 05, 06, 07, 08              |
| 0xED   | ClientSendResourceBalance  | 01, 20 (prey cards + task hunting)  |
| 0x96   | ClientSay (talkaction fallback) | 02, 21, 22, 23 (AMBIGUOUS)     |

Total: 5 distinct C2S opcodes across 16 YAML files. **6 files carry an
AMBIGUOUS marker** — see the dedicated section below.

## Prey (0xEB) — wire layout per `parse.rs:1660`

```
u8  slot         # 0..=2  → PreySlot_First / Second / Third
u8  action       # PreyAction_t, see table below
...tail varies per action
```

### `PreyAction_t` values (C++ `src/io/ioprey.hpp:57`)

| Id | Name                     | Tail bytes   | YAML file                        |
|----|--------------------------|--------------|----------------------------------|
| 0  | `PreyAction_ListReroll`  | *(none)*     | 03_prey_list_roll_free, 04_prey_list_roll_gold |
| 1  | `PreyAction_BonusReroll` | *(none)*     | 06_prey_bonus_reroll             |
| 2  | `PreyAction_MonsterSelection` | `u8 index` | 05_prey_list_select_monster |
| 3  | `PreyAction_ListAll_Cards`    | *(none)* | 08_prey_wildcard_reroll     |
| 4  | `PreyAction_ListAll_Selection`| `u16 raceId` | *(not covered — needs a wildcard roll first)* |
| 5  | `PreyAction_Option`      | `u8 option`  | 07_prey_lock_bonus               |

`PreyOption_t` values for action=5:
- 0 = `PreyOption_None`
- 1 = `PreyOption_AutomaticReroll`
- 2 = `PreyOption_Locked` (used by 07)

**Mismatch with task brief numbering.** The planning prompt enumerated
Prey sub-actions as 0..7 sequentially (`0=info, 1=unlock, 2=free roll,
3=gold roll, 4=select, 5=bonus reroll, 6=lock, 7=wildcard`). The real
C++ enum has 6 actions (0..5) with different semantics — the YAMLs use
the **real** values and document the mapping here:

| Brief said | Real C++ | Notes |
|------------|----------|-------|
| action 0 = info request | *(no such C2S)* | See 01_prey_slots_info below (AMBIGUOUS — uses 0xED instead) |
| action 1 = unlock slot | *(no such C2S)* | Slots unlock via premium / store only. 02 uses talkaction fallback (AMBIGUOUS). |
| action 2 = free roll  | real action 0 (`ListReroll`) | Free or paid is decided server-side on cooldown |
| action 3 = gold roll  | real action 0 (`ListReroll`) on another slot | Same opcode — server charges cards if cooldown not expired |
| action 4 = select monster | real action 2 (`MonsterSelection`) | Reads u8 index (grid slot), NOT u16 race_id |
| action 5 = bonus reroll | real action 1 (`BonusReroll`) | — |
| action 6 = lock bonus  | real action 5 (`Option`) | option=2 = Locked |
| action 7 = wildcard reroll | real action 3 (`ListAll_Cards`) | Opens the wildcard full list |

### Prey reroll prices (`config.lua` / C++ `prey_slot_price`)

| Source constant | Value | Used for |
|-----------------|-------|----------|
| `PREY_BONUS_REROLL_PRICE` | 1 prey card | action=1 BonusReroll |
| `PREY_SELECTION_LIST_PRICE` | 5 prey cards | action=0 ListReroll when `free_reroll_time > now`, and action=3 ListAll_Cards |
| Slot unlock cost | 25 store coins OR premium tier | *(no C2S path — store-driven)* |

Because `th_combat` starts with 0 prey cards, the gold-paid reroll in
`04_prey_list_roll_gold.yaml` will fail on a stock replay — the server
returns an error text packet and *not* an updated prey slot. That is
exactly the divergence case the harness wants to lock in. To get the
happy-path behavior, a `/test_give_preycards` talkaction would need to
top up the card pool before the roll (see "Required talkactions"
below).

## Task Hunting (AMBIGUOUS — no C2S parser in Canary)

Task Hunting is a farm subsystem that reuses the `PreySlot_t` enum
(slots 0..2, `getTaskHuntingSlotById`) and shares the same
`sendTaskHuntingData` S2C opcode family (0xBB ServerTaskHuntingData,
0xD1 ServerTaskHuntingBaseData, 0xED RESOURCE_TASK_HUNTING balance).

**It has no C2S opcode wired in Canary C++.** Evidence:

- `grep -n parseTaskHunting` in
  `Updates/winter-update-2025/src/server/network/protocol/protocolgame.cpp`
  returns zero hits.
- `IOPrey::parseTaskHuntingAction` exists (`src/io/ioprey.cpp:405`)
  and defines the full action enum below — but **nothing in the
  repository calls it**. It is dead code in `winter-update-2025`.
- `src/rust/server/protocol/protocolgame/parse.rs` mirrors this
  gap — the only task-hunting byte is `SERVER_TASK_HUNTING_DATA =
  0xBB` in `opcodes.rs:665`, S2C only.

### `PreyTaskAction_t` (`src/io/ioprey.hpp:75`) — for reference only

| Id | Name                          | Intended tail   |
|----|-------------------------------|-----------------|
| 0  | `PreyTaskAction_ListReroll`   | *(none)*        |
| 1  | `PreyTaskAction_RewardsReroll`| *(none)*        |
| 2  | `PreyTaskAction_ListAll_Cards`| *(none)*        |
| 3  | `PreyTaskAction_MonsterSelection` | `u8 upgrade + u16 raceId` |
| 4  | `PreyTaskAction_Cancel`       | *(none)*        |
| 5  | `PreyTaskAction_Claim`        | *(none)*        |

None of these are reachable from the client in the current protocol.
All four Task Hunting YAMLs therefore fall back to either the resource
balance poll (0xED RESOURCE_TASK_HUNTING = 0x32) or a talkaction
(`/test_task_hunting_*`). **All are marked `AMBIGUOUS — pending
parse.rs verification`** — if a future Canary update wires the
opcode, re-record against the new parser and replace the fallbacks
with real `task_hunting_action` variants.

Fallback payload suggestion for every task hunting YAML below:

```yaml
- type: request_resource_balance
  resource_type: 50        # RESOURCE_TASK_HUNTING = 0x32
```

and / or

```yaml
- type: say
  text: "/test_task_hunting_dashboard"    # relies on missing talkaction
```

## Charms (0xE4) — wire layout per `parse.rs:1583`

```
u8  action       # 0 = Unlock, 1 = Assign, 2 = Remove, 3 = ResetAll
u8  charm_id     # omitted when action == 3 (reset all)
u16 race_id      # only when action == 1
```

The existing `Action::BestiaryBuyCharm` variant in `action.rs:246`
already covers the full wire layout — **no new variant needed** for
charms. The YAMLs just re-use it.

### `charmRune_t` values (C++ `src/creatures/creatures_definitions.hpp:361`)

The charm_id is a `charmRune_t` (int8_t, -1 reserved for `CHARM_NONE`).
Our Rust enum at `src/rust/creatures/player/bestiary.rs:14` covers only
the first 19 runes (0..18). The extended winter-update-2025 set adds
6 more (19..24).

| Id | Name (C++)             | Category | Rust enum | Used in file |
|----|------------------------|----------|-----------|--------------|
| 0  | `CHARM_MAJOR_WOUND`    | Offensive | `CharmType::Wound`    | 30, 31, 32 |
| 1  | `CHARM_MAJOR_ENFLAME`  | Offensive | `CharmType::Enflame`  | — |
| 2  | `CHARM_MAJOR_POISON`   | Offensive | `CharmType::Poison`   | — |
| 3  | `CHARM_MAJOR_FREEZE`   | Offensive | `CharmType::Freeze`   | — |
| …  | …                      | …        | …         | —            |
| 22 | `CHARM_MAJOR_CARNAGE`  | Offensive | `CharmType::Carnage`  | — |

`Wound = 0` is the canonical "first offensive charm" used across all
three destructive tests (unlock / assign / unassign) because it is
the cheapest charm to unlock and the earliest one the player can
afford at level 100 with default charm points.

### Race ids used by the charm tests

| race_id | Monster | Source                                       |
|---------|---------|----------------------------------------------|
| 21      | rat     | `data-otservbr-global/monster/mammals/rat.lua` (also used by `cyclopedia/22_bestiary_monster_rat.yaml`) |
| 23      | cyclops | `data-otservbr-global/monster/giants/cyclops.lua` — *(not used here, listed for future expansion)* |

Rat is picked because it's the only seed monster with a stable low
`bestiaryToUnlock` value (200 kills) — low enough that a future
`/test_set_bestiary_progress rat 500` talkaction can make the assign
path succeed on demand.

## AMBIGUOUS — pending parse.rs verification

Six YAMLs send non-canonical payloads because the real C2S semantics
either do not exist or require server state our test seed cannot
produce. Each carries an `AMBIGUOUS` note in the YAML header.

| File                             | Reason                                    | Fallback                                           |
|----------------------------------|-------------------------------------------|----------------------------------------------------|
| 01_prey_slots_info.yaml          | No "get prey info" C2S — data is pushed    | 0xED `request_resource_balance` type=10 (PreyCards) |
| 02_prey_unlock_slot_2.yaml       | Slots unlock via store/premium, not C2S    | talkaction `/test_unlock_prey_slot 2`              |
| 20_task_hunting_dashboard.yaml   | No parseTaskHuntingAction caller in C++    | 0xED `request_resource_balance` type=50 (TaskHunt) |
| 21_task_hunting_slot_pick.yaml   | Same as above                              | talkaction `/test_task_hunting_pick 0 rat`         |
| 22_task_hunting_claim_reward.yaml| Same                                       | talkaction `/test_task_hunting_claim 0`            |
| 23_task_hunting_cancel.yaml      | Same                                       | talkaction `/test_task_hunting_cancel 0`           |
| 33_charm_list_active.yaml        | No "list charms" C2S — sendCharmData is push-only | 0xE5 Cyclopedia info_type=2 COMBATSTATS (carries charm bonuses in its reply) |

These are the cases that, once the harness gains the listed
talkactions OR the Rust parser gains a proper `TaskHuntingAction`
variant, should be upgraded from fallback to real opcodes.

## Required talkactions (for future green-path recordings)

None of these exist yet in `data/scripts/talkactions/gm/`. They are
needed to drive the seeded `th_combat` bot into the states the
"happy path" replays require.

| Command | Purpose | Used by |
|---------|---------|---------|
| `/test_unlock_prey_slot <slot>` | Force `PreyDataState_Inactive` on slot 1 or 2 without premium | 02_prey_unlock_slot_2 |
| `/test_give_preycards <amount>` | Top up `player->getPreyCards()` for gold rerolls | 04_prey_list_roll_gold, 07_prey_lock_bonus |
| `/test_give_wildcards <amount>` | Top up wildcard cards (separate pool from prey cards) | 08_prey_wildcard_reroll |
| `/test_reset_prey_cooldown <slot>` | Set `slot.free_reroll_time = 0` to force the free-reroll path | 03_prey_list_roll_free |
| `/test_give_charm_points <amount>` | Seed `player->setCharmPoints(N)` for 30_charm_unlock_wound | 30_charm_unlock_wound |
| `/test_set_bestiary_progress <monster> <kills>` | Set rat kill count over 200 so 31_charm_assign_to_race succeeds | 31_charm_assign_to_race |
| `/test_task_hunting_dashboard` | Print task hunting slot state to console (spammed parser log as a placeholder) | 20 |
| `/test_task_hunting_pick <slot> <monster>` | Manually pick a task slot monster (bypass missing C2S) | 21 |
| `/test_task_hunting_claim <slot>` | Manually claim rewards | 22 |
| `/test_task_hunting_cancel <slot>` | Manually cancel active task | 23 |

All of them should live under `data/scripts/talkactions/gm/` with a
`/test_*` prefix (matching the existing `test_teleport.lua` naming
convention) so they gate on GM access level like the current GM
command set.

## action.rs patch proposal (textual — DO NOT apply here)

The Prey YAMLs reference one new `Action` variant. Charms already have
`BestiaryBuyCharm`; Task Hunting is deferred until Canary wires a
parser. The byte layout below matches
`src/rust/server/protocol/protocolgame/parse.rs:1660` and the C++
reference in
`Updates/winter-update-2025/src/server/network/protocol/protocolgame.cpp:3228`.

```rust
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Action {
    // ... existing variants ...

    /// Prey slot action (0xEB).
    ///
    /// Wire layout per parse.rs:1660 and C++ parsePreyAction:
    ///     u8  slot          # 0..=2 (PreySlot_First / Second / Third)
    ///     u8  action        # PreyAction_t (0..5)
    ///     u8  index         # only when action == 2 (MonsterSelection)
    ///     u8  option        # only when action == 5 (Option)
    ///     u16 race_id       # only when action == 4 (ListAll_Selection)
    ///
    /// Note: the Rust parser at parse.rs:1660 reads slot THEN action
    /// (opposite to task-brief shorthand that writes `action=X slot=Y`).
    /// The YAML serializer below preserves the C++ / Rust order.
    ///
    /// Task Hunting (same S2C opcode family 0xBB/0xD1) has NO C2S
    /// parser in Canary C++ — see _README.md "AMBIGUOUS" section.
    /// A TaskHuntingAction variant would mirror this layout with
    /// `PreyTaskAction_t` action values 0..5 and a `u16 race_id`
    /// tail on action == 3 (MonsterSelection) only.
    PreyAction {
        slot: u8,
        action: u8,
        #[serde(default)]
        index: u8,
        #[serde(default)]
        option: u8,
        #[serde(default)]
        race_id: u16,
    },
}
```

Serializer sketch (inside `Action::to_payload`):

```rust
Action::PreyAction { slot, action, index, option, race_id } => {
    msg.add_u8(0xEB);
    msg.add_u8(*slot);
    msg.add_u8(*action);
    match *action {
        2 => msg.add_u8(*index),            // PreyAction_MonsterSelection
        4 => msg.add_u16(*race_id),         // PreyAction_ListAll_Selection
        5 => msg.add_u8(*option),           // PreyAction_Option
        _ => {}                             // 0, 1, 3 have no tail
    }
}
```

And a `describe` arm:

```rust
Action::PreyAction { slot, action, .. } => {
    format!("PreyAction(slot={}, action={})", slot, action)
}
```

### Future: BestiaryBuyCharm extension for action=0 listing

`BestiaryBuyCharm` currently models `action` as a plain `u8` — no
compile-time enum. If a future charm-list S2C push is ever wired to a
C2S trigger (the protocol today has `sendCharmData` but it's pushed
from the server with no client request), the variant can stay
byte-compatible but gain a named arm. For reference the C++ semantics
are:

| action | Name     | Tail | Notes |
|--------|----------|------|-------|
| 0      | Unlock   | charm_id | Upgrades / purchases the rune |
| 1      | Assign   | charm_id + race_id | Bind rune to bestiary race |
| 2      | Remove   | charm_id | Clears the rune's assignment (gold fee) |
| 3      | ResetAll | *(nothing)* | Full charm reset (big gold fee) |

No code change needed today — 30/31/32 reuse the existing variant as-is.

## Related known issues / future work

- **Task Hunting C2S dead code in Canary.** `IOPrey::parseTaskHuntingAction`
  in `src/io/ioprey.cpp:405` is defined but never called. Store modules
  appear to own the flow (`data/modules/*` on Canary). If our Rust
  server ever adds a real handler, re-record 20..23 against the new
  opcode and drop the talkaction fallbacks.

- **Prey cards seed.** `seed_test_db.sql` does not seed
  `player->preyCards` so every paid-reroll case fails silently on
  replay. Fix is either (a) a `/test_give_preycards` talkaction or
  (b) extending the seed to pre-load 100 cards on `th_combat`.

- **Charm Expansion + premium.** `th_combat` is not premium in the
  seed, so `IOBestiary::sendBuyCharmRune` caps the assign test
  (31_charm_assign_to_race) at 2 active runes. The first assign
  always succeeds but subsequent ones would hit the `limitRunes`
  branch.

- **Rust charm enum is 19 entries, C++ is 25.** `bestiary.rs:14`
  stops at `Carnage = 18`, C++ goes up to `CHARM_MAJOR_OVERFLUX = 24`.
  Not exercised here but worth flagging next time a charm batch is
  recorded — the extended runes would need new enum variants before
  any test that references `charm_id >= 19` can pass on Rust.

## What's NOT covered here

- Prey full wildcard flow (action=3 + action=4). Action 4 needs a
  prior action=3 to populate the wildcard list on the server, which
  in turn needs wildcard cards (a separate resource the seed does not
  provide). A dedicated two-step case is left for a future batch.
- Prey auto-reroll (`PreyOption_AutomaticReroll = 1`) — only one of
  the three Option values is exercised (Locked = 2).
- Charm `action=3` ResetAll — large side effect on the seed DB, not
  worth the regression churn.
- Premium-gated cases (preySlotsUnlocked=3, hasCharmExpansion=true).
- `sendCharmData` S2C dump — pushed by the server on charm screen
  open, not by a client request.
