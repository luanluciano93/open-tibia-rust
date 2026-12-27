# combat/ — Structs de Combate

> **Parte do sistema de documentacao do projeto.** Ver tambem: `CLAUDE.md` (raiz) | `plan.md` (roadmap) | Atualizar este arquivo apos cada mudanca no modulo.

Definicoes e structs para o sistema de combate. 985 linhas em 3 arquivos.
A logica de runtime (apply damage, ticks, area resolution) vive em `game/combat_system.rs`.

## Estrutura

```
combat/
├── mod.rs        — 192 LOC — re-exports + tipos compartilhados
├── combat.rs     — 462 LOC — CombatDamage, CombatParams, CombatArea, formulas
├── condition.rs  — 331 LOC — Condition struct + setParameter mapping (Lua)
```

## Equivalencia C++

| Rust | C++ |
|------|-----|
| `combat.rs` | `creatures/combat/combat.cpp` (structs/params) |
| `condition.rs` | `creatures/combat/condition.cpp` + ConditionDamage/Soul/Outfit |
| (runtime) `game/combat_system.rs` | `creatures/combat/combat.cpp` (apply/tick) |

## Campos da `Condition` (combat/condition.rs)

A struct `Condition` carrega TODO o estado per-instance de uma condition Lua-built
(legado Canary `ConditionDamage`/`ConditionSoul`/etc.). Campos essenciais:

| Campo | Origem C++ | Funcao |
|-------|------------|--------|
| `periodic_damage` / `periodic_ticks` | `ConditionDamage::periodDamage`/`tickInterval` | DOT/regen per-tick |
| `damage_rounds` | `ConditionDamage::damageList` | Pre-computed N-rounds chain |
| `outfit_look_type` / `outfit_look_type_ex` | `ConditionOutfit::outfit` | Polymorph |
| `soul_gain` / `soul_ticks` / `internal_soul_ticks` | `ConditionSoul::soulGain/soulTicks/internalSoulTicks` | Soul regen |
| `min_damage` / `max_damage` / `start_damage` | `ConditionDamage::minDamage/maxDamage/startDamage` | DOT bounds |
| `sub_id` | `Condition::subId` | Disambiguator p/ stacking de mesma type |

**Mapeamento Lua `setParameter` (creatures_definitions.hpp):**
- 12=SOULGAIN -> `soul_gain`
- 13=SOULTICKS -> `soul_ticks`
- 14=MINVALUE -> `min_damage` (clamp `abs`)
- 15=MAXVALUE -> `max_damage` (clamp `abs`)
- 16=STARTVALUE -> `start_damage` (clamp `abs`)
- 45=SUBID -> `sub_id`

`to_runtime_condition()` carrega `sub_id` e `min_value` para o `condition_system::Condition`
e emite `ConditionParams::SoulRegen { soul_gain, soul_ticks }` quando aplicavel.

## Status: 100%

Formulas estaveis. Sem gaps abertos.

## Regras

1. **Structs aqui, logica em `game/combat_system.rs`** — nao duplicar
2. **CombatArea** define area de efeito (beam, cross, ring, etc.)
3. **CombatDamage** define tipo, min, max, element
