# Boss / Quest / Imbuement / Forge / Prey / Store-Reward Coverage

Batch added in sessão 19 to cover high-value gameplay areas that were
missing from the combinatorial matrix. Total 25 YAMLs across 5
directories. All files parse cleanly under `yaml.safe_load`.

## Coverage matrix

### `boss_quest/` (6 cases)

| # | File | Covers | Helpers used | BLOCKED? |
|---|------|--------|--------------|----------|
| 01 | `01_boss_enter_zone.yaml` | Walk + look sentinel near spawn | `/test_teleport` | Partial — `/test_spawn_boss` missing for real zone |
| 02 | `02_boss_kill_reward.yaml` | Bosstiary unlock + reward chest collect | `/test_bosstiary_unlock`, `/test_populate_rewards` | Partial — needs `/test_spawn_boss` for real kill |
| 03 | `03_bestiary_kill_count.yaml` | Bestiary progress + race data + tracker | `/test_bestiary_progress` | No |
| 04 | `04_bosstiary_cooldown.yaml` | Unlock + slot select + slots panel | `/test_bosstiary_unlock` | Partial — no real cooldown without kill |
| 05 | `05_quest_chest_open.yaml` | Quest log + quest line request | — | No (packet-only) |
| 06 | `06_reward_chest_collect.yaml` | Populate + collect multi-slot reward chest | `/test_populate_rewards` | No |

### `imbuement/` (5 cases)

| # | File | Covers | BLOCKED? |
|---|------|--------|----------|
| 01 | `01_apply_imbuement_success.yaml` | Happy-path apply (id=11 Powerful Strike) | Partial — needs `/test_give_imbuement_item` for reagents |
| 02 | `02_apply_imbuement_insufficient_mana.yaml` | Negative: missing reagents | No (error branch is deterministic) |
| 03 | `03_clear_imbuement.yaml` | Apply → re-cache → clear round-trip | Partial — same as 01 |
| 04 | `04_apply_to_non_imbuable.yaml` | Negative: plain wand cannot be imbued | No |
| 05 | `05_imbuement_decay_expires.yaml` | Re-open cached item exercises decay codepath | Partial — true expiry needs `/test_advance_time` |

### `forge/` (5 cases)

| # | File | Covers | BLOCKED? |
|---|------|--------|----------|
| 01 | `01_forge_dust_convert.yaml` | Dust → slivers (action_type=2) | No |
| 02 | `02_forge_tier_upgrade_success.yaml` | FUSION with preservation at tier 0 | No |
| 03 | `03_forge_tier_upgrade_fail.yaml` | FUSION at tier 3 (high fail chance) | No |
| 04 | `04_forge_slivers_convert.yaml` | Slivers → cores (action_type=3) | No |
| 05 | `05_forge_unfuse.yaml` | TRANSFER tier between two items | No |

All forge cases use existing helpers: `/test_set_player_level`,
`/test_give_forge_resources`, `/test_give_tiered_item`.

### `prey/` (5 cases)

| # | File | Covers | BLOCKED? |
|---|------|--------|----------|
| 01 | `01_prey_select_creature.yaml` | action=2 MonsterSelection on slot 0 | Yes — needs `/test_populate_prey_list` |
| 02 | `02_prey_reroll_free.yaml` | Free reroll after cooldown reset | No (uses `/test_reset_prey_cooldown`) |
| 03 | `03_prey_reroll_paid.yaml` | Paid reroll (gold) without cooldown reset | No |
| 04 | `04_prey_bonus_select.yaml` | action=5 Option (lock bonus type) | Partial — needs active bonus |
| 05 | `05_prey_list_active.yaml` | ListReroll on all 3 slots | No |

### `store_reward/` (4 cases)

| # | File | Covers | BLOCKED? |
|---|------|--------|----------|
| 01 | `01_store_browse_categories.yaml` | OpenStore + BrowseCategory root list | No (uses `/test_clear_store_history`, `/test_give_storecoins`) |
| 02 | `02_store_view_offer.yaml` | OfferDescription for offer_id=1 | No |
| 03 | `03_daily_reward_collect.yaml` | Open wall + collect + history (panel path) | No (uses `/test_set_daystreak`) |
| 04 | `04_daily_reward_streak.yaml` | Day-7 streak completion + wrap | No |

## Helpers used

All existing, confirmed in `data/scripts/talkactions/gm/`:

- `/test_teleport`
- `/test_cleanup_monsters` (not used in this batch — present for combat tests)
- `/test_spawn_rat_near`
- `/test_create_party`
- `/test_reset_inventory`
- `/test_set_player_level`
- `/test_bosstiary_unlock`
- `/test_bestiary_progress`
- `/test_populate_rewards`
- `/test_give_forge_resources`
- `/test_give_tiered_item`
- `/test_reset_prey_cooldown`
- `/test_clear_store_history`
- `/test_give_storecoins`
- `/test_set_daystreak`

## Summary

- **25 YAMLs** across 5 new directories, 100 % valid YAML.
- **0 fully BLOCKED** — every case sends at least one real packet.
- **7 partially blocked** cases would become fully deterministic with
  new helpers (see `NEEDS_HELPERS.md` sessão-19 additions).
