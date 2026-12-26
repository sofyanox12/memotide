//! The lasting core of what is known, for the start of a session.

use rusqlite::Connection;

use crate::error::Result;
use crate::recall::{Candidate, Hit, favor_context, hydrate};
use crate::settings::Settings;

// Frequent use stands for how central a memory is, and newer ones win among equals. The weight
// of habit stays below that of the session context, so that current goals decide first.
const CORE: &str = "
SELECT m.seq, 1.0 + (SELECT value FROM settings WHERE name = 'habitWeight')
  * u.uses / max(1, max(u.uses) OVER ()) AS weight
FROM memories m JOIN usage u ON u.seq = m.seq JOIN retention r ON r.kind = m.kind
WHERE r.core AND m.retired_at IS NULL
ORDER BY weight DESC, m.seq DESC";

/// Active memories of the core kinds. The session context decides which of them come first.
pub fn core(db: &Connection, context: Option<&str>, limit: usize, settings: &Settings) -> Result<Vec<Hit>> {
    let mut statement = db.prepare_cached(CORE)?;
    let rows = statement
        .query_map([], |row| Ok(Candidate { seq: row.get(0)?, score: row.get(1)?, strength: 1.0 }))?;
    let mut candidates = rows.collect::<rusqlite::Result<Vec<_>>>()?;
    if let Some(context) = context {
        favor_context(db, &mut candidates, context, settings.context_weight)?;
        candidates.sort_by(|a, b| b.score.total_cmp(&a.score));
    }
    candidates.truncate(limit);
    hydrate(db, &candidates)
}
