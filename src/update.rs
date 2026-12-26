//! Replaces this program with the latest release.
//!
//! `curl` and `tar` do the downloading and unpacking. The program runs for as long as its
//! clients, so it should not carry code for encrypted connections that only an update needs.

use std::env::consts::{ARCH, EXE_SUFFIX, OS};
use std::fmt::{self, Display, Formatter, Write};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::str::FromStr;

use rusqlite::{Connection, OpenFlags};
use sha2::{Digest, Sha256};

use crate::budget::TokenBudget;
use crate::db;
use crate::error::{Error, Result};
use crate::palette::accent;
use crate::setup::{Server, check, may_ask, wizard};

const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");
const GITHUB: &str = "https://github.com/";
const WORKFLOW: &str = ".github/workflows/release.yml";
const NAME: &str = env!("CARGO_PKG_NAME");
pub const CHECKSUMS: &str = "SHA256SUMS";
const ORIGIN_VERIFIED: &str = "The checksum matches, and the file was built by the memotide repository.";
const ORIGIN_UNKNOWN: &str =
    "The checksum matches. Sign in to the GitHub CLI to also verify who built the file.";
/// Keeps `curl` from following a redirect to an unencrypted address.
const CURL: [&str; 8] =
    ["--fail", "--silent", "--show-error", "--proto", "=https", "--tlsv1.2", "--connect-timeout", "15"];

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Version {
    major: u32,
    minor: u32,
    patch: u32,
}

/// Where releases come from.
pub trait Releases {
    fn latest(&self) -> Result<Version>;
    /// Saves a file of a release in `folder`.
    fn fetch(&self, version: Version, name: &str, folder: &Path) -> Result<PathBuf>;
    /// Checks who built a file. Returns whether this could be checked at all.
    fn verify_origin(&self, version: Version, file: &Path) -> Result<bool>;
}

pub struct GitHub;

pub struct Options {
    pub db: PathBuf,
    /// Install without asking.
    pub yes: bool,
    /// Only tell whether there is a newer version.
    pub dry_run: bool,
}

/// A program that has passed every check but is not installed yet.
#[derive(Debug)]
pub struct Candidate {
    pub program: PathBuf,
    pub origin_verified: bool,
}

pub fn run(options: &Options, releases: &impl Releases) -> Result<()> {
    let ask = may_ask(options.yes, options.dry_run)?;
    let (current, latest) = (Version::current()?, releases.latest()?);
    if latest <= current {
        println!("{NAME} {current} is up to date.");
        return Ok(());
    }
    println!("{} {NAME} {current} can be updated to {latest}.", accent("Update:"));
    println!("Changes: {REPOSITORY}/releases/tag/v{latest}");
    if options.dry_run {
        return Ok(());
    }
    let program = std::env::current_exe()?.canonicalize()?;
    require_replaceable(&program)?;
    if ask && !wizard::confirm(true)? {
        println!("\nNothing was changed.");
        return Ok(());
    }
    println!("\nDownloading and verifying...");
    let folder = tempfile::tempdir()?;
    let candidate = prepare(releases, latest, &options.db, folder.path())?;
    println!("{}", if candidate.origin_verified { ORIGIN_VERIFIED } else { ORIGIN_UNKNOWN });
    self_replace::self_replace(&candidate.program)?;
    println!("{} {NAME} {latest} is installed at {}", accent("done"), program.display());
    println!("\nRestart the clients for this to take effect.");
    Ok(())
}

/// Refuses a program that cargo keeps track of, or that this user may not replace.
pub fn require_replaceable(program: &Path) -> Result<()> {
    let folder = program.parent().unwrap_or(program);
    let record = folder.with_file_name(".crates.toml");
    let entry = format!("\"{NAME} ");
    if fs::read_to_string(record).is_ok_and(|installed| installed.contains(&entry)) {
        return Err(Error::InstalledByCargo);
    }
    match tempfile::tempfile_in(folder) {
        Ok(_) => Ok(()),
        Err(error) => Err(Error::NotReplaceable(program.display().to_string(), error)),
    }
}

/// Downloads a release and makes sure that it is intact and works with the existing memories.
pub fn prepare(releases: &impl Releases, version: Version, db: &Path, folder: &Path) -> Result<Candidate> {
    let target = target()?;
    let name = archive_name(target);
    let checksums = fs::read_to_string(releases.fetch(version, CHECKSUMS, folder)?)?;
    let archive = releases.fetch(version, &name, folder)?;
    verify_checksum(&archive, &name, &checksums)?;
    let origin_verified = releases.verify_origin(version, &archive)?;

    let member = format!("{NAME}-{target}/{NAME}{EXE_SUFFIX}");
    output(Command::new("tar").arg("-xf").arg(&archive).arg("-C").arg(folder).arg(&member))?;
    let program = folder.join(member);
    let reported = output(Command::new(&program).arg("--version"))?;
    if reported.trim() != format!("{NAME} {version}") {
        return Err(Error::UnexpectedVersion(reported.trim().to_owned(), version.to_string()));
    }
    let server = Server {
        program: program.clone(),
        db: Some(copy_database(db, folder)?),
        max_tokens: TokenBudget::default(),
        device: None,
    };
    check(&server)?;
    Ok(Candidate { program, origin_verified })
}

/// The new version tries out a copy, because it may change the format of what it opens.
fn copy_database(db: &Path, folder: &Path) -> Result<PathBuf> {
    let copy = folder.join("trial.sqlite");
    if db.exists() {
        let original = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        db::backup(&original, &copy)?;
    }
    Ok(copy)
}

fn verify_checksum(file: &Path, name: &str, checksums: &str) -> Result<()> {
    let mut lines = checksums.lines().filter_map(|line| line.split_once(char::is_whitespace));
    let expected = lines.find(|(_, listed)| listed.trim_start().trim_start_matches('*') == name);
    let actual = checksum(&fs::read(file)?);
    if expected.is_some_and(|(sum, _)| sum.eq_ignore_ascii_case(&actual)) {
        return Ok(());
    }
    Err(Error::ChecksumMismatch(name.to_owned()))
}

pub fn checksum(content: &[u8]) -> String {
    Sha256::digest(content).iter().fold(String::new(), |mut text, byte| {
        _ = write!(text, "{byte:02x}");
        text
    })
}

/// The system that a release has to be built for.
pub fn target() -> Result<&'static str> {
    match (ARCH, OS) {
        ("x86_64", "linux") if cfg!(target_env = "gnu") => Ok("x86_64-unknown-linux-gnu"),
        ("aarch64", "linux") if cfg!(target_env = "gnu") => Ok("aarch64-unknown-linux-gnu"),
        ("x86_64", "macos") => Ok("x86_64-apple-darwin"),
        ("aarch64", "macos") => Ok("aarch64-apple-darwin"),
        ("x86_64", "windows") => Ok("x86_64-pc-windows-msvc"),
        _ => Err(Error::NoProgramForSystem(format!("{OS} on {ARCH}"))),
    }
}

pub fn archive_name(target: &str) -> String {
    let extension = if target.contains("windows") { "zip" } else { "tar.gz" };
    format!("{NAME}-{target}.{extension}")
}

/// Runs a command and returns what it printed.
fn output(command: &mut Command) -> Result<String> {
    let program = Path::new(command.get_program()).file_name().unwrap_or_default().display().to_string();
    let result = command.stdin(Stdio::null()).output().map_err(|error| match error.kind() {
        ErrorKind::NotFound => Error::ToolMissing(program.clone()),
        _ => Error::Io(error),
    })?;
    if result.status.success() {
        return Ok(String::from_utf8_lossy(&result.stdout).into_owned());
    }
    Err(Error::ToolFailed(program, String::from_utf8_lossy(&result.stderr).trim().to_owned()))
}

impl Releases for GitHub {
    /// Reads where the address of the latest release leads, since the API limits anonymous use.
    fn latest(&self) -> Result<Version> {
        let address = format!("{REPOSITORY}/releases/latest");
        let headers = output(Command::new("curl").args(CURL).arg("--head").arg(address))?;
        let mut fields = headers.lines().filter_map(|line| line.split_once(':'));
        let location = fields.find(|(name, _)| name.eq_ignore_ascii_case("location"));
        let tag = location.and_then(|(_, address)| address.trim().rsplit_once("/tag/v"));
        tag.ok_or(Error::NoRelease)?.1.parse()
    }

    fn fetch(&self, version: Version, name: &str, folder: &Path) -> Result<PathBuf> {
        let file = folder.join(name);
        let address = format!("{REPOSITORY}/releases/download/v{version}/{name}");
        let mut command = Command::new("curl");
        command.args(CURL).args(["--location", "--retry", "2", "--output"]).arg(&file).arg(address);
        output(&mut command)?;
        Ok(file)
    }

    /// Needs the GitHub CLI with an account. A checksum comes from the same place as the file
    /// and so only shows that the download is intact.
    fn verify_origin(&self, version: Version, file: &Path) -> Result<bool> {
        if output(Command::new("gh").args(["auth", "status", "--hostname", "github.com"])).is_err() {
            return Ok(false);
        }
        let repository = REPOSITORY.trim_start_matches(GITHUB);
        let mut command = Command::new("gh");
        command.args(["attestation", "verify"]).arg(file).args(["--repo", repository]);
        command.args(["--signer-workflow", &format!("{repository}/{WORKFLOW}")]);
        command.args(["--source-ref", &format!("refs/tags/v{version}")]);
        output(&mut command)?;
        Ok(true)
    }
}

impl Version {
    pub fn current() -> Result<Self> {
        env!("CARGO_PKG_VERSION").parse()
    }
}

/// Accepts released versions only, so a preview is never installed.
impl FromStr for Version {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self> {
        let numbers: Option<Vec<u32>> = text.split('.').map(|part| part.parse().ok()).collect();
        match numbers.as_deref() {
            Some(&[major, minor, patch]) => Ok(Self { major, minor, patch }),
            _ => Err(Error::InvalidVersion(text.to_owned())),
        }
    }
}

impl Display for Version {
    fn fmt(&self, formatter: &mut Formatter) -> fmt::Result {
        write!(formatter, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}
