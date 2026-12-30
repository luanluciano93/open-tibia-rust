# database/ — MySQL Async Queries

> **Parte do sistema de documentacao do projeto.** Ver tambem: `CLAUDE.md` (raiz) | `plan.md` (roadmap) | Atualizar este arquivo apos cada mudanca no modulo.

Acesso ao banco MySQL via `sqlx`. Schema na versao 70 do Crystal. **7.797 LOC, 17 arquivos**.

## Estrutura

| Arquivo | Funcao |
|---------|--------|
| `connection.rs` | Pool creation + tuning (`build_pool_options`) |
| `queries.rs` | Consultas do servidor |
| `models.rs` | Structs de resultado (`PlayerRow`, `ItemRow`, etc.) |
| `retry.rs` | `with_deadlock_retry` helper (MySQL 1213/1205/40001 backoff) |
| `migrations.rs` | Roda `data/migrations/N.lua` ao iniciar; reconhece bancos do Canary |
| `worlds.rs` | Garante a linha deste mundo em `worlds` |
| `appearance.rs` | Outfits e montarias: storages em memoria, tabelas proprias no banco |
| `socials.rs` | Relacoes entre contas (`account_socials`): regras e consultas |
| `bans.rs` | Banimento de conta e de IP, nome bloqueado |
| `deaths.rs` | Mortes recentes e jogadores mortos |
| `guilds.rs` | Guildas criadas e mudadas pelo jogo |
| `highscores.rs` | Paginas dos highscores |
| `progress.rs` | Bestiario, bosstiary, charms, Roda, proficiencia e o resto do progresso |
| `task_board.rs` | `player_bounty_tasks` e `player_weekly_tasks`, com os BLOBs do C++ |
| `maintenance.rs` | Copia do banco ao fechar (`mysqldump`) e `OPTIMIZE TABLE` ao iniciar |
| `schema_tests.rs` | Testes com banco de verdade (`OTR_TEST_DATABASES`) |
| `fixtures/` | `schema.sql` antigos usados nesses testes. Nao editar |

## Equivalencias C++

| Rust | C++ |
|------|-----|
| `queries.rs` | `database/` + `io/functions/` + `io/*.cpp` |
| `models.rs` | inline structs no C++ |
| `migrations.rs`, `maintenance.rs` | `database/databasemanager.cpp` + `database/database.cpp` |
| `worlds.rs` | `game/worlds/gameworlds.cpp` |
| `socials.rs` | `protocolgame_socials.cpp` |
| `bans.rs` | `creatures/players/management/ban.cpp` (`IOBan`) |
| `guilds.rs` | `io/ioguild.cpp` |
| `highscores.rs` | `game/game.cpp` (`generateHighscoreQuery*`) |
| `task_board.rs` | `io/iobountytasks.cpp` + `io/ioweeklytasks.cpp` |

## Pool tuning (connection.rs)

`build_pool_options()` centraliza configuracao:

- `max_connections(150)`, ou `mysqlPoolSize` quando o `config.lua` a define — cada save cobre 7+ tabelas + retry de deadlock; cada
  login faz ~14 SELECTs. Pool pequeno serializa logins contra logouts.
- `acquire_timeout(10s)` — fail-fast sob exhaustion (default sqlx eh 30s).
- `idle_timeout(600s)` + `max_lifetime(1800s)` — recicla conexoes velhas antes
  de MySQL/firewall/NAT silenciosamente fecharem.
- `test_before_acquire(true)` — ping `SELECT 1` evita panic na primeira query
  apos idle longo. Custo ~0.1ms localhost.

## Deadlock retry (retry.rs)

MySQL reporta erro 1213 ("Deadlock found...") sob carga concorrente. Saves
simultaneos disputam locks em `players` + `player_items` etc. Sem retry, um
save falha e dados sao descartados (transacao ja rolled-back pelo MySQL).

API:
- `is_deadlock(&sqlx::Error) -> bool` — detecta 1213/1205/40001
- `with_deadlock_retry(f)` — wrapper para `Result<T, sqlx::Error>`
- `with_deadlock_retry_anyhow(f)` — variante para `anyhow::Result`

Backoff: 3 retries com delays 100ms / 200ms / 400ms (exponencial, base 50ms).
Worst-case +700ms se o 3 retry suceder.

Aplicado na gravacao do jogador (`game/player_save.rs`, uma transacao so) e em `set_player_online`
(`server/protocol/game_loop.rs`).

## Type coercion helpers (queries.rs)

Schemas de outros servidores variam — algumas forks usam `INT` (signed), outras
`INT UNSIGNED`, `TINYINT UNSIGNED`, etc. Para evitar panic de `ColumnDecode`
em mismatch SQL/Rust, ha helpers que tentam multiplos tipos:

```rust
fn col_i32(r: &MySqlRow, col: &str) -> i32 {
    if let Ok(v) = r.try_get::<i32, _>(col) { return v; }
    if let Ok(v) = r.try_get::<u32, _>(col) { return v as i32; }
    // ...i16, u16, i8, u8, i64, u64
    0  // fallback em vez de panic
}
```

Variants: `col_i8`, `col_u8`, `col_i16`, `col_u16`, `col_i32`, `col_u32`,
`col_i64`, `col_u64`. **Use sempre em vez de `row.get()`** para colunas
numericas — `load_player_by_name` e `authenticate_session` dependem disso.

## Testes com banco

```bash
docker run -d --name otr-teste -p 127.0.0.1:3399:3306 -e MARIADB_ROOT_PASSWORD=teste mariadb:11
OTR_TEST_DATABASES="mysql://root:teste@127.0.0.1:3399" cargo test --lib -- schema_tests
```

Sem a variavel eles sao pulados. Cada teste cria e apaga bancos `otr_test_*`. No CI, o job `database`
roda em MariaDB 11 e MySQL 8.0.

## Tabelas acessadas

| Tabela | C | R | U | D |
|--------|---|---|---|---|
| accounts | - | OK | - | - |
| players | - | OK | OK | - |
| player_items | OK | OK | - | OK |
| player_depotitems | OK | OK | - | OK |
| player_inboxitems | OK | OK | - | OK |
| player_storage | OK | OK | - | OK |
| player_outfits | OK | OK | - | OK |
| player_mounts | OK | OK | - | OK |
| player_statements | OK | - | - | - |
| players_online | OK | OK | - | OK |
| worlds | OK | OK | OK | - |
| server_config | OK | OK | OK | - |
| player_spells | OK | OK | - | OK |
| player_deaths | - (death.lua) | OK | - | - |
| player_skills | - | OK | OK | - |
| player_bosstiary | - | OK | OK | - |
| player_stash | OK | OK | - | OK |
| player_wheeldata | - | OK | OK | - |
| player_bounty_tasks, player_weekly_tasks | OK | OK | OK | - |
| guilds | OK | OK | OK | OK |
| guild_membership | OK | OK | OK | OK |
| guild_ranks | OK | OK | OK | - |
| houses | - | OK | OK | - |
| house_lists | - | OK | OK | - |
| market_offers | OK | OK | - | OK |
| market_history | OK | - | - | - |
| account_viplist | OK | OK | - | OK |
| account_bans | - (scripts) | OK | - | OK |
| account_ban_history | OK | - | - | - |
| ip_bans | - (scripts) | OK | - | OK |
| player_namelocks | - | OK | - | - |
| account_sessions | - (site) | OK | - | - |
| z_ot_downlogs | OK | - | - | - |
| kv_store | OK | OK | - | OK |

## Invariantes

1. **Todas queries sao async** via `sqlx`.
2. **Pool e global** — acessado via `GameWorld::db_context()`.
3. **`schema.sql` muda so junto com uma migracao** em `data/migrations/`, e os dois tem de chegar ao
   mesmo banco: `schema_tests.rs` compara.
4. **MySQL porta 3306** — config em `config.lua`.
5. **Use `col_*()` helpers** em vez de `row.get()` para colunas numericas —
   evita panic em schemas variantes.
6. **Saves grandes ou concorrentes** devem ir via `with_deadlock_retry`.
7. **`authenticate_session` aceita SHA1 (canonico) e argon2id PHC (legacy).**
   Detecta pelo prefixo `$argon2id$`; SHA1 e comparacao direta. Mantem
   simetria com Falcon C++ / nexus-login-server / NexusAAC.
8. **Toda consulta a tabela com `world_id` filtra por `config::world_id()`**, exceto por chave unica.

## Limites conhecidos

- `ip_bans.ip` e `INT` com sinal, igual no Crystal: IP cujo ultimo octeto passa de 127 nao cabe, e o `INSERT` do `/ipban` falha.
- `player_taskhunt` existe no schema e nao e usada: o quadro de tarefas a substituiu. `player_hirelings` e `store_history` so
  sao usadas pelos scripts.
