#!/usr/bin/env bash
# replay_all.sh — batch-replay every case that has a golden against whatever
# server is listening on 127.0.0.1:7173. Prints a per-case status plus a
# terminal summary categorized as MATCH / DIVERGE / ERROR.
#
# Expected workflow: point it at Rust after you've recorded goldens against
# Canary. Any DIVERGE is a real protocol bug in Rust; any ERROR is
# infrastructure-level (harness parse, Canary rejection, etc).

set -u

cd "$(dirname "$0")/.."

LOGIN_URL="${LOGIN_URL:-http://127.0.0.1/logintoken.php}"
GAME_PORT="${GAME_PORT:-7173}"
ACCOUNT="${ACCOUNT:-th_testbot@test.local}"
PASSWORD="${PASSWORD:-test}"
BIN=./target/release/test_harness.exe
TIMEOUT_SEC="${TIMEOUT_SEC:-45}"

match=0
diverge=0
error=0
total=0
diverge_list=""
error_list=""

replay_one() {
    local yaml="$1"
    local golden_path="$2"
    total=$((total + 1))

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

    # Exit 0 = all actions matched the golden
    # Exit 2 = at least one divergence detected (continue-on-diff printed them)
    # Exit 1 / 124 = actual error (connection failed, timeout, etc)
    if [[ $rc -eq 0 ]]; then
        match=$((match + 1))
        printf "  MATCH   %s\n" "$name"
    elif [[ $rc -eq 2 ]]; then
        diverge=$((diverge + 1))
        diverge_list="$diverge_list $yaml"
        local divergences
        divergences=$(echo "$stderr_out" | grep -c "DIVERGENCE")
        printf "  DIVERGE %s (%d divergence(s))\n" "$name" "$divergences"
    else
        error=$((error + 1))
        error_list="$error_list $yaml"
        local last
        last=$(echo "$stderr_out" | grep -iE "error|caused by" | tail -1)
        printf "  ERROR   %s (exit=%d) %s\n" "$name" "$rc" "$last"
    fi
}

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

echo ""
echo "=== Summary ==="
echo "Total:    $total"
echo "Match:    $match"
echo "Diverge:  $diverge"
echo "Error:    $error"

if [[ $diverge -gt 0 ]]; then
    echo ""
    echo "Diverging cases (real Rust protocol bugs):"
    echo "$diverge_list" | tr ' ' '\n' | sed '/^$/d'
fi

if [[ $error -gt 0 ]]; then
    echo ""
    echo "Errored cases (infrastructure / connection):"
    echo "$error_list" | tr ' ' '\n' | sed '/^$/d'
fi
