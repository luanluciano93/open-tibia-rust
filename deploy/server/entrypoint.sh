#!/bin/bash
#
# Entrypoint do container open-tibia-rust.
#
# Responsabilidades:
# 1. Copiar config.lua.template para config.lua (mutavel).
# 2. Substituir keys de network/db pelas env vars do compose.
# 3. Aguardar MySQL ficar pronto (best-effort com timeout).
# 4. Exec do binario.
#
# Variaveis de ambiente esperadas (com defaults):
#   MYSQL_HOST=mariadb
#   MYSQL_PORT=3306
#   MYSQL_USER=crystalserver
#   MYSQL_PASSWORD=changeme_app
#   MYSQL_DATABASE=crystalserver
#   RUST_LOG=info
#   WAIT_FOR_DB_SECONDS=60   (timeout total esperando MySQL responder)

set -euo pipefail

CONFIG_SRC=/app/config.lua.template
CONFIG_DST=/app/config.lua
BIN=/app/open-tibia-rust

# ---------------------------------------------------------------------------
# 1. Inject env vars no config.lua
# ---------------------------------------------------------------------------
echo "[entrypoint] gerando config.lua a partir de template..."
cp "$CONFIG_SRC" "$CONFIG_DST"

# Helper: substitui linha 'key = "..."' ou 'key = numero' pelo valor da env.
# Usa | como separador para evitar conflito com / em paths/passwords.
replace_string() {
    local key=$1
    local value=$2
    # Escapa | e barra invertida no valor para nao quebrar o sed
    local escaped
    escaped=$(printf '%s' "$value" | sed -e 's/[\\|&]/\\&/g')
    sed -i "s|^${key} = .*|${key} = \"${escaped}\"|" "$CONFIG_DST"
}

replace_number() {
    local key=$1
    local value=$2
    sed -i "s|^${key} = .*|${key} = ${value}|" "$CONFIG_DST"
}

# Substituicoes obrigatorias para rodar em container
replace_string mysqlHost     "${MYSQL_HOST:-mariadb}"
replace_string mysqlUser     "${MYSQL_USER:-crystalserver}"
replace_string mysqlPass     "${MYSQL_PASSWORD:-changeme_app}"
replace_string mysqlDatabase "${MYSQL_DATABASE:-crystalserver}"
replace_number mysqlPort     "${MYSQL_PORT:-3306}"

# Server bind address: 0.0.0.0 para aceitar conexoes externas ao container
replace_string ip "0.0.0.0"

echo "[entrypoint] config.lua final:"
grep -E "^(ip|mysqlHost|mysqlUser|mysqlDatabase|mysqlPort|gameProtocolPort|loginProtocolPort|statusProtocolPort) " "$CONFIG_DST" \
    | sed 's/mysqlPass.*/mysqlPass = ***/' || true

# ---------------------------------------------------------------------------
# 2. Wait for MySQL ready
# ---------------------------------------------------------------------------
WAIT_TIMEOUT=${WAIT_FOR_DB_SECONDS:-60}
HOST=${MYSQL_HOST:-mariadb}
PORT=${MYSQL_PORT:-3306}

echo "[entrypoint] aguardando MySQL em ${HOST}:${PORT} (timeout ${WAIT_TIMEOUT}s)..."

elapsed=0
while ! (echo > "/dev/tcp/${HOST}/${PORT}") 2>/dev/null; do
    if [ "$elapsed" -ge "$WAIT_TIMEOUT" ]; then
        echo "[entrypoint] TIMEOUT esperando MySQL. Abortando."
        exit 1
    fi
    sleep 1
    elapsed=$((elapsed + 1))
done

echo "[entrypoint] MySQL respondendo. Iniciando open-tibia-rust..."

# ---------------------------------------------------------------------------
# 3. Exec
# ---------------------------------------------------------------------------
cd /app
exec "$BIN" --config "$CONFIG_DST"
