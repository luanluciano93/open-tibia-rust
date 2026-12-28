//! Migracoes numeradas do banco (`<coreDirectory>/migrations/N.lua`).
//!
//! Maps to C++ `src/database/databasemanager.cpp`. Diferencas em relacao ao Crystal:
//!
//! - **Um erro para tudo.** No C++, um comando que falha so gera log e a versao avanca. Aqui a
//!   migracao para no primeiro erro, a versao nao muda e o servidor nao sobe. Como o MySQL nao
//!   desfaz `ALTER TABLE`, os arquivos podem rodar de novo desde o inicio.
//! - **Uma conexao so**, fora do pool: transacoes e o `GET_LOCK` valem por conexao. O lock impede
//!   dois servidores do mesmo banco de migrar juntos.
//! - **Bancos do Canary entram na numeracao do Crystal** antes da 48 (ver [`Origin`]).

use crate::lua::functions::db_functions::DbResultSet;
use anyhow::{bail, ensure, Context, Result};
use mlua::prelude::*;
use sqlx::{Executor, MySqlConnection, MySqlPool, Row};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use tokio::runtime::Handle;
use tracing::{info, warn};

/// Ultima versao em que Canary e Crystal numeram as migracoes do mesmo jeito.
const LAST_SHARED_VERSION: i32 = 47;
/// Ultima versao do Canary que `canary.lua` sabe converter.
const LAST_KNOWN_CANARY_VERSION: i32 = 57;
/// Linha de `server_config` com a versao que o banco tinha ao sair da numeracao do Canary.
const CANARY_VERSION_KEY: &str = "canary_db_version";
/// Tempo maximo esperando outro servidor terminar de migrar o mesmo banco.
const LOCK_TIMEOUT_SECONDS: u32 = 600;

/// De qual numeracao vem a versao gravada no banco.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Origin {
    /// Numeracao do Crystal, ou anterior a separacao: segue da versao atual.
    Crystal,
    /// Numeracao do Canary: volta para a 47, e as migracoes do Crystal pulam o que ja existe.
    Canary,
}

/// `player_statements` nasce na 48 do Crystal e nao existe em nenhuma versao do Canary.
fn detect_origin(version: i32, has_player_statements: bool) -> Result<Origin> {
    if version <= LAST_SHARED_VERSION || has_player_statements {
        return Ok(Origin::Crystal);
    }
    ensure!(
        version <= LAST_KNOWN_CANARY_VERSION,
        "o banco esta na versao {version} do Canary e a conversao para o Crystal so conhece ate a \
         {LAST_KNOWN_CANARY_VERSION}; nada foi alterado"
    );
    Ok(Origin::Canary)
}

/// Arquivos `N.lua` da pasta, em ordem numerica. Os demais (`lib.lua`, `canary.lua`) ficam de fora.
fn list_migrations(dir: &Path) -> Result<Vec<(i32, PathBuf)>> {
    let entries = std::fs::read_dir(dir)
        .with_context(|| format!("pasta de migracoes do banco nao encontrada: {}", dir.display()))?;
    let mut files = Vec::new();
    for entry in entries {
        let path = entry?.path();
        if path.extension().is_some_and(|ext| ext == "lua") {
            if let Some(version) = path.file_stem().and_then(|s| s.to_str()?.parse().ok()) {
                files.push((version, path));
            }
        }
    }
    files.sort();
    ensure!(!files.is_empty(), "nenhuma migracao em {}", dir.display());
    Ok(files)
}

/// Leva o banco ate a ultima migracao de `dir`. Devolve a versao final.
pub async fn run(pool: &MySqlPool, dir: &Path) -> Result<i32> {
    let conn = pool.acquire().await?.detach();
    let handle = Handle::current();
    let dir = dir.to_path_buf();
    tokio::task::spawn_blocking(move || {
        let mut db = Migrator {
            conn: Rc::new(RefCell::new(conn)),
            handle,
        };
        db.run(&dir)
    })
    .await
    .context("a migracao do banco foi interrompida")?
}

struct Migrator {
    conn: Rc<RefCell<MySqlConnection>>,
    handle: Handle,
}

/// Texto puro em vez de prepared statement: o MySQL recusa `CREATE TRIGGER` e
/// `START TRANSACTION` preparados.
fn execute(handle: &Handle, conn: &RefCell<MySqlConnection>, sql: &str) -> sqlx::Result<()> {
    let mut conn = conn.borrow_mut();
    handle.block_on(async { (&mut *conn).execute(sql).await.map(|_| ()) })
}

fn fetch(
    handle: &Handle,
    conn: &RefCell<MySqlConnection>,
    sql: &str,
) -> sqlx::Result<Vec<sqlx::mysql::MySqlRow>> {
    let mut conn = conn.borrow_mut();
    handle.block_on(async { (&mut *conn).fetch_all(sql).await })
}

impl Migrator {
    fn run(&mut self, dir: &Path) -> Result<i32> {
        ensure!(
            self.exists("SELECT 1 FROM `information_schema`.`TABLES` WHERE `TABLE_SCHEMA` = DATABASE() LIMIT 1")?,
            "o banco esta vazio: importe o schema.sql antes de iniciar o servidor"
        );
        ensure!(
            self.table_exists("server_config")?,
            "o banco nao tem a tabela server_config, entao nao da para saber a versao dele; \
             nada foi alterado"
        );

        let files = list_migrations(dir)?;
        let latest = files.last().map_or(0, |(version, _)| *version);

        // Rapido no caso comum: sem migracao pendente, nao disputa o lock.
        if self.is_current(latest)? {
            return self.version();
        }

        let lock = format!("SELECT GET_LOCK(LEFT(CONCAT('otr_migrations_', DATABASE()), 64), {LOCK_TIMEOUT_SECONDS})");
        let locked = fetch(&self.handle, &self.conn, &lock)?
            .first()
            .and_then(|row| row.try_get::<i64, _>(0).ok())
            == Some(1);
        ensure!(locked, "outro servidor esta migrando este banco ha mais de {LOCK_TIMEOUT_SECONDS} s");

        // O lock cai junto com a conexao, que nao volta para o pool.
        self.apply(dir, &files)
    }

    fn is_current(&self, latest: i32) -> Result<bool> {
        let version = self.version()?;
        let origin = detect_origin(version, self.table_exists("player_statements")?)?;
        if version > latest {
            warn!("Database is at version {version}, newer than the last migration ({latest})");
        }
        Ok(origin == Origin::Crystal && version >= latest)
    }

    fn apply(&mut self, dir: &Path, files: &[(i32, PathBuf)]) -> Result<i32> {
        let started_at = self.version()?;
        let mut version = started_at;
        if detect_origin(version, self.table_exists("player_statements")?)? == Origin::Canary {
            info!("Database is at version {version} of Canary: converting it to Crystal");
            // Os dois juntos: parar no meio perderia a versao original.
            self.execute("START TRANSACTION")?;
            self.execute(&format!(
                "INSERT INTO `server_config` (`config`, `value`) VALUES ('{CANARY_VERSION_KEY}', '{version}')"
            ))?;
            self.set_version(LAST_SHARED_VERSION)?;
            self.execute("COMMIT")?;
            version = LAST_SHARED_VERSION;
        }

        let lua = self.create_lua(dir)?;
        for (target, path) in files.iter().filter(|(target, _)| *target > version) {
            if *target == LAST_SHARED_VERSION + 1 {
                let canary = self.config_value(CANARY_VERSION_KEY)?.unwrap_or(LAST_SHARED_VERSION);
                run_file(&lua, &dir.join("canary.lua"), canary)?;
            }
            run_file(&lua, path, *target).with_context(|| {
                format!(
                    "migracao {target} do banco falhou; ele continua na versao {}. Corrija a causa e \
                     inicie de novo: a migracao recomeca do ponto em que parou",
                    self.version().unwrap_or(version)
                )
            })?;
            self.set_version(*target)?;
            info!("Database has been updated to version {target}");
        }
        self.version()
    }

    fn version(&self) -> Result<i32> {
        match self.config_value("db_version")? {
            Some(version) => Ok(version),
            None => bail!("server_config nao tem um db_version valido; nada foi alterado"),
        }
    }

    fn config_value(&self, key: &str) -> Result<Option<i32>> {
        let sql = format!("SELECT `value` FROM `server_config` WHERE `config` = '{key}'");
        let rows = fetch(&self.handle, &self.conn, &sql)?;
        Ok(rows
            .first()
            .and_then(|row| row.try_get::<String, _>(0).ok())
            .and_then(|value| value.trim().parse().ok()))
    }

    fn set_version(&self, version: i32) -> Result<()> {
        self.execute(&format!(
            "UPDATE `server_config` SET `value` = '{version}' WHERE `config` = 'db_version'"
        ))
    }

    fn table_exists(&self, table: &str) -> Result<bool> {
        self.exists(&format!(
            "SELECT 1 FROM `information_schema`.`TABLES` WHERE `TABLE_SCHEMA` = DATABASE() AND `TABLE_NAME` = '{table}'"
        ))
    }

    fn exists(&self, sql: &str) -> Result<bool> {
        Ok(!fetch(&self.handle, &self.conn, sql)?.is_empty())
    }

    fn execute(&self, sql: &str) -> Result<()> {
        Ok(execute(&self.handle, &self.conn, sql)?)
    }

    /// VM so para as migracoes, com `db`, `Result` e `logger`. Um comando com erro interrompe o
    /// arquivo, e `db.storeQuery` sem linhas devolve `false`, como no C++.
    fn create_lua(&self, dir: &Path) -> Result<Lua> {
        let lua = Lua::new();
        self.register_api(&lua).map_err(lua_error)?;
        let lib = dir.join("lib.lua");
        let source = std::fs::read_to_string(&lib)
            .with_context(|| format!("nao consegui ler {}", lib.display()))?;
        lua.load(source).set_name("@lib.lua").exec().map_err(lua_error)?;
        Ok(lua)
    }

    fn register_api(&self, lua: &Lua) -> LuaResult<()> {
        let db = lua.create_table()?;
        for name in ["query", "asyncQuery"] {
            let (handle, conn) = (self.handle.clone(), self.conn.clone());
            db.set(
                name,
                lua.create_function(move |_, sql: String| {
                    execute(&handle, &conn, &sql).map_err(|e| sql_error(&sql, &e))?;
                    Ok(true)
                })?,
            )?;
        }
        let (handle, conn) = (self.handle.clone(), self.conn.clone());
        db.set(
            "storeQuery",
            lua.create_function(move |lua, sql: String| {
                let rows = fetch(&handle, &conn, &sql).map_err(|e| sql_error(&sql, &e))?;
                if rows.is_empty() {
                    return Ok(LuaValue::Boolean(false));
                }
                let result = lua.create_userdata(DbResultSet::from_rows(&rows))?;
                Ok(LuaValue::UserData(result))
            })?,
        )?;
        lua.globals().set("db", db)?;

        let logger = lua.create_table()?;
        logger.set("info", lua.create_function(|_, text: String| {
            info!("{text}");
            Ok(())
        })?)?;
        for name in ["warn", "error"] {
            logger.set(name, lua.create_function(|_, text: String| {
                warn!("{text}");
                Ok(())
            })?)?;
        }
        lua.globals().set("logger", logger)?;

        // Result.getNumber(handle, coluna) -> handle:getNumber(coluna)
        lua.load(
            "Result = setmetatable({}, { __index = function(_, method)
                return function(handle, ...) return handle[method](handle, ...) end
            end })",
        )
        .exec()
    }
}

fn run_file(lua: &Lua, path: &Path, argument: i32) -> Result<()> {
    let source = std::fs::read_to_string(path)
        .with_context(|| format!("nao consegui ler {}", path.display()))?;
    let globals = lua.globals();
    let run = || -> LuaResult<LuaValue> {
        // Sem isto, um arquivo sem a funcao repetiria a migracao anterior.
        globals.set("onUpdateDatabase", LuaNil)?;
        lua.load(source).set_name(format!("@{}", path.display())).exec()?;
        globals.get::<LuaFunction>("onUpdateDatabase")?.call(argument)
    };
    let result = run().map_err(lua_error)?;
    ensure!(
        !matches!(result, LuaValue::Boolean(false)),
        "{} devolveu false",
        path.display()
    );
    Ok(())
}

fn sql_error(sql: &str, error: &sqlx::Error) -> LuaError {
    LuaError::RuntimeError(format!("{error}\nSQL: {}", sql.trim()))
}

/// `mlua::Error` nao e `Send`, entao vira texto para sair da thread.
fn lua_error(error: LuaError) -> anyhow::Error {
    anyhow::anyhow!("{error}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn migrations_dir() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("data/migrations")
    }

    #[test]
    fn shared_versions_follow_crystal() {
        assert_eq!(detect_origin(0, false).unwrap(), Origin::Crystal);
        assert_eq!(detect_origin(47, false).unwrap(), Origin::Crystal);
    }

    #[test]
    fn same_number_is_told_apart_by_the_crystal_table() {
        assert_eq!(detect_origin(56, false).unwrap(), Origin::Canary);
        assert_eq!(detect_origin(56, true).unwrap(), Origin::Crystal);
        assert_eq!(detect_origin(70, true).unwrap(), Origin::Crystal);
    }

    #[test]
    fn unknown_canary_version_is_refused() {
        assert!(detect_origin(58, false).is_err());
    }

    #[test]
    fn migrations_are_complete_and_match_the_schema() {
        let versions: Vec<i32> = list_migrations(&migrations_dir())
            .unwrap()
            .into_iter()
            .map(|(version, _)| version)
            .collect();
        let latest = *versions.last().unwrap();
        assert_eq!(versions, (1..=latest).collect::<Vec<_>>());

        let schema = include_str!("../../../schema.sql");
        assert!(schema.contains(&format!("('db_version', '{latest}', 1)")));
    }

    #[test]
    fn missing_directory_is_an_error() {
        assert!(list_migrations(Path::new("/nao/existe")).is_err());
    }
}
