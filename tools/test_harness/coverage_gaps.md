# coverage gaps after storage_quest

This file lists the highest-value harness gaps that still remain after the
`cases/storage_quest/` contribution. The new directory reserves filenames and
specs for quest/storage coverage, but that area is still spec-first only until
the harness grows serializers for `0xF0`, `0xF1`, and `0xD0` plus dedicated
test talkactions for storage setup.

The table below focuses on stateful areas that still lack real, repeatable
record-replay coverage rather than shallow ack-only opcodes that already have
placeholder YAMLs elsewhere.

| Pri | Area | Why it is still a gap | C2S opcodes involved | Est. cases | Prerequisites / talkactions |
|-----|------|-----------------------|----------------------|-----------:|-----------------------------|
| 1 | Soul / Mana / HP regen + food consumption | Current harness has potions and combat basics, but not passive regen ticks, food-fed regen, or soul recovery baselines. | `0x82 UseItem`, `0x84 UseWithCreature`, `0x8C LookAt` | 8 | `/test_set_health`, `/test_set_mana`, `/test_set_soul`, `/test_set_food_minutes`, and ideally a deterministic regen tick advance helper |
| 2 | Vocation skill ups + magic level ups | No batch currently locks down skill/magic level progression or vocation-specific stat deltas after training or casting. | `0xA1 Attack`, `0x96 Say`, `0x82 UseItem`, `0x84 UseWithCreature`, `0x77 HotkeyEquip` | 10 | `/test_set_vocation`, `/test_set_skills`, `/test_set_magic_level`, `/test_spawn_training_dummy`, and a way to pin rate multipliers |
| 3 | Spell exhaustion fine-grained (`0xA4` / `0xA5` S2C cooldowns) | Existing combat cases hit coarse spell success/fail paths, but not the exact cooldown packet shapes and timing windows. | `0x96 Say`, `0x82 UseItem`, `0x84 UseWithCreature` | 10 | `/test_clear_cooldowns`, `/test_set_mana`, deterministic spellbook/vocation setup, and possibly a tick control helper |
| 4 | Reward chest claim flow | `death_pvp` already touches `0xD8`, `0xD9`, `0xDA`, and `0xFF`, but not a full seeded claim journey with deterministic eligible rewards. | `0xD8 OpenRewardWall`, `0xD9 DailyRewardHistory`, `0xDA CollectDailyReward`, `0xFF RewardChestCollect`, `0x8F QuickLoot` | 8 | `/test_seed_daily_reward`, `/test_spawn_reward_chest`, `/test_spawn_corpse_loot`, and day-streak pinning |
| 5 | Bank deposit / withdraw via NPC dialog | NPC chat basics exist, but not banker-specific state changes in balance, cash, and confirmation prompts. | `0x96 Say` | 6 | `/test_set_balance`, `/test_set_gold`, banker-adjacent start positions, and possibly `/test_reset_npc_topic` |
| 6 | Friend list state changes | VIP add/remove/edit is covered, but not live online/offline transitions, status pushes, or reconnect-driven deltas. | `0xDC AddVip`, `0xDD RemoveVip`, `0xDE EditVip`, `0x14 Logout` | 6 | Second live connection, reconnect support, and a way to force or observe friend status transitions |
| 7 | Player typing indicator (`0x38`) | No serializer or cases exist for the typing-state path, so chat UI presence is still untested. | `0x38 TypingState` | 3 | Harness serializer for `0x38`, plus either a second observer connection or deterministic self-visible status response |
| 8 | Quest / storage / quest tracker full execution | `storage_quest` now exists, but only as spec-first placeholders. Real coverage still depends on harness work plus test talkactions. | `0xD0 TrackQuest`, `0xF0 QuestLog`, `0xF1 QuestLine`, `0x96 Say` for `/test_storage_*` | 12 | Add `quest_log`, `quest_line`, `track_quest` actions and `/test_storage_set`, `/test_storage_get`, `/test_storage_clear` |
| 9 | NPC mission branches gated by storage | The harness greets NPCs and opens shops, but does not yet walk quest-dialog trees that branch on player storage or mission stage. | `0x96 Say` | 8 | `/test_storage_*`, `/test_reset_npc_topic`, deterministic NPC teleport/start positions |
| 10 | Two-connection trade full round-trip | Trade placeholders exist, but there is still no byte-stable coverage for real request, accept, look, and cancel across two live clients. | `0x7D TradeRequest`, `0x7E TradeLook`, `0x7F TradeAccept`, `0x80 TradeCancel` | 8 | Second live connection, runtime creature-id resolution, and deterministic offered items |
| 11 | Party lifecycle with live second player and analyzer loot stream | Party opcodes exist, but true invite/join/share-exp/analyzer flows need two clients and a seeded loot stream. | `0xA3`-`0xA9`, `0x2B PartyAnalyzerAction` | 10 | Second live connection, runtime cid capture, `/test_spawn_party_target`, `/test_seed_loot_prices` |
| 12 | Guild/private channel live traffic | Join/create flows exist, but not real multi-user message delivery, invite/exclude side effects, or runtime joined-channel id drift. | `0x98 OpenChannel`, `0x99 CloseChannel`, `0xAA CreatePrivateChannel`, `0xAB ChannelInvite`, `0xAC ChannelExclude`, `0x96 Say` | 6 | Second live connection, guild setup seed, joined-channel id tracking |
| 13 | Container hierarchy / parent reopen / browse-field cross-floor | Baseline container open/move is covered, but not parent reopen, deep nested browsing, or cross-floor browse-field quirks. | `0x64 AutoWalk`, `0x82 UseItem`, `0x87 CloseContainer`, `0x95 OpenParentContainer`, `0xCB BrowseField` | 6 | `/test_give_nested_bags`, deterministic container contents, and positions with stacked browseable tiles |
| 14 | House ownership / access / transfer with real owned house state | House window and cyclopedia house auction exist, but not end-to-end owner state with deterministic house ids, rights, and transfer accept/reject loops. | `0x8A HouseWindowWrite`, `0xAD CyclopediaHouseAuction` | 8 | Seed an owned house for a harness character, stable door/window ids, and maybe `/test_claim_house` or `/test_seed_house_owner` |
| 15 | Market statistics / browse history / real offer lifecycle | Market enter/browse/create/cancel/accept are present, but statistics and seeded live offers are still thin or missing. | `0xD1 MarketStatistics`, `0xF5 MarketBrowse`, `0xF6 MarketCreateOffer`, `0xF7 MarketCancelOffer`, `0xF8 MarketAcceptOffer` | 8 | Seeded offers in DB, tiered item fixtures, deterministic market access state |
| 16 | Blessings and death acceptance edge cases | Basic blessing UI and NPC purchases exist, but not the hard edges around death accept, respawn, PZ lock, and mixed blessing states. | `0xCF RequestBlessingWindow`, `0x14 Logout / death accept path`, `0x8E JoinAggression`, `0xED RequestResourceBalance` | 6 | `/test_kill_player`, `/test_set_blessings`, `/test_set_pzlock`, deterministic death/respawn setup |
| 17 | Imbuement lifecycle with real imbued item state | Progression cases open/apply/clear imbuements, but not with seeded item state, slot occupancy, failure branches, or consumable depletion. | `0xB2 ImbuementWindow`, `0xD5 ApplyImbuement`, `0xD6 ClearImbuement`, `0xD7 CloseImbuementWindow` | 6 | `/test_give_imbuable_item`, `/test_seed_imbuement_materials`, `/test_seed_existing_imbuement` |
| 18 | Wheel / forge convergence and failure branches | Progression coverage is still mostly happy-path and shallow; no deterministic failure matrix exists for wheel/forge resources and convergence flags. | `0x61 WheelOpen`, `0x62 WheelSavePoints`, `0xBF ForgeEnter`, `0xC0 ForgeBrowseHistory`, `0xE7 WheelGem` | 10 | `/test_set_wheel_points`, `/test_give_forge_items`, `/test_set_forge_resources`, and deterministic convergence/failure fixtures |

## Cross-cutting prerequisites worth batching

- Second live connection support would unlock priorities `6`, `10`, `11`, and
  `12` together.
- Deterministic storage/quest talkactions would unlock priorities `8` and `9`
  and simplify portions of `14`.
- Tick/time control helpers would unlock priorities `1`, `3`, and parts of
  `16`.
- Stronger DB seeding helpers would unlock priorities `4`, `14`, `15`, `17`,
  and `18`.
