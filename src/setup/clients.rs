use std::borrow::Cow;
use std::env;
use std::ffi::OsStr;
use std::fmt::{self, Display, Formatter};
use std::path::{Path, PathBuf};
use std::process::Command;

use clap::ValueEnum;
use jsonc_parser::cst::CstInputValue;
use jsonc_parser::json;

use super::files::set_entry;
use super::{Server, Step};
use crate::error::{Error, Result};

const NAME: &str = env!("CARGO_PKG_NAME");
/// npm installs clients on Windows as scripts instead of programs.
const PROGRAM_EXTENSIONS: [&str; 3] = ["", "exe", "cmd"];

#[derive(Clone, Copy, Debug, Eq, PartialEq, ValueEnum)]
pub enum Client {
    ClaudeCode,
    ClaudeDesktop,
    Codex,
    GeminiCli,
    Antigravity,
    Cursor,
    VsCode,
    Zed,
    Opencode,
}

/// Where clients keep their files and programs.
#[derive(Clone, Debug)]
pub struct Folders {
    pub home: PathBuf,
    pub config: PathBuf,
    pub programs: Vec<PathBuf>,
}

/// The client's own commands for removing an earlier entry and adding a new one.
#[derive(Debug)]
pub struct Registrar {
    client: Client,
    remove: Command,
    add: Command,
}

impl Folders {
    pub fn current() -> Result<Self> {
        Ok(Self {
            home: dirs::home_dir().ok_or(Error::NoDataDirectory)?,
            config: dirs::config_dir().ok_or(Error::NoDataDirectory)?,
            programs: env::var_os("PATH").iter().flat_map(env::split_paths).collect(),
        })
    }

    fn program(&self, name: &str) -> Option<PathBuf> {
        let candidates = self.programs.iter().flat_map(|folder| {
            PROGRAM_EXTENSIONS.map(|extension| folder.join(name).with_extension(extension))
        });
        candidates.into_iter().find(|path| path.is_file())
    }
}

impl Client {
    pub fn installed(folders: &Folders) -> Vec<Self> {
        let all = Self::value_variants().iter().copied();
        all.filter(|client| client.is_installed(folders)).collect()
    }

    fn is_installed(self, folders: &Folders) -> bool {
        match self {
            Self::ClaudeCode => folders.program("claude").is_some(),
            Self::Codex => folders.program("codex").is_some(),
            Self::GeminiCli => folders.program("gemini").is_some(),
            Self::Opencode => folders.program("opencode").is_some(),
            _ => self.config_file(folders).parent().is_some_and(Path::is_dir),
        }
    }

    /// The change that connects this client, unless it is connected already.
    pub fn register(self, folders: &Folders, server: &Server) -> Result<Option<Step>> {
        let (program, target): (_, &[&str]) = match self {
            Self::ClaudeCode => ("claude", &["--scope", "user", NAME]),
            Self::Codex => ("codex", &[NAME]),
            _ => return self.register_in_file(folders, server),
        };
        let program = folders.program(program).ok_or_else(|| Error::ClientMissing(self.to_string()))?;
        Ok(Some(Step::Run(Box::new(Registrar::new(self, &program, target, server)))))
    }

    fn register_in_file(self, folders: &Folders, server: &Server) -> Result<Option<Step>> {
        let edit = set_entry(&self.config_file(folders), self.section(), NAME, self.entry(server))?;
        Ok(edit.map(Step::Edit))
    }

    /// The file with global instructions for the agent, where the client has one.
    pub fn instructions(self, folders: &Folders) -> Option<PathBuf> {
        let file = match self {
            Self::ClaudeCode => ".claude/CLAUDE.md",
            Self::Codex => ".codex/AGENTS.md",
            Self::GeminiCli => ".gemini/GEMINI.md",
            Self::Opencode => ".config/opencode/AGENTS.md",
            _ => return None,
        };
        Some(folders.home.join(file))
    }

    fn config_file(self, folders: &Folders) -> PathBuf {
        let Folders { home, config, .. } = folders;
        match self {
            Self::ClaudeCode => home.join(".claude.json"),
            Self::ClaudeDesktop => config.join("Claude/claude_desktop_config.json"),
            Self::Codex => home.join(".codex/config.toml"),
            Self::GeminiCli => home.join(".gemini/settings.json"),
            Self::Antigravity => home.join(".gemini/config/mcp_config.json"),
            Self::Cursor => home.join(".cursor/mcp.json"),
            Self::VsCode => config.join("Code/User/mcp.json"),
            Self::Zed if cfg!(windows) => config.join("Zed/settings.json"),
            Self::Zed => home.join(".config/zed/settings.json"),
            Self::Opencode => opencode_config(&home.join(".config/opencode")),
        }
    }

    fn section(self) -> &'static str {
        match self {
            Self::VsCode => "servers",
            Self::Zed => "context_servers",
            Self::Opencode => "mcp",
            _ => "mcpServers",
        }
    }

    fn entry(self, server: &Server) -> CstInputValue {
        let program = server.program.display().to_string();
        let arguments = server.arguments();
        if self == Self::Opencode {
            let command: Vec<String> = [program].into_iter().chain(arguments).collect();
            return json!({ "type": "local", "command": command, "enabled": true });
        }
        match self {
            Self::VsCode => json!({ "type": "stdio", "command": program, "args": arguments }),
            Self::Zed => json!({ "source": "custom", "command": program, "args": arguments }),
            _ => json!({ "command": program, "args": arguments }),
        }
    }
}

impl Display for Client {
    fn fmt(&self, formatter: &mut Formatter) -> fmt::Result {
        formatter.write_str(match self {
            Self::ClaudeCode => "Claude Code",
            Self::ClaudeDesktop => "Claude Desktop",
            Self::Codex => "Codex",
            Self::GeminiCli => "Gemini CLI",
            Self::Antigravity => "Antigravity",
            Self::Cursor => "Cursor",
            Self::VsCode => "VS Code",
            Self::Zed => "Zed",
            Self::Opencode => "OpenCode",
        })
    }
}

impl Registrar {
    fn new(client: Client, program: &Path, target: &[&str], server: &Server) -> Self {
        let command = |action: &str| {
            let mut command = Command::new(program);
            command.args(["mcp", action]).args(target);
            command
        };
        let mut add = command("add");
        add.arg("--").arg(&server.program).args(server.arguments());
        Self { client, remove: command("remove"), add }
    }

    pub fn describe(&self) -> String {
        let parts = [self.add.get_program()].into_iter().chain(self.add.get_args());
        let parts: Vec<_> = parts.map(OsStr::to_string_lossy).map(quote).collect();
        format!("{}: run {}", self.client, parts.join(" "))
    }

    pub fn run(mut self) -> Result<()> {
        // Removing fails when nothing was registered yet, which is fine.
        self.remove.output()?;
        let output = self.add.output()?;
        if output.status.success() {
            return Ok(());
        }
        Err(Error::ClientRefused(String::from_utf8_lossy(&output.stderr).trim().to_owned()))
    }
}

fn quote(part: Cow<str>) -> String {
    if part.contains(' ') { format!("\"{part}\"") } else { part.into_owned() }
}

/// `OpenCode` reads either name, and adding a second file would hide the first.
fn opencode_config(folder: &Path) -> PathBuf {
    let commented = folder.join("opencode.jsonc");
    if commented.is_file() { commented } else { folder.join("opencode.json") }
}
