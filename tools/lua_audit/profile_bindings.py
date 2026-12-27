#!/usr/bin/env python3
"""
profile_bindings.py — Analyse Lua binding profile output.

Reads `lua_profile_results.txt` (produced by `/test_profile_bindings`
talkaction) and prints a ranked report grouped by performance budget:

    <1us    fast       (getters simples, sem lookup)
    1-10us  ok         (userdata construction, world lookups cached)
    10-50us attention  (RwLock contention, string alloc em hot path)
    >50us   slow       (itera collections, queries pesadas)

Usage:
    python3 tools/lua_audit/profile_bindings.py
    python3 tools/lua_audit/profile_bindings.py --input lua_profile_results.txt
    python3 tools/lua_audit/profile_bindings.py --top 30
    python3 tools/lua_audit/profile_bindings.py --baseline prev.txt  # compare vs baseline
    python3 tools/lua_audit/profile_bindings.py --json             # machine-readable

Exit code:
    0 — all bindings within budget (no "slow" category)
    1 — at least one binding in "slow" category
    2 — parse error / file not found
"""

import argparse
import json
import re
import sys
from pathlib import Path


# ─────────────────────────────────────────────────────────────────────
# Parsing
# ─────────────────────────────────────────────────────────────────────

# Line format:
#   PROFILE:<name>:<us_per_call>us:<category>:ok=<x>/<n>
# <name> may itself contain colons (e.g. "Player:getName"), so we anchor on
# the trailing ":<us>us:<category>:ok=.../..." structure.
# or SUMMARY:
#   PROFILE:SUMMARY:calls=<n> total_ms=<ms> bindings=<n> fast=<n> ok=<n> ...
RE_ENTRY = re.compile(
    r"^PROFILE:(?P<name>.+?):(?P<us>[\d.]+)us:"
    r"(?P<category>fast|ok|attention|slow):ok=(?P<ok>\d+)/(?P<total>\d+)$"
)
RE_SUMMARY = re.compile(r"^PROFILE:SUMMARY:(?P<kvs>.+)$")


def parse_file(path: Path) -> tuple[list[dict], dict]:
    if not path.exists():
        raise FileNotFoundError(f"{path} not found")

    entries: list[dict] = []
    summary: dict = {}

    with path.open("r", encoding="utf-8", errors="replace") as f:
        for lineno, line in enumerate(f, 1):
            line = line.strip()
            if not line or line.startswith("#"):
                continue

            m = RE_ENTRY.match(line)
            if m:
                entries.append({
                    "name": m.group("name"),
                    "us_per_call": float(m.group("us")),
                    "category": m.group("category"),
                    "ok": int(m.group("ok")),
                    "total": int(m.group("total")),
                })
                continue

            m = RE_SUMMARY.match(line)
            if m:
                for kv in m.group("kvs").split():
                    if "=" in kv:
                        k, v = kv.split("=", 1)
                        try:
                            summary[k] = int(v) if v.isdigit() else float(v)
                        except ValueError:
                            summary[k] = v
                continue

    return entries, summary


# ─────────────────────────────────────────────────────────────────────
# Reporting
# ─────────────────────────────────────────────────────────────────────

CATEGORY_ORDER = ["slow", "attention", "ok", "fast"]
CATEGORY_BUDGET = {
    "fast": "<1us",
    "ok": "1-10us",
    "attention": "10-50us",
    "slow": ">=50us  NEEDS OPTIMIZATION",
}


def print_report(entries: list[dict], summary: dict, top: int) -> int:
    if not entries:
        print("No profile entries found.", file=sys.stderr)
        return 2

    entries_sorted = sorted(entries, key=lambda e: -e["us_per_call"])

    # Header
    total_calls = summary.get("calls", sum(e["total"] for e in entries))
    total_ms = summary.get("total_ms", 0)
    print("=" * 78)
    print(f"Lua binding profile — {len(entries)} bindings, "
          f"{total_calls} calls, total {total_ms}ms")
    print("=" * 78)

    # Top-N slowest
    print(f"\nTop {min(top, len(entries))} slowest bindings:")
    print(f"  {'#':>3}  {'time/call':>10}  {'category':<10}  binding")
    print(f"  {'-'*3}  {'-'*10}  {'-'*10}  {'-'*40}")
    for i, e in enumerate(entries_sorted[:top], 1):
        print(f"  {i:>3}  {e['us_per_call']:>8.2f}us  "
              f"{e['category']:<10}  {e['name']}")

    # Per-category breakdown
    print("\nBreakdown by budget:")
    by_cat: dict[str, list[dict]] = {c: [] for c in CATEGORY_ORDER}
    for e in entries_sorted:
        by_cat.setdefault(e["category"], []).append(e)

    for cat in CATEGORY_ORDER:
        items = by_cat.get(cat, [])
        print(f"\n  [{cat.upper()}] {CATEGORY_BUDGET[cat]} "
              f"— {len(items)} bindings")
        if cat in ("slow", "attention"):
            # Always list slow/attention bindings (most important)
            for e in items:
                print(f"    - {e['name']:<40} {e['us_per_call']:>8.2f}us")
        elif items:
            # Just list names for fast/ok
            names = ", ".join(e["name"] for e in items[:10])
            if len(items) > 10:
                names += f" (+{len(items) - 10} more)"
            print(f"    {names}")

    # Verdict
    slow_count = len(by_cat.get("slow", []))
    attention_count = len(by_cat.get("attention", []))
    print("\n" + "=" * 78)
    if slow_count == 0 and attention_count == 0:
        print("OK — all bindings within budget.")
        return 0
    elif slow_count == 0:
        print(f"ATTENTION — {attention_count} binding(s) >=10us. "
              "Review if called in hot loop.")
        return 0
    else:
        print(f"SLOW — {slow_count} binding(s) >=50us. "
              "Needs optimization if called in hot path.")
        return 1


def print_compare(
    current: list[dict],
    baseline: list[dict],
    top: int,
) -> int:
    """Compare current vs baseline, show regressions."""
    base_map = {e["name"]: e["us_per_call"] for e in baseline}

    diffs = []
    for e in current:
        base_us = base_map.get(e["name"])
        if base_us is None:
            continue
        delta_us = e["us_per_call"] - base_us
        delta_pct = (delta_us / base_us * 100.0) if base_us > 0.001 else 0.0
        diffs.append({
            "name": e["name"],
            "current": e["us_per_call"],
            "baseline": base_us,
            "delta_us": delta_us,
            "delta_pct": delta_pct,
        })

    regressions = sorted(
        [d for d in diffs if d["delta_pct"] > 20.0 and d["delta_us"] > 0.5],
        key=lambda d: -d["delta_us"],
    )
    improvements = sorted(
        [d for d in diffs if d["delta_pct"] < -20.0 and d["delta_us"] < -0.5],
        key=lambda d: d["delta_us"],
    )

    print("=" * 78)
    print(f"Comparison — {len(diffs)} bindings matched")
    print("=" * 78)

    print(f"\nRegressions (>20% slower, >0.5us):  {len(regressions)}")
    for d in regressions[:top]:
        print(f"  + {d['name']:<40} "
              f"{d['baseline']:.2f}us -> {d['current']:.2f}us  "
              f"(+{d['delta_pct']:.1f}%)")

    print(f"\nImprovements (>20% faster, >0.5us): {len(improvements)}")
    for d in improvements[:top]:
        print(f"  - {d['name']:<40} "
              f"{d['baseline']:.2f}us -> {d['current']:.2f}us  "
              f"({d['delta_pct']:.1f}%)")

    print("=" * 78)
    return 1 if regressions else 0


# ─────────────────────────────────────────────────────────────────────
# CLI
# ─────────────────────────────────────────────────────────────────────

def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[1])
    ap.add_argument("--input", default="lua_profile_results.txt",
                    help="Profile results file (default: cwd)")
    ap.add_argument("--top", type=int, default=20,
                    help="Show top-N slowest bindings (default: 20)")
    ap.add_argument("--baseline", help="Compare vs baseline file")
    ap.add_argument("--json", action="store_true",
                    help="Emit machine-readable JSON")
    args = ap.parse_args()

    try:
        entries, summary = parse_file(Path(args.input))
    except FileNotFoundError as e:
        print(f"error: {e}", file=sys.stderr)
        return 2

    if args.json:
        print(json.dumps({"summary": summary, "entries": entries}, indent=2))
        return 0

    if args.baseline:
        try:
            base_entries, _ = parse_file(Path(args.baseline))
        except FileNotFoundError as e:
            print(f"error: baseline: {e}", file=sys.stderr)
            return 2
        return print_compare(entries, base_entries, args.top)

    return print_report(entries, summary, args.top)


if __name__ == "__main__":
    sys.exit(main())
