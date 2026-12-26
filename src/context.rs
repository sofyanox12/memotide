use std::collections::{BTreeMap, BTreeSet};

use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::budget::{TokenBudget, estimate_tokens};
use crate::db;
use crate::error::Result;
use crate::model::{Brief, Memory, QueryText, origin};
use crate::profile;
use crate::recall::{Hit, Search, advice, day, find_focused};
use crate::settings::{self, Settings};
use crate::usage;

const CANDIDATES: usize = 50;

const DISPUTED_KEYS: &str = "
SELECT key FROM memories WHERE key IS NOT NULL AND retired_at IS NULL
GROUP BY key HAVING count(DISTINCT text) > 1";

const ANCESTOR_KEYS: &str = "
WITH RECURSIVE ancestors (id) AS (
  SELECT depends_on FROM dependencies WHERE memory_id = ?1
  UNION SELECT d.depends_on FROM dependencies d JOIN ancestors a ON d.memory_id = a.id
)
SELECT DISTINCT key FROM memories JOIN ancestors USING (id) WHERE key IS NOT NULL";

const CLAIMS: &str = "SELECT record FROM records WHERE key = ?1 AND retired_at IS NULL ORDER BY seq";

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ContextArgs {
    /// 8 to 15 keywords in the language of the memories, English by default, including synonyms
    /// that a memory may use instead of the user's words. Omit at the start of a session to get
    /// the core profile.
    pub query: Option<QueryText>,
    /// What this session is about, such as project and task; favors related memories.
    pub context: Option<QueryText>,
    /// Ask for less than the server's budget.
    pub max_tokens: Option<TokenBudget>,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Exclusion {
    Budget,
    ProvenanceConflict,
}

/// One line per memory, best first, within the estimated token budget.
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Packet {
    pub text: String,
    pub tokens: usize,
    pub token_budget: usize,
    /// Contradicting claims per key.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub conflicts: BTreeMap<String, Vec<String>>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub excluded: BTreeMap<Exclusion, usize>,
    pub abstained: bool,
    /// How to improve a query that shares few words with the memories.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub advice: Option<&'static str>,
}

pub fn context(db: &mut Connection, args: &ContextArgs, budget: TokenBudget) -> Result<Packet> {
    let as_of = db::now(db)?;
    let settings = settings::load(db)?;
    let session = args.context.as_deref();
    let hits = match &args.query {
        Some(query) => {
            let scope = Search { as_of: &as_of, limit: CANDIDATES, ..Search::default() };
            find_focused(db, &Search { query, context: session, ..scope }, &settings)?
        }
        None => profile::core(db, session, CANDIDATES, &settings)?,
    };
    let disputed = db::strings(db, DISPUTED_KEYS, [])?.into_iter().collect();
    let mut packet = Packet {
        token_budget: args.max_tokens.map_or(budget, |asked| asked.min(budget)).get() as usize,
        ..Packet::default()
    };
    let mut used = Vec::new();
    for hit in hits {
        if consider(db, &mut packet, &hit, &disputed, &settings)? {
            used.push(hit.seq);
        }
    }
    // The profile is always shown, so showing it says nothing about use.
    if let Some(query) = &args.query {
        usage::record(db, &used, day(&as_of))?;
        packet.advice = advice(db, query)?;
    }
    packet.abstained = packet.text.is_empty();
    Ok(packet)
}

/// Contradicting claims enter or stay out together. Returns whether the hit was included.
fn consider(
    db: &Connection,
    packet: &mut Packet,
    hit: &Hit,
    disputed: &BTreeSet<String>,
    settings: &Settings,
) -> Result<bool> {
    let key = hit.memory.key.clone().filter(|key| disputed.contains(key));
    if key.as_ref().is_some_and(|key| packet.conflicts.contains_key(key)) {
        return Ok(false);
    }
    if rests_on_dispute(db, &hit.memory, disputed)? {
        packet.exclude(Exclusion::ProvenanceConflict);
        return Ok(false);
    }
    let briefs = match &key {
        Some(key) => claims(db, key, settings)?,
        None => vec![hit.brief(settings).memory],
    };
    if !packet.add(&briefs) {
        packet.exclude(Exclusion::Budget);
        return Ok(false);
    }
    if let Some(key) = key {
        packet.conflicts.insert(key, briefs.into_iter().map(|brief| brief.id).collect());
    }
    Ok(true)
}

fn claims(db: &Connection, key: &str, settings: &Settings) -> Result<Vec<Brief>> {
    let claims = db::memories(db, CLAIMS, [key])?;
    Ok(claims.iter().map(|claim| Brief::new(claim, settings.text_length)).collect())
}

fn rests_on_dispute(db: &Connection, memory: &Memory, disputed: &BTreeSet<String>) -> Result<bool> {
    if disputed.is_empty() || memory.dependencies.is_empty() {
        return Ok(false);
    }
    let keys = db::strings(db, ANCESTOR_KEYS, [&memory.id])?;
    Ok(keys.iter().any(|key| disputed.contains(key)))
}

impl Packet {
    fn add(&mut self, briefs: &[Brief]) -> bool {
        let lines: String = briefs.iter().map(render).collect();
        let tokens = estimate_tokens(&lines);
        if self.tokens + tokens > self.token_budget {
            return false;
        }
        self.text.push_str(&lines);
        self.tokens += tokens;
        true
    }

    fn exclude(&mut self, reason: Exclusion) {
        *self.excluded.entry(reason).or_default() += 1;
    }
}

fn render(brief: &Brief) -> String {
    let Brief { id, text, date, device, .. } = brief;
    format!("[{id} {date}{}] {text}\n", origin(device.as_deref()))
}
