# Cross-Validation Full Replay Report

- Total with goldens: **392** (missing 45)
- MATCH: **325** (82.9%)
- DIVERGE: **60**
- ERROR: **7**
- Elapsed: 2673s

## By category

| Category | Match | Diverge | Error | Missing |
|---|---:|---:|---:|---:|
| 01_ping.yaml | 1 | 0 | 0 | 0 |
| 02_walk_north.yaml | 1 | 0 | 0 | 0 |
| 03_walk_cardinal.yaml | 1 | 0 | 0 | 0 |
| 04_open_door.yaml | 1 | 0 | 0 | 0 |
| 05_look_around.yaml | 1 | 0 | 0 | 0 |
| 20_walk_all_8_directions.yaml | 1 | 0 | 0 | 0 |
| 21_walk_diagonal_cost.yaml | 1 | 0 | 0 | 0 |
| 22_walk_into_wall.yaml | 0 | 0 | 0 | 1 |
| 23_walk_onto_creature_blocked.yaml | 1 | 0 | 0 | 0 |
| 24_walk_queue_burst.yaml | 1 | 0 | 0 | 0 |
| 25_autowalk_A_star_10_tiles.yaml | 1 | 0 | 0 | 0 |
| 26_autowalk_unreachable.yaml | 1 | 0 | 0 | 0 |
| 27_turn_4_directions_no_move.yaml | 1 | 0 | 0 | 0 |
| 28_floor_change_ladder_up.yaml | 1 | 0 | 0 | 0 |
| 29_floor_change_hole_down.yaml | 1 | 0 | 0 | 0 |
| 30_inventory_open_all_slots.yaml | 1 | 0 | 0 | 0 |
| 31_container_open_first_backpack.yaml | 0 | 1 | 0 | 0 |
| 32_container_close.yaml | 0 | 1 | 0 | 0 |
| 33_container_move_item_to_inventory.yaml | 0 | 1 | 0 | 0 |
| 34_container_move_item_between_containers.yaml | 0 | 1 | 0 | 0 |
| 35_container_drop_on_tile.yaml | 0 | 1 | 0 | 0 |
| 36_stackable_split_stack.yaml | 0 | 1 | 0 | 0 |
| 37_equip_sword_from_backpack.yaml | 1 | 0 | 0 | 0 |
| 38_unequip_slot.yaml | 0 | 1 | 0 | 0 |
| 39_use_health_potion_self.yaml | 1 | 0 | 0 | 0 |
| 40_use_item_on_item.yaml | 0 | 1 | 0 | 0 |
| 41_rotate_item.yaml | 0 | 1 | 0 | 0 |
| 50_inventory_move_slot_AB_BA.yaml | 0 | 1 | 0 | 0 |
| 51_container_equip_close_reopen.yaml | 0 | 1 | 0 | 0 |
| 52_split_then_merge_stack.yaml | 0 | 1 | 0 | 0 |
| 53_drop_tile_then_pickup.yaml | 0 | 1 | 0 | 0 |
| 54_depot_deposit_close_reopen.yaml | 0 | 1 | 0 | 0 |
| 55_nested_container_parent_move.yaml | 0 | 1 | 0 | 0 |
| 56_stack_overflow_add_one.yaml | 0 | 1 | 0 | 0 |
| 57_container_rotate_then_move.yaml | 0 | 1 | 0 | 0 |
| 60_walk_teleport_walk_back.yaml | 1 | 0 | 0 | 0 |
| 61_autowalk_cancel_midpath.yaml | 1 | 0 | 0 | 0 |
| 62_floor_up_then_down.yaml | 1 | 0 | 0 | 0 |
| 63_walk_into_wall_recover.yaml | 1 | 0 | 0 | 0 |
| boss_quest | 6 | 0 | 0 | 0 |
| chat | 10 | 0 | 0 | 1 |
| chat_extra | 2 | 2 | 0 | 0 |
| combat | 14 | 2 | 0 | 0 |
| conditions | 1 | 0 | 1 | 0 |
| connection_ops | 16 | 0 | 0 | 1 |
| cosmetics | 14 | 9 | 0 | 0 |
| cyclopedia | 24 | 0 | 0 | 0 |
| death | 0 | 0 | 3 | 2 |
| death_pvp | 14 | 1 | 0 | 1 |
| depot_market | 4 | 1 | 0 | 0 |
| edge_cases | 16 | 2 | 1 | 0 |
| forge | 5 | 0 | 0 | 0 |
| houses_market | 26 | 0 | 0 | 1 |
| imbuement | 0 | 5 | 0 | 0 |
| lua_bindings | 0 | 1 | 0 | 0 |
| multi_conn | 0 | 0 | 0 | 16 |
| negative | 9 | 7 | 0 | 4 |
| npc | 9 | 0 | 0 | 0 |
| npc_extra | 5 | 0 | 0 | 1 |
| party_guild | 26 | 7 | 0 | 1 |
| prey | 5 | 0 | 0 | 0 |
| prey_hunting | 15 | 1 | 0 | 0 |
| progression | 18 | 0 | 0 | 0 |
| protocol_seq | 5 | 1 | 0 | 1 |
| quest_boss | 8 | 0 | 0 | 0 |
| rate_limit | 0 | 1 | 2 | 2 |
| smoke_test_teleport.yaml | 1 | 0 | 0 | 0 |
| soak | 0 | 0 | 0 | 12 |
| spells | 6 | 2 | 0 | 0 |
| storage_quest | 17 | 0 | 0 | 1 |
| store_hireling | 13 | 0 | 0 | 0 |
| store_reward | 4 | 0 | 0 | 0 |
| ui_modals | 11 | 1 | 0 | 0 |

## Top DIVERGE opcodes (first-diff)

- `0x?`: 60

## DIVERGE details

- `31_container_open_first_backpack.yaml` — first=`0x?` canary=`Rust   opcodes: 0x6E` rust=`0x6E`
- `32_container_close.yaml` — first=`0x?` canary=`Rust   opcodes: 0x6E` rust=`0x6E`
- `33_container_move_item_to_inventory.yaml` — first=`0x?` canary=`Rust   opcodes: 0x6E` rust=`0x6E`
- `34_container_move_item_between_containers.yaml` — first=`0x?` canary=`Rust   opcodes: 0x6E` rust=`0x6E`
- `35_container_drop_on_tile.yaml` — first=`0x?` canary=`Rust   opcodes: 0x6E` rust=`0x6E`
- `36_stackable_split_stack.yaml` — first=`0x?` canary=`Rust   opcodes: 0x6E` rust=`0x6E`
- `38_unequip_slot.yaml` — first=`0x?` canary=`Rust   opcodes: 0x6E` rust=`0x6E`
- `40_use_item_on_item.yaml` — first=`0x?` canary=`Rust   opcodes: 0x6E` rust=`0x6E`
- `41_rotate_item.yaml` — first=`0x?` canary=`Rust   opcodes: 0x6E` rust=`0x6E`
- `50_inventory_move_slot_AB_BA.yaml` — first=`0x?` canary=`0x79` rust=`0x79 0x79`
- `51_container_equip_close_reopen.yaml` — first=`0x?` canary=`Rust   opcodes: 0x6E` rust=`0x6E`
- `52_split_then_merge_stack.yaml` — first=`0x?` canary=`Rust   opcodes: 0x6E` rust=`0x6E`
- `53_drop_tile_then_pickup.yaml` — first=`0x?` canary=`Rust   opcodes: 0x79 0x79` rust=`0x79 0x79`
- `54_depot_deposit_close_reopen.yaml` — first=`0x?` canary=`Rust   opcodes: 0x6E` rust=`0x6E`
- `55_nested_container_parent_move.yaml` — first=`0x?` canary=`Rust   opcodes: 0x6E` rust=`0x6E`
- `56_stack_overflow_add_one.yaml` — first=`0x?` canary=`Rust   opcodes: 0x6E` rust=`0x6E`
- `57_container_rotate_then_move.yaml` — first=`0x?` canary=`Rust   opcodes: 0x6E` rust=`0x6E`
- `chat_extra\01_private_message_self.yaml` — first=`0x?` canary=`Rust   opcodes: 0xAA 0x00` rust=`0xAA 0x00`
- `chat_extra\03_yell_cooldown.yaml` — first=`0x?` canary=`0xAA 0x1C` rust=`0xAA`
- `combat\01_attack_melee_kill.yaml` — first=`0x?` canary=`0xA3` rust=`[2m2026-04-20T00:58:16.301403Z[0m [31mERROR[0m [2mtest_`
- `combat\04_cancel_attack.yaml` — first=`0x?` canary=`0xA3 0xAA` rust=`0xA3`
- `cosmetics\20_toggle_mount_on.yaml` — first=`0x?` canary=`Rust   opcodes: 0xC8` rust=`0xC8`
- `cosmetics\21_toggle_mount_off.yaml` — first=`0x?` canary=`Rust   opcodes: 0xC8` rust=`0xC8`
- `cosmetics\61_outfit_change_while_mounted.yaml` — first=`0x?` canary=`Rust   opcodes: 0xC8` rust=`0xC8`
- `cosmetics\62_mount_toggle_then_outfit.yaml` — first=`0x?` canary=`Rust   opcodes: 0xC8` rust=`0xC8`
- `cosmetics\63_toggle_on_outfit_toggle_off_outfit.yaml` — first=`0x?` canary=`Rust   opcodes: 0xC8` rust=`0xC8`
- `cosmetics\64_outfit_addons_preserved_on_mount_toggle.yaml` — first=`0x?` canary=`Rust   opcodes: 0xC8` rust=`0xC8`
- `cosmetics\65_pz_entry_while_mounted.yaml` — first=`0x?` canary=`Rust   opcodes: 0xC8` rust=`0xC8`
- `cosmetics\67_mount_level_blocked.yaml` — first=`0x?` canary=`Rust   opcodes: 0xC8` rust=`0xC8`
- `cosmetics\69_mount_outfit_combo_sequence.yaml` — first=`0x?` canary=`Rust   opcodes: 0xC8` rust=`0xC8`
- `death_pvp\20_blessings_status_check.yaml` — first=`0x?` canary=`Rust   opcodes: 0xDA` rust=`0xDA`
- `depot_market\05_stash_deposit_withdraw.yaml` — first=`0x?` canary=`Rust   opcodes: 0x29` rust=`0x29`
- `edge_cases\03_say_flood.yaml` — first=`0x?` canary=`Rust   opcodes: 0xAA` rust=`0xAA`
- `edge_cases\41_say_very_long_text.yaml` — first=`0x?` canary=`Rust   opcodes: 0xAA` rust=`0xAA`
- `imbuement\01_apply_imbuement_success.yaml` — first=`0x?` canary=`Rust   opcodes: 0x79 0x79 0x79 0x79 0x79 0x79 0x79 0x79` rust=`0x79 0x79 0x79 0x79 0x79 0x79 0x79 0x79`
- `imbuement\02_apply_imbuement_insufficient_mana.yaml` — first=`0x?` canary=`Rust   opcodes: 0x79 0x79` rust=`0x79 0x79`
- `imbuement\03_clear_imbuement.yaml` — first=`0x?` canary=`Rust   opcodes: 0x79 0x79` rust=`0x79 0x79`
- `imbuement\04_apply_to_non_imbuable.yaml` — first=`0x?` canary=`Rust   opcodes: 0x79 0x79` rust=`0x79 0x79`
- `imbuement\05_imbuement_decay_expires.yaml` — first=`0x?` canary=`Rust   opcodes: 0x79 0x79` rust=`0x79 0x79`
- `lua_bindings\01_test_all_bindings.yaml` — first=`0x?` canary=`Rust   opcodes: 0xDD 0xAA 0xAA 0xAA` rust=`0xDD 0xAA 0xAA 0xAA`
- `negative\04_floor_change_without_ladder.yaml` — first=`0x?` canary=`Rust   opcodes: 0x79 0x79` rust=`0x79 0x79`
- `negative\07_move_weapon_to_feet.yaml` — first=`0x?` canary=`Rust   opcodes: 0x79 0x79` rust=`0x79 0x79`
- `negative\08_move_stackable_to_nonstackable_slot.yaml` — first=`0x?` canary=`Rust   opcodes: 0x79 0x79` rust=`0x79 0x79`
- `negative\13_attack_invincible_creature.yaml` — first=`0x?` canary=`0xA3` rust=`[2m2026-04-20T01:18:32.609084Z[0m [31mERROR[0m [2mtest_`
- `negative\14_trade_during_combat.yaml` — first=`0x?` canary=`0xA3` rust=`[2m2026-04-20T01:18:47.891237Z[0m [31mERROR[0m [2mtest_`
- `negative\18_yell_exhausted.yaml` — first=`0x?` canary=`Rust   opcodes: 0xAA` rust=`0xAA`
- `negative\20_channel_without_access.yaml` — first=`0x?` canary=`Rust   opcodes: 0xAA` rust=`0xAA`
- `party_guild\04_party_leave.yaml` — first=`0x?` canary=`Rust   opcodes: 0xB4` rust=`0xB4`
- `party_guild\11_shared_exp_toggle_combat.yaml` — first=`0x?` canary=`Rust   opcodes: 0xB4` rust=`0xB4`
- `party_guild\12_leader_disband_new_leader.yaml` — first=`0x?` canary=`Rust   opcodes: 0xB4` rust=`0xB4`
- `party_guild\13_pass_leadership_then_leave.yaml` — first=`0x?` canary=`Rust   opcodes: 0xB4` rust=`0xB4`
- `party_guild\20_guild_info_self.yaml` — first=`0x?` canary=`Rust   opcodes: 0xDA` rust=`0xDA`
- `party_guild\72_guild_channel_join_speak.yaml` — first=`0x?` canary=`Rust   opcodes: 0xAA` rust=`0xAA`
- `party_guild\74_guild_channel_leave_rejoin.yaml` — first=`0x?` canary=`Rust   opcodes: 0xAA` rust=`0xAA`
- `prey_hunting\33_charm_list_active.yaml` — first=`0x?` canary=`Rust   opcodes: 0xDA` rust=`0xDA`
- `protocol_seq\06_mount_toggle_sequence.yaml` — first=`0x?` canary=`Rust   opcodes: 0xC8` rust=`0xC8`
- `rate_limit\03_say_spam.yaml` — first=`0x?` canary=`Rust   opcodes: 0xAA` rust=`0xAA`
- `spells\05_cast_without_soul.yaml` — first=`0x?` canary=`Rust   opcodes: 0xAA` rust=`0xAA`
- `spells\07_runes_conjure.yaml` — first=`0x?` canary=`Rust   opcodes: 0xAA` rust=`0xAA`
- `ui_modals\30_browse_field_floor.yaml` — first=`0x?` canary=`Rust   opcodes: 0x6E` rust=`0x6E`

## ERROR details

- `conditions\02_poison_condition_damage_over_time.yaml` rc=-1: timeout
- `death\02_death_bless_preserves_items.yaml` rc=-1: timeout
- `death\03_death_no_bless_loses_items.yaml` rc=-1: timeout
- `death\05_resurrect_at_temple.yaml` rc=-1: timeout
- `edge_cases\02_ping_flood.yaml` rc=-1: timeout
- `rate_limit\04_attack_spam.yaml` rc=-1: timeout
- `rate_limit\05_rate_reset_login.yaml` rc=-1: timeout
