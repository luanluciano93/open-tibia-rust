# enums/ — Game Enums

> **Parte do sistema de documentacao do projeto.** Ver tambem: `CLAUDE.md` (raiz) | `plan.md` (roadmap) | Atualizar este arquivo apos cada mudanca no modulo.

Enums tipados para todo o jogo, registrados na VM Lua. 1.506 linhas em 7 arquivos.

## Estrutura

```
enums/
├── mod.rs       — 10  LOC — re-exports
├── account.rs   — 112 LOC — AccountType, GROUP_TYPE_*
├── combat.rs    — 403 LOC — CombatType, DamageType, BlockType, ConditionType
├── creature.rs  — 328 LOC — CreatureType, Skull, Direction, RaceType, BestiaryRarity
├── item.rs      — 202 LOC — ItemFlags, SlotPosition, FluidColors, AttrTypes
├── network.rs   — 223 LOC — MessageType, SpeakType, GameState, opcode helpers
├── player.rs    — 228 LOC — PlayerFlags_t (41), FightMode, ChaseMode, SecureMode, SKILL_*
```

## Equivalencia C++

| Rust | C++ |
|------|-----|
| `combat.rs` | `creatures/combat/combat_definitions.hpp` |
| `creature.rs` | `creatures/creatures_definitions.hpp` |
| `item.rs` | `items/items_definitions.hpp` |
| `player.rs` | `creatures/players/player_definitions.hpp` |
| `network.rs` | `enums/protocolgame_definitions.hpp` |
| `account.rs` | `enums/account_type.hpp` + `account_group_type.hpp` |

## Status: 100%

881 enums Lua-registered. Todos os enums C++ relevantes mapeados:
PlayerFlags_t (41), GROUP_TYPE_* (7), SKILL_* 7-12, ZONE_*, FIGHTMODE_*, CONDITION_* (37), etc.

## Regras

1. **Valor numerico = valor C++** — nunca renumerar (rompe protocolo + Lua)
2. **Nome Lua** segue convencao C++ (ex: `PLAYERFLAG_CANNOTBEATTACKED`)
3. Novos enums devem ser registrados em `lua/environment.rs` para visibilidade nos scripts
