use std::path::Path;

use dialoguer::{Confirm, Input, MultiSelect, Select};

use super::Choices;
use super::clients::{Client, Folders};
use crate::db;
use crate::error::Result;
use crate::palette::{accent, logo, prompts};

const STEPS: usize = 4;

/// Asks for every choice, offering the given ones as defaults.
pub fn ask(mut choices: Choices, folders: &Folders) -> Result<Choices> {
    println!("{}\n\n{} {}", logo(), accent("memotide"), env!("CARGO_PKG_VERSION"));
    println!("Clients will start {}, so keep it there.", choices.server.program.display());
    println!("Nothing is changed before you confirm. Press Ctrl+C to leave.");

    let theme = prompts();
    title(1, "Clients");
    let known = Client::installed(folders);
    if known.is_empty() {
        println!("No supported client was found. The installation guide covers others.");
    } else {
        let selected: Vec<bool> = known.iter().map(|client| choices.clients.contains(client)).collect();
        let prompt = "Connect to (space selects, enter continues)";
        let picked = MultiSelect::with_theme(&theme)
            .with_prompt(prompt)
            .items(&known)
            .defaults(&selected)
            .interact()?;
        choices.clients = picked.into_iter().map(|index| known[index]).collect();
    }

    title(2, "Database");
    let default = db::default_path()?;
    let current = choices.server.db.clone().unwrap_or_else(|| default.clone());
    let answer: String = Input::with_theme(&theme)
        .with_prompt("Store memories in")
        .default(current.display().to_string())
        .interact_text()?;
    let path = std::path::absolute(answer.trim())?;
    choices.server.db = Some(path).filter(|path| *path != default);

    title(3, "Search results");
    choices.server.max_tokens = Input::with_theme(&theme)
        .with_prompt("Most tokens a search may return")
        .default(choices.server.max_tokens)
        .interact_text()?;

    title(4, "Instructions");
    println!("Agents may not use the memory unless their global instructions mention it.");
    let answers = ["Add a short section to them", "Leave them as they are"];
    let picked =
        Select::with_theme(&theme).items(answers).default(usize::from(!choices.instructions)).interact()?;
    choices.instructions = picked == 0;
    Ok(choices)
}

/// Deleting memories cannot be undone, so the safe answer is the default.
pub fn ask_to_purge(db: &Path) -> Result<bool> {
    println!("{}\n\n{}", logo(), accent("Uninstall"));
    let question = format!("Also delete your memories in {}?", db.display());
    Ok(Confirm::with_theme(&prompts()).with_prompt(question).default(false).interact()?)
}

pub fn confirm(default: bool) -> Result<bool> {
    println!();
    Ok(Confirm::with_theme(&prompts()).with_prompt("Make these changes?").default(default).interact()?)
}

fn title(step: usize, name: &str) {
    println!("\n{}", accent(&format!("[{step}/{STEPS}] {name}")));
}
