#!/bin/bash
#
# NexusAAC — wrapper para subir uma instancia consumindo o stack
# compartilhado em $NEXUS_DIR (definido em deploy/nexus/.env).
#
# Uso:
#   ./deploy/nexus/up.sh                    # default: up -d
#   ./deploy/nexus/up.sh up -d              # explicito
#   ./deploy/nexus/up.sh logs -f backend
#   ./deploy/nexus/up.sh ps
#   ./deploy/nexus/up.sh exec mariadb sh
#   ./deploy/nexus/up.sh down
#   ./deploy/nexus/up.sh down -v            # apaga volumes (DB!)
#
# Cada instancia (controlada pelo INSTANCE no .env) tem project-name,
# containers, network e volumes isolados.
#
# O upstream do NexusAAC ja parametriza container_name + portas (commit
# a5c3100), entao Compose v2.0+ basta. O override em docker-compose.override.yml
# so adiciona nomes deterministicos (sem o sufixo `-1` do Compose).

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

# ENV_FILE pode ser sobrescrito por env var (util para multi-instancia:
# ENV_FILE=deploy/nexus/.env.staging ./deploy/nexus/up.sh up -d).
# Caminhos relativos sao resolvidos contra o cwd atual.
ENV_FILE="${ENV_FILE:-$SCRIPT_DIR/.env}"
[[ "$ENV_FILE" != /* ]] && ENV_FILE="$(realpath "$ENV_FILE")"

if [ ! -f "$ENV_FILE" ]; then
    cp "$SCRIPT_DIR/.env.example" "$ENV_FILE"
    echo "[nexus/up.sh] criado $ENV_FILE — edite NEXUS_DIR, senhas e JWT_SECRET, depois rode de novo."
    exit 1
fi

# Carrega variaveis do .env (precisa de NEXUS_DIR e INSTANCE antes de chamar compose)
set -a
# shellcheck disable=SC1090
source "$ENV_FILE"
set +a

if [ -z "${NEXUS_DIR:-}" ] || [ ! -d "$NEXUS_DIR" ]; then
    echo "[nexus/up.sh] NEXUS_DIR invalido em $ENV_FILE: '${NEXUS_DIR:-vazio}'"
    echo "[nexus/up.sh] Aponte para o checkout do NexusAAC (ex: /home/<user>/projects/NexusAAC)"
    exit 1
fi

if [ ! -f "$NEXUS_DIR/docker-compose.yml" ]; then
    echo "[nexus/up.sh] $NEXUS_DIR/docker-compose.yml nao encontrado."
    echo "[nexus/up.sh] Confira NEXUS_DIR em $ENV_FILE."
    exit 1
fi

INSTANCE_NAME="${INSTANCE:-tibia-rust}"
PROJECT_NAME="nexus-${INSTANCE_NAME}"

# Default: up -d se nenhum sub-comando foi passado.
if [ $# -eq 0 ]; then
    set -- up -d
fi

cat <<EOF

==========================================================================
NexusAAC — instancia: ${INSTANCE_NAME}
--------------------------------------------------------------------------
  HTTP:    localhost:${WEB_HTTP_PORT:-8090}
  HTTPS:   localhost:${WEB_HTTPS_PORT:-8453}
  Site:    ${SITE_URL:-http://localhost:8090}

  Project: ${PROJECT_NAME}
  Stack:   ${NEXUS_DIR}
==========================================================================

EOF

# Modo "DB unificado" (opcional): backend usa o mariadb do stack do engine
# em vez do mariadb local. Ativado por:
#   - UNIFIED=1 explicito, OU
#   - presenca de ENGINE_DB_HOST/ENGINE_DB_NETWORK no .env
# Quando ativado, aplica docker-compose.unified.yml por cima do override.
COMPOSE_FILES=(
    -f "$NEXUS_DIR/docker-compose.yml"
    -f "$SCRIPT_DIR/docker-compose.override.yml"
)
if [ "${UNIFIED:-}" = "1" ] || { [ -n "${ENGINE_DB_HOST:-}" ] && [ -n "${ENGINE_DB_NETWORK:-}" ]; }; then
    echo "[nexus/up.sh] modo unificado: backend -> ${ENGINE_DB_HOST:-?}:${ENGINE_DB_PORT:-3306}/${ENGINE_DB_NAME:-?} (network ${ENGINE_DB_NETWORK:-?})"
    COMPOSE_FILES+=(-f "$SCRIPT_DIR/docker-compose.unified.yml")
fi

exec docker compose \
    --project-name "$PROJECT_NAME" \
    --project-directory "$NEXUS_DIR" \
    --env-file "$ENV_FILE" \
    "${COMPOSE_FILES[@]}" \
    "$@"
