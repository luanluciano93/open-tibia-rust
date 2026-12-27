# DATAPACK_AUDIT -- Auditoria automatizada dos scripts Lua

Auditoria estatica dos 5.325+ scripts Lua do datapack Canary (`data/` +
`data-otservbr-global/`) para detectar bugs latentes antes que gerem
runtime errors em producao.

## Scanners

| Scanner | Categorias | Output |
|---------|------------|--------|
| `scan_datapack_bugs.py` | NIL_DEREF, DEPRECATED, LOGIN_IO | `datapack_bugs.json` |
| `scan_missing_bindings.py` | Metodos chamados sem impl | `missing_bindings.json` |
| `scan_addEvent_closures.py` | Captura userdata em addEvent | `addEvent_closures.json` |

## Resumo executivo

- **3,469** scripts Lua varridos
- **709** findings NIL_DEREF
- **133** findings DEPRECATED
- **27** closures `addEvent` suspeitas (userdata capture)
- **140** metodos chamados sem impl (catalogo)

> Os numeros incluem falsos positivos conhecidos; priorize por frequencia.

## 1. NIL_DEREF

`x:method()` em resultado de funcao nillable sem guard (`if x then` /
`assert(x)` / `x and x:...`).

Funcoes consideradas nillable: `getSlotItem`, `getItemById`, `getTarget`,
`getMaster`, `getParent`, `getContainer`, `getTopCreature`, `getPlayerByName`,
`getPlayerByGUID`, `createItem`, `createMonster`, `createNpc`,
`getHouse`, `getPromotion`, `getGuild`, `getParty`, etc.
Constructors: `Player(x)`, `Monster(x)`, `Npc(x)`, `Creature(x)`, `Tile(x)`,
`Container(x)` (lookup por id/uid).

### Top 10 variaveis por ocorrencias

| Var | Ocorr. | Contexto tipico |
|-----|--------|-----------------|
| `player` | 605 | local player = Player(creature) sem validar que creature vira Player |
| `tile` | 17 | Tile(pos):getItemById(x) — getItemById retorna nil se item nao existir |
| `monster` | 7 | Game.createMonster — nil para nome invalido/bloqueado |
| `reward` | 5 | reward chest lookup — nil se vazio |
| `item` | 4 | getSlotItem/getItemById — nil se slot vazio |
| `items` | 4 | - |
| `target` | 3 | creature:getTarget() — sempre pode ser nil |
| `teleport` | 3 | - |
| `guild` | 3 | - |
| `boss` | 2 | - |

## 2. DEPRECATED

APIs globais do TFS 1.x removidas/OO-ficadas no Canary. Chamar causa
`attempt to call a nil value` em runtime.

### Breakdown por API

| API | Ocorr. | Substituir por |
|-----|--------|----------------|
| `setPlayerStorageValue` | 36 | `player:setStorageValue(key, value)` |
| `getPlayerStorageValue` | 35 | `player:getStorageValue(key)` |
| `doTeleportThing` | 14 | `creature:teleportTo(position)` |
| `doPlayerAddItem` | 10 | `player:addItem(itemId, count)` |
| `doPlayerSendCancel` | 9 | `player:sendCancelMessage(msg)` |
| `getPlayerItemCount` | 9 | `player:getItemCount(itemId)` |
| `getGlobalStorageValue` | 6 | `Game.getStorageValue(key)` |
| `setGlobalStorageValue` | 6 | `Game.setStorageValue(key, value)` |
| `doCreatureSay` | 4 | `creature:say(text, TALKTYPE_*)` |
| `getPlayerLevel` | 3 | `player:getLevel()` |
| `getPlayerGUID` | 1 | `player:getGuid()` |

### Arquivos mais problematicos (DEPRECATED)

| Arquivo | DEPRECATED count |
|---------|------------------|
| `data-otservbr-global/npc/rottin_wood.lua` | 39 |
| `data-otservbr-global/scripts/actions/worldchanges/the_mummys_curse/horestis_jars.lua` | 25 |
| `data-otservbr-global/npc/broken_servant_sentry.lua` | 16 |
| `data-otservbr-global/scripts/quests/rottin_wood_and_married_men/actions_trap.lua` | 9 |
| `data-otservbr-global/npc/atrad.lua` | 8 |
| `data-otservbr-global/npc/karith.lua` | 8 |
| `data-otservbr-global/npc/lynda.lua` | 4 |
| `data-otservbr-global/npc/frosty.lua` | 3 |
| `data-otservbr-global/npc/gnommander.lua` | 3 |
| `data-otservbr-global/scripts/quests/raging_mage_tower/creaturescripts_energized_raging_mage_kill.lua` | 2 |

## 3. addEvent + userdata capture

O mesmo padrao que causou o bug da `soul_war.lua`: o closure captura um
userdata como upvalue (Position, Item, Monster, Creature); apos o delay,
o objeto pode ter sido coletado/destruido -> `attempt to index a nil value`
ou silently noop.

### Fix recomendado

```lua
-- PERIGOSO:
local position = creature:getPosition()
addEvent(function()
    position:sendMagicEffect(CONST_ME_POFF)  -- position pode ser GC'd
end, 1000)

-- SEGURO (snapshot de primitivos):
local x, y, z = position.x, position.y, position.z
addEvent(function(px, py, pz)
    Position(px, py, pz):sendMagicEffect(CONST_ME_POFF)
end, 1000, x, y, z)
```

### Severidade HIGH (userdata transiente)

| Arquivo:linha | Var (classe) : metodos |
|---------------|----------------------|
| `data-otservbr-global/scripts/actions/other/special_firework_rocket.lua:142` | `item` (Item): `remove` |
| `data-otservbr-global/scripts/actions/other/special_firework_rocket.lua:142` | `position` (Position): `sendMagicEffect` |
| `data-otservbr-global/scripts/quests/cults_of_tibia/creaturescripts_splash.lua:6` | `creature` (Creature): `getMaxHealth/say/addHealth...` |
| `data-otservbr-global/scripts/quests/dangerous_depth/actions_crude_lava_pump.lua:25` | `item` (Item): `transform` |
| `data-otservbr-global/scripts/quests/dangerous_depth/actions_crude_lava_pump.lua:43` | `item` (Item): `transform` |
| `data-otservbr-global/scripts/quests/dangerous_depth/actions_crude_lava_pump.lua:61` | `item` (Item): `transform` |
| `data-otservbr-global/scripts/quests/dangerous_depth/actions_lever_barrel.lua:98` | `item` (Item): `remove` |
| `data-otservbr-global/scripts/quests/dangerous_depth/actions_using_crystals.lua:442` | `teleport` (Item): `remove` |
| `data-otservbr-global/scripts/quests/dangerous_depth/actions_using_crystals.lua:477` | `teleport` (Item): `remove` |
| `data-otservbr-global/scripts/quests/dangerous_depth/actions_using_crystals.lua:512` | `teleport` (Item): `remove` |
| `data-otservbr-global/scripts/quests/dangerous_depth/creaturescripts_the_baron_from_below.lua:18` | `monster` (Monster): `say` |
| `data-otservbr-global/scripts/quests/dangerous_depth/creaturescripts_the_baron_from_below.lua:23` | `monster` (Monster): `setType/addHealth/getHealth` |
| `data-otservbr-global/scripts/quests/feaster_of_souls/actions_portal_minis_feaster.lua:102` | `spec` (Creature): `removePlayers/check/setOnlyPlayer...` |
| `data-otservbr-global/scripts/quests/grimvale/actions_portal_minis_ancient_feud.lua:119` | `spec` (Creature): `removePlayers/check/setOnlyPlayer...` |
| `data-otservbr-global/scripts/quests/grimvale/actions_portal_minis_grimvale.lua:127` | `spec` (Creature): `removePlayers/check/setOnlyPlayer...` |
| `data-otservbr-global/scripts/quests/kilmaresh_quest/actions_portal_minis_kilmaresh.lua:101` | `spec` (Creature): `removePlayers/check/setOnlyPlayer...` |
| `data-otservbr-global/scripts/quests/lions_rock/actions_lions_rock.lua:89` | `item` (Item): `transform` |
| `data-otservbr-global/scripts/quests/the_cursed_crystal/actions_MedusaOil.lua:24` | `stone` (Item): `transform` |
| `data-otservbr-global/scripts/quests/the_cursed_crystal/actions_Ointment.lua:18` | `stone` (Item): `transform` |
| `data-otservbr-global/scripts/quests/the_paradox_tower/action_third_floor_lever.lua:17` | `item` (Item): `transform` |
| `data-otservbr-global/scripts/spells/monster/doctor_marrow_explosion.lua:56` | `spectator` (Creature): `isPlayer` |
| `data-otservbr-global/scripts/spells/monster/glooth_fairy_healing.lua:12` | `creature` (Creature): `addHealth/getPosition` |
| `data-otservbr-global/scripts/spells/monster/lisa_heal.lua:13` | `creature` (Creature): `say/addHealth/getPosition` |
| `data-otservbr-global/scripts/spells/monster/plagueroot_teleport.lua:72` | `creature` (Creature): `getPosition` |

## 4. Metodos ausentes

Metodos `var:method()` ou `Class.method()` em scripts que nao existem nem no
Rust (`src/rust/lua/`) nem nas libs Lua (`data/libs/**`).

> **Caveat**: `coverage_matrix.py` mapeia `npc_functions.rs` -> classe `Npc`,
> entao `NpcType.register` / `NpcType.speechBubble` aparecem como faltantes
> (mas sao registrados na pratica). Esse e um bug do coverage_matrix.py,
> nao dos scripts — sera necessario inspecao manual.

### Top 15 (unfiltered)

| Classe.metodo | Usos | Status provavel |
|---------------|------|-----------------|
| `NpcType.register` | 1072 | FALSE POS (impl npc_functions.rs) |
| `NpcType.speechBubble` | 101 | FALSE POS (impl npc_functions.rs) |
| `Tile.transform` | 80 | revisar tile_functions.rs |
| `NetworkMessage.addByte` | 58 | revisar network_functions.rs |
| `Item.register` | 51 | global Item.register p/ Actions? |
| `Creature.decay` | 38 | provavel gap real |
| `EventCallback.register` | 30 | revisar |
| `Npc.openShopWindowTable` | 29 | revisar |
| `Npc.getRemainingShopCategories` | 28 | revisar |
| `NpcType.addDialogOptions` | 26 | pode faltar |
| `Npc.parseBank` | 26 | revisar |
| `Npc.parseGuildBank` | 26 | revisar |
| `Npc.parseBankMessages` | 26 | revisar |
| `Tile.setActionId` | 21 | revisar |
| `Item.aid` | 17 | campo nao-metodo (false pos) |

## 5. Recomendacoes de triagem

Ordem sugerida:

1. **addEvent HIGH captures** (24 casos): maior probabilidade de causar
   runtime error observavel. Corrigir caso-a-caso com snapshot de primitivos.
   Concentrados em: Dangerous Depth, Cults of Tibia, Grimvale, Paradox Tower,
   Soul War.
2. **DEPRECATED `setPlayerStorageValue`/`getPlayerStorageValue`** (~71 casos):
   consertar pontualmente OU criar shim global em `data/libs/compat/`.
3. **NIL_DEREF `target`/`master`/`item`/`reward`**: sempre reais, ~40 casos.
4. **NIL_DEREF `player` em NPC**: baixa prioridade (na pratica creature ja
   foi validado pelo callback dispatcher), mas adicionar `if player` ajuda.
5. **Metodos ausentes com uso >=30**: revisar tool_matrix e impl se gap real.

## 6. Integracao com CI futuro

```yaml
# .github/workflows/lua-audit.yml (proposto)
- name: Lua audit baseline
  run: |
    python tools/lua_audit/coverage_matrix.py
    python tools/lua_audit/scan_datapack_bugs.py
    python tools/lua_audit/scan_addEvent_closures.py --severity HIGH
    python tools/lua_audit/scan_missing_bindings.py --min-usage 5
    # TODO: check_regression.py que compara JSON com baseline commitado
```

## 7. JSON output files

- `tools/lua_audit/datapack_bugs.json`
- `tools/lua_audit/addEvent_closures.json`
- `tools/lua_audit/missing_bindings.json`

## 8. Cheat sheet

```bash
# scan tudo
python tools/lua_audit/scan_datapack_bugs.py --top 20
python tools/lua_audit/scan_addEvent_closures.py --severity HIGH
python tools/lua_audit/scan_missing_bindings.py --min-usage 5

# filtros
python tools/lua_audit/scan_datapack_bugs.py --kind DEPRECATED --top 40
python tools/lua_audit/scan_datapack_bugs.py --kind NIL_DEREF --top 40
```
