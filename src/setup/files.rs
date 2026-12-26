//! Edits of files that belong to the user. The original text is kept apart from the change,
//! including comments and formatting.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use jsonc_parser::ParseOptions;
use jsonc_parser::cst::{CstInputValue, CstRootNode};

use crate::error::{Error, Result};

const SECTION_START: &str = "<!-- memotide:start -->";
const SECTION_END: &str = "<!-- memotide:end -->";

#[derive(Debug)]
pub struct Edit {
    path: PathBuf,
    /// Absent if the file does not exist yet.
    before: Option<String>,
    after: String,
}

/// Sets `section.name` in a JSON file that may contain comments.
pub fn set_entry(path: &Path, section: &str, name: &str, value: CstInputValue) -> Result<Option<Edit>> {
    let before = read(path)?;
    let refuse = |reason: String| Error::ConfigNotEditable(path.display().to_string(), reason);
    let text = before.as_deref().filter(|text| !text.trim().is_empty()).unwrap_or("{}\n");
    let root =
        CstRootNode::parse(text, &ParseOptions::default()).map_err(|error| refuse(error.to_string()))?;
    let servers = root.object_value().and_then(|object| object.object_value_or_create(section));
    let servers = servers.ok_or_else(|| refuse(format!("\"{section}\" is not an object")))?;
    match servers.get(name) {
        Some(entry) => entry.set_value(value),
        None => _ = servers.append(name, value),
    }
    Ok(Edit::new(path, before, root.to_string()))
}

/// Sets a marked section of a Markdown file, leaving everything around it alone.
pub fn set_section(path: &Path, content: &str) -> Result<Option<Edit>> {
    let before = read(path)?;
    let section = format!("{SECTION_START}\n{}\n{SECTION_END}", content.trim_end());
    let text = before.as_deref().unwrap_or_default();
    let existing = text.split_once(SECTION_START);
    let around = existing.and_then(|(head, rest)| Some((head, rest.split_once(SECTION_END)?.1)));
    let after = match around {
        Some((head, tail)) => format!("{head}{section}{tail}"),
        None if text.trim().is_empty() => format!("{section}\n"),
        None => format!("{}\n\n{section}\n", text.trim_end()),
    };
    Ok(Edit::new(path, before, after))
}

fn read(path: &Path) -> Result<Option<String>> {
    if !path.exists() {
        return Ok(None);
    }
    Ok(Some(fs::read_to_string(path)?))
}

impl Edit {
    fn new(path: &Path, before: Option<String>, after: String) -> Option<Self> {
        let changed = before.as_ref() != Some(&after);
        changed.then(|| Self { path: path.to_owned(), before, after })
    }

    pub fn describe(&self) -> String {
        let action = if self.before.is_some() { "edit" } else { "create" };
        format!("{action} {}", self.path.display())
    }

    /// Writes beside the file and then swaps it in, so an interruption cannot leave half a file.
    pub fn apply(self) -> Result<Option<PathBuf>> {
        if read(&self.path)? != self.before {
            let reason = "it was changed in the meantime".to_owned();
            return Err(Error::ConfigNotEditable(self.path.display().to_string(), reason));
        }
        if self.before.is_none() {
            self.path.parent().map_or(Ok(()), fs::create_dir_all)?;
            fs::write(&self.path, self.after)?;
            return Ok(None);
        }
        // A linked file is edited where it really is, instead of replacing the link.
        let target = self.path.canonicalize()?;
        let backup = beside(&target, "backup");
        fs::copy(&target, &backup)?;
        let draft = beside(&target, "new");
        fs::write(&draft, self.after)?;
        fs::set_permissions(&draft, target.metadata()?.permissions())?;
        fs::rename(&draft, &target)?;
        Ok(Some(backup))
    }
}

fn beside(path: &Path, purpose: &str) -> PathBuf {
    let seconds = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    path.with_file_name(format!("{name}.{purpose}-{seconds}"))
}
