# game/ — Motor Principal do Servidor

> **Parte do sistema de documentacao do projeto.** Ver tambem: `CLAUDE.md` (raiz) | `plan.md` (roadmap) | Atualizar este arquivo apos cada mudanca no modulo.

Hub central da logica de jogo. **50.748 LOC, 24 arquivos**. Todos os C2S packets que precisam de mutacao de estado mundial passam por aqui. `game.rs::GameWorld` e o owner do mundo (creatures, tiles, parties, guilds, decay, scheduler).

## Arquivos

| Arquivo | LOC | Funcao | Equivalente C++ |
|---------|----:|--------|-----------------|
| `game.rs` | 15.992 | `GameWorld`: state central + handlers C2S; `PlayerToWorldMessage` consumer | `game/game.cpp` |
| `combat_system.rs` | 5.267 | Calculo de dano, PvP, leech, crit, charm procs, prey, AoE | `creatures/combat/combat.cpp` |
| `item_system.rs` | 4.316 | Use, equip, food, runes, containers, mailbox, quick loot | `items/item.cpp` + `items/functions/` |
| `market.rs` | 667 | Market: ofertas, historico, inbox, limites | `io/iomarket.cpp` + `game/game.cpp` |
| `stash.rs` | 295 | Stash: guardar, retirar, reenviar as janelas do inventario | `game/game.cpp` + `player.cpp` |
| `socials.rs` | 557 | Janela social: amigos, convites, bloqueios, perfil, distintivos | `protocolgame_socials.cpp` |
| `world_clock.rs` | 221 | Hora e luz do mundo | `game/game.cpp` (`updateWorldTime`, `checkLight`) |
| `spell_registry.rs` | 3.625 | 816 spells, cooldowns, group exhaustion | `creatures/combat/spells.cpp` |
| `advanced_systems.rs` | 2.654 | Cyclopedia, bestiary, bosstiary, task hunting | `io/iobestiary.cpp` + `io_bosstiary` + `iocyclopedia` |
| `house_system.rs` | 2.324 | Houses: load, doors, access lists, rent, beds, transfer, store | `map/house/house.cpp` |
| `npc_system.rs` | 1.987 | NPC dialogue dispatch, shop, travel, blessings, walkback | `creatures/npcs/npc.cpp` |
| `condition_system.rs` | 1.752 | 37 tipos de condition, DOT, speed, soul regen | `creatures/combat/condition.cpp` |
| `tick.rs` | 1.580 | Tick loop 50ms: decay, conditions, monster think, save bursts, orphan despawn | `game/scheduling/` |
| `monster_ai.rs` | 1.478 | IA: target, spells, pathfinding, voices, summons | `creatures/monsters/monster.cpp` |
| `decay_system.rs` | 1.389 | 4-bucket decay, transform, timer | `items/decay/` |
| `imbuement_system.rs` | 1.347 | Imbuement registry + combat integration | `creatures/players/imbuements/` |
| `combat_validation.rs` | 1.154 | PvP rules, skull, party, guild, secure mode, PZ bypass | (em combat.cpp) |
| `kv_store.rs` | 1.055 | Key-value persistente para Lua scripts | `kv/` |
| `guild_system.rs` | 954 | Guild CRUD, members, ranks, MOTD, war | `io/ioguild.cpp` |
| `spatial_index.rs` | 883 | Grid 16x16 para spectators (ver `combat_active`) | `map/map.cpp` spectators |
| `combat_formulas.rs` | 789 | Formulas attack/defense por vocacao | (em player.cpp) |
| `scheduler.rs` | 727 | Event scheduler, addEvent callbacks, `catch_unwind` em callbacks | `game/scheduling/` |
| `movement.rs` | 681 | Walk, teleport, floor change | `game/movement/` |
| `bank_system.rs` | 576 | Deposit, withdraw, transfer, gold_to_inventory | `game/bank/` |
| `chat_constants.rs` | 71 | Channel IDs + TalkType const block | `creatures/interactions/chat.hpp` |
| `condition.rs` | 62 | Condition struct base helper | (em condition.hpp) |
| `team_finder.rs` | 52 | Team finder (struct completo) | `team_finder` |
| `mod.rs` | 33 | re-exports | — |

## Fluxo C2S

```
parse.rs (server/) -> PlayerToWorldMessage -> game_loop.rs dispatcher
  -> GameWorld::handle_world_message  (game.rs)
  -> sub-system (combat_system / item_system / spell_registry / ...)
  -> Option<OutputMessage> resposta
  -> broadcast_* helpers para spectators
```

## Invariantes

1. **`game.rs` e o hub central**. Todos C2S de mutacao passam por `handle_world_message`. NAO criar arquivo novo sem necessidade — adicionar ao sistema existente.
2. **`PlayerToWorldMessage` -> `Option<OutputMessage>`** e o contrato. Side effects via `broadcast_*` ou `send_*` helpers; nunca tocar conexoes diretamente.
3. **DB access**: usar `Self::db_context()` para pool + tokio handle. Autosave usa `tokio::spawn` fire-and-forget (NAO bloquear o tick thread).
4. **`combat_active: HashSet`** em `combat_system` e o spatial culling de combate. `handle_death` deve manter o set sincronizado — qualquer remocao de creature sem atualizar o set vaza CPU.
5. **`Creature::on_target_disappeared`** e o unico lugar para limpar `attack_target` / `follow_target` apos morte. Nao duplicar.
6. **AoE leech**: `AoeAffectedGuard` (thread-local, RAII) e instalado em `execute_monster_spell` antes do loop sobre `affected`. Leech formula em `handle_attack` le `current_affected_targets()` — espelha C++ `Game::calculateLeechAmount`.
7. **Teleport**: snapshot da creature via `.cloned()` antes de chamar `send_creature_appears_in_range_to`. Doc-comment em `teleport_player` localiza a invariante.
8. **Market/Bank overflow**: `price * amount` sempre via `checked_mul` em u128 com bound `<= u64::MAX`. Re-le balance sincrono antes de debitar; aborta sem mutar em saldo insuficiente. Pre-flight count em sell path antes de qualquer remocao/fee.
9. **Floor change**: `check_floor_change` usa i32 intermediates + bounds uniformes; destination clamp final detecta wrap negativo e retorna `None`.
10. **Slots**: validacao `(1..=10)` (CONST_SLOT_FIRST..=CONST_SLOT_LAST). Nao confiar em "slot 0".
11. **Browse field cid**: counter sequencial `next_browse_cid: u8` (1..=255 com wrap, 0 reservado). Nao usar hash do position.
12. **Spell cooldown wheel bonus**: `raw_cd.saturating_sub(bonus).max(raw_cd / 2)` — defeats underflow se bonus > raw.
13. **Module dispatch (Lua)**: 0xD3 routing entre SetOutfit (typed) e ModuleRecvbyte e gated por `lua::event_dispatch::is_module_recvbyte_registered(opcode)`.
14. **Imbuement display**: tier prefix (`Basic/Intricate/Powerful`) + name. Lookup via `get_imbuement_definition(id)`. Icon vem do `Imbuement::icon` campo.
15. **Orphan monster idle-despawn (commit `3ef567ef`, 16/05)**: `tick.rs` agora limpa monstros orfaos apos timeout para evitar acumulacao ilimitada sob carga.
16. **SIGABRT em handler Lua (commit `e96851a2`, 14/05)**: SEMPRE snapshot de `pairs()` em tabela Lua antes de invocar handler — handler pode mutar a tabela durante iteracao.

## Submodule structure

- `combat_system.rs` e `condition_system.rs` sao independentes mas se comunicam via `Condition::params` (`SoulRegen`, DOT). Nao mover params para `condition.rs`.
- `spell_registry.rs` e `combat_system.rs` compartilham `CombatDamage` (definido em `crate::combat`).
- `item_system.rs` consume `decay_system.rs` (`decay_idx` snapshot before remove — race com move concurrent).
- `tick.rs` orquestra: decay buckets, condition processing, monster think, save bursts, Lua GC periodico (10 min).

## Regras

1. **Padroes de comunicacao**: `PlayerToWorldMessage` (C2S->game) -> `Option<OutputMessage>` (resposta sincrona). Side effects async via tokio::spawn.
2. **Nao espalhar logica entre arquivos** — preferir um sub-sistema bem escopado a um arquivo extra.
3. **Broadcasts**: `self.broadcast_*` para spectators; `self.send_to_player_id` para targeted. Nunca iterar todos creatures O(N) em hot path — usar `spatial_index` ou `combat_active`.
4. **Snapshot pattern**: clonar dados ANTES de operacoes que podem invalidar refs (decay, item move, combat death).
