# combat cases

This directory contains combat YAMLs for the test harness. They test melee/ranged
attacks, spells, runes, chase mode, and fight mode cycling against live PvE targets.

## Dynamic creature_id capture

Combat YAMLs use `creature_id: 900001` as a placeholder sentinel. The harness
resolves this automatically at runtime:

1. The YAML sends `/test_spawn_rat_near` via a `say` action.
2. The Lua talkaction spawns a Rat and replies with `SPAWNED_CID:<id>` in a
   text message (opcode 0xB4).
3. The harness scans all response packets for the `SPAWNED_CID:` marker and
   stores the captured creature_id.
4. Any subsequent `Attack` or `Follow` action with `creature_id: 900001` is
   replaced with the captured creature_id before serialization.

This works identically in both `record` and `replay` modes. The golden stores
the YAML description (pre-resolution, e.g. `"Attack(cid=900001)"`) as the
matching key, so the golden is server-agnostic.

## Shared recording assumptions

- Character is always `th_combat`.
- Seed position is `(32369, 32241, 7)`.
- Wait times are tuned for real combat: spawn (1.5s), combat rounds (2-4s).
  Increase `--quiet-ms` if the server takes longer to settle.

## Per-case dependencies

### 01_attack_melee_kill.yaml

- Equip a melee weapon on `th_combat`.
- Rat spawned 1 tile north (automatic via `/test_spawn_rat_near`).
- Wait allows hit -> death -> loot cycle.

### 02_attack_distance.yaml

- Equip a bow + arrows/bolts on `th_combat`.
- Rat spawned 4 tiles north (automatic).

### 03_follow_creature.yaml

- Rat spawned 3 tiles north (automatic).
- Tests chase mode with combat while following.

### 04_cancel_attack.yaml

- Rat spawned 1 tile north (automatic).
- Tests attack -> brief pause -> cancel (creature_id=0).

### 05_spell_exori_instant.yaml

- Equip a melee weapon (Canary `needWeapon=true` for exori).
- Rat spawned adjacent for damage context.

### 06_spell_exori_exhausted.yaml

- Same setup as 05.
- Rat spawned adjacent so first cast produces damage.
- Second cast immediate should hit cooldown path.

### 07_spell_sd_rune_self.yaml

- Hold at least one Sudden Death rune (item 3155) in inventory.
- Canary rune metadata requires level 45, magic level 15.
- Targets player's own position (start_at).

### 08_spell_conjure_sd.yaml

- Datapack spell words: `adori gran mort`.
- Requires: blank rune (3147), level 45, mana 985, soul 5.
- **Requires sorcerer/master sorcerer vocation** — seeded `th_combat` is
  knight (vocation 4), so either change seed or use a different character.

### 09_fight_mode_cycle.yaml

- No extra world setup required.
- Cycles fight mode 1 -> 2 -> 3 (offensive/balanced/defensive).

### 10_change_chase_mode.yaml

- Rat spawned 2 tiles north (automatic).
- Tests chase on -> chase off with a live target.

## Useful talkactions

- `/test_spawn_rat_near [distance]` — spawn + report creature_id
- `/test_cleanup_monsters [radius]` — remove nearby monsters (bootstrap does this)
- `/test_teleport x,y,z` — teleport (bootstrap does this via `start_at`)

## Spell / rune references

- `data/scripts/spells/attack/berserk.lua` -> `exori`
- `data/scripts/spells/conjuring/sudden_death_rune.lua` -> `adori gran mort`
- `data/scripts/runes/sudden_death.lua` -> rune item `3155`, 3 charges, ml 15
