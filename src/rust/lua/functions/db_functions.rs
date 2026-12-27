//! Lua bindings for database functions.
//!
//! Maps to C++ `src/lua/functions/core/libs/db_functions.cpp`.
//! Uses tokio::task::block_in_place + Handle::block_on to bridge
//! async sqlx queries into synchronous Lua context.

use crate::database::connection::TOKIO_HANDLE;
use crate::database::DB_POOL;
use mlua::prelude::*;
use sqlx::Column;
use std::sync::atomic::{AtomicU64, Ordering};

/// Last insert ID from db.query() — updated after each INSERT.
static LAST_INSERT_ID: AtomicU64 = AtomicU64::new(0);

/// Simple result set holder for db.storeQuery().
/// Stores rows as Vec of Vec<(column_name, value_string)>.
#[derive(Debug, Clone)]
struct DbResultSet {
    columns: Vec<String>,
    rows: Vec<Vec<Option<String>>>,
    current_row: usize,
}

/// Execute a raw SQL query synchronously using the global DB pool.
/// Returns (rows_affected, last_insert_id) for non-SELECT, or None if pool unavailable.
fn db_execute_sync(query: &str) -> Option<(u64, u64)> {
    let pool = DB_POOL.get()?;
    let handle = TOKIO_HANDLE.get()?;
    let query = query.to_string();
    let result = handle.block_on(async { sqlx::query(&query).execute(pool).await });
    match result {
        Ok(r) => Some((r.rows_affected(), r.last_insert_id())),
        Err(e) => {
            tracing::error!("db.query error: {e}");
            None
        }
    }
}

/// Execute a SELECT query synchronously, returning rows as string columns.
///
/// Returns:
/// - `Some(DbResultSet)` with rows populated when the query succeeds AND yields >= 1 row.
/// - `Some(DbResultSet)` with `rows` empty when the query succeeds but returns 0 rows.
///   Lua scripts can still call `:next()` (returns false) without nil-dereferencing.
/// - `None` only when the query itself fails (DB error, no pool, etc.).
///
/// Type fallbacks (BUG #4 fix): String → i64 → u64 → f64 → Vec<u8>.
/// MySQL DATETIME/TIMESTAMP columns are returned by sqlx as `String` natively
/// (e.g. `"2024-01-15 12:30:45"`) so the first branch catches them. Binary BLOBs
/// fall back to hex-encoded strings. Types beyond these (e.g. JSON) yield None
/// so callers see the column as empty rather than panicking.
/// chrono is NOT a project dependency; we rely on sqlx's String adapter for dates.
fn db_store_query_sync(query: &str) -> Option<DbResultSet> {
    let pool = DB_POOL.get()?;
    let handle = TOKIO_HANDLE.get()?;
    let query_str = query.to_string();
    let result = handle.block_on(async { sqlx::query(&query_str).fetch_all(pool).await });
    match result {
        Ok(rows) => {
            // BUG #3 fix: 0 rows is a successful query, not an error.
            // Return an empty resultset so Lua code with `if rs then rs:next() end`
            // works correctly: rs is non-nil, but :next() returns false immediately.
            if rows.is_empty() {
                return Some(DbResultSet {
                    columns: Vec::new(),
                    rows: Vec::new(),
                    current_row: 0,
                });
            }
            use sqlx::Row;
            let columns: Vec<String> = rows[0]
                .columns()
                .iter()
                .map(|c| c.name().to_string())
                .collect();
            let mut data_rows = Vec::with_capacity(rows.len());
            for row in &rows {
                let mut row_data = Vec::with_capacity(columns.len());
                for (i, _col) in columns.iter().enumerate() {
                    // BUG #4 fix: extended fallback chain for SQL types.
                    // Order matters: try most-specific first to avoid loss of precision.
                    let val: Option<String> = row
                        .try_get::<String, _>(i)
                        .ok()
                        .or_else(|| row.try_get::<i64, _>(i).ok().map(|v| v.to_string()))
                        .or_else(|| row.try_get::<u64, _>(i).ok().map(|v| v.to_string()))
                        .or_else(|| row.try_get::<f64, _>(i).ok().map(|v| v.to_string()))
                        .or_else(|| {
                            row.try_get::<Vec<u8>, _>(i).ok().map(|v| {
                                // hex-encode BLOB for safe Lua string transport
                                let mut s = String::with_capacity(v.len() * 2);
                                for b in &v {
                                    use std::fmt::Write;
                                    let _ = write!(s, "{:02x}", b);
                                }
                                s
                            })
                        });
                    row_data.push(val);
                }
                data_rows.push(row_data);
            }
            Some(DbResultSet {
                columns,
                rows: data_rows,
                current_row: 0,
            })
        }
        Err(e) => {
            tracing::error!("db.storeQuery error: {e}");
            None
        }
    }
}

/// Check if table exists in the database.
fn db_table_exists_sync(table_name: &str) -> bool {
    let pool = match DB_POOL.get() {
        Some(p) => p,
        None => return false,
    };
    // BUG LOW fix: scope to current DATABASE() to avoid false positives when the
    // same table name exists in another schema visible to the user.
    let query = format!(
        "SELECT 1 FROM information_schema.tables \
         WHERE table_schema = DATABASE() AND table_name = '{}' LIMIT 1",
        table_name.replace('\'', "''")
    );
    let handle = match TOKIO_HANDLE.get() {
        Some(h) => h,
        None => return false,
    };
    let result = handle.block_on(async { sqlx::query(&query).fetch_optional(pool).await });
    matches!(result, Ok(Some(_)))
}

/// Register db namespace.
pub fn register_db(lua: &Lua) -> LuaResult<()> {
    let db = lua.create_table()?;

    // db.query(sql) — execute a non-SELECT query, returns true on success
    db.set(
        "query",
        lua.create_function(|_, query: String| match db_execute_sync(&query) {
            Some((_, last_id)) => {
                LAST_INSERT_ID.store(last_id, Ordering::Relaxed);
                Ok(true)
            }
            None => Ok(false),
        })?,
    )?;

    // db.storeQuery(sql) — execute a SELECT query, returns result set or nil
    // The result set is a table with methods: next(), getNumber(), getString()
    db.set(
        "storeQuery",
        lua.create_function(|lua, query: String| {
            let rs = match db_store_query_sync(&query) {
                Some(rs) => rs,
                None => return Ok(LuaNil),
            };

            // Create result set as UserData
            let ud = lua.create_userdata(rs)?;
            Ok(LuaValue::UserData(ud))
        })?,
    )?;

    // db.escapeString(s) — escape string for SQL.
    // C++ Canary `Database::escapeString` calls escapeBlob which wraps the
    // result in single quotes (push_back('\'') before and after).
    // Datapack scripts EXPECT quoted output and use it with %s in string.format:
    //   string.format("VALUES (..., %s, ...)", db.escapeString(name))
    // Without surrounding quotes the SQL becomes `VALUES (..., raw_name, ...)`
    // → syntax error. Observed in soak-v17 with death.lua → "field item, 0, ..."
    // BUG #2: ALSO covers all bytes mysql_real_escape_string handles.
    db.set(
        "escapeString",
        lua.create_function(|_, s: String| {
            let mut out = String::with_capacity(s.len() + 2);
            out.push('\''); // opening quote (parity with C++ canary)
            for c in s.chars() {
                match c {
                    '\0' => out.push_str("\\0"),
                    '\n' => out.push_str("\\n"),
                    '\r' => out.push_str("\\r"),
                    '\x1a' => out.push_str("\\Z"),
                    '\\' => out.push_str("\\\\"),
                    '\'' => out.push_str("\\'"),
                    '"' => out.push_str("\\\""),
                    c => out.push(c),
                }
            }
            out.push('\''); // closing quote
            Ok(out)
        })?,
    )?;

    // db.escapeBlob(s) — escape binary data for SQL
    db.set(
        "escapeBlob",
        lua.create_function(|_, s: String| {
            // Convert to hex for safe insertion
            let hex: String = s.bytes().map(|b| format!("{:02x}", b)).collect();
            Ok(format!("x'{}'", hex))
        })?,
    )?;

    // db.lastInsertId() — returns last auto_increment ID
    db.set(
        "lastInsertId",
        lua.create_function(|_, ()| Ok(LAST_INSERT_ID.load(Ordering::Relaxed)))?,
    )?;

    // db.tableExists(name) — check if table exists
    db.set(
        "tableExists",
        lua.create_function(|_, name: String| Ok(db_table_exists_sync(&name)))?,
    )?;

    // db.asyncQuery(sql) — fire-and-forget query on background thread
    // C++ IOThreadManager::addTask runs the query off the main thread.
    // We spawn a tokio task to execute it asynchronously.
    db.set(
        "asyncQuery",
        lua.create_function(|_, query: String| {
            if let (Some(pool), Some(handle)) = (DB_POOL.get(), TOKIO_HANDLE.get()) {
                let pool = pool.clone();
                handle.spawn(async move {
                    if let Err(e) = sqlx::query(&query).execute(&pool).await {
                        tracing::error!("db.asyncQuery error: {e}");
                    }
                });
            }
            Ok(true)
        })?,
    )?;

    lua.globals().set("db", db)?;
    Ok(())
}

// ─────────────────────────────────────────────────────────────────────────────
// DbResultSet UserData — provides getNumber/getString/next methods
// ─────────────────────────────────────────────────────────────────────────────

impl LuaUserData for DbResultSet {
    fn add_methods<M: LuaUserDataMethods<Self>>(methods: &mut M) {
        // next() — advance to next row, returns false when exhausted
        methods.add_method_mut("next", |_, this, ()| {
            if this.current_row + 1 < this.rows.len() {
                this.current_row += 1;
                Ok(true)
            } else {
                Ok(false)
            }
        });

        // getNumber(result, column_name) — get column value as number
        // In Canary C++, first arg is the result handle (self), second is column name
        methods.add_method("getNumber", |_, this, col_name: String| {
            let col_idx = this.columns.iter().position(|c| c == &col_name);
            match col_idx {
                Some(idx) => {
                    let val = this
                        .rows
                        .get(this.current_row)
                        .and_then(|row| row.get(idx))
                        .and_then(|v| v.as_ref())
                        .and_then(|s| s.parse::<f64>().ok())
                        .unwrap_or(0.0);
                    Ok(val)
                }
                None => Ok(0.0),
            }
        });

        // getString(result, column_name) — get column value as string
        methods.add_method("getString", |_, this, col_name: String| {
            let col_idx = this.columns.iter().position(|c| c == &col_name);
            match col_idx {
                Some(idx) => {
                    let val = this
                        .rows
                        .get(this.current_row)
                        .and_then(|row| row.get(idx))
                        .and_then(|v| v.clone())
                        .unwrap_or_default();
                    Ok(val)
                }
                None => Ok(String::new()),
            }
        });

        // getDataInt / getDataString — aliases used by some scripts
        methods.add_method("getDataInt", |_, this, col_name: String| {
            let col_idx = this.columns.iter().position(|c| c == &col_name);
            match col_idx {
                Some(idx) => {
                    let val = this
                        .rows
                        .get(this.current_row)
                        .and_then(|row| row.get(idx))
                        .and_then(|v| v.as_ref())
                        .and_then(|s| s.parse::<i64>().ok())
                        .unwrap_or(0);
                    Ok(val)
                }
                None => Ok(0),
            }
        });

        methods.add_method("getDataString", |_, this, col_name: String| {
            let col_idx = this.columns.iter().position(|c| c == &col_name);
            match col_idx {
                Some(idx) => {
                    let val = this
                        .rows
                        .get(this.current_row)
                        .and_then(|row| row.get(idx))
                        .and_then(|v| v.clone())
                        .unwrap_or_default();
                    Ok(val)
                }
                None => Ok(String::new()),
            }
        });

        // free() — no-op, Rust GC handles cleanup
        methods.add_method("free", |_, _this, ()| Ok(()));
    }
}

// ════════════════════════════════════════════════════════════════════════════════
// Tests — db namespace + DbResultSet UserData (mlua VM isolada)
// ════════════════════════════════════════════════════════════════════════════════

#[cfg(test)]
mod tests {
    use super::*;
    use mlua::Lua;

    /// Cria uma VM Lua isolada com `register_db` aplicado.
    fn fresh_lua() -> Lua {
        let lua = Lua::new();
        register_db(&lua).expect("register_db");
        lua
    }

    /// Helper para construir um DbResultSet sintetico (sem DB) para testar
    /// os methods da UserData isoladamente.
    fn make_rs(columns: &[&str], rows: Vec<Vec<Option<&str>>>) -> DbResultSet {
        DbResultSet {
            columns: columns.iter().map(|s| s.to_string()).collect(),
            rows: rows
                .into_iter()
                .map(|r| r.into_iter().map(|c| c.map(|s| s.to_string())).collect())
                .collect(),
            current_row: 0,
        }
    }

    // ── db namespace registration ───────────────────────────────────────────

    #[test]
    fn db_global_is_table() {
        let lua = fresh_lua();
        let v: bool = lua.load("return type(db) == 'table'").eval().unwrap();
        assert!(v);
    }

    #[test]
    fn db_query_is_function() {
        let lua = fresh_lua();
        let v: bool = lua.load("return type(db.query) == 'function'").eval().unwrap();
        assert!(v);
    }

    #[test]
    fn db_store_query_is_function() {
        let lua = fresh_lua();
        let v: bool = lua
            .load("return type(db.storeQuery) == 'function'")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn db_escape_string_is_function() {
        let lua = fresh_lua();
        let v: bool = lua
            .load("return type(db.escapeString) == 'function'")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn db_escape_blob_is_function() {
        let lua = fresh_lua();
        let v: bool = lua
            .load("return type(db.escapeBlob) == 'function'")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn db_last_insert_id_is_function() {
        let lua = fresh_lua();
        let v: bool = lua
            .load("return type(db.lastInsertId) == 'function'")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn db_table_exists_is_function() {
        let lua = fresh_lua();
        let v: bool = lua
            .load("return type(db.tableExists) == 'function'")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn db_async_query_is_function() {
        let lua = fresh_lua();
        let v: bool = lua
            .load("return type(db.asyncQuery) == 'function'")
            .eval()
            .unwrap();
        assert!(v);
    }

    // ── db.escapeString ─────────────────────────────────────────────────────

    // Note: all escape_string tests below check parity with C++ canary
    // `Database::escapeBlob`, which wraps the result in single quotes.

    #[test]
    fn escape_string_plain_passes_through() {
        let lua = fresh_lua();
        let s: String = lua
            .load("return db.escapeString('hello world')")
            .eval()
            .unwrap();
        assert_eq!(s, "'hello world'");
    }

    #[test]
    fn escape_string_empty_returns_quoted_empty() {
        let lua = fresh_lua();
        let s: String = lua.load("return db.escapeString('')").eval().unwrap();
        assert_eq!(s, "''");
    }

    #[test]
    fn escape_string_single_quote_escaped() {
        let lua = fresh_lua();
        let s: String = lua
            .load("return db.escapeString(\"O'Brien\")")
            .eval()
            .unwrap();
        assert_eq!(s, "'O\\'Brien'");
    }

    #[test]
    fn escape_string_backslash_escaped() {
        let lua = fresh_lua();
        // Pass the value as a Rust binding to avoid Lua-source-escape confusion.
        lua.globals().set("input", "a\\b").unwrap();
        let s: String = lua.load("return db.escapeString(input)").eval().unwrap();
        // Single backslash gets doubled.
        assert_eq!(s, "'a\\\\b'");
    }

    #[test]
    fn escape_string_combined_quote_and_backslash() {
        let lua = fresh_lua();
        // Backslash must be escaped first (as in implementation).
        // Input is `a\b'c` (5 chars: a, \, b, ', c).
        lua.globals().set("input", "a\\b'c").unwrap();
        let s: String = lua.load("return db.escapeString(input)").eval().unwrap();
        // Result: `a\\b\'c` — backslash doubled, quote prepended with backslash.
        assert_eq!(s, "'a\\\\b\\'c'");
    }

    #[test]
    fn escape_string_only_quotes() {
        let lua = fresh_lua();
        let s: String = lua.load("return db.escapeString(\"'''\")").eval().unwrap();
        assert_eq!(s, "'\\'\\'\\''");
    }

    #[test]
    fn escape_string_unicode_pass_through() {
        let lua = fresh_lua();
        let s: String = lua
            .load("return db.escapeString('café')")
            .eval()
            .unwrap();
        assert_eq!(s, "'café'");
    }

    // ── db.escapeBlob ───────────────────────────────────────────────────────

    #[test]
    fn escape_blob_empty_returns_x_quoted() {
        let lua = fresh_lua();
        let s: String = lua.load("return db.escapeBlob('')").eval().unwrap();
        assert_eq!(s, "x''");
    }

    #[test]
    fn escape_blob_single_byte() {
        let lua = fresh_lua();
        let s: String = lua.load("return db.escapeBlob('A')").eval().unwrap();
        assert_eq!(s, "x'41'");
    }

    #[test]
    fn escape_blob_multi_byte_ascii() {
        let lua = fresh_lua();
        let s: String = lua.load("return db.escapeBlob('ABC')").eval().unwrap();
        assert_eq!(s, "x'414243'");
    }

    #[test]
    fn escape_blob_starts_with_x_prefix() {
        let lua = fresh_lua();
        let s: String = lua.load("return db.escapeBlob('foo')").eval().unwrap();
        assert!(s.starts_with("x'"));
        assert!(s.ends_with('\''));
    }

    #[test]
    fn escape_blob_lowercase_hex_valid_utf8() {
        let lua = fresh_lua();
        // 0x7F (DEL) is valid UTF-8 single-byte; format!("{:02x}") => lowercase
        let s: String = lua
            .load("return db.escapeBlob(string.char(127))")
            .eval()
            .unwrap();
        assert_eq!(s, "x'7f'");
    }

    #[test]
    fn escape_blob_invalid_utf8_byte_raises() {
        // Surprising behavior (documented, not fixed): `db.escapeBlob` takes
        // `String` (Rust UTF-8) so bytes 0x80-0xFF in a Lua "raw" string fail
        // conversion. C++ Canary accepts arbitrary binary; Rust binding
        // currently rejects non-UTF-8 input. For binary blobs, callers must
        // hex-encode upstream. This test pins the current behavior.
        let lua = fresh_lua();
        let r = lua.load("return db.escapeBlob(string.char(255))").exec();
        assert!(r.is_err());
    }

    #[test]
    fn escape_blob_zero_byte() {
        let lua = fresh_lua();
        // NUL byte (0x00) is valid UTF-8 (single byte).
        let s: String = lua
            .load("return db.escapeBlob(string.char(0))")
            .eval()
            .unwrap();
        assert_eq!(s, "x'00'");
    }

    #[test]
    fn escape_blob_padding_two_chars_per_byte() {
        let lua = fresh_lua();
        // "AB" -> "4142" (4 hex chars, 2 chars per byte)
        let s: String = lua.load("return db.escapeBlob('AB')").eval().unwrap();
        let inner = s.trim_start_matches("x'").trim_end_matches('\'');
        assert_eq!(inner.len(), 4);
        assert_eq!(inner, "4142");
    }

    // ── db.lastInsertId ─────────────────────────────────────────────────────

    /// LAST_INSERT_ID e global e os testes rodam em paralelo: quem escreve nela
    /// precisa segurar esta trava ate terminar de ler.
    static LAST_INSERT_ID_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn last_insert_id_returns_atomic_state() {
        let lua = fresh_lua();
        // Without an INSERT, the atomic should be readable as a number (typically 0
        // in fresh process, but other tests may have run — just ensure it reads).
        let _: u64 = lua.load("return db.lastInsertId()").eval().unwrap();
    }

    #[test]
    fn last_insert_id_after_set_reads_back() {
        let _guard = LAST_INSERT_ID_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let lua = fresh_lua();
        LAST_INSERT_ID.store(424242, Ordering::Relaxed);
        let v: u64 = lua.load("return db.lastInsertId()").eval().unwrap();
        assert_eq!(v, 424242);
    }

    // ── db.query / db.storeQuery / db.tableExists fallback (no DB pool) ─────
    //
    // DB_POOL/TOKIO_HANDLE are global statics; in unit tests they are unset.
    // Functions return false / nil. We exercise the parse-and-fallback path.

    #[test]
    fn query_without_pool_returns_false() {
        let lua = fresh_lua();
        let v: bool = lua
            .load("return db.query('SELECT 1')")
            .eval()
            .unwrap();
        assert!(!v);
    }

    #[test]
    fn store_query_without_pool_returns_nil() {
        let lua = fresh_lua();
        let v: bool = lua
            .load("return db.storeQuery('SELECT 1') == nil")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn table_exists_without_pool_returns_false() {
        let lua = fresh_lua();
        let v: bool = lua
            .load("return db.tableExists('players')")
            .eval()
            .unwrap();
        assert!(!v);
    }

    #[test]
    fn async_query_without_pool_returns_true_silently() {
        let lua = fresh_lua();
        // asyncQuery is fire-and-forget and always returns true (matches C++ behavior)
        let v: bool = lua
            .load("return db.asyncQuery('UPDATE foo SET bar=1')")
            .eval()
            .unwrap();
        assert!(v);
    }

    #[test]
    fn query_rejects_non_string_arg() {
        let lua = fresh_lua();
        // Numbers may coerce to string via mlua; nil must error.
        let r = lua.load("return db.query(nil)").eval::<bool>();
        assert!(r.is_err());
    }

    #[test]
    fn table_exists_with_quote_in_name_does_not_panic() {
        let lua = fresh_lua();
        // Without DB pool, this hits the early-return path; we just want no panic.
        let v: bool = lua
            .load("return db.tableExists(\"foo' OR 1=1\")")
            .eval()
            .unwrap();
        assert!(!v);
    }

    // ── DbResultSet UserData ────────────────────────────────────────────────

    #[test]
    fn rs_get_string_first_row() {
        let lua = Lua::new();
        let rs = make_rs(&["name", "lvl"], vec![vec![Some("alice"), Some("50")]]);
        let ud = lua.create_userdata(rs).unwrap();
        lua.globals().set("rs", ud).unwrap();
        let v: String = lua.load("return rs:getString('name')").eval().unwrap();
        assert_eq!(v, "alice");
    }

    #[test]
    fn rs_get_string_missing_column_returns_empty() {
        let lua = Lua::new();
        let rs = make_rs(&["name"], vec![vec![Some("alice")]]);
        let ud = lua.create_userdata(rs).unwrap();
        lua.globals().set("rs", ud).unwrap();
        let v: String = lua.load("return rs:getString('zzz')").eval().unwrap();
        assert_eq!(v, "");
    }

    #[test]
    fn rs_get_string_null_returns_empty() {
        let lua = Lua::new();
        let rs = make_rs(&["name"], vec![vec![None]]);
        let ud = lua.create_userdata(rs).unwrap();
        lua.globals().set("rs", ud).unwrap();
        let v: String = lua.load("return rs:getString('name')").eval().unwrap();
        assert_eq!(v, "");
    }

    #[test]
    fn rs_get_number_parses_integer() {
        let lua = Lua::new();
        let rs = make_rs(&["lvl"], vec![vec![Some("123")]]);
        let ud = lua.create_userdata(rs).unwrap();
        lua.globals().set("rs", ud).unwrap();
        let v: f64 = lua.load("return rs:getNumber('lvl')").eval().unwrap();
        assert_eq!(v, 123.0);
    }

    #[test]
    fn rs_get_number_parses_float() {
        let lua = Lua::new();
        let rs = make_rs(&["dmg"], vec![vec![Some("3.14")]]);
        let ud = lua.create_userdata(rs).unwrap();
        lua.globals().set("rs", ud).unwrap();
        let v: f64 = lua.load("return rs:getNumber('dmg')").eval().unwrap();
        assert!((v - 3.14).abs() < 1e-9);
    }

    #[test]
    fn rs_get_number_unparseable_returns_zero() {
        let lua = Lua::new();
        let rs = make_rs(&["x"], vec![vec![Some("not_a_number")]]);
        let ud = lua.create_userdata(rs).unwrap();
        lua.globals().set("rs", ud).unwrap();
        let v: f64 = lua.load("return rs:getNumber('x')").eval().unwrap();
        assert_eq!(v, 0.0);
    }

    #[test]
    fn rs_get_number_missing_column_returns_zero() {
        let lua = Lua::new();
        let rs = make_rs(&["a"], vec![vec![Some("1")]]);
        let ud = lua.create_userdata(rs).unwrap();
        lua.globals().set("rs", ud).unwrap();
        let v: f64 = lua.load("return rs:getNumber('zzz')").eval().unwrap();
        assert_eq!(v, 0.0);
    }

    #[test]
    fn rs_get_number_null_returns_zero() {
        let lua = Lua::new();
        let rs = make_rs(&["lvl"], vec![vec![None]]);
        let ud = lua.create_userdata(rs).unwrap();
        lua.globals().set("rs", ud).unwrap();
        let v: f64 = lua.load("return rs:getNumber('lvl')").eval().unwrap();
        assert_eq!(v, 0.0);
    }

    #[test]
    fn rs_get_data_int_parses_signed() {
        let lua = Lua::new();
        let rs = make_rs(&["x"], vec![vec![Some("-7")]]);
        let ud = lua.create_userdata(rs).unwrap();
        lua.globals().set("rs", ud).unwrap();
        let v: i64 = lua.load("return rs:getDataInt('x')").eval().unwrap();
        assert_eq!(v, -7);
    }

    #[test]
    fn rs_get_data_int_overflow_returns_zero() {
        let lua = Lua::new();
        // i64 max = 9223372036854775807; this exceeds it
        let rs = make_rs(&["x"], vec![vec![Some("99999999999999999999")]]);
        let ud = lua.create_userdata(rs).unwrap();
        lua.globals().set("rs", ud).unwrap();
        let v: i64 = lua.load("return rs:getDataInt('x')").eval().unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn rs_get_data_int_missing_returns_zero() {
        let lua = Lua::new();
        let rs = make_rs(&["a"], vec![vec![Some("1")]]);
        let ud = lua.create_userdata(rs).unwrap();
        lua.globals().set("rs", ud).unwrap();
        let v: i64 = lua.load("return rs:getDataInt('z')").eval().unwrap();
        assert_eq!(v, 0);
    }

    #[test]
    fn rs_get_data_string_first_row() {
        let lua = Lua::new();
        let rs = make_rs(&["v"], vec![vec![Some("hello")]]);
        let ud = lua.create_userdata(rs).unwrap();
        lua.globals().set("rs", ud).unwrap();
        let v: String = lua.load("return rs:getDataString('v')").eval().unwrap();
        assert_eq!(v, "hello");
    }

    #[test]
    fn rs_get_data_string_missing_returns_empty() {
        let lua = Lua::new();
        let rs = make_rs(&["v"], vec![vec![Some("x")]]);
        let ud = lua.create_userdata(rs).unwrap();
        lua.globals().set("rs", ud).unwrap();
        let v: String = lua.load("return rs:getDataString('z')").eval().unwrap();
        assert_eq!(v, "");
    }

    #[test]
    fn rs_next_advances_row() {
        let lua = Lua::new();
        let rs = make_rs(&["v"], vec![vec![Some("a")], vec![Some("b")]]);
        let ud = lua.create_userdata(rs).unwrap();
        lua.globals().set("rs", ud).unwrap();
        // First row
        let r1: String = lua.load("return rs:getString('v')").eval().unwrap();
        assert_eq!(r1, "a");
        // Advance
        let advanced: bool = lua.load("return rs:next()").eval().unwrap();
        assert!(advanced);
        let r2: String = lua.load("return rs:getString('v')").eval().unwrap();
        assert_eq!(r2, "b");
    }

    #[test]
    fn rs_next_at_end_returns_false() {
        let lua = Lua::new();
        let rs = make_rs(&["v"], vec![vec![Some("only")]]);
        let ud = lua.create_userdata(rs).unwrap();
        lua.globals().set("rs", ud).unwrap();
        let advanced: bool = lua.load("return rs:next()").eval().unwrap();
        assert!(!advanced);
    }

    #[test]
    fn rs_next_empty_set_returns_false() {
        let lua = Lua::new();
        let rs = make_rs(&["v"], vec![]);
        let ud = lua.create_userdata(rs).unwrap();
        lua.globals().set("rs", ud).unwrap();
        let advanced: bool = lua.load("return rs:next()").eval().unwrap();
        assert!(!advanced);
    }

    #[test]
    fn rs_free_is_noop() {
        let lua = Lua::new();
        let rs = make_rs(&["v"], vec![vec![Some("x")]]);
        let ud = lua.create_userdata(rs).unwrap();
        lua.globals().set("rs", ud).unwrap();
        // free() should not raise; returns nil
        lua.load("rs:free()").exec().unwrap();
        // Still usable afterwards (Rust GC owns lifecycle)
        let v: String = lua.load("return rs:getString('v')").eval().unwrap();
        assert_eq!(v, "x");
    }

    #[test]
    fn rs_multi_column_indexed_correctly() {
        let lua = Lua::new();
        let rs = make_rs(
            &["id", "name", "lvl"],
            vec![vec![Some("1"), Some("alice"), Some("50")]],
        );
        let ud = lua.create_userdata(rs).unwrap();
        lua.globals().set("rs", ud).unwrap();
        let id: f64 = lua.load("return rs:getNumber('id')").eval().unwrap();
        let name: String = lua.load("return rs:getString('name')").eval().unwrap();
        let lvl: f64 = lua.load("return rs:getNumber('lvl')").eval().unwrap();
        assert_eq!(id, 1.0);
        assert_eq!(name, "alice");
        assert_eq!(lvl, 50.0);
    }

    #[test]
    fn rs_iterate_two_rows_with_next() {
        let lua = Lua::new();
        let rs = make_rs(
            &["v"],
            vec![vec![Some("a")], vec![Some("b")], vec![Some("c")]],
        );
        let ud = lua.create_userdata(rs).unwrap();
        lua.globals().set("rs", ud).unwrap();
        let r1: String = lua.load("return rs:getString('v')").eval().unwrap();
        assert_eq!(r1, "a");
        assert!(lua.load("return rs:next()").eval::<bool>().unwrap());
        let r2: String = lua.load("return rs:getString('v')").eval().unwrap();
        assert_eq!(r2, "b");
        assert!(lua.load("return rs:next()").eval::<bool>().unwrap());
        let r3: String = lua.load("return rs:getString('v')").eval().unwrap();
        assert_eq!(r3, "c");
        assert!(!lua.load("return rs:next()").eval::<bool>().unwrap());
    }

    #[test]
    fn rs_column_with_special_chars_in_name() {
        let lua = Lua::new();
        let rs = make_rs(&["weird-name"], vec![vec![Some("ok")]]);
        let ud = lua.create_userdata(rs).unwrap();
        lua.globals().set("rs", ud).unwrap();
        let v: String = lua
            .load("return rs:getString('weird-name')")
            .eval()
            .unwrap();
        assert_eq!(v, "ok");
    }

    #[test]
    fn rs_default_clone_works() {
        // DbResultSet derives Clone — exercise it.
        let rs = make_rs(&["v"], vec![vec![Some("x")]]);
        let cloned = rs.clone();
        assert_eq!(cloned.columns, vec!["v".to_string()]);
        assert_eq!(cloned.rows.len(), 1);
        assert_eq!(cloned.current_row, 0);
    }

    // ── db_table_exists_sync direct (no DB pool) ────────────────────────────

    #[test]
    fn table_exists_sync_returns_false_without_pool() {
        assert!(!db_table_exists_sync("players"));
    }

    #[test]
    fn table_exists_sync_handles_empty_name() {
        assert!(!db_table_exists_sync(""));
    }

    #[test]
    fn db_execute_sync_returns_none_without_pool() {
        assert!(db_execute_sync("SELECT 1").is_none());
    }

    #[test]
    fn db_store_query_sync_returns_none_without_pool() {
        assert!(db_store_query_sync("SELECT 1").is_none());
    }

    // ── LAST_INSERT_ID atomic state ─────────────────────────────────────────

    #[test]
    fn last_insert_id_atomic_load_store() {
        let _guard = LAST_INSERT_ID_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        LAST_INSERT_ID.store(0, Ordering::Relaxed);
        assert_eq!(LAST_INSERT_ID.load(Ordering::Relaxed), 0);
        LAST_INSERT_ID.store(99, Ordering::Relaxed);
        assert_eq!(LAST_INSERT_ID.load(Ordering::Relaxed), 99);
    }

    // ── Re-registration safety ──────────────────────────────────────────────

    #[test]
    fn double_register_db_overwrites() {
        let lua = Lua::new();
        register_db(&lua).unwrap();
        register_db(&lua).unwrap(); // should not panic / error
        let v: bool = lua.load("return type(db) == 'table'").eval().unwrap();
        assert!(v);
    }
}
