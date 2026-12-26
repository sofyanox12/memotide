//! Writes memories in a form that `import` reads back.

use std::io::Write;

use rusqlite::Connection;

use crate::error::Result;

const ACTIVE: &str = "SELECT record FROM records WHERE retired_at IS NULL ORDER BY seq";

/// Writes the active memories as JSON lines, oldest first.
pub fn export(db: &Connection, mut output: impl Write) -> Result<()> {
    let mut statement = db.prepare(ACTIVE)?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        writeln!(output, "{}", row.get_ref(0)?.as_str().map_err(rusqlite::Error::from)?)?;
    }
    Ok(output.flush()?)
}
