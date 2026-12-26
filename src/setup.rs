//! Registers this program with the MCP clients on the user's computer, and undoes it.

pub mod builtin;
pub mod clients;
pub mod files;
pub(crate) mod wizard;

use std::env;
use std::io::{BufRead, BufReader, IsTerminal, Write, stdin};
use std::path::PathBuf;
use std::process::{Command, Stdio};

use clap::ValueEnum;
use dialoguer::console::style;
use serde_json::{Value, json};

use crate::budget::TokenBudget;
use crate::db;
use crate::devices::Id;
use crate::error::{Error, Result};
use crate::palette::accent;
use builtin::{BuiltIn, Replacement};
use clients::{Client, Folders, Registrar};
use files::Edit;

const INSTRUCTIONS: &str = include_str!("setup/instructions.md");

/// How the client has to start this program.
#[derive(Clone, Debug)]
pub struct Server {
    pub program: PathBuf,
    pub db: Option<PathBuf>,
    pub max_tokens: TokenBudget,
    pub device: Option<Id>,
}

#[derive(Clone, Debug)]
pub struct Choices {
    pub server: Server,
    pub clients: Vec<Client>,
    /// Clients whose own memory memotide replaces.
    pub replace: Vec<Client>,
    /// Whether to add a note on using the memory to the clients' global instructions.
    pub instructions: bool,
}

pub struct Options {
    pub choices: Choices,
    /// Accept the choices as they are, without asking.
    pub yes: bool,
    pub dry_run: bool,
}

/// One change to the user's computer.
#[derive(Debug)]
pub enum Step {
    Run(Box<Registrar>),
    Edit(Edit),
    Replace(Box<Replacement>),
    /// Deletes a database.
    Purge(PathBuf),
}

impl Server {
    /// Leaves out what matches the defaults, so later defaults still apply.
    pub fn arguments(&self) -> Vec<String> {
        let mut arguments = Vec::new();
        if let Some(db) = &self.db {
            arguments.extend(["--db".to_owned(), db.display().to_string()]);
        }
        if self.max_tokens != TokenBudget::default() {
            arguments.extend(["--max-tokens".to_owned(), self.max_tokens.to_string()]);
        }
        if let Some(device) = &self.device {
            arguments.extend(["--device".to_owned(), device.to_string()]);
        }
        arguments.push("mcp".to_owned());
        arguments
    }
}

pub struct Removal {
    pub db: PathBuf,
    /// Also delete the memories.
    pub purge: bool,
    pub yes: bool,
    pub dry_run: bool,
}

pub fn run(options: Options, folders: &Folders) -> Result<()> {
    let ask = may_ask(options.yes, options.dry_run)?;
    let choices = if ask { wizard::ask(options.choices, folders)? } else { options.choices };
    let steps = plan(&choices, folders)?;
    for conflict in conflicts(&choices, folders)? {
        println!("\n{} {conflict}, so agents may save to either.", accent("Note:"));
        println!("Use --replace-memory to let memotide take over.");
    }
    if !accepted(&steps, options.dry_run, || Ok(!ask || wizard::confirm(true)?))? {
        return Ok(());
    }
    check(&choices.server)?;
    apply(steps)
}

/// Undoes what `run` did. Memories are kept unless their deletion is asked for.
pub fn uninstall(removal: &Removal, folders: &Folders) -> Result<()> {
    let ask = may_ask(removal.yes, removal.dry_run)?;
    let purge = removal.purge || (ask && removal.db.exists() && wizard::ask_to_purge(&removal.db)?);
    let mut steps = plan_removal(folders)?;
    if purge && removal.db.exists() {
        db::require_own(&removal.db)?;
        steps.push(Step::Purge(removal.db.clone()));
    }
    let nothing_left = steps.is_empty();
    let accepted = accepted(&steps, removal.dry_run, || Ok(!ask || wizard::confirm(!purge)?))?;
    if accepted {
        apply(steps)?;
    }
    if accepted || nothing_left {
        println!("The program itself can now be removed: {}", env::current_exe()?.display());
    }
    for hint in builtin::turned_off(folders)? {
        println!("{hint}");
    }
    if !purge && removal.db.exists() {
        println!("Your memories stay in {}", removal.db.display());
    }
    Ok(())
}

pub(crate) fn may_ask(yes: bool, dry_run: bool) -> Result<bool> {
    let ask = !yes && !dry_run;
    if ask && !stdin().is_terminal() {
        return Err(Error::NotInteractive);
    }
    Ok(ask)
}

/// Shows the changes and returns whether to make them.
fn accepted(steps: &[Step], dry_run: bool, confirm: impl FnOnce() -> Result<bool>) -> Result<bool> {
    if steps.is_empty() {
        println!("Nothing to change.");
        return Ok(false);
    }
    println!("\n{}", accent("These changes will be made:"));
    for step in steps {
        println!("  - {}", step.describe());
    }
    let accepted = !dry_run && confirm()?;
    if !accepted {
        println!("\nNothing was changed.");
    }
    Ok(accepted)
}

/// Finds every entry and note that `plan` may have added, in all clients.
pub fn plan_removal(folders: &Folders) -> Result<Vec<Step>> {
    let mut steps = Vec::new();
    for client in Client::value_variants() {
        steps.extend(client.unregister(folders)?);
        let guide = client.instructions(folders).map(|path| files::remove_section(&path)).transpose()?;
        steps.extend(guide.flatten().map(Step::Edit));
    }
    Ok(steps)
}

/// Works out every change without making any.
pub fn plan(choices: &Choices, folders: &Folders) -> Result<Vec<Step>> {
    let mut steps = Vec::new();
    for client in &choices.clients {
        steps.extend(client.register(folders, &choices.server)?);
        let guide = client.instructions(folders).filter(|_| choices.instructions);
        let edit = guide.map(|path| files::set_section(&path, INSTRUCTIONS)).transpose()?;
        steps.extend(edit.flatten().map(Step::Edit));
    }
    // Last, because they rely on memotide being connected.
    for client in choices.clients.iter().filter(|client| choices.replace.contains(client)) {
        let found = BuiltIn::find(*client, folders)?;
        let replacement = found.map(|found| found.replace(folders, &choices.server)).transpose()?;
        steps.extend(replacement.map(|replacement| Step::Replace(Box::new(replacement))));
    }
    Ok(steps)
}

/// The clients' own memories that stay on beside memotide.
pub fn conflicts(choices: &Choices, folders: &Folders) -> Result<Vec<BuiltIn>> {
    let kept = choices.clients.iter().filter(|client| !choices.replace.contains(client));
    let found = kept.map(|client| BuiltIn::find(*client, folders)).collect::<Result<Vec<_>>>()?;
    Ok(found.into_iter().flatten().collect())
}

/// Makes the changes. One that fails does not keep the others from being made, except that a
/// client's own memory is only replaced once everything before it has worked.
pub fn apply(steps: Vec<Step>) -> Result<()> {
    println!();
    let mut failures = 0;
    for step in steps {
        let skipped = failures > 0 && matches!(step, Step::Replace(_));
        let done = if skipped { step.report_skipped() } else { step.report() };
        failures += usize::from(!done);
    }
    if failures > 0 {
        return Err(Error::SetupIncomplete(failures));
    }
    println!("\nRestart the clients for this to take effect.");
    Ok(())
}

/// Starts the server once the way a client would, before any client is told to.
pub fn check(server: &Server) -> Result<()> {
    let mut child = Command::new(&server.program)
        .args(server.arguments())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let request = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} });
    if let Some(mut input) = child.stdin.take() {
        // A server that has already given up closes its input; the missing reply tells enough.
        _ = writeln!(input, "{request}");
    }
    let mut reply = String::new();
    if let Some(output) = child.stdout.take() {
        BufReader::new(output).read_line(&mut reply)?;
    }
    child.wait()?;
    let reply: Value = serde_json::from_str(&reply).unwrap_or_default();
    if reply["result"]["serverInfo"]["name"] == env!("CARGO_PKG_NAME") {
        return Ok(());
    }
    Err(Error::ServerDoesNotStart(server.program.display().to_string()))
}

impl Step {
    pub fn describe(&self) -> String {
        match self {
            Self::Run(registrar) => registrar.describe(),
            Self::Edit(edit) => edit.describe(),
            Self::Replace(replacement) => replacement.describe(),
            Self::Purge(path) => format!("delete all memories in {}", path.display()),
        }
    }

    fn report_skipped(&self) -> bool {
        println!("{} {}", style("skipped").red().bold(), self.describe());
        false
    }

    /// Makes the change, prints how it went and returns whether it succeeded.
    fn report(self) -> bool {
        let description = self.describe();
        let outcome = match self {
            Self::Run(registrar) => registrar.run().map(|()| None),
            Self::Edit(edit) => edit.apply(),
            Self::Replace(replacement) => replacement.run(),
            Self::Purge(path) => db::delete(&path).map(|()| None),
        };
        let (label, detail) = match &outcome {
            Ok(None) => (accent("done"), String::new()),
            Ok(Some(backup)) => (accent("done"), format!("\n        backup: {}", backup.display())),
            Err(error) => (style("failed").red().bold(), format!("\n        {error}")),
        };
        println!("{label:<6}  {description}{detail}");
        outcome.is_ok()
    }
}
