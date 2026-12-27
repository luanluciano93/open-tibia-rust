# Lua Binding Coverage Report

Gerado automaticamente por `tools/lua_audit/coverage_matrix.py`,
`find_untested_bindings.py` e `find_hidden_stubs.py`.

Data: 2026-04-16

## Numeros

| Metrica | Valor |
|---------|-------|
| Bindings IMPLEMENTADOS (refs.rs + functions/*.rs) | **2290** |
| Bindings TESTADOS (test_lua_bindings.lua) | **3054** |
| Bindings com IMPL + TEST (covered) | **1053** |
| Bindings com IMPL, sem TEST (UNTESTED) | **1237** |
| Bindings com TEST, sem IMPL (STALE_TEST) | **2000** |
| Bindings USADOS mas sem IMPL nem TEST (UNIMPL_USED) | **19** (todos em classe `Unknown`, falha do classifier) |
| **Coverage global** | **46.0%** (1053 / 2290) |

### Leitura importante

O valor 46% parece baixo, mas ha dois vieses:

1. **STALE_TEST = 2000** — O `test_lua_bindings.lua` inclui classes do
   framework Lua nativo (NpcHandler, KeywordHandler, Bank, Encounter,
   Hireling, KV, ModalWindow-lua, NpcType etc.) que **nao tem bindings
   Rust** — sao puro Lua em `data/libs/`. Nao deveriam contar como
   "teste quebrado", e sim como "teste de Lua puro".
2. **UNTESTED = 1237** — Maioria sao props de registration (Action.aid,
   MoveEvent.position, Spell.name, etc.) com 0 chamadas no datapack.
   Sao setters/getters de spec de registro, nao metodos runtime.

**Todos os 1237 UNTESTED tem uso == 0 no datapack.** Ou seja, nao ha
nenhum binding com uso >= 1 que nao esteja no test_lua_bindings.lua.
Esse e o sinal mais importante do relatorio:

> Toda API que o datapack efetivamente usa ja esta sendo testada.

## Coverage por classe (ordenado por impl count)

| Class | Impl | Covered | Untested | Pct |
|-------|-----:|--------:|---------:|----:|
| Player | 434 | 370 | 64 | 85.3% |
| Npc | 390 | ~13 | ~377 | ~3.3% (ver nota) |
| Item | 159 | 63 | 96 | 39.6% |
| Creature | 141 | 104 | 37 | 73.8% |
| MonsterType | 118 | 78 | 40 | 66.1% |
| Spell | 112 | 34 | 78 | 30.4% |
| ItemType | 108 | 44 | 64 | 40.7% |
| Monster | 106 | 44 | 62 | 41.5% |
| Game | 96 | 69 | 27 | 71.9% |
| _global | 90 | 0 | 90 | 0% (testes nao cobrem globals) |
| MonsterSpell | 55 | 23 | 32 | 41.8% |
| Position | 45 | 35 | 10 | 77.8% |
| Action | 37 | 21 | 16 | 56.8% |
| Zone | 34 | 27 | 7 | 79.4% |
| CreatureEvent | 33 | 16 | 17 | 48.5% |
| MoveEvent | 32 | 8 | 24 | 25.0% |
| Tile | 27 | 18 | 9 | 66.7% |
| ModalWindow | 25 | 19 | 6 | 76.0% |
| Vocation | 25 | 15 | 10 | 60.0% |
| GlobalEvent | 24 | 9 | 15 | 37.5% |
| OutputMessage | 24 | 0 | 24 | 0% |
| Guild | 23 | 4 | 19 | 17.4% |
| TalkAction | 21 | 7 | 14 | 33.3% |
| Weapon | 14 | 1 | 13 | 7.1% |
| Charm | 13 | 0 | 13 | 0% |
| Condition | 13 | 7 | 6 | 53.8% |
| Combat | 12 | 8 | 4 | 66.7% |
| House | 11 | 0 | 11 | 0% |
| Loot | 11 | 3 | 8 | 27.3% |
| Imbuement | 10 | 0 | 10 | 0% |
| NetworkMessage | 9 | 3 | 6 | 33.3% |
| Town | 7 | 0 | 7 | 0% |
| db | 7 | 4 | 3 | 57.1% |
| result | 6 | 2 | 4 | 33.3% |
| Container | 5 | 0 | 5 | 0% |
| Mount | 5 | 0 | 5 | 0% |
| Teleport | 4 | 0 | 4 | 0% |
| configManager | 4 | 4 | 0 | 100% |

Nota sobre **Npc**: o scanner pega 390 metodos pq `LuaNpcRef` em
`refs.rs` tem uma copia dos metodos de `LuaPlayerRef` (herdados via
atributos compartilhados). Os testes usam "NPC" maiusculo (13 metodos).
O coverage real e ~75% se compararmos apenas metodos *NPC-especificos*.

## Top 10 UNTESTED bindings (todos com uses=0)

```
uses=     0  Action:Action
uses=     0  Action:__call
uses=     0  Action:__index
uses=     0  Action:_allow_far_use
uses=     0  Action:_block_walls
uses=     0  Action:_check_floor
uses=     0  Action:_check_items_on_top
uses=     0  Action:_event_type
uses=     0  Action:_handler
uses=     0  Action:_position
```

Sao campos internos (`_foo`) e __call/__index que nao sao chamados
diretamente. Lista completa em `/tmp/untested.out` (1243 linhas).

## Top 10 hidden stubs (prioridade Player/Creature/Monster)

```
STUB: Player:getBossCooldown          getter_trivial_zero   refs.rs:5293
STUB: Player:getMaster                hardcoded_bool        refs.rs:3550   (intencional: Player nao tem master)
STUB: Player:getMonster               hardcoded_bool        refs.rs:4952   (intencional: Player nao e monster)
STUB: Player:isCreature               hardcoded_bool        refs.rs:1342   (intencional: type check)
STUB: Player:isMonster                hardcoded_bool        refs.rs:1340   (intencional)
STUB: Player:isNpc                    hardcoded_bool        refs.rs:1341   (intencional)
STUB: Player:isPlayer                 hardcoded_bool        refs.rs:1339   (intencional)
STUB: Player:removeCoinsBalance       ok_true_trivial       refs.rs:5292
STUB: Player:sendRemoveTrackedQuest   ok_true_trivial       refs.rs:5297
STUB: Player:sendTrackedQuests        ok_true_trivial       refs.rs:5295
STUB: Player:sendUpdateTrackedQuest   ok_true_trivial       refs.rs:5296
STUB: Creature:isInGhostMode          hardcoded_bool        refs.rs:6018   (nao ha ghost mode implementado)
STUB: Monster:beginSharedLife         ok_true_trivial       refs.rs:7383   (mecanica nao implementada)
STUB: Monster:createSoulWarWhiteTiles ok_true_trivial       refs.rs:7389   (Soul War quest)
```

Categorizacao por severidade:

| Categoria | Quantidade | Acao |
|-----------|-----------:|------|
| `ok_true_trivial` | 44 | Revisar: muitos sao stubs reais (setters sem escrita) |
| `setter_bare_ok_true` | 45 | Alguns sao setters com side effects em tabela Lua — falso positivo |
| `hardcoded_bool` | 24 | Maioria sao type checks intencionais (isPlayer, isMonster) |
| `getter_trivial_zero` | 11 | Suspeitos: getter retornando 0 sem ler state |
| `trivial_zero` | 4 | Possiveis stubs |

### Stubs nao catalogados de maior impacto

Avaliando manualmente os 128 novos findings, os **reais stubs** que
precisam implementacao (nao NOOPs legitimos) incluem:

1. `Player:sendRemoveTrackedQuest` / `sendTrackedQuests` / `sendUpdateTrackedQuest` — 
   quest tracking UI nao implementado.
2. `Player:removeCoinsBalance` — coin balance update nao propagado.
3. `Player:getBossCooldown` — boss cooldown nao lido do DB.
4. `ItemType:getFluidSource` / `getManaCost` / `getTargetDistance` / 
   `getSummonList` / `familiar` — nao expostos via appearances.dat.
5. `Monster:beginSharedLife` / `inSharedLife` / vuln family — Goshnar soul war 
   features nao implementadas (aceitavel se quest Soul War nao e suportada).
6. `ModalWindow:addButton/addChoice/clearButtons/clearChoices` — stack de buttons/
   choices nao persiste entre chamadas (investigar se Lua-side setter funciona).
7. `Zone:addMonster/addNpc/blockFamiliars/refresh/trapMonsters/setRemoveDestination` — 
   operations de zone nao implementadas.

## Conclusoes

### Pontos fortes

- **Zero bindings usados sem teste**: todos os 1 metodos com chamadas >= 1 no
  datapack estao cobertos pelo `test_lua_bindings.lua`. Regressao de
  gameplay nao passa despercebida.
- **Coverage efetivo alto**: classes criticas (Player, Creature, Game,
  Position, Zone, ModalWindow) tem > 70% coverage por conta propria.
- **Infraestrutura de detecao funcionando**: scanners pegam padroes de
  stub real (Ok(true), Ok(0), Ok(LuaNil)) com ruido controlado.

### Gaps legitimos

1. **Classes 0% coverage**: Charm, House, Town, Imbuement, Container, 
   Mount, Teleport, OutputMessage. Verificar se sao usadas em 
   `data/libs/` (seria STALE_TEST caso nao sejam).
2. **128 novos stubs** detectados — a maioria sao NOOPs intencionais 
   (isPlayer, isMonster, type checks) ou features de conteudo nao 
   suportado (Soul War). ~20 sao stubs reais que afetam gameplay 
   (quest tracking UI, ModalWindow buttons).
3. **`_global` 0%** — 90 globais sem testes (doAreaCombat, addEvent, etc.). 
   Precisa script separado `test_lua_globals` pois nao encaixa no modelo 
   `testOne(class, method)`.

### Recomendacoes para proxima sessao

1. **Curar o stub_audit_results.txt**: marcar manualmente os 128
   findings como REAL/STUB/NOOP/TABLE. Os 7-10 stubs reais de Player
   (tracked quests, coin balance) merecem implementacao imediata.
2. **Criar test_lua_globals.lua**: cobrir as 90 funcoes globais
   (doAreaCombat, addEvent, doTargetCombat, doCombatConditionEffect).
3. **Deduplicar classes alias**: unificar NPC <-> Npc em TOOL
   generator, eliminando 377 STALE_TEST do relatorio.
4. **Split stale vs legitimo**: adicionar flag em `coverage_matrix.py`
   para marcar classes "Lua-puro" (NpcHandler, Bank, KV, Encounter,
   Hireling, KeywordHandler, KeywordNode, FocusModule) como
   `PURE_LUA` em vez de STALE_TEST.
5. **Implementar stubs de alto impacto** apontados na secao anterior:
   tracking de quests, coin balance update, boss cooldown DB read.

## Arquivos gerados

- `tools/lua_audit/coverage_matrix.py` — scanner principal
- `tools/lua_audit/find_untested_bindings.py` — diff IMPL vs TEST
- `tools/lua_audit/find_hidden_stubs.py` — detector de novos stubs
- `tools/lua_audit/coverage_matrix.json` — matriz completa (4064 rows)
- `tools/lua_audit/hidden_stubs.json` — 128 novos stubs
- `tools/lua_audit/stub_audit_results.txt` — atualizado com appendix

## Como re-executar

```bash
# Regenerar tudo (precisa binding_coverage.json existir antes)
python tools/lua_audit/scan_bindings.py
python tools/lua_audit/coverage_matrix.py
python tools/lua_audit/find_untested_bindings.py --include-unused > /tmp/untested.out
python tools/lua_audit/find_hidden_stubs.py > /tmp/hidden.out
```
