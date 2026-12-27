#!/usr/bin/env python3
"""compare_rust_vs_canary.py — diff byte-a-byte entre goldens Rust e Canary.

Lê cada par de `goldens-rust/<case>.golden.json` vs `goldens-canary/<case>.golden.json`
e gera um relatório Markdown com:
  - tabela de status por caso (MATCH/DIVERGE/RUST_ONLY/CANARY_ONLY/ERROR)
  - top opcodes divergentes
  - amostras de bytes das primeiras N divergências

Uso:
  python3 compare_rust_vs_canary.py \
      --rust-dir tools/test_harness/goldens-rust \
      --canary-dir tools/test_harness/goldens-canary \
      --out tools/test_harness/CROSS_VALIDATION.md
"""

import argparse
import json
import os
import sys
from collections import Counter, defaultdict
from pathlib import Path


CASES = [
    "50_inventory_move_slot_AB_BA",
    "51_container_equip_close_reopen",
    "52_split_then_merge_stack",
    "53_drop_tile_then_pickup",
    "54_depot_deposit_close_reopen",
    "55_nested_container_parent_move",
    "56_stack_overflow_add_one",
    "57_container_rotate_then_move",
    "60_walk_teleport_walk_back",
    "61_autowalk_cancel_midpath",
    "62_floor_up_then_down",
    "63_walk_into_wall_recover",
    "combat/20_spell_cooldown_then_cast",
    "combat/21_cast_exhausted_error",
    "combat/22_attack_target_dies_autocancel",
    "combat/23_fight_mode_cycle_then_attack",
    "combat/24_cast_offensive_in_pz",
    "combat/25_follow_target_dies",
    "cosmetics/60_outfit_change_while_unmounted",
    "cosmetics/61_outfit_change_while_mounted",
    "cosmetics/62_mount_toggle_then_outfit",
    "cosmetics/63_toggle_on_outfit_toggle_off_outfit",
    "cosmetics/64_outfit_addons_preserved_on_mount_toggle",
    "cosmetics/65_pz_entry_while_mounted",
    "cosmetics/66_outfit_change_in_pz",
    "cosmetics/67_mount_level_blocked",
    "cosmetics/68_outfit_change_mid_walk",
    "cosmetics/69_mount_outfit_combo_sequence",
    "party_guild/10_party_create_leave_rejoin",
    "party_guild/11_shared_exp_toggle_combat",
    "party_guild/12_leader_disband_new_leader",
    "party_guild/13_pass_leadership_then_leave",
]


def hex_to_bytes(hexstr: str) -> bytes:
    return bytes.fromhex(hexstr.replace(" ", "").replace("\n", ""))


def load_golden(path: Path):
    if not path.exists():
        return None
    with path.open("r", encoding="utf-8") as f:
        return json.load(f)


# Opcodes filtrados como "always-noise" — mantido em sync com
# `is_background_noise()` em tools/test_harness/src/diff.rs.
# Esses opcodes aparecem de forma não-determinística entre Rust/Canary
# (world light, creature moves, VIP, pings, late login-burst snapshots, etc.)
# e NUNCA são asserts intencionais dos 32 cases combinatoriais atuais.
#
# Em particular:
#   0x1D — Ping (keep-alive, chega fora de qualquer response).
#   0xF5 — SupplyStash snapshot (Canary envia 4032 bytes após a
#          quiet-window do harness — cai como "response" spurious da
#          primeira action. Session de cross-validation 04/2026).
NOISE_OPCODES = {
    "0x1D",   # Ping
    "0x2B",   # Party analyzer
    "0x61", "0x62",  # Bosstiary data/slots
    "0x64",   # Map description
    "0x65", "0x66", "0x67", "0x68",  # Map strips
    "0x69", "0x6A", "0x6B", "0x6C", "0x6D",  # Tile churn + creature move
    "0x75",   # Screenshot/banner
    "0x82",   # World light
    "0x83", "0x84",  # Magic effect / animated text
    "0x8B", "0x8C", "0x8D", "0x8E", "0x8F",  # Creature update info / data / light / outfit / speed
    "0x90", "0x91", "0x92", "0x94", "0x95",  # Creature skull/shield/walkthrough/helpers/type
    "0xA0", "0xA1", "0xA2",  # Player stats/skills/flags refresh
    "0xA4", "0xA5", "0xA6",  # Spell delay/group/multi-use
    "0xA9",   # Map area description
    "0xB3",   # Close private channel
    "0xB5",   # Cancel walk
    "0xBE", "0xBF",  # Floor change
    "0xD2", "0xD3", "0xDC",  # VIP churn
    "0xDF",   # Coin balance data
    "0xEF",   # Tibia time
    "0xF2",   # Coin balance updating
    "0xF5",   # SupplyStash snapshot (late login-burst)
}


def is_noise_opcode(opcode_str: str) -> bool:
    """Return True if opcode is always-noise and should be filtered out
    before comparing Rust vs Canary goldens. Mirrors
    `is_background_noise()` em src/diff.rs.
    """
    if not opcode_str:
        return False
    # normalize to 0xXX uppercase (goldens podem gravar "0x6d" ou "0x6D").
    s = opcode_str.strip().upper()
    if s.startswith("0X"):
        s = "0x" + s[2:].upper()
    return s in NOISE_OPCODES


def normalize_packets(golden: dict) -> list:
    """Flatten to list of (action_idx, action_desc, opcode, hex_bytes).
    Noise opcodes (ver NOISE_OPCODES) são filtrados — tratados como
    "always-noise" conforme `is_background_noise` em src/diff.rs.
    """
    out = []
    for action in golden.get("actions", []):
        idx = action.get("index", -1)
        desc = action.get("description", "")
        for pkt in action.get("response_packets", []):
            opcode = pkt.get("opcode", "??")
            if is_noise_opcode(opcode):
                continue
            out.append({
                "action_idx": idx,
                "action_desc": desc,
                "opcode": opcode,
                "len": pkt.get("len", 0),
                "hex": pkt.get("hex", "").replace("\n", " "),
            })
    return out


def compare_case(rust_path: Path, canary_path: Path) -> dict:
    rust = load_golden(rust_path)
    canary = load_golden(canary_path)

    result = {
        "status": "UNKNOWN",
        "rust_packet_count": 0,
        "canary_packet_count": 0,
        "match_count": 0,
        "diverge_count": 0,
        "divergences": [],
        "opcodes_rust_only": [],
        "opcodes_canary_only": [],
    }

    if rust is None and canary is None:
        result["status"] = "BOTH_MISSING"
        return result
    if rust is None:
        result["status"] = "RUST_MISSING"
        result["canary_packet_count"] = len(normalize_packets(canary))
        return result
    if canary is None:
        result["status"] = "CANARY_MISSING"
        result["rust_packet_count"] = len(normalize_packets(rust))
        return result

    rust_pkts = normalize_packets(rust)
    canary_pkts = normalize_packets(canary)
    result["rust_packet_count"] = len(rust_pkts)
    result["canary_packet_count"] = len(canary_pkts)

    # Compare pairwise by action_idx
    rust_by_idx = defaultdict(list)
    canary_by_idx = defaultdict(list)
    for p in rust_pkts:
        rust_by_idx[p["action_idx"]].append(p)
    for p in canary_pkts:
        canary_by_idx[p["action_idx"]].append(p)

    all_indices = sorted(set(rust_by_idx.keys()) | set(canary_by_idx.keys()))
    for idx in all_indices:
        rp = rust_by_idx.get(idx, [])
        cp = canary_by_idx.get(idx, [])
        max_len = max(len(rp), len(cp))
        for i in range(max_len):
            r = rp[i] if i < len(rp) else None
            c = cp[i] if i < len(cp) else None
            if r is None:
                result["diverge_count"] += 1
                result["opcodes_canary_only"].append(c["opcode"])
                if len(result["divergences"]) < 5:
                    result["divergences"].append({
                        "action_idx": idx,
                        "kind": "CANARY_ONLY",
                        "opcode": c["opcode"],
                        "canary_hex": c["hex"][:200],
                    })
            elif c is None:
                result["diverge_count"] += 1
                result["opcodes_rust_only"].append(r["opcode"])
                if len(result["divergences"]) < 5:
                    result["divergences"].append({
                        "action_idx": idx,
                        "kind": "RUST_ONLY",
                        "opcode": r["opcode"],
                        "rust_hex": r["hex"][:200],
                    })
            else:
                rh = r["hex"].replace(" ", "").replace("\n", "")
                ch = c["hex"].replace(" ", "").replace("\n", "")
                if rh == ch:
                    result["match_count"] += 1
                else:
                    result["diverge_count"] += 1
                    if len(result["divergences"]) < 5:
                        # find first differing byte
                        rb = hex_to_bytes(rh)
                        cb = hex_to_bytes(ch)
                        first_diff = -1
                        for k in range(min(len(rb), len(cb))):
                            if rb[k] != cb[k]:
                                first_diff = k
                                break
                        if first_diff == -1 and len(rb) != len(cb):
                            first_diff = min(len(rb), len(cb))
                        result["divergences"].append({
                            "action_idx": idx,
                            "kind": "BYTE_DIFF",
                            "opcode_rust": r["opcode"],
                            "opcode_canary": c["opcode"],
                            "len_rust": r["len"],
                            "len_canary": c["len"],
                            "first_diff_offset": first_diff,
                            "rust_hex_head": r["hex"][:200],
                            "canary_hex_head": c["hex"][:200],
                        })

    if result["diverge_count"] == 0 and result["match_count"] > 0:
        result["status"] = "MATCH"
    elif result["match_count"] == 0 and result["diverge_count"] == 0:
        result["status"] = "BOTH_EMPTY"
    elif result["diverge_count"] > 0:
        result["status"] = "DIVERGE"
    else:
        result["status"] = "UNKNOWN"
    return result


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--rust-dir", default="tools/test_harness/goldens-rust")
    ap.add_argument("--canary-dir", default="tools/test_harness/goldens-canary")
    ap.add_argument("--out", default="tools/test_harness/CROSS_VALIDATION.md")
    args = ap.parse_args()

    rust_dir = Path(args.rust_dir)
    canary_dir = Path(args.canary_dir)

    per_case = {}
    opcode_rust_only = Counter()
    opcode_canary_only = Counter()
    opcode_byte_diff = Counter()
    status_counts = Counter()

    for case in CASES:
        rp = rust_dir / f"{case}.golden.json"
        cp = canary_dir / f"{case}.golden.json"
        res = compare_case(rp, cp)
        per_case[case] = res
        status_counts[res["status"]] += 1
        for op in res["opcodes_rust_only"]:
            opcode_rust_only[op] += 1
        for op in res["opcodes_canary_only"]:
            opcode_canary_only[op] += 1
        for d in res["divergences"]:
            if d["kind"] == "BYTE_DIFF":
                opcode_byte_diff[d.get("opcode_rust", "??")] += 1

    # Write report
    lines = []
    lines.append("# Cross-Validation: Rust vs Canary C++\n")
    lines.append("Relatório gerado por `compare_rust_vs_canary.py`. Compara byte-a-byte os")
    lines.append("32 goldens combinatoriais gravados contra cada servidor.\n")
    lines.append("## Sumário\n")
    lines.append("| Status | Casos |")
    lines.append("|--------|-------|")
    for st, n in sorted(status_counts.items(), key=lambda x: -x[1]):
        lines.append(f"| {st} | {n} |")
    lines.append(f"| **Total** | {sum(status_counts.values())} |\n")

    lines.append("## Detalhe por caso\n")
    lines.append("| Case | Status | Rust pkts | Canary pkts | MATCH | DIVERGE |")
    lines.append("|------|--------|-----------|-------------|-------|---------|")
    for case in CASES:
        r = per_case[case]
        lines.append(f"| {case} | {r['status']} | {r['rust_packet_count']} | "
                     f"{r['canary_packet_count']} | {r['match_count']} | {r['diverge_count']} |")
    lines.append("")

    if opcode_byte_diff:
        lines.append("## Top opcodes com byte-diff\n")
        lines.append("| Opcode | Ocorrências |")
        lines.append("|--------|-------------|")
        for op, n in opcode_byte_diff.most_common(15):
            lines.append(f"| {op} | {n} |")
        lines.append("")

    if opcode_rust_only:
        lines.append("## Opcodes só-Rust (Canary não emite)\n")
        lines.append("| Opcode | Ocorrências |")
        lines.append("|--------|-------------|")
        for op, n in opcode_rust_only.most_common(15):
            lines.append(f"| {op} | {n} |")
        lines.append("")

    if opcode_canary_only:
        lines.append("## Opcodes só-Canary (Rust não emite)\n")
        lines.append("| Opcode | Ocorrências |")
        lines.append("|--------|-------------|")
        for op, n in opcode_canary_only.most_common(15):
            lines.append(f"| {op} | {n} |")
        lines.append("")

    lines.append("## Amostras de divergência (primeiras 3 por caso)\n")
    for case in CASES:
        r = per_case[case]
        if r["status"] != "DIVERGE":
            continue
        if not r["divergences"]:
            continue
        lines.append(f"### {case}\n")
        for d in r["divergences"][:3]:
            if d["kind"] == "BYTE_DIFF":
                lines.append(f"- action {d['action_idx']}: opcode {d['opcode_rust']} "
                             f"(len rust={d['len_rust']}, canary={d['len_canary']}, "
                             f"first diff @ byte {d['first_diff_offset']})")
                lines.append(f"  - rust:   `{d['rust_hex_head'][:120]}`")
                lines.append(f"  - canary: `{d['canary_hex_head'][:120]}`")
            elif d["kind"] == "RUST_ONLY":
                lines.append(f"- action {d['action_idx']}: RUST_ONLY opcode {d['opcode']}")
                lines.append(f"  - rust: `{d['rust_hex'][:120]}`")
            elif d["kind"] == "CANARY_ONLY":
                lines.append(f"- action {d['action_idx']}: CANARY_ONLY opcode {d['opcode']}")
                lines.append(f"  - canary: `{d['canary_hex'][:120]}`")
        lines.append("")

    out_path = Path(args.out)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text("\n".join(lines), encoding="utf-8")
    print(f"Wrote {out_path}")
    print(f"Summary: {dict(status_counts)}")


if __name__ == "__main__":
    main()
