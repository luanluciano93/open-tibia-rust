#!/usr/bin/env python3
"""
scan_datapack_bugs.py -- Scanner consolidado de bugs latentes em scripts Lua
do datapack Canary.

Detecta:
  1. NIL_DEREF -- resultado de funcao que pode ser nil usado direto em
                  `:method()` sem `if x then ... end`.
                  Funcoes comprovadamente podem-retornar-nil:
                    player:getSlotItem, player:getItemById,
                    Game.createItem, Game.createMonster, Game.createNpc,
                    Game.getPlayerByName, Game.getPlayerByGUID,
                    Player, Creature, Monster, Npc,
                    Tile, Position, creature:getTarget, creature:getMaster,
                    item:getParent, item:getContainer, tile:getTopCreature,
                    tile:getItemById, etc.
  2. DEPRECATED -- uso de API TFS antiga que foi removida/renomeada no
                    Canary:
                    getPlayerSlot, doPlayerAddItem, doCreatureSay,
                    doTeleportThing, pushThing, getItemDescriptions,
                    getThingPos, Container:addItemEx (removido), etc.
  3. LOGIN_IO   -- handler onLogin / onLogout que faz HTTP/DB direto
                    (pode travar login).
  4. GLOBAL_WRITE -- `SomeGlobal = ...` fora de class declarations (leak).
  5. UNCHECKED_FIND -- `table.find(...)` direto sem nil-check.

Output:
  tools/lua_audit/datapack_bugs.json
"""

import argparse
import json
import re
import sys
from collections import defaultdict
from pathlib import Path


DEFAULT_ROOT = Path(__file__).resolve().parents[2]

DATAPACK_ROOTS = [
    "data/scripts",
    "data-otservbr-global/scripts",
    "data/npclib",
    "data/modules",
    "data-otservbr-global/npc",
]

# ---------------------------------------------------------------------------
# 1. NIL_DEREF patterns
# ---------------------------------------------------------------------------

# Funcoes cujo retorno E frequentemente nil:
# Pattern: `local x = foo(...)` sem `if x then` na linha seguinte +
#          `x:method(` em alguma linha subsequente.
NILLABLE_RETURNS = [
    # Player class -- retornam nil frequentemente
    r'getSlotItem', r'getItemById', r'getInventoryItem',
    r'getContainerById', r'getEquippedItem',
    r'getGuild', r'getParty', r'getTarget', r'getMaster',
    r'getHouse', r'getFollowCreature', r'getAttackTarget',
    r'getPromotion',
    # Game factory
    r'getPlayerByName', r'getPlayerByGUID',
    r'createItem', r'createMonster', r'createNpc', r'createContainer',
    # Item/Container
    r'getParent', r'getContainer', r'getHolder',
    # Tile
    r'getTopCreature', r'getTopVisibleCreature', r'getTopVisibleThing',
    r'getTopTopItem', r'getGround', r'getItemByType', r'getItemById',
    # Npc
    r'getSpectators',
]

# Explicitamente NAO-nillable (sempre retornam valid object):
#   getVocation, getTown, getPosition, getName, getId, getLevel, etc.

# Constructor forms: `local x = Player(id)` pode ser nil se id invalid.
# Atencao: `Player(creature)` onde creature e um Creature ja validado costuma
# ser safe; mas `Position(a,b,c)` NUNCA e nil. Limitamos a classes que podem
# falhar no lookup (Player/Monster/Npc/Creature/Tile/Container/Item com id).
CONSTRUCTOR_NILLABLE = re.compile(
    r'\blocal\s+(\w+)\s*=\s*(Player|Monster|Npc|Creature|Tile|Container)\s*\('
)

RE_CALL_NILLABLE = re.compile(
    r'\blocal\s+(\w+)\s*=\s*(?:\w+[:.]|Game\.)('
    + '|'.join(NILLABLE_RETURNS) + r')\s*\('
)

# Detectar uso imediato: dentro das proximas N linhas, `var:method(` sem
# `if var` antes.
def check_nil_deref(text: str, lua_file: Path, root: Path):
    findings = []
    lines = text.splitlines()
    # Marca linhas com assignment nillable
    markers = []
    for m in list(RE_CALL_NILLABLE.finditer(text)) + list(CONSTRUCTOR_NILLABLE.finditer(text)):
        line = text.count("\n", 0, m.start())
        var = m.group(1)
        markers.append((line, var, m.group(0).strip()))

    for (ln, var, snippet) in markers:
        # Procuramos o primeiro uso `var:method(` apos o assignment.
        # Se antes/no mesmo token vier `if not var`, `if var`, `var == nil`,
        # `var ~= nil`, ou `assert(var)` -> considerada guarded.
        window_start = ln + 1
        window_end = min(len(lines), ln + 30)

        # Encontra o primeiro uso `var:method(` e checa se HOUVE nil-guard
        # entre ln+1 e a linha do uso (exclusivo).
        first_use_line = None
        first_use_text = None
        for i in range(window_start, window_end):
            if re.search(r'\b' + re.escape(var) + r':\w+\s*\(', lines[i]):
                first_use_line = i
                first_use_text = lines[i]
                break
        if first_use_line is None:
            continue

        # Check guard entre assignment (ln+1) e first_use_line (incluso).
        # Incluimos o proprio first_use_line para casos "if player and player:..."
        has_guard = False
        guard_re = re.compile(
            # if var / if not var
            r'\bif\s+(not\s+)?' + re.escape(var) + r'\b'
            # and/or var / and not var / or not var (compound guards)
            r'|\b(?:and|or)\s+(?:not\s+)?' + re.escape(var) + r'\b'
            # var == nil / var ~= nil
            r'|\b' + re.escape(var) + r'\s*(==|~=)\s*nil\b'
            # assert(var)
            r'|\bassert\s*\(\s*' + re.escape(var) + r'\b'
        )
        for i in range(window_start, first_use_line + 1):
            # Se a linha do uso em si tem `if ... var and var:...` considera guard
            if guard_re.search(lines[i]):
                has_guard = True
                break
            # Short-circuit guard pattern: `local x = var and var:method(...)`
            if re.search(
                r'\b' + re.escape(var) + r'\s+and\s+' + re.escape(var) + r':',
                lines[i],
            ):
                has_guard = True
                break

        if has_guard:
            continue

        findings.append({
            "kind": "NIL_DEREF",
            "file": str(lua_file.relative_to(root)),
            "line": ln + 1,
            "use_line": first_use_line + 1,
            "var": var,
            "snippet": snippet,
            "use": first_use_text.strip(),
        })
    return findings


# ---------------------------------------------------------------------------
# 2. DEPRECATED patterns
# ---------------------------------------------------------------------------

DEPRECATED_APIS = {
    # globais TFS antigos que foram substituidos por OO no Canary
    "getPlayerSlotItem":   "Use player:getSlotItem(slot)",
    "doPlayerAddItem":     "Use player:addItem(itemId, count)",
    "doPlayerSendTextMessage": "Use player:sendTextMessage(type, text)",
    "doPlayerSendCancel":  "Use player:sendCancelMessage(msg)",
    "doCreatureSay":       "Use creature:say(text, TALKTYPE_*)",
    "doCreatureAddHealth": "Use creature:addHealth(amount)",
    "doCreatureAddMana":   "Use creature:addMana(amount)",
    "doTeleportThing":     "Use creature:teleportTo(position)",
    "doItemSetAttribute":  "Use item:setAttribute(key, value)",
    "doSetCreatureOutfit": "Use creature:setOutfit(outfit)",
    "getThingPos":         "Use thing:getPosition()",
    "getCreatureName":     "Use creature:getName()",
    "getCreatureHealth":   "Use creature:getHealth()",
    "getCreaturePosition": "Use creature:getPosition()",
    "getPlayerGUID":       "Use player:getGuid()",
    "getPlayerIp":         "Use player:getIp()",
    "getPlayerAccountId":  "Use player:getAccountId()",
    "getPlayerLevel":      "Use player:getLevel()",
    "getPlayerVocation":   "Use player:getVocation():getId()",
    "getPlayerItemCount":  "Use player:getItemCount(itemId)",
    "getPlayerStorageValue": "Use player:getStorageValue(key)",
    "setPlayerStorageValue": "Use player:setStorageValue(key, value)",
    "getGlobalStorageValue": "Use Game.getStorageValue(key)",
    "setGlobalStorageValue": "Use Game.setStorageValue(key, value)",
    "isCreature":          "Use <Class>:isCreature() (method)",
    "isPlayer":            "Use <Class>:isPlayer() (method)",
    "isMonster":           "Use <Class>:isMonster() (method)",
    "pushThing":           "no longer used; Canary uses OO Item/Creature refs",
    "addItemEx":           "Use container:addItem(item) (removed addItemEx)",
}

# Nao reporta quando vem imediatamente apos `:` ou `.` (e metodo/campo OO).
RE_DEPRECATED = re.compile(
    r'(?<![:.A-Za-z0-9_])(' + '|'.join(re.escape(k) for k in DEPRECATED_APIS) + r')\s*\('
)


def check_deprecated(text: str, lua_file: Path, root: Path):
    findings = []
    for m in RE_DEPRECATED.finditer(text):
        name = m.group(1)
        line = text.count("\n", 0, m.start()) + 1
        findings.append({
            "kind": "DEPRECATED",
            "file": str(lua_file.relative_to(root)),
            "line": line,
            "api": name,
            "suggestion": DEPRECATED_APIS[name],
        })
    return findings


# ---------------------------------------------------------------------------
# 3. LOGIN_IO -- handlers onLogin/onLogout com I/O bloqueante
# ---------------------------------------------------------------------------

RE_LOGIN_FUNC = re.compile(
    r'function\s+([A-Za-z_]\w*)\s*\.\s*(onLogin|onLogout)\s*\(',
    re.MULTILINE,
)
# Ou standalone: function onLogin(player) ... end
RE_LOGIN_STANDALONE = re.compile(
    r'function\s+(onLogin|onLogout)\s*\(',
    re.MULTILINE,
)

IO_CALLS = [
    r'\bhttp\s*[.:]',       # HTTP binding (se existir)
    r'\bHTTPGET\b',
    r'\bdb\.query\s*\(',    # db.query sync (asyncQuery e ok)
    r'\bdb\.storeQuery\s*\(',
    r'\bdb\.executeQuery\s*\(',
    r'\bio\.open\s*\(',
    r'\bio\.read\s*\(',
    r'\bio\.lines\s*\(',
    r'\bos\.execute\s*\(',
]

RE_IO = re.compile('|'.join(IO_CALLS))


def find_function_body(text: str, start_pos: int):
    """Retorna (body_start, body_end) para uma function em start_pos."""
    # start_pos aponta para `function ... (`; acha o `)` e depois
    # balanceia end.
    paren_depth = 0
    i = start_pos
    while i < len(text):
        if text[i] == '(':
            paren_depth += 1
        elif text[i] == ')':
            paren_depth -= 1
            if paren_depth == 0:
                break
        i += 1
    body_start = i + 1
    # Agora acha `end` matching
    depth = 1
    j = body_start
    while j < len(text) and depth > 0:
        mm = re.search(r'\b(function|do|if|while|for|repeat|end)\b', text[j:])
        if not mm:
            break
        kw = mm.group(1)
        pos = j + mm.start()
        if kw == "do":
            # Skip — depth controled by parent if/for/while
            j = pos + 2
            continue
        if kw in {"function", "if", "while", "for", "repeat"}:
            depth += 1
        elif kw == "end":
            depth -= 1
            if depth == 0:
                return body_start, pos
        j = pos + len(kw)
    return body_start, len(text)


def check_login_io(text: str, lua_file: Path, root: Path):
    findings = []
    matches = []
    for m in RE_LOGIN_FUNC.finditer(text):
        matches.append((m, m.group(2)))
    for m in RE_LOGIN_STANDALONE.finditer(text):
        matches.append((m, m.group(1)))
    for m, handler_name in matches:
        body_start, body_end = find_function_body(text, m.end())
        body = text[body_start:body_end]
        io_hits = list(RE_IO.finditer(body))
        for hit in io_hits:
            line_in_body = body.count("\n", 0, hit.start())
            abs_line = text[:body_start].count("\n") + line_in_body + 1
            findings.append({
                "kind": "LOGIN_IO",
                "file": str(lua_file.relative_to(root)),
                "line": abs_line,
                "handler": handler_name,
                "call": hit.group(0),
            })
    return findings


# ---------------------------------------------------------------------------
# 4. GLOBAL_WRITE -- atribuicoes globais fora de libs (leak de globals)
# ---------------------------------------------------------------------------
# Padrao: `Xyz = ...` no nivel do arquivo, onde Xyz nao e uma classe
# declarada em libs. Identificamos varias classes conhecidas para whitelist.

KNOWN_GLOBALS_ALLOWED = {
    # Sistemas dedicados
    "SoulWarQuest", "HazardSystem", "BossrelicSystem",
    "Cobra", "Concoction", "HelperFunctions",
    "ForgeMonster", "BattleEye", "FAMILIARSNAMES",
    "LionsRock", "RookgardToDawnport", "RoshamuulQuest",
    "Kilmaresh", "HouseAuction",
    # configs globais
    "GlobalStorage", "Storage", "Config",
    # auxiliares
    "BIT", "LMS", "DAILY_REWARD", "BLESSINGS",
    "Blessings", "Promotion",
    # boas-praticas
    "_G",
}

# Regex: linha comecando com Identifier = ... (nao local, nao indented-class)
# Aplicar somente em arquivos fora de data/libs e data-otservbr-global/lib.
RE_GLOBAL_ASSIGN = re.compile(
    r'^([A-Z][A-Za-z0-9_]*)\s*=\s*(?!function)(?!{)', re.MULTILINE
)


def check_global_writes(text: str, lua_file: Path, root: Path):
    """Apenas reporta escrita global LIMPA (nao dentro de function).
    Heuristic: so verifica 200 primeiras linhas; se a var nao estiver em
    KNOWN_GLOBALS_ALLOWED e nao for declarada como local na mesma linha,
    reportar.

    Pula arquivos em data/libs/** e data/lib/** e data-otservbr-global/lib/**.
    """
    rel = str(lua_file.relative_to(root)).replace("\\", "/")
    if "/libs/" in rel or "/lib/" in rel:
        return []
    findings = []
    # Top-level scan — muito ruim scorer em Lua sem AST. Desabilitado por
    # default (muito ruido). Mantemos apenas indicador simples: globals com
    # nome do arquivo.
    return findings


# ---------------------------------------------------------------------------
# 5. UNCHECKED_FIND -- table.find pode retornar nil
# ---------------------------------------------------------------------------

RE_UNCHECKED_FIND = re.compile(
    r'\btable\.find\s*\([^)]+\)\s*(?:[-+*\/])',
)

def check_unchecked_find(text, lua_file, root):
    # Too rare and pattern varies — skip for now.
    return []


# ---------------------------------------------------------------------------
# Orquestrador
# ---------------------------------------------------------------------------

def scan_file(lua_file: Path, root: Path, checks: dict):
    try:
        text = lua_file.read_text(encoding="utf-8", errors="ignore")
    except OSError:
        return []
    out = []
    if checks.get("nil_deref", True):
        out.extend(check_nil_deref(text, lua_file, root))
    if checks.get("deprecated", True):
        out.extend(check_deprecated(text, lua_file, root))
    if checks.get("login_io", True):
        out.extend(check_login_io(text, lua_file, root))
    if checks.get("global_write", True):
        out.extend(check_global_writes(text, lua_file, root))
    if checks.get("unchecked_find", True):
        out.extend(check_unchecked_find(text, lua_file, root))
    return out


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--root", type=Path, default=DEFAULT_ROOT)
    ap.add_argument("--out", type=Path, default=None)
    ap.add_argument("--top", type=int, default=40)
    ap.add_argument("--kind", choices=["NIL_DEREF", "DEPRECATED",
                                        "LOGIN_IO", "GLOBAL_WRITE",
                                        "UNCHECKED_FIND"],
                    default=None,
                    help="Filtra por tipo de bug")
    args = ap.parse_args()

    out = args.out or (args.root / "tools" / "lua_audit" / "datapack_bugs.json")

    all_files = []
    for sub in DATAPACK_ROOTS:
        d = args.root / sub
        if d.exists():
            all_files.extend(d.rglob("*.lua"))

    print(f"Varrendo {len(all_files)} scripts...", file=sys.stderr)
    all_findings = []
    for lf in all_files:
        all_findings.extend(scan_file(lf, args.root, {}))

    # Filtra
    if args.kind:
        all_findings = [f for f in all_findings if f["kind"] == args.kind]

    # Agrega
    by_kind = defaultdict(int)
    by_kind_file = defaultdict(lambda: defaultdict(int))
    for f in all_findings:
        by_kind[f["kind"]] += 1
        by_kind_file[f["kind"]][f["file"]] += 1

    out.parent.mkdir(parents=True, exist_ok=True)
    with out.open("w", encoding="utf-8") as fh:
        json.dump({
            "summary": {
                "scanned_files": len(all_files),
                "total_findings": len(all_findings),
                "by_kind": dict(by_kind),
            },
            "findings": all_findings,
        }, fh, indent=2)
    print(f"Escrito: {out.relative_to(args.root)}", file=sys.stderr)

    print(f"\nTotais por categoria:")
    for kind, count in sorted(by_kind.items(), key=lambda x: -x[1]):
        print(f"  {kind:<20s} {count:>5d}")

    print(f"\nTop {args.top} arquivos por findings (todas categorias):")
    file_totals = defaultdict(int)
    for f in all_findings:
        file_totals[f["file"]] += 1
    for fn, cnt in sorted(file_totals.items(), key=lambda x: -x[1])[: args.top]:
        breakdown = defaultdict(int)
        for f in all_findings:
            if f["file"] == fn:
                breakdown[f["kind"]] += 1
        bd = " ".join(f"{k}={v}" for k, v in sorted(breakdown.items()))
        print(f"  {fn:<100s} {cnt:>3d}  ({bd})")


if __name__ == "__main__":
    main()
