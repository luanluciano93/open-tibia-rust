#!/usr/bin/env python3
"""
find_hidden_stubs.py — Detector de stubs Lua nao catalogados.

Varre src/rust/lua/refs.rs + src/rust/lua/functions/*.rs procurando
handlers registrados via add_method(...) / add_method_mut(...) cujo corpo
e um "fake pass":

  1. Ok(true)  em handler com corpo de 1 linha (setter trivial).
  2. Ok(LuaNil) em getter (pode ser intencional, mas suspicious).
  3. Ok(0), Ok(0u32), Ok(0i64), Ok(0u64), Ok(0.0), Ok("") em getter
     quando NAO ha logica de leitura ao redor.

Cruza com stub_audit_results.txt (se existir) — reporta apenas NOVOS
achados. Saida lista stubs:
  <class>:<method>  <file>:<line>  <pattern>

Uso:
  python tools/lua_audit/find_hidden_stubs.py [--root PATH]
"""

import argparse
import json
import os
import re
import sys
from collections import defaultdict
from pathlib import Path

USERDATA_TO_CLASS = {
    "LuaPlayerRef": "Player",
    "LuaCreatureRef": "Creature",
    "LuaMonsterRef": "Monster",
    "LuaMonsterTypeRef": "MonsterType",
    "LuaNpcRef": "Npc",
    "LuaNpcTypeRef": "NpcType",
    "LuaTileRef": "Tile",
    "LuaCombatInstance": "Combat",
    "DbResultSet": "result",
    "LuaCharm": "Charm",
    "Condition": "Condition",
    "LuaImbuement": "Imbuement",
    "ItemType": "ItemType",
    "LuaLoot": "Loot",
    "LuaModalWindow": "ModalWindow",
    "LuaMonsterSpell": "MonsterSpell",
    "LuaMount": "Mount",
    "LuaNetworkMessage": "NetworkMessage",
    "OutputMessage": "OutputMessage",
    "Position": "Position",
    "LuaVocation": "Vocation",
    "LuaZone": "Zone",
}

# Procura pelos inicios de `impl LuaUserData for X` / `impl mlua::UserData for X`
RE_IMPL = re.compile(r'impl\s+(?:mlua::)?(?:Lua)?UserData\s+for\s+(\w+)\s*\{')

# Cada methods.add_method("<name>", ...) com corpo ate o proximo ");"
# Usamos iter com line numbers para capturar inicio.
RE_ADD_METHOD = re.compile(
    r'methods\.(add_method(?:_mut)?|add_function(?:_mut)?|add_async_method)\s*'
    r'(?:::<[^>]+>\s*)?'
    r'\(\s*"([^"]+)"\s*,',
)

# Classifica o nome como getter (g) / setter (s) / other
RE_GETTER = re.compile(r'^(get|is|has|can|count|are|should|which)[A-Z_]')
RE_SETTER = re.compile(r'^(set|add|remove|clear|update|enable|disable|init|reset|send|fire|cancel|register|unregister|create|delete|open|close)[A-Z_]')


def classify_kind(name: str) -> str:
    if RE_GETTER.match(name):
        return "getter"
    if RE_SETTER.match(name):
        return "setter"
    return "other"


def extract_body(src: str, start: int) -> (str, int):
    """
    Dado que `src[start]` aponta para logo apos a virgula que abre o
    closure do handler, retorna o corpo entre `|...|` e o primeiro `);`
    no mesmo nivel. Retorna (body_text, end_offset).
    """
    # Avanca ate o `|` que inicia os args do closure
    depth = 0
    i = start
    # Procura o primeiro `|` no top-level (dentro de |args| ou |_, this, ()|)
    while i < len(src) and src[i] != '|':
        c = src[i]
        if c == '(':
            depth += 1
        elif c == ')':
            depth -= 1
            if depth < 0:
                return ("", i)
        i += 1
    if i >= len(src):
        return ("", i)
    # pula `|args|`
    i += 1
    while i < len(src) and src[i] != '|':
        i += 1
    if i >= len(src):
        return ("", i)
    i += 1  # consume closing |

    # Body pode ser expr simples (Ok(true)) ou bloco {...}
    # Procura ate o primeiro `);` ou `,);` correspondente.
    body_start = i
    depth_paren = 1  # estavamos dentro de add_method(
    depth_brace = 0
    in_string = False
    str_char = None
    while i < len(src):
        c = src[i]
        if in_string:
            if c == '\\':
                i += 2
                continue
            if c == str_char:
                in_string = False
                str_char = None
        else:
            if c in ('"', "'"):
                in_string = True
                str_char = c
            elif c == '{':
                depth_brace += 1
            elif c == '}':
                depth_brace -= 1
            elif c == '(':
                depth_paren += 1
            elif c == ')':
                depth_paren -= 1
                if depth_paren == 0:
                    # Encontramos fim do add_method(...)
                    return (src[body_start:i].strip(), i + 1)
        i += 1
    return (src[body_start:i].strip(), i)


def is_stub_body(body: str, kind: str) -> (bool, str):
    """
    Retorna (is_stub, pattern_name).
    kind: 'getter'|'setter'|'other'.
    """
    # Normaliza whitespace
    b = " ".join(body.split())
    # Strip outermost braces if any
    if b.startswith('{') and b.endswith('}'):
        b_inner = b[1:-1].strip()
    else:
        b_inner = b

    # Patterns
    # setter trivial: Ok(true) sozinho
    if b_inner in ("Ok(true)", "Ok(true);"):
        if kind == "setter" or kind == "other":
            return (True, "ok_true_trivial")

    # isPlayer-style hardcoded (detectavel como trivial mesmo se "is" prefix)
    if b_inner in ("Ok(true)", "Ok(false)"):
        return (True, "hardcoded_bool")

    # getter trivial: retorna zero ou ""/LuaNil sem ler estado
    trivial_zero = {
        "Ok(0)",
        "Ok(0u8)",
        "Ok(0u16)",
        "Ok(0u32)",
        "Ok(0u64)",
        "Ok(0i8)",
        "Ok(0i16)",
        "Ok(0i32)",
        "Ok(0i64)",
        "Ok(0.0)",
        'Ok("".to_string())',
        'Ok(String::new())',
        'Ok(String::from(""))',
        "Ok(LuaNil)",
        "Ok(LuaValue::Nil)",
        "Ok(mlua::Nil)",
        "Ok(lua.create_table()?)",  # empty table
    }
    if b_inner in trivial_zero:
        if kind == "getter":
            return (True, "getter_trivial_zero")
        return (True, "trivial_zero")

    # "return true" como ultimo stmt sem side effect tambem e stub
    # detectar: body comeca/termina com Ok(true) e body e 1 ou 2 linhas
    lines = [ln.strip() for ln in body.strip().strip('{}').split('\n') if ln.strip() and not ln.strip().startswith('//')]
    if len(lines) <= 2:
        if lines and lines[-1] in ("Ok(true)", "Ok(true);") and kind == "setter":
            # single-statement setter returning Ok(true) w/o interacting with world
            # only flag if body doesnt call with_world/with_world_mut
            if "with_world" not in body and "player." not in body and "this." not in body:
                return (True, "setter_bare_ok_true")
        if lines and lines[-1] in ("Ok(LuaNil)",) and kind == "getter":
            if "with_world" not in body and "player." not in body and "this." not in body:
                return (True, "getter_bare_nil")

    return (False, "")


def scan_rust_file(path: Path) -> list:
    """
    Retorna lista de (class, method, rel_line, pattern, body_preview).
    """
    results = []
    try:
        src = path.read_text(encoding="utf-8", errors="replace")
    except OSError:
        return results

    # Identifica classes (impl LuaUserData for X). Para functions/*.rs,
    # a classe e derivada do nome do arquivo.
    class_spans = []  # (start, end, class_name)
    impls = list(RE_IMPL.finditer(src))
    if impls:
        for i, m in enumerate(impls):
            start = m.start()
            end = impls[i + 1].start() if i + 1 < len(impls) else len(src)
            struct = m.group(1)
            cls = USERDATA_TO_CLASS.get(struct, struct)
            class_spans.append((start, end, cls))
    else:
        # No UserData impls; use file-based class hint
        fname = path.name
        file_map = {
            "player_functions.rs": "Player",
            "creature_functions.rs": "Creature",
            "monster_functions.rs": "Monster",
            "npc_functions.rs": "Npc",
            "item_functions.rs": "Item",
            "game_functions.rs": "Game",
            "global_functions.rs": "_global",
            "position_functions.rs": "Position",
            "combat_functions.rs": "Combat",
            "condition_lua_functions.rs": "Condition",
            "spell_functions.rs": "Spell",
            "action_functions.rs": "Action",
            "talkaction_functions.rs": "TalkAction",
            "moveevent_functions.rs": "MoveEvent",
            "creatureevent_functions.rs": "CreatureEvent",
            "globalevent_functions.rs": "GlobalEvent",
            "guild_functions.rs": "Guild",
            "house_functions.rs": "House",
            "imbuement_functions.rs": "Imbuement",
            "itemtype_functions.rs": "ItemType",
            "loot_functions.rs": "Loot",
            "modalwindow_functions.rs": "ModalWindow",
            "monsterspell_functions.rs": "MonsterSpell",
            "mount_functions.rs": "Mount",
            "network_functions.rs": "NetworkMessage",
            "teleport_functions.rs": "Teleport",
            "tile_functions.rs": "Tile",
            "town_functions.rs": "Town",
            "vocation_functions.rs": "Vocation",
            "weapon_functions.rs": "Weapon",
            "zone_functions.rs": "Zone",
            "container_functions.rs": "Container",
            "charm_functions.rs": "Charm",
            "db_functions.rs": "db",
            "config_functions.rs": "configManager",
        }
        cls = file_map.get(fname, fname)
        class_spans.append((0, len(src), cls))

    for (span_start, span_end, cls) in class_spans:
        pos = span_start
        while True:
            m = RE_ADD_METHOD.search(src, pos, span_end)
            if not m:
                break
            method_name = m.group(2)
            body_start = m.end()
            body, end_offset = extract_body(src, body_start)
            pos = end_offset
            if not body:
                continue
            kind = classify_kind(method_name)
            is_stub, pattern = is_stub_body(body, kind)
            if not is_stub:
                continue
            # Line number
            line_no = src.count("\n", 0, m.start()) + 1
            preview = body.replace("\n", " ").strip()
            if len(preview) > 80:
                preview = preview[:77] + "..."
            results.append({
                "class": cls,
                "method": method_name,
                "file": str(path),
                "line": line_no,
                "pattern": pattern,
                "kind": kind,
                "body_preview": preview,
            })

    return results


def load_existing_stubs(path: Path) -> set:
    """Carrega os stubs ja catalogados em stub_audit_results.txt."""
    known = set()
    if not path.exists():
        return known
    try:
        content = path.read_text(encoding="utf-8", errors="replace")
    except OSError:
        return content
    # Formato: "STUB: Player:registerEvent (returns ...)"
    for m in re.finditer(r'^STUB:\s*(\w+):(\w+)\b', content, re.MULTILINE):
        known.add((m.group(1), m.group(2)))
    return known


def main():
    parser = argparse.ArgumentParser(
        description="Detect un-catalogued Lua binding stubs."
    )
    parser.add_argument("--root", default=None, help="Project root")
    parser.add_argument(
        "--known",
        default=None,
        help="Path to stub_audit_results.txt (to diff new findings).",
    )
    parser.add_argument(
        "--json",
        default=None,
        help="Output JSON path (default: tools/lua_audit/hidden_stubs.json)",
    )
    args = parser.parse_args()

    if args.root:
        root = Path(args.root)
    else:
        script_dir = Path(__file__).resolve().parent
        root = script_dir.parent.parent
        if not (root / "src" / "rust" / "lua").exists():
            root = Path.cwd()

    known_path = (
        Path(args.known)
        if args.known
        else root / "tools" / "lua_audit" / "stub_audit_results.txt"
    )
    known = load_existing_stubs(known_path)

    targets = [root / "src" / "rust" / "lua" / "refs.rs"]
    functions_dir = root / "src" / "rust" / "lua" / "functions"
    if functions_dir.exists():
        targets.extend(sorted(functions_dir.glob("*.rs")))

    all_findings = []
    for path in targets:
        if not path.exists():
            continue
        findings = scan_rust_file(path)
        all_findings.extend(findings)

    new_findings = [
        f for f in all_findings if (f["class"], f["method"]) not in known
    ]

    # Summary
    total = len(all_findings)
    new_count = len(new_findings)
    print(f"# HIDDEN STUB DETECTOR")
    print(f"# scanned: {len(targets)} Rust files")
    print(f"# total stub-ish handlers : {total}")
    print(f"# already catalogued      : {total - new_count}")
    print(f"# NEW findings            : {new_count}")
    print("")

    # Group by class for readability
    by_class = defaultdict(list)
    for f in new_findings:
        by_class[f["class"]].append(f)

    for cls in sorted(by_class.keys()):
        methods = by_class[cls]
        print(f"=== {cls} ({len(methods)} stubs) ===")
        for f in sorted(methods, key=lambda x: x["method"]):
            rel = f["file"].replace(str(root), "").replace("\\", "/").lstrip("/")
            print(
                f"  STUB: {cls}:{f['method']:30s}  "
                f"{f['pattern']:25s}  {rel}:{f['line']}"
            )
        print("")

    # JSON output
    out_json = (
        Path(args.json)
        if args.json
        else root / "tools" / "lua_audit" / "hidden_stubs.json"
    )
    out_json.parent.mkdir(parents=True, exist_ok=True)
    out_json.write_text(
        json.dumps(
            {
                "summary": {
                    "total_candidates": total,
                    "already_catalogued": total - new_count,
                    "new_findings": new_count,
                },
                "findings": all_findings,
                "new_findings": new_findings,
            },
            indent=2,
            ensure_ascii=False,
        ),
        encoding="utf-8",
    )
    print(f"JSON written: {out_json}")


if __name__ == "__main__":
    main()
