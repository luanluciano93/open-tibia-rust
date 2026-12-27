# NEEDS_HELPERS

Test cases created in sessão 17 (TH1 new-cases batch) that require new
`/test_*` talkactions to run deterministically. Each entry lists the
case file, the helper it expects, and the minimal contract for the
helper.

The rule is: **YAMLs are structurally valid and parse cleanly**, but
replaying them against a server that lacks the helper will produce
non-deterministic goldens (or ERROR/timeout). Implement the helpers in
`data/scripts/talkactions/gm/` (or wherever the existing `/test_*`
helpers live) before recording goldens for these cases.

## conditions/

- `01_drunk_condition.yaml`
  - Needs: `/test_apply_condition drunk <seconds>`
  - Contract: apply `CONDITION_DRUNK` with the given duration (seconds)
    to the caller; no other side effects.

- `02_poison_condition_damage_over_time.yaml`
  - Needs: `/test_apply_condition poison <seconds>`
  - Contract: apply `CONDITION_POISON` with tick damage (datapack
    default ~5/tick) for the given duration (seconds).

## death/

- `01_death_by_monster.yaml`
- `02_death_bless_preserves_items.yaml`
- `03_death_no_bless_loses_items.yaml`
- `04_death_in_arena.yaml`
- `05_resurrect_at_temple.yaml`
  - Needs: `/test_damage_self <hp>` — deterministically reduce self HP
    by `<hp>` points. Without it, waiting for a rat to kill the player
    takes 15s+ and frequently times out.
  - Alternative: `/test_kill_self` — instant death with normal death
    handling (not server kick).
  - Contract for `/test_kill_self`: set HP to 0 and invoke normal death
    pipeline so corpse + blessings + respawn all fire.

- `03_death_no_bless_loses_items.yaml`
  - Needs: `/test_clear_bless` — reset all blessings on the caller to
    zero. Without it, cases that run after `buy_*_bless` prep leak
    blessing state into the no-bless case.
  - Contract: clear all blessings (ID 1-8 in OTServBR-Global) on the
    caller.

- `04_death_in_arena.yaml`
  - Needs: canonical arena tile coordinates documented somewhere
    readable by the test_harness operator. Currently uses placeholder
    `(32260, 32836, 7)`. If that's not actually a no-skull zone on the
    running datapack, the case degrades to "normal death".

## spells/

- `04_cast_without_mana.yaml`
  - Optional helper: `/test_set_mana <value>` — force caller's mana to
    `<value>`. Without it we spam spells to drain, which is slow and
    depends on th_combat's starting mana pool.

- `05_cast_without_soul.yaml`
  - Optional helper: `/test_set_soul <value>` — force caller's soul to
    `<value>`. Without it we burn soul via multiple conjure casts,
    which takes 10+ seconds and depends on the starting soul pool.

## npc_extra/

- `04_trade_inventory_full.yaml`
  - Optional helper: `/test_fill_inventory` — bring the caller over
    their capacity limit. Without it the current case relies on "buy
    500 ropes" to trigger the cap check, which depends on rope weight
    + seed cap.

- `06_bank_deposit_withdraw.yaml`
  - Needs: known bank NPC position in the datapack. The case assumes
    any NPC with the bank module within walking distance of
    `(32369, 32241, 7)`. If none exists, add a `/test_teleport` prep
    step to the Thais bank location.

## chat_extra/

- `04_guild_channel_auto_join.yaml`
  - Needs: `th_chatter` (or whatever seed char is used) must be a
    member of a guild in the DB seed. Otherwise the guild channel is
    absent from the channel list and the case degrades to "default
    channels only".
  - Alternative: `/test_join_guild <guild_name>` talkaction that adds
    the caller to an existing guild.

## depot_market/

- `04_market_create_then_cancel.yaml`
  - Needs: test_harness enhancement (NOT a talkaction) to read the
    market offer id/timestamp/counter from the server's 0xF9 reply and
    feed it back into the subsequent 0xF7 cancel packet. Without this
    the cancel uses placeholder `0/0` which will fail to match any real
    offer and the test diverges at cancel time.

- `03_market_browse_empty.yaml`
  - Needs: an item_id that is guaranteed to have zero market offers in
    the seed DB. Currently uses 3399 (ceremonial mask) as a guess.
    Verify via `SELECT COUNT(*) FROM market_offers WHERE itemtype =
    3399` on the seed snapshot.

## General

- Many death cases set `start_at: [32369, 32241, 7]` but then rely on
  the server's respawn location. If the `th_combat` seed has a
  different temple town_id, the respawn coordinates won't match the
  case description. Document the seed's town_id alongside th_combat
  definition.

## boss_quest/ (sessão 19)

- `01_boss_enter_zone.yaml`, `02_boss_kill_reward.yaml`,
  `04_bosstiary_cooldown.yaml`
  - Needs: `/test_spawn_boss <name>` — spawn the named boss in a
    canonical position next to the caller so the full kill → reward
    → cooldown loop runs end-to-end instead of simulating it via
    `/test_bosstiary_unlock` + `/test_populate_rewards`.
  - Contract: spawn a real monster created from `MonsterType(<name>)`
    adjacent to the caller; do NOT auto-aggress; return error if the
    name is not a known boss.

- `05_quest_chest_open.yaml`
  - Optional: canonical chest position + item id documented
    somewhere — a real UseItem on a scripted chest would be more
    representative than the QuestLog sentinel.

## imbuement/ (sessão 19)

- `01_apply_imbuement_success.yaml`, `03_clear_imbuement.yaml`
  - Needs: `/test_give_imbuement_item <imbuement_id>` — stock the
    caller's backpack with the exact reagents + gold fee for the
    specified imbuement id so the apply step deterministically hits
    the success branch.
  - Contract: look up recipe `<imbuement_id>` in imbuements.xml,
    deliver all required items at the right counts, plus the gold
    listed in the recipe's `baseCost` / `protectionPrice`.

- `05_imbuement_decay_expires.yaml`
  - Optional: `/test_advance_time <seconds>` — fast-forward decay
    counters on all equipped items to trigger true expiry. Not
    planned; document the limitation in the case header.

## forge/ (sessão 19)

All forge cases run against existing helpers today. Future improvements:

- `/test_seed_forge_rng <seed>` — force a specific RNG seed so fusion
  success/failure is reproducible across re-records. Currently the
  golden captures whatever outcome RngForge produces; re-records
  would be flaky if the RNG advances differently between runs.

## prey/ (sessão 19)

- `01_prey_select_creature.yaml`, `04_prey_bonus_select.yaml`
  - Needs: `/test_populate_prey_list <slot>` — deterministically set
    a known 9-monster grid on the specified slot with state
    `PreyDataState_Selection` so the MonsterSelection/Option actions
    land on the happy path instead of erroring on empty lists.
  - Contract: write `monster_list` for slot `<slot>` with 9 hardcoded
    race ids (e.g. [40, 49, 59, 54, 22, 32, 14, 19, 3]) and set the
    data state to Selection; keep `free_reroll_time` intact.

- `/test_unlock_prey_slot <slot>` — force-unlock slot 2 regardless of
  character level / premium status. Slot 2 is locked on fresh seeds
  and silently errors.

## store_reward/ (sessão 19)

Store cases run today via the module system (see sessão 13/15 of
CLAUDE.md). Future helpers:

- `/test_give_store_coins N` — alias for `/test_give_storecoins` with
  the naming used by the original brief. Not strictly needed, the
  existing helper is what these YAMLs call.

- `/test_refresh_daily_reward` — reset the 24h cooldown so the
  collect step always lands on "available today" instead of "come
  back tomorrow".

- For `04_daily_reward_streak.yaml`: `/test_set_daystreak N` already
  exists and is used; no new helper needed.
