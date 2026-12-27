# edge_cases fuzz regression suite

Single-connection adversarial cases for the test harness. This directory stays
confined to `tools/test_harness/cases/edge_cases/` only.

No server was started, no goldens were recorded, and no files outside this
directory were edited.

## Shared convention

- Character is always `th_combat`.
- Teleport seed is always `(32369, 32241, 7)`.
- This suite is intentionally single-connection only. Multi-connection races are
  deferred to Session 6.
- Canary expectations below are inferred from the protocol audit, the manual
  test checklist, existing harness notes, and the current Rust handlers. They
  become authoritative only after the goldens are recorded.

## Historical regression anchors

- Rate limiter burst tolerance: [fec06e5](https://github.com/luanluciano93/open-tibia-rust/commit/fec06e58f4613f91f82c9ebbb30f6d2d2bafe779)
- Walk queue / no-CancelWalk burst handling: [db886aa](https://github.com/luanluciano93/open-tibia-rust/commit/db886aa26cd0ca0fce676e1b07846a4923e1dbcb)
- Say wire-layout fix: [4689c1c](https://github.com/luanluciano93/open-tibia-rust/commit/4689c1c8c116d6190f434486566fe47c05c0661d)
- Spell exhaustion / cooldown handling: [5208136](https://github.com/luanluciano93/open-tibia-rust/commit/52081362faa3e151ec177e0793cef62c14e580b6)
- Market lifecycle and validation: [92f6775](https://github.com/luanluciano93/open-tibia-rust/commit/92f6775ee431a7606ad026a1221ec7e301cb0d90)
- Broad C2S feature groundwork: [74aebed](https://github.com/luanluciano93/open-tibia-rust/commit/74aebed19d780f8f4683dcfaba9cc6d31c3d6c36)
- Audit references:
  - `PROTOCOL_AUDIT.md` Fase 5 for rate-limiter / connection semantics
  - `PROTOCOL_AUDIT.md` Fase 6 for functional dispatch edge cases
  - `TESTING.md` T015 for the fast-walk regression target

## Known harness gap

- `30_walk_then_logout.yaml` is a reserved placeholder only.
- Reason: `tools/test_harness/src/action.rs` does not currently expose a
  `logout` / `0x14` action serializer.
- No patch proposal is included here on purpose. The gap is documented only.

## Expected outcomes

| Case | Opcode(s) | Canary | Rust | Golden note |
|---|---|---|---|---|
| `01_walk_burst_26_packets.yaml` | `0x65/0x67` burst walks | `ACCEPT` | `ACCEPT` | Non-empty movement trace; no kick |
| `02_ping_flood.yaml` | `0x1D` | `ACCEPT` | `ACCEPT` | Non-empty; expect many pong replies |
| `03_say_flood.yaml` | `0x96` | `ACCEPT` | `ACCEPT` | Non-empty chat burst |
| `10_attack_creature_id_zero.yaml` | `0xA1` | `ACCEPT` | `ACCEPT` | Non-empty; should emit cancel target, not 0xB4 |
| `11_follow_self.yaml` | `0xA2` with `cid=0` | `IGNORE` | `IGNORE` | Empty golden expected |
| `12_use_item_on_empty_tile.yaml` | `0x82` | `ACCEPT` | `ACCEPT` | 0xB4 failure path |
| `13_buy_item_without_shop.yaml` | `0x7A` | `IGNORE` | `ACCEPT` | Canary likely empty; Rust currently sends 0xB4 |
| `14_sell_item_not_in_inventory.yaml` | `0x7B` | `IGNORE` | `ACCEPT` | Standalone no-shop variant; Rust currently sends 0xB4 |
| `15_close_container_invalid_cid.yaml` | `0x87` | `IGNORE` (inferred) | `ACCEPT` | Rust currently echoes close-container even for invalid cid |
| `16_join_channel_invalid_id.yaml` | `0x98` | `IGNORE` (inferred) | `ACCEPT` | Rust currently opens a generic channel for unknown ids |
| `20_look_at_far_tile.yaml` | `0x8C` | `ACCEPT` | `ACCEPT` | Look path should stay non-crashing |
| `21_move_item_cross_map.yaml` | `0x78` | `ACCEPT` | `ACCEPT` | 0xB4 too-far-away path |
| `22_cast_spell_no_target_words.yaml` | `0x96` spell words | `ACCEPT` | `ACCEPT` | Non-empty spell / cooldown trace |
| `30_walk_then_logout.yaml` | `0x14` intended | `ACCEPT` | `ACCEPT` | Blocked in harness; no golden yet |
| `31_attack_then_cancel_mid_swing.yaml` | `0xA1` then `0xA1 cid=0` | `ACCEPT` | `ACCEPT` | Needs live target cid before recording |
| `32_buy_then_close_shop_mid.yaml` | `0x7A` + `0x7C` | `IGNORE` (standalone) | `ACCEPT` | Best-effort no-shop race surrogate |
| `40_say_empty_text.yaml` | `0x96` | `ACCEPT` | `ACCEPT` | Non-empty or minimal chat-path trace; must not crash |
| `41_say_very_long_text.yaml` | `0x96` | `ACCEPT` | `ACCEPT` | Non-empty long-string chat trace |
| `42_market_create_offer_zero_amount.yaml` | `0xF5` + `0xF6` | `ACCEPT` | `ACCEPT` | 0xB4 validation failure after market-open browse |

## Cases expected to produce empty goldens

- `11_follow_self.yaml`
- `13_buy_item_without_shop.yaml` on Canary, if it silently ignores the invalid shop-state packet
- `14_sell_item_not_in_inventory.yaml` on Canary in the standalone no-shop variant
- `15_close_container_invalid_cid.yaml` on Canary if invalid close is treated as idempotent ignore
- `16_join_channel_invalid_id.yaml` on Canary if unknown channels are rejected silently
- `30_walk_then_logout.yaml` for now, because the file is only a blocked placeholder
- `32_buy_then_close_shop_mid.yaml` on Canary in the standalone no-shop variant

## Cases expected to produce `0xB4` TextMessage failure packets

- `12_use_item_on_empty_tile.yaml`
- `13_buy_item_without_shop.yaml` on current Rust
- `14_sell_item_not_in_inventory.yaml` on current Rust, and on any server that reaches the inventory-miss shop branch
- `21_move_item_cross_map.yaml`
- `42_market_create_offer_zero_amount.yaml`

## Cases expected to produce `0xA3` CancelTarget instead of `0xB4`

- `10_attack_creature_id_zero.yaml`
- `31_attack_then_cancel_mid_swing.yaml`

## C2S opcodes exercised

- `0x1D` Ping
- `0x14` Logout (reserved / blocked placeholder only)
- `0x65` / `0x67` Walk
- `0x78` MoveItem / MoveObject
- `0x7A` BuyItem
- `0x7B` SellItem
- `0x7C` CloseShop
- `0x82` UseItem
- `0x87` CloseContainer
- `0x8C` LookAt
- `0x96` Say / spell words
- `0x98` JoinChannel
- `0xA1` Attack
- `0xA2` Follow
- `0xF5` MarketBrowse
- `0xF6` MarketCreateOffer
