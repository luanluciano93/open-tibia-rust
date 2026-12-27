#!/usr/bin/env python3
"""Re-run only the DIVERGE cases and capture opcodes + first bytes of the divergent packet."""
from __future__ import annotations
import json
import re
import subprocess
import sys
from collections import Counter, defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
BIN = ROOT / "target" / "release" / "test_harness.exe"
CASES = ROOT / "cases"
GOLDENS = ROOT / "goldens-canary-full"

CANARY_RE = re.compile(r"Canary\s+opcodes?:\s*([^\r\n]*)")
RUST_RE = re.compile(r"Rust\s+opcodes?:\s*([^\r\n]*)")
ACTION_RE = re.compile(r"DIVERGENCE after action:\s*([^\r\n]*)")
LENGTH_RE = re.compile(r"Length mismatch:\s*Canary sent\s*(\d+)\s*packets?,\s*Rust sent\s*(\d+)")


def main() -> int:
    rpt = json.load(open(ROOT / "crossval_full_report.json"))
    diverge_cases = [d["case"] for d in rpt["diverge"]]

    results = []
    op_canary = Counter()
    op_rust = Counter()
    by_category = defaultdict(list)

    for i, case in enumerate(diverge_cases, 1):
        yaml = CASES / case
        golden = GOLDENS / case.replace(".yaml", ".golden")
        if not yaml.exists() or not golden.exists():
            continue
        r = subprocess.run(
            [str(BIN), "replay", "--script", str(yaml), "--golden", str(golden),
             "--game-port", "7173", "--login-url", "http://127.0.0.1:8765/",
             "--account", "th_testbot@test.local", "--password", "test"],
            capture_output=True, timeout=45,
        )
        raw = (r.stdout + r.stderr).decode("utf-8", errors="replace")
        m_c = CANARY_RE.search(raw)
        m_r = RUST_RE.search(raw)
        m_a = ACTION_RE.search(raw)
        m_l = LENGTH_RE.search(raw)
        canary_ops = m_c.group(1).strip() if m_c else ""
        rust_ops = m_r.group(1).strip() if m_r else ""
        action = m_a.group(1).strip() if m_a else ""
        lens = f"C={m_l.group(1)} R={m_l.group(2)}" if m_l else ""
        c_first = canary_ops.split()[0] if canary_ops else ""
        r_first = rust_ops.split()[0] if rust_ops else ""
        op_canary[c_first] += 1
        op_rust[r_first] += 1
        cat = case.split("\\")[0].split("/")[0]
        if "\\" not in case and "/" not in case:
            cat = "_root"
        entry = {"case": case, "action": action, "canary_ops": canary_ops,
                 "rust_ops": rust_ops, "lens": lens, "c_first": c_first, "r_first": r_first}
        by_category[cat].append(entry)
        results.append(entry)
        print(f"[{i:2d}/{len(diverge_cases)}] {case}: C={canary_ops} | R={rust_ops}")

    with (ROOT / "crossval_diverges_detailed.md").open("w", encoding="utf-8") as f:
        f.write("# DIVERGE detailed analysis (session 21)\n\n")
        f.write(f"Total DIVERGE: {len(results)}\n\n")
        f.write("## Top missing opcodes (Canary sent, Rust missing)\n\n")
        for op, n in op_canary.most_common(15):
            if op:
                f.write(f"- `{op}`: {n}\n")
        f.write("\n## Top extra opcodes (Rust sent, Canary did not)\n\n")
        for op, n in op_rust.most_common(15):
            if op:
                f.write(f"- `{op}`: {n}\n")
        for cat in sorted(by_category):
            f.write(f"\n## {cat} ({len(by_category[cat])} cases)\n\n")
            for e in by_category[cat]:
                f.write(f"- `{e['case']}`\n")
                f.write(f"  - action: `{e['action']}`\n")
                f.write(f"  - len: {e['lens']}\n")
                f.write(f"  - canary: `{e['canary_ops']}`\n")
                f.write(f"  - rust:   `{e['rust_ops']}`\n")

    (ROOT / "crossval_diverges_detailed.json").write_text(
        json.dumps({"cases": results, "canary_counter": op_canary.most_common(),
                    "rust_counter": op_rust.most_common()}, indent=2),
        encoding="utf-8",
    )
    print(f"\nReport: {ROOT / 'crossval_diverges_detailed.md'}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
