#!/usr/bin/env python3
"""
coverage_matrix.py — Matriz de cobertura Classe x Metodo.

Combina tres fontes:
  1. Bindings IMPLEMENTADOS (src/rust/lua/refs.rs + functions/*.rs)
  2. Bindings TESTADOS (data/scripts/talkactions/gm/test_lua_bindings.lua)
  3. Bindings USADOS (binding_coverage.json -- gerado por scan_bindings.py)

Emite:
  - stdout: matriz ClassName:method IMPL=YES/NO TESTED=YES/NO USED=N status=...
  - JSON: tools/lua_audit/coverage_matrix.json

Status:
  covered       IMPL + TESTED
  UNTESTED      IMPL, nao TESTED
  STALE_TEST    TESTED, nao IMPL (teste orfao)
  UNIMPL_USED   nao IMPL, mas USED em scripts (gap!)

Uso:
  python tools/lua_audit/coverage_matrix.py [--root PATH] [--json OUT.json]
"""

import argparse
import json
import os
import re
import sys
from collections import defaultdict
from pathlib import Path

# ---------------------------------------------------------------------------
# 1. Parse IMPLEMENTADOS em refs.rs + functions/*.rs
# ---------------------------------------------------------------------------

# impl LuaUserData for LuaPlayerRef { fn add_methods ... methods.add_method("X", ...)
# Also matches `impl mlua::UserData for X` and `impl UserData for X`.
RE_IMPL_USERDATA = re.compile(
    r'impl\s+(?:mlua::)?(?:Lua)?UserData\s+for\s+(\w+)\s*\{', re.MULTILINE
)

# methods.add_method("name", ...) / add_method_mut / add_meta_method / add_function
RE_METHODS_ADD = re.compile(
    r'methods\.(add_method(?:_mut)?|add_function(?:_mut)?|add_meta_method|add_meta_function|add_async_method)\s*'
    r'(?:::<[^>]+>\s*)?'
    r'\(\s*(?:LuaMetaMethod::(\w+)|"([^"]+)")'
)

# Registration tables: tbl.set("methodName", fn) ou tbl.set::<&str, _>("name", ...)
RE_TABLE_SET = re.compile(
    r'(\w+)\.set\s*(?:::<[^>]+>)?\s*\(\s*"([^"]+)"\s*,'
)

# Match-based __index dispatch (item_functions.rs uses this pattern):
#   "methodName" => lua.create_function(|...| ...).into_lua(lua),
# Captura todos os arms dentro de um match.
# E contextual: so considera arms dentro de `__index` registration.
RE_MATCH_ARM = re.compile(
    r'"([A-Za-z_]\w*)"\s*(?:\|\s*"[A-Za-z_]\w*"\s*)*=>',
    re.MULTILINE,
)

# Class field assignments (LuaNpcHandler-like): __name for userdata
RE_USERDATA_STRUCT = re.compile(r'pub\s+struct\s+(Lua\w+Ref)\s*\(')

# Map UserData struct -> Lua class name.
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
    "LuaItemRef": "Item",
    "LuaContainerRef": "Container",
    "LuaSpellRef": "Spell",
    "LuaWeaponRef": "Weapon",
    "LuaConditionRef": "Condition",
    "LuaModalWindow": "ModalWindow",
    "LuaNetworkMessage": "NetworkMessage",
    "LuaOutputMessage": "OutputMessage",
    "OutputMessage": "OutputMessage",
    "LuaPosition": "Position",
    "Position": "Position",
    "LuaVocation": "Vocation",
    "LuaGuild": "Guild",
    "LuaParty": "Party",
    "LuaHouse": "House",
    "LuaTown": "Town",
    "LuaZone": "Zone",
    "LuaImbuement": "Imbuement",
    "LuaMount": "Mount",
    "LuaLoot": "Loot",
    "LuaMonsterSpell": "MonsterSpell",
    "LuaItemType": "ItemType",
    "ItemType": "ItemType",
    "LuaAction": "Action",
    "LuaTalkAction": "TalkAction",
    "LuaMoveEvent": "MoveEvent",
    "LuaCreatureEvent": "CreatureEvent",
    "LuaGlobalEvent": "GlobalEvent",
    "LuaCharm": "Charm",
    "Condition": "Condition",
}

# Map local var name of Lua table -> Lua class namespace.
# Detected in functions/*.rs by scanning "let <var> = lua.create_table()?;" patterns
# and matching the enclosing `register_*` function.
TABLE_VAR_TO_CLASS = {
    "game": "Game",
    "position": "Position",
    "combat": "Combat",
    "condition": "Condition",
    "spell": "Spell",
    "action": "Action",
    "talkaction": "TalkAction",
    "talk": "TalkAction",
    "moveevent": "MoveEvent",
    "creatureevent": "CreatureEvent",
    "globalevent": "GlobalEvent",
    "weapon": "Weapon",
    "monsterspell": "MonsterSpell",
    "loot": "Loot",
    "imbuement": "Imbuement",
    "zone": "Zone",
    "modalwindow": "ModalWindow",
    "modal_window": "ModalWindow",
    "item": "Item",
    "itemtype": "ItemType",
    "monster": "Monster",
    "monstertype": "MonsterType",
    "npc": "Npc",
    "npctype": "NpcType",
    "house": "House",
    "town": "Town",
    "vocation": "Vocation",
    "guild": "Guild",
    "party": "Party",
    "container": "Container",
    "tile": "Tile",
    "mount": "Mount",
    "charm": "Charm",
    "config": "configManager",
    "network": "NetworkMessage",
    "outputmessage": "OutputMessage",
    "player": "Player",
    "creature": "Creature",
    "db": "db",
    "result": "result",
    "teleport": "Teleport",
    "globals": "_global",  # lua.globals().set("name", fn) -> global function
}

# Map function-file basename -> default class (fallback when var not in map)
FILE_TO_DEFAULT_CLASS = {
    "action_functions.rs": "Action",
    "charm_functions.rs": "Charm",
    "combat_functions.rs": "Combat",
    "condition_lua_functions.rs": "Condition",
    "config_functions.rs": "configManager",
    "container_functions.rs": "Container",
    "creature_functions.rs": "Creature",
    "creatureevent_functions.rs": "CreatureEvent",
    "db_functions.rs": "db",
    "game_functions.rs": "Game",
    "globalevent_functions.rs": "GlobalEvent",
    "guild_functions.rs": "Guild",
    "house_functions.rs": "House",
    "imbuement_functions.rs": "Imbuement",
    "item_functions.rs": "Item",
    "itemtype_functions.rs": "ItemType",
    "loot_functions.rs": "Loot",
    "modalwindow_functions.rs": "ModalWindow",
    "monster_functions.rs": "Monster",
    "monsterspell_functions.rs": "MonsterSpell",
    "mount_functions.rs": "Mount",
    "moveevent_functions.rs": "MoveEvent",
    "network_functions.rs": "NetworkMessage",
    "npc_functions.rs": "Npc",
    "player_functions.rs": "Player",
    "position_functions.rs": "Position",
    "spell_functions.rs": "Spell",
    "talkaction_functions.rs": "TalkAction",
    "teleport_functions.rs": "Teleport",
    "tile_functions.rs": "Tile",
    "town_functions.rs": "Town",
    "vocation_functions.rs": "Vocation",
    "weapon_functions.rs": "Weapon",
    "zone_functions.rs": "Zone",
    "global_functions.rs": "_global",
}

# Reserved: small helper tables within a larger function that don't register
# new Lua methods. These are skipped when encountered.
SKIP_TABLE_VARS = {
    "info",
    "t",
    "tbl",
    "entry",
    "data",
    "row",
    "elem",
    "rank",
    "pos_table",
    "tbl_row",
    "result_tbl",
    "item_table",
    "r",
    "obj",
    "meta_table",
    "out",
    "buf",
    "tb",
    "player_table",
    "gem_entry",
}


def extract_userdata_impls(rust_src: str, filepath: str) -> dict:
    """
    Dado o conteudo de um arquivo Rust, retorna
        { ClassName: set(method_names) }
    detectado a partir dos `impl LuaUserData for ...` e sequencias de
    `methods.add_method("name", ...)`.
    """
    out = defaultdict(set)

    # Encontra blocos `impl LuaUserData for X { ... }`.
    # Como eles podem ser grandes (milhares de linhas), agrupamos scanning de
    # add_method dentro do range ate o proximo `impl ` ou EOF.
    impl_spans = []
    for m in RE_IMPL_USERDATA.finditer(rust_src):
        start = m.end()
        struct_name = m.group(1)
        impl_spans.append((start, struct_name))
    # Determinar fim de cada span.
    for i, (start, struct_name) in enumerate(impl_spans):
        end = impl_spans[i + 1][0] if i + 1 < len(impl_spans) else len(rust_src)
        block = rust_src[start:end]
        cls = USERDATA_TO_CLASS.get(struct_name, struct_name)
        for match in RE_METHODS_ADD.finditer(block):
            _kind, meta, name = match.group(1), match.group(2), match.group(3)
            if name:
                out[cls].add(name)
            elif meta:
                # Skip LuaMetaMethod::Index etc. (nao sao bindings expostos)
                pass

    return out


def extract_match_index_methods(rust_src: str, filepath: str) -> dict:
    """
    Captura metodos registrados via pattern match-based __index, e.g.:

        item_mt.set(
            "__index",
            lua.create_function(
                |lua, (_table, key): (LuaTable, String)| match key.as_str() {
                    "isItem" => lua.create_function(...)?.into_lua(lua),
                    "getId" | "getTypeId" => ...,
                    ...
                },
            )?,
        )?;

    Tambem captura pattern:
        registry.set("Item", class_mt)?;
    para determinar o nome da classe.
    """
    out = defaultdict(set)

    # Procura por blocos `key.as_str() {` seguidos de arms `"name" =>` ate `}`
    for block_match in re.finditer(
        r'\b(\w+)\.set\s*\(\s*"__index"\s*,[^{]*match\s+key\.as_str\(\)\s*\{',
        rust_src,
    ):
        var_before_set = block_match.group(1)
        # Find matching closing `}` (depth-based)
        start = block_match.end()
        depth = 1
        i = start
        while i < len(rust_src) and depth > 0:
            c = rust_src[i]
            if c == '{':
                depth += 1
            elif c == '}':
                depth -= 1
            i += 1
        block_body = rust_src[start : i - 1]

        # Determine class name for this registration
        # Look backward in the file for `registry.set("ClassName", var_before_set)` or
        # `lua.globals().set("ClassName", ...)` in same scope. Use file-based default.
        cls = None
        # Heuristic: search for `registry.set("Name", <var>)` or
        # `<var>.set_metatable(...)` in last 1000 chars before this block.
        window_start = max(0, block_match.start() - 5000)
        window = rust_src[window_start : block_match.start()]
        m = re.search(
            r'registry\.set\s*\(\s*"(\w+)"\s*,\s*%s(?:\.clone\(\))?\s*\)' % re.escape(var_before_set),
            window,
        )
        if m:
            cls = m.group(1)
        else:
            # Look forward for set_metatable assignment hint
            fwd_window = rust_src[i : min(i + 5000, len(rust_src))]
            m2 = re.search(
                r'(\w+)\.set_metatable\s*\(\s*Some\(\s*%s(?:\.clone\(\))?\s*\)' % re.escape(var_before_set),
                fwd_window,
            )
            if m2:
                related_var = m2.group(1)
                m3 = re.search(
                    r'lua\.globals\(\)\.set\s*\(\s*"(\w+)"\s*,\s*%s' % re.escape(related_var),
                    fwd_window,
                )
                if m3:
                    cls = m3.group(1)

        if cls is None:
            fname = os.path.basename(filepath)
            cls = FILE_TO_DEFAULT_CLASS.get(fname, "_unknown")

        # Now scan arms "name" | "name2" => ...
        for arm in RE_MATCH_ARM.finditer(block_body):
            out[cls].add(arm.group(1))
            # Also catch alternate patterns "getX" | "getY"
            # (RE_MATCH_ARM already matches first name only; scan alternates)
        # Second pass for patterns like `"a" | "b" | "c" =>`
        for arm in re.finditer(
            r'"([A-Za-z_]\w*)"(?:\s*\|\s*"([A-Za-z_]\w*)")*\s*=>',
            block_body,
        ):
            for g in arm.groups():
                if g:
                    out[cls].add(g)

    return out


def extract_table_registrations(rust_src: str, filepath: str) -> dict:
    """
    Extrai registros da forma `var.set("method", fn)`.
    """
    out = defaultdict(set)
    fname = os.path.basename(filepath)
    default_cls = FILE_TO_DEFAULT_CLASS.get(fname, "_unknown")

    for match in RE_TABLE_SET.finditer(rust_src):
        var = match.group(1)
        method = match.group(2)
        if var in SKIP_TABLE_VARS:
            continue
        # lua.globals().set(...) -> global function
        # mas o regex pega `globals` como var
        if var == "globals":
            out["_global"].add(method)
            continue
        cls = TABLE_VAR_TO_CLASS.get(var.lower())
        if cls is None:
            # Tenta o default por arquivo se nome de variavel curto
            # (game, position, combat etc.)
            if var.lower() == default_cls.lower():
                cls = default_cls
            else:
                cls = default_cls
        if cls == "_global":
            out["_global"].add(method)
        elif cls and cls != "_unknown":
            out[cls].add(method)

    return out


def parse_implementations(root: Path) -> dict:
    """
    Varre refs.rs + functions/*.rs e retorna
        { "Player": {"getName", "getLevel", ...}, "Game": {...}, ... }
    """
    impls = defaultdict(set)

    targets = [
        root / "src" / "rust" / "lua" / "refs.rs",
    ]
    functions_dir = root / "src" / "rust" / "lua" / "functions"
    if functions_dir.exists():
        for fn in sorted(functions_dir.glob("*.rs")):
            targets.append(fn)

    for path in targets:
        if not path.exists():
            continue
        try:
            src = path.read_text(encoding="utf-8", errors="replace")
        except OSError:
            continue

        # 1. UserData impls (refs.rs + alguns functions files)
        ud_out = extract_userdata_impls(src, str(path))
        for cls, methods in ud_out.items():
            impls[cls].update(methods)

        # 2. Table registrations (functions/*.rs)
        if path.name != "refs.rs":
            tbl_out = extract_table_registrations(src, str(path))
            for cls, methods in tbl_out.items():
                impls[cls].update(methods)

            # 3. Match-based __index dispatchers (Item, Container, etc.)
            match_out = extract_match_index_methods(src, str(path))
            for cls, methods in match_out.items():
                impls[cls].update(methods)

    return impls


# ---------------------------------------------------------------------------
# 2. Parse TESTADOS em test_lua_bindings.lua
# ---------------------------------------------------------------------------

# testOne(results, "ClassName", "methodName", ...)
RE_TESTONE = re.compile(
    r'testOne\s*\(\s*results\s*,\s*"([^"]+)"\s*,\s*"([^"]+)"'
)

# reportLine(results, "Class", "method", "SKIP"|"FAIL"|"PASS", ...)
RE_REPORTLINE = re.compile(
    r'reportLine\s*\(\s*results\s*,\s*"([^"]+)"\s*,\s*"([^"]+)"\s*,\s*"([^"]+)"'
)


def parse_tested(script: Path):
    """
    Retorna { "Player": {"getName", "getLevel", ...}, ... }
    Inclui SKIP e FAIL tambem (existe no script mesmo se SKIP).
    """
    tested = defaultdict(set)
    skipped = defaultdict(set)

    if not script.exists():
        return tested, skipped

    try:
        src = script.read_text(encoding="utf-8", errors="replace")
    except OSError:
        return tested, skipped

    for m in RE_TESTONE.finditer(src):
        cls, method = m.group(1), m.group(2)
        tested[cls].add(method)

    for m in RE_REPORTLINE.finditer(src):
        cls, method, status = m.group(1), m.group(2), m.group(3)
        tested[cls].add(method)
        if status == "SKIP":
            skipped[cls].add(method)

    return tested, skipped


# ---------------------------------------------------------------------------
# 3. Parse USADOS (binding_coverage.json)
# ---------------------------------------------------------------------------

def parse_used(json_path: Path) -> dict:
    """
    Retorna { "Player": {"getName": 12345, "getLevel": 9876, ...}, ... }
    """
    used = defaultdict(dict)
    if not json_path.exists():
        return used
    try:
        data = json.loads(json_path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError):
        return used

    for entry in data.get("all_bindings", []):
        cls = entry.get("class")
        method = entry.get("method")
        calls = entry.get("calls", 0)
        if cls and method:
            used[cls][method] = calls

    return used


# ---------------------------------------------------------------------------
# 4. Montagem da matriz
# ---------------------------------------------------------------------------

# Aliases: map alternate names used in tests/datapack to the canonical
# class name in impls dict. NPC <-> Npc, OutputMessage -> NetworkMessage
# when relevant.
CLASS_ALIASES = {
    "NPC": "Npc",
}


def canonicalize_class(cls: str) -> str:
    return CLASS_ALIASES.get(cls, cls)


def build_matrix(impls: dict, tested: dict, skipped: dict, used: dict):
    """
    Retorna lista de entradas:
      { class, method, impl, tested, skipped, used, status }
    """
    # Merge aliases first
    impls_merged = defaultdict(set)
    for cls, methods in impls.items():
        impls_merged[canonicalize_class(cls)].update(methods)
    tested_merged = defaultdict(set)
    for cls, methods in tested.items():
        tested_merged[canonicalize_class(cls)].update(methods)
    skipped_merged = defaultdict(set)
    for cls, methods in skipped.items():
        skipped_merged[canonicalize_class(cls)].update(methods)
    used_merged = defaultdict(dict)
    for cls, methods in used.items():
        canon = canonicalize_class(cls)
        for m, c in methods.items():
            used_merged[canon][m] = used_merged[canon].get(m, 0) + c
    impls, tested, skipped, used = (
        impls_merged,
        tested_merged,
        skipped_merged,
        used_merged,
    )

    all_keys = set()
    for cls, methods in impls.items():
        for m in methods:
            all_keys.add((cls, m))
    for cls, methods in tested.items():
        for m in methods:
            all_keys.add((cls, m))
    for cls, methods in used.items():
        for m in methods:
            all_keys.add((cls, m))

    rows = []
    for (cls, method) in sorted(all_keys):
        has_impl = method in impls.get(cls, set())
        has_test = method in tested.get(cls, set())
        is_skip = method in skipped.get(cls, set())
        call_count = used.get(cls, {}).get(method, 0)

        if has_impl and has_test and not is_skip:
            status = "covered"
        elif has_impl and has_test and is_skip:
            status = "covered_skip"
        elif has_impl and not has_test:
            status = "UNTESTED"
        elif not has_impl and has_test:
            status = "STALE_TEST"
        elif not has_impl and not has_test and call_count > 0:
            status = "UNIMPL_USED"
        else:
            status = "unknown"

        rows.append({
            "class": cls,
            "method": method,
            "impl": has_impl,
            "tested": has_test,
            "skipped": is_skip,
            "used": call_count,
            "status": status,
        })
    return rows


def main():
    parser = argparse.ArgumentParser(
        description="Build Lua binding coverage matrix."
    )
    parser.add_argument("--root", default=None, help="Project root")
    parser.add_argument(
        "--json",
        default=None,
        help="Output JSON path (default: tools/lua_audit/coverage_matrix.json)",
    )
    parser.add_argument(
        "--quiet",
        action="store_true",
        help="Suppress human-readable stdout.",
    )
    args = parser.parse_args()

    if args.root:
        root = Path(args.root)
    else:
        script_dir = Path(__file__).resolve().parent
        root = script_dir.parent.parent
        if not (root / "src" / "rust" / "lua").exists():
            root = Path.cwd()

    impls = parse_implementations(root)
    test_script = root / "data" / "scripts" / "talkactions" / "gm" / "test_lua_bindings.lua"
    tested, skipped = parse_tested(test_script)
    coverage_json = root / "tools" / "lua_audit" / "binding_coverage.json"
    used = parse_used(coverage_json)

    rows = build_matrix(impls, tested, skipped, used)

    # Summary
    total = len(rows)
    by_status = defaultdict(int)
    for r in rows:
        by_status[r["status"]] += 1

    impl_count = sum(len(v) for v in impls.values())
    tested_count = sum(len(v) for v in tested.values())
    covered = by_status["covered"] + by_status["covered_skip"]
    untested = by_status["UNTESTED"]
    stale = by_status["STALE_TEST"]
    unimpl_used = by_status["UNIMPL_USED"]

    if impl_count > 0:
        coverage_pct = (covered / impl_count) * 100.0
    else:
        coverage_pct = 0.0

    if not args.quiet:
        print("=" * 78)
        print("  LUA BINDING COVERAGE MATRIX")
        print("=" * 78)
        print(f"  Implemented bindings : {impl_count}")
        print(f"  Tested bindings      : {tested_count}")
        print(f"  Total unique rows    : {total}")
        print(f"  -> covered           : {covered}")
        print(f"  -> UNTESTED          : {untested}")
        print(f"  -> STALE_TEST        : {stale}")
        print(f"  -> UNIMPL_USED       : {unimpl_used}")
        print(f"  Coverage             : {coverage_pct:.1f}%")
        print("=" * 78)
        print()
        # Print matrix (TSV-ish)
        print(f"{'class':20s} {'method':40s} IMPL TEST  USED status")
        print("-" * 78)
        for r in rows:
            print(
                f"{r['class']:20.20s} {r['method']:40.40s}  "
                f"{('YES' if r['impl'] else 'NO ')}  "
                f"{('YES' if r['tested'] else 'NO ')}  "
                f"{r['used']:5d} {r['status']}"
            )

    out_json = (
        Path(args.json)
        if args.json
        else root / "tools" / "lua_audit" / "coverage_matrix.json"
    )
    out_json.parent.mkdir(parents=True, exist_ok=True)
    out_json.write_text(
        json.dumps(
            {
                "summary": {
                    "implemented": impl_count,
                    "tested": tested_count,
                    "total_rows": total,
                    "covered": covered,
                    "untested": untested,
                    "stale_test": stale,
                    "unimpl_used": unimpl_used,
                    "coverage_pct": round(coverage_pct, 2),
                },
                "rows": rows,
            },
            indent=2,
            ensure_ascii=False,
        ),
        encoding="utf-8",
    )

    if args.quiet:
        print(f"impl={impl_count} tested={tested_count} covered={covered} "
              f"untested={untested} stale={stale} unimpl_used={unimpl_used} "
              f"coverage={coverage_pct:.1f}%")
    else:
        print()
        print(f"JSON written: {out_json}")


if __name__ == "__main__":
    main()
