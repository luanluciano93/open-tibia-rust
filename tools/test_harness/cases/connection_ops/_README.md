# connection_ops cases

Spec-first test harness YAMLs for keepalive, telemetry, acknowledge-only UI
packets, and logout/disconnect flows. All files live inside
`tools/test_harness/cases/connection_ops/` only and intentionally do not touch
`tools/test_harness/src/action.rs`.

Most files in this directory are placeholders today because the Rust server
already parses the client opcodes, but the harness still lacks matching
`Action` variants. The one executable case in this batch is
`02_ping_sequence.yaml`; the single-ping baseline already exists at the root
as `tools/test_harness/cases/01_ping.yaml` and is intentionally not duplicated
here.

## Shared character / start tile

- Every YAML created in this directory uses `character: th_walker`.
- Every YAML created in this directory pins `start_at: [32369, 32241, 7]`.
- `20_logout_clean.yaml` and `21_logout_while_walking.yaml` intentionally keep
  the future logout action as the last packet in the script.

## Rust status

### Already implemented with real behavior

- `0x1D Ping` -> parsed and dispatched to the world loop, which replies with
  Pong.
- `0x14 Logout` -> parsed and dispatched to the world loop; current Rust code
  turns normal logout into a connection-closing kick and uses the same packet
  as the "accept death / respawn" path when the player is dead.

### Parsed but currently acknowledge-only / no-op in Rust

- `0x10 PurchaseSorting`
- `0x1C ConnectionPingBack`
- `0x1F PerformanceMetrics`
- `0x44 ClientVerification`
- `0xC3 ClaimTournamentReward`
- `0xC4 TournamentInformation`
- `0xC6 SubscribeToUpdates`
- `0xC9 UpdateTile` (requested in this batch as `update_tile_sort`)
- `0xCE InspectPlayer`
- `0xD8 OpenRewardWall`
- `0xDB CyclopediaMapAction`
- `0xE0 MarkGameNewsAsRead`
- `0xE9 StoreEvent`
- `0xEA FeatureEvent`
- `0xF3 GetObjectInfo`

### Missing from the harness today

The Rust server side above exists, but `tools/test_harness/src/action.rs` still
does not expose dedicated actions for:

- `logout`
- `connection_ping_back`
- `performance_metrics`
- `purchase_sorting`
- `client_verification`
- `cyclopedia_map_action`
- `mark_game_news_as_read`
- `store_event`
- `feature_event`
- `get_object_info`
- `subscribe_to_updates`
- `tournament_information`
- `claim_tournament_reward`
- `inspect_player`
- `update_tile`

Already available in the harness:

- `ping` -> `0x1D`
- `walk` -> used by `21_logout_while_walking.yaml`
- `open_reward_wall` -> already covered by `../death_pvp/02_open_reward_wall.yaml`

## Timing assumptions

- Always wait `500 ms` after login burst before sending the first infra packet.
- `02_ping_sequence.yaml` uses `10 ms` gaps between pings and a final
  `250 ms` quiet window. The goal is to keep the keepalive packets close
  together while still letting the recorder capture the last Pong.
- Ping / pingback pairs should arrive quickly. If the gap is too large, the
  golden may capture unrelated heartbeat or world-noise packets instead of a
  tight keepalive exchange.
- Acknowledge-only packets usually produce no meaningful S2C output, so the
  placeholder cases keep the post-action window short (`50 ms`) before the
  final settle wait.

## Logout caveat

- Keep `0x14 Logout` as the final packet in a real recording script.
- `game_loop.rs` breaks the network loop right after forwarding a live
  `Logout` world message, so anything after logout is conceptually dead code.
- `game.rs` routes logout differently when the player is already dead: the
  same `0x14` packet becomes the "accept death / respawn" flow instead of a
  clean disconnect.
- `player.rs` documents `Player::can_logout()` restrictions for PZ lock and
  in-fight state. Even if current Rust behavior is simpler, clean recordings
  should still avoid combat/PZ state so Canary and Rust stay comparable.
- `21_logout_while_walking.yaml` exists specifically because movement timing
  may cause logout to queue, fail, or resolve differently from the idle case.

## Coverage (C2S)

| Opcode | Name | Files |
|--------|------|-------|
| 0x10 | PurchaseSorting | `11_purchase_sorting_on.yaml`, `12_purchase_sorting_off.yaml` |
| 0x14 | Logout | `20_logout_clean.yaml`, `21_logout_while_walking.yaml` |
| 0x1C | ConnectionPingBack | `03_connection_ping_back.yaml` |
| 0x1D | Ping | `../01_ping.yaml`, `02_ping_sequence.yaml` |
| 0x1F | PerformanceMetrics | `10_performance_metrics.yaml` |
| 0x44 | ClientVerification | `13_client_verification.yaml` |
| 0xC3 | ClaimTournamentReward | `38_claim_tournament_reward.yaml` |
| 0xC4 | TournamentInformation | `37_tournament_information.yaml` |
| 0xC6 | SubscribeToUpdates | `36_subscribe_to_updates.yaml` |
| 0xC9 | UpdateTile | `50_update_tile_sort.yaml` |
| 0xCE | InspectPlayer | `39_inspect_player.yaml` |
| 0xD8 | OpenRewardWall | SKIP duplicate -> `../death_pvp/02_open_reward_wall.yaml` |
| 0xDB | CyclopediaMapAction | `30_cyclopedia_map_action.yaml` |
| 0xE0 | MarkGameNewsAsRead | `31_mark_game_news_read.yaml` |
| 0xE9 | StoreEvent | SKIP duplicate -> `../store_hireling/07_store_event_claim.yaml` |
| 0xEA | FeatureEvent | `33_feature_event.yaml` |
| 0xF3 | GetObjectInfo | `34_get_object_info.yaml` |

Total covered in this batch: 17 distinct C2S opcodes if you count the existing
root-level `01_ping.yaml` and the two duplicate SKIP references.
