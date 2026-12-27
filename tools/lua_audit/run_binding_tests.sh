#!/usr/bin/env bash
#
# run_binding_tests.sh — Run Lua binding tests with golden comparison support.
#
# Three modes:
#   record  — connect to a server, run /test_lua_bindings auto all, save as golden
#   test    — connect to a server, run tests, save as results
#   compare — diff golden vs results, show MATCH/DIVERGE/REGRESSION/IMPROVEMENT
#
# Usage:
#   bash tools/lua_audit/run_binding_tests.sh record [--server canary|rust] [--port 7173]
#   bash tools/lua_audit/run_binding_tests.sh test   [--server rust]        [--port 7173]
#   bash tools/lua_audit/run_binding_tests.sh compare
#   bash tools/lua_audit/run_binding_tests.sh        # (legacy: same as "test --server rust")
#
# Environment (all optional — sensible defaults provided):
#   LOGIN_URL   — HTTP login URL (default: http://127.0.0.1/logintoken.php)
#   GAME_PORT   — TCP game port (default: 7173)
#   ACCOUNT     — account name (default: th_testbot@test.local)
#   PASSWORD    — account password (default: test)
#   RUST_BIN    — path to open-tibia-rust binary (auto-detected)
#   KEEP_GOLDEN — set to 1 to keep the raw .golden and .golden.json files
#
# Exit code: 0 if all tests pass / compare succeeds, 1 if any fail, 2 on error.

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/../.." && pwd)"
HARNESS_DIR="$REPO_ROOT/tools/test_harness"

# Defaults
LOGIN_URL="${LOGIN_URL:-http://127.0.0.1/logintoken.php}"
GAME_PORT="${GAME_PORT:-7173}"
ACCOUNT="${ACCOUNT:-th_testbot@test.local}"
PASSWORD="${PASSWORD:-test}"
RUST_BIN="${RUST_BIN:-$REPO_ROOT/target/release/open-tibia-rust.exe}"
RUST_CONFIG="${RUST_CONFIG:-$REPO_ROOT/config.lua}"
KEEP_GOLDEN="${KEEP_GOLDEN:-0}"

HARNESS_BIN="$HARNESS_DIR/target/release/test_harness.exe"
CASE_YAML="$HARNESS_DIR/cases/lua_bindings/01_test_all_bindings.yaml"
TMP_DIR="$SCRIPT_DIR/.tmp_binding_test"
PARSER="$SCRIPT_DIR/parse_binding_results.py"

# Output files
GOLDEN_CANARY="$SCRIPT_DIR/golden_canary.txt"
RESULTS_RUST="$SCRIPT_DIR/results_rust.txt"
GOLDEN_CANARY_RAW="$SCRIPT_DIR/golden_canary_raw.json"
RESULTS_RUST_RAW="$SCRIPT_DIR/results_rust_raw.json"

# Colors
RED='\e[31m'
GREEN='\e[32m'
CYAN='\e[36m'
YELLOW='\e[33m'
BOLD='\e[1m'
RESET='\e[0m'

log() { echo -e "${CYAN}[lua-test]${RESET} $*" >&2; }
err() { echo -e "${RED}[lua-test]${RESET} $*" >&2; }
ok()  { echo -e "${GREEN}[lua-test]${RESET} $*" >&2; }
warn() { echo -e "${YELLOW}[lua-test]${RESET} $*" >&2; }

# ─────────────────────────────────────────────────────────────────────
# Parse command line
# ─────────────────────────────────────────────────────────────────────

MODE="test"
SERVER_TAG="rust"

if [[ $# -ge 1 ]]; then
    case "$1" in
        record|test|compare)
            MODE="$1"
            shift
            ;;
        *)
            # Legacy mode: just run test
            ;;
    esac
fi

while [[ $# -gt 0 ]]; do
    case "$1" in
        --server)
            SERVER_TAG="$2"
            shift 2
            ;;
        --port)
            GAME_PORT="$2"
            shift 2
            ;;
        --login-url)
            LOGIN_URL="$2"
            shift 2
            ;;
        --account)
            ACCOUNT="$2"
            shift 2
            ;;
        --password)
            PASSWORD="$2"
            shift 2
            ;;
        *)
            err "Unknown argument: $1"
            err "Usage: $0 [record|test|compare] [--server canary|rust] [--port PORT]"
            exit 2
            ;;
    esac
done

# ─────────────────────────────────────────────────────────────────────
# Compare mode: no server needed, just diff files
# ─────────────────────────────────────────────────────────────────────

if [[ "$MODE" == "compare" ]]; then
    log "Compare mode: diffing golden vs results"

    if [[ ! -f "$GOLDEN_CANARY" ]]; then
        err "Golden file not found: $GOLDEN_CANARY"
        err "Run: bash $0 record --server canary"
        exit 2
    fi

    if [[ ! -f "$RESULTS_RUST" ]]; then
        err "Results file not found: $RESULTS_RUST"
        err "Run: bash $0 test --server rust"
        exit 2
    fi

    python3 "$PARSER" compare \
        --golden "$GOLDEN_CANARY" \
        --results "$RESULTS_RUST" \
        --color
    exit $?
fi

# ─────────────────────────────────────────────────────────────────────
# Record / Test mode: need a running server
# ─────────────────────────────────────────────────────────────────────

log "Mode: ${BOLD}$MODE${RESET} (server: $SERVER_TAG, port: $GAME_PORT)"

# Ensure test case YAML exists
if [[ ! -f "$CASE_YAML" ]]; then
    err "Test case not found: $CASE_YAML"
    err "Expected: tools/test_harness/cases/lua_bindings/01_test_all_bindings.yaml"
    exit 2
fi

# Build test_harness if needed
if [[ ! -f "$HARNESS_BIN" ]]; then
    log "Building test_harness..."
    (cd "$HARNESS_DIR" && cargo build --release)
fi

# Check server is running
check_port() {
    (echo >/dev/tcp/127.0.0.1/"$GAME_PORT") >/dev/null 2>&1
}

SERVER_STARTED_BY_US=0

if check_port; then
    log "Server already running on port $GAME_PORT"
else
    if [[ "$SERVER_TAG" == "rust" ]] && [[ -x "$RUST_BIN" ]]; then
        log "Starting Rust server: $RUST_BIN"
        "$RUST_BIN" --config "$RUST_CONFIG" &
        SERVER_PID=$!
        SERVER_STARTED_BY_US=1

        log "Waiting for server on port $GAME_PORT..."
        for ((i=0; i<30; i++)); do
            if check_port; then
                log "Server up after ${i}s"
                break
            fi
            sleep 1
        done

        if ! check_port; then
            err "Server did not start within 30s"
            kill "$SERVER_PID" 2>/dev/null || true
            exit 2
        fi
        sleep 3  # Wait for Lua scripts to load
    else
        err "No server on port $GAME_PORT."
        if [[ "$SERVER_TAG" == "canary" ]]; then
            err "For Canary C++, start the server manually before running record."
        else
            err "Either start the server manually or set RUST_BIN."
        fi
        exit 2
    fi
fi

# Cleanup on exit
cleanup() {
    if [[ "$SERVER_STARTED_BY_US" == "1" ]] && [[ -n "${SERVER_PID:-}" ]]; then
        log "Stopping server (PID $SERVER_PID)"
        kill "$SERVER_PID" 2>/dev/null || true
    fi
    if [[ "$KEEP_GOLDEN" != "1" ]] && [[ -d "$TMP_DIR" ]]; then
        rm -rf "$TMP_DIR"
    fi
}
trap cleanup EXIT

# ─────────────────────────────────────────────────────────────────────
# Run test_harness in record mode
# ─────────────────────────────────────────────────────────────────────

mkdir -p "$TMP_DIR"
GOLDEN_OUT="$TMP_DIR/lua_bindings.golden"

log "Running test_harness record..."
log "  case:   $CASE_YAML"
log "  output: $GOLDEN_OUT"

if ! "$HARNESS_BIN" record \
    --script "$CASE_YAML" \
    --output "$GOLDEN_OUT" \
    --json-debug \
    --login-url "$LOGIN_URL" \
    --game-port "$GAME_PORT" \
    --account "$ACCOUNT" \
    --password "$PASSWORD" \
    --quiet-ms 2000 \
    --login-drain-ms 3000 2>&1; then
    err "test_harness record failed"
    exit 2
fi

# ─────────────────────────────────────────────────────────────────────
# Parse results from JSON
# ─────────────────────────────────────────────────────────────────────

JSON_FILE="${GOLDEN_OUT}.json"
if [[ ! -f "$JSON_FILE" ]]; then
    err "JSON debug file not found: $JSON_FILE"
    exit 2
fi

# Determine output file based on mode
if [[ "$MODE" == "record" ]]; then
    OUTPUT_FILE="$GOLDEN_CANARY"
    RAW_FILE="$GOLDEN_CANARY_RAW"
    log "Recording golden baseline ($SERVER_TAG)..."
else
    OUTPUT_FILE="$RESULTS_RUST"
    RAW_FILE="$RESULTS_RUST_RAW"
    log "Recording test results ($SERVER_TAG)..."
fi

# Copy raw JSON for reference
cp "$JSON_FILE" "$RAW_FILE"

# Parse and save results
log "Parsing results from $JSON_FILE..."
python3 "$PARSER" parse \
    --json "$JSON_FILE" \
    --output "$OUTPUT_FILE" \
    --color
PARSE_EXIT=$?

if [[ -f "$OUTPUT_FILE" ]]; then
    ok "Results saved to: $OUTPUT_FILE"
    # Count lines
    TOTAL_LINES=$(grep -c "^[A-Z]" "$OUTPUT_FILE" 2>/dev/null || echo "0")
    log "  Total entries: $TOTAL_LINES"
fi

# If this was a test run and golden exists, auto-compare
if [[ "$MODE" == "test" ]] && [[ -f "$GOLDEN_CANARY" ]]; then
    echo ""
    log "Auto-comparing with golden baseline..."
    python3 "$PARSER" compare \
        --golden "$GOLDEN_CANARY" \
        --results "$OUTPUT_FILE" \
        --color
    COMPARE_EXIT=$?
    exit $COMPARE_EXIT
fi

exit $PARSE_EXIT
