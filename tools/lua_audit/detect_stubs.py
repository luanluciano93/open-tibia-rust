#!/usr/bin/env python3
"""
detect_stubs.py - Detector de stubs/noop nos bindings Lua do Rust.

Analisa refs.rs e functions/*.rs procurando padroes que indicam stubs:
  - Ok(LuaNil) apos "not implemented" warn
  - Funcoes de uma linha com corpo { Ok(true) } ou { Ok(()) } sem logica
  - __index fallback "not implemented - returning nil"
  - Funcoes vazias ou que retornam valor fixo sem ler estado

Cruza com binding_coverage.json (se existir) para priorizar:
  CRITICAL = alta frequencia no datapack + stub no Rust

Saida: stub_report.txt

Uso:
  python tools/lua_audit/detect_stubs.py [--root <projeto>] [--out <dir>]
"""

import argparse
import json
import os
import re
import sys
from collections import defaultdict
from pathlib import Path


# ---------------------------------------------------------------------------
# Analise de refs.rs
# ---------------------------------------------------------------------------

def analyze_refs(filepath: str) -> list:
    """
    Analisa refs.rs procurando metodos registrados e classificando-os.
    Retorna lista de dicts com info de cada metodo encontrado.
    """
    results = []

    try:
        with open(filepath, "r", encoding="utf-8", errors="replace") as f:
            content = f.read()
            lines = content.split("\n")
    except (IOError, OSError) as e:
        print(f"ERROR: Cannot read {filepath}: {e}")
        return results

    # Identificar blocos impl LuaUserData
    current_class = None
    class_map = {
        "LuaPlayerRef": "Player",
        "LuaCreatureRef": "Creature",
        "LuaMonsterRef": "Monster",
        "LuaMonsterTypeRef": "MonsterType",
        "LuaNpcRef": "NPC",
        "LuaTileRef": "Tile",
    }

    # Pattern para add_method("name", ...)
    re_add_method = re.compile(r'methods\.add_method(?:_mut)?\s*\(\s*"(\w+)"')

    # Patterns de stub
    re_ok_nil = re.compile(r'Ok\(LuaNil\)')
    re_ok_true = re.compile(r'Ok\(true\)')
    re_ok_false = re.compile(r'Ok\(false\)')
    re_ok_unit = re.compile(r'Ok\(\(\)\)')
    re_ok_zero = re.compile(r'Ok\(0[u_]')
    re_ok_empty_str = re.compile(r'Ok\(\s*(?:String::new\(\)|""\s*\.to_string\(\)|"")\s*\)')
    re_not_impl = re.compile(r'not.implemented|stub|TODO|FIXME|HACK')
    re_warn = re.compile(r'tracing::warn!')
    re_with_world = re.compile(r'with_world(?:_mut)?')
    re_real_logic = re.compile(r'with_world|player\.|creature\.|monster\.|npc\.|tile\.|world\.|push_|create_|get_item|\.get\(|\.set\(|\.insert|\.remove|\.contains|\.len\(|\.iter\(|\.map\(|lua\.create|rawset|rawget')

    i = 0
    while i < len(lines):
        line = lines[i].strip()

        # Detectar inicio de bloco impl
        m = re.match(r'impl LuaUserData for (\w+)', line)
        if m:
            ref_name = m.group(1)
            current_class = class_map.get(ref_name, ref_name)
            i += 1
            continue

        # Detectar add_method
        m = re_add_method.search(line)
        if m and current_class:
            method_name = m.group(1)
            line_num = i + 1

            # Capturar o corpo do metodo (ate o fechamento do closure)
            # Procurar ate o proximo add_method ou fechamento significativo
            body_lines = [lines[i]]
            depth = 0
            j = i
            found_end = False

            # Contar braces a partir da linha atual
            for ch in lines[i]:
                if ch == '{':
                    depth += 1
                elif ch == '}':
                    depth -= 1

            if depth <= 0:
                # Metodo de uma linha
                body_lines = [lines[i]]
                found_end = True
            else:
                j = i + 1
                while j < len(lines) and j < i + 100:  # limite de seguranca
                    body_lines.append(lines[j])
                    for ch in lines[j]:
                        if ch == '{':
                            depth += 1
                        elif ch == '}':
                            depth -= 1
                    if depth <= 0:
                        found_end = True
                        break
                    j += 1

            body = "\n".join(body_lines)
            body_size = len(body_lines)

            # Classificar o metodo
            status = "OK"
            reason = ""

            has_nil = bool(re_ok_nil.search(body))
            has_true = bool(re_ok_true.search(body))
            has_unit = bool(re_ok_unit.search(body))
            has_not_impl = bool(re_not_impl.search(body))
            has_warn = bool(re_warn.search(body))
            has_real_logic = bool(re_real_logic.search(body))
            has_world = bool(re_with_world.search(body))

            # Stub claro: "not implemented" + Ok(LuaNil)
            if has_not_impl and has_nil:
                status = "STUB"
                reason = "explicit 'not implemented' + returns nil"
            elif has_not_impl and has_true:
                status = "STUB"
                reason = "explicit 'not implemented' + returns true (noop)"
            elif has_not_impl:
                status = "STUB"
                reason = "explicit 'not implemented' marker"
            # Metodo muito curto sem logica real
            elif body_size <= 3 and has_true and not has_real_logic:
                status = "SUSPECT"
                reason = "short method returning true without logic"
            elif body_size <= 3 and has_nil and not has_real_logic:
                status = "SUSPECT"
                reason = "short method returning nil without logic"
            elif body_size <= 3 and has_unit and not has_real_logic:
                # Setters de uma linha sao OK
                if "set" in method_name.lower() or "add" in method_name.lower() or "remove" in method_name.lower():
                    status = "OK"
                else:
                    status = "SUSPECT"
                    reason = "short method returning () without logic"
            elif has_warn and has_nil:
                status = "STUB"
                reason = "warns + returns nil"

            results.append({
                "class": current_class,
                "method": method_name,
                "status": status,
                "reason": reason,
                "line": line_num,
                "file": filepath,
                "body_lines": body_size,
            })

        i += 1

    return results


def analyze_function_file(filepath: str) -> list:
    """
    Analisa um arquivo de funcoes (game_functions.rs, etc.) procurando stubs.
    """
    results = []

    try:
        with open(filepath, "r", encoding="utf-8", errors="replace") as f:
            content = f.read()
            lines = content.split("\n")
    except (IOError, OSError):
        return results

    fname = os.path.basename(filepath)

    # Mapa de arquivo para classe
    file_class_map = {
        "game_functions.rs": "Game",
        "player_functions.rs": "Player",
        "creature_functions.rs": "Creature",
        "monster_functions.rs": "Monster",
        "npc_functions.rs": "NPC",
        "item_functions.rs": "Item",
        "itemtype_functions.rs": "ItemType",
        "tile_functions.rs": "Tile",
        "position_functions.rs": "Position",
        "combat_functions.rs": "Combat",
        "condition_lua_functions.rs": "Condition",
        "spell_functions.rs": "Spell",
        "action_functions.rs": "Action",
        "moveevent_functions.rs": "MoveEvent",
        "talkaction_functions.rs": "TalkAction",
        "creatureevent_functions.rs": "CreatureEvent",
        "globalevent_functions.rs": "GlobalEvent",
        "guild_functions.rs": "Guild",
        "house_functions.rs": "House",
        "vocation_functions.rs": "Vocation",
        "network_functions.rs": "NetworkMessage",
        "modalwindow_functions.rs": "ModalWindow",
        "db_functions.rs": "db",
        "global_functions.rs": "Global",
        "config_functions.rs": "configManager",
        "container_functions.rs": "Container",
        "teleport_functions.rs": "Teleport",
        "town_functions.rs": "Town",
        "weapon_functions.rs": "Weapon",
        "zone_functions.rs": "Zone",
        "mount_functions.rs": "Mount",
        "charm_functions.rs": "Charm",
        "imbuement_functions.rs": "Imbuement",
        "loot_functions.rs": "Loot",
        "monsterspell_functions.rs": "MonsterSpell",
    }

    cls = file_class_map.get(fname, "Unknown")

    # Procurar por table.set("methodName", create_function(...))
    # E por funcoes pub fn que sao stubs
    re_table_set = re.compile(r'\.set\(\s*"(\w+)"')
    re_not_impl = re.compile(r'not.implemented|stub|TODO|FIXME|HACK')
    re_noop_fn = re.compile(r'create_function\s*\(\s*\|[^|]*\|\s*Ok\s*\(\s*(?:true|\(\)|LuaNil|0[u_]|false)\s*\)\s*\)')

    for i, line in enumerate(lines):
        m = re_table_set.search(line)
        if m:
            method_name = m.group(1)
            # Verificar se o corpo proximo e um noop
            context = "\n".join(lines[max(0, i-1):min(len(lines), i+8)])

            status = "OK"
            reason = ""

            if re_not_impl.search(context):
                status = "STUB"
                reason = "explicit 'not implemented' marker"
            elif re_noop_fn.search(context):
                status = "SUSPECT"
                reason = "one-liner noop function"

            if status != "OK":
                results.append({
                    "class": cls,
                    "method": method_name,
                    "status": status,
                    "reason": reason,
                    "line": i + 1,
                    "file": filepath,
                    "body_lines": 1,
                })

    return results


def analyze_fallback_index(filepath: str) -> list:
    """
    Procura padroes de __index fallback que retornam nil para metodos desconhecidos.
    Estes nao sao stubs per se, mas gaps: o metodo NAO existe e cai no fallback.
    """
    results = []
    try:
        with open(filepath, "r", encoding="utf-8", errors="replace") as f:
            lines = f.readlines()
    except (IOError, OSError):
        return results

    re_fallback = re.compile(r'(\w+):\{?\}?\(\) not implemented.*returning nil')

    for i, line in enumerate(lines):
        m = re_fallback.search(line)
        if m:
            cls = m.group(1)
            results.append({
                "class": cls,
                "method": "__index_fallback",
                "status": "FALLBACK",
                "reason": "method not registered, falls through to nil",
                "line": i + 1,
                "file": filepath,
                "body_lines": 0,
            })

    return results


def load_usage_data(json_path: str) -> dict:
    """Carrega binding_coverage.json se existir."""
    if not os.path.exists(json_path):
        return {}
    try:
        with open(json_path, "r", encoding="utf-8") as f:
            data = json.load(f)
        # Criar lookup: (class, method) -> calls
        lookup = {}
        for item in data.get("all_bindings", []):
            key = (item["class"], item["method"])
            lookup[key] = item["calls"]
        return lookup
    except (json.JSONDecodeError, IOError):
        return {}


def generate_stub_report(stubs: list, usage: dict, output_path: str):
    """Gera stub_report.txt com stubs priorizados por uso no datapack."""

    # Enriquecer com dados de uso
    for stub in stubs:
        key = (stub["class"], stub["method"])
        stub["usage"] = usage.get(key, 0)

        # Tambem tentar variantes de classe
        alt_classes = {
            "Player": ["Creature"],
            "Monster": ["Creature"],
            "NPC": ["Creature"],
        }
        if stub["usage"] == 0 and stub["class"] in alt_classes:
            for alt in alt_classes[stub["class"]]:
                alt_key = (alt, stub["method"])
                if alt_key in usage:
                    stub["usage"] = usage[alt_key]
                    break

    # Calcular prioridade
    for stub in stubs:
        if stub["status"] == "STUB" and stub["usage"] >= 50:
            stub["priority"] = "CRITICAL"
        elif stub["status"] == "STUB" and stub["usage"] >= 10:
            stub["priority"] = "HIGH"
        elif stub["status"] == "STUB" and stub["usage"] >= 1:
            stub["priority"] = "MEDIUM"
        elif stub["status"] == "STUB":
            stub["priority"] = "LOW"
        elif stub["status"] == "SUSPECT" and stub["usage"] >= 50:
            stub["priority"] = "HIGH"
        elif stub["status"] == "SUSPECT" and stub["usage"] >= 10:
            stub["priority"] = "MEDIUM"
        elif stub["status"] == "SUSPECT":
            stub["priority"] = "LOW"
        else:
            stub["priority"] = "INFO"

    # Ordenar: CRITICAL > HIGH > MEDIUM > LOW > INFO, dentro: por usage desc
    priority_order = {"CRITICAL": 0, "HIGH": 1, "MEDIUM": 2, "LOW": 3, "INFO": 4}
    stubs.sort(key=lambda s: (priority_order.get(s["priority"], 9), -s["usage"]))

    with open(output_path, "w", encoding="utf-8") as f:
        f.write("=" * 78 + "\n")
        f.write("  STUB / NOOP DETECTION REPORT\n")
        f.write("=" * 78 + "\n")

        total = len(stubs)
        by_priority = defaultdict(int)
        by_status = defaultdict(int)
        for s in stubs:
            by_priority[s["priority"]] += 1
            by_status[s["status"]] += 1

        f.write(f"  Total findings: {total}\n")
        f.write(f"  STUB: {by_status.get('STUB', 0)} | SUSPECT: {by_status.get('SUSPECT', 0)} | FALLBACK: {by_status.get('FALLBACK', 0)}\n")
        f.write(f"  CRITICAL: {by_priority.get('CRITICAL', 0)} | HIGH: {by_priority.get('HIGH', 0)} | MEDIUM: {by_priority.get('MEDIUM', 0)} | LOW: {by_priority.get('LOW', 0)}\n")
        f.write("=" * 78 + "\n\n")

        # Agrupar por prioridade
        for prio in ["CRITICAL", "HIGH", "MEDIUM", "LOW", "INFO"]:
            items = [s for s in stubs if s["priority"] == prio]
            if not items:
                continue

            f.write("-" * 78 + "\n")
            f.write(f"  [{prio}] ({len(items)} findings)\n")
            f.write("-" * 78 + "\n")

            for s in items:
                usage_str = f"({s['usage']} calls in datapack)" if s["usage"] > 0 else "(unused in datapack)"
                f.write(f"\n  [{s['status']}] {s['class']}:{s['method']}() {usage_str}\n")
                f.write(f"    File: {os.path.basename(s['file'])}:{s['line']}\n")
                f.write(f"    Reason: {s['reason']}\n")

            f.write("\n")

        # Sumario: classes com mais stubs
        f.write("=" * 78 + "\n")
        f.write("  STUBS BY CLASS\n")
        f.write("=" * 78 + "\n")

        by_class = defaultdict(lambda: {"stub": 0, "suspect": 0, "total_usage": 0})
        for s in stubs:
            by_class[s["class"]]["stub" if s["status"] == "STUB" else "suspect"] += 1
            by_class[s["class"]]["total_usage"] += s["usage"]

        for cls in sorted(by_class.keys(), key=lambda c: -(by_class[c]["stub"] + by_class[c]["suspect"])):
            info = by_class[cls]
            f.write(f"  {cls:20s}  STUB={info['stub']:3d}  SUSPECT={info['suspect']:3d}  usage={info['total_usage']:6d}\n")

    return output_path


def main():
    parser = argparse.ArgumentParser(
        description="Detect stubs/noop bindings in Rust Lua source."
    )
    parser.add_argument("--root", default=None, help="Project root directory")
    parser.add_argument("--out", default=None, help="Output directory")
    args = parser.parse_args()

    # Auto-detect root
    if args.root:
        root = Path(args.root)
    else:
        script_dir = Path(__file__).resolve().parent
        root = script_dir.parent.parent
        if not (root / "src").exists():
            root = Path.cwd()

    output_dir = args.out or str(root / "tools" / "lua_audit")
    os.makedirs(output_dir, exist_ok=True)

    lua_dir = root / "src" / "rust" / "lua"
    refs_path = lua_dir / "refs.rs"
    functions_dir = lua_dir / "functions"

    print(f"Project root: {root}")
    print(f"Analyzing: {lua_dir}")
    print()

    all_stubs = []

    # 1. Analisar refs.rs
    if refs_path.exists():
        stubs = analyze_refs(str(refs_path))
        stub_count = sum(1 for s in stubs if s["status"] != "OK")
        total = len(stubs)
        print(f"  refs.rs: {total} methods found, {stub_count} stubs/suspects")
        all_stubs.extend(s for s in stubs if s["status"] != "OK")
    else:
        print(f"  WARNING: {refs_path} not found")

    # 2. Analisar functions/*.rs
    if functions_dir.exists():
        for rs_file in sorted(functions_dir.glob("*.rs")):
            if rs_file.name == "mod.rs":
                continue
            stubs = analyze_function_file(str(rs_file))
            if stubs:
                print(f"  {rs_file.name}: {len(stubs)} stubs/suspects")
                all_stubs.extend(stubs)

    print()
    print(f"Total stubs/suspects found: {len(all_stubs)}")

    # 3. Carregar dados de uso se disponivel
    usage_path = os.path.join(output_dir, "binding_coverage.json")
    usage = load_usage_data(usage_path)
    if usage:
        print(f"Usage data loaded: {len(usage)} bindings from binding_coverage.json")
    else:
        print("No binding_coverage.json found - run scan_bindings.py first for prioritized report")

    # 4. Gerar relatorio
    report_path = generate_stub_report(all_stubs, usage, os.path.join(output_dir, "stub_report.txt"))
    print(f"\nReport: {report_path}")


if __name__ == "__main__":
    main()
