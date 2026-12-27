# lua/ — VM Lua, Bindings e Event System

> **Parte do sistema de documentacao do projeto.** Ver tambem: `CLAUDE.md` (raiz) | `plan.md` (roadmap) | Atualizar este arquivo apos cada mudanca no modulo.

VM Lua (mlua), proxies UserData, dispatcher de eventos, bindings de classes do datapack. **59.528 LOC, 44 arquivos**. **2659 bindings** cobertos pelos test scripts (auditoria via `tools/lua_audit/`).

## Estrutura

| Arquivo | LOC | Funcao |
|---------|----:|--------|
| `refs.rs` | 12.972 | UserData proxies (LuaPlayerRef, LuaCreatureRef, LuaMonsterRef, LuaNpcRef, LuaItemRef, LuaTileRef, LuaItemTypeRef, LuaMonsterTypeRef, etc.) — fonte de verdade dos metodos `:foo()` |
| `environment.rs` | 3.141 | Setup VM: globals, class registration, enum injection, datapack load order, modules.xml |
| `event_dispatch.rs` | 2.714 | Event callbacks (onLogin/Death/Say/Move/Equip/...) + module recvbyte registry |
| `runtime_bindings.rs` | 1.309 | Bindings injetados pos-startup (sobrescrevem defaults do datapack quando necessario) |
| `world_bridge.rs` | 222 | Helpers para chamar o tick thread a partir do Lua |
| `events.rs` | 104 | Event type tags |
| `macros.rs` | 65 | `lua_nil_index_fallback!` + `lua_getters!` — gera boilerplate de UserData |
| `mod.rs` | 18 | re-exports |

### `functions/` (36 arquivos, 38.983 LOC)

Cada arquivo cobre uma classe do datapack. Os principais por tamanho:

| Arquivo | LOC | Cobre |
|---------|----:|-------|
| `item_functions.rs` | 3.461 | Item + ItemType methods (transform, owner, attributes, serialize) |
| `global_functions.rs` | 3.358 | Global funcs (doAreaCombat, addEvent, broadcast, getStorage, etc.) |
| `player_functions.rs` | 2.289 | Player methods (extras alem de `refs.rs`) |
| `position_functions.rs` | 2.188 | Position userdata + arithmetic + helpers |
| `game_functions.rs` | 2.104 | Game class methods (broadcast, getSpectators, setStorage) |
| `npc_functions.rs` | 1.959 | NPC + NpcType methods |
| `combat_functions.rs` | 1.886 | Combat registration, area effects, formula bindings |
| `network_functions.rs` | 1.632 | LuaNetworkMessage (read-only) + OutputMessage (write + sendToPlayer) |
| `spell_functions.rs` | 1.394 | Spell class registration |
| `loot_functions.rs` | 1.283 | Loot table builders |
| `house_functions.rs` | 1.283 | House class |
| `zone_functions.rs` | 1.254 | Zone class |
| `monsterspell_functions.rs` | 1.252 | MonsterSpell builder |
| `guild_functions.rs` | 1.222 | Guild + Party constructors |
| `action_functions.rs` | 1.152 | Action class + dispatch |
| `container_functions.rs` | 1.007 | Container methods |
| `db_functions.rs` | 953 | db.query/asyncQuery, DbResultSet cursor |
| `moveevent_functions.rs` | 945 | MoveEvent class |
| `config_functions.rs` | 940 | configManager bindings |
| `creatureevent_functions.rs` | 892 | CreatureEvent class + register |
| `talkaction_functions.rs` | 861 | TalkAction class |
| `creature_functions.rs` | 817 | Creature methods |
| `vocation_functions.rs` | 814 | Vocation class |
| `itemtype_functions.rs` | 770 | ItemType-specific methods |
| `globalevent_functions.rs` | 728 | GlobalEvent class |
| `imbuement_functions.rs` | 678 | Imbuement bindings |
| `condition_lua_functions.rs` | 541 | Condition class + setParameter |
| `monster_functions.rs` | 504 | Monster + MonsterType methods |
| `modalwindow_functions.rs` | 204 | ModalWindow class |
| `tile_functions.rs` | 172 | Tile methods |
| `weapon_functions.rs` | 130 | Weapon class |
| `teleport_functions.rs` | 101 | Teleport item helpers |
| `charm_functions.rs` | 63 | Charm getters |
| `town_functions.rs` | 62 | Town class |
| `mount_functions.rs` | 45 | Mount lookup |
| `mod.rs` | 39 | re-exports |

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

**Nao cascatear para `_G.Creature`**: defaults em `data/libs/functions/creature.lua` retornam `false` explicito (ex: `function Creature.isPlayer() return false end`), conflitando com o nil do warn. Subclass overrides vao em `_G.Player`/`_G.Monster`/`_G.Npc` diretamente.

### Defensive type-check overrides

Apos o datapack carregar, `main.rs` injeta:

```lua
function Player.isPlayer(self) return true end
function Player.isMonster(self) return false end
-- ... similar para Monster, Npc
```

Protege contra regressao se alguem re-adicionar Creature inheritance.

### Module system

`data/modules/modules.xml` + `onRecvbyte(player, msg, byte)` permite scripts handler opcodes C2S (GameStore, Daily Reward, Quest Track, Hirelings, Cults).

- `environment.rs::load_modules()` parse XML, carrega scripts, registra handlers em `__registered_modules`
- `event_dispatch.rs::dispatch_module_recvbyte()` resolve handler + cooldown per-player/opcode
- `event_dispatch.rs::register_module_recvbyte` popula `MODULE_RECVBYTE_OPCODES: Mutex<Option<HashSet<u8>>>` consultado pela parse layer
- `parse.rs::ModuleRecvbyte` variant captura raw bytes para opcodes ambiguos (0xD3 SetOutfit vs hireling)
- `network_functions.rs::LuaNetworkMessage` wrapper read-only (getByte/getU16/getU32/getString/getDouble/getPosition)
- `network_functions.rs::OutputMessage::sendToPlayer` envia bytes via `WorldToPlayerMessage::RawMessage`

Opcodes registrados: GameStore (0xE8/0xE9/0xEF/0xFA-0xFE), Quest Track (0xD0), Cults (0x0F, sem dispatch ativo), Daily Reward (0xD8-0xDA), Hirelings (0xD3 com routing condicional).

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
7. **Condition params**: keys 12-16 (SOULGAIN/SOULTICKS/MIN/MAX/STARTVALUE) persistem em `Condition::soul_gain/soul_ticks/min_damage/max_damage/start_damage`. SUBID (45) tambem persiste. `addCondition` chama `to_runtime_condition()` para que params fluam ate `creature.conditions`.
8. **Lua errors NUNCA escondidos** — sempre logar com arquivo, linha, stack trace.
9. **Builtins (`string`, `table`, `debug`, `KV`)** sao SKIP em test_lua_bindings via `LUA_BUILTIN_MODULES` set. Nao tratar como bindings missing.
10. **`Player:findHirelingLamp()`** retorna `0` (i64) quando ausente, NAO nil — paridade C++ (scripts comparam com `if id == 0 then`).

## Defaults aceitos (nao causam bugs)

- `ShopModule`, `TravelModule`, `Topic`, `Pronouns`, `Hazard`, `Game.getEventCallbacks` — defaults intencionais; fluxo real esta em outro path.
- `debug` library — fallback seguro.
- `Monster.getStorageValue/setStorageValue` — monstros nao tem storage nativo.

## Gaps documentados (sem exploit)

- `Item.serializeAttributes` retorna string vazia em alguns paths — reward boss DB save pode perder atributos custom (path principal usa serialize_attr_canary).
- `Item.getParent/getTopParent` retornam nil — container hierarchy queries falham.
- `sendModalDialog` binding nao existe — quest UI com choices quebrada.

## Regras

1. **5.489 scripts Lua carregam** (data/ + data-otservbr-global/) — load errors sempre logados com path completo.
2. **Adicionar binding novo**: preferir `refs.rs` se for metodo em UserData; `functions/<X>_functions.rs` se for class-level.
3. **Nao chamar tick thread sincrono do Lua** — usar `world_bridge.rs` helpers ou `addEvent`.
