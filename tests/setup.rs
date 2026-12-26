mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use memotide::budget::TokenBudget;
use memotide::setup::clients::{Client, Folders};
use memotide::setup::{Choices, Removal, Server, Step, apply, check, plan, plan_removal, uninstall};
use memotide::{Error, db};
use serde_json::{Value, json};
use tempfile::TempDir;

struct Computer {
    root: TempDir,
    folders: Folders,
}

fn computer() -> Computer {
    let root = tempfile::tempdir().unwrap();
    let folder = |name: &str| root.path().join(name);
    let folders = Folders { home: folder("home"), config: folder("config"), programs: vec![folder("bin")] };
    for path in [&folders.home, &folders.config, &folders.programs[0]] {
        fs::create_dir_all(path).unwrap();
    }
    Computer { root, folders }
}

fn server() -> Server {
    let program = PathBuf::from(env!("CARGO_BIN_EXE_memotide"));
    Server { program, db: None, max_tokens: TokenBudget::default() }
}

fn choices(clients: &[Client]) -> Choices {
    Choices { server: server(), clients: clients.to_vec(), instructions: false }
}

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn read_json(path: &Path) -> Value {
    serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}

fn backups(folder: &Path) -> Vec<PathBuf> {
    let files = fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path());
    files.filter(|path| path.to_string_lossy().contains(".backup-")).collect()
}

#[test]
fn an_edit_keeps_comments_order_and_other_servers() {
    let c = computer();
    let path = c.folders.home.join(".cursor/mcp.json");
    let original = "{\n  // my servers\n  \"zeta\": 1,\n  \"mcpServers\": {\n    \"other\": { \"command\": \"x\" } // keep\n  },\n  \"alpha\": 2\n}\n";
    write(&path, original);
    apply(plan(&choices(&[Client::Cursor]), &c.folders).unwrap()).unwrap();

    let edited = fs::read_to_string(&path).unwrap();
    for part in ["// my servers", "// keep", "\"other\": { \"command\": \"x\" }", "\"memotide\""] {
        assert!(edited.contains(part), "{part} is missing from {edited}");
    }
    assert!(edited.find("zeta") < edited.find("alpha"));
    let saved = backups(path.parent().unwrap());
    assert_eq!(fs::read_to_string(&saved[0]).unwrap(), original);
}

#[test]
fn running_setup_again_changes_nothing() {
    let c = computer();
    let clients = [Client::Cursor, Client::VsCode, Client::Zed, Client::Opencode, Client::GeminiCli];
    let choices = Choices { instructions: true, ..choices(&clients) };
    apply(plan(&choices, &c.folders).unwrap()).unwrap();
    assert!(plan(&choices, &c.folders).unwrap().is_empty());
}

#[test]
fn each_client_gets_the_structure_it_reads() {
    let c = computer();
    let db = c.root.path().join("team.sqlite");
    let mut choices = choices(&[Client::VsCode, Client::Opencode, Client::ClaudeDesktop]);
    choices.server.db = Some(db.clone());
    choices.server.max_tokens = "800".parse().unwrap();
    apply(plan(&choices, &c.folders).unwrap()).unwrap();

    let program = env!("CARGO_BIN_EXE_memotide");
    let arguments = json!(["--db", db, "--max-tokens", "800", "mcp"]);
    let code = read_json(&c.folders.config.join("Code/User/mcp.json"));
    assert_eq!(
        code["servers"]["memotide"],
        json!({ "type": "stdio", "command": program, "args": arguments })
    );
    let desktop = read_json(&c.folders.config.join("Claude/claude_desktop_config.json"));
    assert_eq!(desktop["mcpServers"]["memotide"]["args"], arguments);
    let opencode = read_json(&c.folders.home.join(".config/opencode/opencode.json"));
    assert_eq!(opencode["mcp"]["memotide"]["command"][0], program);
    assert_eq!(opencode["mcp"]["memotide"]["command"].as_array().unwrap().len(), 6);
}

#[test]
fn a_file_that_cannot_be_understood_is_left_alone() {
    let c = computer();
    let path = c.folders.home.join(".cursor/mcp.json");
    for broken in ["{ \"mcpServers\": ", "{ \"mcpServers\": [] }", "[]"] {
        write(&path, broken);
        let result = plan(&choices(&[Client::Cursor]), &c.folders);
        assert!(matches!(result, Err(Error::ConfigNotEditable(..))), "{broken}");
        assert_eq!(fs::read_to_string(&path).unwrap(), broken);
    }
}

#[test]
fn a_change_made_after_the_preview_is_not_overwritten() {
    let c = computer();
    let path = c.folders.home.join(".cursor/mcp.json");
    write(&path, "{}");
    let steps = plan(&choices(&[Client::Cursor]), &c.folders).unwrap();
    write(&path, "{ \"newer\": true }");
    assert!(matches!(apply(steps), Err(Error::SetupIncomplete(1))));
    assert_eq!(fs::read_to_string(&path).unwrap(), "{ \"newer\": true }");
}

#[test]
fn instructions_are_added_once_and_replaced_in_place() {
    let c = computer();
    let path = c.folders.home.join(".gemini/GEMINI.md");
    write(&path, "# Mine\n\nBe brief.\n");
    let choices = Choices { instructions: true, ..choices(&[Client::GeminiCli]) };
    apply(plan(&choices, &c.folders).unwrap()).unwrap();
    let text = fs::read_to_string(&path).unwrap();
    assert!(text.starts_with("# Mine\n\nBe brief.\n") && text.contains("memory_recall"));

    write(&path, &(text.replace("memory_recall", "an_old_tool") + "\nLast line.\n"));
    apply(plan(&choices, &c.folders).unwrap()).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), text + "\nLast line.\n");
}

#[test]
fn clients_are_detected_by_their_program_or_folder() {
    let c = computer();
    assert_eq!(Client::installed(&c.folders), []);
    let extension = if cfg!(windows) { "cmd" } else { "" };
    write(&c.folders.programs[0].join("codex").with_extension(extension), "");
    fs::create_dir_all(c.folders.home.join(".cursor")).unwrap();
    assert_eq!(Client::installed(&c.folders), [Client::Codex, Client::Cursor]);
    let steps = plan(&choices(&[Client::Codex]), &c.folders).unwrap();
    assert!(matches!(&steps[..], [Step::Run(_)]) && steps[0].describe().contains("Codex"));
    assert!(matches!(plan(&choices(&[Client::ClaudeCode]), &c.folders), Err(Error::ClientMissing(_))));
}

#[test]
fn the_server_is_started_before_clients_are_told_about_it() {
    let c = computer();
    let working = Server { db: Some(c.root.path().join("m.sqlite")), ..server() };
    check(&working).unwrap();
    let unusable = Server { db: Some(c.root.path().join("missing/m.sqlite")), ..server() };
    assert!(matches!(check(&unusable), Err(Error::ServerDoesNotStart(_))));
}

#[test]
fn without_a_terminal_setup_asks_for_flags_instead_of_waiting() {
    let output = Command::new(env!("CARGO_BIN_EXE_memotide"))
        .arg("setup")
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8(output.stderr).unwrap().contains("--yes"));
}

#[test]
fn piped_output_has_no_colors() {
    let output = Command::new(env!("CARGO_BIN_EXE_memotide")).arg("--help").output().unwrap();
    let help = String::from_utf8(output.stdout).unwrap();
    assert!(help.contains("Usage: memotide") && !help.contains('\u{1b}'));
}

#[test]
fn uninstalling_restores_what_setup_changed() {
    let c = computer();
    let config = c.folders.home.join(".cursor/mcp.json");
    let guide = c.folders.home.join(".gemini/GEMINI.md");
    write(&config, "{\n  // mine\n  \"mcpServers\": { \"other\": { \"command\": \"x\" } }\n}\n");
    write(&guide, "# Mine\n\nBe brief.\n");
    let clients = [Client::Cursor, Client::GeminiCli, Client::Opencode];
    let choices = Choices { instructions: true, ..choices(&clients) };
    apply(plan(&choices, &c.folders).unwrap()).unwrap();
    apply(plan_removal(&c.folders).unwrap()).unwrap();

    let text = fs::read_to_string(&config).unwrap();
    assert!(text.contains("// mine") && text.contains("\"other\"") && !text.contains("memotide"), "{text}");
    assert_eq!(fs::read_to_string(&guide).unwrap(), "# Mine\n\nBe brief.\n");
    assert!(!c.folders.home.join(".config/opencode/AGENTS.md").exists());
    assert!(plan_removal(&c.folders).unwrap().is_empty());
}

#[test]
fn uninstalling_ignores_files_that_do_not_concern_it() {
    let c = computer();
    write(&c.folders.home.join(".cursor/mcp.json"), "not json at all");
    assert!(plan_removal(&c.folders).unwrap().is_empty());
}

#[test]
fn memories_are_deleted_only_when_asked_for() {
    let c = computer();
    let path = c.root.path().join("memory.sqlite");
    let mut removal = Removal { db: path.clone(), purge: false, yes: true, dry_run: false };
    drop(db::open(&path).unwrap());
    uninstall(&removal, &c.folders).unwrap();
    assert!(path.exists());
    removal.purge = true;
    removal.dry_run = true;
    uninstall(&removal, &c.folders).unwrap();
    assert!(path.exists());
    removal.dry_run = false;
    uninstall(&removal, &c.folders).unwrap();
    assert!(!path.exists());

    rusqlite::Connection::open(&path).unwrap().execute_batch("CREATE TABLE notes (x)").unwrap();
    assert!(matches!(uninstall(&removal, &c.folders), Err(Error::ForeignDatabase(_))));
    assert!(path.exists());
}
