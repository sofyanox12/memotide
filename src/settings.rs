//! Behavior that can be changed without changing code. Defaults are seeded in `schema.sql`.

use rusqlite::Connection;
use serde::Deserialize;
use serde_json::Value;

use crate::error::{Error, Result};

const LOAD: &str = "SELECT json_group_object(name, value) FROM settings";

const DESCRIBE: &str = "
SELECT json_object(
  'settings', json((
    SELECT json_group_object(name, json_object('value', value, 'min', min, 'max', max)) FROM settings
  )),
  'retention', json((
    SELECT json_group_object(kind, json_object('days', days, 'delete', json(iif(deletes, 'true', 'false')),
      'core', json(iif(core, 'true', 'false'))))
    FROM retention
  ))
)";

const SET: &str = "
UPDATE settings SET value = iif(typeof(min) = 'integer', CAST(?2 AS INTEGER), ?2)
WHERE name = ?1 AND ?2 BETWEEN min AND max";

const RETAIN: &str = "
INSERT INTO retention VALUES (lower(?1), ?2, ?3, ?4)
ON CONFLICT DO UPDATE SET days = excluded.days, deletes = excluded.deletes, core = excluded.core";

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    /// Share that a fully matching session context adds to a score.
    pub context_weight: f64,
    /// Share that complete fading takes from a score.
    pub fading_weight: f64,
    /// Times that strength halves over the retention period.
    pub fading_halvings: f64,
    /// Hits scoring below this share of the best hit are dropped.
    pub relevance_floor: f64,
    /// A hit scoring below this share of the one before it ends the results.
    pub score_drop: f64,
    pub similar_limit: usize,
    /// Text length of a memory in full strength.
    pub text_length: usize,
    /// Text length that a fading memory shrinks towards.
    pub faded_text_length: usize,
}

/// How long memories of one kind last.
#[derive(Debug)]
pub struct Retention<'a> {
    pub kind: &'a str,
    /// Unused active days until fully faded; without a value the kind never fades.
    pub days: Option<u32>,
    /// Whether fully faded memories are deleted.
    pub delete: bool,
    /// Whether the kind belongs to the core profile.
    pub core: bool,
}

pub fn load(db: &Connection) -> Result<Settings> {
    let json: String = db.prepare_cached(LOAD)?.query_row([], |row| row.get(0))?;
    Ok(serde_json::from_str(&json)?)
}

pub fn describe(db: &Connection) -> Result<Value> {
    let json: String = db.query_row(DESCRIBE, [], |row| row.get(0))?;
    Ok(serde_json::from_str(&json)?)
}

pub fn set(db: &Connection, name: &str, value: f64) -> Result<()> {
    match db.execute(SET, (name, value))? {
        0 => Err(Error::InvalidSetting(name.to_owned(), value)),
        _ => Ok(()),
    }
}

pub fn retain(db: &Connection, retention: &Retention) -> Result<()> {
    db.execute(RETAIN, (retention.kind, retention.days, retention.delete, retention.core))?;
    Ok(())
}
