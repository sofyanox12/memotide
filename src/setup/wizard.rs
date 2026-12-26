use dialoguer::{Confirm, Input, MultiSelect, Select};

use super::Choices;
use super::clients::{Client, Folders};
use crate::db;
use crate::error::Result;

const STEPS: usize = 4;

/// Asks for every choice, offering the given ones as defaults.
pub fn ask(mut choices: Choices, folders: &Folders) -> Result<Choices> {
    println!("memotide {}", env!("CARGO_PKG_VERSION"));
    println!("Clients will start {}, so keep it there.", choices.server.program.display());
    println!("Nothing is changed before you confirm. Press Ctrl+C to leave.");

    title(1, "Clients");
    let known = Client::installed(folders);
    if known.is_empty() {
        println!("No supported client was found. The installation guide covers others.");
    } else {
        let selected: Vec<bool> = known.iter().map(|client| choices.clients.contains(client)).collect();
        let prompt = "Connect to (space selects, enter continues)";
        let picked = MultiSelect::new().with_prompt(prompt).items(&known).defaults(&selected).interact()?;
        choices.clients = picked.into_iter().map(|index| known[index]).collect();
    }

    title(2, "Database");
    let default = db::default_path()?;
    let current = choices.server.db.clone().unwrap_or_else(|| default.clone());
    let answer: String = Input::new()
        .with_prompt("Store memories in")
        .default(current.display().to_string())
        .interact_text()?;
    let path = std::path::absolute(answer.trim())?;
    choices.server.db = Some(path).filter(|path| *path != default);

    title(3, "Search results");
    choices.server.max_tokens = Input::new()
        .with_prompt("Most tokens a search may return")
        .default(choices.server.max_tokens)
        .interact_text()?;

    title(4, "Instructions");
    println!("Agents may not use the memory unless their global instructions mention it.");
    let answers = ["Add a short section to them", "Leave them as they are"];
    let picked = Select::new().items(answers).default(usize::from(!choices.instructions)).interact()?;
    choices.instructions = picked == 0;
    Ok(choices)
}

pub fn confirm() -> Result<bool> {
    println!();
    Ok(Confirm::new().with_prompt("Make these changes?").default(true).interact()?)
}

fn title(step: usize, name: &str) {
    println!("\n[{step}/{STEPS}] {name}");
}
