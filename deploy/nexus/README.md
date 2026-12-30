# deploy/nexus/ — NexusAAC integration (tibia-rust)

> **Depende de repositorio privado do mantenedor.** Sem acesso a ele, use outro login HTTP compativel com o Crystal.

Wrapper que sobe o **NexusAAC**
(site/AAC) consumindo um checkout **compartilhado** entre projetos, com
isolamento total por instancia (containers, volumes, networks, portas).

> Desde o commit `a5c3100` do NexusAAC, o `docker-compose.yml` upstream ja e
> multi-instancia nativamente: sem `container_name:` hardcoded e portas do
> nginx parametrizadas via `WEB_HTTP_PORT` / `WEB_HTTPS_PORT`. Este folder
> mantem apenas um wrapper conveniente + override opcional para forcar nomes
> deterministicos de container.

---

## Pre-requisitos

- **Docker Compose v2** (qualquer versao recente — nao precisa mais de v2.20+)
- Checkout do **NexusAAC** em algum diretorio acessivel (default: `~/projects/NexusAAC`)
- WSL2 ou Linux nativo

---

## Subir a primeira vez

```bash
# 1. Copia o template (cria .env automaticamente se nao existir).
./deploy/nexus/up.sh
# A primeira execucao apenas cria deploy/nexus/.env e sai.

# 2. EDITE deploy/nexus/.env:
#    - NEXUS_DIR: caminho absoluto do checkout NexusAAC
#    - DB_PASSWORD, DB_APP_PASSWORD, REDIS_PASSWORD: senhas
#    - JWT_SECRET: string aleatoria longa
#    - WEB_HTTP_PORT, WEB_HTTPS_PORT: ajuste se houver conflito (default 8090/8453)

# 3. Sobe o stack
./deploy/nexus/up.sh up -d

# 4. Acompanhar logs
./deploy/nexus/up.sh logs -f backend
```

Quando os healthchecks ficarem verdes, abra `http://localhost:${WEB_HTTP_PORT}` no navegador.

---

## Convencao de portas (multi-ecossistema)

Para manter as 3 instancias coexistindo no mesmo host sem colidir, o README do
NexusAAC reserva o seguinte range:

| Ecossistema   | HTTP | HTTPS | INSTANCE       |
|---------------|------|-------|----------------|
| **tibia-rust** | **8090** | **8453** | **`tibia-rust`** |

Se mudar `WEB_HTTP_PORT` aqui, atualize tambem `SITE_URL` e `VITE_API_URL` em
conjunto (sao usados pelo bundle do frontend e pelo CORS do backend).

---

## Comandos do dia-a-dia

Tudo apos `up.sh` e repassado direto pro `docker compose`:

```bash
# Status
./deploy/nexus/up.sh ps

# Logs
./deploy/nexus/up.sh logs -f backend
./deploy/nexus/up.sh logs -f nginx

# Shell em um servico
./deploy/nexus/up.sh exec mariadb sh
./deploy/nexus/up.sh exec backend sh

# Restart de um servico
./deploy/nexus/up.sh restart backend

# Parar (preserva volumes)
./deploy/nexus/up.sh down

# Reset COMPLETO (apaga volume mariadb + redis)
./deploy/nexus/up.sh down -v
```

---

## Multi-instancia adicional

Para rodar **mais** de uma instancia em paralelo (ex: dev + staging do proprio
tibia-rust):

1. Crie um segundo `.env` ao lado:
   ```bash
   cp deploy/nexus/.env deploy/nexus/.env.staging
   ```
2. No segundo `.env`, ajuste:
   ```
   INSTANCE=tibia-rust-staging
   WEB_HTTP_PORT=8091
   WEB_HTTPS_PORT=8454
   SITE_URL=http://localhost:8091
   VITE_API_URL=http://localhost:8091/api
   ```
3. Suba apontando o helper para esse env (rodar com `ENV_FILE=`):
   ```bash
   ENV_FILE=deploy/nexus/.env.staging ./deploy/nexus/up.sh up -d
   ```

Resultado: containers `nexus-tibia-rust-*` e `nexus-tibia-rust-staging-*` rodando
lado a lado em portas diferentes, com volumes/DBs totalmente isolados.

---

## Troubleshooting

**`no configuration file provided: not found`** — `NEXUS_DIR` em `.env` esta errado. Aponte para o diretorio que contem `docker-compose.yml` do NexusAAC.

**Conflito de porta** — outro processo (web nativo? outra instancia?) usa `WEB_HTTP_PORT`. Mude para outra porta no `.env` e atualize `SITE_URL`/`VITE_API_URL` em conjunto.

**Backend nao alcanca DB** — confira que `MARIADB_*` no upstream estao recebendo as vars do `.env` (ex: `./deploy/nexus/up.sh config | grep -A2 mariadb`).

**Container com sufixo `-1`** — esperado se o `docker-compose.override.yml` nao foi aplicado. O `up.sh` ja inclui `-f .../docker-compose.override.yml`; se voce remover esse override, e o sufixo do Compose padrao (so cosmetico).

---

## Arquivos

| Arquivo | Funcao |
|---------|--------|
| `.env.example` | Template das vars (copia para `.env`, gitignored). |
| `.env` | Local — senhas/portas/path do NexusAAC desta instancia. |
| `docker-compose.override.yml` | Forca `container_name` deterministicos. **Opcional** desde a limpeza upstream. |
| `docker-compose.unified.yml` | **Modo unificado opcional** — repointa o backend pro mariadb do stack do engine, pra que registro no site crie conta usavel direto pelo client. Aplicado automaticamente quando `ENGINE_DB_HOST` + `ENGINE_DB_NETWORK` estao no `.env` (ou via `UNIFIED=1 ./up.sh up -d`). |
| `up.sh` | Wrapper bash que chama `docker compose -p nexus-${INSTANCE} ...`. |

---

## Modo "DB unificado" (opcional)

Por default (modo isolado), o NexusAAC roda com seu proprio mariadb interno
para CMS data — separado do DB do engine. Cadastro pelo site nao cria conta
no DB do game.

Para "registrar no site -> logar no game" funcionar, ative o **modo unificado**:
o backend do AAC passa a usar o mesmo mariadb do engine (mesma tabela
`accounts`/`players`).

Pre-requisitos:

1. Stack do engine rodando (ex: `otr-dev` com `otr-dev-mariadb-1`).
2. Aplicar as migrations do AAC contra o DB do engine (uma vez):
   ```bash
   docker run --rm \
     --network otr-dev_default \
     -e DB_HOST=otr-dev-mariadb-1 -e DB_PORT=3306 \
     -e DB_NAME=rust2026 -e DB_USER=crystalserver -e DB_PASSWORD=changeme_app \
     -e JWT_SECRET=$(grep ^JWT_SECRET .env | cut -d= -f2-) \
     -e SITE_URL=http://localhost:8090 -e VITE_API_URL=http://localhost:8090/api \
     -e APP_ENV=development \
     -e REDIS_HOST=skip -e REDIS_PASSWORD=skip \
     -v $NEXUS_DIR/nexus.config.json:/app/nexus.config.json:ro \
     nexus-tibia-rust-backend migrate up
   ```
3. Adicionar no `.env` deste stack:
   ```
   ENGINE_DB_HOST=otr-dev-mariadb-1
   ENGINE_DB_PORT=3306
   ENGINE_DB_NAME=rust2026
   ENGINE_DB_USER=crystalserver
   ENGINE_DB_PASSWORD=changeme_app
   ENGINE_DB_NETWORK=otr-dev_default
   ```
4. Subir/reiniciar:
   ```bash
   ./deploy/nexus/up.sh up -d
   ```
   O `up.sh` detecta `ENGINE_DB_*` no `.env` e aplica `docker-compose.unified.yml`
   automaticamente. Pode tambem forcar com `UNIFIED=1 ./up.sh up -d`.

O mariadb interno do stack continua subindo (e necessario pelo upstream
compose), mas fica ocioso. Se quiser reduzir, pare-o manualmente:
`./up.sh stop mariadb`.

> **Observacao:** o backend conecta no DB do engine, mas o redis interno do
> stack do AAC continua sendo usado para sessions/cache. A unificacao e
> apenas no DB de contas/players, nao em redis.

---

## Status upstream

Em teste end-to-end deste wrapper foram descobertos e fixados os seguintes
bugs upstream (alem da limpeza que ja existia no commit `a5c3100`):

| Problema | Status |
|---|---|
| `container_name:` hardcoded (multi-instancia) | ✅ Fixado upstream (`a5c3100 refactor(compose): make stack project-name agnostic`). Override mantido apenas para nomes deterministicos. |
| Portas 80/443 hardcoded no nginx | ✅ Fixado upstream (`WEB_HTTP_PORT`/`WEB_HTTPS_PORT` no `a5c3100`). |
| Backend crash quando `.env` falta no container | ✅ Fixado upstream (`fix(backend/config): treat missing .env as optional`). |
| Backend nao monta `nexus.config.json` no container | ✅ Fixado upstream (`fix(compose): mount nexus.config.json + extra_hosts for nginx`). Antes do 1o `up`, copie `nexus.config.example.json` → `nexus.config.json` no diretorio do NexusAAC. |
| nginx crasha sem `host.docker.internal` (WSL/Linux) | ✅ Fixado upstream (extra_hosts no nginx, mesmo commit acima). |
| nginx crasha quando outfit-worker/grafana ausentes | ✅ Fixado upstream (`fix(nginx): lazy DNS for optional upstreams`). |
| `nginx.conf` "dev" tem 3 `listen 443 ssl` hardcoded para um dominio fixo | ✅ Fixado upstream (`af9e58e fix(nginx): split HTTP-only default from holybaiak SSL config`). `nginx.conf` virou HTTP-only puro com `server_name _`; `nginx-ssl.conf` recebeu os 3 vhosts SSL completos parametrizados via `${DOMAIN_NAME}`. |
| `nginx/docker-entrypoint.sh` quebrava em `nginx:alpine` (shebang `bash`, sem exec bit, `mv` sobre bind read-only) | ✅ Fixado upstream (`dc30466 fix(nginx): SSL entrypoint reads template, fixes shebang and exec bit`). Shebang `/bin/sh`, `git --chmod=+x`, le de `/etc/nginx/nginx.conf.template` e escreve em `/etc/nginx/nginx.conf` (sem clash com bind). |

Todos os bugs upstream conhecidos estao fixados. Este wrapper roda end-to-end
sem nenhum patch local — basta `up.sh up -d` em qualquer projeto consumidor.
