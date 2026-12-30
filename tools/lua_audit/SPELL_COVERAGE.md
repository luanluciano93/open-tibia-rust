# Spell Coverage Audit

> Numeros medidos antes do datapack atual (etapa 8 do porte). Rode o script para os de hoje; o JSON ja e o novo.

Auditoria cruzada entre o registry Lua de spells (scripts do datapack) e o
registry Rust (`src/rust/game/spell_registry.rs`).

## Como rodar

```bash
python tools/lua_audit/spell_coverage.py
```

Gera:
- `tools/lua_audit/spell_coverage.json` — dump completo com detalhes
- Summary no stdout

## Sumário

| Métrica | Valor |
|---------|-------|
| Lua spells registradas (`spell:register()`) | **806** |
| Lua spells sem `register()` | 0 |
| Rust hardcoded words (fallback) | **45** |
| Rust hardcoded classificadas (com damage profile) | 45 |
| Spells hardcoded cobertas também por Lua | 42 |
| Spells hardcoded **sem** equivalente Lua (órfãs) | 3 |
| Spells Lua que **não** têm fallback hardcoded | 764 |

### Interpretação

- O registry Lua é a **fonte autoritativa** (806 spells). O fallback
  hardcoded no Rust (45 spells) existe para não depender 100% do
  carregamento Lua durante bootstrap/tests, e cobre principalmente
  spells de classes primárias (exori/exura/exevo).
- As 764 spells Lua sem fallback hardcoded **não são bugs** — são
  spells que dependem 100% do Lua para funcionar (fluxo normal).
- As 3 spells hardcoded sem Lua equivalente (abaixo) precisam ser
  verificadas: ou o Lua foi removido, ou o hardcoded está desatualizado.

## Gaps identificados

### 1. Hardcoded órfãs (Rust sem Lua) — ⚠️ BAIXA

Três spells hardcoded no Rust não têm um script Lua equivalente com as
mesmas palavras — provavelmente renomeadas ou deprecated upstream:

| Words | Tipo no Rust |
|-------|--------------|
| `exevo gran mas mort` | Area spell (death) |
| `exevo mas flam` | Area spell (fire) |
| `exori gran mort` | Single target (death) |

**Ação sugerida:** confirmar no Crystal (`winter-update-2025/data/`)
se ainda existem. Se não, remover do `HARDCODED_SPELL_REGISTRY` e dos
profiles em `apply_spell_profile()` em `spell_registry.rs`.

### 2. Duplicate IDs — 🔴 ALTA

Quatro pares de spells compartilham o mesmo `id()`. `id()` precisa ser
único — o C++ indexa cooldowns por spell_id no storage do player.

| ID | Spell A | Spell B |
|----|---------|---------|
| **20** | Find Person (`exiva`) | Find Fiend (`exiva moe res`) |
| **92** | Conjure Wand of Darkness (`exevo gran mort`) | Enchant Staff (`exeta vis`) |
| **174** | Mud Attack (`exori infir tera`) | Magic Patch (`exura infir`) |
| **291** | Lesser Mystic Repulse (`exori infir amp pug`) | Tiger Clash (`exori infir nia`) |

**Ação sugerida:** re-IDs em cada par (coordenar com datapack upstream
se estes IDs vieram de lá).

### 3. Spells player-facing sem `id()` — 🟡 MÉDIA

49 spells fora de `data/scripts/spells/monster/` não chamam `:id(N)`.
Sem ID explícito, o registry Rust usa o fallback FNV hash das words
(`fallback_spell_id`). Isso funciona mas:

- Cooldowns talvez não persistam entre atualizações de código (o hash
  muda se as words mudam).
- Impossível referenciar a spell numericamente (bosstiary, quests).

Quebra por categoria:

| Categoria | Count |
|-----------|-------|
| conjuring (runas) | 37 |
| familiar | 5 |
| house | 4 |
| healing | 3 |

Exemplos (primeiros 5):
- `data/scripts/spells/conjuring/animate_dead_rune.lua` (`adana mort`)
- `data/scripts/spells/conjuring/avalanche_rune.lua` (`adori mas frigo`)
- `data/scripts/spells/conjuring/blank_rune.lua` (`adori blank`)
- `data/scripts/spells/conjuring/chameleon_rune.lua` (`adevo ina`)
- `data/scripts/spells/conjuring/convince_creature_rune.lua` (`adeta sio`)

**Ação sugerida:** adicionar `spell:id(N)` em cada arquivo (IDs únicos
acima de 1000 para não colidir com spells instant de jogador).

### 4. Spells player-facing sem `:group()` — 🟡 MÉDIA

Apenas **7 spells** fora de `spells/monster/` não definem `:group()`:

| File | Comentário |
|------|-----------|
| `data/scripts/spells/healing/heal_malice.lua` | Words `#####462` — spell interna de monstro (Goshnar's Malice heal), mal colocada em `healing/` |
| `data/scripts/spells/healing/heal_monsters.lua` | Words `#####458` — idem |
| `data/scripts/spells/healing/heal_monsters_9x9.lua` | Words `#####459` — idem |
| `data/scripts/spells/house/edit_door_list.lua` | House spell (`aleta grav`) |
| `data/scripts/spells/house/edit_guest_list.lua` | House spell (`aleta sio`) |
| `data/scripts/spells/house/edit_subowner_list.lua` | House spell (`aleta som`) |
| `data/scripts/spells/house/kick.lua` | House spell (`alana sio`) |

**Ação sugerida:** mover os 3 `heal_*` para `spells/monster/`. Para as
4 house spells, adicionar `spell:group("support")` (comportamento
observado no client = exhaustion support).

### 5. Spells não-player-facing sem group (608 monster) — 🟢 N/A

Spells em `data/scripts/spells/monster/` legitimamente não têm
`:group()` (monstros não compartilham exhaustion groups com jogadores).
**Nenhuma ação necessária** — já filtrado no report como informativo.

## Top Priority

1. **Fix 4 duplicate IDs** (ALTA) — correção local, poucos arquivos.
2. **Adicionar ID nas 49 runas/familiar/house/healing player-facing**
   (MÉDIA) — prevenir hash-based IDs voláteis.
3. **Mover os 3 `heal_*` de `healing/` para `monster/`** (MÉDIA) —
   higiene de árvore de scripts.
4. **Remover as 3 órfãs hardcoded do Rust** se confirmado que não
   existem no Crystal (BAIXA).

## Arquivos relevantes

- **Lua:** `data/scripts/spells/**/*.lua` (+ `data-global/scripts/spells/**/*.lua` — 0 arquivos encontrados além de `monster/`)
- **Rust:** `src/rust/game/spell_registry.rs`
- **Bootstrap Rust:** `src/rust/lua/functions/spell_functions.rs`
  (classe `Spell(...)`), chama `register_lua_spell(...)` ao final.
