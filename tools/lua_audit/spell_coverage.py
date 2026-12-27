#!/usr/bin/env python3
"""Spell coverage scanner.

Cruza o registry Lua de spells (data/scripts/spells/** e
data-otservbr-global/scripts/spells/**) com o registry Rust
(src/rust/game/spell_registry.rs). Reporta:

- Total de spells Lua registradas (com spell:register())
- Total de spells hardcoded no Rust (classificadas)
- Spells sem id() (anônimas) ou sem words() (não matchable)
- IDs duplicados e words duplicadas
- Spells com group inconsistente (sem group() OU com group diferente
  entre arquivos com o mesmo name)

Uso:
    python tools/lua_audit/spell_coverage.py

Gera:
    tools/lua_audit/spell_coverage.json
"""

from __future__ import annotations

import json
import re
import sys
from collections import defaultdict
from pathlib import Path

# ---------------------------------------------------------------------------
# Paths
# ---------------------------------------------------------------------------

SCRIPT_DIR = Path(__file__).resolve().parent
PROJECT_ROOT = SCRIPT_DIR.parent.parent

LUA_SPELL_DIRS = [
    PROJECT_ROOT / "data" / "scripts" / "spells",
    PROJECT_ROOT / "data-otservbr-global" / "scripts" / "spells",
]

RUST_SPELL_REGISTRY = PROJECT_ROOT / "src" / "rust" / "game" / "spell_registry.rs"

OUTPUT_JSON = SCRIPT_DIR / "spell_coverage.json"

# ---------------------------------------------------------------------------
# Regexes para parsing Lua
# ---------------------------------------------------------------------------

RE_SPELL_CTOR = re.compile(r'\bSpell\s*\(\s*"(?P<kind>[^"]+)"\s*\)')
RE_SPELL_REGISTER = re.compile(r':register\s*\(\s*\)')
RE_SPELL_ID = re.compile(r':id\s*\(\s*(-?\d+)\s*\)')
RE_SPELL_NAME = re.compile(r':name\s*\(\s*"([^"]*)"\s*\)')
RE_SPELL_WORDS = re.compile(r':words\s*\(\s*"([^"]*)"\s*\)')
RE_SPELL_GROUP = re.compile(r':group(?!Cooldown)\s*\(\s*([^)]+?)\s*\)')
RE_SPELL_COOLDOWN = re.compile(r':cooldown\s*\(\s*([^)]+?)\s*\)')
RE_SPELL_MANA = re.compile(r':mana\s*\(\s*(\d+)\s*\)')
RE_SPELL_LEVEL = re.compile(r':level\s*\(\s*(\d+)\s*\)')

# ---------------------------------------------------------------------------
# Parsing
# ---------------------------------------------------------------------------


def parse_lua_spell_file(path: Path) -> list[dict]:
    """Extrai cada declaração de spell do arquivo.

    Um arquivo pode declarar mais de uma spell (raro mas existe).
    Retorna lista de dicts com campos encontrados.
    """
    try:
        text = path.read_text(encoding="utf-8", errors="replace")
    except OSError:
        return []

    # Strip comments (linha começando com --) para evitar falsos positivos.
    lines = []
    for line in text.splitlines():
        stripped = line.lstrip()
        if stripped.startswith("--"):
            continue
        lines.append(line)
    clean = "\n".join(lines)

    # Separa em "blocos" por ocorrência de Spell(...). Cada bloco é um spell.
    spell_starts = [m.start() for m in RE_SPELL_CTOR.finditer(clean)]
    if not spell_starts:
        return []

    spells: list[dict] = []
    spell_starts.append(len(clean))  # sentinel
    for idx in range(len(spell_starts) - 1):
        block = clean[spell_starts[idx] : spell_starts[idx + 1]]

        kind_match = RE_SPELL_CTOR.search(block)
        kind = kind_match.group("kind") if kind_match else None
        registered = bool(RE_SPELL_REGISTER.search(block))

        id_match = RE_SPELL_ID.search(block)
        name_match = RE_SPELL_NAME.search(block)
        words_match = RE_SPELL_WORDS.search(block)
        group_match = RE_SPELL_GROUP.search(block)
        cd_match = RE_SPELL_COOLDOWN.search(block)
        mana_match = RE_SPELL_MANA.search(block)
        level_match = RE_SPELL_LEVEL.search(block)

        spells.append(
            {
                "file": str(path.relative_to(PROJECT_ROOT)).replace("\\", "/"),
                "kind": kind,  # "instant", "rune", "conjure"...
                "registered": registered,
                "id": int(id_match.group(1)) if id_match else None,
                "name": name_match.group(1) if name_match else None,
                "words": words_match.group(1) if words_match else None,
                "group": group_match.group(1).strip() if group_match else None,
                "cooldown_raw": cd_match.group(1).strip() if cd_match else None,
                "mana": int(mana_match.group(1)) if mana_match else None,
                "level": int(level_match.group(1)) if level_match else None,
            }
        )

    return spells


def scan_lua_spells() -> list[dict]:
    spells: list[dict] = []
    for base in LUA_SPELL_DIRS:
        if not base.exists():
            continue
        for path in base.rglob("*.lua"):
            # Pular exemplo
            if path.name.startswith("#"):
                continue
            spells.extend(parse_lua_spell_file(path))
    return spells


# ---------------------------------------------------------------------------
# Parsing Rust
# ---------------------------------------------------------------------------


def parse_rust_hardcoded() -> list[str]:
    """Extrai o array `hardcoded_words` e depois o match `apply_spell_profile`.

    Retorna apenas as palavras que têm um profile classificado (attack_type
    diferente de None).
    """
    text = RUST_SPELL_REGISTRY.read_text(encoding="utf-8", errors="replace")

    # Lista completa de hardcoded_words (registry completo).
    m = re.search(r"let\s+hardcoded_words\s*=\s*\[(.*?)\];", text, re.DOTALL)
    all_words: list[str] = []
    if m:
        for line in m.group(1).splitlines():
            wm = re.search(r'"([^"]+)"', line)
            if wm:
                all_words.append(wm.group(1))

    # Words que aparecem com match arm *não* terminado por `=> {}` (ou seja,
    # têm classificação real). Olhamos por ` "xxx" => {` seguido de algo
    # além de `}`.
    profile_section = re.search(
        r"fn\s+apply_spell_profile\s*\([^)]*\)\s*\{(.*?)^\}", text, re.DOTALL | re.MULTILINE
    )
    classified: list[str] = []
    if profile_section:
        # match " xxx yyy" => { ... content ... }
        for arm in re.finditer(
            r'"([^"]+)"\s*=>\s*\{([^}]*)\}', profile_section.group(1), re.DOTALL
        ):
            body = arm.group(2).strip()
            if body:
                classified.append(arm.group(1))

    return {"all": all_words, "classified": classified}


# ---------------------------------------------------------------------------
# Análise cruzada
# ---------------------------------------------------------------------------


def analyse(lua_spells: list[dict], rust_info: dict) -> dict:
    rust_all = set(rust_info["all"])
    rust_classified = set(rust_info["classified"])

    registered = [s for s in lua_spells if s["registered"]]
    not_registered = [s for s in lua_spells if not s["registered"]]

    # Anônimas: não têm words() OU não têm id()
    anonymous_no_words = [s for s in registered if not s["words"]]
    anonymous_no_id = [s for s in registered if s["id"] is None]

    # Duplicate IDs e duplicate words (casos distintos).
    id_counter: dict[int, list[dict]] = defaultdict(list)
    words_counter: dict[str, list[dict]] = defaultdict(list)
    for s in registered:
        if s["id"] is not None:
            id_counter[s["id"]].append(s)
        if s["words"]:
            words_counter[s["words"].lower()].append(s)

    duplicate_ids = {sid: files for sid, files in id_counter.items() if len(files) > 1}
    duplicate_words = {w: files for w, files in words_counter.items() if len(files) > 1}

    # Group inconsistente: spells sem group() explícito são suspeitas.
    # Monstros (data/scripts/spells/monster/) legitimamente não têm group,
    # então separamos player-facing das internas para priorização.
    def is_player_facing(path: str) -> bool:
        return "/spells/monster/" not in path

    missing_group_all = [s for s in registered if not s["group"]]
    missing_group_player_facing = [s for s in missing_group_all if is_player_facing(s["file"])]
    missing_group = missing_group_player_facing  # usado em report
    missing_id_player_facing = [
        s for s in registered if s["id"] is None and is_player_facing(s["file"])
    ]

    # Spells Lua classificadas pelo fallback hardcoded Rust (subset pequeno).
    lua_words = {s["words"].lower() for s in registered if s["words"]}
    rust_covered_by_lua = sorted(rust_classified & lua_words)
    rust_orphan_hardcoded = sorted(rust_classified - lua_words)
    lua_not_in_rust = sorted(lua_words - rust_all)

    return {
        "lua": {
            "total_registered": len(registered),
            "total_not_registered": len(not_registered),
            "anonymous_no_words": [
                {"file": s["file"], "name": s["name"]} for s in anonymous_no_words
            ],
            "anonymous_no_id": [
                {"file": s["file"], "name": s["name"], "words": s["words"]}
                for s in anonymous_no_id
            ],
            "duplicate_ids": {
                str(sid): [
                    {"file": s["file"], "name": s["name"], "words": s["words"]}
                    for s in lst
                ]
                for sid, lst in duplicate_ids.items()
            },
            "duplicate_words": {
                w: [{"file": s["file"], "id": s["id"], "name": s["name"]} for s in lst]
                for w, lst in duplicate_words.items()
            },
            "missing_group_total": len(missing_group_all),
            "missing_group_player_facing": [
                {"file": s["file"], "name": s["name"], "words": s["words"]}
                for s in missing_group
            ],
            "missing_id_player_facing": [
                {"file": s["file"], "name": s["name"], "words": s["words"]}
                for s in missing_id_player_facing
            ],
        },
        "rust": {
            "total_hardcoded": len(rust_all),
            "total_classified": len(rust_classified),
            "classified": sorted(rust_classified),
        },
        "cross_reference": {
            "rust_classified_covered_by_lua": rust_covered_by_lua,
            "rust_classified_without_lua": rust_orphan_hardcoded,
            "lua_words_not_in_rust_count": len(lua_not_in_rust),
            "lua_words_not_in_rust_sample": lua_not_in_rust[:20],
        },
    }


# ---------------------------------------------------------------------------
# Main
# ---------------------------------------------------------------------------


def main() -> int:
    lua_spells = scan_lua_spells()
    rust_info = parse_rust_hardcoded()

    report = analyse(lua_spells, rust_info)

    # Summary impresso
    print("=" * 70)
    print("SPELL COVERAGE")
    print("=" * 70)
    print(f"Lua spells registered: {report['lua']['total_registered']}")
    print(f"Lua spells NOT registered: {report['lua']['total_not_registered']}")
    print(
        f"Rust hardcoded words: {report['rust']['total_hardcoded']} "
        f"({report['rust']['total_classified']} classified)"
    )
    print()
    print("Gaps:")
    print(f"  anonymous_no_words: {len(report['lua']['anonymous_no_words'])}")
    print(f"  anonymous_no_id (total): {len(report['lua']['anonymous_no_id'])}")
    print(
        f"  anonymous_no_id (player-facing): "
        f"{len(report['lua']['missing_id_player_facing'])}"
    )
    print(f"  duplicate_ids: {len(report['lua']['duplicate_ids'])}")
    print(f"  duplicate_words: {len(report['lua']['duplicate_words'])}")
    print(
        f"  missing_group: {report['lua']['missing_group_total']} total "
        f"({len(report['lua']['missing_group_player_facing'])} player-facing)"
    )
    print(
        f"  lua spells NOT covered by rust fallback: "
        f"{report['cross_reference']['lua_words_not_in_rust_count']}"
    )

    OUTPUT_JSON.write_text(json.dumps(report, indent=2, ensure_ascii=False), encoding="utf-8")
    print(f"\nJSON salvo em: {OUTPUT_JSON.relative_to(PROJECT_ROOT)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
