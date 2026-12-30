#!/bin/bash
# Starts a server with the world of the test cases, records the cases and stops it.
#
#   ./run.sh <server binary> <recording> [arguments of `test_harness record`]
#
# The server must be built with the packet trace: see README.md. The database `$HARNESS_DB`
# (default `harness`) is created again each time.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
server=$(realpath "$1")
out=$2
shift 2

database=${HARNESS_DB:-harness}
host=${HARNESS_DB_HOST:-127.0.0.1}
port=${HARNESS_DB_PORT:-3306}
password=${HARNESS_DB_PASSWORD:-}
# How to reach the database, such as `docker exec -i <container> mariadb -uroot -p...`.
sql=${HARNESS_SQL:-mysql -h"$host" -P"$port" -uroot -p"$password"}
game_port=${HARNESS_PORT:-7373}
harness=${HARNESS_BIN:-cargo run --release --quiet --manifest-path "$here/Cargo.toml" --}
harness+=" --cases $here/cases"

run=$(mktemp -d)
trap 'kill "${pid:-}" 2>/dev/null || true; for _ in $(seq 20); do kill -0 "${pid:-}" 2>/dev/null && sleep 0.5; done; kill -9 "${pid:-}" 2>/dev/null || true; [ -n "${HARNESS_KEEP:-}" ] && echo "$run" || rm -rf "$run"' EXIT
mkdir -p "$run/trace" "$run/data-global/world" "$run/data-global/npc" "$run/data"

# The datapack of the repository, without the creatures that walk around.
ln -s "$root"/data/* "$run/data/"
rm "$run/data/logs" && mkdir -p "$run/data/logs"
for entry in "$root"/data-global/*; do
	case ${entry##*/} in world | npc) ;; *) ln -s "$entry" "$run/data-global/" ;; esac
done
ln -s "$root"/data-global/world/* "$run/data-global/world/"
rm "$run"/data-global/world/world-{monster,npc}.xml
cp "$here"/world/world-{monster,npc}.xml "$run/data-global/world/"
cp "$here/world/creatures.lua" "$run/data-global/npc/"

setting() { sed -i -E "s|^$1 = .*|$1 = $2|" "$run/config.lua"; }
cp "$root/config.lua.dist" "$run/config.lua"
setting mysqlHost "\"$host\""
setting mysqlPort "$port"
setting mysqlPass "\"$password\""
setting mysqlDatabase "\"$database\""
setting loginProtocolPort $((game_port + 1))
setting gameProtocolPort "$game_port"
setting statusProtocolPort $((game_port + 1))
setting toggleSaveInterval false
setting startupDatabaseOptimization false
setting mysqlPoolSize 10
setting serverName '"OTServBR-Global"' # the name in the recordings

{
	echo "DROP DATABASE IF EXISTS $database; CREATE DATABASE $database; USE $database;"
	cat "$root/schema.sql"
	echo "UPDATE worlds SET port = $game_port;"
	$harness seed
} | $sql

(cd "$run" && PACKET_TRACE_DIR="$run/trace" exec "$server" >"$run/server.log" 2>&1) &
pid=$!
for _ in $(seq 240); do
	if (exec 3<>"/dev/tcp/127.0.0.1/$game_port") 2>/dev/null; then break; fi
	if ! kill -0 "$pid" 2>/dev/null; then tail -30 "$run/server.log"; exit 1; fi
	sleep 0.5
done
rm -rf "$out"
$harness record --address "127.0.0.1:$game_port" --trace "$run/trace" --out "$out" "$@"
