# creatures/ — Player, Monster, NPC

> **Parte do sistema de documentacao do projeto.** Ver tambem: `CLAUDE.md` (raiz) | `plan.md` (roadmap) | Atualizar este arquivo apos cada mudanca no modulo.

Structs e logica per-instance de criaturas. **20.127 LOC, 24 arquivos `.rs`** (4 top-level + sub-arvores `player/`, `monster/`, `npc/`).

## Estrutura

```
creatures/
├── mod.rs                      —    12   re-exports
├── creature.rs                 — 2.174   Creature base (id/name/position/outfit/health/speed/conditions)
├── monster/
│   ├── mod.rs                  —     7
│   └── monster.rs              — 2.603   Monster + MonsterType registry + loot
├── npc/
│   ├── mod.rs                  —     9
│   ├── npc.rs                  —   854   NPC struct, shop hooks
│   └── dialogue.rs             —   478   Dialogue state machine
└── player/
    ├── mod.rs                  —    15
    ├── player.rs               — 2.998   Player struct (skills/inventory/depot/storage/flags)
    ├── wheel.rs                — 3.582   Wheel of Destiny (slots, gems, perks, grade persistence)
    ├── bestiary.rs             — 1.599   PlayerBestiary (entries, charms, points)
    ├── prey.rs                 — 1.277   PlayerPrey (3 slots, bonus, reroll)
    ├── forge.rs                —   910   PlayerForge (dust, sliver, core, history)
    ├── party.rs                —   296   Party state (per-player view)
    ├── guild.rs                —   169   Guild membership
    └── systems/
        ├── mod.rs              —    10
        ├── bounty_tasks.rs     — 1.510   IOBountyTasks port (talisman, generator, blob, DB)
        ├── weekly_tasks.rs     — 1.181   Weekly tasks state + DB round-trip
        ├── imbuements.rs       —   147   PlayerImbuements (slot durations)
        ├── attached_effects.rs —    97
        ├── animus_mastery.rs   —    73
        ├── proficiencies.rs    —    63
        ├── titles.rs           —    34
        └── badges.rs           —    29
```

## Equivalencias C++

| Rust | C++ | Notas |
|------|-----|-------|
| `creature.rs` | `creature.cpp` + `creature.hpp` | Base compartilhada |
| `player.rs` | `player.cpp` + `player.hpp` | Hot path; muita logica delegada a `game/` |
| `wheel.rs` | `player_wheel.cpp` + `wheel_gems.cpp` + `io_wheel.cpp` | 47 basic + 94 supreme modifiers + grade persistence |
| `player/carried.rs` | `player.cpp` + `game.cpp` | Itens e dinheiro carregados; copia das janelas abertas |
| `player/hotkey_equip.rs` | `game.cpp` (`playerEquipItem`) | Tudo ou nada |
| `monster/monster.rs` | `monster.cpp` + `monsters.cpp` | Struct + MonsterType registry |
| `npc/` | `npc.cpp` + `npcs.cpp` | NPC + dialogue handler |
| `systems/bounty_tasks.rs` | `io/iobountytasks.cpp` | Port completo (Splitmix64 RNG, blob serialize, lazy daily reset) |
| `systems/weekly_tasks.rs` | `io/ioweeklytasks.cpp` | Port com DB round-trip |

## Invariantes

1. **Creature e a base** — id, name, position, health, outfit, conditions vivem aqui. Player/Monster/NPC sao supersets.
2. **MonsterType e estatico** — carregado de XML uma vez (ver `io/xml.rs`), referenciado por monstros instanciados via Arc/registry.
3. **`process_conditions` consome `ConditionParams`** (`SoulRegen`, jitter `[min_value, |param|]`); skip em ZONE_PROTECTION espelha C++ `ConditionSoul::executeCondition`.
4. **Stale targets**: `combat_system::handle_death` chama `Creature::on_target_disappeared` — nunca duplicar a logica de limpar `attack_target`/`follow_target` em outros sites.
5. **PlayerWheel grades** persistem inline em `player_wheeldata.slot` via sentinel `0xFE` + version byte. `basic_grades` / `supreme_grades` sao round-tripped transparente — qualquer mudanca de schema precisa bumpar a version.
6. **Combat NAO mora aqui** — `game/combat_system.rs`, `game/condition_system.rs`, `game/spell_registry.rs` sao a fonte de verdade. Este modulo expoe estado por-criatura; a maquinaria de eventos vive em `game/`.
7. **Bounty/Weekly tasks**: lazy reset (chamado de `track_kill`/`claim_reward`); getters puros nao chamam `reset_if_due`. Stockpile capped em `BOUNTY_MAX_REROLL_TASKS = 10`. Claim e idempotente (segundo call -> `None`).
8. **Player snapshot durante teleport**: clonar antes de chamar helpers que precisam de spectators. Ver comentario doc em `game/game.rs::teleport_player`.

## Lua surface

Bindings vivem em `lua/refs.rs` + `lua/functions/{player,creature,monster,npc}_functions.rs`. Este modulo expoe os campos diretos; binding logic (read/write Lua values, defensive overrides) NAO vai aqui.

## Regras

1. **Player struct e o maior cliente** — inventory, depot, storage, conditions, skills, outfit, quest, stash. Adicionar campo aqui afeta serializacao DB (ver `database/queries.rs`).
2. **Nao duplicar logica de combate** — combat esta em `game/combat_system.rs`.
3. **DB round-trip helpers** (`db_snapshot()` / `restore_from_db()`) evitam dep cycle creatures<->database — manter o padrao para qualquer subsistema novo com persistencia.
