# NPC Cases

These cases stay confined to `tools/test_harness/cases/npc/` and model
NPC protocol interactions only.

Important assumptions:

- `th_walker` seeds at `(32369, 32241, 7)`.
- Cases that reference distant NPCs intentionally do not encode map routing.
  They assume the character is already pre-positioned adjacent to the target
  NPC before record/replay, or that a future teleport/setup helper will do so.

## Referenced NPCs

| NPC | Exact position | Cases | Expected functional keywords |
| --- | --- | --- | --- |
| Quentin | `(32368, 32240, 7)` | `01_npc_greet.yaml`, `08_npc_bye.yaml`, `09_look_at_npc.yaml` | `hi`, `bye` |
| Gorn | `(32377, 32200, 7)` | `02_npc_trade_keyword.yaml`, `03_npc_shop_buy.yaml`, `04_npc_shop_sell.yaml` | `hi`, `trade` |
| Captain Bluebear | `(32310, 32209, 6)` | `05_npc_travel.yaml` | `hi`, `carlin`, `yes` |
| Henricus | `(32316, 32267, 8)` | `06_npc_blessings.yaml` | `hi`, `bless`, `all`, `yes` |
| Muriel | `(32295, 32263, 7)` | `07_npc_quest_mission.yaml` | `hi`, `mission` |

## Inventory Requirements

- `04_npc_shop_sell.yaml`: `1x rope` in inventory (`item_id/client_id 3003`) so Gorn has something to buy.

## Money Requirements

- `03_npc_shop_buy.yaml`: `50 gold` to buy `1x rope` from Gorn.
- `05_npc_travel.yaml`: `110 gold` to buy passage to Carlin from Captain Bluebear.
- `06_npc_blessings.yaml`: enough gold for `Blessings.getInquisitionPrice(player)`.
  Henricus's script text says `110000 gold` when all five regular blessings are still missing.

## Quest / State Requirements

- `06_npc_blessings.yaml`: Henricus only opens the bless-all confirmation path after
  `Storage.Quest.U8_2.TheInquisitionQuest.Questline == 25` in the current Lua script.
- `07_npc_quest_mission.yaml`: Muriel requires level `>= 35`; the seeded `th_walker`
  is level `100`, so the level gate is already satisfied.

## Shop Items Used

- Gorn shop item chosen for buy/sell coverage: `rope` (`item_id/client_id 3003`).
  Buy price: `50 gold`.
  Sell price: `15 gold`.

## C2S Opcodes Covered

- `0x96` Say
- `0x7A` PlayerBuyOnShop
- `0x7B` PlayerSellOnShop
- `0x7C` CloseShop
- `0x8C` LookAt

Reviewed for context but not directly exercised by these YAMLs:

- `0x7D` RequestTrade
- `0x7E` LookInTrade
