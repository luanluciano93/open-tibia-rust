# luacheck_lite — Relatorio de Analise Estatica do Datapack Lua

Scanner sintatico em Python puro (regex-based, sem dependencias externas)
para detectar bugs comuns em scripts Lua do datapack Open Tibia Rust.

## Visao Geral

- **Arquivos escaneados**: 2.365 (`data/scripts/**` + `data-otservbr-global/scripts/**`)
- **Arquivos com findings**: 1.016 (43%)
- **Total de findings**: 2.937

## Resultados por Categoria

| Categoria          | Count | Descricao                                        |
|--------------------|-------|--------------------------------------------------|
| `magic_number`     | 1.390 | Literais numericos em condicionais (> 1000, etc) |
| `many_params`      | 696   | Funcoes com mais de 5 parametros                 |
| `shadowing`        | 355   | Variavel local que oculta outra de escopo externo|
| `duplicate_block`  | 347   | Blocos de >=10 linhas identicas repetidos         |
| `unused_local`     | 102   | `local X = ...` sem uso subsequente              |
| `global_write`     | 38    | Assignment sem `local` dentro de funcao          |
| `long_function`    | 9     | Funcoes com mais de 100 linhas                   |

## Top 20 Arquivos Sujos

| # | Findings | Arquivo | Breakdown |
|---|---------:|---------|-----------|
| 1 | 136 | `data-otservbr-global/scripts/lib/register_actions.lua` | magic_number=84, duplicate_block=28, shadowing=14, many_params=10 |
| 2 | 65 | `data-otservbr-global/scripts/quests/cults_of_tibia/actions_bosses_levers.lua` | duplicate_block=35, shadowing=14, magic_number=14 |
| 3 | 53 | `data-otservbr-global/scripts/quests/dangerous_depth/actions_using_crystals.lua` | shadowing=29, duplicate_block=12, magic_number=8, unused_local=2, long_function=1 |
| 4 | 46 | `data-otservbr-global/scripts/quests/heart_of_destruction/actions_charges_lever.lua` | duplicate_block=34, shadowing=10, magic_number=2 |
| 5 | 43 | `data-otservbr-global/scripts/quests/soul_war/soul_war_mechanics.lua` | many_params=18, shadowing=17, magic_number=6, global_write=1, duplicate_block=1 |
| 6 | 35 | `data-otservbr-global/scripts/quests/heart_of_destruction/actions_final_lever.lua` | shadowing=16, duplicate_block=15, magic_number=3, long_function=1 |
| 7 | 34 | `data/scripts/talkactions/god/task_board.lua` | duplicate_block=33, long_function=1 |
| 8 | 26 | `data/scripts/talkactions/god/forge_functions.lua` | duplicate_block=26 |
| 9 | 24 | `data-otservbr-global/scripts/quests/the_rookie_guard/mission12_into_fortress.lua` | magic_number=13, shadowing=9 |
| 10 | 17 | `data-otservbr-global/scripts/actions/other/fishing.lua` | magic_number=12, unused_local=3, shadowing=1 |
| 11 | 17 | `data-otservbr-global/scripts/quests/cults_of_tibia/movements_tar.lua` | magic_number=13, shadowing=4 |
| 12 | 16 | `data-otservbr-global/scripts/quests/forgotten_knowledge/actions_plant.lua` | duplicate_block=7, magic_number=6, shadowing=2 |
| 13 | 15 | `data/scripts/talkactions/god/charms.lua` | duplicate_block=15 |
| 14 | 15 | `data-otservbr-global/scripts/actions/mounts/mounts.lua` | duplicate_block=10, magic_number=3, unused_local=1 |
| 15 | 15 | `data-otservbr-global/scripts/actions/tools/skinning.lua` | magic_number=14 |
| 16 | 15 | `data-otservbr-global/scripts/quests/ferumbras_ascension/actions_the_shatterer_levers.lua` | magic_number=6, duplicate_block=5 |
| 17 | 14 | `data/scripts/movements/closing_door.lua` | shadowing=8, duplicate_block=6 |
| 18 | 13 | `data/scripts/talkactions/god/manage_title.lua` | duplicate_block=13 |
| 19 | 13 | `data-otservbr-global/scripts/quests/ferumbras_ascension/movements_flower_puzzle.lua` | shadowing=9, magic_number=4 |
| 20 | 13 | `data-otservbr-global/scripts/quests/others/actions_fire_bug.lua` | magic_number=12 |

## Checks Implementados

### 1. `unused_local` — Variaveis locais nao usadas

Detecta `local X = ...` onde `X` nunca e referenciado apos a declaracao.
Variaveis com prefixo `_` (convencao para intencional) sao ignoradas.

```lua
local unused = 5  -- warn: unused_local
local _ignored = 5  -- OK (underscore prefix)
```

### 2. `shadowing` — Variavel local oculta escopo externo

Detecta nova declaracao de `local X` quando `X` ja existe em escopo pai
(stack de escopos gerenciada por tokens `function/do/then/repeat/end/until`).

```lua
local x = 1
for x = 1, 10 do  -- warn: shadowing
    print(x)
end
```

### 3. `global_write` — Assignment sem `local` dentro de funcao

Detecta `X = ...` no inicio de linha dentro de funcao, onde `X` nao foi
declarado como `local` em lugar algum e nao e um global conhecido.
Ignora:
- Assignments dentro de table constructors `{ key = val }`
- Nomes em UPPER_CASE (modulo exports legitimos)
- Nomes em `KNOWN_GLOBALS` (Canary exports + Lua stdlib)

```lua
function foo()
    x = 5  -- warn: global_write
    Player = y  -- OK (KNOWN_GLOBALS)
end
```

### 4. `long_function` — Funcoes com > 100 linhas

Conta linhas entre `function` e o `end` correspondente, balanceando
tokens de abertura/fechamento (`function/do/then/repeat` vs `end/until`).

### 5. `many_params` — Funcoes com > 5 parametros

Tipicamente indica necessidade de struct/table em vez de lista.

### 6. `magic_number` — Literais em condicionais

Detecta `if/elseif/while/until x OP N` onde `N` nao e trivial
(ignora 0, 1, -1, 2, 10, 100, 1000). Sinaliza necessidade de constante
nomeada.

```lua
if player:getLevel() > 250 then  -- warn: magic_number (250)
```

### 7. `duplicate_block` — Blocos de 10+ linhas identicas repetidos

Janela deslizante de 10 linhas; se o mesmo bloco aparece mais de uma vez
no mesmo arquivo, reporta. Ignora blocos compostos predominantemente de
linhas vazias/comentarios.

## Uso

```bash
# Scan completo de ambos os datapacks
python tools/lua_audit/luacheck_lite.py \
    --dir data/scripts \
    --dir data-otservbr-global/scripts

# Apenas um tipo de check
python tools/lua_audit/luacheck_lite.py \
    --dir data/scripts \
    --kind unused_local,shadowing

# Top 50 arquivos sujos
python tools/lua_audit/luacheck_lite.py \
    --dir data-otservbr-global/scripts \
    --top 50

# Ignorar arquivos conhecidos como false-positive
python tools/lua_audit/luacheck_lite.py \
    --dir data/scripts \
    --ignore-files tools/lua_audit/luacheck_ignore.txt
```

Saidas:
- `tools/lua_audit/luacheck_findings.json` — findings completos
- stdout — resumo + top N

## Limitacoes e Falsos Positivos Conhecidos

O scanner **nao** e um parser Lua completo. Usa regex + tokenization
leve, portanto:

### Falsos positivos esperados

1. **`unused_local` em callback patterns intencionais**
   ```lua
   onUse = function(player, item, fromPos, target, toPos)
       -- `fromPos` nao usado mas e parte da assinatura da API
   end
   ```
   **Mitigacao**: prefixar parametros nao usados com `_` (ex `_fromPos`).

2. **`shadowing` intencional em closures**
   ```lua
   local player = getPlayer()
   addEvent(function(player) ... end, 1000, player:getId())
   ```
   O parametro do closure tem o mesmo nome mas e outra variavel. Muitas
   vezes essa pratica confunde mais do que ajuda, mas nem sempre e bug.

3. **`magic_number` em tabelas de dados**
   ```lua
   if itemId == 12345 then
   ```
   Algumas vezes e legitimo (item ID do datapack). Considerar esses FP.

4. **`global_write` em modulos de registro**
   ```lua
   -- Canary pattern: modulo retorna table, mas expoe alguns globals
   MyModule = {}
   function MyModule.foo() end
   ```
   `MyModule = {}` pode ser intencionalmente global. `KNOWN_GLOBALS`
   precisa ser estendido caso a caso.

5. **`duplicate_block` em boilerplate legitimo**
   Arquivos tipo `register_actions.lua` tem blocos de 10-30 linhas
   parecidos (registro de items) — sao template, nao duplicacao.

### Limitacoes tecnicas

- **Tokenizer ingenuo**: strings com `function` dentro sao scrubbed para
  espaco, mas edge cases (long strings `[==[ ]==]` com multiplos `=`)
  nao sao cobertos. Raro no datapack.
- **Escopo simplificado**: `shadowing` usa stack baseada em keywords,
  nao constroi AST. Pode faltar alguns cases onde `if...then` abre mas
  o scanner nao detecta o `then` porque esta em outra linha.
- **`global_write` dentro de anonymous functions aninhadas**: o depth
  counter e global por arquivo, nao por bloco. FP/FN possivel em casos
  complexos.

### Como extender

1. **Novo check**: adicionar funcao `check_XXX(src_clean) -> List[dict]`
   em `luacheck_lite.py` e registrar em `ALL_CHECKS`.
2. **Suprimir false-positives conhecidos**: criar arquivo
   `luacheck_ignore.txt` com globs/paths (um por linha) e passar via
   `--ignore-files`.
3. **Estender `KNOWN_GLOBALS`**: adicionar Canary exports legitimos ao
   set no topo do arquivo.
4. **Ajustar thresholds**: `LONG_FUNC_THRESHOLD`, `MANY_PARAMS_THRESHOLD`,
   `DUP_BLOCK_MIN_LINES`.

## Prioridades sugeridas

Baseado no ranking atual, os alvos de maior impacto para limpeza sao:

1. `data-otservbr-global/scripts/lib/register_actions.lua` — 136 findings,
   predominantemente magic_numbers (84). Revisar se sao item IDs
   legitimos ou se faltam constantes.
2. Cults of Tibia / Heart of Destruction / Dangerous Depth — quests com
   padrao consistente de `shadowing` (reuso de `player`, `position`,
   `creature` dentro de loops/callbacks) e `duplicate_block` (boilerplate
   de alavancas). Refatorar em helpers comuns.
3. `data/scripts/talkactions/god/*` — varios com `duplicate_block` alto,
   sao talkactions administrativas menos criticas mas fazeis de limpar.
4. `unused_local` (102 findings, baixo ruido) — lista pequena e tipicamente
   indicam **remanescentes de refatoracao** que podem esconder logic
   bugs genuinos. Revisar antes dos demais.

---

**Gerado por**: `tools/lua_audit/luacheck_lite.py`
**JSON detalhado**: `tools/lua_audit/luacheck_findings.json`
