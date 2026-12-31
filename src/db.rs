use std::fs::{self, OpenOptions};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::{Connection, OpenFlags, Params, Transaction, TransactionBehavior};

use crate::error::{Error, Result};
use crate::model::{DATE_LENGTH, Memory, SHORT_ID_LENGTH};

pub const APPLICATION_ID: i32 = 0x4D45_4D54;
/// Changes with every schema that earlier versions of the program cannot use.
pub const FORMAT_VERSION: i32 = 3;
pub const FIRST_FORMAT: i32 = 1;
/// Each one leads to the next format, starting from the first.
const MIGRATIONS: [&str; 2] = [include_str!("migrations/2.sql"), include_str!("migrations/3.sql")];
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);
const TIMESTAMP_FORMAT: &str = "%Y-%m-%dT%H:%M:%fZ";
const CONNECTION_SETTINGS: &str = "
    PRAGMA journal_mode = WAL;
    PRAGMA foreign_keys = ON;
    PRAGMA secure_delete = ON;";

/// The database in the user's data directory. MCP clients start servers from varying working
/// directories, so a relative path would lead to several databases.
pub fn default_path() -> Result<PathBuf> {
    let folder = dirs::data_local_dir().ok_or(Error::NoDataDirectory)?.join(env!("CARGO_PKG_NAME"));
    fs::create_dir_all(&folder)?;
    Ok(folder.join("memory.sqlite"))
}

/// Opens the database, creating it when absent and migrating it from earlier formats. Other
/// `SQLite` databases and unknown formats are refused.
pub fn open(path: &Path) -> Result<Connection> {
    create_private(path)?;
    let mut db = Connection::open(path)?;
    db.busy_timeout(BUSY_TIMEOUT)?;
    let tx = write(&mut db)?;
    let application_id: i32 = tx.pragma_query_value(None, "application_id", |row| row.get(0))?;
    let objects: u32 = tx.query_row("SELECT count(*) FROM sqlite_schema", [], |row| row.get(0))?;
    if objects == 0 {
        tx.execute_batch(include_str!("schema.sql"))?;
        tx.pragma_update(None, "application_id", APPLICATION_ID)?;
        tx.pragma_update(None, "user_version", FIRST_FORMAT)?;
    } else if application_id != APPLICATION_ID {
        return Err(Error::ForeignDatabase(path.display().to_string()));
    }
    let format: i32 = tx.pragma_query_value(None, "user_version", |row| row.get(0))?;
    let done = usize::try_from(format - FIRST_FORMAT).ok();
    let pending = done.and_then(|done| MIGRATIONS.get(done..)).ok_or(Error::UnknownFormat(format))?;
    if objects > 0 && !pending.is_empty() {
        keep_copy(path, format)?;
    }
    migrate(&tx, pending)?;
    tx.commit()?;
    db.execute_batch(CONNECTION_SETTINGS)?;
    Ok(db)
}

fn migrate(db: &Connection, pending: &[&str]) -> Result<()> {
    if pending.is_empty() {
        return Ok(());
    }
    pending.iter().try_for_each(|migration| db.execute_batch(migration))?;
    db.execute_batch(include_str!("views.sql"))?;
    Ok(db.pragma_update(None, "user_version", FORMAT_VERSION)?)
}

/// Saves the database as it was before a migration. The caller holds the write lock, so it
/// cannot change in the meantime.
fn keep_copy(path: &Path, format: i32) -> Result<()> {
    let copy = copy_path(path, format);
    if copy.exists() {
        fs::remove_file(&copy)?;
    }
    backup(&Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?, &copy)
}

/// Where the copy from before a migration is kept, beside the database.
pub fn copy_path(path: &Path, format: i32) -> PathBuf {
    beside(path, &format!(".format-{format}"))
}

fn beside(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    name.into()
}

/// Refuses files that are not memotide databases.
pub fn require_own(path: &Path) -> Result<()> {
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let application_id: i32 = db.pragma_query_value(None, "application_id", |row| row.get(0))?;
    if application_id == APPLICATION_ID {
        return Ok(());
    }
    Err(Error::ForeignDatabase(path.display().to_string()))
}

/// Deletes a database together with its copies from migrations and the files that `SQLite`
/// keeps beside it.
pub fn delete(path: &Path) -> Result<()> {
    require_own(path)?;
    fs::remove_file(path)?;
    let copies = (FIRST_FORMAT..FORMAT_VERSION).map(|format| copy_path(path, format));
    let sides = ["-wal", "-shm"].map(|suffix| beside(path, suffix));
    for file in copies.chain(sides).filter(|file| file.exists()) {
        fs::remove_file(file)?;
    }
    Ok(())
}

pub fn backup(db: &Connection, target: &Path) -> Result<()> {
    create_private(target)?;
    db.execute("VACUUM INTO ?1", [target.to_string_lossy()])?;
    Ok(())
}

/// Creates the file with access for its owner only. `SQLite` gives its side files the same mode.
/// Windows has no such mode; there, access follows the permissions of the folder.
///
/// An existing file is not opened, because closing it would drop the locks of all connections of
/// this process to it. Other programs could then delete the log while it is in use.
fn create_private(path: &Path) -> Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    match options.open(path) {
        Err(error) if error.kind() != ErrorKind::AlreadyExists => Err(error.into()),
        _ => Ok(()),
    }
}

/// Starts a transaction whose commit is synced to disk.
pub fn write(db: &mut Connection) -> Result<Transaction<'_>> {
    begin(db, "FULL")
}

/// Starts a transaction that a power loss may undo, for data that is cheap to lose.
pub fn write_relaxed(db: &mut Connection) -> Result<Transaction<'_>> {
    begin(db, "NORMAL")
}

fn begin<'a>(db: &'a mut Connection, synchronous: &str) -> Result<Transaction<'a>> {
    db.pragma_update(None, "synchronous", synchronous)?;
    Ok(db.transaction_with_behavior(TransactionBehavior::Immediate)?)
}

/// Merges the parts that writes add to the search index, since each part slows every search.
/// Costs nothing when there is only one.
pub fn compact_index(db: &Connection) -> Result<()> {
    db.execute("INSERT INTO memories_fts (memories_fts) VALUES ('optimize')", [])?;
    Ok(())
}

pub fn now(db: &Connection) -> Result<String> {
    Ok(db.query_row("SELECT strftime(?1, 'now')", [TIMESTAMP_FORMAT], |row| row.get(0))?)
}

/// Reads an explicit UTC instant such as `2026-01-31T08:00:00Z`, or a date as its first instant.
pub fn parse_instant(db: &Connection, value: &str) -> Result<String> {
    let start = format!("{value}T00:00:00Z");
    let instant = Some(if value.len() == DATE_LENGTH { &start } else { value })
        .filter(|value| value.contains('T') && value.ends_with('Z'));
    let parsed = instant.map(|value| timestamp(db, value)).transpose()?.flatten();
    parsed.ok_or_else(|| Error::InvalidTimestamp(value.to_owned()))
}

/// Converts an ISO 8601 date or Unix seconds to the stored format, which sorts chronologically.
pub fn timestamp(db: &Connection, value: &str) -> Result<Option<String>> {
    let mut statement = db.prepare_cached("SELECT strftime(?1, ?2, 'auto')")?;
    Ok(statement.query_row([TIMESTAMP_FORMAT, value], |row| row.get(0))?)
}

/// Runs a query whose first column is a `records.record` value.
pub fn memories(db: &Connection, sql: &str, params: impl Params) -> Result<Vec<Memory>> {
    let mut statement = db.prepare_cached(sql)?;
    let mut rows = statement.query(params)?;
    let mut memories = Vec::new();
    while let Some(row) = rows.next()? {
        memories.push(serde_json::from_str(row.get_ref(0)?.as_str().map_err(rusqlite::Error::from)?)?);
    }
    Ok(memories)
}

/// Collects a single-column text query.
pub fn strings(db: &Connection, sql: &str, params: impl Params) -> Result<Vec<String>> {
    let mut statement = db.prepare_cached(sql)?;
    let rows = statement.query_map(params, |row| row.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The place of a memory in the order of storing.
pub fn position(db: &Connection, memory: &Memory) -> Result<i64> {
    Ok(db.query_row("SELECT seq FROM memories WHERE id = ?1", [&memory.id], |row| row.get(0))?)
}

/// Finds a memory by full id or by any unambiguous prefix.
pub fn find(db: &Connection, id: &str) -> Result<Memory> {
    if id.len() < SHORT_ID_LENGTH {
        return Err(Error::IdTooShort(id.to_owned()));
    }
    let sql = "SELECT record FROM records WHERE id >= ?1 AND id < ?1 || 'g' LIMIT 2";
    let mut matches = memories(db, sql, [id])?;
    match matches.len() {
        0 => Err(Error::NotFound(id.to_owned())),
        1 => Ok(matches.remove(0)),
        _ => Err(Error::AmbiguousId(id.to_owned())),
    }
}
