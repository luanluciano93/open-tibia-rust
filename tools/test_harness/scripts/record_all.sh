#!/usr/bin/env bash
# record_all.sh — batch-record all test cases against whatever server is
# listening on 127.0.0.1:7173. Run with Canary up for oracle captures;
# run with Rust up only if you want a baseline of the current Rust output.
#
# Creates goldens under tools/test_harness/goldens/<subdir>/ mirroring
# tools/test_harness/cases/<subdir>/.

set -u

cd "$(dirname "$0")/.."

LOGIN_URL="${LOGIN_URL:-http://127.0.0.1/logintoken.php}"
GAME_PORT="${GAME_PORT:-7173}"
ACCOUNT="${ACCOUNT:-th_testbot@test.local}"
PASSWORD="${PASSWORD:-test}"
BIN=./target/release/test_harness.exe
TIMEOUT_SEC="${TIMEOUT_SEC:-45}"

if [[ ! -x "$BIN" ]]; then
    echo "test_harness binary not built at $BIN — run cargo build --release first"
    exit 1
fi

pass=0
fail=0
total=0
failed_list=""

record_one() {
    local yaml="$1"
    local golden_path="$2"
    total=$((total + 1))
    mkdir -p "$(dirname "$golden_path")"
    # shellcheck disable=SC2086
    local stderr_out
    stderr_out=$(timeout "$TIMEOUT_SEC" "$BIN" record \
        --script "$yaml" \
        --output "$golden_path" \
        --json-debug \
        --login-url "$LOGIN_URL" \
        --game-port "$GAME_PORT" \
        --account "$ACCOUNT" \
        --password "$PASSWORD" 2>&1 >/dev/null)
    local rc=$?
    if [[ $rc -eq 0 ]]; then
        pass=$((pass + 1))
        printf "  OK  %s\n" "$(basename "$yaml")"
    else
        fail=$((fail + 1))
        failed_list="$failed_list $yaml"
        # Keep only the last line of stderr to diagnose failures
        local last=$(echo "$stderr_out" | tail -1)
        printf "  FAIL %s (exit=%d) %s\n" "$(basename "$yaml")" "$rc" "$last"
    fi
}

# Flat top-level cases
echo "=== flat ==="
for yaml in cases/*.yaml; do
    [[ -f "$yaml" ]] || continue
    name=$(basename "$yaml" .yaml)
    record_one "$yaml" "goldens/${name}.golden"
done

# Subdir cases
for dir in cases/*/; do
    sub=$(basename "$dir")
    [[ "$sub" == "cases" ]] && continue
    echo "=== $sub ==="
    mkdir -p "goldens/$sub"
    for yaml in "$dir"*.yaml; do
        [[ -f "$yaml" ]] || continue
        name=$(basename "$yaml" .yaml)
        record_one "$yaml" "goldens/$sub/${name}.golden"
    done
done

echo ""
echo "=== Summary ==="
echo "Total:  $total"
echo "Pass:   $pass"
echo "Fail:   $fail"
if [[ $fail -gt 0 ]]; then
    echo ""
    echo "Failed cases:"
    echo "$failed_list" | tr ' ' '\n' | sed '/^$/d'
fi
