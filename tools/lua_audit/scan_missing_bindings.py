#!/usr/bin/env python3
"""
scan_missing_bindings.py -- Detecta scripts Lua chamando metodos/funcoes que
nao existem nem no Rust (refs.rs/functions) nem nas libs Lua (data/libs/**).

Fontes:
  1. IMPLEMENTADOS no Rust: usa tools/lua_audit/coverage_matrix.json (gerado
     por coverage_matrix.py).
  2. DEFINIDOS em Lua libs: varre data/libs/** e data-otservbr-global/lib/**
     procurando padroes:
        Class.method = function(...)
        Class:method = function(...)
        function Class.method(...)
        function Class:method(...)
        ClassMeta.__index = function(...)  (presenca do __index)
     Tambem captura class tables via `Class = {}` e monkey-patches.
  3. USO no datapack: varre todos scripts Lua e localiza chamadas
        var:method(...)
        Class.method(...)
     Heuristica de classe vem de VARIABLE_CLASS_MAP (scan_bindings.py).

Output:
  tools/lua_audit/missing_bindings.json  -- JSON estruturado
  stdout                                 -- top 50 metodos ausentes por uso

NOTA: ha falsos positivos conhecidos (tabelas Lua de dados, structs ad-hoc).
      Use --min-usage N para filtrar ruidos.
"""

import argparse
import json
import os
import re
import sys
from collections import defaultdict
from pathlib import Path


# Importa as heuristicas do scan_bindings.py (mesmo diretorio)
sys.path.insert(0, str(Path(__file__).parent))
try:
    from scan_bindings import (
        VARIABLE_CLASS_MAP,
        STATIC_CLASSES,
        CONSTRUCTORS,
    )
except ImportError as e:
    print(f"FATAL: nao conseguiu importar scan_bindings.py: {e}", file=sys.stderr)
    sys.exit(1)


DEFAULT_ROOT = Path(__file__).resolve().parents[2]


# ---------------------------------------------------------------------------
# Catalogo Lua libs
# ---------------------------------------------------------------------------

# `Class.method = function(` ou `function Class.method(` ou `function Class:method(`
RE_LUA_METHOD_ASSIGN = re.compile(
    r'\b([A-Z][A-Za-z0-9_]*)\s*[.:]\s*([A-Za-z_][A-Za-z0-9_]*)\s*=\s*function\b'
)
RE_LUA_METHOD_DEF = re.compile(
    r'\bfunction\s+([A-Z][A-Za-z0-9_]*)\s*[.:]\s*([A-Za-z_][A-Za-z0-9_]*)\s*\('
)

# Classes meta via setmetatable(Class, { __index = ... }) implicam herança
RE_LUA_CLASS_INHERIT = re.compile(
    r'setmetatable\s*\(\s*([A-Z][A-Za-z0-9_]*)\s*,\s*\{\s*__index\s*=\s*([A-Z][A-Za-z0-9_]*)'
)

# Detectar "Class = Class or {}" ou "Class = {}"
RE_LUA_CLASS_DECL = re.compile(
    r'^\s*([A-Z][A-Za-z0-9_]*)\s*=\s*(?:\1\s*or\s*)?\{'
)

LUA_LIB_ROOTS = [
    "data/libs",
    "data/lib",
    "data-otservbr-global/lib",
]


def scan_lua_libs(root: Path):
    """Varre libs Lua e retorna dict { class: set(methods) }, dict { class: parent }."""
    methods = defaultdict(set)
    inheritance = {}
    known_classes = set()
    for sub in LUA_LIB_ROOTS:
        d = root / sub
        if not d.exists():
            continue
        for lua_file in d.rglob("*.lua"):
            try:
                text = lua_file.read_text(encoding="utf-8", errors="ignore")
            except OSError:
                continue
            for m in RE_LUA_METHOD_ASSIGN.finditer(text):
                cls, mname = m.group(1), m.group(2)
                methods[cls].add(mname)
                known_classes.add(cls)
            for m in RE_LUA_METHOD_DEF.finditer(text):
                cls, mname = m.group(1), m.group(2)
                methods[cls].add(mname)
                known_classes.add(cls)
            for m in RE_LUA_CLASS_INHERIT.finditer(text):
                child, parent = m.group(1), m.group(2)
                inheritance[child] = parent
                known_classes.add(child)
                known_classes.add(parent)
            for m in RE_LUA_CLASS_DECL.finditer(text):
                known_classes.add(m.group(1))
    # Propagacao de heranca: se Child herda de Parent, Child acesso a Parent.methods
    def resolve(cls, depth=0):
        if depth > 8:
            return methods.get(cls, set())
        if cls not in inheritance:
            return methods.get(cls, set())
        parent_methods = resolve(inheritance[cls], depth + 1)
        return methods.get(cls, set()) | parent_methods

    resolved = {cls: resolve(cls) for cls in known_classes}
    return resolved, inheritance, known_classes


# ---------------------------------------------------------------------------
# Catalogo Rust (via coverage_matrix.json)
# ---------------------------------------------------------------------------

def load_rust_catalog(coverage_path: Path):
    """Le coverage_matrix.json e retorna dict { class: set(methods) }."""
    with coverage_path.open(encoding="utf-8") as f:
        data = json.load(f)
    impl = defaultdict(set)
    for row in data["rows"]:
        if row.get("impl"):
            impl[row["class"]].add(row["method"])
    return impl


# ---------------------------------------------------------------------------
# Heranca Rust conhecida (espelha refs.rs)
# ---------------------------------------------------------------------------

RUST_INHERITANCE = {
    "Player": "Creature",
    "Monster": "Creature",
    "Npc": "Creature",
    "Container": "Item",
    "Teleport": "Item",
}

# Alias de classes (heuristica VAR_CLASS_MAP usa caps diferentes do catalogo)
CLASS_ALIASES = {
    "NPC": "Npc",
    "NPCtype": "NpcType",
    "NPCType": "NpcType",
    "Npctype": "NpcType",
    "npc": "Npc",
}


def normalize_class(cls):
    return CLASS_ALIASES.get(cls, cls)


def resolve_class_methods(cls, rust_impl, lua_resolved):
    """Une Rust + Lua libs com heranca Rust."""
    out = set(rust_impl.get(cls, ()))
    out |= lua_resolved.get(cls, set())
    parent = RUST_INHERITANCE.get(cls)
    while parent:
        out |= rust_impl.get(parent, set())
        out |= lua_resolved.get(parent, set())
        parent = RUST_INHERITANCE.get(parent)
    return out


# ---------------------------------------------------------------------------
# Scan datapack
# ---------------------------------------------------------------------------

RE_METHOD_CALL = re.compile(r'\b(\w+):([A-Za-z_]\w*)\s*\(')
RE_STATIC_CALL = re.compile(
    r'\b(' + '|'.join(re.escape(c) for c in STATIC_CLASSES) + r')\.([A-Za-z_]\w*)\s*\('
)

# Assignment simples: var = Player(...), var = Game.getPlayerByName(...)
# Usado para refinar heuristica de classe sem full AST.
RE_ASSIGN_CONSTR = re.compile(
    r'\blocal\s+(\w+)\s*=\s*(' + '|'.join(re.escape(c) for c in CONSTRUCTORS) + r')\s*\('
)

DATAPACK_ROOTS = [
    "data/scripts",
    "data-otservbr-global/scripts",
    "data/npclib",
    "data/events",
    "data/modules",
    "data/chatchannels",
    "data-otservbr-global/npc",
    "data-otservbr-global/monster",
    "data-otservbr-global/startup",
    "data-otservbr-global/world",
]

LINE_OF_CACHE = {}

def line_of(text, pos):
    return text.count("\n", 0, pos) + 1


def classify_var(var, text_up_to, fallback=None):
    """Best-effort guess da classe de `var` baseado em VARIABLE_CLASS_MAP + local assigns."""
    cls = VARIABLE_CLASS_MAP.get(var)
    if cls and cls != "_dynamic":
        return cls
    # Procura "local var = Class(" recente no texto
    # (olha os 2000 chars imediatamente antes da chamada para perf)
    window = text_up_to[-2000:]
    matches = list(re.finditer(
        r'\blocal\s+' + re.escape(var) + r'\s*=\s*([A-Z]\w*)\s*\(', window
    ))
    if matches:
        return matches[-1].group(1)
    # "var = Game.getPlayerByName(...)" / "var = player:getTarget()"
    ga = list(re.finditer(
        r'\b' + re.escape(var) + r'\s*=\s*Game\.(getPlayerByName|getPlayerByGUID|getPlayerById)\b',
        window,
    ))
    if ga:
        return "Player"
    gm = list(re.finditer(
        r'\b' + re.escape(var) + r'\s*=\s*Game\.(createMonster)\b', window
    ))
    if gm:
        return "Monster"
    gi = list(re.finditer(
        r'\b' + re.escape(var) + r'\s*=\s*Game\.(createItem)\b', window
    ))
    if gi:
        return "Item"
    return fallback


# Classes comuns que NAO sao bindings (sao tabelas/configs do datapack)
IGNORED_CLASSES = {
    "string", "table", "math", "os", "io", "debug",
    "_dynamic", "_global", None,
    # Infra-datapack, nao sao classes Rust:
    "KeywordNode", "FocusModule", "KV", "Encounter", "Hireling",
    "NpcHandler", "KeywordHandler", "Bank", "Webhook",
    # Enums e tabelas:
    "BIT", "PROMOTION", "RANK", "Concoction", "ForgeMonster",
    "FAMILIARS", "DAILY_REWARD", "BLESSINGS", "HAZARD",
    "LMS", "STATE", "Config",
}


def is_interesting_class(cls):
    return cls and cls not in IGNORED_CLASSES


def scan_datapack(root: Path, rust_impl, lua_resolved):
    """Varre scripts e retorna list of findings."""
    findings = []
    all_files = []
    for sub in DATAPACK_ROOTS:
        d = root / sub
        if d.exists():
            all_files.extend(d.rglob("*.lua"))

    # Pre-resolve cache: classe -> known methods
    resolved_cache = {}

    def known(cls):
        if cls not in resolved_cache:
            resolved_cache[cls] = resolve_class_methods(cls, rust_impl, lua_resolved)
        return resolved_cache[cls]

    for lua_file in all_files:
        try:
            text = lua_file.read_text(encoding="utf-8", errors="ignore")
        except OSError:
            continue

        # Chamadas estaticas Class.method()
        for m in RE_STATIC_CALL.finditer(text):
            cls, method = m.group(1), m.group(2)
            cls = normalize_class(cls)
            if method in {"new", "__index", "__newindex", "__tostring"}:
                continue
            if not is_interesting_class(cls):
                continue
            if method not in known(cls):
                findings.append({
                    "file": str(lua_file.relative_to(root)),
                    "line": line_of(text, m.start()),
                    "class": cls,
                    "method": method,
                    "kind": "static",
                    "snippet": text[max(0, m.start()-20):m.end()+30].strip().replace("\n", " "),
                })

        # Chamadas de instancia var:method()
        for m in RE_METHOD_CALL.finditer(text):
            var, method = m.group(1), m.group(2)
            # Pule keywords e parents:
            if var in {"self", "table", "string", "math", "io", "os", "debug", "bit", "bit32",
                       "coroutine", "package", "next", "print", "tostring", "tonumber",
                       "return", "function", "local", "then", "do", "end", "if", "else"}:
                continue
            cls = classify_var(var, text[:m.start()])
            cls = normalize_class(cls)
            if not is_interesting_class(cls):
                continue
            if method in {"new", "__index", "__newindex", "__tostring"}:
                continue
            # String/table methods que sao native Lua (false positives quando
            # var nome colide com heuristica de classe, ex. `message:lower()`):
            if method in {
                "lower", "upper", "gsub", "gmatch", "match", "find",
                "byte", "char", "format", "len", "rep", "reverse", "sub",
                "insert", "remove", "concat", "sort", "unpack", "pack",
                "pairs", "ipairs",
            }:
                continue
            if method not in known(cls):
                findings.append({
                    "file": str(lua_file.relative_to(root)),
                    "line": line_of(text, m.start()),
                    "class": cls,
                    "method": method,
                    "kind": "instance",
                    "var": var,
                    "snippet": text[max(0, m.start()-20):m.end()+30].strip().replace("\n", " "),
                })
    return findings


# ---------------------------------------------------------------------------
# Main
# ---------------------------------------------------------------------------

def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--root", type=Path, default=DEFAULT_ROOT)
    ap.add_argument("--coverage", type=Path, default=None,
                    help="Path para coverage_matrix.json (default: tools/lua_audit/coverage_matrix.json)")
    ap.add_argument("--out", type=Path, default=None)
    ap.add_argument("--min-usage", type=int, default=1,
                    help="Suprime findings com <N usos totais")
    ap.add_argument("--top", type=int, default=50)
    args = ap.parse_args()

    coverage = args.coverage or (args.root / "tools" / "lua_audit" / "coverage_matrix.json")
    out = args.out or (args.root / "tools" / "lua_audit" / "missing_bindings.json")

    if not coverage.exists():
        print(f"FATAL: coverage_matrix.json nao encontrado em {coverage}\n"
              f"Rode `python tools/lua_audit/coverage_matrix.py` primeiro.",
              file=sys.stderr)
        sys.exit(1)

    print(f"[1/3] Carregando catalogo Rust de {coverage.relative_to(args.root)}...", file=sys.stderr)
    rust_impl = load_rust_catalog(coverage)
    print(f"      {sum(len(v) for v in rust_impl.values())} metodos em "
          f"{len(rust_impl)} classes.", file=sys.stderr)

    print(f"[2/3] Varrendo libs Lua ({', '.join(LUA_LIB_ROOTS)})...", file=sys.stderr)
    lua_resolved, inheritance, classes = scan_lua_libs(args.root)
    print(f"      {sum(len(v) for v in lua_resolved.values())} metodos em "
          f"{len(lua_resolved)} classes Lua.", file=sys.stderr)

    print(f"[3/3] Varrendo datapack...", file=sys.stderr)
    findings = scan_datapack(args.root, rust_impl, lua_resolved)
    print(f"      {len(findings)} chamadas ausentes (brutas).", file=sys.stderr)

    # Agrega por (class, method)
    usage_counter = defaultdict(list)
    for f in findings:
        usage_counter[(f["class"], f["method"])].append(f)

    # Filtra por min-usage
    filtered = {k: v for k, v in usage_counter.items() if len(v) >= args.min_usage}

    # Ordena por uso
    sorted_keys = sorted(filtered.keys(), key=lambda k: -len(filtered[k]))

    # Write JSON
    payload = {
        "generated_at": __import__("datetime").datetime.utcnow().isoformat() + "Z",
        "summary": {
            "total_findings": len(findings),
            "unique_missing": len(filtered),
            "rust_classes": len(rust_impl),
            "lua_classes": len(lua_resolved),
        },
        "findings": [
            {
                "class": k[0],
                "method": k[1],
                "usage_count": len(filtered[k]),
                "examples": filtered[k][:5],
            }
            for k in sorted_keys
        ],
    }
    out.parent.mkdir(parents=True, exist_ok=True)
    with out.open("w", encoding="utf-8") as f:
        json.dump(payload, f, indent=2)
    print(f"\nEscrito: {out.relative_to(args.root)}", file=sys.stderr)

    # Stdout top-N
    print(f"\nTop {args.top} bindings ausentes (classe.metodo uses):\n")
    for k in sorted_keys[: args.top]:
        cls, method = k
        print(f"  {cls}.{method:<30s} {len(filtered[k]):>5d} uses")


if __name__ == "__main__":
    main()
