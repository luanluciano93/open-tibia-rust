# Lua Binding Profiling

Infraestrutura de profiling in-Lua para medir custo de bindings em runtime.
Nao requer instrumentacao no Rust — usa apenas `os.clock()` do Lua.

## Quando usar

- Detectar regressoes de performance apos refatoracao de bindings
- Encontrar gargalos em hot loops (AI de monstros, combat tick, decay)
- Validar otimizacoes (ex: cache de RwLock, shortcut no `__index`)
- Priorizar qual binding otimizar antes de ter 300+ players online

## Como rodar

### 1. Ingame via talkaction

```
/test_profile_bindings              N=10000 iteracoes (default)
/test_profile_bindings fast         N=1000 (smoke test rapido, ~1s total)
/test_profile_bindings 50000        N customizado
```

Requer grupo GM (`groupType("gamemaster")`).

Output:
- **Chat**: top 10 mais lentos + contagem por categoria
- **Arquivo**: `lua_profile_results.txt` no cwd do servidor

### 2. Analise via Python

```bash
# Report basico (top 20 mais lentos + breakdown por budget)
python3 tools/lua_audit/profile_bindings.py

# Top 30 + input custom
python3 tools/lua_audit/profile_bindings.py --input /path/to/results.txt --top 30

# Comparar vs baseline (deteccao de regressao)
python3 tools/lua_audit/profile_bindings.py --baseline lua_profile_baseline.txt

# JSON para CI/dashboard
python3 tools/lua_audit/profile_bindings.py --json > profile.json
```

Exit codes:
- `0` — OK (nenhum binding na categoria `slow`)
- `1` — Pelo menos um binding `slow` (>=50us)
- `2` — erro de parse / arquivo nao encontrado

## Budgets por categoria

| Categoria   | Budget     | Interpretacao                                 |
|-------------|------------|----------------------------------------------|
| `fast`      | `<1us`     | Getter simples, sem lookup. Ideal.           |
| `ok`        | `1-10us`   | Userdata construction, world lookup cached.  |
| `attention` | `10-50us`  | RwLock read, string alloc em hot path.       |
| `slow`      | `>=50us`   | **Otimizar** se chamado em hot loop.         |

### Quando uma funcao precisa ser otimizada?

Nem toda binding `slow` e problema. Criterios:

1. **Chamada em hot loop** (AI tick, combat resolve, decay bucket)?
   Se sim: **otimizar**.
2. **Chamada rara** (login, logout, comando GM)?
   Se nao: aceitavel mesmo em `slow`.
3. **Alocacao excessiva** — prof mostra `slow` e profiling do Rust
   aponta para Lua table allocation? Ver se pode retornar struct
   pre-alocada ou UserData.

Regras praticas:

- `getPosition`, `getName`, `getId`, `getLevel` **devem** ser `fast` ou `ok`.
  Chamados centenas de vezes por tick.
- `Game.getSpectators` **pode** ser `slow` — iteracao O(N) e esperada.
  Mas cuidar para nao chamar em callback de `onWalk` sem cache.
- `Tile(pos):getGround` deve ser `ok`. Se `attention`, considerar
  cachear Tile entre chamadas.
- Userdata construction (`Position(x,y,z)`, `ItemType(id)`) deve ser `ok`.
  Se passar disso, metatable setup ou allocator esta lento.

## O que e profilado

A lista (`buildBindingList` em `test_profile_bindings.lua`) cobre ~130
bindings organizados por categoria:

- Player getters simples (~22) — `getName`, `getId`, `getLevel`, etc.
- Player getters com lookup (~18) — `getVocation`, `getSlotItem`, etc.
- Player setters (~2) — `setStorageValue`, `setExhaustion`
- Player sends (~2) — `sendCancelMessage`, `sendTextMessage`
- Creature methods (~11) — `isPlayer`, `getDirection`, `getTarget`, etc.
- Position userdata (~3) — construction, `getDistance`, `sendMagicEffect`
- Tile lookup (~5) — `Tile(pos)`, `getGround`, `hasFlag`, etc.
- Game.* static (~9) — `getGameState`, `getPlayersOnline`, etc.
- Game.* heavy (~2) — `getPlayers`, `getSpectators`
- ItemType/Vocation/Group/Town lookup (~12)
- String/baseline (~3) — overhead zero (baseline Lua puro)
- Bank/KV/Stats (~10) — categorias diversas

Para adicionar novos bindings a profilar, editar `buildBindingList` em
`data/scripts/talkactions/gm/test_profile_bindings.lua`.

## Fluxo tipico de investigacao

```bash
# 1. Baseline antes de mudanca
# (ingame) /test_profile_bindings
cp lua_profile_results.txt lua_profile_baseline.txt

# 2. Fazer mudanca, rebuild, rodar server
cargo build --release
cargo run --release -- --config config.lua

# 3. Ingame, re-profilar
# /test_profile_bindings

# 4. Comparar
python3 tools/lua_audit/profile_bindings.py \
    --baseline lua_profile_baseline.txt

# Se houver regressoes (>20% mais lento), revisar.
```

## Limitacoes conhecidas

- **`os.clock()` tem resolucao ~1us em Linux, ~16ms em Windows antigos.**
  No Windows moderno (10/11) e tambem microssegundos via QueryPerformanceCounter.
- **Warm-up de 100 iteracoes** antes de medir — previne custo de primeira
  chamada (JIT/cache metatable) inflar resultado.
- **pcall() overhead** — cada call tem ~0.1-0.3us overhead do pcall.
  Bindings `fast` reais podem aparecer um pouco mais lentos que realidade.
- **Isolado do hot loop real** — o talkaction roda single-threaded em
  contexto Lua. Uma binding `fast` aqui pode se tornar gargalo sob
  300 players concorrentes se tiver contention de RwLock. Use em conjunto
  com profiling Rust (flamegraph, pprof).
- **Nao profilava allocacoes** — so mede tempo. Para ver pressao no
  allocator, rodar junto com `cargo run --features dhat-heap` ou similar.

## Referencias

- `data/scripts/talkactions/gm/test_profile_bindings.lua` — talkaction
- `tools/lua_audit/profile_bindings.py` — parser/reporter
- `src/rust/lua/functions/` — onde vivem os bindings (para otimizar)
- `tools/lua_audit/detect_stubs.py` — stubs tambem sao "fast" por serem
  no-ops; cruzar com profiling pra nao confundir
