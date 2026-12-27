# quest_boss cases

Test cases for the boss tracking (Bosstiary), reward chest collection,
and quest log integration systems.

## Covered C2S opcodes

```
0xAE  SendBosstiary          01_bosstiary_catalog_with_progress
0xAF  SendBosstiarySlots     02_bosstiary_slots_with_boss
0xB0  BosstiarySlot          03_bosstiary_slot_select, 04_bosstiary_slot_change
0xFF  RewardChestCollect     05_reward_chest_collect, 06_reward_chest_empty, 07_reward_chest_multiple
0xF0  QuestLog               08_quest_log_after_boss_kill
```

## Prerequisites

- Boss progress requires `/test_bosstiary_unlock <race_id>` + `/test_bestiary_progress <race_id> <kills>`
- Reward chest items require `/test_populate_rewards <item_id> [count] [slots]`
- Quest log progress requires `/test_set_storage <key> <value>` for quest storages

## Characters

All cases use `th_combat` (level 100, knight vocation).
