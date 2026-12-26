use std::io::{stdin, stdout};
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand};
use memotide::budget::TokenBudget;
use memotide::devices::{self, Device, Id};
use memotide::export::export;
use memotide::import::{ImportOptions, import};
use memotide::mcp::Session;
use memotide::recall::RecallArgs;
use memotide::settings::{self, Retention};
use memotide::setup::clients::{Client, Folders};
use memotide::setup::{self, Choices, Removal, Server};
use memotide::update::{self, GitHub};
use memotide::usage::expiring;
use memotide::{Result, context, db, mcp, palette, recall, write};
use rusqlite::Connection;
use serde::Serialize;

#[derive(Parser)]
#[command(version, about, before_help = palette::logo(), styles = palette::help())]
struct Cli {
    /// Database file, created on first use [default: memory.sqlite in the user's data directory]
    #[arg(long, env = "MEMOTIDE_DB", global = true)]
    db: Option<PathBuf>,
    /// Most tokens a search may return, as an estimate.
    #[arg(long, env = "MEMOTIDE_MAX_TOKENS", global = true, default_value_t)]
    max_tokens: TokenBudget,
    /// Id of this device, saved with new memories. It is added on first use.
    #[arg(long, env = "MEMOTIDE_DEVICE", global = true)]
    device: Option<Id>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Connect memotide to the MCP clients on this computer, step by step.
    Setup(SetupArgs),
    /// Disconnect memotide from the MCP clients. Memories are kept.
    Uninstall(UninstallArgs),
    /// Replace this program with the latest release.
    Update {
        /// Install without asking.
        #[arg(long)]
        yes: bool,
        /// Only show whether there is a newer version.
        #[arg(long, visible_alias = "check")]
        dry_run: bool,
    },
    /// Serve the memory tools over stdio.
    Mcp,
    /// Print the memories matching a query as JSON.
    Recall {
        #[arg(long)]
        query: String,
    },
    /// Print the core profile for the start of a session.
    Profile {
        /// What the session is about.
        #[arg(long)]
        context: Option<String>,
    },
    /// Delete a memory, its versions and everything derived from it.
    Forget { id: String },
    /// List the memories that will be deleted soon unless they are used.
    Expiring {
        /// Active days to look ahead.
        #[arg(long, default_value_t = 30)]
        within: u32,
    },
    /// Show or change how memories are ranked, shortened and kept.
    Config {
        #[command(subcommand)]
        change: Option<Change>,
    },
    /// List the devices that memories come from, or change them.
    Devices {
        #[command(subcommand)]
        change: Option<DeviceChange>,
    },
    /// Write a consistent copy of the database.
    Backup { target: PathBuf },
    /// Print the active memories as JSON lines, which `import` can read.
    Export,
    /// Add memories from an export or another tool, as JSON, JSONL, Markdown or text.
    Import(ImportArgs),
}

#[derive(Subcommand)]
enum DeviceChange {
    /// Change the name that is shown with the memories of a device.
    Rename { id: Id, name: String },
    /// Attribute the memories that name no device to this one.
    Assign { id: Id },
}

#[derive(Args)]
#[allow(clippy::struct_excessive_bools)]
struct SetupArgs {
    /// Client to connect, repeatable. Without it, all that are found.
    #[arg(long = "client", value_enum)]
    clients: Vec<Client>,
    /// Copy the notes of the clients' own memories to memotide, and turn those memories off.
    #[arg(long)]
    replace_memory: bool,
    /// Also add a note on using the memory to the clients' global instructions.
    #[arg(long)]
    instructions: bool,
    /// Make the changes without asking.
    #[arg(long)]
    yes: bool,
    /// Show the changes without making them.
    #[arg(long)]
    dry_run: bool,
}

#[derive(Args)]
struct UninstallArgs {
    /// Also delete all memories.
    #[arg(long)]
    purge: bool,
    /// Make the changes without asking.
    #[arg(long)]
    yes: bool,
    /// Show the changes without making them.
    #[arg(long)]
    dry_run: bool,
}

#[derive(Args)]
struct ImportArgs {
    /// A file, or a directory to read recursively.
    path: PathBuf,
    /// JSON field that holds the memory text, if it has an unusual name.
    #[arg(long)]
    text_field: Option<String>,
    /// The situation that the memories come from, such as a project.
    #[arg(long)]
    context: Option<String>,
    /// Kind for every memory, instead of the one stated by the source.
    #[arg(long)]
    kind: Option<String>,
    /// Show the result without saving it.
    #[arg(long)]
    dry_run: bool,
}

impl<'a> From<&'a ImportArgs> for ImportOptions<'a> {
    fn from(args: &'a ImportArgs) -> Self {
        let ImportArgs { path, text_field, context, kind, dry_run } = args;
        let (text_field, context) = (text_field.as_deref(), context.as_deref());
        Self { path, text_field, context, device: None, kind: kind.as_deref(), dry_run: *dry_run }
    }
}

#[derive(Subcommand)]
enum Change {
    /// Change one setting.
    Set { name: String, value: f64 },
    /// Set how long a kind is kept. Without --days it never fades.
    Retain {
        kind: String,
        /// Unused active days until the memory is fully faded.
        #[arg(long)]
        days: Option<u32>,
        /// Delete memories of this kind once they are fully faded.
        #[arg(long, requires = "days")]
        delete: bool,
        /// Show memories of this kind in the core profile.
        #[arg(long)]
        core: bool,
    },
}

fn main() -> ExitCode {
    let Err(error) = run(&Cli::parse()) else {
        return ExitCode::SUCCESS;
    };
    eprintln!("memotide: {error}");
    ExitCode::FAILURE
}

fn run(cli: &Cli) -> Result<()> {
    let open = || db::open(&cli.db.clone().map_or_else(db::default_path, Ok)?);
    match &cli.command {
        Command::Setup(args) => set_up(cli, args),
        Command::Uninstall(args) => {
            let db = cli.db.clone().map_or_else(db::default_path, Ok)?;
            let removal = Removal { db, purge: args.purge, yes: args.yes, dry_run: args.dry_run };
            setup::uninstall(&removal, &Folders::current()?)
        }
        Command::Update { yes, dry_run } => {
            let db = cli.db.clone().map_or_else(db::default_path, Ok)?;
            update::run(&update::Options { db, yes: *yes, dry_run: *dry_run }, &GitHub)
        }
        Command::Mcp => {
            let mut db = open()?;
            let device = connect(cli, &mut db)?;
            let mut session = Session { db, budget: cli.max_tokens, device };
            mcp::serve(&mut session, stdin().lock(), stdout().lock())
        }
        Command::Recall { query } => {
            let found = recall::recall(&mut open()?, &recall_args(query)?, cli.max_tokens)?;
            found.note().iter().for_each(|note| eprintln!("{note}"));
            print(&found)
        }
        Command::Profile { context: session } => {
            let args = serde_json::from_value(serde_json::json!({ "context": session }))?;
            print!("{}", context::context(&mut open()?, &args, cli.max_tokens)?.text);
            Ok(())
        }
        Command::Forget { id } => print(&write::forget(&mut open()?, id)?),
        Command::Expiring { within } => print(&expiring(&open()?, *within)?),
        Command::Config { change } => {
            let db = open()?;
            change.iter().try_for_each(|change| apply(&db, change))?;
            print(&settings::describe(&db)?)
        }
        Command::Backup { target } => db::backup(&open()?, target),
        Command::Devices { change } => manage_devices(&mut open()?, change.as_ref()),
        Command::Export => export(&open()?, stdout().lock()),
        Command::Import(args) => {
            let mut db = open()?;
            let device = connect(cli, &mut db)?;
            let device = device.as_ref().map(|device| &*device.id);
            print(&import(&mut db, &ImportOptions { device, ..args.into() })?)
        }
    }
}

fn manage_devices(db: &mut Connection, change: Option<&DeviceChange>) -> Result<()> {
    match change {
        Some(DeviceChange::Rename { id, name }) => devices::rename(db, id, name)?,
        Some(DeviceChange::Assign { id }) => _ = devices::assign(db, id)?,
        None => {}
    }
    print(&devices::list(db)?)
}

fn connect(cli: &Cli, db: &mut Connection) -> Result<Option<Device>> {
    cli.device.as_ref().map(|id| devices::connect(db, id)).transpose()
}

fn set_up(cli: &Cli, args: &SetupArgs) -> Result<()> {
    let folders = Folders::current()?;
    let clients = if args.clients.is_empty() { Client::installed(&folders) } else { args.clients.clone() };
    let db = cli.db.as_ref().map(std::path::absolute).transpose()?;
    let (max_tokens, device) = (cli.max_tokens, cli.device.clone());
    let server = Server { program: std::env::current_exe()?, db, max_tokens, device };
    let replace = if args.replace_memory { clients.clone() } else { Vec::new() };
    let choices = Choices { server, clients, replace, instructions: args.instructions || !args.yes };
    setup::run(setup::Options { choices, yes: args.yes, dry_run: args.dry_run }, &folders)
}

fn apply(db: &Connection, change: &Change) -> Result<()> {
    match change {
        Change::Set { name, value } => settings::set(db, name, *value),
        Change::Retain { kind, days, delete, core } => {
            settings::retain(db, &Retention { kind, days: *days, delete: *delete, core: *core })
        }
    }
}

/// Goes through the same validation as a tool call.
fn recall_args(query: &str) -> Result<RecallArgs> {
    Ok(serde_json::from_value(serde_json::json!({ "query": query }))?)
}

fn print(output: &impl Serialize) -> Result<()> {
    println!("{}", serde_json::to_string(output)?);
    Ok(())
}
