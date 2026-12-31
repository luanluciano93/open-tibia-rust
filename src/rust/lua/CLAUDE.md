# lua/ — VM Lua, Bindings e Event System

> **Parte do sistema de documentacao do projeto.** Ver tambem: `CLAUDE.md` (raiz) | `plan.md` (roadmap) | Atualizar este arquivo apos cada mudanca no modulo.

VM Lua (mlua), proxies UserData, eventos e bindings das classes do datapack. **41.972 LOC, 77 arquivos**. Tem os 1.390 metodos
do Crystal, menos `Condition:__gc`, que o Rust nao precisa; os que ainda nao fazem nada estao em `docs/CRYSTAL_PORT.md`.

## Estrutura

| Arquivo | LOC | Funcao |
|---------|----:|--------|
| `refs.rs` | 3.941 | Refs de Player, Creature, Monster, Npc e Tile: a maior parte dos metodos `:foo()` |
| `player_bindings.rs` | 1.333 | Metodos de Player registrados depois dos de `refs.rs` (valem sobre eles) |
| `carry_bindings.rs`, `bank_bindings.rs`, `task_board_bindings.rs` | 805 | Itens, dinheiro e peso; `Bank`; quadro de tarefas |
| `creature_bindings.rs` | 629 | Metodos de Creature, comuns a Player, Monster e Npc (`add_creature_base_methods`) |
| `monster_bindings.rs`, `monster_type_bindings.rs`, `npc_bindings.rs` | 1.155 | Metodos de Monster, MonsterType e Npc |
| `tile_ref.rs`, `held_items.rs` | 512 | Metodos de Tile; itens do deposito e do inbox |
| `constants.rs` | 908 | Constantes dos scripts. **Gerado** a partir de `lua_enums.cpp`: nao editar a mao |
| `environment.rs` | 1.859 | Cria a VM, registra as classes e carrega os scripts e `modules.xml` |
| `datapack.rs` | 52 | Ordem de carga do datapack, a de `CrystalServer::loadModules` |
| `reload.rs` | 75 | `Game.reload`: config, events, modules e raids; os outros tipos devolvem false |
| `event_dispatch.rs`, `event_index.rs`, `events.rs`, `events_xml.rs` | 2.371 | Chama os eventos; qual script atende um item ou tile; classes de `events.xml` |
| `creature_events.rs`, `combat_events.rs`, `monster_events.rs` | 1.048 | `onKill`, `onPrepareDeath`, `onAdvance`; quem ve ou muda um golpe; callbacks do MonsterType |
| `item_requests.rs`, `player_requests.rs` | 430 | Ler, escrever e girar um item; storages e relatos de erro, do client aos scripts |
| `runtime_bindings.rs`, `world_bridge.rs` | 590 | Ligacao com o `GameWorld` (`with_world`, `with_world_mut`) |
| `logger.rs`, `webhook.rs` | 356 | `logger` e `Spdlog`; mensagens para o Discord |
| `macros.rs` | 65 | `lua_nil_index_fallback!` e `lua_getters!` |
| `char_bazaar_tests.rs`, `creature_tests.rs` | 827 | Testes com os modulos do datapack e com criaturas em um mapa pequeno |

### `functions/` (45 arquivos)

Uma classe do datapack por arquivo.

| Arquivo | LOC | Funcao |
|---------|----:|--------|
| `functions/item_ref.rs` | 1.291 | O que um `Item` do Lua representa (chao, container, mochila, slot, depot, janela, solto): ler, mudar, mover, remover |
| `functions/item_methods.rs`, `functions/item_functions.rs`, `functions/item_container.rs` | 1.840 | Classes Item, Teleport e Container |
| `functions/itemtype_functions.rs` | 243 | ItemType |
| `functions/global_functions.rs` | 2.530 | Funcoes globais |
| `functions/game_functions.rs` | 1.401 | Game |
| `functions/player_functions.rs`, `functions/achievement_functions.rs`, `functions/progress_functions.rs`, `functions/title_functions.rs`, `functions/discovery_functions.rs`, `functions/bestiary_functions.rs` | 1.112 | Tabela da classe Player; conquistas; Roda; titulos e lealdade; metodos do 15.30; Bestiario |
| `functions/combat_functions.rs`, `functions/condition_lua_functions.rs` | 1.008 | Combat e Condition |
| `functions/spell_functions.rs`, `functions/weapon_functions.rs`, `functions/monsterspell_functions.rs` | 908 | Spell, Weapon e MonsterSpell |
| `functions/creature_functions.rs`, `functions/monster_functions.rs`, `functions/npc_functions.rs` | 2.404 | Creature, Monster e MonsterType, Npc e NpcType |
| `functions/position_functions.rs`, `functions/tile_functions.rs`, `functions/zone_functions.rs`, `functions/town_functions.rs` | 941 | Position (tabela com metatable), Tile, Zone, Town |
| `functions/house_functions.rs`, `functions/guild_functions.rs` | 2.690 | House; Guild e Party |
| `functions/action_functions.rs`, `functions/moveevent_functions.rs`, `functions/creatureevent_functions.rs`, `functions/globalevent_functions.rs`, `functions/talkaction_functions.rs` | 4.266 | Registro dos scripts de evento |
| `functions/loot_functions.rs`, `functions/charm_functions.rs`, `functions/imbuement_functions.rs`, `functions/mount_functions.rs`, `functions/vocation_functions.rs`, `functions/group_functions.rs` | 1.904 | Loot, Charm, Imbuement, Mount, Vocation e Group |
| `functions/db_functions.rs`, `functions/config_functions.rs` | 1.821 | `db` e resultados; `configManager` e `configKeys` |
| `functions/network_functions.rs`, `functions/modalwindow_functions.rs`, `functions/metrics_functions.rs` | 504 | NetworkMessage, ModalWindow e `metrics` |
| `functions/value.rs`, `functions/mod.rs` | 109 | Conversao de argumentos como no C++; registro das classes |

## Equivalencias C++

| Rust | C++ |
|------|-----|
| `refs.rs` | `lua/creature/` + per-class UserData proxies |
| `environment.rs` | `lua/scripts/luascript.cpp` + `lua_functions_loader.cpp` |
| `event_dispatch.rs` | `lua/creature/events.cpp` |
| `functions/global_functions.rs` | `global_functions.cpp` |
| `functions/<X>_functions.rs` | `lua/functions/<x>_functions.cpp` (nao 1:1, muita logica em `refs.rs`) |

## Patterns

### `__index` fallback (refs.rs)

UserData classes (`Player`, `Creature`, `Monster`, `Npc`, `Tile`) tem `__index` que **consulta primeiro `_G.<Class>`** antes de emitir warn. Scripts definem metodos como `Monster.setReward = function(self, e) ... end` na tabela global; o fallback acha esses metodos definidos em Lua sem cair em "not implemented".

```rust
methods.add_meta_method(LuaMetaMethod::Index, |lua, _this, key: String| {
    if let Ok(class_table) = lua.globals().get::<LuaTable>("Monster") {
        if let Ok(val) = class_table.raw_get::<LuaValue>(key.as_str()) {
            if !matches!(val, LuaNil) { return Ok(val); }
        }
    }
    tracing::warn!("Monster:{}() not implemented — returning nil", key);
    // fallback nil
});
```

**`Player` herda de Creature**: a busca segue `_G.Player` -> `_G.Creature` -> metodo nativo de Creature -> aviso. `Player.isPlayer`
e parecidos tem versao propria, porque os defaults de `data/libs/functions/creature.lua` devolvem `false`. Monster, Npc e Tile
continuam sem cascata.

### Defensive type-check overrides

Apos o datapack carregar, `main.rs` injeta:

```lua
function Player.isPlayer(self) return true end
function Player.isMonster(self) return false end
-- ... similar para Monster, Npc
```

Protege contra regressao se alguem re-adicionar Creature inheritance.

### Module system

`data/modules/modules.xml` + `onRecvbyte(player, msg, byte)` permite scripts handler opcodes C2S (GameStore, Quest Track, Hirelings, Cults).

- `environment.rs::load_modules()` parse XML, carrega scripts, registra handlers em `__registered_modules`
- `event_dispatch.rs::dispatch_module_recvbyte()` resolve handler + cooldown per-player/opcode
- `event_dispatch.rs::register_module_recvbyte` popula `MODULE_RECVBYTE_OPCODES: Mutex<Option<HashSet<u8>>>` consultado pela parse layer
- `parse.rs::ModuleRecvbyte` variant captura raw bytes para opcodes ambiguos (0xD3 SetOutfit vs hireling)
- `network_functions.rs::LuaNetworkMessage` wrapper read-only (getByte/getU16/getU32/getString/getDouble/getPosition)
- `network_functions.rs::OutputMessage::sendToPlayer` envia bytes via `WorldToPlayerMessage::RawMessage`

Opcodes registrados: GameStore (0xE8/0xE9/0xEF/0xFA-0xFE), Quest Track (0xD0), Cults (0x0F, sem dispatch ativo), Hirelings (0xD3: o modulo recebe primeiro; se nao ler nada, `game/outfit.rs` troca a roupa do jogador).

### Event callback names

`dispatch_event_callback` usa nomes camelCase com subject prefix (NAO `"onMonsterOnDropLoot"`):

- `monsterOnDropLoot`
- `playerOnRequestQuestLog` / `playerOnRequestQuestLine`
- `creatureOnTargetCombat`
- ... etc.

Nomes errados causam silently no-op em TODOS scripts (boosted loot, hazard, prey bonus, soul war taint, gem atelier, bounty talisman).

## Invariantes

1. **`refs.rs` e critico** — Player/Creature/Monster/NPC/Tile/Item/ItemType proxies. Mudancas aqui afetam TODOS scripts.
2. **API Lua segue o Crystal Server** — so mudar para igualar a ele (`docs/CRYSTAL_PORT.md`).
3. **`addEvent`** preserva userdata via Arc.
4. **Fallback warns sao normais** — rodar servidor + grep `not implemented` para encontrar gaps reais.
5. **Lua GC periodico** roda em `tick.rs` (10 min, dupla passagem). Nao chamar full GC em hot path.
6. **`registerEvent` por creature**: `__registered_events_by_creature[cid] = {name=true}`. Dispatchers filtram por `_name` com fallback legacy (eventos sem `_name` OU creatures sem registrations disparam todos).
7. **`Condition` do Lua** e a mesma do jogo: `setParameter` com chave desconhecida nao muda nada, porque o datapack passa constantes que nao existem. Bonus e dano por tempo sao aplicados por `game/condition_*.rs`.
8. **Lua errors NUNCA escondidos** — sempre logar com arquivo, linha, stack trace.
9. **Item carregado quase sempre tem id 0**: ache-o com `item_ref::held_by(tabela, jogador)`, nunca pelo id.
10. **Metodo de Player sem sistema por tras** (`addCustomOutfit`, `getDepotLocker`, `setMapShader`...) loga erro e devolve `false`; nunca finge sucesso.
11. **Metodo nativo vence o do datapack** de mesmo nome. Nao criar stub nativo para uma funcao que `data/libs` define.
12. **Eventos de criatura** (`death`, `kill`, `preparedeath`...) so disparam para quem chamou `registerEvent`; `login`, `logout` e `advance` valem para todos. Ver `creature_events.rs`.
13. **`TalkAction:groupType`** guarda sempre o numero do grupo; nome desconhecido e erro. `channel(id)` limita o comando a um canal.
14. **Handler Lua nunca roda dentro de `with_world_mut`**: o script nao consegue ler o mundo. Quem pode ser chamado dos dois lados consulta `world_bridge::scripts_can_run()`; `creature:addHealth` pergunta `onPrepareDeath` antes de pegar o mundo.
15. **Metodo de Creature** vai em `creature_bindings.rs`, nao repetido em cada ref: o que a ref registra depois esconde o da base.
16. **Position e uma tabela** (`x`, `y`, `z`, `stackpos`), nao userdata. Em Rust receba e devolva `Position`: as conversoes existem.
17. **Zonas de scripts** carregados antes do mapa esperam no estado do Lua; `zone_functions::apply_declared` as aplica.
18. **Evento disparado de dentro de `with_world_mut` nao enxerga o mundo** (guarda de reentrada): `creature:getName()` falha ali.
19. **`MoveEvent` de `equip`**: nivel, magic level, premium e vocacao vao para `items::item_script::register_equip`; o handler Lua so roda depois de vestir (nao ha chamada com `isCheck = true`).

## Defaults aceitos (nao causam bugs)

- `ShopModule`, `TravelModule`, `Topic`, `Pronouns`, `Hazard`, `Game.getEventCallbacks` — defaults intencionais; fluxo real esta em outro path.
- `debug` library — fallback seguro.
- `Monster.getStorageValue/setStorageValue` — monstros nao tem storage nativo.

## Regras

1. **Todos os scripts carregam sem erro de sintaxe** (data/ + data-global/) — load errors sempre logados com path completo.
2. **Adicionar binding novo**: preferir `refs.rs` se for metodo em UserData; `functions/<X>_functions.rs` se for class-level.
3. **Nao chamar tick thread sincrono do Lua** — usar `world_bridge.rs` helpers ou `addEvent`.
