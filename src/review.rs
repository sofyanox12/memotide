//! Lets the agent complete memories that were stored without a kind or cues.

use std::collections::BTreeMap;
use std::fmt::{self, Display, Formatter};

use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::budget::{Fitted, TokenBudget, fit};
use crate::db;
use crate::error::Result;
use crate::input::Count;
use crate::model::{Brief, CueText, KindText, UNCLASSIFIED};
use crate::settings;
use crate::write::{find_active, find_similar};

const CLASSIFY: &str = "UPDATE memories SET kind = lower(?2) WHERE id = ?1";

const ADD_CUES: &str = "UPDATE memories SET cues = ?2 WHERE id = ?1";

/// Memories that lack a kind or cues.
macro_rules! incomplete {
    ($columns:literal, $rest:literal) => {
        concat!(
            "SELECT ",
            $columns,
            " FROM memories m WHERE retired_at IS NULL AND (kind = ?1 OR cues IS NULL)",
            $rest
        )
    };
}

// A missing kind comes first, since it decides how long a memory is kept. Then what is used most.
const NEXT: &str = incomplete!(
    "(SELECT record FROM records WHERE seq = m.seq)",
    " ORDER BY kind = ?1 DESC, (SELECT uses FROM usage WHERE seq = m.seq) DESC, seq DESC LIMIT ?2"
);

const REMAINING: &str = incomplete!("count(*)", "");

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReviewArgs {
    /// Kind you judge fitting for each id of the previous batch.
    #[serde(default)]
    pub judgements: BTreeMap<String, KindText>,
    /// 6 to 10 search words for each id of the previous batch, as in `memory_store`.
    #[serde(default)]
    pub cues: BTreeMap<String, CueText>,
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
    /// Active memories that may say the same, if this one has no kind yet.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub similar: Vec<Brief>,
}

/// Applies the answers to the last batch and returns the next one.
pub fn review(db: &mut Connection, args: &ReviewArgs, budget: TokenBudget) -> Result<Review> {
    let tx = db::write(db)?;
    let kinds = args.judgements.iter().map(|(id, kind)| (CLASSIFY, id, &**kind));
    let cues = args.cues.iter().map(|(id, words)| (ADD_CUES, id, &**words));
    for (update, id, value) in kinds.chain(cues) {
        tx.execute(update, [&*find_active(&tx, id)?.id, value])?;
    }
    tx.commit()?;
    let (now, length) = (db::now(db)?, settings::load(db)?.text_length);
    let mut items = Vec::new();
    for memory in db::memories(db, NEXT, (UNCLASSIFIED, args.limit.get()))? {
        let unjudged = memory.kind == UNCLASSIFIED;
        let similar = if unjudged { find_similar(db, &memory.id, &memory.text, &now)? } else { Vec::new() };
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
        let Brief { id, date, kind, text, .. } = &self.memory;
        write!(formatter, "[{id} {date} {kind}] {text}")?;
        self.similar.iter().try_for_each(|Brief { id, date, kind, text, .. }| {
            write!(formatter, "\n  similar [{id} {date} {kind}] {text}")
        })
    }
}
