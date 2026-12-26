//! Tracks which memories are still used, so that unused ones fade and may finally be deleted.
//!
//! Age is counted in active days, the days on which the store was used at all. A break in
//! usage therefore ages nothing.

use rusqlite::Connection;
use serde::Serialize;

use crate::db;
use crate::error::Result;
use crate::model::Brief;
use crate::settings::{self, Settings};

const PENDING: &str = "
SELECT clock.day < ?1, EXISTS (
  SELECT 1 FROM usage WHERE used_on < clock.tick AND seq IN (SELECT value FROM json_each(?2))
) FROM clock";

const ADVANCE: &str = "UPDATE clock SET day = ?1, tick = tick + 1 WHERE day < ?1";

const MARK: &str = "
UPDATE usage SET uses = uses + 1, used_on = (SELECT tick FROM clock)
WHERE used_on < (SELECT tick FROM clock) AND seq IN (SELECT value FROM json_each(?1))";

const SWEEP: &str = "
DELETE FROM memories WHERE seq IN (
  SELECT v.seq FROM vitality v JOIN memories old ON old.seq = v.seq
  WHERE v.deletes AND v.wear >= 1 AND NOT EXISTS (
    SELECT 1 FROM dependencies d JOIN memories m ON m.id = d.memory_id
    WHERE d.depends_on = old.id AND m.retired_at IS NULL
  )
  ORDER BY v.wear DESC LIMIT (SELECT value FROM settings WHERE name = 'dailyDeletions')
)";

const EXPIRING: &str = "
SELECT record, days_left FROM vitality JOIN records USING (seq)
WHERE deletes AND retired_at IS NULL AND days_left <= ?1 ORDER BY days_left, seq";

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Expiring {
    pub memory: Brief,
    pub active_days_left: i64,
}

/// Share of its original weight that a memory keeps. `wear` is the used-up share of its
/// retention period and is absent for memories that do not fade.
pub fn strength(wear: Option<f64>, settings: &Settings) -> f64 {
    wear.map_or(1.0, |wear| 0.5_f64.powf(wear * settings.fading_halvings))
}

/// Records that these memories were used on `day`. Each one counts once a day, so repeated
/// searches cost no write. The first use of a day also deletes expired memories
/// and tidies the search index.
pub fn record(db: &mut Connection, seqs: &[i64], day: &str) -> Result<()> {
    let seqs = serde_json::to_string(seqs)?;
    let (new_day, unmarked): (bool, bool) =
        db.prepare_cached(PENDING)?.query_row((day, &seqs), |row| Ok((row.get(0)?, row.get(1)?)))?;
    if !new_day && !unmarked {
        return Ok(());
    }
    let tx = db::write_relaxed(db)?;
    tx.execute(ADVANCE, [day])?;
    tx.prepare_cached(MARK)?.execute([&seqs])?;
    if new_day {
        tx.execute(SWEEP, [])?;
        db::compact_index(&tx)?;
    }
    Ok(tx.commit()?)
}

/// Active memories that will be deleted within this many active days unless they are used.
pub fn expiring(db: &Connection, days: u32) -> Result<Vec<Expiring>> {
    let settings = settings::load(db)?;
    let mut statement = db.prepare(EXPIRING)?;
    let rows = statement.query_map([days], |row| Ok((row.get::<_, String>(0)?, row.get(1)?)))?;
    let read = |(record, active_days_left): (String, i64)| {
        let memory = Brief::new(&serde_json::from_str(&record)?, settings.text_length);
        Ok(Expiring { memory, active_days_left })
    };
    rows.map(|row| read(row?)).collect()
}
