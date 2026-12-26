//! Memories that clients keep themselves. Next to them, an agent may save to either place.

use std::fmt::{self, Display, Formatter};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use jsonc_parser::cst::CstInputValue;

use super::Server;
use super::clients::{Client, Folders};
use super::files::{self, Edit};
use crate::db;
use crate::devices::{self, Id};
use crate::error::{Error, Result};
use crate::import::{ImportOptions, count, import};

/// A true or false in a client's JSON settings that turns its memory on.
struct Setting {
    file: &'static str,
    sections: &'static [&'static str],
    name: &'static str,
}

const CLAUDE: Setting = Setting { file: ".claude/settings.json", sections: &[], name: "autoMemoryEnabled" };
const GEMINI: Setting =
    Setting { file: ".gemini/settings.json", sections: &["experimental"], name: "autoMemory" };

impl Setting {
    fn read(&self, folders: &Folders) -> Result<Option<bool>> {
        files::flag(&folders.home.join(self.file), self.sections, self.name)
    }

    fn turn_off(&self, folders: &Folders) -> Result<Option<Edit>> {
        let off = CstInputValue::Bool(false);
        files::set_value(&folders.home.join(self.file), self.sections, self.name, off)
    }
}

/// A client's own memory that is turned on.
#[derive(Debug)]
pub struct BuiltIn {
    pub client: Client,
    /// Folders with one note per file. Memories in other forms stay where they are.
    notes: Vec<Notes>,
    pub count: usize,
}

#[derive(Debug)]
struct Notes {
    folder: PathBuf,
    /// The project that the notes are about.
    project: Option<String>,
}

impl Notes {
    fn options<'a>(&'a self, device: Option<&'a str>) -> ImportOptions<'a> {
        let context = self.project.as_deref();
        ImportOptions { path: &self.folder, context, device, ..ImportOptions::default() }
    }
}

/// Copies the notes and then turns the client's own memory off.
#[derive(Debug)]
pub struct Replacement {
    found: BuiltIn,
    db: Option<PathBuf>,
    device: Option<Id>,
    switch: Switch,
}

#[derive(Debug)]
enum Switch {
    Edit(Edit),
    Run(Command),
}

impl BuiltIn {
    pub fn find(client: Client, folders: &Folders) -> Result<Option<Self>> {
        let active = match client {
            Client::ClaudeCode => CLAUDE.read(folders)? != Some(false),
            Client::GeminiCli => GEMINI.read(folders)? == Some(true),
            Client::Codex => codex_flag(folders)? == Some(true),
            _ => false,
        };
        if !active {
            return Ok(None);
        }
        let notes = if client == Client::ClaudeCode { claude_notes(folders)? } else { Vec::new() };
        let counts = notes.iter().map(|notes| count(&notes.folder)).collect::<Result<Vec<_>>>()?;
        Ok(Some(Self { client, notes, count: counts.iter().sum() }))
    }

    pub fn replace(self, folders: &Folders, server: &Server) -> Result<Replacement> {
        let edit = match self.client {
            Client::ClaudeCode => CLAUDE.turn_off(folders)?,
            Client::GeminiCli => GEMINI.turn_off(folders)?,
            _ => None,
        };
        let switch = match edit {
            Some(edit) => Switch::Edit(edit),
            None => Switch::Run(codex_off(folders)?),
        };
        Ok(Replacement { found: self, db: server.db.clone(), device: server.device.clone(), switch })
    }
}

impl Display for BuiltIn {
    fn fmt(&self, formatter: &mut Formatter) -> fmt::Result {
        write!(formatter, "{} also keeps a memory of its own", self.client)
    }
}

impl Replacement {
    pub fn describe(&self) -> String {
        let BuiltIn { client, count, .. } = &self.found;
        match count {
            0 => format!("{client}: turn off its own memory, without copying or deleting anything in it"),
            count => format!("{client}: copy its notes ({count}) to memotide, then turn off its own memory"),
        }
    }

    /// Leaves the client's memory on if the notes could not be copied.
    pub fn run(self) -> Result<Option<PathBuf>> {
        let path = self.db.map_or_else(db::default_path, Ok)?;
        let mut db = db::open(&path)?;
        let device = self.device.as_ref().map(|id| devices::connect(&mut db, id)).transpose()?;
        for notes in &self.found.notes {
            import(&mut db, &notes.options(device.as_ref().map(|device| &*device.id)))?;
        }
        match self.switch {
            Switch::Edit(edit) => edit.apply(),
            Switch::Run(mut command) => super::clients::run(&mut command).map(|()| None),
        }
    }
}

/// How to turn on again what a replacement turned off.
pub fn turned_off(folders: &Folders) -> Result<Vec<&'static str>> {
    let mut hints = Vec::new();
    if CLAUDE.read(folders)? == Some(false) {
        hints.push("Claude Code's own memory is off. Use /memory there to turn it on.");
    }
    let codex_notes = folders.home.join(".codex/memories");
    if codex_notes.is_dir() && codex_flag(folders)? != Some(true) {
        hints.push("Codex's own memory is off. Run `codex features enable memories` to turn it on.");
    }
    Ok(hints)
}

fn codex_off(folders: &Folders) -> Result<Command> {
    let program = folders.program("codex").ok_or_else(|| Error::ClientMissing(Client::Codex.to_string()))?;
    let mut command = Command::new(program);
    command.args(["features", "disable", "memories"]);
    Ok(command)
}

fn codex_flag(folders: &Folders) -> Result<Option<bool>> {
    let path = folders.home.join(".codex/config.toml");
    let text = if path.exists() { fs::read_to_string(path)? } else { String::new() };
    let lines = text.lines().map(str::trim).skip_while(|line| *line != "[features]").skip(1);
    let mut pairs = lines.take_while(|line| !line.starts_with('[')).filter_map(|line| line.split_once('='));
    let value = pairs.find(|(name, _)| name.trim() == "memories").map(|(_, value)| value.trim());
    Ok(value.map(|value| value.starts_with("true")))
}

fn claude_notes(folders: &Folders) -> Result<Vec<Notes>> {
    let projects = folders.home.join(".claude/projects");
    if !projects.is_dir() {
        return Ok(Vec::new());
    }
    let home = folder_name(&folders.home);
    let mut notes = Vec::new();
    for project in fs::read_dir(projects)? {
        let project = project?;
        let folder = project.path().join("memory");
        let name = project.file_name().to_string_lossy().replacen(&home, "", 1).replace('-', " ");
        let name = Some(name.trim().to_owned()).filter(|name| !name.is_empty());
        notes.extend(folder.is_dir().then_some(Notes { folder, project: name }));
    }
    Ok(notes)
}

/// Claude Code names a project's folder after its path, with a dash for every other character.
fn folder_name(path: &Path) -> String {
    path.to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect()
}
