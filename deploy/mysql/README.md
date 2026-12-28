# deploy/mysql/

Configuracao do servico MariaDB no compose.

## Init scripts

O MariaDB executa todos os arquivos em `/docker-entrypoint-initdb.d/` na **primeira
inicializacao** do volume (banco vazio). Em runs subsequentes ele ignora a pasta.

O `docker-compose.yml` faz bind mount do `schema.sql` da raiz do projeto para
`/docker-entrypoint-initdb.d/01-schema.sql`, entao **nao mantemos copia
duplicada** aqui.

Se voce quiser adicionar SQL custom (seed de dados, migrations adhoc), crie
arquivos numerados em `deploy/mysql/init/`:

```
deploy/mysql/init/
├── 02-seed-test-bots.sql       (opcional, para stress test)
├── 99-custom-tweaks.sql
```

E descomente o segundo bind mount em `docker-compose.yml`:
```yaml
volumes:
  - ../schema.sql:/docker-entrypoint-initdb.d/01-schema.sql:ro
  - ./mysql/init:/docker-entrypoint-initdb.d/extra:ro   # opcional
```

> **Atencao:** scripts so rodam quando o volume e novo. Para forcar re-execucao,
> pare a stack e rode `docker compose down -v` (apaga o volume).

## Atualizar uma instalacao existente

O volume guarda o banco antigo, e o servidor o migra ao iniciar. Faca backup antes:

```bash
docker compose -p canary-dev exec mysql mariadb-dump -uroot -p --single-transaction canary > backup.sql
```

Ver `data/migrations/README.md`.

## Volume de dados

Dados persistentes ficam em volume Docker named (`canary-${INSTANCE}_mysql_data`),
nao em bind mount. Isso evita problemas de permissao em Windows/WSL e desempenho
ruim de bind mount em volumes grandes.

Para inspecionar diretamente:
```bash
docker volume inspect canary-dev_mysql_data
docker compose -p canary-dev exec mysql mariadb -uroot -p canary
```

Para resetar:
```bash
docker compose -p canary-dev down -v   # APAGA tudo
```
