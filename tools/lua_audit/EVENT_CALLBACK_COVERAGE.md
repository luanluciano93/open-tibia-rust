# Event Callback Coverage Audit

> Numeros medidos antes do datapack atual (etapa 8 do porte). Rode o script para os de hoje; o JSON ja e o novo.

Auditoria cruzada entre `dispatch_event_callback(lua, "name", ...)` em
Rust e callbacks registrados em scripts Lua via `EventCallback("...")`.

## Contexto

Na sessão 11 (`8ff3eb3`) descobrimos que o Rust chamava `dispatch_event_callback`
com nomes errados (`"onMonsterOnDropLoot"` em vez de `"monsterOnDropLoot"`),
fazendo com que **todos** os EventCallback scripts fossem silently no-ops.
Este scanner existe para prevenir regressões e encontrar callbacks que
scripts usam mas o Rust nunca chama.

## Como rodar

```bash
python tools/lua_audit/event_callback_coverage.py
```

Gera:
- `tools/lua_audit/event_callback_coverage.json`
- Summary no stdout

## Sumário

| Métrica | Valor |
|---------|-------|
| Callbacks DISPATCHED em Rust | **6** |
| Callbacks USED em scripts Lua | **20** |
| Matched (scripts disparam de fato) | **4** |
| **Missing dispatch (🔴 BUG — silent no-op)** | **16** |
| Unused dispatch (dead code / prep) | 2 |

### Matched (funcionam hoje)

| Callback | Dispatcher (Rust) | Scripts (Lua) |
|----------|-------------------|---------------|
| `monsterOnDropLoot` | `combat_system.rs:3158` | `monster/ondroploot_*.lua` + soul_core + corruptor |
| `playerOnLook` | `game.rs:8782` | `eventcallbacks/player/on_look.lua` |
| `playerOnRequestQuestLog` | `game.rs:4395` | — (sem scripts encontrados) |
| `playerOnRequestQuestLine` | `game.rs:4411` | — (sem scripts encontrados) |

> **Nota:** os dois `playerOnRequestQuest*` são dispatched pelo Rust mas não
> achamos script Lua usando (podem existir em libs ou serem prep futuro).

## Gaps críticos — `missing_dispatch`

Scripts Lua registram os 16 callbacks abaixo, mas **o Rust nunca chama
`dispatch_event_callback` com esses nomes**. Efeito: scripts são
silently no-ops.

### 🔴 ALTA — gameplay afetado

| Callback | Script(s) | Efeito da ausência |
|----------|-----------|--------------------|
| `creatureOnAreaCombat` | `data/scripts/eventcallbacks/creature/on_area_combat.lua` | Bloqueio de protection-zone / no-logout não roda em AoE |
| `creatureOnCombat` | `data-global/scripts/quests/soul_war/eventcallback_on_combat_taint.lua` | Soul War taint damage não aplica |
| `playerOnBrowseField` | `data/scripts/eventcallbacks/player/on_browse_field.lua` | Browse field não customizado |
| `playerOnMoveItem` | `data-global/scripts/quests/bloody_tusks/breaking_in.lua` | Quest progression não detecta item moves |
| `playerOnRemoveCount` | `data/scripts/eventcallbacks/player/on_remove_count.lua` | Remove item count customization |
| `playerOnTradeAccept` | `data/scripts/eventcallbacks/player/on_trade_accept.lua` | Trade accept custom validation |
| `playerOnStorageUpdate` | `data/scripts/eventcallbacks/player/on_storage_update.lua` | Storage update triggers não rodam |
| `playerOnSoulSealsFight` | `data/scripts/eventcallbacks/player/on_soul_seals_fight.lua` | Soul War mechanics |

### 🟡 MÉDIA — UI / quality of life

| Callback | Script(s) | Efeito |
|----------|-----------|--------|
| `playerOnLookInShop` | `eventcallbacks/player/on_look_in_shop.lua` | Descrição extra de NPC shop |
| `playerOnLookInTrade` | `eventcallbacks/player/on_look_in_trade.lua` | Descrição extra em trade window |
| `playerOnRotateItem` | `eventcallbacks/player/on_rotate_item.lua` | Rotate item animation / validação |
| `playerOnWalk` | `data/scripts/talkactions/gm/afk.lua` | AFK detection (talkaction) |
| `partyOnDisband` | `eventcallbacks/party/on_disband.lua` | Party disband side-effects |
| `monsterPostDropLoot` | `eventcallbacks/monster/postdroploot_analyzer.lua` | Loot analyzer UI (pós-drop) |

### 🟢 BAIXA — infra / events raros

| Callback | Script(s) | Efeito |
|----------|-----------|--------|
| `mapOnLoad` | `soul_war/globalevent-ebb_and_flow_change_maps.lua` | Troca dinâmica de maps do Soul War no load |
| `playerOnThink` | `soul_war/eventcallback_on_combat_taint.lua` | Think loop por player (cuidado: high-frequency) |

## `unused_dispatch` — dispatchers sem script

Dois dispatchers no Rust mas nenhum script usa:

- `creatureOnTargetCombat` — `combat_system.rs:2294`
- `playerOnLookInBattleList` — `game.rs:8927`

**Não é bug**, podem ser prep para features futuras ou scripts em datapacks
de terceiros. Manter.

## Top Priority — Fixes

### Próxima sessão (batch 1 — gameplay)

1. **`creatureOnAreaCombat`** — chamar em `combat_system.rs` logo antes de
   aplicar damage em AoE (iterar spectators, dispatch para cada
   target). Assinatura esperada: `(creature, tileList, isAggressive)`.
2. **`creatureOnCombat`** — chamar no entrypoint do combat (antes do dano)
   com `(attacker, target, primaryDamage, primaryType, secondaryDamage, secondaryType)`.
3. **`playerOnMoveItem`** — chamar em `item_system.rs::handle_move_item`
   com `(player, item, count, fromPos, toPos, fromCylinder, toCylinder)`.
4. **`playerOnStorageUpdate`** — chamar em `player.set_storage_value()`
   com `(player, key, value, oldValue, currentFrameTime)`.
5. **`playerOnRemoveCount`** — chamar em `player.remove_item_count()`
   com `(player, item)`.

### Batch 2 — UI / quality of life

6. `playerOnLookInShop`, `playerOnLookInTrade`, `playerOnRotateItem`,
   `partyOnDisband`, `monsterPostDropLoot`, `playerOnBrowseField`,
   `playerOnTradeAccept`.

### Batch 3 — Soul War

7. `playerOnSoulSealsFight`, `playerOnThink`, `mapOnLoad` — dependem do
   Soul War estar ativo; priorizar quando implementar a quest.

### Batch 4 — GM tools

8. `playerOnWalk` — para o talkaction AFK do GM; implementar no
   `process_walk` em `movement.rs` com `(player, creature, fromPos, toPos)`.

## Arquivos relevantes

- **Dispatcher central:** `src/rust/lua/event_dispatch.rs:539`
  (`dispatch_event_callback`)
- **Registry setup:** `src/rust/lua/environment.rs:1947`
  (`register_event_callback`) — popula `__event_callbacks_by_name`
- **Dispatches existentes (Rust):**
  - `combat_system.rs:2294` → `creatureOnTargetCombat`
  - `combat_system.rs:3158` → `monsterOnDropLoot`
  - `game.rs:4395` → `playerOnRequestQuestLog`
  - `game.rs:4411` → `playerOnRequestQuestLine`
  - `game.rs:8782` → `playerOnLook`
  - `game.rs:8927` → `playerOnLookInBattleList`
- **Scripts Lua:** `data/scripts/eventcallbacks/**/*.lua` +
  `data-global/scripts/**/*.lua` (casos pontuais)
