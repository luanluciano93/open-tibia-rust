//! Backup when the server closes (`mysqlDatabaseBackup`) and optimisation when it
//! starts (`startupDatabaseOptimization`). C++ `Database::createDatabaseBackup` and
//! `DatabaseManager::optimizeTables`.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{bail, Context, Result};
use sqlx::MySqlPool;
use tracing::{error, info};

use crate::config::ServerConfig;

const FOLDER: &str = "database_backup";
const KEPT: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// Rebuild the tables with space to give back.
pub async fn optimize_tables(pool: &MySqlPool) {
    let tables: Result<Vec<String>, sqlx::Error> = sqlx::query_scalar(
        "SELECT CAST(`TABLE_NAME` AS CHAR) FROM `information_schema`.`TABLES` \
         WHERE `TABLE_SCHEMA` = DATABASE() AND `DATA_FREE` > 0",
    )
    .fetch_all(pool)
    .await;
    let tables = match tables {
        Ok(tables) => tables,
        Err(e) => return error!("Cannot tell which tables to optimize: {e}"),
    };
    for table in tables {
        match sqlx::query(&format!("OPTIMIZE TABLE `{table}`")).fetch_all(pool).await {
            Ok(_) => info!("Optimized table {table}"),
            Err(e) => error!("Table {table} was not optimized: {e}"),
        }
    }
}

/// A compressed dump in `database_backup/<day>/`; the ones over a week old go.
pub fn backup(config: &ServerConfig) {
    let folder = Path::new(FOLDER);
    let made = ["mysqldump", "mariadb-dump"]
        .into_iter()
        .find(|program| Command::new(program).arg("--version").stdout(Stdio::null()).status().is_ok())
        .context("mysqldump is not installed")
        .and_then(|program| dump(program, config, folder));
    match made {
        Ok(file) => {
            info!("Database backup: {}", file.display());
            if let Err(e) = remove_old(folder) {
                error!("Old backups were not removed: {e:#}");
            }
        }
        Err(e) => error!("THE DATABASE BACKUP FAILED: {e:#}"),
    }
}

fn dump(program: &str, config: &ServerConfig, folder: &Path) -> Result<PathBuf> {
    let since = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs() as i64;
    let now = crate::items::description::date_text(since);
    let (day, time) = now.split_once(' ').context("no time in the date")?;
    let folder = folder.join(day);
    fs::create_dir_all(&folder)?;
    let file = folder.join(format!("backup_{}.sql.gz", time.replace(':', "-")));

    let login = LoginFile::create(&folder.join("login.cnf"), config)?;
    let mut child = Command::new(program)
        .arg(format!("--defaults-extra-file={}", login.0.display()))
        .arg(&config.mysql_db)
        .stdout(Stdio::piped())
        .spawn()
        .with_context(|| program.to_string())?;
    let mut output = child.stdout.take().context("no output")?;
    let mut compressed = flate2::write::GzEncoder::new(create_private(&file)?, flate2::Compression::best());
    let copied = std::io::copy(&mut output, &mut compressed);
    let status = child.wait()?;
    let written = copied.and_then(|_| compressed.finish()).and_then(|file| file.sync_all());
    if !status.success() || written.is_err() {
        // Half a dump must not pass for a backup.
        fs::remove_file(&file)?;
        written?;
        bail!("{program}: {status}");
    }
    Ok(file)
}

/// The password, away from the command line that everybody can see.
struct LoginFile(PathBuf);

impl LoginFile {
    fn create(path: &Path, config: &ServerConfig) -> Result<Self> {
        let quoted = |text: &str| text.replace('\\', "\\\\").replace('"', "\\\"");
        let file = Self(path.to_path_buf());
        write!(
            create_private(path)?,
            "[client]\nuser=\"{}\"\npassword=\"{}\"\nhost=\"{}\"\nport={}\n",
            quoted(&config.mysql_user),
            quoted(&config.mysql_pass),
            quoted(&config.mysql_host),
            config.mysql_port
        )?;
        Ok(file)
    }
}

impl Drop for LoginFile {
    fn drop(&mut self) {
        if let Err(e) = fs::remove_file(&self.0) {
            error!("{} has the password of the database and was not removed: {e}", self.0.display());
        }
    }
}

/// Only for the user of the server.
fn create_private(path: &Path) -> Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path).with_context(|| path.display().to_string())
}

fn remove_old(folder: &Path) -> Result<()> {
    for day in fs::read_dir(folder)? {
        let day = day?.path();
        if !day.is_dir() {
            continue;
        }
        for file in fs::read_dir(&day)? {
            let file = file?.path();
            let is_backup = file.extension().is_some_and(|extension| extension == "gz");
            let age = fs::metadata(&file)?.modified()?.elapsed().unwrap_or_default();
            if is_backup && age > KEPT {
                fs::remove_file(&file)?;
                info!("Removed old backup {}", file.display());
            }
        }
    }
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    /// A program that prints the login file it was given and the database.
    fn program(folder: &Path, exit: u8) -> String {
        let path = folder.join(format!("dump{exit}"));
        let script = format!("#!/bin/sh\ncat \"${{1#--defaults-extra-file=}}\"\necho \"db=$2\"\nexit {exit}\n");
        fs::write(&path, script).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        path.display().to_string()
    }

    #[test]
    fn the_dump_is_compressed_and_the_password_does_not_stay() {
        let folder = std::env::temp_dir().join(format!("otr_backup_{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let mut config = ServerConfig::default();
        (config.mysql_db, config.mysql_pass) = ("jogo".into(), "a\"b\\c".into());

        let file = dump(&program(&folder, 0), &config, &folder.join("ok")).unwrap();
        let mut text = String::new();
        std::io::Read::read_to_string(&mut flate2::read::GzDecoder::new(fs::File::open(&file).unwrap()), &mut text)
            .unwrap();
        assert!(text.contains(r#"password="a\"b\\c""#) && text.ends_with("db=jogo\n"), "{text}");
        assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(fs::read_dir(file.parent().unwrap()).unwrap().count(), 1, "only the backup stays");

        assert!(dump(&program(&folder, 3), &config, &folder.join("failed")).is_err());
        let day = fs::read_dir(folder.join("failed")).unwrap().next().unwrap().unwrap().path();
        assert_eq!(fs::read_dir(day).unwrap().count(), 0, "half a dump is not kept");

        let old = fs::File::options().write(true).open(&file).unwrap();
        old.set_modified(SystemTime::now() - KEPT - Duration::from_secs(60)).unwrap();
        remove_old(&folder.join("ok")).unwrap();
        assert!(!file.exists());
        fs::remove_dir_all(&folder).unwrap();
    }
}
