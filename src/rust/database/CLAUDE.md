# database/ — MySQL Async Queries

> **Parte do sistema de documentacao do projeto.** Ver tambem: `CLAUDE.md` (raiz) | `plan.md` (roadmap) | Atualizar este arquivo apos cada mudanca no modulo.

Acesso ao banco MySQL via `sqlx`. **4.291 linhas em 5 arquivos**.

## Estrutura

| Arquivo | LOC | Funcao |
|---------|----:|--------|
| `mod.rs` | 12 | Re-exports |
| `connection.rs` | 441 | Pool creation + tuning (`build_pool_options`) |
| `queries.rs` | 3.125 | 114 queries (39 SELECT, 30 INSERT, 17 UPDATE, 28 DELETE) |
| `models.rs` | 235 | Structs de resultado (`PlayerRow`, `ItemRow`, etc.) |
| `retry.rs` | 478 | `with_deadlock_retry` helper (MySQL 1213/1205/40001 backoff) |

## Equivalencias C++

| Rust | C++ |
|------|-----|
| `queries.rs` | `database/` + `io/functions/` + `io/*.cpp` |
| `models.rs` | inline structs no C++ |

## Pool tuning (connection.rs)

`build_pool_options()` centraliza configuracao:

- `max_connections(50)` — cada save cobre 7+ tabelas + retry de deadlock; cada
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

Aplicado em `server/protocol/game_loop.rs`:
- `save_player_all` (logout, transacao grande)
- `set_player_online(true|false)` (login/logout)
- `save_player_stash`

## Type coercion helpers (queries.rs)

Schemas OTServBR/Canary variam — algumas forks usam `INT` (signed), outras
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

## Tabelas acessadas (24)

| Tabela | C | R | U | D |
|--------|---|---|---|---|
| accounts | - | OK | - | - |
| players | - | OK | OK | - |
| player_items | OK | OK | - | OK |
| player_depotitems | OK | OK | - | OK |
| player_inboxitems | OK | OK | - | OK |
| player_storage | OK | OK | - | OK |
| player_spells | OK | OK | - | OK |
| player_deaths | OK | OK | - | - |
| player_skills | - | OK | OK | - |
| player_bosstiary | - | OK | OK | - |
| player_stash | OK | OK | - | OK |
| player_wheeldata | - | OK | OK | - |
| player_bounty_tasks | OK | OK | OK | - |
| guilds | - | OK | - | - |
| guild_membership | - | OK | - | - |
| guild_ranks | - | OK | - | - |
| houses | - | OK | OK | - |
| house_lists | - | OK | OK | - |
| market_offers | OK | OK | - | OK |
| market_history | OK | - | - | - |
| account_viplist | OK | OK | - | OK |
| account_bans | OK | OK | - | - |
| ip_bans | - | OK | - | - |
| z_ot_downlogs | OK | - | - | - |
| kv_store | OK | OK | - | OK |

## Schema externo: player_bounty_tasks

Tabela companion ao port `creatures/player/systems/bounty_tasks.rs`. Persiste
o estado completo do `BountyTaskData` (C++ `iobountytasks.hpp`) — 18 colunas
incluindo dois BLOBs (preferred slots e creature list em selecao).

Queries: `load_player_bounty_tasks` (tolera tabela ausente retornando `None`)
e `save_player_bounty_tasks` (`INSERT … ON DUPLICATE KEY UPDATE`).

**NAO altera `schema.sql`**; aplicar via ALTER em producao se a fork ainda
nao tiver:

```sql
CREATE TABLE IF NOT EXISTS `player_bounty_tasks` (
    `player_id`                INT NOT NULL,
    `state`                    TINYINT UNSIGNED NOT NULL DEFAULT 0,
    `difficulty`               TINYINT UNSIGNED NOT NULL DEFAULT 0,
    `bounty_points`            INT UNSIGNED NOT NULL DEFAULT 0,
    `reroll_tokens`            TINYINT UNSIGNED NOT NULL DEFAULT 0,
    `free_reroll`              BIGINT NOT NULL DEFAULT 0,
    `active_raceid`            INT UNSIGNED NOT NULL DEFAULT 0,
    `active_kills`             INT UNSIGNED NOT NULL DEFAULT 0,
    `active_required_kills`    INT UNSIGNED NOT NULL DEFAULT 0,
    `active_reward_exp`        INT UNSIGNED NOT NULL DEFAULT 0,
    `active_reward_points`     TINYINT UNSIGNED NOT NULL DEFAULT 0,
    `active_task_grade`        TINYINT UNSIGNED NOT NULL DEFAULT 0,
    `active_task_difficulty`   TINYINT UNSIGNED NOT NULL DEFAULT 0,
    `talisman_damage_level`    TINYINT UNSIGNED NOT NULL DEFAULT 0,
    `talisman_lifeleech_level` TINYINT UNSIGNED NOT NULL DEFAULT 0,
    `talisman_loot_level`      TINYINT UNSIGNED NOT NULL DEFAULT 0,
    `talisman_bestiary_level`  TINYINT UNSIGNED NOT NULL DEFAULT 0,
    `preferred_lists`          BLOB NOT NULL,
    `current_creatures_list`   BLOB NOT NULL,
    PRIMARY KEY (`player_id`),
    CONSTRAINT `player_bounty_tasks_pid_fk` FOREIGN KEY (`player_id`)
        REFERENCES `players`(`id`) ON DELETE CASCADE ON UPDATE CASCADE
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;
```

`free_reroll` e OTSYS_TIME ms (i64). BLOBs: 5B/slot em `preferred_lists`
(actived | preferred_race | unwanted_race), 14B/entry em `current_creatures_list`
(race_id | required_kills | reward_exp | reward_points | current_kills |
claim_reward_type | task_grade | task_index).

## Invariantes

1. **Todas queries sao async** via `sqlx`.
2. **Pool e global** — acessado via `GameWorld::db_context()`.
3. **Nunca alterar `schema.sql`** — compatibilidade com Znote AAC.
4. **MySQL porta 3306** — config em `config.lua`.
5. **Use `col_*()` helpers** em vez de `row.get()` para colunas numericas —
   evita panic em schemas variantes.
6. **Saves grandes ou concorrentes** devem ir via `with_deadlock_retry`.
7. **`authenticate_session` aceita SHA1 (canonico) e argon2id PHC (legacy).**
   Detecta pelo prefixo `$argon2id$`; SHA1 e comparacao direta. Mantem
   simetria com Falcon C++ / nexus-login-server / NexusAAC.

## Gaps vs C++

- `player_namelocks` — nao acessada
- `account_ban_history` — nao acessada
- `server_config` — nao acessada
- `player_storage` sem query de busca por key range
