# deploy/ — Quickstart

Stack Docker do Open Tibia Rust (server + MariaDB).

> **Documento canonico de design:** [INFRASTRUCTURE.md](INFRASTRUCTURE.md).
> **Roadmap geral do projeto:** [../plan.md](../plan.md).

---

## Pre-requisitos

- WSL2 (Ubuntu/Debian) ou Linux nativo
- Docker Engine 23+ com BuildKit (vem por padrao)
- ~5 GB livres em disco (imagens + volume MariaDB)

Validar:
```bash
docker version          # >= 23.0
docker compose version  # plugin v2
```

---

## Subir a primeira vez

```bash
cd /caminho/para/open-tibia-rust

# 1. Helper cria deploy/.env automatico se nao existir
./deploy/up.sh dev

# 2. Acompanhar logs
docker compose -p canary-dev logs -f open-tibia-rust
```

**Primeira execucao:** build do binario Rust leva ~10-15 min (LTO release).
Subsequentes ~1-2 min com cache do BuildKit.

Quando ver `Server listening on 0.0.0.0:7173` nos logs, conecte o OTClient em
`localhost:7273` (porta default do projeto, +100 do padrao).

---

## Comandos do dia-a-dia

```bash
# Subir
./deploy/up.sh dev

# Outro agente em paralelo (offset 200)
./deploy/up.sh agentA 200

# Logs
docker compose -p canary-dev logs -f open-tibia-rust
docker compose -p canary-dev logs -f mariadb

# Restart so do server (mantem DB)
docker compose -p canary-dev restart open-tibia-rust

# Rebuild apos mudanca em src/ ou Cargo.toml
./deploy/up.sh dev --build

# Shell no container
docker compose -p canary-dev exec open-tibia-rust bash
docker compose -p canary-dev exec mariadb mariadb -uroot -p canary

# Parar (preserva DB)
docker compose -p canary-dev down

# Reset COMPLETO (apaga volume MariaDB)
docker compose -p canary-dev down -v
```

---

## Portas (ver INFRASTRUCTURE.md §3)

| Servico | Host | Container |
|---------|-----:|----------:|
| Game | 7273 | 7173 |
| Status | 7271 | 7171 |
| MariaDB | 3406 | 3306 |

Padroes 7173/7171/3306 ficam livres para Canary C++ nativo Windows.

---

## Estrutura

```
deploy/
├── INFRASTRUCTURE.md       # documento de design
├── README.md               # este arquivo
├── docker-compose.yml      # stack base
├── .env.example            # template de vars
├── .env                    # gitignored — instancia local
├── up.sh                   # helper bash
├── server/
│   ├── Dockerfile          # multi-stage Rust → debian-slim
│   ├── entrypoint.sh       # injeta MYSQL_HOST etc no config.lua
│   └── .dockerignore
└── mysql/
    ├── README.md
    └── init/               # SQL custom adicional (seeds, opcional)
```

---

## Troubleshooting

**Build falha em `cargo build`:** verifique `cargo build --release` direto no
host. Se falha la, e bug de codigo, nao de Docker.

**MariaDB nao sobe:** `docker compose -p canary-dev logs mariadb`. Se diz
"unable to initialize", pode ter resto de volume corrompido. `down -v` e
recomeca.

**Server inicia mas nao loga player:** veja `docker compose logs open-tibia-rust`.
Provavelmente schema nao importou. Confirme: `docker compose exec mariadb
mariadb -uroot -p canary -e "SHOW TABLES;"` deve listar 24 tabelas.

**Conflito de porta no host:** outro processo (Canary C++ nativo?) usa a porta.
Mude o offset: `./deploy/up.sh dev 200` usa +200 em vez de +100.

**Quero conectar HeidiSQL/MySQL Workbench:** host `localhost`, porta `3406`,
usuario/senha do `deploy/.env`.

---

## Proximos marcos

- **M2:** `docker-compose.dev.yml` (mounts hot-reload), `docker-compose.test.yml`
  (network-only para CI)
- **M3:** healthchecks, restart policies, backup MariaDB, profile prod com TLS

Detalhes em [INFRASTRUCTURE.md §Proximos passos](INFRASTRUCTURE.md#proximos-passos)
e [../plan.md](../plan.md) Fase B/C.
