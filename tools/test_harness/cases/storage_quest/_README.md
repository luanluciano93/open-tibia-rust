# storage_quest cases

Spec-first test harness YAMLs for player storage values, quest log, quest
line, and quest tracker coverage. All files live only in
`tools/test_harness/cases/storage_quest/`.

Current status: every file in this directory is intentionally `BLOCKED`.
The server-side parser already knows how to read `0xF0`, `0xF1`, and `0xD0`,
but the harness still lacks dedicated action serializers for those opcodes, so
the YAMLs reserve filenames, preconditions, and payload notes without adding
unsupported action tags that would break serde parsing.

## Case list

- `01_request_quest_log.yaml` - baseline `0xF0` request with no payload.
- `02_request_quest_line_first.yaml` - baseline `0xF1 quest_id=1`.
- `03_request_quest_line_unknown.yaml` - unknown quest id path; human request
  was `99999`, wire-safe placeholder is `65535`.
- `04_request_quest_line_zero.yaml` - `0xF1 quest_id=0` edge case.
- `10_quest_log_after_storage_set.yaml` - quest log after synthetic
  `/test_storage_set 1000 1`.
- `11_quest_log_after_quest_complete.yaml` - quest log after synthetic
  `/test_storage_set 1000 2`.
- `12_quest_log_multiple_quests.yaml` - multiple synthetic quest storages
  before requesting the log.
- `20_quest_log_during_combat.yaml` - open the quest log while an attack is
  already active.
- `21_quest_log_inside_house.yaml` - quest log from a house-area start tile.
- `22_quest_log_in_pz.yaml` - quest log from the default temple Protection Zone.
- `30_storage_set_via_talkaction.yaml` - placeholder for
  `/test_storage_set 1000 42`.
- `31_storage_get_via_talkaction.yaml` - placeholder for
  `/test_storage_get 1000`.
- `32_storage_clear_quest_storage.yaml` - placeholder for
  `/test_storage_clear 1000`.
- `40_quest_log_then_immediate_quest_line.yaml` - chained `0xF0` then `0xF1`
  with no extra settle time.
- `41_quest_line_invalid_then_valid.yaml` - invalid `0xF1` immediately followed
  by a valid one.
- `42_quest_log_after_logout_login.yaml` - logout, login again, then request
  quest log.
- `50_track_quest_set.yaml` - `0xD0` with a non-empty mission id list.
- `51_track_quest_clear.yaml` - `0xD0` clear/reset with an empty mission list.

## Why every case is BLOCKED

- All 18 files are blocked by the same harness gap:
  `tools/test_harness/src/action.rs` does not currently expose `quest_log`,
  `quest_line`, or `track_quest` actions.
- `10`, `11`, `12`, `30`, `31`, and `32` are additionally blocked by missing
  dedicated `/test_storage_*` talkactions.
- `20` also needs a live spawned target cid at record time, following the same
  placeholder-cid pattern already used by the combat batch.
- `42` also needs multi-session reconnect support in the harness runner; the
  current runner can serialize `logout`, but not log in a second time inside a
  single script.

The YAMLs stay parse-clean because unsupported wire actions are documented as
comments plus top-level `todo_*` metadata instead of unknown `type:` tags.

## Talkactions needed next session

Needed specifically for this batch; do not create them in this contribution:

- `/test_storage_set <storage_id> <value>`
  Purpose: set a storage on the logged-in test character and emit a stable
  success/failure text response.
- `/test_storage_get <storage_id>`
  Purpose: return one deterministic text line with the current storage value.
- `/test_storage_clear <storage_id>`
  Purpose: clear or reset the storage to `-1` with deterministic text output.
- Optional `/test_quest_seed <quest_id> <stage>`
  Purpose: if the next session wants high-level quest staging instead of raw
  storage mutation, this would be cleaner than chaining multiple storage sets.

Relevant existing admin commands:

- `data/scripts/talkactions/god/manage_storage.lua` already provides
  `/getstorage` and `/setstorage`.
- `/getstorage` is `groupType("gamemaster")`, but `/setstorage` is
  `groupType("god")`, so the generic pair is not a clean drop-in replacement
  for the seeded harness characters.
- Even if `/setstorage` were promoted later, the harness would still benefit
  from `/test_storage_*` wrappers with stable output contracts tailored to
  record/replay.

## C2S opcode coverage reserved here

Primary target opcodes:

| Opcode | Name | Files |
|--------|------|-------|
| `0xD0` | `TrackQuest` | `50`, `51` |
| `0xF0` | `QuestLog` | `01`, `10`, `11`, `12`, `20`, `21`, `22`, `40`, `42` |
| `0xF1` | `QuestLine` | `02`, `03`, `04`, `40`, `41` |

Auxiliary already-serializable opcodes used as preconditions inside placeholders:

| Opcode | Name | Files |
|--------|------|-------|
| `0x14` | `Logout` | `42` |
| `0x96` | `Say` | `10`, `11`, `12`, `30`, `31`, `32` |
| `0xA1` | `Attack` | `20` |

## Notes

### quest_id range

- `parse.rs` reads `quest_id` as `u16`, not `u32`.
- Because of that, the brief's `quest_id=99999` cannot be serialized on wire.
- `03_request_quest_line_unknown.yaml` and
  `41_quest_line_invalid_then_valid.yaml` preserve `99999` as the human
  request but document `65535` as the future on-wire invalid value.

### storage_id convention

- The storage placeholders use ids `1000`, `1001`, and `1002` because the
  task brief already referenced `1000`.
- Treat those ids as harness-local synthetic ids only.
- When the dedicated `/test_storage_*` talkactions land, reserve a small
  stable range like `1000-1099` for test-only storage fixtures so the goldens
  do not depend on quest-specific real datapack storages.

### parse.rs references

- `src/rust/server/protocol/protocolgame/parse.rs:327-328` documents
  `0xD0 TrackQuest`.
- `src/rust/server/protocol/protocolgame/parse.rs:478-482` declares
  `QuestLog` and `QuestLine { quest_id: u16 }`.
- `src/rust/server/protocol/protocolgame/parse.rs:1687-1690` parses
  `0xF0` and `0xF1`.
- `src/rust/server/protocol/protocolgame/parse.rs:1857-1868` parses
  `0xD0`.
- `src/rust/server/protocol/protocolgame/parse.rs:2349-2363` contains unit
  tests for `QuestLog` and `QuestLine`.

### Related server-side callbacks

- `data/scripts/eventcallbacks/player/on_request_quest_log.lua` calls
  `player:sendQuestLog()`.
- `data/scripts/eventcallbacks/player/on_request_quest_line.lua` calls
  `player:sendQuestLine(questId)`.
- `data/scripts/eventcallbacks/player/on_storage_update.lua` calls
  `player:updateStorage(...)`.

That split means the parser and the Lua/eventcallback side already exist; the
missing link for this batch is the harness serializer plus dedicated
deterministic storage fixtures.
