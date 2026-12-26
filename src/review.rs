//! Lets the agent judge memories that were stored without a kind.

use std::collections::BTreeMap;
use std::fmt::{self, Display, Formatter};

use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::budget::{Fitted, TokenBudget, fit};
use crate::db;
use crate::error::Result;
use crate::input::Count;
use crate::model::{Brief, KindText, UNCLASSIFIED};
use crate::settings;
use crate::write::{find_active, find_similar};

const CLASSIFY: &str = "UPDATE memories SET kind = lower(?2) WHERE id = ?1";

// What is used most is judged first.
const UNJUDGED: &str = "
SELECT record FROM records JOIN usage USING (seq)
WHERE retired_at IS NULL AND record ->> '$.kind' = ?1 ORDER BY uses DESC, seq DESC LIMIT ?2";

const REMAINING: &str = "SELECT count(*) FROM memories WHERE retired_at IS NULL AND kind = ?1";

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReviewArgs {
    /// Kind you judge fitting for each id of the previous batch.
    #[serde(default)]
    pub judgements: BTreeMap<String, KindText>,
    #[serde(default)]
    pub limit: Count<1, 50, 10>,
}

#[derive(Debug, Serialize)]
pub struct Review {
    pub remaining: u32,
    pub items: Fitted<Item>,
}

#[derive(Debug, Serialize)]
pub struct Item {
    pub memory: Brief,
    /// Active memories that may say the same.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub similar: Vec<Brief>,
}

/// Applies the judgements of the last batch and returns the next one.
pub fn review(db: &mut Connection, args: &ReviewArgs, budget: TokenBudget) -> Result<Review> {
    let tx = db::write(db)?;
    for (id, kind) in &args.judgements {
        let memory = find_active(&tx, id)?;
        tx.execute(CLASSIFY, [&*memory.id, &**kind])?;
    }
    tx.commit()?;
    let (now, length) = (db::now(db)?, settings::load(db)?.text_length);
    let mut items = Vec::new();
    for memory in db::memories(db, UNJUDGED, (UNCLASSIFIED, args.limit.get()))? {
        let similar = find_similar(db, &memory.id, &memory.text, &now)?;
        items.push(Item { memory: Brief::new(&memory, length), similar });
    }
    let remaining = db.query_row(REMAINING, [UNCLASSIFIED], |row| row.get(0))?;
    Ok(Review { remaining, items: fit(items, budget)? })
}

impl Display for Review {
    fn fmt(&self, formatter: &mut Formatter) -> fmt::Result {
        write!(formatter, "remaining: {}\n{}", self.remaining, self.items)
    }
}

impl Display for Item {
    fn fmt(&self, formatter: &mut Formatter) -> fmt::Result {
        let Brief { id, date, text, .. } = &self.memory;
        write!(formatter, "[{id} {date}] {text}")?;
        self.similar.iter().try_for_each(|Brief { id, date, kind, text, .. }| {
            write!(formatter, "\n  similar [{id} {date} {kind}] {text}")
        })
    }
}
