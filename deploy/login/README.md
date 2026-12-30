# deploy/login/ — nexus-login-server integration (tibia-rust)

> **Depende de repositorio privado do mantenedor.** Sem acesso a ele, use outro login HTTP compativel com o Crystal.

Wrapper que sobe o **nexus-login-server**
(login HTTP/JSON em Go) consumindo um checkout **compartilhado** entre projetos,
com isolamento total por instancia (container, network, port, healthcheck).

> Padrao espelha o de `deploy/nexus/` (NexusAAC). O upstream do login-server
> ja nasce multi-instancia: sem `container_name:` hardcoded, porta parametrizada
> via `LOGIN_HTTP_PORT`. Este folder mantem um wrapper conveniente + um override
> opcional que (1) forca nome deterministico de container e (2) junta o login
> na network do NexusAAC quando ambos rodam juntos.

---

## Pre-requisitos

- **Docker Compose v2**
- Checkout do **nexus-login-server** em algum diretorio acessivel
  (default: `~/projects/nexus-login-server`)
- WSL2 ou Linux nativo
- (Opcional) NexusAAC rodando, se quiser que `login` use o `mariadb` do AAC
  via DNS interno

---

## Subir a primeira vez

```bash
# 1. Cria o .env (a primeira execucao apenas copia o template e sai).
./deploy/login/up.sh

# 2. EDITE deploy/login/.env:
#    - LOGIN_DIR        : caminho absoluto do checkout nexus-login-server
#    - DB_*             : credenciais do banco do servidor
#    - GAME_SERVER_*    : nome/IP/porta do mundo retornado ao client
#    - LOGIN_HTTP_PORT  : porta no host (default 7779 para tibia-rust)
#    - NEXUS_NETWORK    : (opcional) network do NexusAAC pra DNS interno

# 3. Sobe o stack (build + run -d)
./deploy/login/up.sh

# 4. Acompanhar logs
./deploy/login/up.sh logs -f login

# 5. Health check
curl http://localhost:7779/health
```

Quando o healthcheck ficar verde, o client Tibia pode bater em
`http://localhost:${LOGIN_HTTP_PORT}/login` (ou via Cloudflare/Nginx em prod).

---

## Convencao de portas (multi-ecossistema)

Para coexistir com outros logins/AACs no mesmo host:

| Ecossistema   | Login HTTP | INSTANCE       | NEXUS_NETWORK              |
|---------------|-----------:|----------------|----------------------------|
| **tibia-rust** | **7779**  | **`tibia-rust`** | **`nexus-tibia-rust_default`** |
| Staging/dev paralelo | 7780+ | `<instance>-staging` | `<instance>-staging_default` |

`LOGIN_HTTP_PORT` e o que muda no host. `HTTP_PORT` (interno do container) pode
permanecer 7777 sempre.

---

## Comandos do dia-a-dia

Tudo apos `up.sh` e repassado direto pro `docker compose`:

```bash
# Status + healthcheck
./deploy/login/up.sh ps

# Logs
./deploy/login/up.sh logs -f login

# Shell no container
./deploy/login/up.sh exec login sh

# Restart
./deploy/login/up.sh restart login

# Rebuild da imagem (apos mudancas no codigo Go)
./deploy/login/up.sh up -d --build

# Parar
./deploy/login/up.sh down

# Validar render do compose
./deploy/login/up.sh config
```

---

## Multi-instancia adicional

Para rodar **mais** de uma instancia em paralelo (ex: dev + staging):

1. Crie um segundo `.env`:
   ```bash
   cp deploy/login/.env deploy/login/.env.staging
   ```
2. No segundo `.env`, ajuste:
   ```
   INSTANCE=tibia-rust-staging
   LOGIN_HTTP_PORT=7780
   NEXUS_NETWORK=nexus-tibia-rust-staging_default
   GAME_SERVER_PORT=7273   # se o engine staging escutar em outra porta
   ```
3. Suba apontando o helper para esse env:
   ```bash
   ENV_FILE=deploy/login/.env.staging ./deploy/login/up.sh up -d
   ```

Resultado: containers `login-tibia-rust` e `login-tibia-rust-staging` lado a
lado em portas diferentes. Cada um consome a network do NexusAAC correspondente
(se NEXUS_NETWORK estiver setado).

---

## Standalone (sem NexusAAC)

Se o login-server roda **sozinho** (sem AAC), o container precisa alcancar o
DB de outra forma:

1. No `.env`, comente `NEXUS_NETWORK`.
2. Apague (ou comente) o bloco `networks:` do `docker-compose.override.yml`
   — sem isso o compose tenta resolver uma network inexistente.
3. Em `DB_HOST`, use:
   - `host.docker.internal` (Linux com Docker Desktop ou WSL2)
   - IP do host na LAN
   - Hostname/IP de um DB externo

---

## Troubleshooting

**`network nexus-tibia-rust_default not found`** — o NexusAAC nao esta de pe
nesse `INSTANCE`. Suba primeiro `./deploy/nexus/up.sh up -d` ou comente
`NEXUS_NETWORK` para rodar standalone.

**`Error response from daemon: Conflict. The container name "/login-tibia-rust"
is already in use`** — outra instancia com o mesmo `INSTANCE` ja existe. Mude
`INSTANCE` no `.env` ou rode `./deploy/login/up.sh down` antes.

**Conflito de porta** — outro processo usa `LOGIN_HTTP_PORT`. Mude para outra
porta no `.env`.

**Login responde mas DB falha** (HTTP 503 em `/health`) — `DB_HOST/PORT/USER/PASS`
errados. Em integracao com NexusAAC, garanta `DB_HOST=mariadb` e que `DB_PASS`
bate com `MARIADB_PASSWORD` do `.env` do AAC.

**`/health` retorna unhealthy mas DB esta de pe** — verifique se a network
externa existe (`docker network ls | grep nexus`) e se o `NEXUS_NETWORK` no
`.env` aponta pro nome correto (com sufixo `_default` do Compose).

---

## Arquivos

| Arquivo | Funcao |
|---------|--------|
| `.env.example` | Template das vars (copia pra `.env`, gitignored). |
| `.env` | Local — senhas/portas/path desta instancia. |
| `docker-compose.override.yml` | Container_name deterministico + network compartilhada com NexusAAC. |
| `up.sh` | Wrapper bash que chama `docker compose -p login-${INSTANCE} ...`. |

---

## Como o wrapper passa o .env

O upstream do `nexus-login-server` lê `env_file: ${LOGIN_ENV_FILE:-.env}` no
compose. O `up.sh` exporta `LOGIN_ENV_FILE` apontando para o `deploy/login/.env`
(caminho absoluto), entao o container recebe as variaveis desta instancia
sem precisar copiar nada para dentro de `$LOGIN_DIR`.

Beneficio: zero arquivo gerado, multiplos consumidores podem coexistir apontando
para o mesmo checkout do nexus-login-server, e edicoes no `.env` daqui pegam
no proximo `up.sh` sem nenhum sync manual.
