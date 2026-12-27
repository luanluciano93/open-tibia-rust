#!/usr/bin/env python3
"""
find_untested_bindings.py — Bindings IMPLEMENTADOS sem teste.

Usa coverage_matrix.json (gerado por coverage_matrix.py) e lista
bindings com status=UNTESTED, ordenados por uso (calls em datapack).

Para cada binding, sugere uma linha testOne() que poderia ser adicionada
ao test_lua_bindings.lua.

Uso:
  python tools/lua_audit/coverage_matrix.py
  python tools/lua_audit/find_untested_bindings.py [--top N]
"""

import argparse
import json
import sys
from pathlib import Path


# Heuristica simples: para cada classe, supor como instanciar um objeto
# para chamar o metodo. Se nao tiver uma instanciação conhecida, reportLine SKIP.
CLASS_INSTANCE_SNIPPETS = {
    "Player": "player",  # passado pela talkaction
    "Creature": "player",  # Player IS-A Creature
    "Monster": "Game.createMonster('rat', player:getPosition())",
    "Npc": "Game.getNpcByName('Niete')",
    "Tile": "Tile(player:getPosition())",
    "Item": "Game.createItem(2160, 1)",  # crystal coin
    "ItemType": "ItemType(2160)",
    "MonsterType": "MonsterType('rat')",
    "NpcType": "NpcType('Niete')",
    "Position": "Position(100, 100, 7)",
    "Combat": "Combat()",
    "Condition": "Condition(CONDITION_POISON)",
    "ModalWindow": "ModalWindow({id=1, title='t', message='m'})",
    "NetworkMessage": "NetworkMessage()",
    "OutputMessage": "NetworkMessage()",
    "Spell": "Spell('instant')",
    "Action": "Action()",
    "TalkAction": "TalkAction('/probe')",
    "MoveEvent": "MoveEvent()",
    "CreatureEvent": "CreatureEvent('probe')",
    "GlobalEvent": "GlobalEvent('probe')",
    "Weapon": "Weapon(WEAPON_SWORD)",
    "Vocation": "Vocation(1)",
    "Guild": "player:getGuild()",  # may be nil
    "Party": "player:getParty()",  # may be nil
    "House": "player:getHouse()",
    "Town": "Town(1)",
    "Zone": "Zone('probe-zone')",
    "Imbuement": "Imbuement(1)",
    "Mount": "Mount(1)",
    "Loot": "Loot()",
    "MonsterSpell": "MonsterSpell()",
    "Container": "player:getSlotItem(CONST_SLOT_BACKPACK)",
    "Charm": "Charm(1)",
    "result": "db.storeQuery('SELECT 1 as x')",
    "db": None,  # static only
    "Game": None,  # static only
    "_global": None,  # static only
    "configManager": None,  # static only
    "Bank": None,  # static only
    "Webhook": None,  # static only
}


# Classes cujos nomes NAO sao construtoras (static ou namespace).
STATIC_CLASSES = {
    "Game",
    "_global",
    "configManager",
    "Bank",
    "Webhook",
    "db",
    "KV",
    "Encounter",
    "Hireling",
    "EventCallback",
}


def make_test_hint(cls: str, method: str) -> str:
    """
    Retorna uma sugestao de linha testOne() que testaria cls:method.
    """
    if cls in STATIC_CLASSES:
        if cls == "_global":
            return f'testOne(results, "_global", "{method}", ' \
                   f'safeCall(function() return {method}() end), "not_nil")'
        return f'testOne(results, "{cls}", "{method}", ' \
               f'safeCall(function() return {cls}.{method}() end), "not_nil")'

    instance = CLASS_INSTANCE_SNIPPETS.get(cls)
    if instance is None:
        return f'-- testOne(results, "{cls}", "{method}", ...) -- manual setup required'

    # Se instance ja e uma var local (player), nao chamar construtor.
    if instance in ("player",):
        return (
            f'testOne(results, "{cls}", "{method}", '
            f'safeCall(function() return {instance}:{method}() end), "not_nil")'
        )

    # Senao, criar local e usar
    return (
        f'do local obj = {instance} if obj then '
        f'testOne(results, "{cls}", "{method}", '
        f'safeCall(function() return obj:{method}() end), "not_nil") end end'
    )


def main():
    parser = argparse.ArgumentParser(
        description="Report UNTESTED Lua bindings with suggestions."
    )
    parser.add_argument(
        "--matrix",
        default=None,
        help="Path to coverage_matrix.json",
    )
    parser.add_argument(
        "--top",
        type=int,
        default=None,
        help="Limit output to top-N (by usage). Default: all.",
    )
    parser.add_argument(
        "--include-unused",
        action="store_true",
        help="Include UNTESTED bindings with 0 calls (default: skip them).",
    )
    args = parser.parse_args()

    if args.matrix:
        matrix_path = Path(args.matrix)
    else:
        root = Path(__file__).resolve().parent.parent.parent
        matrix_path = root / "tools" / "lua_audit" / "coverage_matrix.json"

    if not matrix_path.exists():
        print(f"ERROR: {matrix_path} not found. Run coverage_matrix.py first.",
              file=sys.stderr)
        sys.exit(1)

    data = json.loads(matrix_path.read_text(encoding="utf-8"))
    rows = data.get("rows", [])
    untested = [r for r in rows if r["status"] == "UNTESTED"]

    if not args.include_unused:
        untested = [r for r in untested if r["used"] > 0]

    # Sort: higher usage first
    untested.sort(key=lambda r: -r["used"])

    if args.top:
        untested = untested[: args.top]

    print(f"# UNTESTED BINDINGS (implemented but not in test_lua_bindings.lua)")
    print(f"# Total listed: {len(untested)}")
    if args.include_unused:
        print("# (including bindings with 0 calls in datapack)")
    else:
        print("# (only bindings with >=1 call in datapack)")
    print("")
    print(f"{'uses':>6s}  {'class':20s} {'method':40s}  suggested test")
    print("-" * 120)
    for r in untested:
        hint = make_test_hint(r["class"], r["method"])
        print(f"{r['used']:6d}  {r['class']:20.20s} {r['method']:40.40s}  {hint}")


if __name__ == "__main__":
    main()
