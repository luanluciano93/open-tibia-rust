#!/usr/bin/env bash
# record_multi_conn_phase2.sh — sessao 37b
#
# Records goldens for multi_conn fase 2 (cases 03, 07-13, 15) against the
# Canary C++ oracle. Pre-requisites:
#
#   - Canary running on 127.0.0.1:7173 (rust server stopped)
#   - mock_login.py serving http://127.0.0.1:8765/
#   - DB seeded via reseed_quick.py (or seed_test_db.sql)
#   - test_guild.lua present in BOTH datapacks (data/scripts/talkactions/gm/)
#   - test_harness.exe built (cargo build --release)
#
# Usage:
#   ./record_multi_conn_phase2.sh                  # uses defaults
#   GAME_PORT=7174 ./record_multi_conn_phase2.sh   # alt port
#
# Each case is recorded with the YAML-declared actor accounts. The script
# does NOT pass --account, so resolve_actors() in the harness picks the
# per-actor account from each YAML.

set -u

cd "$(dirname "$0")/.."

GAME_PORT="${GAME_PORT:-7173}"
LOGIN_URL="${LOGIN_URL:-http://127.0.0.1:8765/}"
PASSWORD="${PASSWORD:-test}"
DEFAULT_ACCOUNT="${DEFAULT_ACCOUNT:-th_testbot@test.local}"
TIMEOUT_SEC="${TIMEOUT_SEC:-90}"

BIN=""
for candidate in \
    ./target/release/test_harness.exe \
    ../../tools/test_harness/target/release/test_harness.exe; do
    if [[ -x "$candidate" ]]; then
        BIN="$candidate"
        break
    fi
done
if [[ -z "$BIN" ]]; then
    echo "ERRO: test_harness.exe nao encontrado. cargo build --release primeiro."
    exit 1
fi

# Cases to record. 14 already has a golden (sessao 37); 15 stays out since
# the channel_id 65535 placeholder isn't resolvable.
CASES=(
    "multi_conn/03_party_shared_exp_combat"
    "multi_conn/07_trade_request_accept"
    "multi_conn/08_trade_request_cancel"
    "multi_conn/09_trade_out_of_range"
    "multi_conn/10_trade_timeout"
    "multi_conn/11_guild_invite_accept"
    "multi_conn/12_guild_leader_promote"
    "multi_conn/13_guild_war_declare"
)

pass=0
fail=0
failed_list=""

CANARY_BIN="${CANARY_BIN:-$(git rev-parse --show-toplevel)/../canary-cpp/canary.exe}"
CANARY_DIR="$(dirname "$CANARY_BIN")"

restart_canary() {
    # Kill any running canary instance and wait for the port to free up.
    ps -W 2>/dev/null | grep -i canary | awk '{print $4}' | head -1 \
        | xargs -r -I{} taskkill //F //PID {} > /dev/null 2>&1 || true
    sleep 3
    (cd "$CANARY_DIR" && ./canary.exe > /tmp/canary.log 2>&1 &)
    until netstat -ano 2>/dev/null | grep -qE ":${GAME_PORT}.*LISTENING"; do
        sleep 3
    done
    sleep 2  # extra grace so login burst is consistent
}

for case_path in "${CASES[@]}"; do
    yaml="cases/${case_path}.yaml"
    out="goldens-canary-full/${case_path}.golden"

    # Pick account based on the YAML's first character: line. Multi-actor
    # YAMLs declare per-actor accounts, so the value here only seeds
    # base.account_name (used when an actor omits its own account).
    case "$case_path" in
        */03_*) acct="th_combat@test.local" ;;     # leader=th_combat
        */07_*|*/08_*|*/09_*|*/10_*) acct="th_item_tester@test.local" ;;  # buyer/seller variants
        */11_*|*/12_*|*/13_*) acct="th_testbot@test.local" ;;  # leader=th_walker
        *) acct="$DEFAULT_ACCOUNT" ;;
    esac

    mkdir -p "$(dirname "$out")"
    echo "Recording $case_path (account=$acct) — restarting Canary first"
    restart_canary

    timeout "$TIMEOUT_SEC" "$BIN" record \
        --script "$yaml" \
        --output "$out" \
        --json-debug \
        --login-url "$LOGIN_URL" \
        --game-port "$GAME_PORT" \
        --account "$acct" \
        --password "$PASSWORD"
    rc=$?
    if [[ $rc -eq 0 ]]; then
        pass=$((pass + 1))
        echo "  OK"
    else
        fail=$((fail + 1))
        failed_list="$failed_list $case_path"
        echo "  FAIL (exit=$rc)"
    fi
    sleep 1
done

echo ""
echo "=== Summary ==="
echo "Total:  ${#CASES[@]}"
echo "Pass:   $pass"
echo "Fail:   $fail"
if [[ $fail -gt 0 ]]; then
    echo ""
    echo "Failed cases:"
    echo "$failed_list" | tr ' ' '\n' | sed '/^$/d'
fi
