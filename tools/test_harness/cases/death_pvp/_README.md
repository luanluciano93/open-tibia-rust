# death_pvp cases

These cases stay confined to `tools/test_harness/cases/death_pvp/` and model
the death lifecycle, corpse / reward interactions, blessing resets, and the
packet surfaces that matter for PvP skull handling.

They are intentionally spec-first YAMLs. No server was started, no goldens were
recorded, and `tools/test_harness/src/action.rs` was left untouched.

## Shared assumptions

- Base character is always `th_combat`.
- Seed position is `(32373, 32241, 7)`.
- Corpse-oriented cases assume a deterministic corpse tile directly north of
  the player at `(32373, 32240, 7)`.
- The corpse helper should create a rat corpse (`5964`) as the top movable item
  on that tile, so `stack_pos=1` stays stable.
- Reward-chest collection exists as a parsed C2S opcode (`0xFF`), but the
  current Rust world handler ignores the incoming payload tuple after parse and
  just drains reward storage into the depot inbox.

## Required talkactions / helpers

| Helper | Purpose for this directory |
| --- | --- |
| `/test_kill_self` | Force a predictable self-death for `th_combat` so the death -> respawn -> blessing-loss path can be recorded without combat noise. |
| `/test_spawn_corpse` | Spawn a deterministic corpse at `(32373, 32240, 7)` with stable loot so cases `10`-`13` can replay against a known tile / sprite / stack tuple. |
| `/test_reset_blessings` | Clear blessings `1..8` between blessing and death cases so blessing-loss / repurchase flows can be replayed repeatedly. |
| `/test_give_reward` | Seed at least one pending reward item in the player's reward storage before case `14`, ideally using the same storage range the current Rust handler drains (`80000..80999`). |

## Blessing NPCs near the seeded characters

| NPC | Exact position | Why it matters here |
| --- | --- | --- |
| Quentin | `(32368, 32240, 7)` | Closest blessing-related NPC to `th_combat`; sells blessing `1` / Twist of Fate via `hi -> twist of fate -> yes`. |
| Henricus | `(32316, 32267, 8)` | Bless-all NPC already used elsewhere in the harness; current flow is effectively `hi -> bless -> yes`, though this directory preserves the requested `all` step for readability / parity. |

## Blessing costs at level 100

- Twist of Fate / blessing `1`: `16000 gold` via `Blessings.getPvpBlessingCost(100)`.
- One regular blessing: `16000 gold` via `Blessings.getBlessingCost(100, false, false)`.
- Henricus bless-all when all five regular blessings are missing: `88000 gold`.
- Some older NPC text and older harness notes still mention `110000 gold`; current Lua math resolves to `88000` for a level-100 player.

## Blocked / ambiguous cases

- `30_attack_other_player.yaml` is explicitly BLOCKED until the harness can hold a second live player connection or otherwise discover a deterministic victim cid.
- `31_join_aggression.yaml` stays opcode-only because `PROTOCOL_AUDIT.md` marks the optional `u32 creature_id` as ambiguous and current `parse.rs` trusts the Canary no-payload form.
- `15_open_reward_history.yaml` intentionally reuses `0xD9` because there is no distinct reward-chest-history C2S opcode in the current tree.

## Case groups

### Death lifecycle

- `01_request_resource_balance_before_death.yaml`
- `02_open_reward_wall.yaml`
- `03_collect_daily_reward.yaml`
- `04_daily_reward_history.yaml`

### Corpse / reward chest

- `10_look_at_corpse.yaml`
- `11_open_corpse_container.yaml`
- `12_quick_loot_single_corpse.yaml`
- `13_quick_loot_all_nearby.yaml`
- `14_reward_chest_collect_all.yaml`
- `15_open_reward_history.yaml`

### Blessings

- `20_blessings_status_check.yaml`
- `21_buy_first_bless_via_npc.yaml`
- `22_buy_all_blessings_via_npc.yaml`

### PvP / skull system

- `30_attack_other_player.yaml`
- `31_join_aggression.yaml`
- `32_fight_mode_pvp.yaml`

## C2S opcodes covered

- `0x82` UseItem
- `0x8C` LookAt
- `0x8E` JoinAggression
- `0x8F` QuickLoot
- `0x96` Say
- `0xA0` FightModes
- `0xA1` Attack
- `0xD8` OpenRewardWall
- `0xD9` DailyRewardHistory
- `0xDA` CollectDailyReward
- `0xE5` CyclopediaCharacterInfo
- `0xED` ResourceBalance request
- `0xFF` RewardChestCollect
