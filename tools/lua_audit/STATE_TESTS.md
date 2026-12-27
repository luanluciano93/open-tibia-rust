# Lua Binding Combinatorial Tests

Este documento descreve a suite de **testes combinatoriais/sequenciais** de
bindings Lua, que complementa `/test_lua_bindings` (testes isolados).

## Motivacao

O script `test_lua_bindings.lua` (auto-gerado por `generate_test_script.py`)
testa cada binding **isoladamente** (1400+ casos), verificando que a funcao
existe e retorna um valor do tipo esperado. Isso pega **bindings ausentes**
ou **crashes de signature**, mas **nao pega**:

- Bugs de **estado**: `set/get` de mesmo campo retorna valor diferente.
- Bugs de **ordem**: binding A muda um campo, binding B le outro mas deveria
  ter side-effect, fica inconsistente.
- Bugs de **heranca**: Player herda de Creature mas `__index` fallback quebra
  (visto na sessao 11 — commit `8ff3eb3`).
- Bugs de **argumentos inesperados**: nil/negative/huge/overflow causando
  panic no servidor em vez de Lua error seguro.

A suite atual tem quatro categorias, cada uma em um talkaction:

## Talkactions

| Comando | Arquivo | Tests | Foco |
|---------|---------|-------|------|
| `/test_lua_state` | `test_lua_state.lua` | ~30 | Round-trips `set/get`, ordem sequencial |
| `/test_lua_inheritance` | `test_lua_inheritance.lua` | ~40 | Player/Monster/Npc herdam de Creature |
| `/test_lua_edge_cases` | `test_lua_edge_cases.lua` | ~60 | nil/negative/huge/empty — no crash |
| `/test_lua_side_effects` | `test_lua_side_effects.lua` | ~30 | "A muda, B le" cross-binding consistency |

**Total: ~160 testes combinatoriais** (separado dos 1400+ isolados).

## Como rodar

```
/test_lua_state
/test_lua_inheritance
/test_lua_edge_cases
/test_lua_side_effects
```

Cada talkaction escreve resultados num arquivo `.txt`:

- `lua_state_results.txt`
- `lua_inheritance_results.txt`
- `lua_edge_cases_results.txt`
- `lua_side_effects_results.txt`

Formato do arquivo:

```
# <CATEGORY> TESTS — N PASS / M FAIL
STATE_TEST:PASS:storage_set_get_positive=42
STATE_TEST:FAIL:capacity_zero: expected=0 actual=100
...
```

E um summary curto via `sendTextMessage`:

```
State tests: 25/30 PASS (5 FAIL)
```

## Pre-requisitos

- Character de GM (group >= 2).
- Para `/test_lua_inheritance`, ter NPC proximo e rodar
  `/test_spawn_rat_near` antes, para testar Monster e Npc inheritance.
  Se nao houver, esses testes sao marcados `SKIP` em vez de `FAIL`.
- Todos os testes fazem **snapshot + restore** de:
  - `capacity`, `bankBalance`, `health`, `mana`, `stamina`
  Se crashar no meio, o player pode ficar com valores alterados temporarios.

## Detalhes por categoria

### 1. State sequencing — `test_lua_state.lua`

Testa round-trip `set/get`, e.g.:

```lua
player:setStorageValue(KEY, 42)
assert(player:getStorageValue(KEY) == 42)

player:setCapacity(9999)
assert(player:getCapacity() == 9999)

local before = player:getExperience()
player:addExperience(1000, false)
assert(player:getExperience() == before + 1000)
```

Cobertura:
- `storage` set/get/overwrite/unset/negative
- `capacity` set/get/zero
- `bankBalance` set/get/zero
- `experience` add/remove round-trip
- `health/maxHealth/mana/maxMana` set/get
- `blessings` add/has/count
- `outfit/mount` add/has
- `stamina` set/get
- `teleportTo` then getPosition
- `addItem` basic creation

### 2. Inheritance — `test_lua_inheritance.lua`

Valida que **Player respondes metodos de Creature**:

- `getId/getName/getHealth/getMaxHealth/getMana/getPosition/getDirection/getSpeed/getOutfit`
- Type discriminators: `isPlayer/isMonster/isNpc/isCreature` — CRITICAL para
  if/else em callbacks.

Tambem valida **Monster** (se houver monster em raio 7) e **Npc** (se houver
NPC em raio 15), alem de **`Creature(id)` constructor** retornando userdata
com metodos corretos.

**Bug historico evitado (sessao 11)**: `isPlayer()` quebrou quando
adicionamos fallback `__index` para Creature stubs. Este teste detecta
regressao imediatamente.

### 3. Edge cases — `test_lua_edge_cases.lua`

**Invariante**: o servidor **nunca** deve crashar com input inesperado.
Um Lua error (pcall retorna false) e aceitavel — um panic no Rust nao e.

Categorias:

- **nil args**: `addItem(nil)`, `teleportTo(nil)`, `sendTextMessage(nil, nil)`
- **negative values** (unsigned-typed): `setCapacity(-1)`, `addExperience(-1M)`
- **huge/overflow**: `setCapacity(u32_max + 1)`, `setStamina(u16_overflow)`
- **zero boundary**: todos os set com 0
- **strings**: empty (`""`) e very long (10000 chars)
- **invalid IDs**: `getSlotItem(255)`, `hasMount(65535)`, `addItem(0, 1)`
- **invalid positions**: z negativo, z=255, huge coords
- **wrong types**: `setCapacity("abc")`, `setCapacity({})`
- **Position/Game globals**: constructors com valores invalidos

Rodar esta suite regularmente e a melhor forma de garantir que o harness
Lua esta robusto contra scripts malformados ou atacantes via talkaction.

### 4. Side effects — `test_lua_side_effects.lua`

Pares/trios de bindings que devem ser consistentes entre si:

| Setter | Getter(s) | Check |
|--------|-----------|-------|
| `addBlessing` | `hasBlessing`, `getBlessingCount` | has=true, count++ |
| `removeBlessing` | `hasBlessing` | has=false |
| `addMount` | `hasMount` | has=true |
| `removeMount` | `hasMount` | has=false |
| `addOutfit` | `hasOutfit` | has=true |
| `learnSpell` | `hasLearnedSpell` | has=true |
| `addItem` | `getItemCount` | count+=added |
| `addItemStash` | `getStashItemCount` | count+=added |
| `addCondition` | `hasCondition` | has=true |
| `removeCondition` | `hasCondition` | has=false |
| `addHealth` | `getHealth` | delta match |
| `addMana` | `getMana` | delta match |
| `addForgeDusts` | `getForgeDusts` | delta match |
| `removeForgeDusts` | `getForgeDusts` | reverts |
| `addBestiaryKillCount` | `getBestiaryKillCount` | delta match |
| `setGuildNick` | `getGuildNick` | round-trip |
| `addSkillTries` | `getSkillTries` | delta match |

## Adicionando mais testes

Para adicionar um novo caso:

1. Escolher a categoria correta (state/inheritance/edge/side-effects).
2. Abrir o `.lua` correspondente.
3. Adicionar bloco `runTest(name, function() ... end)` ou `do ... end`.
4. Usar `assertEq/assertTrue/assertNear` (helpers ja definidos) para reportar.
5. Restaurar estado no fim do teste se alterou estado persistente
   (capacity/bank/health/mana/stamina ja sao snap+restore globalmente).

## Integracao com CI

Futura tarefa: adicionar ao `tools/lua_audit/run_binding_tests.sh` passos
para executar as 4 talkactions e coletar os `.txt` de resultados, similar
ao que ja e feito com `/test_lua_bindings auto`.

Para agora, rodar manualmente e revisar `lua_*_results.txt`.

## Historico

- **Sessao 16 (16/04/2026)**: Criacao inicial. 4 scripts, ~160 testes.
  - Motivacao: `/test_lua_bindings` atinge 92% PASS mas nao detecta bugs
    de estado/ordem. Precisamos de uma suite complementar.
