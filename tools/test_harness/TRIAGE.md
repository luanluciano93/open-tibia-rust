# Scoreboard v3 Triage

This document triages 30 high-impact `DIVERGE` cases from the current scoreboard using only the committed goldens plus the Rust code in this workspace. Counts below refer to this 30-case subset, not to the full 238-case run.

Note: the Canary C++ source tree is not vendored in this workspace. Where a case YAML or audit note names a C++ flow, I use the Rust mirror and harness docs instead of inventing a fake C++ `file:line`.

## Summary

### Bucket counts

| Bucket | Count |
| --- | ---: |
| A | 1 |
| B | 11 |
| C | 9 |
| D | 1 |
| E | 8 |

### Subdir counts

| Subdir | Count |
| --- | ---: |
| root | 3 |
| cyclopedia | 5 |
| death_pvp | 5 |
| houses_market | 4 |
| party_guild | 3 |
| prey_hunting | 4 |
| progression | 4 |
| ui_modals | 2 |

### Top 5 impactful fixes

1. Preserve `resource_type` end-to-end for `SendResourceBalance` in `src/rust/server/protocol/game_loop.rs:1587`, `src/rust/game/game.rs:4231`, and `src/rust/server/protocol/protocolgame/send.rs:1649`. This directly fixes `prey_slots_info` and `task_hunting_dashboard`, and removes one dependency from `bosstiary_slot_select`.
2. Add the insufficient-charm early-return branch in `src/rust/game/game.rs:9400` using `src/rust/server/protocol/protocolgame/send.rs:229`. This fixes both `bestiary_overview` and `charm_unlock_wound`.
3. Replace the daily-reward stubs in `src/rust/server/protocol/game_loop.rs:1824` and `src/rust/server/protocol/game_loop.rs:1846` with module-compatible outputs. This covers `open_reward_wall` and `daily_reward_history`.
4. Promote corpse/reward preconditions with dedicated test helpers per `tools/test_harness/README.md:5`. This unlocks `open_corpse_container`, `quick_loot_single_corpse`, and `reward_chest_collect_all`.
5. Add a market-session setup helper before cancel/accept paths that currently stop on `!player.in_market` in `src/rust/game/game.rs:8401` and `src/rust/game/game.rs:8468`. This unlocks `market_cancel_offer` and `market_accept_offer`.

### Top 5 quick wins

1. `prey_slots_info` - small dispatch bug: preserve `resource_type` instead of hardcoding bank gold.
2. `task_hunting_dashboard` - same one-line family as `prey_slots_info`, just with resource type `0x32`.
3. `create_private_channel` - replace the placeholder channel id/name in `src/rust/server/protocol/game_loop.rs:2019`.
4. `forge_open_browser` - empty forge history only needs `last_page = 1` instead of `0`.
5. `imbuement_window_open` - `imbuement_type == 0` in `src/rust/server/protocol/game_loop.rs:1908` should be `1` for `SELECT_ITEM`.

## open_door

- **Path**: `cases/04_open_door.yaml`
- **Bucket**: C
- **Symptom**: Canary replies to the `UseItem` with `0xB4 "There is no way."` plus `0xEF 00 00` before the later walk packets. The current Rust door/item use path is expected to diverge on that blocked-use reply, not on the later movement itself.
- **Hypothesis**: The blocked-door path falls through Rust's generic item error mapping in `src/rust/game/item_system.rs:1512` and `src/rust/game/item_system.rs:2704`, but there is no branch that emits Canary's exact blocked-door text. The house-door guard at `src/rust/game/item_system.rs:1518` also hardcodes a different denial string.
- **Proposed fix**: Introduce a dedicated blocked-door/item-use error branch in `src/rust/game/item_system.rs:1518` or `src/rust/game/item_system.rs:2704` that emits the Canary text `"There is no way."` and preserves the follow-up effect packet path.
- **Effort**: small
- **References**:
  - `src/rust/game/item_system.rs:1512`
  - `src/rust/game/item_system.rs:1518`
  - `src/rust/game/item_system.rs:2704`
  - `tools/test_harness/SCOREBOARD.md:241`

## look_around

- **Path**: `cases/05_look_around.yaml`
- **Bucket**: C
- **Symptom**: Canary sends `0xB4` look text with the rich Cipsoft body for both self and ground tiles, and the self-look also appends `0x1D`. The current Rust fallback builder in `handle_look_at` emits a different description body, and the self-path likely does not match the exact Cipsoft formatting even when the opcode is correct.
- **Hypothesis**: `src/rust/game/game.rs:7862` only approximates the look text and falls back to ad-hoc strings if Lua dispatch does not fully handle the request. The fallback body includes `ItemID` lines and omits the exact self-look fields present in the golden.
- **Proposed fix**: Make `src/rust/game/game.rs:8031` the canonical path for look replies and only use the hardcoded fallback when Lua is unavailable; if the fallback remains, rewrite the self/ground description formatting in `src/rust/game/game.rs:7907` and `src/rust/game/game.rs:7982` to match Canary byte-for-byte.
- **Effort**: medium
- **References**:
  - `src/rust/game/game.rs:7862`
  - `src/rust/game/game.rs:7902`
  - `src/rust/game/game.rs:8031`
  - `src/rust/server/protocol/protocolgame/send.rs:1845`
  - `tools/test_harness/SCOREBOARD.md:237`

## walk_north

- **Path**: `cases/02_walk_north.yaml`
- **Bucket**: A
- **Symptom**: The golden is a single `0x6D` creature-move packet with an embedded map strip. This class of movement cases historically drifts on transient tile-add/tile-remove details rather than on the top-level action itself.
- **Hypothesis**: `tools/test_harness/src/diff.rs:238` already strips standalone `0x6A/0x6B/0x6C`, but it does not normalize the same transient add/update/remove patterns once they are embedded inside the move/map-slice stream produced by `src/rust/server/protocol/game_loop.rs:2247`.
- **Proposed fix**: Extend `tools/test_harness/src/diff.rs:269` to normalize embedded tile delta noise for movement/map-slice packets, or zero the transient creature/item ids inside the `0x6D` payload before diffing.
- **Effort**: small
- **References**:
  - `tools/test_harness/src/diff.rs:238`
  - `tools/test_harness/src/diff.rs:269`
  - `src/rust/server/protocol/game_loop.rs:2247`
  - `src/rust/server/protocol/protocolgame/send.rs:398`

## cyclopedia_character_recent_deaths

- **Path**: `cases/cyclopedia/04_cyclopedia_character_recent_deaths.yaml`
- **Bucket**: C
- **Symptom**: Canary returns a compact `0xDA` type-3 frame with all counters zeroed (`DA 03 00 00 00 00 00 00 00`). Rust's current world handler is more likely to emit the generic paginated recent-deaths shape for the logged-in player instead of the canonical zeroed empty frame for `character_id = 0`.
- **Hypothesis**: `src/rust/game/game.rs:9067` ignores `character_id` entirely and always binds the current player, then `src/rust/server/protocol/protocolgame/send.rs:3715` serializes `page/pages/count` from that local state. The parser gate at `src/rust/server/protocol/protocolgame/parse.rs:1603` already looks correct now, so the bug is world-side.
- **Proposed fix**: In `src/rust/game/game.rs:9067`, resolve the requested character id explicitly; when the target is `0` or not found, emit the zero-entry type-3 frame that matches Canary instead of reusing the current-player branch.
- **Effort**: small
- **References**:
  - `src/rust/server/protocol/protocolgame/parse.rs:1603`
  - `src/rust/game/game.rs:9067`
  - `src/rust/server/protocol/protocolgame/send.rs:3715`

## bestiary_monster_rat

- **Path**: `cases/cyclopedia/22_bestiary_monster_rat.yaml`
- **Bucket**: E
- **Symptom**: Canary sends a short `0xEF 00 00` side packet and then a compact 41-byte `0xD7` bestiary monster frame for race `21`. Rust currently hand-serializes a much more ad-hoc monster payload and is likely missing the exact field order and optional companion packet.
- **Hypothesis**: `src/rust/game/game.rs:9345` writes `0xD7` inline with a simplified field set instead of a dedicated builder that matches Canary's compact monster schema. There is no canonical `send_bestiary_monster_data` helper in `send.rs`, so the layout logic is duplicated and incomplete.
- **Proposed fix**: Move the `0xD7` serialization out of `src/rust/game/game.rs:9369` into a dedicated `send_*` builder that matches Canary's field order for occurrence, difficulty, rewards, thresholds, and optional side packet behavior; then call that builder from `handle_bestiary_send_monster_data`.
- **Effort**: medium
- **References**:
  - `src/rust/game/game.rs:9345`
  - `src/rust/game/game.rs:9369`
  - `src/rust/server/protocol/protocolgame/send.rs:2664`

## bestiary_overview

- **Path**: `cases/cyclopedia/23_bestiary_overview.yaml`
- **Bucket**: C
- **Symptom**: Canary answers `E4 00 00` with a single `0x15` FYI box saying the player does not have enough charm points. Rust's current charm handler always falls through to a charm-data refresh path instead of preserving the Canary failure branch.
- **Hypothesis**: `src/rust/game/game.rs:9400` only mutates state when points are sufficient, but it never returns early with a failure packet when points are insufficient. It then always serializes `send_bestiary_charms`, which is the wrong branch for this golden.
- **Proposed fix**: Add an explicit insufficient-points guard in `src/rust/game/game.rs:9403` that calls `send_fyi_box` from `src/rust/server/protocol/protocolgame/send.rs:229` and returns immediately; only successful unlock/update flows should reach `send_bestiary_charms`.
- **Effort**: medium
- **References**:
  - `src/rust/server/protocol/protocolgame/parse.rs:1583`
  - `src/rust/game/game.rs:9400`
  - `src/rust/server/protocol/protocolgame/send.rs:229`
  - `src/rust/server/protocol/protocolgame/send.rs:2703`

## bosstiary_entry_changed

- **Path**: `cases/cyclopedia/31_bosstiary_entry_changed.yaml`
- **Bucket**: E
- **Symptom**: Canary's `AE` request produces a large `0x61` bosstiary catalog payload (2922 bytes in the golden). Rust currently emits only the fixed threshold preamble and an empty `0x73` tail, which is structurally valid but far smaller than the reference.
- **Hypothesis**: `src/rust/server/protocol/game_loop.rs:1943` is still a local stub that calls `send_bosstiary_data_packet` from `src/rust/server/protocol/protocolgame/send.rs:4090` and then hardcodes an empty boss list. The full catalog builder is simply missing.
- **Proposed fix**: Replace the local stub in `src/rust/server/protocol/game_loop.rs:1943` with a world-backed bosstiary serializer that enumerates bosses, progression state, and entry rows, then emits the full `0x61`/`0x73` sequence through dedicated builders in `send.rs`.
- **Effort**: large
- **References**:
  - `src/rust/server/protocol/game_loop.rs:1943`
  - `src/rust/server/protocol/protocolgame/send.rs:4090`
  - `src/rust/server/protocol/protocolgame/send.rs:4120`
  - `PROTOCOL_AUDIT.md:64`
  - `PROTOCOL_AUDIT.md:81`
  - `PROTOCOL_AUDIT.md:104`

## bosstiary_slot_select

- **Path**: `cases/cyclopedia/32_bosstiary_slot_select.yaml`
- **Bucket**: E
- **Symptom**: Canary replies to `B0 01 00 00 00 00` with a long mixed payload that includes `0x61`, `0x62`, and several `0xEE` resource-balance packets. Rust's slot logic only rewrites a couple of storage keys and re-sends a simplified `0x62`.
- **Hypothesis**: `src/rust/game/game.rs:4581` and `src/rust/game/game.rs:4612` implement a reduced slot window with fake unlock thresholds and a fixed 20-hour cooldown, but they do not rebuild the full post-selection packet sequence that Canary emits.
- **Proposed fix**: Rework `src/rust/game/game.rs:4612` to call canonical bosstiary send helpers after slot changes, and expand `src/rust/server/protocol/protocolgame/send.rs:4120` so slot select replays the same `0x61 + 0x62 + cooldown/resource` sequence as Canary.
- **Effort**: large
- **References**:
  - `src/rust/game/game.rs:4581`
  - `src/rust/game/game.rs:4612`
  - `src/rust/server/protocol/protocolgame/send.rs:4120`
  - `src/rust/server/protocol/protocolgame/send.rs:4090`

## open_reward_wall

- **Path**: `cases/death_pvp/02_open_reward_wall.yaml`
- **Bucket**: E
- **Symptom**: Canary replies to `0xD8` with a very large reward-wall sequence that starts with resource balances and then streams the reward catalog. Rust still emits the tiny deterministic local stub described in `game_loop.rs`.
- **Hypothesis**: `src/rust/server/protocol/game_loop.rs:1824` hardcodes a minimal `0xD8` packet intended only to keep the client from crashing before the real module exists. The actual reward-wall builder is missing entirely.
- **Proposed fix**: Delete the stopgap stub at `src/rust/server/protocol/game_loop.rs:1824` and route the request through a real daily-reward serializer that emits the resource balances and reward entries Canary already records in the committed golden.
- **Effort**: large
- **References**:
  - `src/rust/server/protocol/game_loop.rs:1824`
  - `src/rust/server/protocol/protocolgame/parse.rs:1875`
  - `PROTOCOL_AUDIT.md:48`

## daily_reward_history

- **Path**: `cases/death_pvp/04_daily_reward_history.yaml`
- **Bucket**: E
- **Symptom**: Canary answers with `0xED` message dialog `"You don't have any entries yet."`. Rust currently answers with `0xD9` and `count = 0`, which is a different opcode and packet shape.
- **Hypothesis**: `src/rust/server/protocol/game_loop.rs:1846` implements the old empty-history stub instead of the UI dialog branch the real client sees. The helper Rust already has for generic dialogs is not being used here.
- **Proposed fix**: Change the empty-history branch in `src/rust/server/protocol/game_loop.rs:1846` to call `send_message_dialog` from `src/rust/server/protocol/protocolgame/send.rs:3059` with the Canary string, and only introduce a real `0xD9` history builder once populated history is supported.
- **Effort**: small
- **References**:
  - `src/rust/server/protocol/game_loop.rs:1846`
  - `src/rust/server/protocol/protocolgame/send.rs:3059`
  - `PROTOCOL_AUDIT.md:49`

## open_corpse_container

- **Path**: `cases/death_pvp/11_open_corpse_container.yaml`
- **Bucket**: B
- **Symptom**: The case description assumes `/test_spawn_corpse` has already placed a corpse at the target tile, but the committed Canary golden is the negative branch: `0xB4 "You cannot use this object."` with no container open. That means the current fixture is not reliably pinning the corpse state before record/replay.
- **Hypothesis**: The precondition is drifting, and Rust's special-case corpse opener at `src/rust/game/item_system.rs:1532` makes that drift visible because it auto-opens any container-like tile when local state differs. This case is still mostly measuring setup, not the real corpse-open flow.
- **Proposed fix**: Add the missing `/test_spawn_corpse` talkaction and call it from the YAML preamble; only once the corpse exists deterministically should `src/rust/game/item_system.rs:1551` be compared against Canary's open-container path.
- **Effort**: medium
- **References**:
  - `tools/test_harness/README.md:5`
  - `tools/test_harness/README.md:20`
  - `src/rust/game/item_system.rs:1532`
  - `src/rust/game/item_system.rs:1551`

## quick_loot_single_corpse

- **Path**: `cases/death_pvp/12_quick_loot_single_corpse.yaml`
- **Bucket**: B
- **Symptom**: The case expects a spawned rat corpse and a stable tile/container state, but the current golden is a generic negative-path mix rather than a deterministic loot transfer. That makes the diff sensitive to whether the corpse exists at all, not to the quick-loot protocol itself.
- **Hypothesis**: The missing `/test_spawn_corpse` setup is the primary problem. `src/rust/game/game.rs:3586` consumes `tile_containers` and open containers opportunistically, so replaying without a pinned corpse state will drift quickly between "nothing to loot", inventory refreshes, and text-message branches.
- **Proposed fix**: Add a pre-case helper that spawns the corpse and its loot at the exact position before the `QuickLoot` packet; then re-record the positive-path golden and compare Rust's quick-loot transfer logic from `src/rust/game/game.rs:3586`.
- **Effort**: medium
- **References**:
  - `tools/test_harness/README.md:5`
  - `src/rust/game/game.rs:3586`
  - `src/rust/game/item_system.rs:1551`

## reward_chest_collect_all

- **Path**: `cases/death_pvp/14_reward_chest_collect_all.yaml`
- **Bucket**: B
- **Symptom**: The YAML explicitly says `/test_give_reward` must seed pending reward items before recording, but the current golden is the empty negative branch `0xB4 "Sorry, not possible."`. That means the case is not currently exercising reward collection at all.
- **Hypothesis**: The precondition is unpinned. Rust's handler at `src/rust/game/game.rs:4484` ignores the original position/item tuple and instead drains synthetic storage keys, so when there are no seeded rewards the replay falls into a different empty-state behavior than Canary.
- **Proposed fix**: Add `/test_give_reward` to the case preamble so the positive reward-collection branch becomes deterministic; only after that should the Rust storage-drain shortcut in `src/rust/game/game.rs:4488` be compared to the reference flow.
- **Effort**: medium
- **References**:
  - `tools/test_harness/README.md:5`
  - `src/rust/server/protocol/protocolgame/parse.rs:1774`
  - `src/rust/game/game.rs:4484`

## cyclopedia_house_list

- **Path**: `cases/houses_market/03_cyclopedia_house_list.yaml`
- **Bucket**: E
- **Symptom**: Canary sends `0xEF 00 00` followed by an empty `0xC7` house-list packet. Rust's local stub only synthesizes the bare `0xC7` response, so even the empty-list path is not byte-identical.
- **Hypothesis**: `src/rust/server/protocol/game_loop.rs:1985` bypasses any real house-list service and returns a minimal `0xC7` immediately. That loses whatever prelude/side packet Canary emits before the list, even when the list itself is empty.
- **Proposed fix**: Route `action_type = 0` through a dedicated house-list send path instead of the local stub; if the result set is empty, still preserve the exact prelude and `0xC7` envelope seen in the golden.
- **Effort**: small
- **References**:
  - `src/rust/server/protocol/protocolgame/parse.rs:1230`
  - `src/rust/server/protocol/game_loop.rs:1985`
  - `src/rust/server/protocol/protocolgame/send.rs:3565`

## cyclopedia_house_transfer

- **Path**: `cases/houses_market/05_cyclopedia_house_transfer.yaml`
- **Bucket**: D
- **Symptom**: Canary's action-4 transfer-accept path returns a short `0xC3` house-auction message. Rust currently drops all `CyclopediaHouseAuction` sub-actions into the same empty-list stub and never reaches an action-specific transfer handler.
- **Hypothesis**: `src/rust/server/protocol/protocolgame/parse.rs:1230` correctly preserves `action_type` plus raw data, but `src/rust/server/protocol/game_loop.rs:1985` never dispatches sub-action `4` to a real transfer-accept implementation. The C2S sub-handler is effectively missing.
- **Proposed fix**: Decode the action-4 payload in the world layer and call `send_house_auction_message` from `src/rust/server/protocol/protocolgame/send.rs:3577` instead of the generic `0xC7` stub.
- **Effort**: medium
- **References**:
  - `src/rust/server/protocol/protocolgame/parse.rs:1230`
  - `src/rust/server/protocol/game_loop.rs:1985`
  - `src/rust/server/protocol/protocolgame/send.rs:3577`

## market_cancel_offer

- **Path**: `cases/houses_market/35_market_cancel_offer.yaml`
- **Bucket**: B
- **Symptom**: The golden only contains the coin-balance update frame (`F2 01 DF 01 ...`), not the richer cancel-offer refresh path described in the YAML comments. This strongly suggests the current fixture is not entering the same market-session state that Rust expects before canceling.
- **Hypothesis**: `src/rust/game/game.rs:8401` immediately returns when `!player.in_market`, so unless the case opens the market first, Rust never reaches the DB lookup or cancel serializer. The case also depends on a seeded `(timestamp, counter)` row and an open market UI state.
- **Proposed fix**: Add a deterministic market-setup preamble that opens the market window and seeds the known offer before `F7`; only then compare the actual cancel path from `src/rust/game/game.rs:8401` and `src/rust/server/protocol/protocolgame/send.rs:2547`.
- **Effort**: medium
- **References**:
  - `tools/test_harness/README.md:5`
  - `src/rust/server/protocol/protocolgame/parse.rs:1745`
  - `src/rust/game/game.rs:8401`
  - `src/rust/server/protocol/protocolgame/send.rs:2453`
  - `src/rust/server/protocol/protocolgame/send.rs:2547`

## market_accept_offer

- **Path**: `cases/houses_market/36_market_accept_offer.yaml`
- **Bucket**: B
- **Symptom**: Like the cancel case, the current Canary golden is only the coin-balance update frame. That means the replay is not consistently reaching the full accept-offer trade/update flow.
- **Hypothesis**: `src/rust/game/game.rs:8468` also short-circuits on `!player.in_market`, and the case depends on both a seeded market row and an active market session. Without that setup, the comparison never exercises the real accept path.
- **Proposed fix**: Add a market-entry helper before `F8`, keep the seeded offer stable, and then compare the actual accept path in `src/rust/game/game.rs:8468` including the follow-up builder calls in `src/rust/server/protocol/protocolgame/send.rs:2475`.
- **Effort**: medium
- **References**:
  - `tools/test_harness/README.md:5`
  - `src/rust/server/protocol/protocolgame/parse.rs:1750`
  - `src/rust/game/game.rs:8468`
  - `src/rust/server/protocol/protocolgame/send.rs:2453`
  - `src/rust/server/protocol/protocolgame/send.rs:2475`

## party_leave

- **Path**: `cases/party_guild/04_party_leave.yaml`
- **Bucket**: B
- **Symptom**: The golden is the negative branch `0xB4 "You cannot leave party, contact the administrator."` plus `0x1D`. The case YAML itself says it needs an already-existing party, so the current recording is not pinning the intended precondition.
- **Hypothesis**: The case is replaying without a deterministic party membership, so Rust's message path in `src/rust/game/game.rs:2165` is being compared against Canary's "not really in the target state" response. This is a setup problem before it is a protocol problem.
- **Proposed fix**: Add `/test_create_party th_walker,th_combat` or an equivalent party setup step before the packet, then re-record against Canary so `handle_leave_party_internal` is compared on the real leave flow.
- **Effort**: medium
- **References**:
  - `tools/test_harness/README.md:5`
  - `src/rust/game/game.rs:1811`
  - `src/rust/game/game.rs:2165`

## create_private_channel

- **Path**: `cases/party_guild/32_create_private_channel.yaml`
- **Bucket**: C
- **Symptom**: Canary returns a fully populated `0xB2` channel packet with a real channel id (`0x0064` in the golden), the player's possessive channel name, and self present in the joined-users list. Rust returns the placeholder channel id `0xFFFF`, `"Private Channel"`, and empty user lists.
- **Hypothesis**: `src/rust/server/protocol/game_loop.rs:2019` is still the original stub. It never derives the channel name from the player and never populates the member vectors.
- **Proposed fix**: Replace the placeholder response in `src/rust/server/protocol/game_loop.rs:2019` with a deterministic local builder that uses the actor name for the channel label and inserts the actor into the joined-users list.
- **Effort**: small
- **References**:
  - `src/rust/server/protocol/protocolgame/parse.rs:1219`
  - `src/rust/server/protocol/game_loop.rs:2019`

## trade_cancel

- **Path**: `cases/party_guild/43_trade_cancel.yaml`
- **Bucket**: B
- **Symptom**: The golden is the active-trade cancel branch: text `"Trade cancelled."` followed by a close-trade byte. The YAML marks the case as blocked because it requires an already-open live trade session, so the current diff is dominated by setup drift.
- **Hypothesis**: Without a pre-opened trade, Rust's `src/rust/game/game.rs:5149` has nothing to close and can legitimately emit nothing. The protocol mismatch is secondary to the missing trade-state precondition.
- **Proposed fix**: Add a helper that establishes a live trade session just before `trade_cancel`; then compare the real close path through `src/rust/game/game.rs:5149` and `src/rust/server/protocol/protocolgame/send.rs:2017`.
- **Effort**: medium
- **References**:
  - `tools/test_harness/README.md:5`
  - `src/rust/game/game.rs:4980`
  - `src/rust/game/game.rs:5149`
  - `src/rust/server/protocol/protocolgame/send.rs:2017`

## prey_slots_info

- **Path**: `cases/prey_hunting/01_prey_slots_info.yaml`
- **Bucket**: C
- **Symptom**: Canary echoes the requested resource type and returns `EE 0A` with a zero u64 payload. Rust currently answers from the bank-gold path, so the very first payload byte after `0xEE` is expected to be wrong.
- **Hypothesis**: `src/rust/server/protocol/game_loop.rs:1587` drops the `resource_type` when converting to `PlayerToWorldMessage`, and `src/rust/game/game.rs:4231` hardcodes `0x00` as the output type instead of calling the generic `send_resource_balance` helper.
- **Proposed fix**: Thread `resource_type` through the world message, then replace the inline writer in `src/rust/game/game.rs:4231` with `send_resource_balance` from `src/rust/server/protocol/protocolgame/send.rs:1649`.
- **Effort**: small
- **References**:
  - `src/rust/server/protocol/protocolgame/parse.rs:1671`
  - `src/rust/server/protocol/game_loop.rs:1587`
  - `src/rust/game/game.rs:4231`
  - `src/rust/server/protocol/protocolgame/send.rs:1649`

## prey_list_roll_free

- **Path**: `cases/prey_hunting/03_prey_list_roll_free.yaml`
- **Bucket**: B
- **Symptom**: The case description says this path is only deterministic if a cooldown-reset helper runs first, but the current golden is a paid-branch error dialog about not having enough money. That means the fixture is not pinning the prey cooldown/state before replay.
- **Hypothesis**: The absent `/test_reset_prey_cooldown 0` helper is the main issue. Rust's prey handler in `src/rust/game/game.rs:4245` also skips the real cooldown/payment logic, but the first blocker is that record and replay are not reaching the same branch.
- **Proposed fix**: Add the missing cooldown-reset talkaction and invoke it before `0xEB`; after that, compare the positive selection-state branch and only then tighten the Rust prey logic itself.
- **Effort**: medium
- **References**:
  - `tools/test_harness/README.md:5`
  - `src/rust/server/protocol/protocolgame/parse.rs:1660`
  - `src/rust/game/game.rs:4245`
  - `src/rust/server/protocol/protocolgame/send.rs:3971`

## task_hunting_dashboard

- **Path**: `cases/prey_hunting/20_task_hunting_dashboard.yaml`
- **Bucket**: C
- **Symptom**: Canary returns `EE 32` with a zero u64 payload. Rust shares the same `SendResourceBalance` bug family as `prey_slots_info`, so it is expected to answer with the wrong type byte.
- **Hypothesis**: The exact same dispatch hole applies here: `resource_type` is discarded before the world layer, then `src/rust/game/game.rs:4231` always serializes bank gold.
- **Proposed fix**: Reuse the `prey_slots_info` fix: preserve `resource_type` through `game_loop.rs:1587` and emit through `send_resource_balance` in `send.rs:1649`.
- **Effort**: small
- **References**:
  - `src/rust/server/protocol/protocolgame/parse.rs:1671`
  - `src/rust/server/protocol/game_loop.rs:1587`
  - `src/rust/game/game.rs:4231`
  - `src/rust/server/protocol/protocolgame/send.rs:1649`

## charm_unlock_wound

- **Path**: `cases/prey_hunting/30_charm_unlock_wound.yaml`
- **Bucket**: C
- **Symptom**: Canary responds to the unlock attempt with a single `0x15` FYI box stating the player lacks charm points. Rust currently continues into the generic charm-data refresh path even when the unlock cannot succeed.
- **Hypothesis**: `src/rust/game/game.rs:9403` lacks an explicit failure branch for insufficient charm points. It silently skips the state mutation but still emits `send_bestiary_charms`, which is the wrong packet sequence for this negative path.
- **Proposed fix**: Add the same early-return failure branch as `bestiary_overview`: on insufficient points, call `send_fyi_box` and stop before `send_bestiary_charms`.
- **Effort**: medium
- **References**:
  - `src/rust/server/protocol/protocolgame/parse.rs:1583`
  - `src/rust/game/game.rs:9400`
  - `src/rust/server/protocol/protocolgame/send.rs:229`
  - `src/rust/server/protocol/protocolgame/send.rs:2703`

## forge_open_browser

- **Path**: `cases/progression/10_forge_open_browser.yaml`
- **Bucket**: E
- **Symptom**: Canary's empty forge-history packet is `88 00 00 01 00 00`, so even the empty page advertises `last_page = 1`. Rust's local stub uses `last_page = 0`.
- **Hypothesis**: `src/rust/server/protocol/game_loop.rs:1964` writes the empty-history packet manually and sets both page counters to zero, bypassing the canonical builder in `send.rs`.
- **Proposed fix**: Replace the manual stub in `src/rust/server/protocol/game_loop.rs:1964` with `send_forge_history(&mut msg, 0, 1, &[])` from `src/rust/server/protocol/protocolgame/send.rs:2913`.
- **Effort**: small
- **References**:
  - `src/rust/server/protocol/protocolgame/parse.rs:1338`
  - `src/rust/server/protocol/game_loop.rs:1964`
  - `src/rust/server/protocol/protocolgame/send.rs:2913`

## forge_enter_fusion

- **Path**: `cases/progression/11_forge_enter_fusion.yaml`
- **Bucket**: B
- **Symptom**: The case description itself says the current seed character is below forge-unlock level and therefore records a failure path instead of a real fusion. The committed golden is that generic failure dialog plus close-forge byte.
- **Hypothesis**: This case is still mostly exercising missing setup, not real fusion behavior. Until level, items, dust, and cores are pinned, Rust's forge logic in `src/rust/game/game.rs:3833` cannot be compared meaningfully against the reference.
- **Proposed fix**: Add `/test_forge_unlock` or equivalent setup for level/items/resources before the packet, then re-record the happy path. Only after that should the result/error serialization in `src/rust/game/game.rs:3844` and `src/rust/server/protocol/protocolgame/send.rs:2989` be triaged.
- **Effort**: medium
- **References**:
  - `tools/test_harness/README.md:5`
  - `src/rust/server/protocol/protocolgame/parse.rs:1307`
  - `src/rust/game/game.rs:3833`
  - `src/rust/server/protocol/protocolgame/send.rs:2989`

## forge_enter_transfer

- **Path**: `cases/progression/12_forge_enter_transfer.yaml`
- **Bucket**: B
- **Symptom**: As with fusion, the current case description documents missing forge prerequisites, and the golden is a generic error path rather than a real transfer result. That means the replay is not yet pinning the intended transfer precondition.
- **Hypothesis**: Without a donor item at the required tier, a receiver item, enough dust, and forge unlock, the current comparison is mostly about setup drift. Rust's transfer logic in `src/rust/game/game.rs:3890` cannot be meaningfully validated yet.
- **Proposed fix**: Add a deterministic forge-setup helper before `0xBF action=1`, then re-record the positive transfer path and compare it against Rust's real transfer result serializer.
- **Effort**: medium
- **References**:
  - `tools/test_harness/README.md:5`
  - `src/rust/server/protocol/protocolgame/parse.rs:1307`
  - `src/rust/game/game.rs:3890`
  - `src/rust/server/protocol/protocolgame/send.rs:2989`

## imbuement_window_open

- **Path**: `cases/progression/20_imbuement_window_open.yaml`
- **Bucket**: C
- **Symptom**: Canary returns a `0xB4` failure message `"This item is not imbuable."` for the current fixture. Rust's local imbuement-window handler is still keyed to the wrong subtype constant, so even the negative branch will not line up cleanly.
- **Hypothesis**: `src/rust/server/protocol/game_loop.rs:1908` treats `imbuement_type == 0` as `SELECT_ITEM`, but the parser and case use `1` for that subtype. This is the exact constant bug already called out in the audit.
- **Proposed fix**: Flip the subtype check in `src/rust/server/protocol/game_loop.rs:1908` from `0` to `1`, then reuse `send_imbuement_window` from `src/rust/server/protocol/protocolgame/send.rs:2998` for the structured branch instead of open-coding the packet.
- **Effort**: small
- **References**:
  - `src/rust/server/protocol/protocolgame/parse.rs:1271`
  - `src/rust/server/protocol/game_loop.rs:1904`
  - `src/rust/server/protocol/protocolgame/send.rs:2998`
  - `PROTOCOL_AUDIT.md:20`
  - `PROTOCOL_AUDIT.md:103`

## wrap_item

- **Path**: `cases/ui_modals/20_wrap_item.yaml`
- **Bucket**: B
- **Symptom**: The golden is the negative branch `"You may construct this only inside a house."` and the YAML explicitly says the sprite id is still a placeholder that must be confirmed against the seed map. So the current recording is not pinning a real wrapable house-owned item.
- **Hypothesis**: The fixture is under-specified. Rust's wrap handler in `src/rust/game/game.rs:6293` has separate branches for outside-house, non-owner, non-wrapable, wrap, and unwrap, so replaying the placeholder temple tile is mostly measuring setup drift.
- **Proposed fix**: Add a helper that places a confirmed wrapable decoration inside an owned house, then re-record the actual wrap path. Only then does it make sense to compare `src/rust/game/game.rs:6306` and `src/rust/game/game.rs:6364` against Canary.
- **Effort**: medium
- **References**:
  - `tools/test_harness/README.md:5`
  - `src/rust/game/game.rs:6293`
  - `src/rust/game/game.rs:6306`
  - `src/rust/game/game.rs:6364`

## browse_field_floor

- **Path**: `cases/ui_modals/30_browse_field_floor.yaml`
- **Bucket**: E
- **Symptom**: Canary sends a `0x6E` open-container packet for `"Browse Field"` followed by `0x1D`. Rust builds the virtual container with a different hardcoded container type id (`470`), a synthetic cid formula, and filtered contents, so the empty-floor packet metadata is unlikely to match the reference.
- **Hypothesis**: `src/rust/game/game.rs:6126` hardcodes `Container::new(470, 30)` and a local cid formula, while `src/rust/server/protocol/protocolgame/send.rs:4524` serializes generic open-container metadata. Canary's virtual browse-field container uses different constants and likely appends the extra `0x1D` marker.
- **Proposed fix**: Replace the local browse-field constants in `src/rust/game/game.rs:6159` and `src/rust/game/game.rs:6163` with Canary's virtual-container ids/metadata, and preserve the follow-up `0x1D` sequence when sending the open-container frame.
- **Effort**: medium
- **References**:
  - `src/rust/game/game.rs:6126`
  - `src/rust/game/game.rs:6159`
  - `src/rust/game/game.rs:6163`
  - `src/rust/server/protocol/protocolgame/send.rs:4524`
