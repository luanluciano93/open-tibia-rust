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

## Workflow completo

```bash
# 1. Gerar relatorio de uso
python tools/lua_audit/scan_bindings.py

# 2. Detectar stubs priorizados por uso
python tools/lua_audit/detect_stubs.py

# 3. Verificar stub_report.txt para CRITICALs
#    Implementar os stubs mais criticos

# 4. Testar in-game
#    Iniciar servidor, logar como GM, /test_lua_bindings all

# 5. (Opcional) Comparar com C++
bash tools/lua_audit/compare_bindings.sh --diff
```

## Requisitos

- Python 3.10+ (sem dependencias externas)
- Bash (para scripts shell)
- Servidor rodando + conta GM para testes

## Estrutura de arquivos

```
tools/lua_audit/
  scan_bindings.py          -- scanner de uso (entrada)
  detect_stubs.py           -- detector de stubs (entrada)
  compare_bindings.sh       -- comparador (entrada)
  binding_usage.txt         -- relatorio de uso (gerado)
  binding_coverage.json     -- dados estruturados (gerado)
  stub_report.txt           -- stubs priorizados (gerado)
  results_rust.txt          -- resultados Rust (manual)
  results_cpp.txt           -- resultados C++ (manual)
  results_diff.txt          -- diff (gerado)
  README.md                 -- este arquivo

data/scripts/talkactions/gm/
  test_lua_bindings.lua     -- talkaction de teste in-game (suporta modo 'auto')
```
