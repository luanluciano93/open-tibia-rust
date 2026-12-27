#!/usr/bin/env python3
"""Gera tools/lua_audit/DATAPACK_AUDIT.md a partir dos JSONs dos scanners."""
import json
from collections import Counter
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
AUDIT = ROOT / "tools" / "lua_audit"

mb = json.load(open(AUDIT / "missing_bindings.json", encoding="utf-8"))
bugs = json.load(open(AUDIT / "datapack_bugs.json", encoding="utf-8"))
ae = json.load(open(AUDIT / "addEvent_closures.json", encoding="utf-8"))

dep_counter = Counter()
for f in bugs["findings"]:
    if f["kind"] == "DEPRECATED":
        dep_counter[f["api"]] += 1

nil_counter = Counter()
for f in bugs["findings"]:
    if f["kind"] == "NIL_DEREF":
        nil_counter[f["var"]] += 1

mb_top = [(f["class"], f["method"], f["usage_count"]) for f in mb["findings"][:15]]

lines = []
a = lines.append

a("# DATAPACK_AUDIT -- Auditoria automatizada dos scripts Lua")
a("")
a("Auditoria estatica dos 5.325+ scripts Lua do datapack Canary (`data/` +")
a("`data-otservbr-global/`) para detectar bugs latentes antes que gerem")
a("runtime errors em producao.")
a("")

a("## Scanners")
a("")
a("| Scanner | Categorias | Output |")
a("|---------|------------|--------|")
a("| `scan_datapack_bugs.py` | NIL_DEREF, DEPRECATED, LOGIN_IO | `datapack_bugs.json` |")
a("| `scan_missing_bindings.py` | Metodos chamados sem impl | `missing_bindings.json` |")
a("| `scan_addEvent_closures.py` | Captura userdata em addEvent | `addEvent_closures.json` |")
a("")

a("## Resumo executivo")
a("")
a(f"- **{bugs['summary']['scanned_files']:,}** scripts Lua varridos")
a(f"- **{bugs['summary']['by_kind'].get('NIL_DEREF',0):,}** findings NIL_DEREF")
a(f"- **{bugs['summary']['by_kind'].get('DEPRECATED',0):,}** findings DEPRECATED")
a(f"- **{ae['summary']['flagged']}** closures `addEvent` suspeitas (userdata capture)")
a(f"- **{mb['summary']['unique_missing']:,}** metodos chamados sem impl (catalogo)")
a("")
a("> Os numeros incluem falsos positivos conhecidos; priorize por frequencia.")
a("")

a("## 1. NIL_DEREF")
a("")
a("`x:method()` em resultado de funcao nillable sem guard (`if x then` /")
a("`assert(x)` / `x and x:...`).")
a("")
a("Funcoes consideradas nillable: `getSlotItem`, `getItemById`, `getTarget`,")
a("`getMaster`, `getParent`, `getContainer`, `getTopCreature`, `getPlayerByName`,")
a("`getPlayerByGUID`, `createItem`, `createMonster`, `createNpc`,")
a("`getHouse`, `getPromotion`, `getGuild`, `getParty`, etc.")
a("Constructors: `Player(x)`, `Monster(x)`, `Npc(x)`, `Creature(x)`, `Tile(x)`,")
a("`Container(x)` (lookup por id/uid).")
a("")
a("### Top 10 variaveis por ocorrencias")
a("")
a("| Var | Ocorr. | Contexto tipico |")
a("|-----|--------|-----------------|")
contexts = {
    "player":      "local player = Player(creature) sem validar que creature vira Player",
    "destination": "Position sintetica — quase sempre valida",
    "tile":        "Tile(pos):getItemById(x) — getItemById retorna nil se item nao existir",
    "vocation":    "player:getVocation() — raro nil na pratica",
    "monster":     "Game.createMonster — nil para nome invalido/bloqueado",
    "target":      "creature:getTarget() — sempre pode ser nil",
    "master":      "creature:getMaster() — nil p/ creatures top-level",
    "reward":      "reward chest lookup — nil se vazio",
    "item":        "getSlotItem/getItemById — nil se slot vazio",
    "pos":         "Position assembled — normalmente valido",
}
for v, cnt in nil_counter.most_common(10):
    a(f"| `{v}` | {cnt} | {contexts.get(v, '-')} |")
a("")

a("## 2. DEPRECATED")
a("")
a("APIs globais do TFS 1.x removidas/OO-ficadas no Canary. Chamar causa")
a("`attempt to call a nil value` em runtime.")
a("")
a("### Breakdown por API")
a("")
a("| API | Ocorr. | Substituir por |")
a("|-----|--------|----------------|")
suggestions = {
    "setPlayerStorageValue": "player:setStorageValue(key, value)",
    "getPlayerStorageValue": "player:getStorageValue(key)",
    "doTeleportThing":       "creature:teleportTo(position)",
    "doPlayerAddItem":       "player:addItem(itemId, count)",
    "doPlayerSendCancel":    "player:sendCancelMessage(msg)",
    "getPlayerItemCount":    "player:getItemCount(itemId)",
    "getGlobalStorageValue": "Game.getStorageValue(key)",
    "setGlobalStorageValue": "Game.setStorageValue(key, value)",
    "doCreatureSay":         "creature:say(text, TALKTYPE_*)",
    "getPlayerLevel":        "player:getLevel()",
    "getPlayerGUID":         "player:getGuid()",
    "getPlayerAccountId":    "player:getAccountId()",
    "addItemEx":             "container:addItem(item)",
    "doSetCreatureOutfit":   "creature:setOutfit(outfit)",
    "getThingPos":           "thing:getPosition()",
}
for api, cnt in dep_counter.most_common(15):
    a(f"| `{api}` | {cnt} | `{suggestions.get(api, 'ver scan_datapack_bugs.py')}` |")
a("")
a("### Arquivos mais problematicos (DEPRECATED)")
a("")
a("| Arquivo | DEPRECATED count |")
a("|---------|------------------|")
file_dep = Counter()
for f in bugs["findings"]:
    if f["kind"] == "DEPRECATED":
        file_dep[f["file"]] += 1
for fn, cnt in file_dep.most_common(10):
    a(f"| `{fn.replace(chr(92),'/')}` | {cnt} |")
a("")

a("## 3. addEvent + userdata capture")
a("")
a("O mesmo padrao que causou o bug da `soul_war.lua`: o closure captura um")
a("userdata como upvalue (Position, Item, Monster, Creature); apos o delay,")
a("o objeto pode ter sido coletado/destruido -> `attempt to index a nil value`")
a("ou silently noop.")
a("")
a("### Fix recomendado")
a("")
a("```lua")
a("-- PERIGOSO:")
a("local position = creature:getPosition()")
a("addEvent(function()")
a("    position:sendMagicEffect(CONST_ME_POFF)  -- position pode ser GC'd")
a("end, 1000)")
a("")
a("-- SEGURO (snapshot de primitivos):")
a("local x, y, z = position.x, position.y, position.z")
a("addEvent(function(px, py, pz)")
a("    Position(px, py, pz):sendMagicEffect(CONST_ME_POFF)")
a("end, 1000, x, y, z)")
a("```")
a("")
a("### Severidade HIGH (userdata transiente)")
a("")
a("| Arquivo:linha | Var (classe) : metodos |")
a("|---------------|----------------------|")
for f in ae["findings"]:
    for cap in f["captures"]:
        if cap["max_severity"] == "HIGH":
            fn = f["file"].replace("\\", "/")
            methods = "/".join(cap["methods"][:3])
            if len(cap["methods"]) > 3:
                methods += "..."
            a(f"| `{fn}:{f['line']}` | `{cap['var']}` ({cap['cls']}): `{methods}` |")
a("")

a("## 4. Metodos ausentes")
a("")
a("Metodos `var:method()` ou `Class.method()` em scripts que nao existem nem no")
a("Rust (`src/rust/lua/`) nem nas libs Lua (`data/libs/**`).")
a("")
a("> **Caveat**: `coverage_matrix.py` mapeia `npc_functions.rs` -> classe `Npc`,")
a("> entao `NpcType.register` / `NpcType.speechBubble` aparecem como faltantes")
a("> (mas sao registrados na pratica). Esse e um bug do coverage_matrix.py,")
a("> nao dos scripts — sera necessario inspecao manual.")
a("")
a("### Top 15 (unfiltered)")
a("")
a("| Classe.metodo | Usos | Status provavel |")
a("|---------------|------|-----------------|")
status_hint = {
    ("NpcType", "register"):           "FALSE POS (impl npc_functions.rs)",
    ("NpcType", "speechBubble"):       "FALSE POS (impl npc_functions.rs)",
    ("NpcType", "addDialogOptions"):   "pode faltar",
    ("Tile",    "transform"):          "revisar tile_functions.rs",
    ("NetworkMessage", "addByte"):     "revisar network_functions.rs",
    ("Item",    "register"):           "global Item.register p/ Actions?",
    ("EventCallback", "register"):     "revisar",
    ("Creature","decay"):              "provavel gap real",
    ("Item",    "aid"):                "campo nao-metodo (false pos)",
    ("Item",    "id"):                 "campo nao-metodo (false pos)",
    ("Combat",  "id"):                 "campo nao-metodo (false pos)",
    ("Combat",  "type"):               "campo nao-metodo (false pos)",
    ("Action",  "type"):               "campo nao-metodo (false pos)",
    ("Weapon",  "getType"):            "revisar weapon_functions.rs",
    ("Tile",    "isPlayer"):           "revisar (existe Tile.isPlayer?)",
}
for cls, method, usage in mb_top:
    hint = status_hint.get((cls, method), "revisar")
    a(f"| `{cls}.{method}` | {usage} | {hint} |")
a("")

a("## 5. Recomendacoes de triagem")
a("")
a("Ordem sugerida:")
a("")
a("1. **addEvent HIGH captures** (24 casos): maior probabilidade de causar")
a("   runtime error observavel. Corrigir caso-a-caso com snapshot de primitivos.")
a("   Concentrados em: Dangerous Depth, Cults of Tibia, Grimvale, Paradox Tower,")
a("   Soul War.")
a("2. **DEPRECATED `setPlayerStorageValue`/`getPlayerStorageValue`** (~71 casos):")
a("   consertar pontualmente OU criar shim global em `data/libs/compat/`.")
a("3. **NIL_DEREF `target`/`master`/`item`/`reward`**: sempre reais, ~40 casos.")
a("4. **NIL_DEREF `player` em NPC**: baixa prioridade (na pratica creature ja")
a("   foi validado pelo callback dispatcher), mas adicionar `if player` ajuda.")
a("5. **Metodos ausentes com uso >=30**: revisar tool_matrix e impl se gap real.")
a("")

a("## 6. Integracao com CI futuro")
a("")
a("```yaml")
a("# .github/workflows/lua-audit.yml (proposto)")
a("- name: Lua audit baseline")
a("  run: |")
a("    python tools/lua_audit/coverage_matrix.py")
a("    python tools/lua_audit/scan_datapack_bugs.py")
a("    python tools/lua_audit/scan_addEvent_closures.py --severity HIGH")
a("    python tools/lua_audit/scan_missing_bindings.py --min-usage 5")
a("    # TODO: check_regression.py que compara JSON com baseline commitado")
a("```")
a("")

a("## 7. JSON output files")
a("")
a("- `tools/lua_audit/datapack_bugs.json`")
a("- `tools/lua_audit/addEvent_closures.json`")
a("- `tools/lua_audit/missing_bindings.json`")
a("")
a("## 8. Cheat sheet")
a("")
a("```bash")
a("# scan tudo")
a("python tools/lua_audit/scan_datapack_bugs.py --top 20")
a("python tools/lua_audit/scan_addEvent_closures.py --severity HIGH")
a("python tools/lua_audit/scan_missing_bindings.py --min-usage 5")
a("")
a("# filtros")
a("python tools/lua_audit/scan_datapack_bugs.py --kind DEPRECATED --top 40")
a("python tools/lua_audit/scan_datapack_bugs.py --kind NIL_DEREF --top 40")
a("```")
a("")

text = "\n".join(lines)
(AUDIT / "DATAPACK_AUDIT.md").write_text(text, encoding="utf-8")
print(f"wrote {len(text)} bytes -> {AUDIT / 'DATAPACK_AUDIT.md'}")
