//! Imports memories exported by other tools.

mod json;
mod markdown;

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use rusqlite::Connection;
use serde::Serialize;
use serde_json::{Map, json};

use crate::db;
use crate::devices::{self, Device};
use crate::error::{Error, Result};
use crate::model::{Brief, UNCLASSIFIED};
use crate::settings;
use crate::write::{Draft, insert};

const JSON_EXTENSIONS: [&str; 3] = ["json", "jsonl", "ndjson"];
const TEXT_EXTENSIONS: [&str; 3] = ["md", "markdown", "txt"];
const SAMPLE_SIZE: usize = 5;
const KNOWN: &str = "SELECT EXISTS (SELECT 1 FROM memories WHERE length(text) = length(?1) AND text = ?1)";

#[derive(Clone, Copy, Debug)]
pub struct ImportOptions<'a> {
    pub path: &'a Path,
    /// The situation that all of the memories come from, such as a project.
    pub context: Option<&'a str>,
    /// Id of the device for memories that do not name one.
    pub device: Option<&'a str>,
    /// Extra JSON field to read memory text from, tried before the built-in names.
    pub text_field: Option<&'a str>,
    /// Kind to give every memory instead of the one stated by the source.
    pub kind: Option<&'a str>,
    /// Report what would happen without saving anything.
    pub dry_run: bool,
}

impl Default for ImportOptions<'_> {
    fn default() -> Self {
        Self {
            path: Path::new("."),
            context: None,
            device: None,
            text_field: None,
            kind: None,
            dry_run: false,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportReport {
    pub dry_run: bool,
    pub found: usize,
    pub imported: usize,
    /// Repeated in the input or already in the database.
    pub duplicates: usize,
    /// Marked by the source as replaced, deleted or expired.
    pub retired: usize,
    /// Imported with the current time because the source gave no usable date.
    pub undated: usize,
    pub sample: Vec<Brief>,
}

/// Ordered by precedence when the same text appears more than once.
#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
enum Lifecycle {
    #[default]
    Unstated,
    Retired,
    Active,
}

/// One memory as read from a source, before validation.
#[derive(Debug, Default)]
struct Entry {
    text: String,
    kind: Option<String>,
    source: Option<String>,
    key: Option<String>,
    context: Option<String>,
    cues: Option<String>,
    /// Name of the device that it was first stored from.
    device: Option<String>,
    tags: Vec<String>,
    created_at: Option<String>,
    ends_at: Option<String>,
    lifecycle: Lifecycle,
}

/// Imports a file, or every supported file below a directory, in one transaction.
pub fn import(db: &mut Connection, options: &ImportOptions) -> Result<ImportReport> {
    let mut entries = read_all(options.path, options.text_field)?;
    if let Some(kind) = options.kind {
        for entry in &mut entries {
            entry.kind = Some(kind.to_owned());
        }
    }
    let tx = db::write(db)?;
    let report = save(&tx, entries, options)?;
    if !options.dry_run {
        db::compact_index(&tx)?;
        tx.commit()?;
    }
    Ok(report)
}

/// How many memories a file or directory holds.
pub fn count(path: &Path) -> Result<usize> {
    Ok(read_all(path, None)?.len())
}

fn read_all(path: &Path, text_field: Option<&str>) -> Result<Vec<Entry>> {
    let entries = supported_files(path)?.into_iter().map(|file| read(&file, text_field));
    Ok(entries.collect::<Result<Vec<_>>>()?.into_iter().flatten().collect())
}

fn supported_files(path: &Path) -> Result<Vec<PathBuf>> {
    if !path.is_dir() {
        return Ok(vec![path.to_owned()]);
    }
    let mut children = fs::read_dir(path)?.map(|child| Ok(child?.path())).collect::<Result<Vec<_>>>()?;
    children.retain(|child| child.is_dir() || has_extension(child, &JSON_EXTENSIONS) || is_text(child));
    children.sort();
    let nested = children.iter().map(|child| supported_files(child)).collect::<Result<Vec<_>>>()?;
    Ok(nested.concat())
}

fn read(path: &Path, text_field: Option<&str>) -> Result<Vec<Entry>> {
    let name = path.display().to_string();
    let is_json = has_extension(path, &JSON_EXTENSIONS);
    if !is_json && !is_text(path) {
        return Err(Error::UnsupportedFile(name));
    }
    let content = fs::read_to_string(path)?;
    let content = content.trim_start_matches('\u{feff}');
    let mut entries = if is_json {
        json::read(content, text_field).map_err(|error| Error::BrokenJson(name, error))?
    } else {
        markdown::read(content)
    };
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    for entry in &mut entries {
        let origin = entry.source.take().unwrap_or_default();
        entry.source = Some(if origin.contains(':') { origin } else { format!("import://{stem}/{origin}") });
    }
    Ok(entries)
}

fn is_text(path: &Path) -> bool {
    has_extension(path, &TEXT_EXTENSIONS)
}

fn has_extension(path: &Path, extensions: &[&str]) -> bool {
    let extension = path.extension().unwrap_or_default();
    extensions.iter().any(|known| extension.eq_ignore_ascii_case(known))
}

fn save(db: &Connection, entries: Vec<Entry>, options: &ImportOptions) -> Result<ImportReport> {
    let now = db::now(db)?;
    let found = entries.len();
    let mut unique = merge(db, entries, &now)?;
    let distinct = unique.len();
    unique.retain(|entry| entry.lifecycle != Lifecycle::Retired);
    let retired = distinct - unique.len();
    let mut fresh = Vec::new();
    for entry in unique {
        let known: bool = db.prepare_cached(KNOWN)?.query_row([&entry.text], |row| row.get(0))?;
        fresh.extend((!known).then_some(entry));
    }
    fresh.sort_by(|a, b| a.created_at.cmp(&b.created_at));
    let length = settings::load(db)?.text_length;
    let mut sample = Vec::new();
    for entry in &fresh {
        let device = entry.device.as_ref().map(|name| devices::named(db, name)).transpose()?;
        let id =
            insert(db, &draft(entry, device.as_ref(), options), entry.created_at.as_ref().unwrap_or(&now))?;
        if sample.len() < SAMPLE_SIZE {
            sample.push(Brief::new(&db::find(db, &id)?, length));
        }
    }
    Ok(ImportReport {
        dry_run: options.dry_run,
        found,
        imported: fresh.len(),
        duplicates: found - retired - fresh.len(),
        retired,
        undated: fresh.iter().filter(|entry| entry.created_at.is_none()).count(),
        sample,
    })
}

/// Normalizes dates and folds entries with equal text, keeping the earliest date.
fn merge(db: &Connection, entries: Vec<Entry>, now: &str) -> Result<Vec<Entry>> {
    let mut unique: Vec<Entry> = Vec::new();
    let mut positions = HashMap::new();
    for mut entry in entries {
        let created_at = parse_date(db, entry.created_at.as_deref())?;
        entry.created_at = created_at.filter(|date| date.as_str() <= now);
        if parse_date(db, entry.ends_at.as_deref())?.is_some_and(|end| end.as_str() <= now) {
            entry.lifecycle = Lifecycle::Retired;
        }
        let position = *positions.entry(entry.text.clone()).or_insert(unique.len());
        match unique.get_mut(position) {
            Some(first) => first.absorb(entry),
            None => unique.push(entry),
        }
    }
    Ok(unique)
}

fn parse_date(db: &Connection, value: Option<&str>) -> Result<Option<String>> {
    value.map_or(Ok(None), |value| db::timestamp(db, value))
}

fn draft<'a>(entry: &'a Entry, device: Option<&'a Device>, options: &ImportOptions<'a>) -> Draft<'a> {
    let mut metadata = Map::new();
    if !entry.tags.is_empty() {
        metadata.insert("tags".into(), json!(entry.tags));
    }
    Draft {
        text: &entry.text,
        kind: entry.kind.as_deref().unwrap_or(UNCLASSIFIED),
        source_uri: entry.source.as_deref().unwrap_or_default(),
        key: entry.key.as_deref(),
        dependencies: Vec::new(),
        metadata,
        supersedes: None,
        context: options.context.or(entry.context.as_deref()),
        cues: entry.cues.as_deref(),
        device: device.map(|device| &*device.id).or(options.device),
    }
}

impl Entry {
    fn absorb(&mut self, other: Self) {
        self.lifecycle = self.lifecycle.max(other.lifecycle);
        self.created_at = [self.created_at.take(), other.created_at].into_iter().flatten().min();
        self.kind = self.kind.take().or(other.kind);
        if self.tags.is_empty() {
            self.tags = other.tags;
        }
    }
}
