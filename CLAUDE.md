# CLAUDE.md — Open Tibia Rust

Servidor Open Tibia em Rust. **Base C++ de referencia: [Crystal Server](https://github.com/zimbadev/crystalserver)** (protocolo 15.30).
O codigo foi portado do Canary (15.24), usa o protocolo 15.30 e esta sendo levado para o Crystal: ver
[docs/CRYSTAL_PORT.md](docs/CRYSTAL_PORT.md).
**187.020 LOC Rust, 297 arquivos, 5.529 scripts Lua.**

---

## Estado Atual (12/2026)

**Beta: codigo completo, validacao operacional pendente.** Codigo limpo, testado, byte-a-byte compativel com C++ Canary quando era 15.24; o 15.30 ainda nao foi validado contra o Crystal nem com o client oficial. Etapas 1 a 7 do porte para o Crystal feitas; faltam o datapack (8) e a validacao (9).

| Metrica | Valor |
|---------|-------|
| Build | `cargo build --release` — 0 warnings |
| Testes | **4.197 PASS / 0 FAIL** |
| Metodos Lua do Crystal | 1.389 de 1.390 |
| Cross-val byte-a-byte vs C++ Canary | 404/404 no 15.24; o 15.30 falta (etapa 9) |
| C2S packets | 106/106 |
| S2C variants | 70/70 |
| `unimplemented!()` no codigo | 0 |
| TODOs/FIXMEs residuais em codigo | 8 (nenhum bloqueante) |

**Operacional: validacao em curso.** Concluido:
- Docker multi-stage + docker-compose (deploy/server/, deploy/docker-compose.yml)
- CI/CD GitHub Actions (build + test + clippy + datapack-startup + coverage)
- Observabilidade: Prometheus exporter (deploy/observability/) + dashboards Grafana
- Estabilidade hardening: panic hook + mutex poison recovery + RUST_BACKTRACE=full
- Soak v6-v13: 200-400 bots, ate ~12h; SIGABRTs identificados e corrigidos (lua_mem leak, generateLootRoll, db.escapeString, players_online drift)

**Faltam:**
- Soak 24h+ continuo apos hardening v14 (validar fixes de 15-17/05)
- Stress 300+ bots concorrentes em ambiente de producao real
- Migrar uma copia do banco de um servidor real (a migracao foi testada com dados criados para isso)
- Pre-launch sign-off (`docs/launch_checklist.md`)

**Roadmap detalhado: [plan.md](plan.md).**

---

## Documentacao

```
CLAUDE.md (este arquivo)         — entrada, regras globais, ponteiros
plan.md                          — roadmap das proximas etapas
docs/CRYSTAL_PORT.md             — porte para o Crystal: diferencas, etapas, licenca
README.md                        — overview publico do projeto
AUDIT_FINAL.md                   — pendencias fora-de-escopo (false positives, ops)
docs/VALIDATION_PLAN.md          — 6 fases de validacao operacional (paridade C++)
docs/archive/                    — docs historicos (PROTOCOL_AUDIT.md)
src/rust/<modulo>/CLAUDE.md      — 16 docs por modulo (estrutura, gaps)
```

**Antes de implementar:**
1. Ler este arquivo (visao geral, regras)
2. Consultar `plan.md` (proximas etapas, prioridades)
3. Ler `src/rust/<modulo>/CLAUDE.md` do alvo
4. Ler codigo C++ de referencia (paths abaixo)
5. **Ler o codigo Rust atual primeiro** — muitos sistemas ja existem

**Apos cada mudanca significativa:**
1. `cargo build --release` (zero warnings obrigatorio)
2. Atualizar `src/rust/<modulo>/CLAUDE.md` (LOC, gaps resolvidos)
3. Atualizar `plan.md` se mudou prioridade ou fechou item

---

## Regras Globais

- **IGNORAR `oldProtocol`** — somente protocolo mais recente
- **Login via HTTP** (Znote AAC porta 80) — nao TCP 7171
- **API Lua, protocolo, schema MySQL, config.lua e OTBM/XML seguem o Crystal.** So mudar para igualar
  ao Crystal, dentro da etapa correspondente de `docs/CRYSTAL_PORT.md`
- **Comentario que cita Canary = trecho ainda nao comparado com o Crystal.** Trocar so apos conferir
- **Creditos do Canary em `AUTHORS.md` nao saem** — o codigo deriva dele
- **Sem `unsafe`** | **items.otb NAO necessario** — usar appearances.dat
- **Responder em pt-BR** | **Rodar servidor apos mudancas sem perguntar**
- **Erros Lua**: nunca esconder — sempre logar com arquivo, linha, stack trace

## Portas

| Servico | Porta |
|---------|-------|
| Game TCP | 7173 |
| Status | 7171 |
| MySQL | 3306 |
| HTTP Login (Znote AAC clientes nativos) | 80 |
| HTTP Login (nexus-login-server, deploy/login wrapper) | **7779** |

## Comandos

```bash
cargo build --release
RUST_LOG=info cargo run --release -- --config config.lua
cargo test --release    # 4.197 testes
```

## Estrutura

```
open-tibia-rust/
├── CLAUDE.md              — este arquivo
├── plan.md                — roadmap
├── README.md              — overview
├── AUDIT_FINAL.md         — snapshot de status (audit fora-de-escopo)
├── docs/archive/          — docs historicos
├── Cargo.toml/lock        — build Rust
├── config.lua(.dist)      — configuracao do servidor
├── schema.sql             — schema MySQL (muda so junto com data/migrations/)
├── data/                  — datapack principal
├── data-otservbr-global/  — datapack global
├── deploy/
│   ├── server/            — Dockerfile multi-stage do engine Rust
│   ├── docker-compose.yml — stack engine + MySQL (multi-instancia)
│   ├── nexus/             — wrapper docker do NexusAAC (site/AAC)
│   └── login/             — wrapper docker do nexus-login-server (login HTTP)
├── tools/
│   ├── fuzz/              — protocol fuzzer (cargo-fuzz)
│   ├── lua_audit/         — auditoria de bindings Lua
│   ├── stress_test/       — bot pool tokio
│   └── test_harness/      — replay harness vs C++ Canary
└── src/
    ├── config/            — 2 arquivos C++ (include_str! no compile)
    └── rust/              — 297 arquivos, 187.020 linhas
```

### Deploy auxiliar (Docker)

Dois wrappers acompanham o engine. Cada um consome um checkout upstream
compartilhado, multi-instancia (project-name + porta parametrizadas via `.env`).

| Wrapper | Upstream | Funcao | Porta default (host) |
|---------|----------|--------|---------------------:|
| [`deploy/nexus/`](deploy/nexus/README.md) | [NexusAAC](https://github.com/luanluciano93/NexusAAC) | Site + AAC + admin (Node/React + nginx + mariadb + redis) | 8090 / 8453 |
| [`deploy/login/`](deploy/login/README.md) | [nexus-login-server](https://github.com/luanluciano93/nexus-login-server) | Login HTTP/JSON em Go (substitui login.php) | 7779 |

Multi-instancia: ambos suportam rodar dev + staging em paralelo via `INSTANCE`
distinto + porta diferente no `.env`. O login se integra opcionalmente a
network do NexusAAC (`NEXUS_NETWORK`) para alcancar `mariadb` por DNS interno.

### Modulos Rust

| Modulo | LOC | Funcao Principal |
|--------|----:|-----------------|
| `lua/` | 41.776 | VM Lua, classes dos scripts, eventos |
| `game/` | 59.689 | `GameWorld` e um arquivo por sistema do jogo |
| `server/` | 25.300 | TCP, login, status, parse C2S (106), send S2C (70) |
| `creatures/` | 20.614 | Player, Monster, NPC, Roda, Bestiario, forja, prey |
| `items/` | 8.018 | Item, Container, ItemType, itens em bytes |
| `io/` | 7.666 | OTBM, XML, appearances.dat, spawns |
| `database/` | 7.544 | Consultas async, migracoes, gravacao do progresso, copia do banco |
| `world/` | 4.819 | Map, Tile, itens do chao, A* pathfinding, Houses |
| `network/` | 2.131 | OutputMessage, NetworkMessage buffers |
| `enums/` | 1.600 | Enums (combat, creature, item, player) |
| `utils/` | 1.442 | Position, Direction, constants |
| `crypto/` | 1.370 | XTEA, RSA, SHA1, Argon2id PHC |
| `config/` | 1.311 | config.lua parser |
| `protobuf/` | 1.205 | appearances.dat structs |
| `metrics/` | 1.098 | ServerMetrics + histograma + Prometheus exporter |
| `combat/` | 250 | Areas e sorteios do combate |

## Protocolo de Rede

```
Client -> TCP (7173) -> [Header 2B][Checksum 4B][XTEA decrypt]
  -> [zlib decompress] -> [Opcode 1B][Data]
  -> parse.rs -> game_loop.rs -> game.rs -> send.rs -> Client
```

| Parametro | Valor |
|-----------|-------|
| XTEA | 128-bit, 32 rounds, delta 0x61C88647 |
| Compressao | zlib raw (window -15), threshold >= 128 bytes |
| Checksum | Adler32 (login), sequence counter (game) |
| addDouble | precision(u8) + ((value * 10^precision) + 0x7FFFFFFF) as u32 |

## Constantes

| Constante | Valor |
|-----------|-------|
| Server tick | 50ms (20 ticks/s) |
| Decay | 250ms (4 buckets) |
| Auto-save | 10 min |
| Lua GC | 10 min (incremental) |

## Tooling

| Ferramenta | Pasta | Uso |
|-----------|-------|-----|
| Test harness | `tools/test_harness/` | Record-replay byte-a-byte (404 cases, gravados contra o C++ Canary) |
| Stress test | `tools/stress_test/` | Bot pool tokio, metricas (latencia, RSS, throughput) |
| Lua audit | `tools/lua_audit/` | Scan + run de bindings via talkaction `/test_lua_bindings` |
| Fuzz | `tools/fuzz/` | cargo-fuzz no parser C2S (4 modos: dumb/opcode/mutation/mix) |

## Referencias C++

| Projeto | Caminho | Uso |
|---------|---------|-----|
| **Crystal Server** | `../crystalserver/` | **Base de referencia.** Comparar logica server, validar handlers C2S/S2C |
| **Canary C++** | `../canary-cpp/` | So para entender a origem de um trecho ainda nao portado |
| **TibiaTrace** | `../TibiaTrace/` | Sniffer; arquivos `.oxr`. Sempre que houver duvida sobre bytes em pacotes |
| **OTClient** | `../otclient/` | O que o client espera receber |

### Regras de uso do TibiaTrace

- **Arquivos `.oxr`** sao formato proprietario binario (header `OXR1` + frames com timestamps). Para parsear: consultar `SessionRecorder` em `TibiaTrace/src/`.
- **Logs `.log` em `TibiaTrace/build/.../Release/logs/`** mostram parse errors em texto plain com offset, opcode, bytes hex/ASCII.
- **Em duvida sobre bytes em pacotes** (ordem de leitura, tamanho de campo, opcode desconhecido, encoding): verificar **primeiro** no codigo do TibiaTrace em `src/parser/`, `src/protocol/`, `include/`.

## Historico

Detalhes de sessoes 1-73 estao em `git log`. Nao manter timeline acumulada em docs:
a fonte da verdade e o codigo + commits. Pendencias fora-de-escopo consolidadas
em `AUDIT_FINAL.md`.
