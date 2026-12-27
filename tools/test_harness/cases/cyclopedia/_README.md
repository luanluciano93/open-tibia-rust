# cyclopedia cases

Spec-first test harness YAMLs for the Cyclopedia, Bestiary, Bosstiary,
Highscores, and Inspection panels. These are "mostly UI screens" — the
client opens a window and the server replies with one large frame. They
exist to lock down every byte of those frames against Canary C++.

All files live inside `tools/test_harness/cases/cyclopedia/` and they
intentionally DO NOT touch `tools/test_harness/src/action.rs`. See the
"action.rs patch proposal" section below for the variants these YAMLs
reference.

## Character

Every case uses `th_combat` (the existing seeded combat bot) because it
is the only seed character guaranteed to have:
- equipped gear in every visible slot (for the Inspection / Cyclopedia
  inspection tabs),
- a vocation (druid-ish base for general stats),
- zero bestiary/bosstiary progress (so kill counts / unlock tiers stay
  deterministic between recordings).

If we later seed a character with boss kills, these goldens will need to
be re-recorded.

## Opcode coverage (C2S)

| Opcode | Name                         | Files                              |
|--------|------------------------------|------------------------------------|
| 0xAE   | ClientBosstiaryRequest       | 31_bosstiary_entry_changed.yaml    |
| 0xAF   | ClientBosstiarySlots         | 30_bosstiary_slots.yaml            |
| 0xB0   | ClientBosstiarySlotAction    | 32_bosstiary_slot_select.yaml      |
| 0xB1   | ClientHighscores             | 40, 41, 42                         |
| 0xCD   | ClientInspectObject          | 50_inspect_equipped_sword, 51      |
| 0xE1   | ClientBestiaryRaces          | 20_bestiary_races.yaml             |
| 0xE2   | ClientBestiaryOverview (send creatures) | 21_bestiary_class_rats.yaml |
| 0xE3   | ClientBestiarySearch (monster data)     | 22_bestiary_monster_rat.yaml |
| 0xE4   | ClientCyclopediaBuyCharm     | 23_bestiary_overview.yaml          |
| 0xE5   | ClientCyclopediaCharacterInfo | 01..12 (12 files)                 |

Total: 10 distinct C2S opcodes across 25 YAML files.

## Race classes (datapack `data-otservbr-global/monster/`)

The Bestiary `class` strings recognised by the server (extracted from
`monster.Bestiary.class` across the datapack):

- Amphibic
- Aquatic
- Bird
- Construct
- Demon
- Dragon
- Elemental
- Extra Dimensional
- Fey
- Giant
- Human
- Humanoid
- Inkborn
- Lycanthrope
- Magical
- Mammal      ← rats live here
- Plant
- Reptile
- Slime
- Undead
- Vermin      ← NOT rats; holds crawlers/centipedes/etc.

The task brief suggested class="Vermin" for 21_bestiary_class_rats.yaml,
but rats are Mammal per `monster/mammals/rat.lua`. The YAML uses
"Mammal". A future `24_bestiary_class_vermin.yaml` would exercise the
Vermin class separately.

## Monster race_ids used

| File                          | Monster | race_id | Source                                      |
|-------------------------------|---------|---------|---------------------------------------------|
| 22_bestiary_monster_rat.yaml  | rat     | 21      | `data-otservbr-global/monster/mammals/rat.lua` |

The rat is intentionally chosen because it is the simplest bestiary
entry in the datapack (1 unlock stage, single melee attack, small loot
list). The golden for this case stays stable across datapack bumps.

## Highscores categories (`HighscoreCategories_t` in
   `Updates/winter-update-2025/src/game/game_definitions.hpp`)

| Id  | Name               | Notes                                     |
|-----|--------------------|-------------------------------------------|
| 0   | EXPERIENCE         | Default category (used by 40, 41)         |
| 1   | FIST_FIGHTING      |                                           |
| 2   | CLUB_FIGHTING      |                                           |
| 3   | SWORD_FIGHTING     |                                           |
| 4   | AXE_FIGHTING       |                                           |
| 5   | DISTANCE_FIGHTING  |                                           |
| 6   | SHIELDING          |                                           |
| 7   | FISHING            |                                           |
| 8   | MAGIC_LEVEL        | Used by 42 (druid filter)                 |
| 9   | LOYALTY_POINTS     |                                           |
| 10  | ACHIEVEMENTS       |                                           |
| 11  | CHARMS             |                                           |
| 12  | DROME              |                                           |
| 13  | GOSHNAR            |                                           |
| 14  | BOSS_POINTS        |                                           |

`HighscoreType_t`:
- 0 = `HIGHSCORE_GETENTRIES` — reads a `u16 page` before `entries_per_page`
- 1 = `HIGHSCORE_OURRANK`    — does NOT read page (server derives from self)

`vocation` encoding on the wire is a `u32`:
- `0xFFFFFFFF` (4294967295) — "all vocations" sentinel
- 1 = Sorcerer base, 2 = Druid base, 3 = Paladin base, 4 = Knight base
  (base ids, not full vocation ids — matches `vocation.getBaseId()` in
  the C++ `sendHighscores` emitter)

## CyclopediaCharacterInfo info_type values

From `CyclopediaCharacterInfoType_t` in
`Updates/winter-update-2025/src/game/game_definitions.hpp`:

| Id  | Name            | Paginated? | File                                    |
|-----|-----------------|-----------|------------------------------------------|
| 0   | BASEINFORMATION | no        | 01_cyclopedia_character_base.yaml        |
| 1   | GENERALSTATS    | no        | 02_cyclopedia_character_general_stats    |
| 2   | COMBATSTATS     | no        | 03_cyclopedia_character_combat_stats     |
| 3   | RECENTDEATHS    | **yes**   | 04_cyclopedia_character_recent_deaths    |
| 4   | RECENTPVPKILLS  | **yes**   | 05_cyclopedia_character_recent_pvp_kills |
| 5   | ACHIEVEMENTS    | no        | 06_cyclopedia_character_achievements     |
| 6   | ITEMSUMMARY     | no        | 07_cyclopedia_character_items            |
| 7   | OUTFITSMOUNTS   | no        | 08_cyclopedia_character_outfits_mounts   |
| 8   | STORESUMMARY    | no        | 09_cyclopedia_character_store_summary    |
| 9   | INSPECTION      | no        | 10_cyclopedia_character_inspection       |
| 10  | BADGES          | no        | 11_cyclopedia_character_badges           |
| 11  | TITLES          | no        | 12_cyclopedia_character_titles           |
| 12  | WHEEL           | no        | (not covered — opened via dedicated path)|
| 13  | OFFENCESTATS    | no        | (not covered — rarely opened)            |
| 14  | DEFENCESTATS    | no        | (not covered — rarely opened)            |
| 15  | MISCSTATS       | no        | (not covered — rarely opened)            |

Paginated types (3 and 4) read:

    u16 entries_per_page   (clamped 5..30)
    u16 page               (clamped >= 1)

!!! KNOWN BUG — our Rust parser disagrees with Canary !!!
`src/rust/server/protocol/protocolgame/parse.rs` currently gates the
page/entries read on `info_type in {4, 5}` (i.e. RECENTPVPKILLS and
ACHIEVEMENTS). Canary C++ gates it on `{3, 4}` (RECENTDEATHS and
RECENTPVPKILLS — see
`src/server/network/protocol/protocolgame.cpp:2299`). This means:

- Type 3 (RECENTDEATHS) — Rust FAILS to read the 4 trailing bytes; the
  paginated reply uses defaults (page=0, entries=0). Canary parses OK.
  This is exactly what `04_cyclopedia_character_recent_deaths.yaml` is
  designed to catch when replayed.
- Type 5 (ACHIEVEMENTS) — Rust WOULD read 4 extra bytes the client
  never sends, then underflow / corrupt the next opcode. In practice
  the case here does not send the extra bytes, so Rust's `read_u16`
  returns an error and the packet is rejected. This is a latent bug
  that would fire if a real client ever sent 0xE5 with type 5 + trailer.

Fix: change the match in parse.rs from `4 | 5 => ...` to `3 | 4 => ...`.

## Inspection type numbering

From `InspectObjectType` in the C++ header:

| Id  | Name                  | Fields               | Use case                           |
|-----|-----------------------|----------------------|-------------------------------------|
| 0   | INSPECT_NORMALOBJECT  | Position             | inspect a thing in the world / inventory |
| 1   | INSPECT_NPCTRADE      | item_id, count       | NPC trade window hover              |
| 2   | INSPECT_CYCLOPEDIA    | item_id, count       | Market listing hover (what we call "market inspect") |
| 3   | INSPECT_PROFICIENCY   | item_id, count       | Weapon proficiency panel hover      |

The task brief used "type=3 market", but market preview is actually
type 2 (INSPECT_CYCLOPEDIA). `51_inspect_market_item.yaml` uses type 2
to match the canonical protocol — calling it "market" because that is
what the Cyclopedia-tab UI labels the inspection source in the client.
The name CYCLOPEDIA inside the enum is Cipsoft's term for the same
tab set that also drives the market preview.

If we ever want the INSPECT_PROFICIENCY path covered, a new
`52_inspect_proficiency_item.yaml` would go with `inspection_type: 3`.

## action.rs patch proposal (textual — DO NOT apply here)

The cyclopedia YAMLs reference 8 new `Action` variants that must land in
`tools/test_harness/src/action.rs` before recording goldens. The byte
layouts below match `src/rust/server/protocol/protocolgame/parse.rs` and
the C++ reference in `Updates/winter-update-2025/src/server/network/
protocol/protocolgame.cpp`.

```rust
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Action {
    // ... existing variants ...

    /// Cyclopedia Character Info window (0xE5).
    /// character_id = 0 is the "self" sentinel per C++ parse.
    /// Only info_type in {3, 4} (RECENTDEATHS, RECENTPVPKILLS) reads
    /// page/entries_per_page per Canary; the serializer emits them
    /// unconditionally when the YAML supplies them, letting the
    /// case-file drive wire bytes exactly (the current Rust parser
    /// has a known off-by-one on types 4|5 vs 3|4 — the harness is
    /// designed to catch this).
    CyclopediaCharacterInfo {
        #[serde(default)]
        character_id: u32,
        info_type: u8,
        #[serde(default)]
        entries_per_page: u16,
        #[serde(default)]
        page: u16,
    },

    /// Bestiary race-class list (0xE1). No payload.
    BestiaryRaces,

    /// Bestiary class → creatures list (0xE2).
    /// `search = 0` → read class-name string.
    /// `search = 1` → read u16 count + u16*count race-ids.
    /// This variant only exercises `search = 0`; the id-list path
    /// can be added when needed.
    BestiaryCreatures {
        search: u8,
        race_class: String,
    },

    /// Bestiary monster detail (0xE3). Just a race id.
    BestiaryMonsterData { race_id: u16 },

    /// Bestiary charms / buy-charm-rune (0xE4).
    /// action = 0 → no trailing bytes.
    /// action = 1 → u8 charm_id + u16 race_id.
    /// action = 3 → u8 charm_id only.
    BestiaryBuyCharm {
        action: u8,
        #[serde(default)]
        charm_id: u8,
        #[serde(default)]
        race_id: u16,
    },

    /// Bosstiary main catalog request (0xAE). No payload.
    BosstiaryRequest,

    /// Bosstiary slots panel request (0xAF). No payload.
    BosstiarySlotsRequest,

    /// Bosstiary slot pick (0xB0).
    BosstiarySlotSelect { slot: u8, boss_id: u32 },

    /// Highscores request (0xB1).
    RequestHighscores {
        highscore_type: u8,   // 0 = GETENTRIES, 1 = OURRANK
        category: u8,
        vocation: u32,
        world: String,
        #[serde(default)]
        page: u16,            // only used when highscore_type = 0
        entries_per_page: u8,
    },

    /// Inspection window (0xCD). `inspection_type` drives the tail:
    ///   0 → Position
    ///   1/2/3 → u16 item_id + u8 count
    /// YAML supplies whichever fields match.
    InspectObject {
        inspection_type: u8,
        #[serde(default)]
        pos: Option<[u16; 3]>,
        #[serde(default)]
        item_id: Option<u16>,
        #[serde(default)]
        count: Option<u8>,
    },
}
```

Serializer sketch (inside `Action::to_payload`):

```rust
Action::CyclopediaCharacterInfo { character_id, info_type, entries_per_page, page } => {
    msg.add_u8(0xE5);
    msg.add_u32(*character_id);
    msg.add_u8(*info_type);
    // Canary reads these when info_type is 3 or 4. Our Rust parser
    // currently uses 4|5 — this serializer emits the bytes whenever
    // the YAML specifies a non-zero value so the harness can exercise
    // both paths and catch the off-by-one.
    if matches!(info_type, 3 | 4) || *entries_per_page != 0 || *page != 0 {
        msg.add_u16(*entries_per_page);
        msg.add_u16(*page);
    }
}

Action::BestiaryRaces => {
    msg.add_u8(0xE1);
}

Action::BestiaryCreatures { search, race_class } => {
    msg.add_u8(0xE2);
    msg.add_u8(*search);
    // search=0 → string; search=1 would be u16 count + u16*count ids.
    msg.add_string(race_class);
}

Action::BestiaryMonsterData { race_id } => {
    msg.add_u8(0xE3);
    msg.add_u16(*race_id);
}

Action::BestiaryBuyCharm { action, charm_id, race_id } => {
    msg.add_u8(0xE4);
    msg.add_u8(*action);
    // parse.rs guards both reads on action and remaining bytes; we
    // always emit charm_id for action != 0 to match the client.
    if *action != 0 {
        msg.add_u8(*charm_id);
        if *action == 1 {
            msg.add_u16(*race_id);
        }
    }
}

Action::BosstiaryRequest => {
    msg.add_u8(0xAE);
}

Action::BosstiarySlotsRequest => {
    msg.add_u8(0xAF);
}

Action::BosstiarySlotSelect { slot, boss_id } => {
    msg.add_u8(0xB0);
    msg.add_u8(*slot);
    msg.add_u32(*boss_id);
}

Action::RequestHighscores {
    highscore_type, category, vocation, world, page, entries_per_page,
} => {
    msg.add_u8(0xB1);
    msg.add_u8(*highscore_type);
    msg.add_u8(*category);
    msg.add_u32(*vocation);
    msg.add_string(world);
    msg.add_u8(0);            // game_world_category — unused, C++ reads & ignores
    msg.add_u8(0);            // battleye_world_type  — unused
    if *highscore_type == 0 { // HIGHSCORE_GETENTRIES
        msg.add_u16(*page);
    }
    msg.add_u8(*entries_per_page);
}

Action::InspectObject { inspection_type, pos, item_id, count } => {
    msg.add_u8(0xCD);
    msg.add_u8(*inspection_type);
    match inspection_type {
        0 => {
            let p = pos.expect("InspectObject type=0 requires pos");
            msg.add_u16(p[0]);
            msg.add_u16(p[1]);
            msg.add_u8(p[2] as u8);
        }
        1 | 2 | 3 => {
            msg.add_u16(item_id.expect("InspectObject type 1/2/3 requires item_id"));
            msg.add_u8(count.expect("InspectObject type 1/2/3 requires count"));
        }
        _ => bail!("Unknown InspectObject type {}", inspection_type),
    }
}
```

Add corresponding `Action::describe` match arms. None of these variants
interact with existing ones — the patch is purely additive.

## Related known issues (not fixed by this batch)

- `parse.rs` gates CyclopediaCharacterInfo pagination on types `{4, 5}`
  instead of `{3, 4}`. See the CyclopediaCharacterInfo table above.
- `send_bosstiary_slots` and `send_bosstiary_entry_changed` were
  minimal stubs until sessão 7/8 — the goldens recorded against
  Canary are the regression baseline.
- `send_cyclopedia_character_wheel` (info_type 12) is not yet wired
  through a dedicated YAML — the Wheel panel has its own opening
  flow (0x5F SERVER_OPEN_WHEEL) and will be covered in a separate
  `cases/wheel/` batch.

## What's NOT covered here

- Cyclopedia House Auction (0xAD) — the task brief did not request it;
  it has its own C2S action_type switch (7 variants) and deserves a
  dedicated `cases/houses/` batch.
- Cyclopedia Map Action (0xDB) — drain-style no-op handler.
- Cyclopedia Monster Tracker (0x2A) — separate UI flow.
- Wheel of Destiny panel (opcodes 0x5F and friends).
- Forge / Prey / Task Hunting panels — those are separate Cyclopedia-
  adjacent systems with their own opcodes.
