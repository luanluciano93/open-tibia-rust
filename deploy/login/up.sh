#!/bin/bash
#
# nexus-login-server — wrapper para subir uma instancia consumindo o stack
# em $LOGIN_DIR (definido em deploy/login/.env).
#
# Uso:
#   ./deploy/login/up.sh                     # default: up -d --build
#   ./deploy/login/up.sh up -d               # explicito
#   ./deploy/login/up.sh logs -f
#   ./deploy/login/up.sh ps
#   ./deploy/login/up.sh exec login sh
#   ./deploy/login/up.sh down
#
# Cada instancia (controlada pelo INSTANCE no .env) tem project-name,
# container, network e healthcheck isolados.
#
# Multi-instancia:
#   cp deploy/login/.env deploy/login/.env.staging
#   # edite INSTANCE, LOGIN_HTTP_PORT, NEXUS_NETWORK no .env.staging
#   ENV_FILE=deploy/login/.env.staging ./deploy/login/up.sh up -d

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

# ENV_FILE pode ser sobrescrito por env var pra multi-instancia.
ENV_FILE="${ENV_FILE:-$SCRIPT_DIR/.env}"
[[ "$ENV_FILE" != /* ]] && ENV_FILE="$(realpath "$ENV_FILE")"

if [ ! -f "$ENV_FILE" ]; then
    cp "$SCRIPT_DIR/.env.example" "$ENV_FILE"
    echo "[login/up.sh] criado $ENV_FILE — edite LOGIN_DIR, DB_*, GAME_SERVER_*, depois rode de novo."
    exit 1
fi

# Carrega variaveis do .env (precisa de LOGIN_DIR e INSTANCE antes de chamar compose).
set -a
# shellcheck disable=SC1090
source "$ENV_FILE"
set +a

if [ -z "${LOGIN_DIR:-}" ] || [ ! -d "$LOGIN_DIR" ]; then
    echo "[login/up.sh] LOGIN_DIR invalido em $ENV_FILE: '${LOGIN_DIR:-vazio}'"
    echo "[login/up.sh] Aponte pro checkout do nexus-login-server (ex: /home/<user>/projects/nexus-login-server)"
    exit 1
fi

if [ ! -f "$LOGIN_DIR/docker-compose.yml" ]; then
    echo "[login/up.sh] $LOGIN_DIR/docker-compose.yml nao encontrado."
    echo "[login/up.sh] Confira LOGIN_DIR em $ENV_FILE."
    exit 1
fi

# Upstream do nexus-login-server le `env_file: ${LOGIN_ENV_FILE:-.env}` no
# compose. Apontamos LOGIN_ENV_FILE pro .env desta instancia (absoluto), sem
# precisar copiar/manter espelho dentro de $LOGIN_DIR.
export LOGIN_ENV_FILE="$ENV_FILE"

INSTANCE_NAME="${INSTANCE:-tibia-rust}"
PROJECT_NAME="login-${INSTANCE_NAME}"
LOGIN_HTTP_PORT_DISP="${LOGIN_HTTP_PORT:-7777}"

# Default: up -d --build se nenhum sub-comando foi passado.
if [ $# -eq 0 ]; then
    set -- up -d --build
fi

cat <<EOF

==========================================================================
nexus-login-server — instancia: ${INSTANCE_NAME}
--------------------------------------------------------------------------
  HTTP login: http://localhost:${LOGIN_HTTP_PORT_DISP}/login
  Health:     http://localhost:${LOGIN_HTTP_PORT_DISP}/health

  DB:         ${DB_HOST:-?}:${DB_PORT:-3306}/${DB_NAME:-?} (user ${DB_USER:-?})
  Game:       ${GAME_SERVER_NAME:-?} @ ${GAME_SERVER_IP:-?}:${GAME_SERVER_PORT:-?}
  Network:    ${NEXUS_NETWORK:-(standalone)}

  Project:    ${PROJECT_NAME}
  Stack:      ${LOGIN_DIR}
==========================================================================

EOF

exec docker compose \
    --project-name "$PROJECT_NAME" \
    --project-directory "$LOGIN_DIR" \
    --env-file "$ENV_FILE" \
    -f "$LOGIN_DIR/docker-compose.yml" \
    -f "$SCRIPT_DIR/docker-compose.override.yml" \
    "$@"
