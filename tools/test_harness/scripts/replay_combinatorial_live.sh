#!/usr/bin/env bash
#
# replay_combinatorial_live.sh
#
# Replays the 32 combinatorial goldens against an ALREADY-RUNNING Rust server.
# Does NOT start or kill any server — safe to run while the user is testing
# with a real client on port 7173.
#
# Uses goldens-rust/ (self-consistency check) by default, or goldens-canary/
# if CANARY_MODE=1 is set.
#
# Usage:
#   ./replay_combinatorial_live.sh         # replays 32 cases vs goldens-rust/
#   CANARY_MODE=1 ./replay_combinatorial_live.sh  # vs goldens-canary/
#

set -u

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
HARNESS_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"

HARNESS_BIN="$HARNESS_DIR/target/release/test_harness.exe"
CASES_DIR="$HARNESS_DIR/cases"

CANARY_MODE="${CANARY_MODE:-0}"
if [[ "$CANARY_MODE" == "1" ]]; then
    GOLDENS_DIR="$HARNESS_DIR/goldens-canary"
    LABEL="canary-goldens"
else
    GOLDENS_DIR="$HARNESS_DIR/goldens-rust"
    LABEL="rust-goldens"
fi

LOGIN_URL="${LOGIN_URL:-http://127.0.0.1:8765/}"
GAME_PORT="${GAME_PORT:-7173}"
ACCOUNT="${ACCOUNT:-th_testbot@test.local}"
PASSWORD="${PASSWORD:-test}"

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

match=0
diverge=0
error=0
missing=0
results=()

echo "Replaying 32 combinatorial cases vs $LABEL  (server assumed live on :$GAME_PORT)"
echo

for rel in "${CASES[@]}"; do
    yaml="$CASES_DIR/$rel"
    golden="$GOLDENS_DIR/${rel%.yaml}.golden"

    printf '\e[36m[rep]\e[0m %-62s ' "$rel"

    if [[ ! -f "$yaml" ]]; then
        echo -e "\e[33mMISSING YAML\e[0m"
        missing=$((missing+1))
        results+=("$rel: MISSING_YAML")
        continue
    fi
    if [[ ! -f "$golden" ]]; then
        echo -e "\e[33mMISSING GOLDEN\e[0m"
        missing=$((missing+1))
        results+=("$rel: MISSING_GOLDEN")
        continue
    fi

    tmp_log=$(mktemp)
    if timeout 90 "$HARNESS_BIN" replay \
        --script "$yaml" \
        --golden "$golden" \
        --game-port "$GAME_PORT" \
        --login-url "$LOGIN_URL" \
        --account "$ACCOUNT" \
        --password "$PASSWORD" \
        >"$tmp_log" 2>&1; then
        echo -e "\e[32mMATCH\e[0m"
        match=$((match+1))
        results+=("$rel: MATCH")
    else
        rc=$?
        case "$rc" in
          2)
            echo -e "\e[31mDIVERGE\e[0m"
            diverge=$((diverge+1))
            results+=("$rel: DIVERGE")
            ;;
          124)
            echo -e "\e[31mTIMEOUT\e[0m"
            error=$((error+1))
            results+=("$rel: TIMEOUT")
            ;;
          *)
            tail=$(tail -2 "$tmp_log" | tr '\n' ' | ')
            echo -e "\e[31mERROR rc=$rc\e[0m — ${tail:0:120}"
            error=$((error+1))
            results+=("$rel: ERROR_rc=$rc")
            ;;
        esac
    fi
    rm -f "$tmp_log"
done

echo
echo "================================================================"
echo "  Replay summary ($LABEL): $match MATCH / $diverge DIVERGE / $error ERROR / $missing MISSING"
echo "================================================================"

for r in "${results[@]}"; do
    echo "  $r"
done

exit $(( diverge + error > 0 ? 2 : 0 ))
