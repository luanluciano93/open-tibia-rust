#!/bin/bash
# Builds the Crystal Server that writes the packet trace.
#
#   ./build.sh <new or old work directory>
#
# Needs Docker, about 11 GB of memory and more than an hour the first time, because the
# libraries are compiled too. The binary is in <dir>/src/build/linux-release/bin/crystalserver.
set -euo pipefail
commit=bd77467a86b2ca79cf00df254fc768a04c67cbf8
patch=$(realpath "$(dirname "$0")/trace.patch")
mkdir -p "$1"
work=$(realpath "$1")

if [ ! -d "$work/src/.git" ]; then
	git clone -q https://github.com/zimbadev/crystalserver.git "$work/src"
	git -C "$work/src" checkout -q "$commit"
	git -C "$work/src" apply "$patch"
fi

cat >"$work/inside.sh" <<'INSIDE'
set -e
export DEBIAN_FRONTEND=noninteractive
apt-get update -q
apt-get install -yq --no-install-recommends cmake git unzip build-essential ca-certificates curl zip tar \
	pkg-config ninja-build autoconf automake libtool python3 linux-libc-dev bison flex
cd /w
git config --global --add safe.directory '*'
if [ ! -x vcpkg/vcpkg ]; then
	rm -rf vcpkg
	git clone -q https://github.com/microsoft/vcpkg.git
	git -C vcpkg checkout -q "$(sed -nE 's/.*"builtin-baseline": *"([0-9a-f]+)".*/\1/p' src/vcpkg.json)"
	./vcpkg/bootstrap-vcpkg.sh -disableMetrics
fi
mkdir -p vcpkg-cache
export VCPKG_ROOT=/w/vcpkg VCPKG_DEFAULT_BINARY_CACHE=/w/vcpkg-cache
cd src
cmake --preset linux-release -DOPTIONS_ENABLE_SCCACHE=OFF -DBUILD_TESTS=OFF
cmake --build --preset linux-release -j "${JOBS:-6}"
chown -R "$OWNER" /w
INSIDE
docker run --rm --cpus="${CPUS:-10}" --memory=11g --memory-swap=16g -e JOBS -e OWNER="$(id -u):$(id -g)" \
	-v "$work":/w ubuntu:24.04 bash /w/inside.sh
