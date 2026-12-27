#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""
replay_oxr.py — STUB / inspector for TibiaTrace `.oxr` recordings.

Scope (this file):
  * Parse the OXR1 header (version 2: decrypted payloads, no XTEA keys)
  * Iterate frames and print a compact summary (direction, timestamp,
    opcode, first bytes).
  * Tally opcodes by direction so we get a quick histogram of a session.

Out of scope (FUTURE WORK — see NEGATIVE_TESTS.md):
  * Actual replay against open-tibia-rust (requires translating each C2S
    frame into a test_harness Action and synthesizing matching server
    output expectations on the S2C side).
  * Login phase reproduction (XTEA handshake is skipped in OXR1 v2 —
    the recorded stream begins AFTER XTEA is active and the payload
    is already decrypted).

Reference:
  Canonical format documented in
    `TibiaTrace\\src\\recorder\\Recorder.cpp`
  specifically `SessionRecorder::writeHeader` and `writeFrame`.

Header layout (OXR1 v2):
    [4]  magic         "OXR1"
    [2]  layout        u16  (=2, decrypted payloads)
    [2]  reserved      u16
    [2]  game_port     u16
    [2]  version_len   u16
    [N]  client_version (UTF-8)
    [2]  url_len       u16
    [N]  login_url     (UTF-8)

Frame layout:
    [1]  direction     u8   (0 = C2S, 1 = S2C)
    [8]  timestamp_ms  u64  (relative to recording start)
    [4]  payload_len   u32
    [N]  payload       raw decrypted bytes

Usage:
    python replay_oxr.py <session.oxr> [--max N] [--hex]
"""

from __future__ import annotations

import argparse
import struct
import sys
from collections import Counter
from pathlib import Path
from typing import BinaryIO, Iterator, Tuple


MAGIC = b"OXR1"
DIR_C2S = 0
DIR_S2C = 1


# --------------------------------------------------------------------- #
# Parser
# --------------------------------------------------------------------- #

def read_exact(fh: BinaryIO, n: int) -> bytes:
    buf = fh.read(n)
    if len(buf) != n:
        raise EOFError(f"wanted {n} bytes, got {len(buf)}")
    return buf


def parse_header(fh: BinaryIO) -> dict:
    magic = read_exact(fh, 4)
    if magic != MAGIC:
        raise ValueError(f"bad magic {magic!r}; expected {MAGIC!r}")
    layout, reserved, game_port = struct.unpack("<HHH", read_exact(fh, 6))
    (version_len,) = struct.unpack("<H", read_exact(fh, 2))
    client_version = read_exact(fh, version_len).decode("utf-8", "replace")
    (url_len,) = struct.unpack("<H", read_exact(fh, 2))
    login_url = read_exact(fh, url_len).decode("utf-8", "replace")
    return {
        "layout": layout,
        "reserved": reserved,
        "game_port": game_port,
        "client_version": client_version,
        "login_url": login_url,
    }


def iter_frames(fh: BinaryIO) -> Iterator[Tuple[int, int, bytes]]:
    while True:
        head = fh.read(1 + 8 + 4)
        if not head:
            return
        if len(head) < 13:
            raise EOFError("truncated frame header")
        direction = head[0]
        (timestamp_ms,) = struct.unpack("<Q", head[1:9])
        (payload_len,) = struct.unpack("<I", head[9:13])
        payload = read_exact(fh, payload_len) if payload_len else b""
        yield direction, timestamp_ms, payload


# --------------------------------------------------------------------- #
# Pretty print
# --------------------------------------------------------------------- #

def dir_label(d: int) -> str:
    return "C2S" if d == DIR_C2S else ("S2C" if d == DIR_S2C else f"??({d})")


def opcode_of(payload: bytes) -> int:
    # OXR1 v2 records DECRYPTED payloads that still include the
    # outer framing (2-byte size + [4-byte adler on login] + [compressed
    # body]). Unwrapping fully requires knowing whether we are pre- or
    # post-zlib threshold. For inspection purposes we peek at the
    # first opcode byte AFTER the 2-byte size prefix.
    if len(payload) >= 3:
        return payload[2]
    if payload:
        return payload[0]
    return 0


def hex_preview(payload: bytes, n: int = 24) -> str:
    head = payload[:n]
    rest = f"... (+{len(payload) - n})" if len(payload) > n else ""
    return " ".join(f"{b:02X}" for b in head) + rest


# --------------------------------------------------------------------- #
# Main
# --------------------------------------------------------------------- #

def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("oxr", type=Path, help="path to a .oxr recording")
    ap.add_argument("--max", type=int, default=50, help="max frames to print (default 50)")
    ap.add_argument("--hex", action="store_true", help="print first 24 bytes of each payload")
    ap.add_argument("--no-body", action="store_true", help="skip per-frame lines, only summary")
    args = ap.parse_args(argv)

    path = args.oxr
    if not path.is_file():
        print(f"error: {path} not found", file=sys.stderr)
        return 2

    print(f"== replay_oxr.py — inspecting {path} ({path.stat().st_size} bytes) ==")
    with path.open("rb") as fh:
        try:
            hdr = parse_header(fh)
        except (EOFError, ValueError) as exc:
            print(f"error: bad header: {exc}", file=sys.stderr)
            return 1

        print("Header:")
        for k, v in hdr.items():
            print(f"  {k:16s} = {v!r}")
        print()

        by_dir: Counter = Counter()
        opcodes_c2s: Counter = Counter()
        opcodes_s2c: Counter = Counter()
        total_bytes = 0
        printed = 0
        total = 0

        try:
            for direction, ts, payload in iter_frames(fh):
                total += 1
                by_dir[direction] += 1
                total_bytes += len(payload)
                op = opcode_of(payload)
                if direction == DIR_C2S:
                    opcodes_c2s[op] += 1
                elif direction == DIR_S2C:
                    opcodes_s2c[op] += 1

                if not args.no_body and printed < args.max:
                    extra = "  " + hex_preview(payload) if args.hex else ""
                    print(f"#{total:05d}  {dir_label(direction)}  t+{ts:>8d}ms  "
                          f"op=0x{op:02X}  len={len(payload)}{extra}")
                    printed += 1
        except EOFError as exc:
            print(f"warn: trailing truncation: {exc}", file=sys.stderr)

        print()
        print(f"-- summary: {total} frames, {total_bytes} payload bytes --")
        print(f"   C2S: {by_dir[DIR_C2S]}")
        print(f"   S2C: {by_dir[DIR_S2C]}")

        if opcodes_c2s:
            print("\nC2S opcodes (top 15):")
            for op, n in opcodes_c2s.most_common(15):
                print(f"   0x{op:02X}  {n}")
        if opcodes_s2c:
            print("\nS2C opcodes (top 15):")
            for op, n in opcodes_s2c.most_common(15):
                print(f"   0x{op:02X}  {n}")

    print()
    print("FUTURE WORK (see tools/test_harness/NEGATIVE_TESTS.md):")
    print("  - Translate each C2S frame into a test_harness Action (action.rs enum).")
    print("  - Record S2C frames into a golden alongside the synthesized YAML.")
    print("  - Boot open-tibia-rust fresh, inject captured C2S with original timings,")
    print("    and diff observed S2C vs recorded S2C using tools/test_harness diff.rs.")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
