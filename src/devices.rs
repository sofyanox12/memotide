//! The computers that memories are stored from. A device only says where a memory comes from,
//! so searches cover the memories of all of them.

use std::fmt::{self, Display, Formatter};
use std::ops::Deref;
use std::str::FromStr;

use rusqlite::{Connection, OptionalExtension};
use serde::Serialize;
use uuid::Uuid;

use crate::db;
use crate::error::{Error, Result};

const MAX_ID_LENGTH: usize = 32;
const MAX_NAME_LENGTH: usize = 64;

const FIND: &str = "SELECT id, name FROM devices WHERE id = ?1";
const IS_TAKEN: &str = "SELECT EXISTS (SELECT 1 FROM devices WHERE name = ?1 AND id != ?2)";
const LIST: &str = "
SELECT id, name, (SELECT count(*) FROM memories WHERE device = devices.id AND retired_at IS NULL)
FROM devices ORDER BY id";

/// A permanent name for a user or device that is safe in commands and file names.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct Id(String);

impl FromStr for Id {
    type Err = Error;

    fn from_str(value: &str) -> Result<Self> {
        let is_plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit();
        let is_valid = value.len() <= MAX_ID_LENGTH
            && value.starts_with(is_plain)
            && value.chars().all(|c| is_plain(c) || c == '-' || c == '_');
        if is_valid { Ok(Self(value.to_owned())) } else { Err(Error::InvalidId(value.to_owned())) }
    }
}

impl Deref for Id {
    type Target = str;

    fn deref(&self) -> &str {
        &self.0
    }
}

impl Display for Id {
    fn fmt(&self, formatter: &mut Formatter) -> fmt::Result {
        formatter.write_str(self)
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Device {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Serialize)]
pub struct Listed {
    #[serde(flatten)]
    pub device: Device,
    /// Active memories stored from it.
    pub memories: u32,
}

/// Finds a device, adding it on its first use with its id as the name.
pub fn connect(db: &mut Connection, id: &Id) -> Result<Device> {
    if let Some(device) = find(db, id)? {
        return Ok(device);
    }
    let tx = db::write(db)?;
    require_free(&tx, id, id)?;
    tx.execute("INSERT OR IGNORE INTO devices VALUES (?1, ?1)", [&**id])?;
    tx.commit()?;
    find(db, id)?.ok_or_else(|| Error::UnknownDevice(id.to_string()))
}

/// Finds the device with this name, or adds one under a generated id.
pub fn named(db: &Connection, name: &str) -> Result<Device> {
    let name = check_name(name)?;
    let id = format!("d{}", &Uuid::new_v4().simple().to_string()[..16]);
    db.execute("INSERT INTO devices VALUES (?1, ?2) ON CONFLICT (name) DO NOTHING", [&id, name])?;
    let id = db.query_row("SELECT id FROM devices WHERE name = ?1", [name], |row| row.get(0))?;
    Ok(Device { id, name: name.to_owned() })
}

pub fn list(db: &Connection) -> Result<Vec<Listed>> {
    let mut statement = db.prepare(LIST)?;
    let rows = statement.query_map([], |row| {
        Ok(Listed { device: Device { id: row.get(0)?, name: row.get(1)? }, memories: row.get(2)? })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Changes the name shown with all memories of a device.
pub fn rename(db: &mut Connection, id: &Id, name: &str) -> Result<()> {
    let name = check_name(name)?;
    let tx = db::write(db)?;
    require_free(&tx, id, name)?;
    if tx.execute("UPDATE devices SET name = ?2 WHERE id = ?1", [&**id, name])? == 0 {
        return Err(Error::UnknownDevice(id.to_string()));
    }
    Ok(tx.commit()?)
}

/// Attributes the memories that name no device to this one, and returns how many there were.
pub fn assign(db: &mut Connection, id: &Id) -> Result<usize> {
    connect(db, id)?;
    let tx = db::write(db)?;
    let assigned = tx.execute("UPDATE memories SET device = ?1 WHERE device IS NULL", [&**id])?;
    tx.commit()?;
    Ok(assigned)
}

/// Returns the name as it would be stored, if it can be one.
pub fn check_name(name: &str) -> Result<&str> {
    let name = name.trim();
    // Results put the name between brackets, so it must not be able to close them.
    let breaks_out = |c: char| c.is_control() || c == '[' || c == ']';
    if name.is_empty() || name.chars().count() > MAX_NAME_LENGTH || name.contains(breaks_out) {
        return Err(Error::InvalidDeviceName(name.to_owned()));
    }
    Ok(name)
}

fn find(db: &Connection, id: &str) -> Result<Option<Device>> {
    let read = |row: &rusqlite::Row| Ok(Device { id: row.get(0)?, name: row.get(1)? });
    Ok(db.query_row(FIND, [id], read).optional()?)
}

fn require_free(db: &Connection, id: &str, name: &str) -> Result<()> {
    let taken: bool = db.query_row(IS_TAKEN, [name, id], |row| row.get(0))?;
    if taken { Err(Error::DeviceNameTaken(name.to_owned())) } else { Ok(()) }
}
