#!/bin/bash
#
# Open Tibia Rust — helper para subir uma instancia.
#
# Uso:
#   ./deploy/up.sh                       # default: instancia "dev", offset +100
#   ./deploy/up.sh dev                   # explicito
#   ./deploy/up.sh agentA 200            # outro nome + offset +200
#   ./deploy/up.sh dev --build           # offset 100 + rebuild da imagem
#   ./deploy/up.sh dev --dev             # aplica docker-compose.dev.yml override
#   ./deploy/up.sh dev --dev --build     # dev + rebuild
#
# Cada instancia tem project-name, network e volume de dados isolados.
# Portas no host = PORT_BASE + OFFSET. Internas dos containers nunca mudam.

set -euo pipefail

INSTANCE=${1:-dev}
shift || true

# Segundo arg: se for numerico, e o offset; senao, vai para EXTRA_ARGS
if [[ "${1:-}" =~ ^[0-9]+$ ]]; then
    OFFSET=$1
    shift
else
    OFFSET=100
fi

# Detecta --dev para aplicar override correspondente
COMPOSE_FILES=("-f" "docker-compose.yml")
EXTRA_ARGS=()
DEV_MODE=false
for arg in "$@"; do
    case "$arg" in
        --dev)
            DEV_MODE=true
            COMPOSE_FILES+=("-f" "docker-compose.dev.yml")
            ;;
        *)
            EXTRA_ARGS+=("$arg")
            ;;
    esac
done

# Calcula portas finais
PORT_GAME=$((7173 + OFFSET))
PORT_STATUS=$((7171 + OFFSET))
PORT_MYSQL=$((3306 + OFFSET))

# Caminho do diretorio deste script
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PROJECT_ROOT="$(dirname "$SCRIPT_DIR")"

# .env e source de senhas/datapack path. Se nao existe, copia do template.
ENV_FILE="$SCRIPT_DIR/.env"
if [ ! -f "$ENV_FILE" ]; then
    echo "[up.sh] $ENV_FILE nao existe — copiando de .env.example"
    cp "$SCRIPT_DIR/.env.example" "$ENV_FILE"
    echo "[up.sh] EDITE $ENV_FILE para mudar senhas (MYSQL_ROOT_PASSWORD, MYSQL_PASSWORD)"
fi

# Sobrescreve INSTANCE e portas baseado nos args (sem editar .env)
export INSTANCE
export PORT_GAME
export PORT_STATUS
export PORT_MYSQL

MODE_LABEL="base"
$DEV_MODE && MODE_LABEL="dev (hot-reload Lua, RUST_LOG=debug)"

cat <<EOF

==========================================================================
Open Tibia Rust — instancia: ${INSTANCE} | modo: ${MODE_LABEL}
--------------------------------------------------------------------------
  Game TCP:  localhost:${PORT_GAME}      (interno: 7173)
  Status:    localhost:${PORT_STATUS}    (interno: 7171)
  MySQL:     localhost:${PORT_MYSQL}     (interno: 3306)

  Project:   canary-${INSTANCE}
  Network:   canary-${INSTANCE}_default
  Volume:    canary-${INSTANCE}_mysql_data
==========================================================================

EOF

cd "$SCRIPT_DIR"

# project-name vem do --project-name (override do "name:" no compose)
docker compose \
    --project-name "canary-${INSTANCE}" \
    --env-file .env \
    "${COMPOSE_FILES[@]}" \
    up -d "${EXTRA_ARGS[@]}"

echo ""
echo "[up.sh] OK. Para acompanhar logs:"
echo "  docker compose -p canary-${INSTANCE} logs -f open-tibia-rust"
echo ""
echo "[up.sh] Para parar:"
echo "  docker compose -p canary-${INSTANCE} down"
echo ""
echo "[up.sh] Para resetar DB (APAGA volume):"
echo "  docker compose -p canary-${INSTANCE} down -v"
