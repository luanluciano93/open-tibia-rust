# ui_modals — Modal windows, text windows, wrap kits, browse field

Cases that exercise the "secondary UI" C2S opcodes: modal dialogs,
writable text windows (books / signs / parcels), wrap-kit furniture
toggling, tile browse, and the `/stow` talkaction family.

All cases use `character: th_walker` and `start_at: [32369, 32241, 7]`
(Thais temple).

## Files

| #  | File                                     | Opcode(s) | Action used                 |
|----|------------------------------------------|-----------|-----------------------------|
| 01 | `01_modal_window_spawn_via_talkaction.yaml` | 0x96      | `say`                    |
| 02 | `02_modal_window_answer_ok.yaml`         | 0x96+0xF9 | `say`,`modal_window_answer` |
| 03 | `03_modal_window_answer_cancel.yaml`     | 0x96+0xF9 | `say`,`modal_window_answer` |
| 04 | `04_modal_window_with_choices.yaml`      | 0x96+0xF9 | `say`,`modal_window_answer` |
| 10 | `10_write_book.yaml`                     | 0x89      | `text_window_write` (exists)|
| 11 | `11_write_sign_on_floor.yaml`            | 0x89      | `text_window_write` (exists)|
| 12 | `12_write_parcel_label.yaml`             | 0x89      | `text_window_write` (exists)|
| 13 | `13_write_empty_text_close.yaml`         | 0x89      | `text_window_write` (exists)|
| 20 | `20_wrap_item.yaml`                      | 0x8B      | `wrap_item`                 |
| 21 | `21_unwrap_item.yaml`                    | 0x8B      | `wrap_item`                 |
| 30 | `30_browse_field_floor.yaml`             | 0xCB      | `browse_field`              |
| 40 | `40_stow_away_nearby.yaml`               | 0x96      | `say`                    |

## Opcodes covered

- **0x89 TextWindow** (books, signs, parcel labels, cancel-with-empty)
- **0x8B WrapableItem** (wrap + unwrap — same opcode, different server branch)
- **0xCB BrowseField** (right-click floor → Browse Field)
- **0xF9 ModalWindowAnswer** (OK, Cancel, with radio choice)
- **0x96 Say** (as transport for talkactions `/modal_test_create` and `/stow all`)

Implicitly exercised via server reactions only (no dedicated C2S):
- **0xFA SERVER_MODAL_DIALOG** (response to `/modal_test_create`)
- **0xAE SERVER_TEXT_WINDOW** (must have been emitted prior to cases 10–13)
- **0xF6 SERVER_SUPPLY_STASH** (reaction to `/stow all`)

## Opcode audit — what the task prompt had right and wrong

The prompt referenced these mappings; here is the actual layout per
`src/rust/server/protocol/protocolgame/parse.rs`:

| Prompt said           | Actually is (parse.rs line)      | Notes |
|-----------------------|----------------------------------|-------|
| `0xF9 ModalWindowAnswer` | ✅ correct (parse.rs:1762)    | `u32 window_id + u8 button + u8 choice` |
| `0x88 WriteText`      | ❌ 0x88 is `UpArrowContainer` (parse.rs:1012) | Book / sign write is **0x89** |
| `0x89 TextWindow`     | ✅ correct (parse.rs:1018)       | `u32 window_text_id + string new_text` |
| `0x8B WrapableItem`   | ✅ correct (parse.rs:1034)       | `Position + u16 sprite_id + u8 stack_pos` |
| `0x76 InspectionObject` | ❌ actually **0xCD** (parse.rs:`InspectionObject`) | 0x76 is a S2C variant |

Corrections are reflected in the per-case YAML comments.

## Writable items on the seed map

The test seed (`tools/test_harness/scripts/seed_test_db.sql`) spawns
`th_walker` in the Thais temple but does NOT hand out any writable
books / scrolls / signs by default. Cases 10–13 therefore assume the
operator either:

1. Adds writable items to the seed before recording (preferred) —
   e.g. append a `th_walker_writable_bookshelf` account fixture to
   `scripts/seed_test_db.sql` that drops a writable book in the
   player's first backpack slot; OR
2. Manually uses `/i <sprite_id>` before running the record side
   to spawn a book in inventory (requires GM flag, `th_walker` has
   `group_id = 2` in the seed, so this works).

Known writable sprites in the Canary datapack:
- `1948` — writable book (blue, 4-page)
- `1949` — writable book (red, 4-page)
- `1950` — writable book (green, 4-page)
- `1951` — writable book (brown, 4-page)
- `2817` — writable parchment
- `2818` — writable parchment (small)
- `8982` — writable wall sign (plaque)

The operator should pick one and drop it near `th_walker` before
recording cases 10–13. The `window_text_id` in each YAML is faked
because the harness cannot yet read the prior 0xAE round-trip and
feed it back — if Canary and Rust diverge on this ID, normalize in
`diff.rs` just like `CreatureSay.statement_id` already is.

## Wrapable items on the seed map

Same situation: the seed does not hand out a wrapable decoration by
default. Operator must either:

1. Buy / spawn a wrapable chair / statue / trophy in-world and place
   it on `[32370, 32241, 7]` (one tile east of `th_walker`) before
   recording; OR
2. Pick a different pos in the YAML that already has a wrapable
   item in the seed datapack. (As of this writing I could not find
   one — the temple area is deliberately empty.)

Known wrapable kit ranges (from the Canary `items.xml` attribute
`wrapableTo` / `unWrapableTo`):
- `3901..3920` — miscellaneous wrap kits
- `5811`       — kit variant used by several statues
- `11117..`    — newer furniture wrap range

The `sprite_id` values in cases 20 / 21 are **placeholders** — the
operator MUST verify and replace them before the goldens are recorded.
I have left the placeholders and a `# PLACEHOLDER — see _README.md`
comment in each YAML so the mistake is impossible to miss.

## How to spawn a modal window for testing

There is currently NO "test_spawn_modal" talkaction in the datapack
(grep is empty). Cases 01–04 need one added by a follow-up commit.
The minimum spec:

```lua
-- data/scripts/talkactions/gm/modal_test_create.lua
local talk = TalkAction("/modal_test_create")

function talk.onSay(player, words, param)
    local window = ModalWindow({
        title = "test_harness modal",
        message = "choose one",
    })
    window.modalWindowId = 1000     -- deterministic id the harness
                                    -- expects in 0xF9 answers

    window:addButton(1, "OK")
    window:addButton(0, "Cancel")
    window:setDefaultEnterButton(1)
    window:setDefaultEscapeButton(0)

    window:addChoice(10, "alpha")
    window:addChoice(11, "beta")
    window:addChoice(12, "gamma")

    window:sendToPlayer(player)
    return false
end

talk:separator(" ")
talk:groupType("god")   -- th_walker has group_id=2, needs group_id>=2
talk:register()
```

Until this file lands, cases 01–04 record goldens that only capture
the server's "unknown talkaction" nack and are useful only as a sanity
check on the 0x96 path itself, not as real modal-window coverage.

Alternative that avoids a test-only talkaction: drive the modal from
an already-scripted entry point — the Wisdom of Solitude quest, the
outfit purchase NPC, the store confirmation dialog, or the house
access-list right-click. Those are harder to script deterministically
and would leave the player in a mutated state, which is why the
test helper is preferred.

## PATCH PROPOSAL — action.rs

Three new variants are needed in
`tools/test_harness/src/action.rs::Action` to support these cases.
**Do NOT apply these patches from this README — the task scope is
YAML-only. This section documents what a follow-up commit should
add so that, e.g., `type: modal_window_answer` parses.**

### 1. `ModalWindowAnswer` (0xF9)

In the `enum Action` block, next to the Chat / Market variants:

```rust
/// Answer a server-spawned modal window (0xF9).
/// Wire shape per parse.rs:1762 —
///   0xF9 + u32 window_id + u8 button + u8 choice
///
/// `window_id` is the runtime id the server handed out via a prior
/// 0xFA SERVER_MODAL_DIALOG; the harness currently fakes it (deterministic
/// seed + deterministic talkaction helper = same id on both sides).
///
/// `button` is the button id the modal script assigned via
/// ModalWindow:addButton(id, ...). `choice` is the radio-group
/// selection, or 0 when the modal has no choices.
ModalWindowAnswer {
    window_id: u32,
    button: u8,
    #[serde(default)]
    choice: u8,
},
```

Serialization in the `match self` block:

```rust
Action::ModalWindowAnswer { window_id, button, choice } => {
    msg.add_u8(0xF9);
    msg.add_u32(*window_id);
    msg.add_u8(*button);
    msg.add_u8(*choice);
}
```

Debug `Display`:

```rust
Action::ModalWindowAnswer { window_id, button, choice } => {
    format!("ModalWindowAnswer(window={}, button={}, choice={})",
            window_id, button, choice)
}
```

### 2. `WrapItem` (0x8B)

Same byte shape as `use_item` but a different opcode and a different
server dispatch:

```rust
/// Wrap or unwrap a furniture / decoration item on a tile (0x8B).
/// Wire shape per parse.rs:1034 —
///   0x8B + Position pos + u16 sprite_id + u8 stack_pos
///
/// The server branches on the target item's ItemType attributes:
///   - isWrapContainer() → unwrap into the decoration form
///   - wrapKitId       → wrap into the kit form
/// Both directions use THIS opcode — there is no separate "unwrap".
WrapItem {
    pos: Position,
    sprite_id: u16,
    stack_pos: u8,
},
```

Serialization:

```rust
Action::WrapItem { pos, sprite_id, stack_pos } => {
    msg.add_u8(0x8B);
    msg.add_position(pos);
    msg.add_u16(*sprite_id);
    msg.add_u8(*stack_pos);
}
```

Debug:

```rust
Action::WrapItem { pos, sprite_id, stack_pos } => {
    format!("WrapItem(pos={:?}, sprite={}, stack={})",
            pos, sprite_id, stack_pos)
}
```

### 3. `BrowseField` (0xCB)

```rust
/// Browse the contents of a tile as a virtual container (0xCB).
/// Wire shape per parse.rs:1379 —
///   0xCB + Position pos
///
/// Triggered in the real client by right-clicking an empty floor
/// tile and picking "Browse Field". Server responds with an
/// OpenContainer listing every Thing on the tile.
BrowseField {
    pos: Position,
},
```

Serialization:

```rust
Action::BrowseField { pos } => {
    msg.add_u8(0xCB);
    msg.add_position(pos);
}
```

Debug:

```rust
Action::BrowseField { pos } => {
    format!("BrowseField(pos={:?})", pos)
}
```

### Not needed — already in action.rs

- `TextWindowWrite { window_text_id, new_text }` → 0x89 (used by cases 10–13)
- `HouseWindowWrite { door_id, window_id, text }` → 0x8A (not used here;
  `houses_market/01..02` already cover it)
- `Say { channel, target, text }` → 0x96 (used by cases 01–04, 40)

## Known gaps — 0xF9 coverage

Beyond the 3 happy-path cases here, the following 0xF9 scenarios are
NOT yet covered and should be added as follow-ups once the action
variant lands:

- Unknown window_id (client answers a stale modal — server must ignore)
- Out-of-range button (server must not crash)
- choice = 0xFF (sentinel "no choice" some Lua scripts expect)
- Re-answering the same modal twice in quick succession (server
  should debounce / drop the second answer)

## Validation before recording

Before `./scripts/run.sh record-all` against this directory:

1. Apply the `action.rs` patches above; `cargo build --release -p test_harness`
   must pass with zero warnings.
2. Add the `/modal_test_create` talkaction helper.
3. Confirm writable-item sprites for cases 10–13 against the current
   seed (grep `data/items/items.xml` for `writable="true"`).
4. Confirm the `pos` + `sprite_id` for cases 20–21 against an actual
   wrapable item placed in the temple area.
5. Confirm `th_walker`'s `group_id` in `scripts/seed_test_db.sql` is
   high enough to use the talkaction helper (GM = 2, god = 3).
