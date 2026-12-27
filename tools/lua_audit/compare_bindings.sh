#!/bin/bash
# compare_bindings.sh - Compara resultados de /test_lua_bindings entre Canary C++ e Open Tibia Rust.
#
# Workflow:
#   1. Inicia o servidor (C++ ou Rust) em background
#   2. Aguarda startup completo (porta 7173 aberta)
#   3. Conecta um bot que executa /test_lua_bindings via talkaction
#   4. Captura o output do servidor (linhas de log com PASS/FAIL)
#   5. Gera diff entre os resultados
#
# Uso:
#   ./compare_bindings.sh [--rust-only] [--cpp-only] [--diff]
#
# Alternativa manual (recomendada para primeiro uso):
#   1. Iniciar o servidor Rust: RUST_LOG=info cargo run --release -- --config config.lua
#   2. Logar com GM, digitar: /test_lua_bindings all
#   3. Copiar output para: tools/lua_audit/results_rust.txt
#   4. Iniciar o servidor C++
#   5. Repetir o teste, salvar em: tools/lua_audit/results_cpp.txt
#   6. Executar: ./compare_bindings.sh --diff

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PROJECT_ROOT="$(cd "$SCRIPT_DIR/../.." && pwd)"

RESULTS_DIR="$SCRIPT_DIR"
RUST_RESULTS="$RESULTS_DIR/results_rust.txt"
CPP_RESULTS="$RESULTS_DIR/results_cpp.txt"
DIFF_RESULTS="$RESULTS_DIR/results_diff.txt"

# Port for game server
GAME_PORT=7173

# ─────────────────────────────────────────────────────────────────────
# Helpers
# ─────────────────────────────────────────────────────────────────────

wait_for_port() {
    local port=$1
    local timeout=${2:-60}
    local elapsed=0
    echo "  Waiting for port $port..."
    while ! (echo > /dev/tcp/127.0.0.1/$port) 2>/dev/null; do
        sleep 1
        elapsed=$((elapsed + 1))
        if [ $elapsed -ge $timeout ]; then
            echo "  ERROR: Timeout waiting for port $port after ${timeout}s"
            return 1
        fi
    done
    echo "  Port $port is open (${elapsed}s)"
}

normalize_results() {
    # Extrai linhas PASS/FAIL, normaliza e ordena para diff estavel
    local input=$1
    local output=$2
    grep -E "^(PASS|FAIL):" "$input" 2>/dev/null \
        | sed 's/= .*//' \
        | sort \
        > "$output" 2>/dev/null || true
}

# ─────────────────────────────────────────────────────────────────────
# Diff mode (manual)
# ─────────────────────────────────────────────────────────────────────

do_diff() {
    if [ ! -f "$RUST_RESULTS" ]; then
        echo "ERROR: $RUST_RESULTS not found."
        echo "Run /test_lua_bindings in-game on Rust server and save output."
        exit 1
    fi
    if [ ! -f "$CPP_RESULTS" ]; then
        echo "ERROR: $CPP_RESULTS not found."
        echo "Run /test_lua_bindings in-game on C++ server and save output."
        exit 1
    fi

    local rust_norm="$RESULTS_DIR/.rust_norm.tmp"
    local cpp_norm="$RESULTS_DIR/.cpp_norm.tmp"

    normalize_results "$RUST_RESULTS" "$rust_norm"
    normalize_results "$CPP_RESULTS" "$cpp_norm"

    echo "============================================================================"
    echo "  BINDING TEST COMPARISON: C++ vs Rust"
    echo "============================================================================"
    echo

    local rust_pass=$(grep -c "^PASS:" "$rust_norm" 2>/dev/null || echo 0)
    local rust_fail=$(grep -c "^FAIL:" "$rust_norm" 2>/dev/null || echo 0)
    local cpp_pass=$(grep -c "^PASS:" "$cpp_norm" 2>/dev/null || echo 0)
    local cpp_fail=$(grep -c "^FAIL:" "$cpp_norm" 2>/dev/null || echo 0)

    echo "  C++ Server:  $cpp_pass PASS / $cpp_fail FAIL"
    echo "  Rust Server: $rust_pass PASS / $rust_fail FAIL"
    echo

    # Find differences
    echo "--- Differences ---"
    echo

    # Methods that PASS in C++ but FAIL in Rust (regressions)
    echo "  REGRESSIONS (PASS in C++, FAIL in Rust):"
    local regressions=$(comm -23 \
        <(grep "^PASS:" "$cpp_norm" | sed 's/^PASS: //' | sort) \
        <(grep "^PASS:" "$rust_norm" | sed 's/^PASS: //' | sort) 2>/dev/null || true)
    if [ -n "$regressions" ]; then
        echo "$regressions" | while read -r line; do
            echo "    - $line"
        done
    else
        echo "    (none)"
    fi
    echo

    # Methods that FAIL in C++ but PASS in Rust (improvements)
    echo "  IMPROVEMENTS (FAIL in C++, PASS in Rust):"
    local improvements=$(comm -23 \
        <(grep "^PASS:" "$rust_norm" | sed 's/^PASS: //' | sort) \
        <(grep "^PASS:" "$cpp_norm" | sed 's/^PASS: //' | sort) 2>/dev/null || true)
    if [ -n "$improvements" ]; then
        echo "$improvements" | while read -r line; do
            echo "    + $line"
        done
    else
        echo "    (none)"
    fi
    echo

    # Methods only in Rust results
    echo "  ONLY IN RUST:"
    comm -23 \
        <(sed 's/^[^:]*: //' "$rust_norm" | sort -u) \
        <(sed 's/^[^:]*: //' "$cpp_norm" | sort -u) 2>/dev/null \
        | while read -r line; do echo "    ? $line"; done
    echo

    # Methods only in C++ results
    echo "  ONLY IN C++:"
    comm -23 \
        <(sed 's/^[^:]*: //' "$cpp_norm" | sort -u) \
        <(sed 's/^[^:]*: //' "$rust_norm" | sort -u) 2>/dev/null \
        | while read -r line; do echo "    ? $line"; done

    # Write full diff
    diff -u "$cpp_norm" "$rust_norm" > "$DIFF_RESULTS" 2>/dev/null || true
    echo
    echo "Full diff written to: $DIFF_RESULTS"

    # Cleanup
    rm -f "$rust_norm" "$cpp_norm"
}

# ─────────────────────────────────────────────────────────────────────
# Usage / main
# ─────────────────────────────────────────────────────────────────────

usage() {
    cat << 'EOF'
Usage: compare_bindings.sh [OPTIONS]

Options:
  --diff          Compare existing results_rust.txt and results_cpp.txt
  --help          Show this help

Manual workflow (recommended):
  1. Start Rust server:
     cd project_root && RUST_LOG=info cargo run --release -- --config config.lua
  2. Login as GM, type: /test_lua_bindings all
  3. Copy the PASS/FAIL output to: tools/lua_audit/results_rust.txt
  4. Start C++ Canary server
  5. Login as GM, type: /test_lua_bindings all
  6. Copy output to: tools/lua_audit/results_cpp.txt
  7. Run: ./compare_bindings.sh --diff

Output files:
  results_rust.txt  - Rust server test results (manual)
  results_cpp.txt   - C++ server test results (manual)
  results_diff.txt  - Unified diff between normalized results
EOF
}

case "${1:-}" in
    --diff)
        do_diff
        ;;
    --help|-h)
        usage
        ;;
    "")
        echo "No option specified. Use --diff to compare results."
        echo "Run with --help for full usage."
        usage
        ;;
    *)
        echo "Unknown option: $1"
        usage
        exit 1
        ;;
esac
