#!/usr/bin/env python3
"""
scan_addEvent_closures.py -- Detecta o padrao perigoso que causou o bug da
soul_war: `addEvent(closure, delay)` onde o closure captura userdata por
upvalue e usa `:method()` depois do GC potencialmente coletar o objeto.

Padrao perigoso:
    local position = creature:getPosition()
    addEvent(function()
        position:sendMagicEffect(CONST_ME_POFF)  -- FALHA: position pode
    end, 1000)                                   -- estar coletado

Padrao seguro:
    local x, y, z = position.x, position.y, position.z
    addEvent(function()
        Position(x, y, z):sendMagicEffect(CONST_ME_POFF)
    end, 1000)

Tambem detecta variantes onde o userdata e passado como argumento (safe,
pois `addEvent` captura) mas dentro do closure se faz `:method()` em algo
que NAO foi passado — indicando que foi capturado por upvalue.

Heuristicas:
  1. Localiza `addEvent(function(...)` ate o matching `end, ...)`.
  2. Coleta parametros do closure (safe — passados via queue).
  3. Coleta vars usadas como `var:method()` dentro do body.
  4. Para cada `var`:
     - Se var e parametro -> safe
     - Se var e global (Player, Game, Creature, ...) -> safe
     - Se var e nome-lower que parece userdata (position, creature, item,
       monster, player, ...) e NAO esta na lista de parametros -> CAPTURA.
  5. Reporta CAPTURA.

NOTA: heuristica e conservadora — usa VARIABLE_CLASS_MAP para decidir "parece
userdata". Pode haver falsos positivos se o upvalue for do tipo Player que
persiste (Player objetos sao resilvered a cada tick).
"""

import argparse
import json
import re
import sys
from collections import defaultdict
from pathlib import Path


sys.path.insert(0, str(Path(__file__).parent))
from scan_bindings import VARIABLE_CLASS_MAP


DEFAULT_ROOT = Path(__file__).resolve().parents[2]

DATAPACK_ROOTS = [
    "data/scripts",
    "data-otservbr-global/scripts",
    "data/npclib",
    "data/modules",
]

# Tipos de userdata transientes (podem ser GC'd ou destruidos antes do tick
# do addEvent). Monster/NPC sao particularmente perigosos (morrem).
# Player e Creature costumam ser mais resilientes mas ainda podem sair
# (logout/GMs invisiveis/desconexao).
TRANSIENT_USERDATA_CLASSES = {
    "Position",    # construida via getPosition() — userdata efemero
    "Tile",        # pointer no mapa — muda
    "Item",        # pode decair/ser consumido
    "Container",
    "Monster",     # pode morrer
    "Npc",         # NPC
    "NPC",
    "Creature",    # pode morrer/logout
}

PLAYER_CLASSES = {"Player"}  # tambem risco (logout), mas menos agudo

# Utilidades
def find_matching_end(text, start_pos):
    """Dado `function(...)` em start_pos, acha o `end` matching.
    Retorna index APOS o `end`, ou -1 se nao encontrou.

    Respeita nesting de function/do/if/while/for/repeat.
    """
    openers = re.compile(r'\b(function|do|if|while|for|repeat)\b')
    closers = re.compile(r'\b(end|until)\b')
    depth = 1  # ja entramos em uma function
    i = start_pos
    # string/comment skipping (simplified)
    n = len(text)
    while i < n:
        c = text[i]
        # Skip comments
        if c == '-' and i + 1 < n and text[i+1] == '-':
            # block comment?
            if i + 3 < n and text[i+2:i+4] == "[[":
                end = text.find("]]", i+4)
                if end == -1:
                    return -1
                i = end + 2
                continue
            # line comment
            nl = text.find("\n", i)
            i = n if nl == -1 else nl + 1
            continue
        # Skip strings (simplified — nao suporta long strings)
        if c == '"' or c == "'":
            quote = c
            i += 1
            while i < n and text[i] != quote:
                if text[i] == '\\':
                    i += 2
                else:
                    i += 1
            i += 1
            continue
        # Match keywords
        # We only match word boundaries
        if c.isalpha() or c == '_':
            # Read word
            j = i
            while j < n and (text[j].isalnum() or text[j] == '_'):
                j += 1
            word = text[i:j]
            if word in {"function", "do", "if", "while", "for", "repeat"}:
                # `elseif` doesn't open — but `if` does. `do` after `for`/`while`
                # would double-count. Conservative: treat each opener as +1.
                # But we must NOT double for `for ... do` — skip `do` if preceded
                # by end-of-`for`. Too complex; accept slight overcount.
                if word == "do":
                    # check previous non-whitespace token is `then`/`=`/`)` on
                    # same structure — simplest: only treat `do` as opener if
                    # we're NOT inside a for/while header. Skip to avoid false
                    # balance errors: treat `do` as no-op (since `end` closes
                    # enclosing for/while already counted).
                    i = j
                    continue
                if word == "function":
                    # Skip anon function header `function(...)` or named
                    depth += 1
                    i = j
                    continue
                if word in {"if", "while", "for", "repeat"}:
                    depth += 1
                    i = j
                    continue
            elif word == "end":
                depth -= 1
                if depth == 0:
                    return j
                i = j
                continue
            elif word == "until":
                # closes `repeat`
                depth -= 1
                if depth == 0:
                    return j
                i = j
                continue
            else:
                i = j
                continue
        i += 1
    return -1


RE_ADDEVENT = re.compile(r'\baddEvent\s*\(\s*function\s*\(')


def extract_params(header):
    """Extrai os nomes dos parametros de `function(a, b, c)` header."""
    # header e o texto imediatamente apos `function(`
    # Achamos o `)` matching.
    depth = 1
    i = 0
    while i < len(header) and depth > 0:
        if header[i] == '(':
            depth += 1
        elif header[i] == ')':
            depth -= 1
            if depth == 0:
                break
        i += 1
    if depth != 0:
        return [], 0
    inner = header[:i]
    params = [p.strip() for p in inner.split(",") if p.strip()]
    # Remove `...`
    params = [p for p in params if p != "..."]
    return params, i + 1


RE_METHOD_CALL_IN_BODY = re.compile(r'\b(\w+):([A-Za-z_]\w*)\s*\(')


def line_of(text, pos):
    return text.count("\n", 0, pos) + 1


def scan_file(lua_file: Path, root: Path):
    text = lua_file.read_text(encoding="utf-8", errors="ignore")
    findings = []

    for m in RE_ADDEVENT.finditer(text):
        fn_header_start = m.end()  # logo apos `function(`
        params, after_paren = extract_params(text[fn_header_start:])
        body_start = fn_header_start + after_paren
        body_end = find_matching_end(text, body_start)
        if body_end == -1:
            continue
        body = text[body_start:body_end]

        # Tambem pegamos argumentos passados ao addEvent apos o `end`:
        # addEvent(function(...) ... end, delay, argA, argB)
        # Procuramos o `,` apos `end` e ate `)` matching
        after_end = text[body_end:]
        # Simple parse: skip whitespace, expect ',', then args until ')'
        tail_match = re.match(r'\s*,\s*[^,)]+(?:,\s*([^)]*))?\)', after_end)
        passed_args = set()
        if tail_match and tail_match.group(1):
            raw = tail_match.group(1)
            # split by comma respecting depth
            depth = 0
            buf = ""
            parts = []
            for c in raw:
                if c in "({[":
                    depth += 1
                elif c in ")}]":
                    depth -= 1
                if c == "," and depth == 0:
                    parts.append(buf.strip())
                    buf = ""
                    continue
                buf += c
            if buf.strip():
                parts.append(buf.strip())
            # Os args sao expressoes Lua; so capturamos identifiers simples
            for p in parts:
                mid = re.match(r'^([A-Za-z_]\w*)$', p)
                if mid:
                    passed_args.add(mid.group(1))

        # Vars seguras:
        #   - parametros do closure
        #   - declaradas localmente dentro do body (local x = ...)
        #   - nomes globais conhecidos (Player, Game, ...)
        safe = set(params)
        for lm in re.finditer(r'\blocal\s+([A-Za-z_]\w*(?:\s*,\s*[A-Za-z_]\w*)*)', body):
            for var in lm.group(1).split(","):
                safe.add(var.strip())
        safe |= {"Player", "Game", "Creature", "Monster", "Position", "Item",
                 "Tile", "Container", "Spell", "Combat", "Condition",
                 "NpcType", "MonsterType", "ItemType", "ModalWindow",
                 "Npc", "NPC", "Vocation", "House", "Party", "Guild",
                 "Teleport", "Zone", "KV", "Hireling", "Encounter",
                 "self", "logger", "print", "next", "pairs", "ipairs",
                 "string", "table", "math", "os", "io", "debug",
                 "tostring", "tonumber", "type", "error", "assert",
                 "pcall", "xpcall", "rawget", "rawset", "setmetatable",
                 "getmetatable", "unpack", "require", "Storage",
                 "GlobalStorage", "configManager", "db", "bit", "bit32",
                 "Blessings", "SoulWarQuest", "RookgardToDawnport",
                 "HelperFunctions", "ConcoctionHelpers"}

        # Detectar chamadas perigosas dentro do body
        local_captures = defaultdict(list)
        for mc in RE_METHOD_CALL_IN_BODY.finditer(body):
            var, method = mc.group(1), mc.group(2)
            if var in safe:
                continue
            if var in passed_args:
                # Foi passado como arg -> safe (mas addEvent ainda pode ter
                # captado copia antiga — marcar como low-severity NO-OP)
                continue
            # Heuristica de tipo
            cls = VARIABLE_CLASS_MAP.get(var)
            if cls in TRANSIENT_USERDATA_CLASSES:
                severity = "HIGH"
            elif cls in PLAYER_CLASSES:
                severity = "MEDIUM"
            else:
                # Nao sabemos — pode ser tabela Lua, numero, etc. Skip a menos
                # que o nome bata padroes comuns de userdata.
                lower = var.lower()
                if any(kw in lower for kw in
                       ("pos", "creature", "monster", "npc", "item",
                        "tile", "player", "target", "boss")):
                    severity = "LOW"
                    cls = cls or "?"
                else:
                    continue
            local_captures[var].append({
                "method": method,
                "line_in_body": body.count("\n", 0, mc.start()) + 1,
                "cls": cls or "?",
                "severity": severity,
            })

        if local_captures:
            findings.append({
                "file": str(lua_file.relative_to(root)),
                "line": line_of(text, m.start()),
                "params": params,
                "passed_args": sorted(passed_args),
                "captures": [
                    {
                        "var": var,
                        "cls": refs[0]["cls"],
                        "max_severity": max(r["severity"] for r in refs),
                        "methods": list({r["method"] for r in refs}),
                        "count": len(refs),
                    }
                    for var, refs in local_captures.items()
                ],
            })
    return findings


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--root", type=Path, default=DEFAULT_ROOT)
    ap.add_argument("--out", type=Path, default=None)
    ap.add_argument("--severity", choices=["LOW", "MEDIUM", "HIGH"],
                    default="MEDIUM",
                    help="Minimo severity a reportar (LOW inclui palpites)")
    ap.add_argument("--top", type=int, default=40)
    args = ap.parse_args()

    out = args.out or (args.root / "tools" / "lua_audit" / "addEvent_closures.json")

    all_files = []
    for sub in DATAPACK_ROOTS:
        d = args.root / sub
        if d.exists():
            all_files.extend(d.rglob("*.lua"))

    print(f"Varrendo {len(all_files)} scripts...", file=sys.stderr)
    all_findings = []
    for lf in all_files:
        try:
            fnd = scan_file(lf, args.root)
            all_findings.extend(fnd)
        except Exception as e:
            print(f"erro em {lf}: {e}", file=sys.stderr)

    rank = {"LOW": 0, "MEDIUM": 1, "HIGH": 2}
    min_rank = rank[args.severity]

    # Filtra
    filtered = []
    for f in all_findings:
        high = max([rank[c["max_severity"]] for c in f["captures"]], default=-1)
        if high >= min_rank:
            f["_max_rank"] = high
            filtered.append(f)
    filtered.sort(key=lambda f: (-f["_max_rank"], f["file"], f["line"]))

    out.parent.mkdir(parents=True, exist_ok=True)
    with out.open("w", encoding="utf-8") as fh:
        json.dump({
            "summary": {
                "scanned_files": len(all_files),
                "total_addEvent_closures": len(all_findings),
                "flagged": len(filtered),
                "min_severity": args.severity,
            },
            "findings": [{k: v for k, v in f.items() if not k.startswith("_")}
                         for f in filtered],
        }, fh, indent=2)

    print(f"Escrito: {out.relative_to(args.root)}", file=sys.stderr)

    # Stdout top
    print(f"\nTop {args.top} addEvent captures suspeitos ({args.severity}+):\n")
    for f in filtered[: args.top]:
        highs = ", ".join(
            f"{c['var']}({c['cls']}):{'/'.join(c['methods'])} [{c['max_severity']}]"
            for c in f["captures"]
        )
        print(f"  {f['file']}:{f['line']}  {highs}")


if __name__ == "__main__":
    main()
