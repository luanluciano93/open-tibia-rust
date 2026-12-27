#!/usr/bin/env bash
# record_against_canary.sh — grava goldens dos 32 casos combinatoriais contra
# o servidor Canary C++ (oracle). Coloca em goldens-canary/.
#
# Pré-requisitos:
#   - Canary rodando em 127.0.0.1:7173 (ver setup_canary.md)
#   - AAC Znote em http://192.168.56.1/logintoken.php (Apache/XAMPP)
#   - Conta th_testbot@test.local / test com characters th_walker etc.
#   - test_harness.exe compilado (cargo build --release em tools/test_harness)
#
# Uso:
#   ./record_against_canary.sh                  # usa defaults
#   LOGIN_URL=http://x/login.php ./record_against_canary.sh
#   OUTPUT_DIR=goldens-canary ./record_against_canary.sh

set -u

cd "$(dirname "$0")/.."

LOGIN_URL="${LOGIN_URL:-http://192.168.56.1/logintoken.php}"
GAME_PORT="${GAME_PORT:-7173}"
ACCOUNT="${ACCOUNT:-th_testbot@test.local}"
PASSWORD="${PASSWORD:-test}"
OUTPUT_DIR="${OUTPUT_DIR:-goldens-canary}"
TIMEOUT_SEC="${TIMEOUT_SEC:-90}"

# Tentar várias localizações do binário (worktree, checkout principal)
BIN=""
for candidate in \
    ./target/release/test_harness.exe \
    ../../tools/test_harness/target/release/test_harness.exe \
    ../../../tools/test_harness/target/release/test_harness.exe; do
    if [[ -x "$candidate" ]]; then
        BIN="$candidate"
        break
    fi
done

if [[ -z "$BIN" ]]; then
    echo "ERRO: test_harness.exe não encontrado. Rode 'cargo build --release' em tools/test_harness primeiro."
    exit 1
fi

echo "Usando binário: $BIN"
echo "Login URL:      $LOGIN_URL"
echo "Game port:      $GAME_PORT"
echo "Output:         $OUTPUT_DIR"
echo ""

# Lista dos 32 casos combinatoriais (commit 128d06d)
COMBINATORIAL_CASES=(
    # Container/Inventory (8)
    "50_inventory_move_slot_AB_BA"
    "51_container_equip_close_reopen"
    "52_split_then_merge_stack"
    "53_drop_tile_then_pickup"
    "54_depot_deposit_close_reopen"
    "55_nested_container_parent_move"
    "56_stack_overflow_add_one"
    "57_container_rotate_then_move"
    # Walk/Movement (4)
    "60_walk_teleport_walk_back"
    "61_autowalk_cancel_midpath"
    "62_floor_up_then_down"
    "63_walk_into_wall_recover"
    # Combat/Spell (6)
    "combat/20_spell_cooldown_then_cast"
    "combat/21_cast_exhausted_error"
    "combat/22_attack_target_dies_autocancel"
    "combat/23_fight_mode_cycle_then_attack"
    "combat/24_cast_offensive_in_pz"
    "combat/25_follow_target_dies"
    # Outfit/Mount (10)
    "cosmetics/60_outfit_change_while_unmounted"
    "cosmetics/61_outfit_change_while_mounted"
    "cosmetics/62_mount_toggle_then_outfit"
    "cosmetics/63_toggle_on_outfit_toggle_off_outfit"
    "cosmetics/64_outfit_addons_preserved_on_mount_toggle"
    "cosmetics/65_pz_entry_while_mounted"
    "cosmetics/66_outfit_change_in_pz"
    "cosmetics/67_mount_level_blocked"
    "cosmetics/68_outfit_change_mid_walk"
    "cosmetics/69_mount_outfit_combo_sequence"
    # Party/Guild (4)
    "party_guild/10_party_create_leave_rejoin"
    "party_guild/11_shared_exp_toggle_combat"
    "party_guild/12_leader_disband_new_leader"
    "party_guild/13_pass_leadership_then_leave"
)

pass=0
fail=0
failed_list=""

for case_path in "${COMBINATORIAL_CASES[@]}"; do
    yaml="cases/${case_path}.yaml"
    out="${OUTPUT_DIR}/${case_path}.golden"
    if [[ ! -f "$yaml" ]]; then
        echo "  SKIP (missing YAML): $case_path"
        continue
    fi
    mkdir -p "$(dirname "$out")"

    stderr_out=$(timeout "$TIMEOUT_SEC" "$BIN" record \
        --script "$yaml" \
        --output "$out" \
        --json-debug \
        --login-url "$LOGIN_URL" \
        --game-port "$GAME_PORT" \
        --account "$ACCOUNT" \
        --password "$PASSWORD" 2>&1 >/dev/null)
    rc=$?
    if [[ $rc -eq 0 ]]; then
        pass=$((pass + 1))
        printf "  OK   %s\n" "$case_path"
    else
        fail=$((fail + 1))
        failed_list="$failed_list $case_path"
        last=$(echo "$stderr_out" | tail -1)
        printf "  FAIL %s (exit=%d) %s\n" "$case_path" "$rc" "$last"
    fi
    # Cooldown entre casos para evitar rate limit / state bleed
    sleep 2
done

echo ""
echo "=== Summary ==="
echo "Total:  ${#COMBINATORIAL_CASES[@]}"
echo "Pass:   $pass"
echo "Fail:   $fail"
if [[ $fail -gt 0 ]]; then
    echo ""
    echo "Failed cases:"
    echo "$failed_list" | tr ' ' '\n' | sed '/^$/d'
fi
