# DATAPACK_AUDIT -- Auditoria automatizada dos scripts Lua

Auditoria estatica dos 5.634 scripts Lua do datapack (`data/` +
`data-global/`) para detectar bugs latentes antes que gerem
runtime errors em producao.

## Scanners

| Scanner | Categorias | Output |
|---------|------------|--------|
| `scan_datapack_bugs.py` | NIL_DEREF, DEPRECATED, LOGIN_IO | `datapack_bugs.json` |
| `scan_missing_bindings.py` | Metodos chamados sem impl | `missing_bindings.json` |
| `scan_addEvent_closures.py` | Captura userdata em addEvent | `addEvent_closures.json` |

## Resumo executivo

- **3,756** scripts Lua varridos
- **754** findings NIL_DEREF
- **84** findings DEPRECATED
- **41** closures `addEvent` suspeitas (userdata capture)
- **885** metodos chamados sem impl (catalogo)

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
| `player` | 654 | local player = Player(creature) sem validar que creature vira Player |
| `tile` | 15 | Tile(pos):getItemById(x) — getItemById retorna nil se item nao existir |
| `item` | 5 | getSlotItem/getItemById — nil se slot vazio |
| `monster` | 5 | Game.createMonster — nil para nome invalido/bloqueado |
| `reward` | 5 | reward chest lookup — nil se vazio |
| `items` | 4 | - |
| `teleport` | 3 | - |
| `guild` | 3 | - |
| `target` | 2 | creature:getTarget() — sempre pode ser nil |
| `container` | 2 | - |

## 2. DEPRECATED

APIs globais do TFS 1.x removidas/OO-ficadas no Crystal. Chamar causa
`attempt to call a nil value` em runtime.

### Breakdown por API

| API | Ocorr. | Substituir por |
|-----|--------|----------------|
| `getPlayerStorageValue` | 16 | `player:getStorageValue(key)` |
| `setPlayerStorageValue` | 15 | `player:setStorageValue(key, value)` |
| `doTeleportThing` | 13 | `creature:teleportTo(position)` |
| `doPlayerSendCancel` | 9 | `player:sendCancelMessage(msg)` |
| `getPlayerItemCount` | 8 | `player:getItemCount(itemId)` |
| `setGlobalStorageValue` | 6 | `Game.setStorageValue(key, value)` |
| `getGlobalStorageValue` | 6 | `Game.getStorageValue(key)` |
| `doPlayerAddItem` | 5 | `player:addItem(itemId, count)` |
| `getPlayerLevel` | 3 | `player:getLevel()` |
| `doCreatureSay` | 2 | `creature:say(text, TALKTYPE_*)` |
| `getPlayerGUID` | 1 | `player:getGuid()` |

### Arquivos mais problematicos (DEPRECATED)

| Arquivo | DEPRECATED count |
|---------|------------------|
| `data-global/scripts/actions/worldchanges/the_mummys_curse/horestis_jars.lua` | 25 |
| `data-global/npc/broken_servant_sentry.lua` | 16 |
| `data-global/npc/karith.lua` | 8 |
| `data-global/npc/atrad.lua` | 8 |
| `data-global/npc/lynda.lua` | 4 |
| `data-global/npc/frosty.lua` | 3 |
| `data-global/npc/gnommander.lua` | 3 |
| `data-global/scripts/quests/raging_mage_tower/creaturescripts_energized_raging_mage_kill.lua` | 2 |
| `data-global/scripts/quests/raging_mage_tower/creaturescripts_yielothax_kill.lua` | 2 |
| `data-global/npc/jorge.lua` | 2 |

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
| `data-global/scripts/actions/other/special_firework_rocket.lua:142` | `item` (Item): `remove` |
| `data-global/scripts/actions/other/special_firework_rocket.lua:142` | `position` (Position): `sendMagicEffect` |
| `data-global/scripts/quests/a_pirates_tail_quest/creaturescripts_catkillerHealth.lua:23` | `creature` (Creature): `teleportTo/setMoveLocked/getPosition` |
| `data-global/scripts/quests/candia_bosses/sugar_daddy_teleports.lua:63` | `spec` (Creature): `check/removePlayers/clearCreaturesCache...` |
| `data-global/scripts/quests/cults_of_tibia/creaturescripts_splash.lua:6` | `creature` (Creature): `getMaxHealth/say/addHealth...` |
| `data-global/scripts/quests/dangerous_depth/actions_crude_lava_pump.lua:25` | `item` (Item): `transform` |
| `data-global/scripts/quests/dangerous_depth/actions_crude_lava_pump.lua:43` | `item` (Item): `transform` |
| `data-global/scripts/quests/dangerous_depth/actions_crude_lava_pump.lua:61` | `item` (Item): `transform` |
| `data-global/scripts/quests/dangerous_depth/actions_lever_barrel.lua:98` | `item` (Item): `remove` |
| `data-global/scripts/quests/dangerous_depth/actions_using_crystals.lua:442` | `teleport` (Item): `remove` |
| `data-global/scripts/quests/dangerous_depth/actions_using_crystals.lua:477` | `teleport` (Item): `remove` |
| `data-global/scripts/quests/dangerous_depth/actions_using_crystals.lua:512` | `teleport` (Item): `remove` |
| `data-global/scripts/quests/dangerous_depth/creaturescripts_the_baron_from_below.lua:18` | `monster` (Monster): `say` |
| `data-global/scripts/quests/dangerous_depth/creaturescripts_the_baron_from_below.lua:23` | `monster` (Monster): `setType/addHealth/getHealth` |
| `data-global/scripts/quests/feaster_of_souls/actions_portal_minis_feaster.lua:102` | `spec` (Creature): `check/removePlayers/clearCreaturesCache...` |
| `data-global/scripts/quests/grave_danger/actions_sir_baeloc_sir_nictros_lever.lua:27` | `nictros` (Creature): `say` |
| `data-global/scripts/quests/grave_danger/actions_sir_baeloc_sir_nictros_lever.lua:33` | `baeloc` (Creature): `say` |
| `data-global/scripts/quests/grave_danger/actions_sir_baeloc_sir_nictros_lever.lua:33` | `nictros` (Creature): `teleportTo` |
| `data-global/scripts/quests/grimvale/actions_portal_minis_ancient_feud.lua:119` | `spec` (Creature): `check/removePlayers/clearCreaturesCache...` |
| `data-global/scripts/quests/grimvale/actions_portal_minis_grimvale.lua:127` | `spec` (Creature): `check/removePlayers/clearCreaturesCache...` |
| `data-global/scripts/quests/kilmaresh/actions_portal_minis_kilmaresh.lua:101` | `spec` (Creature): `check/removePlayers/clearCreaturesCache...` |
| `data-global/scripts/quests/lions_rock/actions_lions_rock.lua:89` | `item` (Item): `transform` |
| `data-global/scripts/quests/no_rest_for_the_wicked/arbaziloth_fight.lua:353` | `monster` (Monster): `getName/remove/registerEvent...` |
| `data-global/scripts/quests/no_rest_for_the_wicked/miniboss.lua:44` | `boss` (Monster): `remove/getPosition` |
| `data-global/scripts/quests/others/actions_fire_bug.lua:148` | `item` (Item): `isItem/remove` |
| `data-global/scripts/quests/rotten_blood_quest/rotten_blood_boss_mechanics.lua:206` | `creature` (Creature): `isPlayer/getName/isMonster` |
| `data-global/scripts/quests/rotten_blood_quest/rotten_blood_boss_mechanics.lua:206` | `centerPos` (Position): `sendMagicEffect/sendMonsterSay` |
| `data-global/scripts/quests/rotten_blood_quest/rotten_blood_boss_mechanics.lua:224` | `creature` (Creature): `isPlayer/getName/isMonster` |
| `data-global/scripts/quests/rotten_blood_quest/rotten_blood_boss_mechanics.lua:224` | `centerPos` (Position): `sendMagicEffect` |
| `data-global/scripts/quests/rotten_blood_quest/rotten_blood_boss_mechanics.lua:269` | `creature` (Creature): `getName/isMonster` |
| `data-global/scripts/quests/rotten_blood_quest/teleport_step_event.lua:96` | `specCreature` (Creature): `getName/isMonster` |
| `data-global/scripts/quests/rotten_blood_quest/teleport_step_event.lua:126` | `specCreature` (Creature): `getName/isMonster` |
| `data-global/scripts/quests/rotten_blood_quest/teleport_step_event.lua:126` | `spectator` (Creature): `isPlayer/kv/getCondition` |
| `data-global/scripts/quests/soul_war/soul_war_mechanics.lua:1040` | `position` (Position): `increaseNecromaticMegalomaniaStrength` |
| `data-global/scripts/quests/the_cursed_crystal/actions_MedusaOil.lua:24` | `stone` (Item): `transform` |
| `data-global/scripts/quests/the_cursed_crystal/actions_Ointment.lua:18` | `stone` (Item): `transform` |
| `data-global/scripts/quests/the_paradox_tower/action_third_floor_lever.lua:17` | `item` (Item): `transform` |
| `data-global/scripts/spells/monster/doctor_marrow_explosion.lua:56` | `spectator` (Creature): `isPlayer` |
| `data-global/scripts/spells/monster/glooth_fairy_healing.lua:12` | `creature` (Creature): `addHealth/getPosition` |
| `data-global/scripts/spells/monster/lisa_heal.lua:13` | `creature` (Creature): `say/addHealth/getPosition` |
| `data-global/scripts/spells/monster/plagueroot_teleport.lua:72` | `creature` (Creature): `getPosition` |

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
| `MonsterType.register` | 1880 | revisar |
| `Combat.setParameter` | 1733 | revisar |
| `NpcType.register` | 1154 | FALSE POS (impl npc_functions.rs) |
| `Spell.name` | 905 | revisar |
| `Player.teleportTo` | 869 | revisar |
| `Player.addItem` | 792 | revisar |
| `Position.sendMagicEffect` | 764 | revisar |
| `Condition.setParameter` | 745 | revisar |
| `Combat.execute` | 732 | revisar |
| `Player.removeItem` | 717 | revisar |
| `Spell.needLearn` | 683 | revisar |
| `Creature.getPosition` | 609 | revisar |
| `Spell.isAggressive` | 579 | revisar |
| `Item.transform` | 571 | revisar |
| `Combat.setArea` | 517 | revisar |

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
