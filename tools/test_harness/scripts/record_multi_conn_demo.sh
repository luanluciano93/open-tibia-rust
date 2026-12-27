#!/usr/bin/env bash
#
# record_multi_conn_demo.sh — record the multi-connection demo case
# (cases/multi_conn/01_party_invite_real.yaml) against the running server.
#
# This is a minimal, copy-pasteable wrapper. The harness needs TWO live
# chars (`th_walker` and `th_hunter`) seeded in the DB. If you haven't
# run `scripts/seed_test_db.sql` yet, do that first.
#
# Usage:
#   ./record_multi_conn_demo.sh                 # record against canary (default)
#   TARGET=rust ./record_multi_conn_demo.sh     # record against rust
#
# Environment overrides:
#   TARGET        canary | rust                 (default: canary)
#   LOGIN_URL     HTTP login endpoint           (default: http://127.0.0.1/login.php)
#   GAME_PORT     TCP game port                 (default: 7173)
#   ACCOUNT       leader account (fallback)     (default: th_testbot@test.local)
#   PASSWORD      leader password (fallback)    (default: test)

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
HARNESS_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"

TARGET="${TARGET:-canary}"
LOGIN_URL="${LOGIN_URL:-http://127.0.0.1/login.php}"
GAME_PORT="${GAME_PORT:-7173}"
ACCOUNT="${ACCOUNT:-th_testbot@test.local}"
PASSWORD="${PASSWORD:-test}"

HARNESS_BIN="$HARNESS_DIR/target/release/test_harness"
if [[ "$OSTYPE" == "msys" || "$OSTYPE" == "cygwin" || "$OSTYPE" == "win32" ]]; then
  HARNESS_BIN="${HARNESS_BIN}.exe"
fi

if [[ ! -x "$HARNESS_BIN" ]]; then
  echo ">>> building test_harness (release)"
  (cd "$HARNESS_DIR" && cargo build --release)
fi

CASE="$HARNESS_DIR/cases/multi_conn/01_party_invite_real.yaml"
OUT="$HARNESS_DIR/goldens/multi_conn/01_party_invite_real.golden"

mkdir -p "$(dirname "$OUT")"

echo ">>> recording $CASE against $TARGET"
echo "    login-url=$LOGIN_URL game-port=$GAME_PORT account=$ACCOUNT"

"$HARNESS_BIN" record \
  --script "$CASE" \
  --output "$OUT" \
  --server-label "$TARGET" \
  --login-url "$LOGIN_URL" \
  --game-port "$GAME_PORT" \
  --account "$ACCOUNT" \
  --password "$PASSWORD" \
  --json-debug

echo ">>> wrote $OUT"
echo ">>> wrote $OUT.json (human-readable debug view)"
