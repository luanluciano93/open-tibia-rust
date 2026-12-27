#!/usr/bin/env python3
"""Record only missing goldens vs the currently running server on :7173.

Usage:
    python record_missing.py [--limit N] [--only dir1,dir2,...]
"""
from __future__ import annotations
import argparse
import os
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
BIN = ROOT / "target" / "release" / "test_harness.exe"
CASES = ROOT / "cases"
OUT = ROOT / "goldens-canary-full"


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--limit", type=int, default=0, help="stop after N records (0 = no limit)")
    ap.add_argument("--only", type=str, default="", help="comma-separated subdir filter")
    ap.add_argument("--timeout", type=int, default=45)
    ap.add_argument("--game-port", type=int, default=7173)
    ap.add_argument("--login-url", default="http://127.0.0.1:8765/")
    ap.add_argument("--account", default="th_testbot@test.local")
    ap.add_argument("--password", default="test")
    ap.add_argument("--re-record", action="store_true", help="overwrite existing goldens")
    args = ap.parse_args()

    assert BIN.exists(), f"binary not found: {BIN}"
    OUT.mkdir(parents=True, exist_ok=True)

    only = {s.strip() for s in args.only.split(",") if s.strip()}
    yamls = sorted(p for p in CASES.rglob("*.yaml"))

    todo = []
    for y in yamls:
        rel = y.relative_to(CASES)
        if only and rel.parts[0] not in only:
            continue
        golden = OUT / rel.with_suffix(".golden")
        if golden.exists() and not args.re_record:
            continue
        todo.append((y, rel, golden))

    print(f"[record_missing] {len(todo)} missing goldens to record", flush=True)
    ok = 0
    fail = 0
    failures: list[tuple[str, str]] = []
    t0 = time.time()
    for i, (y, rel, golden) in enumerate(todo, 1):
        if args.limit and (ok + fail) >= args.limit:
            break
        golden.parent.mkdir(parents=True, exist_ok=True)
        print(f"[{i:4d}/{len(todo)}] {rel} ... ", end="", flush=True)
        try:
            r = subprocess.run(
                [
                    str(BIN), "record",
                    "--script", str(y),
                    "--output", str(golden),
                    "--game-port", str(args.game_port),
                    "--login-url", args.login_url,
                    "--account", args.account,
                    "--password", args.password,
                    "--json-debug",
                ],
                capture_output=True, text=True, timeout=args.timeout,
            )
            if r.returncode == 0 and golden.exists():
                ok += 1
                print("OK")
            else:
                fail += 1
                tail = (r.stderr or r.stdout or "").strip().splitlines()[-1:][:1]
                msg = tail[0][:120] if tail else f"rc={r.returncode}"
                failures.append((str(rel), msg))
                print(f"FAIL rc={r.returncode} {msg}")
        except subprocess.TimeoutExpired:
            fail += 1
            failures.append((str(rel), "timeout"))
            print("TIMEOUT")
        except Exception as e:
            fail += 1
            failures.append((str(rel), str(e)[:80]))
            print(f"EXCEPTION {e!r}")

    elapsed = time.time() - t0
    print(f"\n=== Recorded: {ok} OK / {fail} FAIL in {elapsed:.0f}s ===")
    if failures:
        print("Failures:")
        for rel, msg in failures[:40]:
            print(f"  - {rel}: {msg}")
    return 0 if fail == 0 else 1


if __name__ == "__main__":
    sys.exit(main())
