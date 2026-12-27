#!/usr/bin/env python3
"""
parse_binding_results.py — Parse Lua binding test results and compare goldens.

Two modes:
  parse   — Extract LUA_TEST: lines from test_harness JSON, produce results file
  compare — Diff a golden baseline vs test results, show MATCH/DIVERGE/REGRESSION

Usage:
    # Parse test_harness JSON output to a results file:
    python3 parse_binding_results.py parse --json golden.json [--output results.txt] [--color]

    # Compare golden (Canary C++) vs results (Rust):
    python3 parse_binding_results.py compare --golden golden_canary.txt --results results_rust.txt [--color]

    # Legacy mode (no subcommand): same as parse
    python3 parse_binding_results.py golden.json [--output last_run.txt] [--color]

Exit code:
    parse:   0 if all pass, 1 if any fail, 2 on error
    compare: 0 if all match, 1 if any diverge/regress, 2 on error
"""

import argparse
import json
import re
import sys
from collections import defaultdict
from pathlib import Path


# ─────────────────────────────────────────────────────────────────────
# JSON parsing (extract LUA_TEST: lines from test_harness output)
# ─────────────────────────────────────────────────────────────────────

def decode_hex_payload(hex_str: str) -> bytes:
    """Decode a hex string (space-separated, possibly multi-line) to bytes."""
    clean = hex_str.replace("\n", " ").strip()
    parts = clean.split()
    return bytes(int(h, 16) for h in parts)


def extract_text_from_b4_packet(hex_str: str) -> str | None:
    """Extract the text string from a 0xB4 TextMessage packet.

    Packet layout: B4 <u8 msg_type> <u16le string_len> <string bytes>
    """
    data = decode_hex_payload(hex_str)
    if len(data) < 4 or data[0] != 0xB4:
        return None

    str_len = int.from_bytes(data[2:4], "little")
    if len(data) < 4 + str_len:
        return None

    try:
        return data[4:4 + str_len].decode("utf-8", errors="replace")
    except Exception:
        return None


def parse_lua_test_line(text: str) -> dict | None:
    """Parse a LUA_TEST: line into a structured result.

    Formats:
        LUA_TEST:PASS:Class:method:detail
        LUA_TEST:FAIL:Class:method:detail
        LUA_TEST:SKIP:Class:method:detail
        LUA_TEST:SUMMARY:passed:failed:skipped:total
    """
    if not text.startswith("LUA_TEST:"):
        return None

    parts = text.split(":", 4)  # max 5 parts
    if len(parts) < 3:
        return None

    kind = parts[1]

    if kind == "SUMMARY":
        # New format: SUMMARY:passed:failed:skipped:total
        # Legacy format: SUMMARY:passed:total
        try:
            if len(parts) >= 5:
                return {
                    "type": "summary",
                    "passed": int(parts[2]),
                    "failed": int(parts[3]),
                    "skipped": int(parts[4].split(":")[0]) if ":" in parts[4] else int(parts[4]),
                    "total": int(parts[4].split(":")[1]) if ":" in parts[4] else None,
                }
            elif len(parts) >= 4:
                return {
                    "type": "summary",
                    "passed": int(parts[2]),
                    "failed": 0,
                    "skipped": 0,
                    "total": int(parts[3]),
                }
        except ValueError:
            return None
    elif kind in ("PASS", "FAIL", "SKIP"):
        if len(parts) >= 4:
            return {
                "type": "result",
                "status": kind,
                "class": parts[2],
                "method": parts[3],
                "detail": parts[4] if len(parts) >= 5 else "",
            }

    return None


def extract_results_from_json(json_path: str) -> tuple[list[dict], dict | None]:
    """Extract all LUA_TEST results from a test_harness JSON debug file.

    Returns (results_list, summary_dict_or_none).
    """
    with open(json_path, "r", encoding="utf-8") as f:
        data = json.load(f)

    results = []
    summary = None

    for action in data.get("actions", []):
        for pkt in action.get("response_packets", []):
            if pkt.get("opcode") != "0xB4":
                continue

            hex_str = pkt.get("hex", "")
            text = extract_text_from_b4_packet(hex_str)
            if text is None:
                continue

            parsed = parse_lua_test_line(text)
            if parsed is None:
                continue

            if parsed["type"] == "summary":
                summary = parsed
            elif parsed["type"] == "result":
                results.append(parsed)

    return results, summary


# ─────────────────────────────────────────────────────────────────────
# Results file I/O
# ─────────────────────────────────────────────────────────────────────

def save_results_file(path: str, results: list[dict], summary: dict | None):
    """Save results in a parseable format.

    Format per line: STATUS:Class:method:detail
    """
    with open(path, "w", encoding="utf-8", newline="\n") as f:
        f.write("# Lua Binding Test Results\n")
        f.write("# Generated by parse_binding_results.py\n")
        if summary:
            passed = summary.get("passed", 0)
            failed = summary.get("failed", 0)
            skipped = summary.get("skipped", 0)
            total = summary.get("total") or (passed + failed + skipped)
            f.write(f"# Summary: {passed} PASS, {failed} FAIL, {skipped} SKIP (total {total})\n")
        f.write("# Format: STATUS:Class:method:detail\n")
        f.write("#\n")

        for r in sorted(results, key=lambda x: (x["class"], x["method"])):
            detail = r.get("detail", r.get("value", ""))
            f.write(f"{r['status']}:{r['class']}:{r['method']}:{detail}\n")

        if summary:
            passed = summary.get("passed", 0)
            failed = summary.get("failed", 0)
            skipped = summary.get("skipped", 0)
            total = summary.get("total") or (passed + failed + skipped)
            f.write(f"\nSUMMARY:{passed}:{failed}:{skipped}:{total}\n")


def load_results_file(path: str) -> dict[str, dict]:
    """Load a results file and return {Class:method -> {status, detail}} map."""
    entries = {}
    try:
        with open(path, "r", encoding="utf-8") as f:
            for line in f:
                line = line.strip()
                if not line or line.startswith("#") or line.startswith("SUMMARY:"):
                    continue
                parts = line.split(":", 3)
                if len(parts) >= 3 and parts[0] in ("PASS", "FAIL", "SKIP"):
                    key = f"{parts[1]}:{parts[2]}"
                    entries[key] = {
                        "status": parts[0],
                        "class": parts[1],
                        "method": parts[2],
                        "detail": parts[3] if len(parts) >= 4 else "",
                    }
    except FileNotFoundError:
        pass
    return entries


# ─────────────────────────────────────────────────────────────────────
# Report formatting
# ─────────────────────────────────────────────────────────────────────

def format_parse_report(results: list[dict], summary: dict | None,
                        color: bool = False) -> str:
    """Format test results into a human-readable report."""
    if color:
        RED, GREEN, YELLOW, CYAN, BOLD, RESET = (
            "\033[31m", "\033[32m", "\033[33m", "\033[36m", "\033[1m", "\033[0m"
        )
    else:
        RED = GREEN = YELLOW = CYAN = BOLD = RESET = ""

    lines = []
    passed = [r for r in results if r["status"] == "PASS"]
    failed = [r for r in results if r["status"] == "FAIL"]
    skipped = [r for r in results if r["status"] == "SKIP"]
    total = len(results)
    testable = len(passed) + len(failed)

    lines.append(f"{BOLD}{'=' * 70}{RESET}")
    lines.append(f"{BOLD}  Lua Binding Test Results{RESET}")
    lines.append(f"{BOLD}{'=' * 70}{RESET}")
    lines.append("")

    # Summary
    p = len(passed)
    pct = (p / testable * 100) if testable > 0 else 0
    color_code = GREEN if p == testable else (YELLOW if pct >= 90 else RED)
    lines.append(f"  {color_code}{BOLD}{p}/{testable} PASS ({pct:.1f}%), "
                 f"{len(skipped)} SKIP, {total} total{RESET}")
    lines.append("")

    # Group by class
    by_class = defaultdict(list)
    for r in results:
        by_class[r["class"]].append(r)

    for cls in sorted(by_class.keys()):
        cls_results = by_class[cls]
        cls_pass = sum(1 for r in cls_results if r["status"] == "PASS")
        cls_fail = sum(1 for r in cls_results if r["status"] == "FAIL")
        cls_skip = sum(1 for r in cls_results if r["status"] == "SKIP")
        cls_testable = cls_pass + cls_fail

        if cls_fail == 0 and cls_testable > 0:
            cls_color = GREEN
        elif cls_testable > 0:
            cls_color = YELLOW if cls_pass > cls_fail else RED
        else:
            cls_color = CYAN

        parts = [f"{cls_pass}/{cls_testable} PASS"]
        if cls_skip > 0:
            parts.append(f"{cls_skip} skip")
        lines.append(f"  {cls_color}{cls}: {', '.join(parts)}{RESET}")

    lines.append("")

    # Failed tests
    if failed:
        lines.append(f"  {RED}{BOLD}FAILURES ({len(failed)}):{RESET}")
        for r in sorted(failed, key=lambda x: (x["class"], x["method"])):
            lines.append(f"    {RED}FAIL: {r['class']}:{r['method']}() = {r.get('detail', '')}{RESET}")
        lines.append("")

    return "\n".join(lines)


def format_compare_report(golden: dict[str, dict], results: dict[str, dict],
                          color: bool = False) -> str:
    """Format golden vs results comparison."""
    if color:
        RED, GREEN, YELLOW, CYAN, BOLD, RESET, MAGENTA = (
            "\033[31m", "\033[32m", "\033[33m", "\033[36m", "\033[1m", "\033[0m", "\033[35m"
        )
    else:
        RED = GREEN = YELLOW = CYAN = BOLD = RESET = MAGENTA = ""

    lines = []
    lines.append(f"{BOLD}{'=' * 70}{RESET}")
    lines.append(f"{BOLD}  Lua Binding Golden Comparison{RESET}")
    lines.append(f"{BOLD}  Golden (Canary C++): {len(golden)} entries{RESET}")
    lines.append(f"{BOLD}  Results (Rust):      {len(results)} entries{RESET}")
    lines.append(f"{BOLD}{'=' * 70}{RESET}")
    lines.append("")

    # All keys
    all_keys = sorted(set(golden.keys()) | set(results.keys()))

    # Categorize
    match_list = []         # Both have same status and detail
    diverge_list = []       # Both have result but different detail
    regression_list = []    # Golden PASS, Rust FAIL
    improvement_list = []   # Golden FAIL/SKIP, Rust PASS
    skip_both_list = []     # Both SKIP
    only_golden_list = []   # Only in golden
    only_rust_list = []     # Only in Rust

    for key in all_keys:
        g = golden.get(key)
        r = results.get(key)

        if g is None:
            only_rust_list.append((key, r))
            continue
        if r is None:
            only_golden_list.append((key, g))
            continue

        g_status = g["status"]
        r_status = r["status"]
        g_detail = g.get("detail", "")
        r_detail = r.get("detail", "")

        if g_status == "SKIP" and r_status == "SKIP":
            skip_both_list.append(key)
        elif g_status == "PASS" and r_status == "FAIL":
            regression_list.append((key, g_detail, r_detail))
        elif g_status in ("FAIL", "SKIP") and r_status == "PASS":
            improvement_list.append((key, g_detail, r_detail))
        elif g_status == r_status:
            # Same status — check detail similarity
            if _details_match(g_detail, r_detail):
                match_list.append(key)
            else:
                diverge_list.append((key, g_detail, r_detail))
        else:
            diverge_list.append((key, f"{g_status}:{g_detail}", f"{r_status}:{r_detail}"))

    # Summary counts
    total_comparable = len(all_keys) - len(skip_both_list)
    lines.append(f"  {GREEN}{BOLD}MATCH:       {len(match_list)}{RESET}")
    lines.append(f"  {YELLOW}{BOLD}DIVERGE:     {len(diverge_list)}{RESET}")
    lines.append(f"  {RED}{BOLD}REGRESSION:  {len(regression_list)}{RESET}")
    lines.append(f"  {MAGENTA}{BOLD}IMPROVEMENT: {len(improvement_list)}{RESET}")
    lines.append(f"  {CYAN}SKIP_BOTH:   {len(skip_both_list)}{RESET}")
    if only_golden_list:
        lines.append(f"  {YELLOW}ONLY_GOLDEN: {len(only_golden_list)}{RESET}")
    if only_rust_list:
        lines.append(f"  {YELLOW}ONLY_RUST:   {len(only_rust_list)}{RESET}")
    lines.append("")

    # Overall score
    if total_comparable > 0:
        score = (len(match_list) + len(improvement_list)) / total_comparable * 100
        score_color = GREEN if score >= 95 else (YELLOW if score >= 80 else RED)
        lines.append(f"  {score_color}{BOLD}Score: {score:.1f}% "
                     f"({len(match_list)}+{len(improvement_list)} good / {total_comparable} comparable){RESET}")
    lines.append("")

    # Group by class for summary
    by_class = defaultdict(lambda: {"match": 0, "diverge": 0, "regress": 0, "improve": 0, "skip": 0})
    for key in match_list:
        cls = key.split(":")[0]
        by_class[cls]["match"] += 1
    for key, _, _ in diverge_list:
        cls = key.split(":")[0]
        by_class[cls]["diverge"] += 1
    for key, _, _ in regression_list:
        cls = key.split(":")[0]
        by_class[cls]["regress"] += 1
    for key, _, _ in improvement_list:
        cls = key.split(":")[0]
        by_class[cls]["improve"] += 1
    for key in skip_both_list:
        cls = key.split(":")[0]
        by_class[cls]["skip"] += 1

    lines.append(f"  {BOLD}Per-class breakdown:{RESET}")
    for cls in sorted(by_class.keys()):
        c = by_class[cls]
        total_cls = c["match"] + c["diverge"] + c["regress"] + c["improve"]
        parts = []
        if c["match"]:
            parts.append(f"{GREEN}{c['match']} match{RESET}")
        if c["diverge"]:
            parts.append(f"{YELLOW}{c['diverge']} diverge{RESET}")
        if c["regress"]:
            parts.append(f"{RED}{c['regress']} regress{RESET}")
        if c["improve"]:
            parts.append(f"{MAGENTA}{c['improve']} improve{RESET}")
        if c["skip"]:
            parts.append(f"{CYAN}{c['skip']} skip{RESET}")
        lines.append(f"    {cls}: {', '.join(parts)}")
    lines.append("")

    # Detail: regressions (most important)
    if regression_list:
        lines.append(f"  {RED}{BOLD}REGRESSIONS (Canary PASS -> Rust FAIL):{RESET}")
        for key, g_detail, r_detail in sorted(regression_list):
            lines.append(f"    {RED}{key}{RESET}")
            lines.append(f"      Golden: {g_detail}")
            lines.append(f"      Rust:   {r_detail}")
        lines.append("")

    # Detail: divergences (different values)
    if diverge_list:
        lines.append(f"  {YELLOW}{BOLD}DIVERGENCES (different return value):{RESET}")
        for key, g_detail, r_detail in sorted(diverge_list)[:50]:  # limit output
            lines.append(f"    {YELLOW}{key}{RESET}")
            lines.append(f"      Golden: {g_detail}")
            lines.append(f"      Rust:   {r_detail}")
        if len(diverge_list) > 50:
            lines.append(f"    ... and {len(diverge_list) - 50} more")
        lines.append("")

    # Detail: improvements (nice to see)
    if improvement_list:
        lines.append(f"  {MAGENTA}{BOLD}IMPROVEMENTS (Canary FAIL/SKIP -> Rust PASS):{RESET}")
        for key, g_detail, r_detail in sorted(improvement_list)[:30]:
            lines.append(f"    {MAGENTA}{key}: {r_detail}{RESET}")
        if len(improvement_list) > 30:
            lines.append(f"    ... and {len(improvement_list) - 30} more")
        lines.append("")

    return "\n".join(lines)


def _details_match(a: str, b: str) -> bool:
    """Check if two detail strings are semantically equivalent.

    Allows minor differences in formatting (e.g., pointer addresses).
    """
    if a == b:
        return True

    # Strip pointer addresses (e.g., "userdata: 0x..." -> "userdata: <ptr>")
    a_clean = re.sub(r'0x[0-9a-fA-F]+', '<ptr>', a)
    b_clean = re.sub(r'0x[0-9a-fA-F]+', '<ptr>', b)
    if a_clean == b_clean:
        return True

    # Extract type prefix (e.g., "number=712" -> compare "number" and "712")
    a_type = a.split("=", 1)[0] if "=" in a else a
    b_type = b.split("=", 1)[0] if "=" in b else b
    a_val = a.split("=", 1)[1] if "=" in a else ""
    b_val = b.split("=", 1)[1] if "=" in b else ""

    # Same type, both non-empty = match (values can differ between servers)
    if a_type == b_type and a_val and b_val:
        # For booleans, values should match exactly
        if a_type == "boolean":
            return a_val == b_val
        # For numbers, allow exact match
        if a_type == "number":
            try:
                # Allow minor float differences
                fa, fb = float(a_val), float(b_val)
                if fa == fb:
                    return True
                # Different numbers = diverge
                return False
            except ValueError:
                pass
        # For strings, match
        if a_type == "string":
            return a_val == b_val
        # For other types (table, userdata), same type is good enough
        return True

    return False


# ─────────────────────────────────────────────────────────────────────
# CLI
# ─────────────────────────────────────────────────────────────────────

def cmd_parse(args):
    """Parse mode: extract results from JSON."""
    json_path = args.json
    if not Path(json_path).exists():
        print(f"ERROR: File not found: {json_path}", file=sys.stderr)
        sys.exit(2)

    try:
        results, summary = extract_results_from_json(json_path)
    except (json.JSONDecodeError, KeyError) as e:
        print(f"ERROR: Failed to parse JSON: {e}", file=sys.stderr)
        sys.exit(2)

    if not results:
        print("ERROR: No LUA_TEST results found in the JSON file.", file=sys.stderr)
        print("  The server may not have processed /test_lua_bindings auto,", file=sys.stderr)
        print("  or the test_harness did not capture enough response time.", file=sys.stderr)
        sys.exit(2)

    # Print report
    report = format_parse_report(results, summary, color=args.color)
    print(report)

    # Save results
    output_path = args.output or str(Path(__file__).parent / "last_run.txt")
    save_results_file(output_path, results, summary)

    # Exit code
    failed_count = sum(1 for r in results if r["status"] == "FAIL")
    sys.exit(0 if failed_count == 0 else 1)


def cmd_compare(args):
    """Compare mode: diff golden vs results."""
    golden_path = args.golden
    results_path = args.results

    if not Path(golden_path).exists():
        print(f"ERROR: Golden file not found: {golden_path}", file=sys.stderr)
        sys.exit(2)
    if not Path(results_path).exists():
        print(f"ERROR: Results file not found: {results_path}", file=sys.stderr)
        sys.exit(2)

    golden = load_results_file(golden_path)
    results = load_results_file(results_path)

    if not golden:
        print("ERROR: No entries in golden file.", file=sys.stderr)
        sys.exit(2)
    if not results:
        print("ERROR: No entries in results file.", file=sys.stderr)
        sys.exit(2)

    # Print comparison report
    report = format_compare_report(golden, results, color=args.color)
    print(report)

    # Exit code: 0 if no regressions, 1 if any
    # Count regressions
    regression_count = 0
    for key in golden:
        g = golden[key]
        r = results.get(key)
        if r and g["status"] == "PASS" and r["status"] == "FAIL":
            regression_count += 1

    sys.exit(0 if regression_count == 0 else 1)


def main():
    parser = argparse.ArgumentParser(
        description="Parse Lua binding test results and compare goldens."
    )
    subparsers = parser.add_subparsers(dest="command")

    # Parse subcommand
    parse_parser = subparsers.add_parser("parse", help="Parse JSON test output")
    parse_parser.add_argument("--json", "-j", required=True, help="Path to .golden.json")
    parse_parser.add_argument("--output", "-o", help="Output results file")
    parse_parser.add_argument("--color", action="store_true", help="Colorize output")

    # Compare subcommand
    compare_parser = subparsers.add_parser("compare", help="Compare golden vs results")
    compare_parser.add_argument("--golden", "-g", required=True, help="Golden baseline file")
    compare_parser.add_argument("--results", "-r", required=True, help="Test results file")
    compare_parser.add_argument("--color", action="store_true", help="Colorize output")

    # Legacy mode: positional json_file
    parser.add_argument("json_file", nargs="?", help="(Legacy) Path to .golden.json")
    parser.add_argument("--output", "-o", help="(Legacy) Output file")
    parser.add_argument("--color", action="store_true", help="(Legacy) Colorize")
    parser.add_argument("--diff", "-d", help="(Legacy) Previous run file for regression")
    parser.add_argument("--quiet", "-q", action="store_true", help="(Legacy) Quiet mode")

    args = parser.parse_args()

    if args.command == "parse":
        cmd_parse(args)
    elif args.command == "compare":
        cmd_compare(args)
    elif args.json_file:
        # Legacy mode: treat as parse
        class LegacyArgs:
            def __init__(self, a):
                self.json = a.json_file
                self.output = a.output
                self.color = a.color
        cmd_parse(LegacyArgs(args))
    else:
        parser.print_help()
        sys.exit(2)


if __name__ == "__main__":
    main()
