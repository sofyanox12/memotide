use rusqlite::{Connection, OptionalExtension};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use uuid::Uuid;

use crate::db;
use crate::error::{Error, Result};
use crate::input::Text;
use crate::model::{
    BodyText, Brief, CueText, IdText, KindText, Memory, QueryText, Source, Status, UNCLASSIFIED, short_id,
};
use crate::recall::{Search, find_relevant};
use crate::settings;

const REASON_FIELD: &str = "correctionReason";

const INSERT: &str = "
INSERT INTO memories (id, text, kind, source_uri, key, metadata, created_at, supersedes, context, cues, device)
VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)";

const FIND_TWIN: &str = "
SELECT id FROM memories
WHERE retired_at IS NULL AND length(text) = length(?1) AND text = ?1 AND key IS ?2";

// Retires a corrected memory together with everything derived from it.
const RETIRE: &str = "
WITH RECURSIVE affected (id) AS (
  VALUES (?1)
  UNION SELECT d.memory_id FROM dependencies d JOIN affected a ON d.depends_on = a.id
)
UPDATE memories SET retired_at = ?2, retired_source = ?1, retired_by = ?3
WHERE retired_at IS NULL AND id IN affected AND id != ?3
RETURNING id";

// Follows versions both ways: an older or newer wording may repeat what must be erased.
const LINKED: &str = "
WITH RECURSIVE links (origin, target) AS (
  SELECT depends_on, memory_id FROM dependencies
  UNION ALL SELECT retired_by, id FROM memories WHERE retired_source = id
  UNION ALL SELECT id, retired_by FROM memories WHERE retired_source = id
), doomed (id) AS (
  VALUES (?1)
  UNION SELECT links.target FROM links JOIN doomed ON links.origin = doomed.id
)
SELECT id FROM doomed";

const ERASE: &str = "DELETE FROM memories WHERE id IN (SELECT value FROM json_each(?1))";

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StoreArgs {
    /// One self-contained claim with the keywords a later search would use, in the language of
    /// the memories, English by default. Keep names and quotes in their original wording.
    pub text: BodyText,
    pub source: Source,
    /// Category you judge fitting, such as fact, preference, decision, procedure or
    /// observation; it decides how long the memory is kept.
    pub kind: Option<KindText>,
    /// What this session is about, such as project and task; makes the memory easier to find
    /// in a similar session.
    pub context: Option<QueryText>,
    /// 6 to 10 words that are not in the text but that a later search may use for it, such as
    /// synonyms, the category and the activity.
    pub cues: Option<CueText>,
    /// Stable name of a fact that can hold only one value, to expose contradictions.
    pub key: Option<Text<256>>,
    /// Ids this claim was derived from; correcting one retires this memory.
    #[serde(default)]
    pub dependencies: Vec<IdText>,
    /// Ids of memories that this one merges; they are kept as history.
    #[serde(default)]
    pub replaces: Vec<IdText>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CorrectArgs {
    pub id: IdText,
    pub text: BodyText,
    pub source: Source,
    pub reason: Text<4096>,
    /// New category, if the current one does not fit.
    pub kind: Option<KindText>,
    /// New search words, if the current ones do not fit.
    pub cues: Option<CueText>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    Stored,
    Duplicate,
    Corrected,
}

#[derive(Debug, Serialize)]
pub struct Receipt {
    pub id: String,
    pub outcome: Outcome,
    /// Active memories that may be stale or redundant now; correct them if so.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub similar: Vec<Brief>,
    /// Derived memories retired by this correction.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub invalidated: Vec<String>,
}

pub(crate) struct Draft<'a> {
    pub text: &'a str,
    pub kind: &'a str,
    pub source_uri: &'a str,
    pub key: Option<&'a str>,
    pub dependencies: Vec<String>,
    pub metadata: Map<String, Value>,
    pub supersedes: Option<&'a str>,
    pub context: Option<&'a str>,
    pub cues: Option<&'a str>,
    /// Id of the device that it is stored from.
    pub device: Option<&'a str>,
}

pub fn store(db: &mut Connection, args: &StoreArgs, device: Option<&str>) -> Result<Receipt> {
    let tx = db::write(db)?;
    let sources = args.dependencies.iter().map(|id| find_active(&tx, id));
    let draft = Draft {
        text: &args.text,
        kind: args.kind.as_deref().unwrap_or(UNCLASSIFIED),
        source_uri: &args.source.uri,
        key: args.key.as_deref(),
        dependencies: sources.map(|found| Ok(found?.id)).collect::<Result<_>>()?,
        metadata: Map::new(),
        supersedes: None,
        context: args.context.as_deref(),
        cues: args.cues.as_deref(),
        device,
    };
    let replaced = args.replaces.iter().map(|id| Ok(find_active(&tx, id)?.id)).collect::<Result<Vec<_>>>()?;
    if let Some(twin) = find_twin(&tx, &draft)?.filter(|_| replaced.is_empty()) {
        return Ok(receipt(&twin, Outcome::Duplicate));
    }
    let created_at = db::now(&tx)?;
    let id = insert(&tx, &draft, &created_at)?;
    let invalidated = retire(&tx, &replaced, &created_at, &id)?;
    let similar = find_similar(&tx, &id, &args.text, &created_at)?;
    tx.commit()?;
    Ok(Receipt { similar, invalidated, ..receipt(&id, Outcome::Stored) })
}

pub fn correct(db: &mut Connection, args: &CorrectArgs, device: Option<&str>) -> Result<Receipt> {
    let tx = db::write(db)?;
    let previous = find_active(&tx, &args.id)?;
    let mut metadata = previous.metadata;
    metadata.insert(REASON_FIELD.into(), Value::from(&*args.reason));
    let draft = Draft {
        text: &args.text,
        kind: args.kind.as_deref().unwrap_or(&previous.kind),
        source_uri: &args.source.uri,
        key: previous.key.as_deref(),
        dependencies: previous.dependencies,
        metadata,
        supersedes: Some(&previous.id),
        context: previous.context.as_deref(),
        cues: args.cues.as_deref().or(previous.cues.as_deref()),
        device,
    };
    let corrected_at = db::now(&tx)?;
    let id = insert(&tx, &draft, &corrected_at)?;
    let invalidated = retire(&tx, &[previous.id], &corrected_at, &id)?;
    tx.commit()?;
    Ok(Receipt { invalidated, ..receipt(&id, Outcome::Corrected) })
}

/// Retires replaced memories and returns the short ids of the derived ones retired with them.
fn retire(db: &Connection, replaced: &[String], at: &str, by: &str) -> Result<Vec<String>> {
    let mut derived = Vec::new();
    for id in replaced {
        let retired = db::strings(db, RETIRE, (id, at, by))?;
        derived.extend(
            retired.iter().filter(|other| !replaced.contains(other)).map(|other| short_id(other).to_owned()),
        );
    }
    Ok(derived)
}

/// Deletes a memory, its other versions and everything derived from them.
pub fn forget(db: &mut Connection, id: &str) -> Result<Vec<String>> {
    let tx = db::write(db)?;
    let target = db::find(&tx, id)?;
    let erased = db::strings(&tx, LINKED, [&target.id])?;
    tx.execute(ERASE, [serde_json::to_string(&erased)?])?;
    tx.commit()?;
    db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
    Ok(erased)
}

fn receipt(id: &str, outcome: Outcome) -> Receipt {
    Receipt { id: short_id(id).to_owned(), outcome, similar: Vec::new(), invalidated: Vec::new() }
}

pub(crate) fn find_active(db: &Connection, id: &str) -> Result<Memory> {
    let memory = db::find(db, id)?;
    if memory.status != Status::Active {
        return Err(Error::Inactive(id.to_owned()));
    }
    Ok(memory)
}

fn find_twin(db: &Connection, draft: &Draft) -> Result<Option<String>> {
    let mut statement = db.prepare_cached(FIND_TWIN)?;
    let params = (draft.text, draft.key);
    Ok(statement.query_row(params, |row| row.get(0)).optional()?)
}

pub(crate) fn insert(db: &Connection, draft: &Draft, created_at: &str) -> Result<String> {
    let id = Uuid::new_v4().to_string();
    db.prepare_cached(INSERT)?.execute((
        &id,
        draft.text,
        draft.kind.to_lowercase(),
        draft.source_uri,
        draft.key,
        serde_json::to_string(&draft.metadata)?,
        created_at,
        draft.supersedes,
        draft.context,
        draft.cues,
        draft.device,
    ))?;
    let mut link = db.prepare_cached("INSERT OR IGNORE INTO dependencies VALUES (?1, ?2)")?;
    for dependency in &draft.dependencies {
        link.execute([&id, dependency])?;
    }
    Ok(id)
}

/// The new memory is its own best match, so the relevance floor is measured against itself.
pub(crate) fn find_similar(db: &Connection, id: &str, text: &str, as_of: &str) -> Result<Vec<Brief>> {
    let settings = settings::load(db)?;
    let search = Search { query: text, as_of, limit: settings.similar_limit + 1, ..Search::default() };
    let hits = find_relevant(db, &search, &settings)?;
    let others = hits.iter().filter(|hit| hit.memory.id != id);
    Ok(others.map(|hit| hit.brief(&settings).memory).collect())
}
