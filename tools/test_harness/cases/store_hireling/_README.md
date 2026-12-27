# store_hireling cases

These cases stay confined to `tools/test_harness/cases/store_hireling/` and
model the GameStore, the Hireling system, the Daily Reward Shrine, and the
standalone Transfer Currency opcode. They are intentionally spec-first YAMLs.
No server was started, no goldens were recorded, and
`tools/test_harness/src/action.rs` was left untouched.

## Shared assumptions

- Base character is always `th_combat`.
- Seed position is `(32369, 32241, 7)` (Thais temple area).
- The character must have GM privileges (`group_id >= 2`) for 40, which is
  already the case in `scripts/seed_test_db.sql`.
- Real recording will need the character to hold a non-zero Tibia-coin
  balance (`accounts.coins`) for every 0xFC purchase variant.

## The module-system dependency (why most of these are BLOCKED)

Canary C++ routes the entire Store opcode range `0xFA..=0xFE` through
`data/modules/gamestore/gamestore.lua` + `data/modules/modules.xml` — there
are no built-in C++ handlers for these opcodes. The equivalent Rust path
(`src/rust/lua/` module system) is **not yet loaded** — see CLAUDE.md
sessao 11:

> Pendência maior: Store (opcodes 0xE8, 0xFA-0xFE) requer sistema de
> modules (`data/modules/modules.xml` + Lua `onRecvbyte`) — C++ Canary tem
> os handlers comentados, store é 100% Lua-driven via modules.

Consequence: `parse.rs` has NO branches for `0xFA`, `0xFB`, `0xFC`, `0xFD`,
`0xFE` at all — those opcodes currently fall through to
`GamePacket::Unknown { opcode }` and are dropped. Recording any of those
cases today would produce an empty golden (plus a warning log line), which
is not a useful oracle.

The opcode range `0xE8` / `0xE9` / `0xEC` / `0xEF` is the **opposite** case:
parse.rs already consumes these bytes (see `parse.rs:1654..1920`), but the
handlers are no-ops and there is no action-variant in action.rs yet.

## Coverage matrix

| # | File | C2S | parse.rs? | action.rs? | Module system? | Status |
|---|------|-----|-----------|------------|----------------|--------|
| 01 | `01_store_open_main.yaml` | `0xFA` | ✗ | ✗ | required | **BLOCKED (double)** |
| 02 | `02_store_browse_category.yaml` | `0xFB` | ✗ | ✗ | required | **BLOCKED (double)** |
| 03 | `03_store_offer_description.yaml` | `0xE8` | ✓ (parsed) | ✗ | required for response | **BLOCKED (action.rs)** |
| 04 | `04_store_purchase.yaml` | `0xFC` | ✗ | ✗ | required | **BLOCKED (double)** |
| 05 | `05_store_request_transfer.yaml` | `0xFD` | ✗ | ✗ | required | **BLOCKED (double)** |
| 06 | `06_store_history.yaml` | `0xFE` | ✗ | ✗ | required | **BLOCKED (double)** |
| 07 | `07_store_event_claim.yaml` | `0xE9` | ✓ (no-op) | ✗ | no (drained ok) | **BLOCKED (action.rs)** |
| 20 | `20_hireling_set_name.yaml` | `0xEC` | ✓ (no-op) | ✗ | required for effect | **BLOCKED (action.rs)** |
| 21 | `21_hireling_request_outfit.yaml` | `0x96` | ✓ | ✓ (`say`) | optional (NPC) | **WORKS TODAY** |
| 22 | `22_hireling_change_food.yaml` | `0xFC` | ✗ | ✗ | required | **BLOCKED (double)** |
| 30 | `30_shrine_use.yaml` | `0x82` | ✓ | ✓ (`use_item`) | optional (Lua action) | **WORKS TODAY** |
| 31 | `31_shrine_collect_items.yaml` | `0xDA` | ✓ | ✓ (`collect_daily_reward`) | no | **WORKS TODAY** |
| 40 | `40_transfer_currency.yaml` | `0xEF` | ✓ (no-op) | ✗ | required for effect | **BLOCKED (action.rs)** |

Legend:
- **BLOCKED (double)** — needs BOTH an action.rs variant AND the Lua module
  system loaded before it can exchange real bytes.
- **BLOCKED (action.rs)** — parse.rs already drains the bytes; only the
  harness-side action variant is missing. Can be recorded (empty-golden
  regression) as soon as the action.rs patch lands.
- **WORKS TODAY** — uses an existing action variant and needs no protocol
  work to replay.

## C2S opcodes covered

- `0x82` UseItem                  (30)
- `0x96` Say                      (21)
- `0xDA` CollectDailyReward       (31)
- `0xE8` OfferDescription         (03, BLOCKED action.rs)
- `0xE9` StoreEvent               (07, BLOCKED action.rs)
- `0xEC` SetHirelingName          (20, BLOCKED action.rs)
- `0xEF` TransferCurrency         (40, BLOCKED action.rs)
- `0xFA` OpenStore                (01, BLOCKED modules+action.rs)
- `0xFB` StoreBrowseCategory      (02, BLOCKED modules+action.rs)
- `0xFC` StorePurchase            (04, 22, BLOCKED modules+action.rs)
- `0xFD` StoreRequestTransfer     (05, BLOCKED modules+action.rs)
- `0xFE` StoreHistory             (06, BLOCKED modules+action.rs)

## Required talkactions / helpers

| Helper | Purpose |
|---|---|
| `/test_spawn_shrine` | Place a daily-reward shrine (sprite 29023) at `(32368, 32240, 7)` so case `30` has a stable interactive tile. The vanilla Thais temple map does not include a shrine near the seed. |
| `/test_reset_daily_reward th_combat` | Zero the daily-reward cooldown so case `31` can be recorded repeatedly without waiting 24h between runs. |
| `/test_spawn_hireling th_combat` | Seed one hireling on `th_combat` so case `20` has a valid `hireling_id` to rename. The spawn should log the assigned id to the debug console. |
| `/test_give_coins th_combat 10000` | Set `accounts.coins = 10000` for the test account so cases `04` and `22` pass the purchase affordability check. Can also be done directly in MySQL before recording. |

## Shrine positions on the test map

The vanilla `data-otservbr-global` Thais temple (around `32369, 32241, 7`)
does NOT include a daily-reward shrine tile. For `30_shrine_use.yaml` to
produce a non-trivial golden, the recording environment must first call
`/test_spawn_shrine` — the placeholder position used below is one tile
north of `th_combat`:

| Shrine | Position | Sprite |
|---|---|---|
| Test shrine (spawned by helper) | `(32368, 32240, 7)` | `29023` |

If your environment uses a real shrine (e.g. Thais depot area shrine at
`(32344, 32222, 7)` on some custom maps), adjust `30_shrine_use.yaml`
before recording.

## Coin / gold balance requirements

| Case | Balance required | Why |
|---|---|---|
| 04 | `coins >= offer.price` | Store purchases deduct from `accounts.coins`. |
| 05 | `transferrable_coins >= amount` | Transfer request moves from the transferrable bucket, not the main coin balance. |
| 22 | `coins >= hireling skill change price` | Hireling skill reassign is a store offer. |
| 40 | none at parse level | 0xEF is a no-op today, so the `amount` field is drained and ignored. Once the module binds it, a bank balance equal to `amount` will be required. |

## Current parse.rs state for 0xFA..=0xFE

Per `src/rust/server/protocol/protocolgame/parse.rs` inspection on
2026-04-11, these opcodes have **zero** branches in the parse match:

- `0xFA` → fallthrough `GamePacket::Unknown`
- `0xFB` → fallthrough `GamePacket::Unknown`
- `0xFC` → fallthrough `GamePacket::Unknown`
- `0xFD` → fallthrough `GamePacket::Unknown`
- `0xFE` → fallthrough `GamePacket::Unknown` (also used as the
  "unknown opcode" sanity check in `parse.rs:2080`; that test must be
  updated once 0xFE is legitimately routed)

The CLAUDE.md root file claims 106/106 C2S opcodes parse, but the Store
range is specifically excluded from that count — it is legitimately
pending on the module system, not an oversight.

## PATCH PROPOSAL for `tools/test_harness/src/action.rs`

These variants are missing from the `Action` enum. The existing enum is
tagged `#[serde(tag = "type", rename_all = "snake_case")]`, so the YAML
`type:` strings follow.

```rust
// ─── Store / GameStore (opcodes 0xFA-0xFE) ────────────────────────

/// 0xFA Open the GameStore window. BLOCKED at runtime until the
/// module system loads gamestore.lua — parse.rs drops this opcode
/// into GamePacket::Unknown today.
///
/// Wire layout: u8 service_type (0 = home)
OpenStore {
    #[serde(default)]
    service_type: u8,
},

/// 0xFB Browse a store sub-view. BLOCKED (same reason as OpenStore).
///
/// Wire layout: u8 action_type + variant-specific body
///   0 BROWSE_BY_HOME      → (nothing)
///   1 BROWSE_BY_CATEGORY  → string category
///   2 BROWSE_BY_SEARCH    → string search_term
///   3 BROWSE_BY_HISTORY   → u32 timestamp + u8 page
StoreBrowseCategory {
    action_type: u8,
    #[serde(default)]
    category: String,
    #[serde(default)]
    search_term: String,
    #[serde(default)]
    timestamp: u32,
    #[serde(default)]
    page: u8,
},

/// 0xFC Commit a store purchase. BLOCKED.
///
/// Wire layout: u32 offer_id + u8 offer_type + optional variant body
///   NAMECHANGE       → string new_name
///   HIRELING_NAME    → u32 hireling_id + string new_name
///   GIFTCARD         → string recipient + string message
///   (everything else) → no body
StorePurchase {
    offer_id: u32,
    #[serde(default)]
    offer_type: u8,
    #[serde(default)]
    new_name: String,
    #[serde(default)]
    hireling_id: u32,
    #[serde(default)]
    recipient: String,
    #[serde(default)]
    message: String,
},

/// 0xFD Request a transferrable-coin transfer inside the store UI.
/// BLOCKED. Do NOT confuse with `TransferCurrencyNamed` (0xEF).
///
/// Wire layout: string recipient + u32 amount
StoreRequestTransfer {
    recipient: String,
    amount: u32,
},

/// 0xFE Open the store transaction history. BLOCKED.
///
/// Wire layout: u8 entries_per_page
StoreHistory {
    #[serde(default = "twenty_u8")]
    entries_per_page: u8,
},

// ─── Store-adjacent opcodes already routed in parse.rs ────────────

/// 0xE8 Request the long-form description for an offer_id the client
/// already saw in 0xFC SERVER_STORE_OFFERS. parse.rs already drains
/// this opcode (see parse.rs:1654). Replies are Lua-driven, so the
/// golden will be empty until gamestore.lua is bound — but the
/// outbound bytes are already deterministic.
///
/// Wire layout: u32 offer_id
OfferDescription {
    offer_id: u32,
},

/// 0xE9 Click-through on a promo / daily / weekly store event.
/// parse.rs:1897 drains the bytes as a no-op. Action exposed so the
/// test harness can assert "no reply" regression.
///
/// Wire layout: u8 event_type + u32 offer_id
StoreEvent {
    #[serde(default)]
    event_type: u8,
    #[serde(default)]
    offer_id: u32,
},

// ─── Hireling ─────────────────────────────────────────────────────

/// 0xEC Rename a hireling. parse.rs:1909 drains the bytes as a no-op;
/// the real effect (DB UPDATE + Hireling object rename) lives in
/// `data/modules/hireling_lobby/hireling_lobby.lua`.
///
/// Wire layout: u32 hireling_id + string name
SetHirelingName {
    hireling_id: u32,
    name: String,
},

// ─── Standalone currency transfer ─────────────────────────────────

/// 0xEF Standalone GM-style currency transfer (separate from the
/// GameStore 0xFD flow). parse.rs:1915 drains the bytes. Name is
/// `TransferCurrencyNamed` to avoid shadowing the Market* actions.
///
/// Wire layout: string receiver + u32 amount
TransferCurrencyNamed {
    receiver: String,
    amount: u32,
},
```

And the matching `describe()` + `serialize()` bodies (for the harness
author to fill in — these have to emit the opcode byte and fields above
via `OutputMessage::write_u8/u16/u32/string`).

### Naming collision notes

- `StoreEvent` vs `StoreRequestTransfer` — neither currently exists, so
  both are free. `StoreEvent` is named after the C++ constant; if a
  future patch introduces a more descriptive name
  (`ClickStorePromoOffer` etc.) this variant should be renamed too.
- `TransferCurrencyNamed` deliberately avoids the shorter
  `TransferCurrency` because that would be ambiguous next to
  `StoreRequestTransfer`. It also does NOT collide with any of the
  `Market*` actions — none of them include the word "Transfer".
- `StorePurchase` does NOT collide with `BuyItem` (NPC shop window,
  0x7A) — `BuyItem` is only used against a 0xFA NPC trade window, not
  the GameStore.

## Verification checklist before recording

1. `parse.rs` has branches for `0xFA..=0xFE` (they currently do not).
2. `action.rs` has the 9 new variants above plus their `describe()`,
   wire-serialize, and YAML deserialize paths.
3. `data/modules/modules.xml` is loaded at server startup and
   `gamestore.lua::onRecvbyte` is registered for the Store range.
4. The seed `th_combat` account has `accounts.coins >= 10000`.
5. `/test_spawn_shrine` and `/test_spawn_hireling` helpers exist as
   talkactions.
6. The `parse.rs:2080` "unknown opcode" unit test is retargeted to an
   actually unused opcode (e.g. 0xBB) before 0xFE gains a real branch.
