use std::collections::{BTreeSet, HashMap};
use std::fmt::{self, Display, Formatter};

use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::budget::{Fitted, TokenBudget, fit};
use crate::db;
use crate::error::{Error, Result};
use crate::input::{Count, Text};
use crate::model::{Brief, IdText, KindText, Memory, QueryText};
use crate::settings::{self, Settings};
use crate::usage;

const MAX_QUERY_TERMS: usize = 64;
/// A word is familiar if at least one in this many memories contains it. Rarer words are often
/// strays, such as a foreign name that a question in another language happens to share.
const MEMORIES_PER_FAMILIAR_WORD: u32 = 1000;
/// Queries with a smaller share of familiar words are answered with `REPHRASE`.
const FAMILIAR_SHARE: f64 = 0.6;

pub const REPHRASE: &str = "Few words of this query occur in the memories, so the results may be unrelated. \
If you have not done so yet, search again with synonyms in the language of the memories, English by default.";

const MEMORY_COUNT: &str = "SELECT count(*) FROM memories";

const OCCURRENCES: &str =
    "SELECT count(*) FROM (SELECT 1 FROM memories_fts WHERE memories_fts MATCH ?1 LIMIT ?2)";

/// Matches of a search with `$column`, cut by `$cut` and then ordered by `$order`. Best and newest
/// matches have a query each, because an order chosen by a parameter slows down every search.
macro_rules! candidates {
    ($column:literal, $cut:literal, $order:literal) => {
        concat!(
            "
WITH hits AS MATERIALIZED (
  SELECT m.seq, memories_fts.rank AS position",
            $column,
            "
  FROM memories_fts JOIN memories m ON m.seq = memories_fts.rowid
  WHERE memories_fts MATCH ?1
    AND m.created_at <= ?2 AND (m.retired_at IS NULL OR m.retired_at > ?2)
    AND (?3 = '[]' OR m.kind IN (SELECT lower(value) FROM json_each(?3)))
    AND m.created_at >= ?4
  ",
            $cut,
            "
)
SELECT hits.seq, -hits.position, vitality.wear FROM hits JOIN vitality USING (seq)
ORDER BY ",
            $order,
            ", hits.seq DESC"
        )
    };
}

const BEST: &str = candidates!("", "ORDER BY position, m.seq DESC LIMIT 50", "hits.position");
const NEWEST: &str = candidates!(", m.created_at", "", "hits.created_at DESC");

// The unary plus keeps SQLite from running one full-text lookup per candidate.
const CONTEXT_MATCHES: &str = "
SELECT rowid, -rank FROM memories_fts
WHERE memories_fts MATCH ?1 AND +rowid IN (SELECT value FROM json_each(?2))";

const HYDRATE: &str = "
SELECT record FROM json_each(?1) picked JOIN records ON records.seq = picked.value ORDER BY picked.key";

/// Active memories stored before and after `?1`, the closest first, with their distance from it.
const NEARBY: &str = "
SELECT seq - ?1, record FROM (
  SELECT * FROM (SELECT seq, record FROM records WHERE seq < ?1 AND retired_at IS NULL ORDER BY seq DESC LIMIT ?2)
  UNION ALL SELECT seq, record FROM records WHERE seq = ?1
  UNION ALL
  SELECT * FROM (SELECT seq, record FROM records WHERE seq > ?1 AND retired_at IS NULL ORDER BY seq LIMIT ?2)
) ORDER BY abs(seq - ?1)";

const LATEST: &str = "SELECT record FROM records WHERE ?1 OR retired_at IS NULL ORDER BY seq DESC LIMIT ?2";

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct RecallArgs {
    /// 8 to 15 keywords in the language of the memories, English by default, whatever language
    /// the user speaks. Only words are matched and a memory rarely uses the user's words, so add
    /// the synonyms and technical terms it may use instead for each idea.
    pub query: QueryText,
    /// What this session is about, such as project and task; favors related memories.
    pub context: Option<QueryText>,
    #[serde(default)]
    pub limit: Count<1, 50, 10>,
    #[serde(default)]
    pub kinds: Vec<KindText>,
    /// Answer as the store stood at this UTC date or instant.
    pub as_of: Option<Text<32>>,
    /// Only memories stored from this UTC date or instant on.
    pub since: Option<Text<32>>,
    /// List every match by date instead of the best ones, to see what happened lately. Name only
    /// the subject in `query`, without words such as "latest". For one fact, leave this out.
    #[serde(default)]
    pub newest: bool,
    /// Continue the same search after this id, the last one of the results so far.
    pub after: Option<IdText>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct InspectArgs {
    /// Return this one memory in full; omit to list the latest.
    pub id: Option<IdText>,
    /// Show the memory of `id` between this many that were stored before and after it, 5 for
    /// example. They often come from the same conversation or task, so use this when a result
    /// fits the question but the answer or its context is missing.
    pub around: Option<Count<1, 25, 5>>,
    #[serde(default)]
    pub limit: Count<1, 50, 10>,
    #[serde(default)]
    pub include_inactive: bool,
}

#[derive(Default)]
pub struct Search<'a> {
    pub query: &'a str,
    pub context: Option<&'a str>,
    pub kinds: &'a [KindText],
    pub as_of: &'a str,
    pub since: &'a str,
    pub newest: bool,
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

/// Search results, serialized as a plain list.
#[derive(Debug, Serialize)]
#[serde(transparent)]
pub struct Recalled {
    pub hits: Fitted<BriefHit>,
    #[serde(skip)]
    pub advice: Option<&'static str>,
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum Inspection {
    One(Box<Memory>),
    Around(Fitted<Brief>),
    Latest(Fitted<Brief>),
}

pub fn recall(db: &mut Connection, args: &RecallArgs, budget: TokenBudget) -> Result<Recalled> {
    let now = db::now(db)?;
    let past = args.as_of.as_ref().map(|instant| db::parse_instant(db, instant)).transpose()?;
    let since = args.since.as_ref().map(|instant| db::parse_instant(db, instant)).transpose()?;
    let search = Search {
        query: &args.query,
        context: args.context.as_deref(),
        kinds: &args.kinds,
        as_of: past.as_ref().unwrap_or(&now),
        since: since.as_deref().unwrap_or_default(),
        newest: args.newest,
        limit: args.limit.get() as usize,
    };
    let settings = settings::load(db)?;
    let candidates = match &args.after {
        Some(id) => following(db, &search, &settings, id)?,
        None => focus(db, &search, &settings)?,
    };
    let hits = hydrate(db, &candidates[..candidates.len().min(search.limit)])?;
    let mut fitted = fit(hits.iter().map(|hit| hit.brief(&settings)).collect(), budget)?;
    fitted.omitted = candidates.len() - fitted.items.len();
    if past.is_none() {
        let used: Vec<i64> = hits.iter().take(fitted.items.len()).map(|hit| hit.seq).collect();
        usage::record(db, &used, day(&now))?;
    }
    Ok(Recalled { hits: fitted, advice: advice(db, &args.query)? })
}

pub fn inspect(db: &mut Connection, args: &InspectArgs, budget: TokenBudget) -> Result<Inspection> {
    if let Some(id) = &args.id {
        let memory = db::find(db, id)?;
        let seq = db::position(db, &memory)?;
        usage::record(db, &[seq], day(&db::now(db)?))?;
        let Some(count) = args.around else { return Ok(Inspection::One(Box::new(memory))) };
        return Ok(Inspection::Around(nearby(db, seq, count.get(), budget)?));
    }
    let length = settings::load(db)?.text_length;
    let latest = db::memories(db, LATEST, (args.include_inactive, args.limit.get()))?;
    Ok(Inspection::Latest(fit(latest.iter().map(|memory| Brief::new(memory, length)).collect(), budget)?))
}

/// What was stored around a memory, in that order. The budget leaves out the most distant ones.
fn nearby(db: &Connection, seq: i64, count: u32, budget: TokenBudget) -> Result<Fitted<Brief>> {
    let length = settings::load(db)?.text_length;
    let mut statement = db.prepare_cached(NEARBY)?;
    let rows = statement.query_map((seq, count), |row| Ok((row.get(0)?, row.get(1)?)))?;
    let rows = rows.collect::<rusqlite::Result<Vec<(i64, String)>>>()?;
    let briefs = rows
        .iter()
        .map(|(distance, record)| Ok((*distance, Brief::new(&serde_json::from_str(record)?, length))));
    let Fitted { mut items, omitted } = fit(briefs.collect::<Result<Vec<_>>>()?, budget)?;
    items.sort_by_key(|(distance, _)| *distance);
    Ok(Fitted { items: items.into_iter().map(|(_, brief)| brief).collect(), omitted })
}

pub fn advice(db: &Connection, query: &str) -> Result<Option<&'static str>> {
    Ok(is_unfamiliar(db, query)?.then_some(REPHRASE))
}

/// Whether most words of a query are missing from the memories, as when it is in another language.
#[allow(clippy::cast_precision_loss)]
pub fn is_unfamiliar(db: &Connection, query: &str) -> Result<bool> {
    let terms = terms(query);
    let memories: u32 = db.query_row(MEMORY_COUNT, [], |row| row.get(0))?;
    if terms.is_empty() || memories == 0 {
        return Ok(false);
    }
    let needed = memories.div_ceil(MEMORIES_PER_FAMILIAR_WORD);
    let mut statement = db.prepare_cached(OCCURRENCES)?;
    let mut familiar = 0;
    for term in &terms {
        let found: u32 = statement.query_row((term, needed), |row| row.get(0))?;
        familiar += usize::from(found == needed);
    }
    Ok((familiar as f64) < terms.len() as f64 * FAMILIAR_SHARE)
}

/// The date part of a stored timestamp.
pub fn day(timestamp: &str) -> &str {
    timestamp.split('T').next().unwrap_or(timestamp)
}

pub fn find_focused(db: &Connection, search: &Search, settings: &Settings) -> Result<Vec<Hit>> {
    let mut candidates = focus(db, search, settings)?;
    candidates.truncate(search.limit);
    hydrate(db, &candidates)
}

pub fn find_relevant(db: &Connection, search: &Search, settings: &Settings) -> Result<Vec<Hit>> {
    let mut candidates = relevant(db, search, settings)?;
    candidates.truncate(search.limit);
    hydrate(db, &candidates)
}

/// Relevant matches up to the first clear drop in score, so a precise question gets few
/// results and a broad one gets more. A list by date is complete.
fn focus(db: &Connection, search: &Search, settings: &Settings) -> Result<Vec<Candidate>> {
    if search.newest {
        return rank(db, search, settings);
    }
    let mut candidates = relevant(db, search, settings)?;
    let drop = candidates.windows(2).position(|pair| pair[1].score < pair[0].score * settings.score_drop);
    candidates.truncate(drop.map_or(candidates.len(), |last| last + 1));
    Ok(candidates)
}

/// Matches without the ones far weaker than the best.
fn relevant(db: &Connection, search: &Search, settings: &Settings) -> Result<Vec<Candidate>> {
    let mut candidates = rank(db, search, settings)?;
    let floor = candidates.first().map_or(0.0, |best| best.score * settings.relevance_floor);
    candidates.retain(|candidate| candidate.score >= floor);
    Ok(candidates)
}

/// What comes after a result. Weak matches are kept, because showing the first results
/// strengthens them, which would push others below a limit that depends on the best score.
fn following(db: &Connection, search: &Search, settings: &Settings, id: &str) -> Result<Vec<Candidate>> {
    let seq = db::position(db, &db::find(db, id)?)?;
    let mut candidates = rank(db, search, settings)?;
    let last = candidates.iter().position(|candidate| candidate.seq == seq);
    Ok(candidates.split_off(last.ok_or_else(|| Error::NotAResult(id.to_owned()))? + 1))
}

/// Scores matches on ids alone, so records are only read for the ones that are returned.
fn rank(db: &Connection, search: &Search, settings: &Settings) -> Result<Vec<Candidate>> {
    let Some(terms) = match_expression(search.query) else {
        return Ok(Vec::new());
    };
    let mut candidates = matches(db, search, &terms, settings)?;
    if search.newest {
        return Ok(candidates);
    }
    if let Some(context) = search.context {
        favor_context(db, &mut candidates, context, settings.context_weight)?;
    }
    candidates.sort_by(|a, b| b.score.total_cmp(&a.score));
    Ok(candidates)
}

fn matches(db: &Connection, search: &Search, terms: &str, settings: &Settings) -> Result<Vec<Candidate>> {
    let kinds = serde_json::to_string(search.kinds)?;
    let mut statement = db.prepare_cached(if search.newest { NEWEST } else { BEST })?;
    let rows = statement.query_map((terms, search.as_of, kinds, search.since), |row| {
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

fn match_expression(query: &str) -> Option<String> {
    let terms = terms(query);
    (!terms.is_empty()).then(|| terms.join(" OR "))
}

/// Quotes every term, so user text can never be parsed as FTS5 query syntax.
fn terms(query: &str) -> Vec<String> {
    let lowered = query.to_lowercase();
    let mut seen = BTreeSet::new();
    lowered
        .split(|c: char| !c.is_alphanumeric())
        .filter(|term| !term.is_empty() && seen.insert(*term))
        .take(MAX_QUERY_TERMS)
        .map(|term| format!("\"{term}\""))
        .collect()
}

impl Recalled {
    pub fn note(&self) -> Option<String> {
        let last = self.hits.items.last().map(|hit| &hit.memory.id);
        let next = last.map(|id| format!("; to continue, repeat the search with \"after\": \"{id}\""));
        let more = self.hits.note().map(|note| note + &next.unwrap_or_default());
        let notes: Vec<String> = more.into_iter().chain(self.advice.map(str::to_owned)).collect();
        (!notes.is_empty()).then(|| notes.join("\n"))
    }
}

impl Display for BriefHit {
    fn fmt(&self, formatter: &mut Formatter) -> fmt::Result {
        self.memory.write(formatter, &format!(" {}", self.score))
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
