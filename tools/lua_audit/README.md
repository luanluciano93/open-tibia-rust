# Lua Binding Audit Tools

Ferramentas para auditar, testar e comparar os bindings Lua do Open Tibia Rust contra o datapack e o Canary C++.

## Ferramentas

### 1. `scan_bindings.py` - Scanner de uso

Varre todos os `.lua` em `data/scripts/`, `data-otservbr-global/` e `data/libs/` procurando chamadas de metodos Lua e gera relatorios de frequencia.

```bash
# Uso basico (auto-detecta raiz do projeto)
python tools/lua_audit/scan_bindings.py

# Com argumentos explicitos
python tools/lua_audit/scan_bindings.py --root /path/to/project --out /path/to/output
```

**Saida:**
- `binding_usage.txt` - Relatorio legivel com contagem por classe e TOP 50 global
- `binding_coverage.json` - Dados estruturados para automacao

**Classes detectadas:** Player, Creature, Monster, NPC, Item, Tile, Game, Position, Combat, Condition, Spell, Action, MoveEvent, TalkAction, CreatureEvent, GlobalEvent, ItemType, MonsterType, NpcType, Group, Guild, Party, Vocation, House, Town, Weapon, ModalWindow, EventCallback, Zone, Loot, MonsterSpell, NetworkMessage, OutputMessage, Imbuement, Webhook, Bank, configManager, db, result.

### 2. `detect_stubs.py` - Detector de stubs

Analisa `src/rust/lua/refs.rs` e `src/rust/lua/functions/*.rs` procurando stubs (funcoes que retornam nil/true sem logica real). Cruza com `binding_coverage.json` para priorizar.

```bash
# Rodar APOS scan_bindings.py (para ter dados de uso)
python tools/lua_audit/scan_bindings.py
python tools/lua_audit/detect_stubs.py
```

**Saida:**
- `stub_report.txt` - Stubs priorizados: CRITICAL > HIGH > MEDIUM > LOW

**Prioridade:**
- CRITICAL: alta frequencia no datapack (50+ calls) + stub confirmado
- HIGH: media frequencia (10+) + stub, ou alta frequencia + suspeito
- MEDIUM: baixa frequencia + stub
- LOW: sem uso no datapack ou apenas suspeito

### 3. `test_lua_bindings.lua` - Talkaction de teste in-game

Talkaction `/test_lua_bindings` que testa os bindings mais usados em runtime real.

```
/test_lua_bindings          -- testa tudo
/test_lua_bindings player   -- apenas Player bindings
/test_lua_bindings item     -- apenas Item bindings
/test_lua_bindings creature -- apenas Creature bindings
/test_lua_bindings monster  -- apenas Monster bindings (spawna um Rat)
/test_lua_bindings game     -- apenas Game bindings
/test_lua_bindings tile     -- apenas Tile bindings
/test_lua_bindings position -- apenas Position bindings
```

**Testa:**
- TOP 50 Player bindings (getLevel, getHealth, getName, etc.)
- TOP 20 Item bindings (getId, getName, getPosition, etc.)
- TOP 10 Creature bindings (via player, que e Creature)
- TOP 10 Monster bindings (spawna Rat temporario)
- TOP 10 Game bindings (getPlayerCount, getSpectators, etc.)
- TOP 10 Tile bindings (getGround, getTopCreature, etc.)
- TOP 10 Position bindings (constructor, getDistance, etc.)
- Bonus: MonsterType bindings (via monster:getType() chain)

**Seguranca:** Testes sao read-only. Items temporarios (gold coin, backpack) e monstro (Rat) sao criados e removidos automaticamente.

**Output:** Mensagens PASS/FAIL com valores reais, e sumario final com porcentagem.

### 4. `compare_bindings.sh` - Comparador C++ vs Rust

Compara resultados de `/test_lua_bindings` entre servidores.

```bash
# Workflow manual (recomendado):
# 1. Iniciar Rust, logar GM, /test_lua_bindings all, copiar output
# 2. Salvar em tools/lua_audit/results_rust.txt
# 3. Iniciar C++, repetir, salvar em results_cpp.txt
# 4. Comparar:
bash tools/lua_audit/compare_bindings.sh --diff
```

**Saida:**
- Lista de regressoes (PASS em C++, FAIL em Rust)
- Lista de melhorias (FAIL em C++, PASS em Rust)
- Bindings exclusivos de cada servidor
- `results_diff.txt` - diff unificado

### 5. `run_binding_tests.sh` - Teste automatizado via test_harness

Roda os testes de binding automaticamente sem login manual.
Usa o test_harness em modo `record` para conectar ao servidor, enviar
`/test_lua_bindings auto`, capturar os pacotes de resposta e parsear os resultados.

```bash
# Uso basico (servidor deve estar rodando, ou sera iniciado automaticamente)
bash tools/lua_audit/run_binding_tests.sh

# Saida esperada:
# ============================================================
#   Lua Binding Test Results
# ============================================================
#
#   Lua Binding Tests: 118/120 PASS (98%)
#
#   Creature: 10/10
#   Game: 10/10
#   Item: 18/20
#   ...
#
#   FAILURES:
#     FAIL: Player:openChannel() = returned nil
#     FAIL: Item:getParent() = returned nil
```

**Variaveis de ambiente (opcionais):**
- `LOGIN_URL` — URL de login HTTP (default: http://127.0.0.1/logintoken.php)
- `GAME_PORT` — porta TCP do jogo (default: 7173)
- `ACCOUNT` — conta (default: th_testbot@test.local)
- `PASSWORD` — senha (default: test)
- `RUST_BIN` — caminho para o binario do servidor
- `KEEP_GOLDEN` — definir como 1 para manter os arquivos temporarios

**Exit code:** 0 se todos passam, 1 se algum falha.

### 6. `parse_binding_results.py` - Parser de resultados

Parseia o JSON de debug gerado pelo test_harness e produz relatorios.

```bash
# Uso direto (normalmente chamado pelo run_binding_tests.sh)
python3 tools/lua_audit/parse_binding_results.py <golden.json> [--output last_run.txt] [--color] [--diff previous_run.txt]
```

**Funcionalidades:**
- Extrai linhas `LUA_TEST:` dos pacotes 0xB4 no JSON
- Agrupa resultados por classe (Player, Item, Creature, etc.)
- Detecta regressoes quando `--diff` aponta para uma execucao anterior
- Salva resultados em formato parseavel em `last_run.txt`

## Workflow completo

```bash
# 1. Gerar relatorio de uso
python tools/lua_audit/scan_bindings.py

# 2. Detectar stubs priorizados por uso
python tools/lua_audit/detect_stubs.py

# 3. Verificar stub_report.txt para CRITICALs
#    Implementar os stubs mais criticos

# 4. Testar AUTOMATICAMENTE (sem login manual!)
bash tools/lua_audit/run_binding_tests.sh

# 5. (Opcional) Testar in-game manualmente
#    Iniciar servidor, logar como GM, /test_lua_bindings all

# 6. (Opcional) Comparar com C++
bash tools/lua_audit/compare_bindings.sh --diff

# 7. (Opcional) Detectar regressoes
bash tools/lua_audit/run_binding_tests.sh   # salva last_run.txt
# ... fazer mudancas ...
python3 tools/lua_audit/parse_binding_results.py <novo.json> --diff tools/lua_audit/last_run.txt
```

## Requisitos

- Python 3.10+ (sem dependencias externas)
- Bash (para scripts shell)
- Servidor rodando + conta GM para testes (th_testbot@test.local)
- test_harness compilado (`cargo build --release` em tools/test_harness/)

## Estrutura de arquivos

```
tools/lua_audit/
  scan_bindings.py          -- scanner de uso (entrada)
  detect_stubs.py           -- detector de stubs (entrada)
  compare_bindings.sh       -- comparador (entrada)
  run_binding_tests.sh      -- teste automatizado via test_harness (entrada)
  parse_binding_results.py  -- parser de resultados JSON (entrada)
  binding_usage.txt         -- relatorio de uso (gerado)
  binding_coverage.json     -- dados estruturados (gerado)
  stub_report.txt           -- stubs priorizados (gerado)
  last_run.txt              -- ultimo resultado de teste (gerado, gitignored)
  results_rust.txt          -- resultados Rust (manual)
  results_cpp.txt           -- resultados C++ (manual)
  results_diff.txt          -- diff (gerado)
  README.md                 -- este arquivo

tools/test_harness/cases/lua_bindings/
  01_test_all_bindings.yaml -- caso de teste YAML para o test_harness

data/scripts/talkactions/gm/
  test_lua_bindings.lua     -- talkaction de teste in-game (suporta modo 'auto')
```
