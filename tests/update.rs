mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use common::{remember, sandbox};
use memotide::update::{
    CHECKSUMS, Releases, Version, archive_name, checksum, prepare, require_replaceable, target,
};
use memotide::{Error, Result, db};
use tempfile::TempDir;

/// Releases in a folder, built from the program under test.
struct Shelf {
    folder: TempDir,
}

impl Releases for Shelf {
    fn latest(&self) -> Result<Version> {
        Version::current()
    }

    fn fetch(&self, _: Version, name: &str, folder: &Path) -> Result<PathBuf> {
        let copy = folder.join(name);
        fs::copy(self.folder.path().join(name), &copy)?;
        Ok(copy)
    }

    fn verify_origin(&self, _: Version, _: &Path) -> Result<bool> {
        Ok(false)
    }
}

fn shelf() -> Shelf {
    let folder = tempfile::tempdir().unwrap();
    let inner = format!("memotide-{}", target().unwrap());
    let program = Path::new(env!("CARGO_BIN_EXE_memotide"));
    fs::create_dir(folder.path().join(&inner)).unwrap();
    fs::copy(program, folder.path().join(&inner).join(program.file_name().unwrap())).unwrap();
    let archive = archive_name(target().unwrap());
    let packed = Command::new("tar").current_dir(&folder).args(["-a", "-cf", &archive, &inner]).status();
    assert!(packed.unwrap().success());
    let sum = checksum(&fs::read(folder.path().join(&archive)).unwrap());
    fs::write(folder.path().join(CHECKSUMS), format!("{sum}  {archive}\n")).unwrap();
    Shelf { folder }
}

fn version(text: &str) -> Version {
    text.parse().unwrap()
}

#[test]
fn versions_are_compared_by_number_and_previews_are_refused() {
    assert!(version("0.10.0") > version("0.9.9") && version("1.0.0") > version("0.99.99"));
    assert_eq!(version("1.2.3").to_string(), "1.2.3");
    for text in ["1.2", "1.2.3-beta", "1.2.3.4", "", "v1.2.3"] {
        assert!(matches!(text.parse::<Version>(), Err(Error::InvalidVersion(_))), "{text}");
    }
}

#[test]
fn checksums_follow_the_standard() {
    assert_eq!(checksum(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
}

#[test]
fn a_release_is_tried_on_a_copy_of_the_memories() {
    let mut s = sandbox();
    remember(&mut s.db, "the harbor lighthouse lamp is green");
    let path = s.dir.path().join("memory.sqlite");
    let folder = tempfile::tempdir().unwrap();
    let candidate = prepare(&shelf(), Version::current().unwrap(), &path, folder.path()).unwrap();
    assert!(candidate.program.starts_with(folder.path()) && candidate.program.exists());
    let copied = db::open(&folder.path().join("trial.sqlite")).unwrap();
    let count: u32 = copied.query_row("SELECT count(*) FROM memories", [], |row| row.get(0)).unwrap();
    assert_eq!(count, 1);
}

#[test]
fn a_release_works_without_existing_memories() {
    let folder = tempfile::tempdir().unwrap();
    let missing = folder.path().join("none.sqlite");
    prepare(&shelf(), Version::current().unwrap(), &missing, folder.path()).unwrap();
    assert!(!missing.exists());
}

#[test]
fn a_changed_or_unlisted_archive_is_refused() {
    let (shelf, folder) = (shelf(), tempfile::tempdir().unwrap());
    let refused = || prepare(&shelf, Version::current().unwrap(), Path::new("none.sqlite"), folder.path());
    let archive = shelf.folder.path().join(archive_name(target().unwrap()));
    let mut content = fs::read(&archive).unwrap();
    content.push(0);
    fs::write(&archive, content).unwrap();
    assert!(matches!(refused(), Err(Error::ChecksumMismatch(_))));
    fs::write(shelf.folder.path().join(CHECKSUMS), "").unwrap();
    assert!(matches!(refused(), Err(Error::ChecksumMismatch(_))));
}

#[test]
fn an_archive_with_another_version_is_refused() {
    let folder = tempfile::tempdir().unwrap();
    let result = prepare(&shelf(), version("999.0.0"), Path::new("none.sqlite"), folder.path());
    assert!(matches!(result, Err(Error::UnexpectedVersion(..))));
}

#[test]
fn a_release_that_cannot_read_the_memories_is_refused() {
    let s = sandbox();
    s.db.pragma_update(None, "user_version", db::FORMAT_VERSION + 1).unwrap();
    let folder = tempfile::tempdir().unwrap();
    let path = s.dir.path().join("memory.sqlite");
    let result = prepare(&shelf(), Version::current().unwrap(), &path, folder.path());
    assert!(matches!(result, Err(Error::ServerDoesNotStart(_))), "{result:?}");
}

#[test]
fn a_program_that_cargo_installed_is_left_to_cargo() {
    let root = tempfile::tempdir().unwrap();
    let program = root.path().join("bin/memotide");
    fs::create_dir(root.path().join("bin")).unwrap();
    let record = root.path().join(".crates.toml");
    fs::write(&record, "[v1]\n\"memotide-extras 1.0.0 (registry)\" = [\"other\"]\n").unwrap();
    require_replaceable(&program).unwrap();
    fs::write(&record, "[v1]\n\"memotide 0.1.0 (registry)\" = [\"memotide\"]\n").unwrap();
    assert!(matches!(require_replaceable(&program), Err(Error::InstalledByCargo)));
}

#[test]
fn a_folder_that_cannot_be_written_is_noticed_before_the_download() {
    let missing = tempfile::tempdir().unwrap().path().join("gone/memotide");
    assert!(matches!(require_replaceable(&missing), Err(Error::NotReplaceable(..))));
}
