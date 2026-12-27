#!/usr/bin/env bash
#
# run.sh — convenience wrapper for record/replay.
#
# Since Canary C++ and the Rust server share the same DB and port (they never
# run at the same time), this script makes sure only one of them is up at a
# time. It kills the other server before starting the requested operation.
#
# Usage:
#   ./run.sh record <case.yaml>
#     - kills rust if running
#     - expects Canary to be running OR starts it (see CANARY_BIN below)
#     - runs test_harness record
#
#   ./run.sh replay <case.yaml>
#     - kills canary if running
#     - expects Rust to be running OR starts it (see RUST_BIN below)
#     - runs test_harness replay
#
#   ./run.sh replay-all
#     - replays every case in cases/ against Rust, accumulates pass/fail
#
# Environment:
#   CANARY_BIN       — path to Canary C++ binary (optional, for auto-start)
#   CANARY_CONFIG    — path to Canary config.lua (optional)
#   RUST_BIN         — path to Rust binary (default: ../../target/release/open-tibia-rust.exe)
#   RUST_CONFIG      — path to Rust config.lua (default: ../../config.lua)
#   LOGIN_URL        — HTTP login URL (default: http://127.0.0.1/login.php)
#   GAME_PORT        — TCP game port (default: 7173)
#   ACCOUNT          — account name (default: th_testbot@test.local)
#   PASSWORD         — account password (default: test)

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
HARNESS_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
REPO_ROOT="$(cd "$HARNESS_DIR/../.." && pwd)"

# Defaults
CANARY_BIN="${CANARY_BIN:-}"
CANARY_CONFIG="${CANARY_CONFIG:-}"
RUST_BIN="${RUST_BIN:-$REPO_ROOT/target/release/open-tibia-rust.exe}"
RUST_CONFIG="${RUST_CONFIG:-$REPO_ROOT/config.lua}"
LOGIN_URL="${LOGIN_URL:-http://127.0.0.1/login.php}"
GAME_PORT="${GAME_PORT:-7173}"
ACCOUNT="${ACCOUNT:-th_testbot@test.local}"
PASSWORD="${PASSWORD:-test}"

HARNESS_BIN="$HARNESS_DIR/target/release/test_harness.exe"
CASES_DIR="$HARNESS_DIR/cases"
GOLDENS_DIR="$HARNESS_DIR/goldens"

# ---------------------------------------------------------------------------
# Helpers
# ---------------------------------------------------------------------------

log() { echo -e "\e[36m[run.sh]\e[0m $*" >&2; }
err() { echo -e "\e[31m[run.sh]\e[0m $*" >&2; }

# Kill any running instance of the given binary.
kill_proc() {
    local name="$1"
    if tasklist //FI "IMAGENAME eq ${name}" 2>/dev/null | grep -qi "${name}"; then
        log "killing existing ${name}"
        taskkill //F //IM "${name}" >/dev/null 2>&1 || true
        sleep 1
    fi
}

require_harness_built() {
    if [[ ! -f "$HARNESS_BIN" ]]; then
        log "building test_harness..."
        (cd "$HARNESS_DIR" && cargo build --release)
    fi
}

wait_for_port() {
    local port="$1"
    local timeout="${2:-20}"
    log "waiting for port ${port} to accept connections (timeout ${timeout}s)..."
    for ((i=0; i<timeout; i++)); do
        if (echo >/dev/tcp/127.0.0.1/"$port") >/dev/null 2>&1; then
            log "port ${port} up"
            return 0
        fi
        sleep 1
    done
    err "port ${port} did not come up in ${timeout}s"
    return 1
}

# ---------------------------------------------------------------------------
# Subcommands
# ---------------------------------------------------------------------------

cmd_record() {
    local case_file="$1"
    if [[ ! -f "$case_file" ]]; then
        # Try relative to cases/
        case_file="$CASES_DIR/$(basename "$case_file")"
    fi
    [[ -f "$case_file" ]] || { err "case not found: $1"; exit 1; }

    local name
    name="$(basename "$case_file" .yaml)"
    local golden="$GOLDENS_DIR/${name}.golden"

    require_harness_built
    kill_proc "open-tibia-rust.exe"

    if [[ -n "$CANARY_BIN" && -x "$CANARY_BIN" ]]; then
        log "starting Canary: $CANARY_BIN"
        # shellcheck disable=SC2086
        "$CANARY_BIN" ${CANARY_CONFIG:+--config "$CANARY_CONFIG"} &
        CANARY_PID=$!
        trap 'log "stopping Canary"; kill $CANARY_PID 2>/dev/null || true' EXIT
        wait_for_port "$GAME_PORT"
    else
        log "CANARY_BIN not set — assuming Canary is already running on :$GAME_PORT"
    fi

    log "recording $case_file → $golden"
    "$HARNESS_BIN" record \
        --script "$case_file" \
        --output "$golden" \
        --json-debug \
        --login-url "$LOGIN_URL" \
        --game-port "$GAME_PORT" \
        --account "$ACCOUNT" \
        --password "$PASSWORD"

    log "saved $golden"
}

cmd_replay() {
    local case_file="$1"
    if [[ ! -f "$case_file" ]]; then
        case_file="$CASES_DIR/$(basename "$case_file")"
    fi
    [[ -f "$case_file" ]] || { err "case not found: $1"; exit 1; }

    local name
    name="$(basename "$case_file" .yaml)"
    local golden="$GOLDENS_DIR/${name}.golden"
    [[ -f "$golden" ]] || { err "golden not found: $golden — run 'record' first"; exit 1; }

    require_harness_built
    # Rust and Canary share port — kill Canary if running
    kill_proc "canary.exe" 2>/dev/null || true

    if [[ -x "$RUST_BIN" ]]; then
        if ! tasklist //FI "IMAGENAME eq open-tibia-rust.exe" 2>/dev/null | grep -qi open-tibia-rust; then
            log "starting Rust server: $RUST_BIN"
            "$RUST_BIN" --config "$RUST_CONFIG" &
            RUST_PID=$!
            trap 'log "stopping Rust"; kill $RUST_PID 2>/dev/null || true' EXIT
            wait_for_port "$GAME_PORT"
        else
            log "Rust already running"
        fi
    else
        log "RUST_BIN not found ($RUST_BIN) — assuming Rust is already running"
    fi

    log "replaying $case_file against golden $golden"
    "$HARNESS_BIN" replay \
        --script "$case_file" \
        --golden "$golden" \
        --login-url "$LOGIN_URL" \
        --game-port "$GAME_PORT" \
        --account "$ACCOUNT" \
        --password "$PASSWORD"
}

cmd_replay_all() {
    require_harness_built
    kill_proc "canary.exe" 2>/dev/null || true

    if [[ -x "$RUST_BIN" ]]; then
        if ! tasklist //FI "IMAGENAME eq open-tibia-rust.exe" 2>/dev/null | grep -qi open-tibia-rust; then
            log "starting Rust server"
            "$RUST_BIN" --config "$RUST_CONFIG" &
            RUST_PID=$!
            trap 'log "stopping Rust"; kill $RUST_PID 2>/dev/null || true' EXIT
            wait_for_port "$GAME_PORT"
        fi
    fi

    local passed=0
    local failed=0
    local failed_cases=()

    for case_file in "$CASES_DIR"/*.yaml; do
        local name
        name="$(basename "$case_file" .yaml)"
        local golden="$GOLDENS_DIR/${name}.golden"

        if [[ ! -f "$golden" ]]; then
            err "skipping $name — no golden recorded yet"
            continue
        fi

        log "━━━━━━━━━━ $name ━━━━━━━━━━"
        if "$HARNESS_BIN" replay \
            --script "$case_file" \
            --golden "$golden" \
            --login-url "$LOGIN_URL" \
            --game-port "$GAME_PORT" \
            --account "$ACCOUNT" \
            --password "$PASSWORD"; then
            passed=$((passed + 1))
        else
            failed=$((failed + 1))
            failed_cases+=("$name")
        fi
    done

    echo
    echo "═══════════════════════════════════════════════"
    echo "  Results: ${passed} passed, ${failed} failed"
    echo "═══════════════════════════════════════════════"
    if (( failed > 0 )); then
        for c in "${failed_cases[@]}"; do
            echo "  ✗ $c"
        done
        exit 2
    fi
}

cmd_record_all() {
    require_harness_built
    kill_proc "open-tibia-rust.exe"

    if [[ -n "$CANARY_BIN" && -x "$CANARY_BIN" ]]; then
        log "starting Canary"
        "$CANARY_BIN" ${CANARY_CONFIG:+--config "$CANARY_CONFIG"} &
        CANARY_PID=$!
        trap 'log "stopping Canary"; kill $CANARY_PID 2>/dev/null || true' EXIT
        wait_for_port "$GAME_PORT"
    fi

    for case_file in "$CASES_DIR"/*.yaml; do
        local name
        name="$(basename "$case_file" .yaml)"
        log "━━━━━━━━━━ recording $name ━━━━━━━━━━"
        "$HARNESS_BIN" record \
            --script "$case_file" \
            --output "$GOLDENS_DIR/${name}.golden" \
            --json-debug \
            --login-url "$LOGIN_URL" \
            --game-port "$GAME_PORT" \
            --account "$ACCOUNT" \
            --password "$PASSWORD"
    done
    log "all goldens recorded"
}

# ---------------------------------------------------------------------------
# Dispatch
# ---------------------------------------------------------------------------

usage() {
    cat <<EOF
Usage: $0 <subcommand> [args]

Subcommands:
  record <case.yaml>   - record one golden against Canary
  record-all           - record all cases in cases/
  replay <case.yaml>   - replay one golden against Rust
  replay-all           - replay all goldens against Rust

Environment (defaults in parens):
  CANARY_BIN     Canary executable path (must be set for record)
  CANARY_CONFIG  Canary config.lua path (optional)
  RUST_BIN       Rust executable path ($REPO_ROOT/target/release/open-tibia-rust.exe)
  RUST_CONFIG    Rust config.lua path ($REPO_ROOT/config.lua)
  LOGIN_URL      HTTP login URL (http://127.0.0.1/login.php)
  GAME_PORT      TCP game port (7173)
  ACCOUNT        account name (th_testbot@test.local)
  PASSWORD       password (test)
EOF
}

if (( $# < 1 )); then
    usage
    exit 1
fi

case "$1" in
    record)      cmd_record "${2:-}" ;;
    record-all)  cmd_record_all ;;
    replay)      cmd_replay "${2:-}" ;;
    replay-all)  cmd_replay_all ;;
    -h|--help)   usage ;;
    *)           usage; exit 1 ;;
esac
