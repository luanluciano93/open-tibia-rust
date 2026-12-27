# INFRASTRUCTURE.md — Open Tibia Rust

Documento canonico de infraestrutura do projeto. Toda decisao operacional
(Docker, portas, network, agentes paralelos, integracao com AAC externo) e
mantida aqui.

> **Status:** documento de design, nada implementado ainda. Implementacao em
> M1 (ver [Proximos passos](#proximos-passos)).

---

## Sumario

1. [Visao geral](#1-visao-geral)
2. [Topologia](#2-topologia)
3. [Esquema de portas](#3-esquema-de-portas)
4. [Estrutura de pastas](#4-estrutura-de-pastas)
5. [AAC em repo separado](#5-aac-em-repo-separado)
6. [Como rodar — 5 cenarios](#6-como-rodar--5-cenarios)
7. [Workflow GitHub Desktop](#7-workflow-github-desktop)
8. [Workflow agentes paralelos](#8-workflow-agentes-paralelos)
9. [Variaveis de ambiente](#9-variaveis-de-ambiente)
10. [Decisoes de design](#10-decisoes-de-design)
11. [Proximos passos](#proximos-passos)

---

## 1. Visao geral

Este projeto e o **servidor de jogo**. A stack do projeto sobe **2 containers**:

- `open-tibia-rust` — o servidor de jogo (binario Rust)
- `mysql` — banco de dados

O **site/AAC** mora num repo separado (ver §5). Ele se conecta no MySQL exposto
por este projeto via porta de host.

Tudo orquestrado por **Docker Compose**. Nao usamos Kubernetes — para dev local
+ staging single-host, compose e mais simples e suficiente.

---

## 2. Topologia

```
┌─────────────────────────────────────────────────────────────────┐
│                         HOST (Windows)                          │
│                                                                 │
│  Canary C++ nativo (existente, em outro projeto)                │
│    └─ ouve 7173, 7171, 3306 (PADROES)                          │
│                                                                 │
│  ┌───────────────────────────────────────────────────────────┐  │
│  │            Docker Desktop / docker-compose                │  │
│  │                                                           │  │
│  │  network: canary-${INSTANCE}_default                      │  │
│  │                                                           │  │
│  │   ┌──────────────────┐         ┌─────────────────────┐    │  │
│  │   │  open-tibia-rust │         │      mysql 8.0      │    │  │
│  │   │                  │─────────▶│                    │    │  │
│  │   │  ouve internam.: │         │  ouve internam.:    │    │  │
│  │   │   7173 (game)    │         │   3306              │    │  │
│  │   │   7171 (status)  │         │                     │    │  │
│  │   └────────┬─────────┘         └──────────┬──────────┘    │  │
│  │            │                              │                │  │
│  └────────────┼──────────────────────────────┼────────────────┘  │
│               │                              │                   │
│       expose 7273 (host)             expose 3406 (host)          │
│       expose 7271 (host)                                         │
│               │                              │                   │
│               ▼                              ▼                   │
│         Client Tibia                   Site/AAC + tools          │
│       (otclient/cipsoft)             (HeidiSQL, MySQL Workbench) │
│                                                                  │
└──────────────────────────────────────────────────────────────────┘
```

Pontos-chave:
- **Internamente** (dentro da network Docker), os containers usam portas padrao
  do Canary (7173/7171/3306). Nao precisamos mudar `config.lua`.
- **Externamente** (no host), o mapeamento e +100 (7273/7271/3406). Isso evita
  conflito com Canary C++ nativo em Windows usando portas padrao.
- O AAC (repo separado) conecta no MySQL via `localhost:3406` ou via network
  Docker compartilhada.

---

## 3. Esquema de portas

### Padroes do Tibia (NAO usadas pelo projeto Rust)

Reservadas para o Canary C++ nativo que voce ja tem em Windows.

| Servico | Porta padrao | Quem usa |
|---------|-------------:|----------|
| Game TCP | 7173 | Canary C++ nativo |
| Status | 7171 | Canary C++ nativo |
| MySQL | 3306 | Canary C++ nativo / MySQL Windows |
| HTTP login (AAC) | 80 | Site nativo |

### Faixa do projeto (offset +100, instancia "dev")

| Servico | Host (externo) | Container (interno) |
|---------|---------------:|--------------------:|
| Game TCP | **7273** | 7173 |
| Status | **7271** | 7171 |
| MySQL | **3406** | 3306 |

A porta INTERNA do container nunca muda — `config.lua` continua apontando para
7173/3306. Apenas o **mapeamento host:container** varia por instancia.

### Offsets para agentes paralelos

Cada agente/worktree usa seu proprio offset, em multiplos de 100:

| Instancia | Offset | Game | Status | MySQL |
|-----------|-------:|-----:|-------:|------:|
| `dev` (default) | +100 | 7273 | 7271 | 3406 |
| `agentA` | +200 | 7373 | 7371 | 3506 |
| `agentB` | +300 | 7473 | 7471 | 3606 |
| `agentC` | +400 | 7573 | 7571 | 3706 |
| `test-ci` | +900 | 8073 | 8071 | 4206 |

Reserva +900 para CI/automacao, +100..+800 para uso interativo.

### Conectando o client em uma instancia especifica

OTClient tem `clients.lua` ou `servers.xml` configuravel. Crie um perfil por
instancia:

```lua
-- otclient/clients.lua
{ name = "Open Tibia Rust dev",     host = "localhost", port = 7273 },
{ name = "Open Tibia Rust agentA",  host = "localhost", port = 7373 },
{ name = "Canary C++ nativo",   host = "localhost", port = 7173 },
```

---

## 4. Estrutura de pastas

```
open-tibia-rust/
├── src/, data/, tools/, etc            (mantido)
├── Cargo.toml, config.lua, schema.sql  (mantido — usados pelo Dockerfile)
│
└── deploy/                              ← TUDO de infra mora aqui
    ├── INFRASTRUCTURE.md               (este arquivo)
    ├── README.md                       (quickstart curto)
    │
    ├── docker-compose.yml              (stack base — server + mysql)
    ├── docker-compose.dev.yml          (override: volumes + hot-reload)
    ├── docker-compose.test.yml         (override: network-only, sem expor)
    │
    ├── .env.example                    (template de env vars)
    ├── .env                            (gitignored — instancia local)
    │
    ├── up.sh                           (helper bash)
    ├── up.ps1                          (helper PowerShell)
    │
    ├── server/
    │   ├── Dockerfile                  (Rust multi-stage build)
    │   └── .dockerignore
    │
    └── mysql/
        └── init/
            └── 01-schema.sql           (symlink ou copy de ../../schema.sql)
```

Tudo de infra contido em `deploy/`. GitHub Desktop mostra mudancas claramente
agrupadas: alterou Dockerfile? aparece em `deploy/server/`. Alterou compose?
aparece em `deploy/`.

---

## 5. AAC em repo separado

### Decisao

O AAC (site) **NAO mora neste repo**. Razoes:

- AAC e servidor evoluem em ritmos diferentes (releases independentes)
- AAC e PHP, servidor e Rust — ferramentas, lints, CI distintos
- Mistura prejudica ownership (quem faz code review do que?)

### Como acompanhar AMBOS no GitHub Desktop

GitHub Desktop suporta multiplos repos abertos simultaneamente.

Setup uma vez:
1. Clone o repo do AAC em outra pasta (ex: `../tibia-aac`)
2. No GitHub Desktop: `File` → `Add Local Repository` → seleciona a pasta do AAC
3. Sidebar superior esquerda mostra **dropdown** com `open-tibia-rust` e `tibia-aac`
4. Trocar entre eles e 1 clique. Cada um mantem seu proprio histórico de commits.

Workflow:
- Mudanca no servidor Rust → commita no `open-tibia-rust`
- Mudanca no AAC → commita no `tibia-aac`
- Sem cruzamento, sem submodulo, sem complicacao

### Como subir AMBOS via Docker

Duas opcoes:

**Opcao A — Compose separado, network compartilhada (recomendado):**

O AAC tem seu proprio `deploy/docker-compose.yml`. Ele declara:

```yaml
services:
  aac-web:
    # ...
networks:
  default:
    name: canary-dev_default     # mesma network do servidor
    external: true
```

Ordem para subir:
```bash
cd ../open-tibia-rust && ./deploy/up.sh dev      # 1) sobe servidor + mysql
cd ../tibia-aac && docker compose up -d     # 2) sobe AAC, ja conecta no mysql
```

**Opcao B — Stack unica (avancado):**

Criar `open-tibia-rust/deploy/docker-compose.full.yml` que use `extends:` ou
`include:` apontando para o compose do AAC. Mais frigil, **nao recomendado** ate
M3.

---

## 6. Como rodar — 5 cenarios

| Cenario | Stack | Comando |
|---------|-------|---------|
| **Dev solo + client real** | `dev` (offset +100) | `./deploy/up.sh dev` ou `.\deploy\up.ps1 dev` |
| **2 agentes em paralelo** | `dev` + `agentA` | em 2 worktrees: `./deploy/up.sh dev` e `./deploy/up.sh agentA` |
| **Unit tests** (no host) | nenhuma | `cargo test --release` (nao precisa de Docker) |
| **test_harness vs Canary C++** | `test-X` (network-only) | `docker compose -p test-X -f deploy/docker-compose.test.yml up --abort-on-container-exit` |
| **Stress 100/300 bots** | `stress-X` (network-only) | similar ao acima, com servico `stress-test` no compose |

### Comandos do dia-a-dia

```bash
# Subir
./deploy/up.sh dev

# Logs
docker compose -p canary-dev logs -f open-tibia-rust

# Reiniciar so o servidor (rebuild + restart)
docker compose -p canary-dev up -d --build open-tibia-rust

# Reset DB (CUIDADO — apaga volume)
docker compose -p canary-dev down -v

# Parar (preserva volumes)
docker compose -p canary-dev down

# Shell no container
docker compose -p canary-dev exec open-tibia-rust bash
docker compose -p canary-dev exec mysql mysql -uroot -p canary
```

---

## 7. Workflow GitHub Desktop

### Acompanhar mudancas

A separacao por pasta deste projeto faz com que cada commit caia em **uma area**:

| Pasta | O que e |
|-------|---------|
| `src/` | Codigo Rust |
| `data/`, `data-otservbr-global/` | Datapack Lua |
| `deploy/` | Docker, MySQL init, scripts de infra |
| `tools/` | Fuzz, stress, harness, lua_audit |
| raiz | `Cargo.toml`, `config.lua`, `schema.sql`, docs (`CLAUDE.md`, `plan.md`, `README.md`) |

GitHub Desktop mostra mudancas agrupadas. Um PR que so mexe em `deploy/` e
visualmente separado de um que so mexe em `src/`.

### Convencao de mensagem de commit (sugestao)

```
[area] descricao curta

[server]   src/rust/, Cargo.toml
[lua]      data/
[infra]    deploy/
[tools]    tools/
[docs]     *.md, docs/
[config]   config.lua, schema.sql
```

Nao e regra, e ajuda muito a varrer o histórico.

### Multi-repo (AAC + servidor)

Sidebar superior do GitHub Desktop mostra dropdown com todos os repos abertos.
Para alternar: 1 clique. Para ver mudancas pendentes nos 2: alternar entre eles
ou usar `git status` no terminal de cada um.

---

## 8. Workflow agentes paralelos

### Layout proposto

Cada agente trabalha em **um worktree dedicado** dentro do mesmo repo:

```
../
├── open-tibia-rust\                          ← worktree principal (instancia "dev")
├── open-tibia-rust-agentA\                   ← git worktree, instancia "agentA"
├── open-tibia-rust-agentB\                   ← git worktree, instancia "agentB"
└── tibia-aac\                           ← outro repo (AAC)
```

Cada worktree tem seu proprio `.env` com offset distinto. Cada um sobe seu
proprio stack:

```bash
cd open-tibia-rust          && ./deploy/up.sh dev      # +100
cd open-tibia-rust-agentA   && ./deploy/up.sh agentA   # +200
cd open-tibia-rust-agentB   && ./deploy/up.sh agentB   # +300
```

3 stacks completas rodando, **zero conflito de portas**, volumes/networks/dbs
isolados (project-name diferente).

### Criando worktrees

```bash
cd open-tibia-rust
git worktree add ../open-tibia-rust-agentA -b agent-A main
git worktree add ../open-tibia-rust-agentB -b agent-B main
```

Quando agente terminar:
```bash
git worktree remove ../open-tibia-rust-agentA
git branch -D agent-A   # se quiser apagar a branch também
```

### Visibilidade no GitHub Desktop

Cada worktree e tratado como **outro repo** pelo GitHub Desktop. Adicione todos
em `File → Add Local Repository`. Voce ve simultaneamente:

- Commits que o agente A esta fazendo na branch `agent-A`
- Commits que o agente B esta fazendo na branch `agent-B`
- Seus proprios commits na `main`

Quando agente termina, voce abre PR ou merge direto pela main.

---

## 9. Variaveis de ambiente

`deploy/.env.example` (commitado):

```bash
# Identificador da instancia. Vira project-name do compose: canary-${INSTANCE}
INSTANCE=dev

# Portas no HOST (mapeadas para 7173/7171/3306 internas)
PORT_GAME=7273
PORT_STATUS=7271
PORT_MYSQL=3406

# MySQL
MYSQL_ROOT_PASSWORD=changeme
MYSQL_DATABASE=canary
MYSQL_USER=canary
MYSQL_PASSWORD=changeme

# Logging do server
RUST_LOG=info

# Datapack a usar (em deploy/docker-compose.dev.yml monta como volume)
DATAPACK_PATH=../data
```

`deploy/.env` (gitignored, copia local):
- Cada worktree tem o seu
- Modificacoes nao versionadas (pois cada agente tem porta diferente)

`up.sh` simplifica passando `INSTANCE` e `OFFSET`:

```bash
./deploy/up.sh dev          # offset 100, instancia "dev"
./deploy/up.sh agentA 200   # offset 200
```

---

## 10. Decisoes de design

| Decisao | Por que |
|---------|---------|
| Docker Compose, nao Kubernetes | Single-host dev/staging; compose e mais simples, suficiente |
| Faixa +100 nas portas | Voce usa padroes 7173/7171/3306 no Canary C++ nativo Windows; +100 e fácil de lembrar |
| Mapeamento host:container variavel | Portas internas fixas em 7173/3306 (config.lua nao muda); externas variam por instancia |
| AAC fora do repo | Acoplamento ruim — releases independentes, ferramentas distintas |
| MySQL exposto no host | AAC e ferramentas (HeidiSQL, MySQL Workbench) precisam acessar |
| Worktrees + project-name | Isolamento total entre agentes paralelos sem complicacao |
| Compose `dev`/`test` overrides | Dev tem volumes hot-reload, test e network-only para CI |
| Multi-stage Dockerfile Rust | Imagem final pequena (~50 MB) sem toolchain |
| MySQL init via `/docker-entrypoint-initdb.d/` | Schema importado automaticamente no primeiro boot |
| `.env` gitignored, `.env.example` commitado | Senhas e ports locais nao vazam, template versionado |

---

## Proximos passos

Implementacao em **M1 (Stack local subindo)**, ordem sugerida:

| # | Tarefa | Saida | Effort |
|---|--------|-------|--------|
| 1 | `deploy/.env.example` | Template de variaveis | XS |
| 2 | `deploy/server/Dockerfile` (multi-stage Rust) | Imagem do server compila | M |
| 3 | `deploy/server/.dockerignore` | Build context enxuto | XS |
| 4 | `deploy/mysql/init/01-schema.sql` | Symlink/copy de `../../schema.sql` | XS |
| 5 | `deploy/docker-compose.yml` | 2 services: open-tibia-rust + mysql | S |
| 6 | `deploy/up.sh` + `deploy/up.ps1` | Helper de subir com offset | S |
| 7 | `.gitignore` raiz: ignorar `deploy/.env` | Senhas locais nao vazam | XS |
| 8 | `deploy/README.md` | Quickstart curto, aponta para este doc | XS |
| 9 | Smoke test: `./deploy/up.sh dev` sobe stack | Server escutando :7273, MySQL com schema | — |

**M2** adiciona overrides:

| # | Tarefa |
|---|--------|
| 10 | `deploy/docker-compose.dev.yml` — volumes hot-reload de `data/`, `config.lua` |
| 11 | `deploy/docker-compose.test.yml` — sem expor portas, network-only |
| 12 | `up.sh --test` modo |

**M3** adiciona produc/observabilidade (opcional, ver `plan.md` Fase C):

| # | Tarefa |
|---|--------|
| 13 | Healthchecks em todos services |
| 14 | Restart policies (`unless-stopped`) |
| 15 | Backup MySQL automatizado (cron container ou sidecar) |
| 16 | Prometheus + Grafana (compose adicional) |
| 17 | Profile `prod` com TLS opcional |

Cada item e um commit pequeno, focado, fácil de revisar pelo GitHub Desktop.
