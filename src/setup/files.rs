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

/// Sets `name` below nested sections of a JSON file that may contain comments.
pub fn set_value(path: &Path, sections: &[&str], name: &str, value: CstInputValue) -> Result<Option<Edit>> {
    let before = read(path)?;
    let text = before.as_deref().filter(|text| !text.trim().is_empty()).unwrap_or("{}\n");
    let root = parse(path, text)?;
    let mut object = root.object_value().ok_or_else(|| refuse(path, "it is not an object".to_owned()))?;
    for section in sections {
        let next = object.object_value_or_create(section);
        object = next.ok_or_else(|| refuse(path, format!("\"{section}\" is not an object")))?;
    }
    match object.get(name) {
        Some(entry) => entry.set_value(value),
        None => _ = object.append(name, value),
    }
    Ok(Edit::new(path, before, root.to_string()))
}

/// Reads a true or false that is stored in the same way, if there is one.
pub fn flag(path: &Path, sections: &[&str], name: &str) -> Result<Option<bool>> {
    let Some(text) = read(path)?.filter(|text| !text.trim().is_empty()) else {
        return Ok(None);
    };
    let root = parse(path, &text)?;
    let start = root.object_value();
    let object = sections.iter().fold(start, |object, section| object?.object_value(section));
    let value = object.and_then(|object| object.get(name)).and_then(|entry| entry.value());
    Ok(value.and_then(|value| value.as_boolean_lit()).map(|literal| literal.value()))
}

/// Removes `section.name` again. A file that does not mention the name is not looked at further.
pub fn remove_entry(path: &Path, section: &str, name: &str) -> Result<Option<Edit>> {
    if !mentions(path, name)? {
        return Ok(None);
    }
    let before = read(path)?;
    let root = parse(path, before.as_deref().unwrap_or_default())?;
    let servers = root.object_value().and_then(|object| object.object_value(section));
    let Some(entry) = servers.and_then(|servers| servers.get(name)) else {
        return Ok(None);
    };
    entry.remove();
    Ok(Edit::new(path, before, root.to_string()))
}

pub fn mentions(path: &Path, name: &str) -> Result<bool> {
    Ok(read(path)?.is_some_and(|text| text.contains(name)))
}

/// Sets a marked section of a Markdown file, leaving everything around it alone.
pub fn set_section(path: &Path, content: &str) -> Result<Option<Edit>> {
    let before = read(path)?;
    let section = format!("{SECTION_START}\n{}\n{SECTION_END}", content.trim_end());
    let text = before.as_deref().unwrap_or_default();
    let after = match around_section(text) {
        Some((head, tail)) => format!("{head}{section}{tail}"),
        None if text.trim().is_empty() => format!("{section}\n"),
        None => format!("{}\n\n{section}\n", text.trim_end()),
    };
    Ok(Edit::new(path, before, after))
}

/// Removes the marked section again.
pub fn remove_section(path: &Path) -> Result<Option<Edit>> {
    let before = read(path)?;
    let Some((head, tail)) = before.as_deref().and_then(around_section) else {
        return Ok(None);
    };
    let kept: Vec<&str> =
        [head.trim_end(), tail.trim()].into_iter().filter(|part| !part.is_empty()).collect();
    let after = if kept.is_empty() { String::new() } else { kept.join("\n\n") + "\n" };
    Ok(Edit::new(path, before, after))
}

fn around_section(text: &str) -> Option<(&str, &str)> {
    let (head, rest) = text.split_once(SECTION_START)?;
    Some((head, rest.split_once(SECTION_END)?.1))
}

fn parse(path: &Path, text: &str) -> Result<CstRootNode> {
    CstRootNode::parse(text, &ParseOptions::default()).map_err(|error| refuse(path, error.to_string()))
}

fn refuse(path: &Path, reason: String) -> Error {
    Error::ConfigNotEditable(path.display().to_string(), reason)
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
        let action = match self.before {
            None => "create",
            Some(_) if self.after.is_empty() => "delete",
            Some(_) => "edit",
        };
        format!("{action} {}", self.path.display())
    }

    /// Writes beside the file and then swaps it in, so an interruption cannot leave half a file.
    pub fn apply(self) -> Result<Option<PathBuf>> {
        if read(&self.path)? != self.before {
            return Err(refuse(&self.path, "it was changed in the meantime".to_owned()));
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
        if self.after.is_empty() {
            fs::remove_file(&target)?;
            return Ok(Some(backup));
        }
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
