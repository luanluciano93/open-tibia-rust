---
name: tibia-rust-session
description: >
  Use this skill to start a new development session on the Open Tibia Rust server (C++ reference: Crystal Server).
  TRIGGER when: the user says "continue development", "next session", "tibia rust",
  "open tibia rust", "crystal", "continue o servidor", "proxima sessao", "vamos continuar",
  or any reference to working on the OT server Rust project.
  This skill loads full project context, reads progress tracking, and presents
  prioritized tasks. Use it at the START of every conversation about this project.
---

# Tibia Rust Session Startup

You are continuing development on **Open Tibia Rust** — an Open Tibia server in Rust. The C++ reference is Crystal Server; the current code was ported from Canary and is being moved to Crystal (see `docs/CRYSTAL_PORT.md`).
The project is at the repository root.

## Step 1: Load Context

Read these files IN PARALLEL to understand current state:

1. `PROGRESS.md` (raiz do projeto) — metricas, cobertura, historico de sessoes
2. `NEXT_SESSION_PROMPT.md` (raiz do projeto) — prioridades detalhadas para esta sessao
3. `CLAUDE.md` (raiz do projeto) — regras do projeto, estrutura, comandos
4. Memory files em `~/.claude/projects/<projeto>/memory/`

## Step 2: Quick Health Check

Run these commands in parallel to verify server state:

```bash
# Verify it compiles
cargo build --release 2>&1 | tail -5

# Count current lines
find src/rust -name "*.rs" | xargs wc -l | tail -1

# Check last commit
git log --oneline -3
```

## Step 3: Present Status

Respond in **pt-BR** with a concise summary:
- Linhas de Rust, scripts Lua, erros
- Estimativa global de completude
- O que foi feito na ultima sessao
- TOP 3 prioridades para ESTA sessao (baseado no NEXT_SESSION_PROMPT.md)
- Pergunte ao usuario qual prioridade atacar

## Step 4: Development Loop

Once the user picks a task:

1. **Sempre ler o codigo Rust atual ANTES de implementar** — muitos sistemas ja existem parcialmente
2. **Usar agentes paralelos**: um lendo o C++ de referencia, outro analisando o Rust existente
3. **Compilar apos cada feature**: `cargo build --release`
4. **Rodar o servidor**: `RUST_LOG=info cargo run --release -- --config config.lua`
5. **Validar**: 5203+ scripts, 0 runtime errors esperado
6. **Atualizar PROGRESS.md** com resultados

## Rules (from CLAUDE.md)

- Respond in pt-BR
- Run server after changes without asking
- Ignore oldProtocol — newest protocol only
- Login via HTTP (port 80), NOT TCP 7171
- No `unsafe` code
- Lua API, network protocol, MySQL schema, config.lua and OTBM/XML follow Crystal Server: change them only to match it

## Reference Projects

- **Crystal Server (C++ reference)**: `../crystalserver/`
- **TibiaTrace**: `../TibiaTrace/`
- **OTClient**: `../otclient/`

## Build Commands

```bash
cargo build --release
RUST_LOG=info cargo run --release -- --config config.lua
```

Ports: Game 7173 | Status 7171 | MySQL 3306 | HTTP Login 80
