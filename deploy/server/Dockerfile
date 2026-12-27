# syntax=docker/dockerfile:1.6
#
# Multi-stage build do Open Tibia Rust.
#
# Stage 1 (builder): rust:1.75-bookworm compila release binary.
# Stage 2 (runtime): debian-slim com binario + entrypoint que injeta config
#   via env vars antes de iniciar.
#
# Build context = raiz do projeto (../.. relativo a este arquivo).
# Compose passa o context correto via build.context em docker-compose.yml.
#
# Imagem final: ~80-100 MB.

# =============================================================================
# Stage 1 — Builder
# =============================================================================
FROM rust:bookworm AS builder

# Dependencias de build:
# - libssl-dev: para sqlx native-tls (caso seja habilitado por dep transitiva)
# - pkg-config: detecta libs no sistema
# build-essential ja vem em rust:bookworm
RUN apt-get update && apt-get install -y --no-install-recommends \
        libssl-dev \
        pkg-config \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /build

# Copia tudo do build context. .dockerignore filtra target/, .git/, data/, tools/, etc.
# Se quiser acelerar build pulando re-compilation de deps em cada mudanca, pode-se
# fazer cargo-chef ou cache-deps-first; por simplicidade comecamos sem.
COPY . .

# Compila release. Profile [profile.release] em Cargo.toml: lto + codegen-units=1.
# Build leva ~10-15 min na primeira vez (LTO completo). Subsequente, com cache
# do BuildKit, ~1-2 min para mudancas em src/.
#
# --mount=type=cache requer DOCKER_BUILDKIT=1 ou Docker 23.0+.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/build/target \
    cargo build --release --locked --bin open-tibia-rust && \
    cp /build/target/release/open-tibia-rust /build/open-tibia-rust.bin

# =============================================================================
# Stage 2 — Runtime
# =============================================================================
FROM debian:bookworm-slim AS runtime

# Runtime libs:
# - libssl3: openssl runtime
# - ca-certificates: validacao de certs em conexoes externas (Discord webhooks etc)
# - tini: init PID 1 para forwarding correto de SIGTERM
RUN apt-get update && apt-get install -y --no-install-recommends \
        libssl3 \
        ca-certificates \
        tini \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /app

# Binario compilado
COPY --from=builder /build/open-tibia-rust.bin /app/open-tibia-rust

# Config template — entrypoint copia para /app/config.lua e faz sed das vars.
# Usamos config.lua.dist (versionado) em vez de config.lua (gitignored — pode
# nao existir em fresh checkout/CI).
COPY config.lua.dist /app/config.lua.template

# Schema (init do MySQL pega via volume do compose, mas mantemos copia para inspecao)
COPY schema.sql /app/schema.sql

# Entrypoint que injeta MYSQL_HOST etc no config.lua
COPY deploy/server/entrypoint.sh /app/entrypoint.sh
RUN chmod +x /app/entrypoint.sh /app/open-tibia-rust

# Datapack NAO copiado: monta-se via volume em runtime.
# Volume esperado: /app/data e /app/data-otservbr-global

# Portas internas (sempre fixas; mapeamento host:container e via compose)
EXPOSE 7173 7171

# tini como PID 1 para handling correto de signals
ENTRYPOINT ["/usr/bin/tini", "--", "/app/entrypoint.sh"]
