#!/usr/bin/env bash
# replay_batched.sh — replay in batches, restarting open-tibia-rust between segments
# to work around memory leak / OOM that kills the server after ~30 test cases.

set -u

HARNESS_DIR="$(cd "$(dirname "$0")/.." && pwd)"
TIBIA_DIR="$(cd "$HARNESS_DIR/../.." && pwd)"
BIN="$HARNESS_DIR/target/release/test_harness.exe"

LOGIN_URL="${LOGIN_URL:-http://127.0.0.1/logintoken.php}"
GAME_PORT="${GAME_PORT:-7173}"
ACCOUNT="${ACCOUNT:-th_testbot@test.local}"
PASSWORD="${PASSWORD:-test}"
TIMEOUT_SEC="${TIMEOUT_SEC:-45}"
BATCH_SIZE="${BATCH_SIZE:-25}"

match=0
diverge=0
error=0
total=0
diverge_list=""
error_list=""
batch_count=0

start_server() {
    cd "$TIBIA_DIR"
    RUST_LOG=info ./target/release/open-tibia-rust.exe --config config.lua &>/dev/null &
    SERVER_PID=$!
    cd "$HARNESS_DIR"
    sleep 40
    if ! kill -0 $SERVER_PID 2>/dev/null; then
        echo "FATAL: server failed to start"
        exit 1
    fi
}

stop_server() {
    taskkill //F //IM open-tibia-rust.exe &>/dev/null
    # Wait for port to be released (TIME_WAIT cleanup)
    for i in $(seq 1 15); do
        if ! netstat -ano 2>/dev/null | grep -q ":${GAME_PORT}.*LISTENING"; then
            break
        fi
        sleep 2
    done
    sleep 3
}

replay_one() {
    local yaml="$1"
    local golden_path="$2"
    total=$((total + 1))
    batch_count=$((batch_count + 1))

    local stderr_out
    stderr_out=$(timeout "$TIMEOUT_SEC" "$BIN" replay \
        --script "$yaml" \
        --golden "$golden_path" \
        --login-url "$LOGIN_URL" \
        --game-port "$GAME_PORT" \
        --account "$ACCOUNT" \
        --password "$PASSWORD" \
        --continue-on-diff 2>&1)
    local rc=$?

    local name
    name=$(basename "$yaml")

    if [[ $rc -eq 0 ]]; then
        match=$((match + 1))
        printf "  MATCH   %s\n" "$name"
    elif [[ $rc -eq 2 ]]; then
        diverge=$((diverge + 1))
        diverge_list="$diverge_list $yaml"
        printf "  DIVERGE %s\n" "$name"
    else
        error=$((error + 1))
        error_list="$error_list $yaml"
        printf "  ERROR   %s (exit=%d)\n" "$name" "$rc"
    fi

    # Restart server every BATCH_SIZE cases
    if [[ $batch_count -ge $BATCH_SIZE ]]; then
        echo "  --- restarting server (batch $((total / BATCH_SIZE))) ---"
        stop_server
        start_server
        batch_count=0
    fi
}

cd "$HARNESS_DIR"

echo "Starting open-tibia-rust..."
start_server
echo "Server ready. Running replays in batches of $BATCH_SIZE."
echo ""

# Flat cases
echo "=== flat ==="
for yaml in cases/*.yaml; do
    [[ -f "$yaml" ]] || continue
    name=$(basename "$yaml" .yaml)
    golden="goldens/${name}.golden"
    [[ -f "$golden" ]] || continue
    replay_one "$yaml" "$golden"
done

# Subdir cases
for dir in cases/*/; do
    sub=$(basename "$dir")
    echo "=== $sub ==="
    for yaml in "$dir"*.yaml; do
        [[ -f "$yaml" ]] || continue
        name=$(basename "$yaml" .yaml)
        golden="goldens/$sub/${name}.golden"
        [[ -f "$golden" ]] || continue
        replay_one "$yaml" "$golden"
    done
done

stop_server

echo ""
echo "=== Summary ==="
echo "Total:    $total"
echo "Match:    $match"
echo "Diverge:  $diverge"
echo "Error:    $error"

if [[ $diverge -gt 0 ]]; then
    echo ""
    echo "Diverging cases:"
    echo "$diverge_list" | tr ' ' '\n' | sed '/^$/d'
fi

if [[ $error -gt 0 ]]; then
    echo ""
    echo "Errored cases:"
    echo "$error_list" | tr ' ' '\n' | sed '/^$/d'
fi
