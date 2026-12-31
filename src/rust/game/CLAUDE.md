# game/ — Motor Principal do Servidor

> **Parte do sistema de documentacao do projeto.** Ver tambem: `CLAUDE.md` (raiz) | `plan.md` (roadmap) | Atualizar este arquivo apos cada mudanca no modulo.

Hub central da logica de jogo. **61.306 LOC, 109 arquivos**. Todos os C2S packets que precisam de mutacao de estado mundial passam por aqui. `game.rs::GameWorld` e o owner do mundo (creatures, tiles, parties, guilds, decay, scheduler).

## Arquivos

Um sistema por arquivo. Quando a linha tem mais de um, o LOC e a soma.

### Mundo e tempo

| Arquivo | LOC | Funcao | Equivalente C++ |
|---------|----:|--------|-----------------|
| `game.rs` | 5.831 | `GameWorld`: estado do mundo e handlers dos pacotes | `game/game.cpp` |
| `tick.rs` | 1.086 | Tick de 50 ms: decay, condicoes, monstros, gravacao, GC do Lua | `game/scheduling/` |
| `scheduler.rs` | 727 | Eventos com hora marcada e `addEvent` | `game/scheduling/` |
| `spatial_index.rs` | 883 | Criaturas por chunk, para achar quem ve o que | `map/map.cpp` (spectators) |
| `world_clock.rs` | 228 | Hora e luz do mundo | `game/game.cpp` (`updateWorldTime`, `checkLight`) |
| `game_state.rs` | 274 | Estado do servidor, sinais do sistema, recorde de jogadores e o que a consulta de status responde | `game/game.cpp` (`setGameState`) |
| `events_scheduler.rs` | 536 | Eventos de `events.json`: taxas e scripts | `game/scheduling/events_scheduler.cpp` |
| `map_load.rs` | 150 | `Game.loadMap` com o servidor no ar | `map/map.cpp` + `io/iomap.cpp` |
| `raids.rs` | 491 | Raids de `raids.xml` | `lua/creature/raids.cpp` |
| `kv_store.rs` | 867 | Chave e valor persistente | `kv/` |
| `return_message.rs`, `chat_constants.rs` | 129 | Textos dos `RETURNVALUE_*`; canais e tipos de fala | `utils/tools.cpp` |

### O que o client ve

| Arquivo | LOC | Funcao | Equivalente C++ |
|---------|----:|--------|-----------------|
| `sight.rs`, `shown.rs` | 759 | Quem ve uma criatura chegar, andar e sair; o que ja foi mostrado, para mandar so o que mudou | `game/game.cpp` + `player.cpp` |
| `tile_changes.rs` | 173 | Avisos de item posto, trocado ou tirado de um tile | `items/tile.cpp` (`onAddTileItem`...) |
| `login_state.rs` | 138 | Os pacotes do login, na ordem do C++ | `protocolgame.cpp` (`sendAddCreature`) |

### Combate

| Arquivo | LOC | Funcao | Equivalente C++ |
|---------|----:|--------|-----------------|
| `hit.rs` | 2.419 | Um golpe, do valor sorteado ao dano: bloqueio, absorcao, critico, ganho de vida e mana, reflexo, charms | `game/game.cpp` (`combatChangeHealth`) + `combat.cpp` |
| `weapon_attack.rs` | 1.083 | Golpe com a arma: municao, cargas, quebra, cadeia | `items/weapons/weapons.cpp` |
| `cast.rs` | 1.130 | Um `Combat` no mapa: area, alvos, campos, cadeia | `creatures/combat/combat.cpp` |
| `spell_cast.rs`, `spell_registry.rs` | 1.687 | Requisitos e custo de magias e runas; registro feito pelos scripts | `creatures/combat/spells.cpp` |
| `use_target.rs` | 593 | Itens usados em algo: runas, pocoes, ferramentas | `game/game.cpp` (`playerUseItemEx`) |
| `combat_system.rs` | 192 | Quem ataca neste tick e a limpeza depois de uma morte | `creature.cpp` (`onThink`) |
| `combat_validation.rs` | 767 | Quem pode atacar quem, caveiras, zona de protecao | `combat.cpp` (`canDoCombat`) + `player.cpp` |
| `condition_system.rs`, `condition_attributes.rs`, `condition_blob.rs` | 2.111 | Condicoes: efeito, bonus e a coluna `players.conditions` | `creatures/combat/condition.cpp` |
| `magic_field.rs` | 156 | Campos no chao | `items/tile.cpp` + `combat.cpp` |
| `monk.rs`, `stance_system.rs`, `tier_triggers.rs` | 626 | Harmonia e virtudes; posturas; Momentum e Transcendence | `player.cpp` |
| `analyzers.rs` | 85 | Analisadores de dano do client | `protocolgame.cpp` |

### Monstros

| Arquivo | LOC | Funcao | Equivalente C++ |
|---------|----:|--------|-----------------|
| `monster_ai.rs` | 1.508 | Alvo, movimento, fuga, vozes, respawn | `creatures/monsters/monster.cpp` |
| `monster_attack.rs` | 342 | Ataques, defesas e invocacoes | `monster.cpp` |
| `monster_targets.rs`, `summons.rs` | 367 | Alvos e amigos; invocacoes que ficam para tras | `monster.cpp` |
| `monster_creation.rs`, `spawn_kinds.rs` | 246 | Criar monstros; qual nasce em cada ponto | `game.cpp` + `spawn_monster.cpp` |
| `monster_death.rs`, `death.rs` | 534 | Corpo e loot; quem ganha o que | `monster.cpp` + `creature.cpp` |
| `forge_monsters.rs`, `echo_warden.rs` | 622 | Influenced, fiendish e Echo Wardens | `game.cpp` + `monster.cpp` |
| `soul_seals.rs` | 101 | Lutas no soulpit pagas com soul seals | `player.cpp` |
| `creature_control.rs` | 630 | O que os scripts mandam a criatura fazer | `creatures/creature.cpp` |

### Jogador

| Arquivo | LOC | Funcao | Equivalente C++ |
|---------|----:|--------|-----------------|
| `session.rs`, `offline_players.rs` | 386 | Saida, ping, inatividade; personagens usados por scripts sem estar no jogo | `protocolgame.cpp` + `player.cpp` |
| `player_save.rs` | 372 | Gravacao: o jogador inteiro em uma transacao | `save_manager.cpp` + `iologindata_save_player.cpp` |
| `player_death.rs` | 374 | Morte: penalidade, itens perdidos, corpo | `player.cpp` (`death`) |
| `player_moves.rs`, `movement.rs`, `steps.rs` | 1.505 | Zona, montaria e alvo a cada passo; andar e mudar de andar; scripts dos tiles | `player.cpp` + `lua/creature/movement.cpp` |
| `walk.rs` | 174 | Caminhos que o client manda: fila de passos, parada e atraso | `creature.cpp` (`onWalk`) + `game.cpp` |
| `chat.rs`, `vip.rs` | 1.079 | Fala, canais e conversa privada; lista VIP | `creatures/interactions/chat.cpp` + `player_vip.cpp` |
| `cyclopedia.rs` | 273 | Paginas do personagem na Cyclopedia | `player_cyclopedia.cpp` |
| `push.rs` | 377 | Empurrar criaturas | `game.cpp` (`playerMoveCreature`) |
| `player_progress.rs`, `rates.rs` | 842 | Experiencia, skill, regeneracao e taxas | `player.cpp` + `vocation.cpp` |
| `equipment.rs`, `carrying.rs` | 675 | Vestir e tirar; mudancas no que o jogador carrega, com os avisos ao client | `player.cpp` + `movement.cpp` |
| `outfit.rs`, `look.rs` | 762 | Roupas e montarias; olhar e inspecionar | `game.cpp` + `protocolgame.cpp` |
| `bestiary.rs`, `bosstiary.rs` | 1.083 | Bestiario, rastreador e charms; chefes | `io/iobestiary.cpp` + `io_bosstiary.cpp` |
| `prey.rs`, `task_board.rs` | 1.318 | Prey; quadro de tarefas (bounty, semanais e loja) | `io/ioprey.cpp`, `iobountytasks.cpp`, `ioweeklytasks.cpp` |
| `wheel_atelier.rs`, `weapon_proficiency.rs` | 737 | Pacotes da Roda do Destino e da proficiencia | `protocolgame.cpp` |
| `daily_reward.rs`, `rewards.rs` | 1.458 | Recompensa diaria e descanso; bau de recompensa | `daily_reward/` + `items/containers/rewards/` |
| `highscores.rs`, `discovery.rs` | 424 | Janela de highscores; doacoes do mapa da Cyclopedia | `game.cpp` |

### Itens e economia

| Arquivo | LOC | Funcao | Equivalente C++ |
|---------|----:|--------|-----------------|
| `item_system.rs` | 3.708 | Inventario, containers, usar e mover itens | `game/game.cpp` + `items/` |
| `container_windows.rs`, `ground_containers.rs` | 1.211 | Janelas com paginas; containers no chao | `protocolgame.cpp` + `game.cpp` |
| `item_move.rs` | 358 | Arrastar itens: espera, distancia, eventos e regras do tile | `game.cpp` (`playerMoveItem`) |
| `browse_field.rs` | 111 | Janela com o que ha em um tile | `game.cpp` (`playerBrowseField`) |
| `depot_search.rs` | 774 | Busca no depot, no inbox e no stash; as posicoes dos itens achados | `player.cpp` (`requestDepotItems`...) |
| `floor_takers.rs` | 354 | O que cai no teleporte, na lixeira, na agua ou no correio | `items/tile.cpp` + `trashholder.cpp`, `mailbox.cpp` |
| `store_items.rs`, `wrapping.rs` | 616 | Itens da loja e com dono; embrulhar moveis | `game/game.cpp` |
| `decay_system.rs` | 1.439 | Itens que se transformam com o tempo | `items/decay/` |
| `imbuing.rs`, `imbuement_system.rs` | 2.017 | Janela de encantamento, pergaminhos, rastreador e gasto; registro do XML | `creatures/players/imbuements/` |
| `quick_loot.rs`, `stash.rs` | 1.326 | Quick loot e auto loot; stash | `game/game.cpp` + `player.cpp` |
| `trade.rs`, `npc_shop.rs`, `market.rs`, `web_orders.rs` | 2.555 | Troca; lojas de NPC; mercado; pedidos do site | `game.cpp` + `io/iomarket.cpp` |
| `forge.rs` | 519 | Forja: fusao, transferencia, conversao, historico | `player.cpp` + `game.cpp` |
| `coins.rs`, `item_prices.rs` | 234 | Moedas da conta; quanto vale cada item | `account.cpp` + `game.cpp` |

### NPCs, casas e grupos

| Arquivo | LOC | Funcao | Equivalente C++ |
|---------|----:|--------|-----------------|
| `npc_events.rs`, `npc_walk.rs` | 630 | O que acontece perto do NPC e chega ao script dele; criar NPCs e o passeio deles | `creatures/npcs/npc.cpp` |
| `house_system.rs`, `house_ownership.rs`, `house_auction.rs` | 2.711 | Portas e listas; dono, aluguel e gravacao; leilao | `map/house/house.cpp` + `game.cpp` |
| `beds.rs`, `special_tiles.rs` | 581 | Camas e treino offline; tiles so para premium | `items/bed.cpp` + `items/tile.cpp` |
| `guild_system.rs`, `guild_management.rs` | 1.176 | Guildas em memoria; `Game.*Guild*` | `io/ioguild.cpp` + `game.cpp` |
| `party.rs`, `party_list.rs`, `party_share.rs`, `party_analyzer.rs` | 960 | Convites e lideranca; vida dos companheiros; experiencia dividida; analisador | `grouping/party.cpp` |
| `socials.rs`, `team_finder.rs` | 598 | Amigos, bloqueios e perfil; busca de equipe | `protocolgame_socials.cpp` + `team_finder.hpp` |

## Fluxo C2S

```
parse.rs (server/) -> PlayerToWorldMessage -> game_loop.rs dispatcher
  -> GameWorld::handle_world_message  (game.rs)
  -> sub-system (combat_system / item_system / spell_registry / ...)
  -> Option<OutputMessage> resposta
  -> broadcast_* helpers para spectators
```

## Invariantes

1. **`game.rs` e o hub central**. Todos C2S de mutacao passam por `handle_world_message`. `game.rs` so recebe e encaminha: a regra vai no arquivo do sistema, e so um sistema novo ganha arquivo novo.
2. **`PlayerToWorldMessage` -> `Option<OutputMessage>`** e o contrato. Side effects via `broadcast_*` ou `send_*` helpers; nunca tocar conexoes diretamente.
3. **DB access**: usar `Self::db_context()` para pool + tokio handle. Autosave usa `tokio::spawn` fire-and-forget (NAO bloquear o tick thread).
4. **`combat_active: HashSet`** (em `GameWorld`) diz quem precisa ser visto no tick de combate. Qualquer remocao de criatura sem atualizar o set vaza CPU.
5. **`Creature::on_target_disappeared`** e o unico lugar para limpar `attack_target` / `follow_target` apos morte. Nao duplicar.
6. **Todo dano e toda cura passam por `hit.rs`**. Alvos do mesmo golpe dividem o ganho de vida e mana (`Hit::affected`, C++ `calculateLeechAmount`).
7. **Teleport**: snapshot da creature via `.cloned()` antes de chamar `send_creature_appears_in_range_to`. Doc-comment em `teleport_player` localiza a invariante.
8. **Market/Bank overflow**: `price * amount` sempre via `checked_mul` em u128 com bound `<= u64::MAX`. Re-le balance sincrono antes de debitar; aborta sem mutar em saldo insuficiente. Pre-flight count em sell path antes de qualquer remocao/fee.
9. **Floor change**: `check_floor_change` usa i32 intermediates + bounds uniformes; destination clamp final detecta wrap negativo e retorna `None`.
10. **Slots**: validacao `(1..=10)` (CONST_SLOT_FIRST..=CONST_SLOT_LAST). Nao confiar em "slot 0".
11. **Janelas sao copias** do que mostram, e o Crystal usa ponteiros. A janela abre no numero que o client escolhe. Se o
    client fecha ou troca uma janela com outra aberta dentro, a de fora continua escondida (`cid` a partir de 16), senao a
    de dentro viraria uma copia solta e duplicaria itens. Duas janelas do mesmo container sao gemeas: a de menor numero
    vale, e cada uma tem a sua pagina: `index_of_slot` e da janela que o client citou. Para tirar ou por janela, so
    `close_window`, `place_window` e `lose_window` (o container sumiu: fecha tambem o que esta aberto dentro).
12. **Spell cooldown wheel bonus**: `raw_cd.saturating_sub(bonus).max(raw_cd / 2)` — defeats underflow se bonus > raw.
13. **Module dispatch (Lua)**: 0xD3 e 0x76 routing entre SetOutfit (typed) e ModuleRecvbyte e gated por `lua::event_dispatch::is_module_recvbyte_registered(opcode)`. Em 0xD3 o modulo de hireling recebe primeiro e, se nao ler nada, `outfit::receive` aplica a troca normal (C++ `parseSetOutfit`).
14. **Encantamentos** de um item: `Item::active_imbuements()`; do personagem: `Player::worn_imbuements()`. Nome com tier em `Imbuement::full_name()`. Item nao muda de lugar com a janela aberta (`Player::imbuing`).
15. **Orphan monster idle-despawn (commit `3ef567ef`, 16/05)**: `tick.rs` agora limpa monstros orfaos apos timeout para evitar acumulacao ilimitada sob carga.
16. **SIGABRT em handler Lua (commit `e96851a2`, 14/05)**: SEMPRE snapshot de `pairs()` em tabela Lua antes de invocar handler — handler pode mutar a tabela durante iteracao.

17. **Respawn**: so volta o monstro com `from_spawn` e sem dono. O que script ou raid cria nasce com `from_spawn = false`.
18. **Conteudo de tile**: quem muda os itens de um tile chama `ground_containers::refresh_windows`. O corpo fica em `world.items` enquanto os callbacks de loot rodam, e so depois vai para o tile.

19. **Item carregado tem id 0** ate algo precisar dele (troca, encantamento): use `world.next_item_id()`. Ache o item pelo caminho (`Player::held_path`), nao pelo id.
20. **Quem muda o que o jogador carrega** usa `GameWorld::change_carried`: ela atualiza janelas, inventario, peso e dinheiro.
21. **`Player::collect` e `Player::place`** mexem no inventario sem olhar as janelas: chame dentro de `change_held`, senao a
    janela aberta apaga o que entrou.

22. **`with_conditions`** diz quais criaturas tem condicoes: quem poe uma condicao passa por `condition_system::start`.
23. **O que um script causa e precisa de outro script** (dano de uma condicao, item vestido, zona) vai para
    `world.late_scripts`: dentro de `with_world_mut` nenhum script alcanca o mundo.
24. **Mensagens com jogador ou criatura inteiros** (`StatsUpdate`, `SkillsUpdate`, `CreatureAppear`) levam `Box`. Para
    mostrar uma criatura, `Creature::to_show()`: sem condicoes e sem o que nenhum pacote usa.

## Dependencias entre os arquivos

- Magia, arma, runa e monstro montam um `Hit` ou um `cast` e entregam a `hit.rs`/`cast.rs`. Nenhum outro arquivo tira vida.
- `spell_cast.rs` confere e cobra; `cast.rs` aplica no mapa; `condition_system.rs` cuida do que dura.
- `tick.rs` orquestra: decay, condicoes, monstros, gravacao periodica e GC do Lua (10 min).
- Regra que so depende do jogador fica em `creatures/player/`; o que precisa do mundo ou do client fica aqui.

## Regras

1. **Padroes de comunicacao**: `PlayerToWorldMessage` (C2S->game) -> `Option<OutputMessage>` (resposta sincrona). Side effects async via tokio::spawn.
2. **Nao espalhar logica entre arquivos** — preferir um sub-sistema bem escopado a um arquivo extra.
3. **Broadcasts**: `self.broadcast_*` para spectators; `self.send_to_player_id` para targeted. Nunca iterar todos creatures O(N) em hot path — usar `spatial_index` ou `combat_active`.
4. **Snapshot pattern**: clonar dados ANTES de operacoes que podem invalidar refs (decay, item move, combat death).
