use std::collections::{BTreeSet, HashMap};
use std::fmt::{self, Display, Formatter};

use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::budget::{Fitted, TokenBudget, fit};
use crate::db;
use crate::error::Result;
use crate::input::{Count, Text};
use crate::model::{Brief, IdText, KindText, Memory, QueryText};
use crate::settings::{self, Settings};
use crate::usage;

const MAX_QUERY_TERMS: usize = 64;

const CANDIDATES: &str = "
WITH hits AS MATERIALIZED (
  SELECT m.seq, memories_fts.rank AS position
  FROM memories_fts JOIN memories m ON m.seq = memories_fts.rowid
  WHERE memories_fts MATCH ?1
    AND m.created_at <= ?2 AND (m.retired_at IS NULL OR m.retired_at > ?2)
    AND (?3 = '[]' OR m.kind IN (SELECT lower(value) FROM json_each(?3)))
  ORDER BY position, m.seq DESC LIMIT 50
)
SELECT hits.seq, -hits.position, vitality.wear FROM hits JOIN vitality USING (seq)
ORDER BY hits.position, hits.seq DESC";

// The unary plus keeps SQLite from running one full-text lookup per candidate.
const CONTEXT_MATCHES: &str = "
SELECT rowid, -rank FROM memories_fts
WHERE memories_fts MATCH ?1 AND +rowid IN (SELECT value FROM json_each(?2))";

const HYDRATE: &str = "
SELECT record FROM json_each(?1) picked JOIN records ON records.seq = picked.value ORDER BY picked.key";

const LATEST: &str = "SELECT record FROM records WHERE ?1 OR retired_at IS NULL ORDER BY seq DESC LIMIT ?2";

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct RecallArgs {
    /// Specific English keywords; matching is lexical, so retry with synonyms.
    pub query: QueryText,
    /// What this session is about, such as project and task; favors related memories.
    pub context: Option<QueryText>,
    #[serde(default)]
    pub limit: Count<1, 50, 10>,
    #[serde(default)]
    pub kinds: Vec<KindText>,
    /// Answer as the store stood at this UTC instant.
    pub as_of: Option<Text<32>>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct InspectArgs {
    /// Return this one memory in full; omit to list the latest.
    pub id: Option<IdText>,
    #[serde(default)]
    pub limit: Count<1, 50, 10>,
    #[serde(default)]
    pub include_inactive: bool,
}

pub struct Search<'a> {
    pub query: &'a str,
    pub context: Option<&'a str>,
    pub kinds: &'a [KindText],
    pub as_of: &'a str,
    pub limit: usize,
}

#[derive(Debug)]
pub struct Hit {
    pub seq: i64,
    pub memory: Memory,
    pub score: f64,
    pub strength: f64,
}

pub(crate) struct Candidate {
    pub seq: i64,
    pub score: f64,
    pub strength: f64,
}

#[derive(Debug, Serialize)]
pub struct BriefHit {
    pub memory: Brief,
    pub score: f64,
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum Inspection {
    One(Box<Memory>),
    Latest(Fitted<Brief>),
}

pub fn recall(db: &mut Connection, args: &RecallArgs, budget: TokenBudget) -> Result<Fitted<BriefHit>> {
    let now = db::now(db)?;
    let past = args.as_of.as_ref().map(|instant| db::parse_instant(db, instant)).transpose()?;
    let search = Search {
        query: &args.query,
        context: args.context.as_deref(),
        kinds: &args.kinds,
        as_of: past.as_ref().unwrap_or(&now),
        limit: args.limit.get() as usize,
    };
    let settings = settings::load(db)?;
    let hits = find_focused(db, &search, &settings)?;
    let fitted = fit(hits.iter().map(|hit| hit.brief(&settings)).collect(), budget)?;
    if past.is_none() {
        let used: Vec<i64> = hits.iter().take(fitted.items.len()).map(|hit| hit.seq).collect();
        usage::record(db, &used, day(&now))?;
    }
    Ok(fitted)
}

pub fn inspect(db: &mut Connection, args: &InspectArgs, budget: TokenBudget) -> Result<Inspection> {
    if let Some(id) = &args.id {
        let memory = db::find(db, id)?;
        let seq = db.query_row("SELECT seq FROM memories WHERE id = ?1", [&memory.id], |row| row.get(0))?;
        usage::record(db, &[seq], day(&db::now(db)?))?;
        return Ok(Inspection::One(Box::new(memory)));
    }
    let length = settings::load(db)?.text_length;
    let latest = db::memories(db, LATEST, (args.include_inactive, args.limit.get()))?;
    Ok(Inspection::Latest(fit(latest.iter().map(|memory| Brief::new(memory, length)).collect(), budget)?))
}

/// The date part of a stored timestamp.
pub fn day(timestamp: &str) -> &str {
    timestamp.split('T').next().unwrap_or(timestamp)
}

/// Relevant matches up to the first clear drop in score, so a precise question gets few
/// results and a broad one gets more.
pub fn find_focused(db: &Connection, search: &Search, settings: &Settings) -> Result<Vec<Hit>> {
    let mut candidates = rank(db, search, settings)?;
    let drop = candidates.windows(2).position(|pair| pair[1].score < pair[0].score * settings.score_drop);
    candidates.truncate(drop.map_or(search.limit, |last| search.limit.min(last + 1)));
    hydrate(db, &candidates)
}

/// Matches without the ones far weaker than the best.
pub fn find_relevant(db: &Connection, search: &Search, settings: &Settings) -> Result<Vec<Hit>> {
    let mut candidates = rank(db, search, settings)?;
    candidates.truncate(search.limit);
    hydrate(db, &candidates)
}

/// Scores matches on ids alone, so records are only read for the ones that are returned.
fn rank(db: &Connection, search: &Search, settings: &Settings) -> Result<Vec<Candidate>> {
    let Some(terms) = match_expression(search.query) else {
        return Ok(Vec::new());
    };
    let mut candidates = matches(db, search, &terms, settings)?;
    if let Some(context) = search.context {
        favor_context(db, &mut candidates, context, settings.context_weight)?;
    }
    candidates.sort_by(|a, b| b.score.total_cmp(&a.score));
    let floor = candidates.first().map_or(0.0, |best| best.score * settings.relevance_floor);
    candidates.retain(|candidate| candidate.score >= floor);
    Ok(candidates)
}

fn matches(db: &Connection, search: &Search, terms: &str, settings: &Settings) -> Result<Vec<Candidate>> {
    let kinds = serde_json::to_string(search.kinds)?;
    let mut statement = db.prepare_cached(CANDIDATES)?;
    let rows = statement.query_map((terms, search.as_of, kinds), |row| {
        let strength = usage::strength(row.get(2)?, settings);
        let faded = 1.0 - settings.fading_weight * (1.0 - strength);
        Ok(Candidate { seq: row.get(0)?, score: row.get::<_, f64>(1)? * faded, strength })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Raises candidates that also match the session, without adding any that miss the query.
pub(crate) fn favor_context(
    db: &Connection,
    candidates: &mut [Candidate],
    context: &str,
    weight: f64,
) -> Result<()> {
    let Some(terms) = match_expression(context) else { return Ok(()) };
    let mut statement = db.prepare_cached(CONTEXT_MATCHES)?;
    let rows = statement.query_map((terms, seq_list(candidates)?), |row| Ok((row.get(0)?, row.get(1)?)))?;
    let matches = rows.collect::<rusqlite::Result<HashMap<i64, f64>>>()?;
    let best = matches.values().copied().fold(f64::MIN_POSITIVE, f64::max);
    for candidate in candidates {
        let share = matches.get(&candidate.seq).map_or(0.0, |score| score / best);
        candidate.score *= 1.0 + weight * share;
    }
    Ok(())
}

pub(crate) fn hydrate(db: &Connection, candidates: &[Candidate]) -> Result<Vec<Hit>> {
    let memories = db::memories(db, HYDRATE, [seq_list(candidates)?])?;
    let pairs = candidates.iter().zip(memories);
    Ok(pairs
        .map(|(&Candidate { seq, score, strength }, memory)| Hit { seq, memory, score, strength })
        .collect())
}

fn seq_list(candidates: &[Candidate]) -> Result<String> {
    Ok(serde_json::to_string(&candidates.iter().map(|candidate| candidate.seq).collect::<Vec<_>>())?)
}

/// Quotes every term, so user text can never be parsed as FTS5 query syntax.
fn match_expression(query: &str) -> Option<String> {
    let lowered = query.to_lowercase();
    let mut seen = BTreeSet::new();
    let terms: Vec<String> = lowered
        .split(|c: char| !c.is_alphanumeric())
        .filter(|term| !term.is_empty() && seen.insert(*term))
        .take(MAX_QUERY_TERMS)
        .map(|term| format!("\"{term}\""))
        .collect();
    (!terms.is_empty()).then(|| terms.join(" OR "))
}

impl Display for BriefHit {
    fn fmt(&self, formatter: &mut Formatter) -> fmt::Result {
        let Self { memory: Brief { id, date, kind, text, .. }, score } = self;
        write!(formatter, "[{id} {date} {kind} {score}] {text}")
    }
}

impl Hit {
    /// Shortens the text of a fading memory along with its strength.
    #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub fn brief(&self, settings: &Settings) -> BriefHit {
        let (full, faded) = (settings.text_length as f64, settings.faded_text_length as f64);
        let length = (faded + (full - faded) * self.strength) as usize;
        BriefHit { memory: Brief::new(&self.memory, length), score: (self.score * 10.0).round() / 10.0 }
    }
}
