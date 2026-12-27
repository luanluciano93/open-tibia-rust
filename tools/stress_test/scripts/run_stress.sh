#!/usr/bin/env bash
# run_stress.sh — convenience wrapper to build + run the stress test.
#
# Usage:
#   ./tools/stress_test/scripts/run_stress.sh [--bots N] [--duration S]
#
# Defaults to 100 bots, 120s duration, 30s ramp-up.
# Output goes to ./stress_report.{json,md} in the current directory.

set -euo pipefail

cd "$(dirname "$0")/.."

BOTS="${BOTS:-100}"
DURATION="${DURATION:-120}"
RAMP_UP="${RAMP_UP:-30}"
HOST="${HOST:-127.0.0.1}"
PORT="${PORT:-7173}"
LOGIN_URL="${LOGIN_URL:-http://127.0.0.1/logintoken.php}"
OUTPUT="${OUTPUT:-stress_report}"

echo "[stress] building release binary..."
cargo build --release --quiet

BIN=./target/release/stress_test
if [[ ! -x "$BIN" ]]; then
    # Windows
    BIN=./target/release/stress_test.exe
fi

echo "[stress] starting: bots=$BOTS duration=${DURATION}s ramp=${RAMP_UP}s"
echo "[stress] target: $HOST:$PORT  login: $LOGIN_URL"
echo

"$BIN" \
    --host "$HOST" \
    --port "$PORT" \
    --login-url "$LOGIN_URL" \
    --bots "$BOTS" \
    --duration "$DURATION" \
    --ramp-up "$RAMP_UP" \
    --output "$OUTPUT" \
    "$@"

echo
echo "[stress] done. Report: ${OUTPUT}.json / ${OUTPUT}.md"
