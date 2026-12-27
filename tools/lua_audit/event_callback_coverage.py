#!/usr/bin/env python3
"""Event callback coverage scanner.

Cruza:
- Callbacks DISPATCHED em Rust (src/rust/**), isto é, chamadas a
  `dispatch_event_callback(lua, "...", ...)` — é a única forma de um
  EventCallback Lua rodar.
- Callbacks USED em scripts Lua (data/scripts/** e
  data-otservbr-global/scripts/**), isto é, identificadores que scripts
  registram em `function callback.<nome>(...)`.

Reporta:
- missing_dispatch: callbacks USED por scripts mas nunca dispatched
  (BUG: silent no-op).
- unused_dispatch: callbacks dispatched no Rust mas sem script Lua
  registrando — é dead code ou prep futuro.
- Name mismatches (legado): mapeia variantes suspeitas.

Uso:
    python tools/lua_audit/event_callback_coverage.py

Gera:
    tools/lua_audit/event_callback_coverage.json
"""

from __future__ import annotations

import json
import re
import sys
from collections import defaultdict
from pathlib import Path

SCRIPT_DIR = Path(__file__).resolve().parent
PROJECT_ROOT = SCRIPT_DIR.parent.parent

RUST_SRC = PROJECT_ROOT / "src" / "rust"

LUA_DIRS = [
    PROJECT_ROOT / "data" / "scripts",
    PROJECT_ROOT / "data-otservbr-global" / "scripts",
]

OUTPUT_JSON = SCRIPT_DIR / "event_callback_coverage.json"

# ---------------------------------------------------------------------------
# Rust parse
# ---------------------------------------------------------------------------

RE_DISPATCH_CALL = re.compile(
    r'dispatch_event_callback\s*\(\s*'
    r'[^,]+,\s*'  # lua
    r'"([a-zA-Z_][a-zA-Z0-9_]*)"',  # nome do callback
    re.MULTILINE | re.DOTALL,
)


def scan_rust_dispatches() -> dict[str, list[str]]:
    """Retorna {callback_name: [files]} para cada dispatch_event_callback."""
    dispatches: dict[str, list[str]] = defaultdict(list)

    for path in RUST_SRC.rglob("*.rs"):
        try:
            text = path.read_text(encoding="utf-8", errors="replace")
        except OSError:
            continue

        # Pular comentários simples de linha (// dispatch_event_callback)
        # para evitar falsos positivos — mas a regex abaixo é contextual:
        # exige os parênteses e string.
        for m in RE_DISPATCH_CALL.finditer(text):
            cb = m.group(1)
            rel = str(path.relative_to(PROJECT_ROOT)).replace("\\", "/")
            if rel not in dispatches[cb]:
                dispatches[cb].append(rel)

    return dict(dispatches)


# ---------------------------------------------------------------------------
# Lua parse
# ---------------------------------------------------------------------------

# Pega `function callback.<nome>(...)`. `callback` é sempre o nome da variável
# local atribuída a `EventCallback(...)` nos scripts do Canary.
RE_CALLBACK_FN = re.compile(
    r'function\s+([A-Za-z_][A-Za-z0-9_]*)\s*\.\s*([a-zA-Z_][a-zA-Z0-9_]*)\s*\('
)
RE_EVENT_CALLBACK_CTOR = re.compile(r'\b([A-Za-z_][A-Za-z0-9_]*)\s*=\s*EventCallback\s*\(')
RE_REGISTER_CALL = re.compile(r':\s*register\s*\(\s*\)')


def scan_lua_usages() -> dict[str, list[str]]:
    """Retorna {callback_name: [files]} onde o callback é registrado em scripts.

    Limita-se a arquivos que contenham `EventCallback(` e `:register()`
    para reduzir falsos positivos.
    """
    usages: dict[str, list[str]] = defaultdict(list)

    for base in LUA_DIRS:
        if not base.exists():
            continue
        for path in base.rglob("*.lua"):
            try:
                text = path.read_text(encoding="utf-8", errors="replace")
            except OSError:
                continue

            # Remove comentários de linha para não casar exemplos comentados.
            cleaned_lines = []
            for line in text.splitlines():
                stripped = line.lstrip()
                if stripped.startswith("--"):
                    continue
                cleaned_lines.append(line)
            cleaned = "\n".join(cleaned_lines)

            if "EventCallback(" not in cleaned:
                continue
            if not RE_REGISTER_CALL.search(cleaned):
                continue

            # Pegar variáveis atribuídas a EventCallback(...) — usualmente
            # `callback` mas há casos raros de outro nome.
            ec_vars = {m.group(1) for m in RE_EVENT_CALLBACK_CTOR.finditer(cleaned)}
            if not ec_vars:
                continue

            rel = str(path.relative_to(PROJECT_ROOT)).replace("\\", "/")

            # Procurar function <var>.<nome>(...) nas variáveis válidas.
            for m in RE_CALLBACK_FN.finditer(cleaned):
                var, fn = m.group(1), m.group(2)
                if var not in ec_vars:
                    continue
                if rel not in usages[fn]:
                    usages[fn].append(rel)

    return dict(usages)


# ---------------------------------------------------------------------------
# Cross-reference
# ---------------------------------------------------------------------------

# Heurística para sugerir name mismatches: se existir um dispatched com
# prefixo "on" (ex: onMonsterOnDropLoot) que depois de normalizar se
# aproxima de um usage, marcamos. Não é o caso corrente — o bug histórico
# já foi corrigido — mas mantém a auditoria.
def normalize(name: str) -> str:
    n = name.lower()
    n = re.sub(r'^on', '', n)
    return re.sub(r'[^a-z0-9]', '', n)


def find_near_matches(missing: list[str], dispatched: list[str]) -> dict[str, list[str]]:
    out: dict[str, list[str]] = {}
    norm_dispatched = {normalize(d): d for d in dispatched}
    for m in missing:
        nm = normalize(m)
        if nm in norm_dispatched and norm_dispatched[nm] != m:
            out[m] = [norm_dispatched[nm]]
    return out


def analyse(
    dispatched: dict[str, list[str]],
    usages: dict[str, list[str]],
) -> dict:
    dispatched_set = set(dispatched.keys())
    usages_set = set(usages.keys())

    missing_dispatch = sorted(usages_set - dispatched_set)
    unused_dispatch = sorted(dispatched_set - usages_set)
    matched = sorted(usages_set & dispatched_set)

    near = find_near_matches(missing_dispatch, list(dispatched_set))

    return {
        "dispatched_in_rust": sorted(dispatched_set),
        "used_in_scripts": sorted(usages_set),
        "matched": matched,
        "missing_dispatch": missing_dispatch,
        "unused_dispatch": unused_dispatch,
        "suggested_name_matches": near,
        "details": {
            "dispatched": {k: dispatched[k] for k in sorted(dispatched)},
            "usages": {k: usages[k] for k in sorted(usages)},
        },
    }


# ---------------------------------------------------------------------------
# Main
# ---------------------------------------------------------------------------


def main() -> int:
    dispatched = scan_rust_dispatches()
    usages = scan_lua_usages()
    report = analyse(dispatched, usages)

    print("=" * 70)
    print("EVENT CALLBACK COVERAGE")
    print("=" * 70)
    print(f"Dispatched in Rust: {len(report['dispatched_in_rust'])}")
    print(f"Used in scripts: {len(report['used_in_scripts'])}")
    print(f"Matched: {len(report['matched'])}")
    print(f"Missing dispatch (BUG — silent no-op): {len(report['missing_dispatch'])}")
    print(f"Unused dispatch (dead code / prep): {len(report['unused_dispatch'])}")
    if report["suggested_name_matches"]:
        print(f"\nSuspected name mismatches:")
        for used, candidates in report["suggested_name_matches"].items():
            print(f"  used={used}  dispatched_as={candidates}")

    if report["missing_dispatch"]:
        print("\nMissing dispatch (primeiros 20):")
        for name in report["missing_dispatch"][:20]:
            files = usages[name][:2]
            print(f"  {name}  -> {files}")

    OUTPUT_JSON.write_text(json.dumps(report, indent=2, ensure_ascii=False), encoding="utf-8")
    print(f"\nJSON salvo em: {OUTPUT_JSON.relative_to(PROJECT_ROOT)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
