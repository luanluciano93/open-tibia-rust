#!/usr/bin/env bash
#
# record_combinatorial.sh
#
# Records goldens for the 32 combinatorial test cases added in sessao 16+.
# Assumes the Rust server and mock_login are already running:
#   - Rust server  : 127.0.0.1:7173
#   - mock_login   : 127.0.0.1:8765
#
# Usage:
#   ./record_combinatorial.sh [case_substr]
#
#   Without args: records all 32.
#   With arg    : records only cases whose path contains the substring.
#
# Goldens go to tools/test_harness/goldens/<same_relative_path>.golden
# alongside a .golden.json debug view.
#
# This is AUTO-REFERENTIAL — we are recording against the Rust server to
# capture a baseline for regression tests. It is NOT compared against
# Canary C++.

set -u

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
HARNESS_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
REPO_ROOT="$(cd "$HARNESS_DIR/../.." && pwd)"

HARNESS_BIN="$HARNESS_DIR/target/release/test_harness.exe"
CASES_DIR="$HARNESS_DIR/cases"
GOLDENS_DIR="$HARNESS_DIR/goldens"

LOGIN_URL="${LOGIN_URL:-http://127.0.0.1:8765/}"
GAME_PORT="${GAME_PORT:-7173}"
ACCOUNT="${ACCOUNT:-th_testbot@test.local}"
PASSWORD="${PASSWORD:-test}"

FILTER="${1:-}"

# 32 combinatorial cases (relative to $CASES_DIR)
CASES=(
    "50_inventory_move_slot_AB_BA.yaml"
    "51_container_equip_close_reopen.yaml"
    "52_split_then_merge_stack.yaml"
    "53_drop_tile_then_pickup.yaml"
    "54_depot_deposit_close_reopen.yaml"
    "55_nested_container_parent_move.yaml"
    "56_stack_overflow_add_one.yaml"
    "57_container_rotate_then_move.yaml"
    "60_walk_teleport_walk_back.yaml"
    "61_autowalk_cancel_midpath.yaml"
    "62_floor_up_then_down.yaml"
    "63_walk_into_wall_recover.yaml"
    "cosmetics/60_outfit_change_while_unmounted.yaml"
    "cosmetics/61_outfit_change_while_mounted.yaml"
    "cosmetics/62_mount_toggle_then_outfit.yaml"
    "cosmetics/63_toggle_on_outfit_toggle_off_outfit.yaml"
    "cosmetics/64_outfit_addons_preserved_on_mount_toggle.yaml"
    "cosmetics/65_pz_entry_while_mounted.yaml"
    "cosmetics/66_outfit_change_in_pz.yaml"
    "cosmetics/67_mount_level_blocked.yaml"
    "cosmetics/68_outfit_change_mid_walk.yaml"
    "cosmetics/69_mount_outfit_combo_sequence.yaml"
    "combat/20_spell_cooldown_then_cast.yaml"
    "combat/21_cast_exhausted_error.yaml"
    "combat/22_attack_target_dies_autocancel.yaml"
    "combat/23_fight_mode_cycle_then_attack.yaml"
    "combat/24_cast_offensive_in_pz.yaml"
    "combat/25_follow_target_dies.yaml"
    "party_guild/10_party_create_leave_rejoin.yaml"
    "party_guild/11_shared_exp_toggle_combat.yaml"
    "party_guild/12_leader_disband_new_leader.yaml"
    "party_guild/13_pass_leadership_then_leave.yaml"
)

ok=0
fail=0
failed_names=()

for rel in "${CASES[@]}"; do
    if [[ -n "$FILTER" && "$rel" != *"$FILTER"* ]]; then
        continue
    fi

    yaml="$CASES_DIR/$rel"
    golden="$GOLDENS_DIR/${rel%.yaml}.golden"
    mkdir -p "$(dirname "$golden")"

    printf '\e[36m[rec]\e[0m %-60s ' "$rel"

    if [[ ! -f "$yaml" ]]; then
        echo -e "\e[31mMISSING YAML\e[0m"
        fail=$((fail+1))
        failed_names+=("$rel: yaml missing")
        continue
    fi

    # Capture output so we can parse for failure mode
    tmp_log=$(mktemp)
    if timeout 90 "$HARNESS_BIN" record \
        --script "$yaml" \
        --output "$golden" \
        --game-port "$GAME_PORT" \
        --login-url "$LOGIN_URL" \
        --account "$ACCOUNT" \
        --password "$PASSWORD" \
        --json-debug \
        >"$tmp_log" 2>&1; then
        echo -e "\e[32mOK\e[0m ($(stat -c%s "$golden" 2>/dev/null || echo ??) bytes)"
        ok=$((ok+1))
    else
        rc=$?
        # Keep last 3 log lines for triage
        tail=$(tail -3 "$tmp_log" | tr '\n' ' | ')
        echo -e "\e[31mFAIL rc=$rc\e[0m — ${tail:0:160}"
        fail=$((fail+1))
        failed_names+=("$rel: rc=$rc")
    fi
    rm -f "$tmp_log"
done

echo
echo "=================================================="
echo "  Combinatorial recording: $ok OK / $fail FAIL"
echo "=================================================="
for n in "${failed_names[@]}"; do
    echo "  - $n"
done

exit $(( fail > 0 ? 1 : 0 ))
