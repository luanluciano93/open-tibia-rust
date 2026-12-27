# cosmetics cases

Purely visual / cosmetic protocol coverage for the test harness:

- outfits
- mounts
- monster / boss podiums
- show-off sockets
- emotes

All YAMLs in this directory use:

- `character: th_walker`
- `start_at: [32369, 32241, 7]`

That spawn comes directly from `tools/test_harness/scripts/seed_test_db.sql`.

## Current harness gap

At the time these YAMLs were authored, `tools/test_harness/src/action.rs`
does not expose dedicated actions for the core cosmetics opcodes:

| Action type                | Opcode | Status in `action.rs` |
|---------------------------|--------|------------------------|
| `request_outfit`          | 0xD2   | missing                |
| `set_outfit`              | 0xD3   | missing                |
| `toggle_mount`            | 0xD4   | missing                |
| `set_monster_podium`      | 0x9F   | missing                |
| `configure_show_off_socket` | 0x86 | missing                |

The YAMLs use those action names directly because they are already stable on
the protocol side and match the patch proposal for a later `action.rs` update.

Cases that already work with EXISTING actions:

- `30_request_monster_podium.yaml` uses `use_item` (0x82) on a real podium item
- `50_emote_wave.yaml` uses `say` (0x96) with `/wave`

## Seed notes

`tools/test_harness/scripts/seed_test_db.sql` only creates players/accounts.
It does NOT seed:

- podium items
- house decorations
- house ownership for podium placement
- mount unlock rows / storage

Implications:

- Outfits are easy: `th_walker` is a GM and starts as male Citizen
  (`looktype=128`, colors `78/78/78/78`, addons `0`).
- Podiums are NOT present by default. A real podium item must be placed or
  spawned before recording any podium/show-off case.
- `ToggleMount` has an extra caveat on the Rust branch:
  `game.rs::handle_toggle_mount()` returns early if
  `player.unlocked_mounts.is_empty()`. Unlike `SetOutfit`, that path does not
  inherit the GM ownership bypass. To record a visible mount-on transition,
  pre-unlock at least one mount for `th_walker`.

Also note that current Rust `RequestOutfit` behavior does NOT filter the outfit
window by player unlock state:

- `game_loop.rs` loads all enabled outfits for the inferred sex from
  `data/XML/outfits.xml`
- it also loads all mounts from `data/XML/mounts.xml`
- it sends addons=3 for every listed outfit

That is good enough for protocol coverage, but it means the S2C window is
broader than a strictly player-filtered registry.

## Canonical outfit IDs

Source: `data/XML/outfits.xml`

The task brief explicitly asked for the canonical male ids such as
`citizen=128`, `hunter=129`, `mage=130`. The most useful baseline set is:

| Male lookType | Outfit name |
|---------------|-------------|
| 128 | Citizen |
| 129 | Hunter |
| 130 | Mage |
| 131 | Knight |
| 132 | Nobleman |
| 133 | Summoner |
| 134 | Warrior |
| 143 | Barbarian |
| 144 | Druid |
| 145 | Wizard |
| 146 | Oriental |

Female equivalents for the first base outfits:

| Female lookType | Outfit name |
|-----------------|-------------|
| 136 | Citizen |
| 137 | Hunter |
| 138 | Mage |
| 139 | Knight |
| 140 | Noblewoman |
| 141 | Summoner |
| 142 | Warrior |

For this directory, the important default is:

- `th_walker` starts as male Citizen `128`

## Common mount IDs

Source: `data/XML/mounts.xml`

Important distinction:

- `id` is the canonical mount id used by player unlock logic and the current
  Rust C2S handling
- `clientid` is what the S2C outfit window sends in its mount list

Useful canonical mount ids:

| Mount id | clientid | Mount name |
|----------|----------|------------|
| 1   | 368  | Widow Queen |
| 14  | 388  | Tiger Slug |
| 17  | 392  | War Horse |
| 40  | 571  | Noble Lion |
| 106 | 937  | Stone Rhino |
| 144 | 1191 | Gryphon |

The YAMLs here use mount id `17` (`War Horse`) as the simplest stable example.

## Podium items and positions

### Podium item ids

Source: `data/items/items.xml`

Useful podium item ids:

| Item id | Item name |
|---------|-----------|
| 35973 | podium of renown |
| 35974 | podium of renown (transformed state) |
| 38707 | podium of vigour |
| 42367 | podium of tenacity |
| 42368 | podium of tenacity (transformed state) |

Those items are treated as podium/show-off items in the appearance system:

- `src/rust/io/appearances.rs` maps protobuf `show_off_socket` to `is_podium`
- `src/rust/server/protocol/protocolgame/send.rs` appends podium-specific
  outfit/mount/direction/visible bytes when `flags.is_podium` is true

### Seed position used by the YAMLs

Because there is no podium item in the DB seed, this directory uses one shared
PLACEHOLDER tile:

- `[32369, 32240, 7]`  — one tile north of the fixed spawn

That choice is intentional:

- it stays adjacent to the deterministic spawn tile
- it is easy for the operator to prepare manually
- all podium/show-off YAMLs can reuse the same coordinates

Before recording, place a real podium item on that tile on BOTH servers.

### Does the seed already include a podium?

No. The SQL seed only inserts players. If you want these cases to be
recordable without map edits, you need to spawn/place a podium first.

Practical options:

- spawn `38707` (podium of vigour) on `[32369, 32240, 7]`
- or place any other real podium item with the same show-off behavior

## Podium protocol notes

### `0xC2` is S2C, not C2S

`src/rust/server/protocol/protocolgame/send.rs` contains:

- `send_monster_podium_window()` for S2C `0xC2`

The request-side flow is not a dedicated C2S packet in this directory. The
closest real client flow is using the podium item, which is why
`30_request_monster_podium.yaml` uses `use_item`.

### Monster vs boss podium is not fully split yet

`PROTOCOL_AUDIT.md` still carries a deferred item:

- `0xC2 MonsterPodiumWindow` should be bifurcated into bestiary vs boss podium

Current send helper shape:

- writes `isBossPodium = 0`
- writes `hasBossSelected = false`
- emits one generic list of unlocked monsters

So boss podium coverage in this directory is primarily C2S-side coverage and
documentation, not proof that the current S2C window is fully correct.

### Boss ids used by podiums

For the boss example case, this directory uses:

- `bossRaceId = 210` from
  `data-otservbr-global/monster/bosses/the_evil_eye.lua`

For the normal monster example, it uses:

- `raceId = 21` from `data-otservbr-global/monster/mammals/rat.lua`

## Ack-only / stub notes

These cosmetic opcodes are currently parsed but do not apply visible state in
the Rust branch:

- `0x86 ConfigureShowOffSocket`
- `0x9F SetMonsterPodium`

`src/rust/server/protocol/game_loop.rs` handles both with:

- `Some(OutputMessage::new())`

In practice that means:

- the bytes are consumed cleanly
- the connection remains synchronized
- the Rust response is effectively ack-only

So document these as:

- **ack-only expected**

`0xD2` / `0xD3` / `0xD4` are different:

- they are not merely ack-only
- they have world / outfit consequences on the current branch
- but the harness still needs action definitions to emit those bytes

## Covered C2S opcodes

This directory covers the following client-to-server opcodes:

| Opcode | Name | Cases |
|--------|------|-------|
| 0x82 | UseItem | `30_request_monster_podium.yaml` |
| 0x86 | ConfigureShowOffSocket | `40_configure_show_off_socket.yaml` |
| 0x96 | Say | `50_emote_wave.yaml` |
| 0x9F | SetMonsterPodium | `31_set_monster_podium_rat.yaml`, `32_set_boss_podium.yaml`, `33_clear_podium.yaml` |
| 0xD2 | RequestOutfit | `01_request_outfit_window.yaml` |
| 0xD3 | SetOutfit | `02_set_outfit_current.yaml`, `03_set_outfit_specific.yaml`, `04_set_outfit_with_addons.yaml`, `05_set_outfit_podium_mount.yaml` |
| 0xD4 | ToggleMount | `20_toggle_mount_on.yaml`, `21_toggle_mount_off.yaml` |

Total: **7 distinct C2S opcodes**.
