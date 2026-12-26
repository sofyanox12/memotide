use thiserror::Error;

pub type Result<T> = std::result::Result<T, Error>;

/// Messages are returned to the agent as they are.
#[derive(Debug, Error)]
pub enum Error {
    #[error("{0} is not a memotide database; pass another --db path")]
    ForeignDatabase(String),
    #[error("The database has format {0}, but this version of memotide reads format {known}", known = crate::db::FORMAT_VERSION)]
    UnknownFormat(i32),
    #[error("No user data directory was found; pass a --db path")]
    NoDataDirectory,
    #[error("No memory matches id \"{0}\"; use memory_recall to find the current id")]
    NotFound(String),
    #[error("Id \"{0}\" must be at least {min} characters", min = crate::model::SHORT_ID_LENGTH)]
    IdTooShort(String),
    #[error("Setting {0} does not exist or cannot be {1}; run `memotide config` for names and ranges")]
    InvalidSetting(String, f64),
    #[error("Id \"{0}\" is ambiguous; pass more characters")]
    AmbiguousId(String),
    #[error("Memory {0} is not among the results of this search; repeat the search that it came from")]
    NotAResult(String),
    #[error("Memory {0} is no longer active; use memory_recall to find its replacement")]
    Inactive(String),
    #[error("\"{0}\" is not a UTC date or timestamp such as 2026-01-31 or 2026-01-31T08:00:00Z")]
    InvalidTimestamp(String),
    #[error("\"{0}\" is not a valid id; use up to 32 lowercase letters, digits, - and _")]
    InvalidId(String),
    #[error("\"{0}\" is not a valid device name; use up to 64 characters without brackets")]
    InvalidDeviceName(String),
    #[error("Another device is already named \"{0}\"")]
    DeviceNameTaken(String),
    #[error("There is no device \"{0}\"; run `memotide devices` to list them")]
    UnknownDevice(String),
    #[error("{0} is not JSON, JSONL, Markdown or plain text; export it to one of those first")]
    UnsupportedFile(String),
    #[error("{0} is not valid JSON: {1}")]
    BrokenJson(String, serde_json::Error),
    #[error(
        "This command asks questions in a terminal; without one, pass --yes to accept the defaults or --dry-run to preview them"
    )]
    NotInteractive,
    #[error("{0} was not found on this computer")]
    ClientMissing(String),
    #[error("The client refused: {0}")]
    ClientRefused(String),
    #[error("{0} was left as it is: {1}")]
    ConfigNotEditable(String, String),
    #[error("{0} does not start as a server; nothing was changed")]
    ServerDoesNotStart(String),
    #[error("{0} of the changes failed")]
    SetupIncomplete(usize),
    #[error(
        "This program was installed with cargo, so update it with cargo too, for example: cargo install --git {repository} --locked", repository = env!("CARGO_PKG_REPOSITORY")
    )]
    InstalledByCargo,
    #[error("{0} cannot be replaced by this user: {1}")]
    NotReplaceable(String, std::io::Error),
    #[error("There is no program to download for {0}; build it from source instead")]
    NoProgramForSystem(String),
    #[error("No release was found")]
    NoRelease,
    #[error("\"{0}\" is not a released version")]
    InvalidVersion(String),
    #[error("{0} does not match its checksum; nothing was changed")]
    ChecksumMismatch(String),
    #[error("The download contains {0} instead of version {1}; nothing was changed")]
    UnexpectedVersion(String, String),
    #[error("{0} was not found, but updating needs it")]
    ToolMissing(String),
    #[error("{0} failed: {1}")]
    ToolFailed(String, String),
    #[error(transparent)]
    Prompt(#[from] dialoguer::Error),
    #[error(transparent)]
    Database(#[from] rusqlite::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}
