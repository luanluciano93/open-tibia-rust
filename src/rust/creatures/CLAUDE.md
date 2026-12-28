# creatures/ — Player, Monster, NPC

> **Parte do sistema de documentacao do projeto.** Ver tambem: `CLAUDE.md` (raiz) | `plan.md` (roadmap) | Atualizar este arquivo apos cada mudanca no modulo.

Structs e logica por criatura. **20.615 LOC, 39 arquivos**.

## Estrutura

| Arquivo | LOC | Funcao | Equivalente C++ |
|---------|----:|--------|-----------------|
| `creature.rs` | 1.864 | Base: id, nome, posicao, vida, roupa, condicoes, velocidade | `creatures/creature.cpp` |
| `monster/monster.rs`, `monster/spell.rs` | 2.498 | Monstro e `MonsterType`; magias dos monstros | `monster.cpp` + `monsters.cpp` |
| `npc/npc.rs` | 260 | NPC e `NpcType` | `npc.cpp` + `npcs.cpp` |
| `player/player.rs` | 2.637 | Struct `Player` | `player.cpp` |
| `player/stats.rs`, `player/combat_state.rs` | 1.014 | O que equipamento, Roda e perks somam; estado de luta que nao e gravado | `player.cpp` |
| `player/carried.rs`, `player/held_item.rs`, `player/carry_add.rs` | 1.114 | Contagens e dinheiro; um item pelo caminho; guardar um item onde couber | `player.cpp` (`queryAdd`, `queryDestination`) |
| `player/equip_rules.rs`, `player/hotkey_equip.rs` | 551 | Quem veste o que e onde; equipar pela barra de acoes | `player.cpp` + `movement.cpp` + `game.cpp` |
| `player/regeneration.rs` | 81 | Regeneracao por vocacao e comida | `vocation.cpp` + `player.cpp` |
| `player/groups.rs` | 219 | Grupos de `groups.xml` e suas flags | `grouping/groups.cpp` |
| `player/stance.rs` | 320 | Posturas e virtudes | `player.cpp` |
| `player/progress.rs`, `player/bestiary.rs` | 996 | Lealdade, titulos e distintivos; Bestiario, Bosstiario e charms | `player.hpp` + `io/iobestiary.cpp` |
| `player/prey.rs`, `player/forge.rs` | 967 | Slots de prey; regras da forja | `io/ioprey.cpp` + `player.cpp` |
| `player/exiva.rs` | 354 | Painel de restricoes (0xCA) e "Find Person" | `protocolgame.cpp` + `spells.cpp` |
| `player/party.rs`, `player/guild.rs` | 387 | Party e guilda do jogador | `grouping/` |
| `player/wheel.rs`, `player/wheel_points.rs`, `player/wheel_gems.rs`, `player/wheel_bonus.rs` | 4.639 | Roda do Destino: dados, pontos, gemas e bonus | `player_wheel.cpp` + `wheel_gems.cpp` + `io_wheel.cpp` |
| `player/systems/task_board.rs` | 601 | Bounty, talisma, tarefas semanais e loja | `iobountytasks.cpp` + `ioweeklytasks.cpp` |
| `player/systems/weapon_proficiency.rs`, `player/systems/proficiency_shape.rs`, `player/systems/weapon_perks.rs` | 1.308 | Arvores, perks moldados e a soma que o combate le | `creatures/players/proficiencies/` |
| `player/systems/titles.rs`, `player/systems/badges.rs`, `player/systems/animus_mastery.rs` | 641 | Titulos, distintivos e soul cores | `player_title.cpp`, `player_badge.cpp`, `animus_mastery.cpp` |
| `player/systems/attached_effects.rs` | 97 | Asas, auras e efeitos do OTC | `player_attached_effects.cpp` |

## Invariantes

1. **Creature e a base** — id, name, position, health, outfit, conditions vivem aqui. Player/Monster/NPC sao supersets.
2. **MonsterType** vem dos scripts do datapack. Mudar um (`change_monster_type`) vale para os monstros ja criados.
3. **Condicoes** ficam em `Creature::conditions`, mas quem as aplica e tira e `game/condition_system.rs`.
4. **Stale targets**: a morte em `game/` chama `Creature::on_target_disappeared` — nunca duplicar a logica de limpar `attack_target`/`follow_target` em outros sites.
5. **Graus da Roda** ficam no KV do jogador, como no Crystal. O formato antigo, dentro de `player_wheeldata.slot` com o marcador `0xFE`, so e lido.
6. **Combat NAO mora aqui** — `game/hit.rs`, `game/cast.rs` e `game/condition_system.rs` sao a fonte de verdade. Este modulo expoe estado por-criatura; a maquinaria de eventos vive em `game/`.
7. **Skill, armadura e bonus** saem de `player/stats.rs` (`total_skill`...). Nao somar equipamento em outro lugar.
8. **Player snapshot durante teleport**: clonar antes de chamar helpers que precisam de spectators. Ver comentario doc em `game/game.rs::teleport_player`.

## Lua surface

Bindings vivem em `lua/refs.rs` + `lua/functions/{player,creature,monster,npc}_functions.rs`. Este modulo expoe os campos diretos; binding logic (read/write Lua values, defensive overrides) NAO vai aqui.

## Regras

1. **Player struct e o maior cliente** — inventory, depot, storage, conditions, skills, outfit, quest, stash. Adicionar campo aqui afeta serializacao DB (ver `database/queries.rs`).
2. **Nao duplicar logica de combate** — ela esta em `game/`.
3. **Nada de banco aqui**: `database/progress.rs`, `database/task_board.rs` e `game/player_save.rs` leem e gravam estes structs.
