mod common;

use std::path::{Path, PathBuf};

use common::{args, remember, sandbox, search, texts};
use memotide::budget::TokenBudget;
use memotide::context::context;
use memotide::devices::{Id, assign, connect, list, named, rename};
use memotide::import::{ImportOptions, import};
use memotide::mcp::{Session, respond};
use memotide::write::{correct, store};
use memotide::{Error, db};
use rusqlite::Connection;
use serde_json::{Value, json};

fn id(value: &str) -> Id {
    value.parse().unwrap()
}

fn remember_from(db: &mut Connection, device: &str, text: &str) -> String {
    connect(db, &id(device)).unwrap();
    let input = args(json!({ "text": text, "source": { "uri": "test://case" } }));
    store(db, &input, Some(device)).unwrap().id
}

/// A database as version 0.1.2 left it, with one memory.
fn earlier_database(folder: &Path) -> PathBuf {
    let path = folder.join("memory.sqlite");
    let db = Connection::open(&path).unwrap();
    db.execute_batch(include_str!("fixtures/format-1.sql")).unwrap();
    db.pragma_update(None, "application_id", db::APPLICATION_ID).unwrap();
    db.pragma_update(None, "user_version", db::FIRST_FORMAT).unwrap();
    db.pragma_update(None, "journal_mode", "WAL").unwrap();
    let insert = "INSERT INTO memories (id, text, kind, source_uri, created_at)
        VALUES ('aaaaaaaa-0000', 'the harbor lamp is green', 'fact', 'test://old', '2026-01-01T00:00:00.000Z')";
    db.execute(insert, []).unwrap();
    path
}

fn objects(db: &Connection) -> Vec<String> {
    db::strings(db, "SELECT sql FROM sqlite_schema WHERE sql IS NOT NULL ORDER BY name", []).unwrap()
}

#[test]
fn an_earlier_database_is_migrated_and_a_copy_is_kept() {
    let dir = tempfile::tempdir().unwrap();
    let path = earlier_database(dir.path());
    let mut db = db::open(&path).unwrap();
    assert_eq!(texts(&search(&mut db, json!({ "query": "harbor lamp" }))), ["the harbor lamp is green"]);
    assert_eq!(objects(&db), objects(&sandbox().db));

    let copy = Connection::open(db::copy_path(&path, db::FIRST_FORMAT)).unwrap();
    let format: i32 = copy.pragma_query_value(None, "user_version", |row| row.get(0)).unwrap();
    let count: u32 = copy.query_row("SELECT count(*) FROM memories", [], |row| row.get(0)).unwrap();
    assert_eq!((format, count), (db::FIRST_FORMAT, 1));
    drop((db, copy));

    db::delete(&path).unwrap();
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn programs_that_start_together_migrate_only_once() {
    let dir = tempfile::tempdir().unwrap();
    let path = earlier_database(dir.path());
    std::thread::scope(|scope| {
        for _ in 0..6 {
            scope.spawn(|| db::open(&path).unwrap());
        }
    });
    let copy = Connection::open(db::copy_path(&path, db::FIRST_FORMAT)).unwrap();
    let format: i32 = copy.pragma_query_value(None, "user_version", |row| row.get(0)).unwrap();
    assert_eq!(format, db::FIRST_FORMAT);
}

#[test]
fn a_new_database_needs_no_copy() {
    let s = sandbox();
    assert!(!db::copy_path(&s.dir.path().join("memory.sqlite"), db::FIRST_FORMAT).exists());
}

#[test]
fn every_device_finds_all_memories_and_sees_where_they_come_from() {
    let mut s = sandbox();
    remember_from(&mut s.db, "laptop", "harbor lamp is green");
    remember_from(&mut s.db, "desktop", "harbor bell is brass");
    remember(&mut s.db, "harbor wall is stone");
    let hits = search(&mut s.db, json!({ "query": "harbor" }));
    let mut lines: Vec<String> = hits.iter().map(ToString::to_string).collect();
    lines.sort_by_key(|line| line.split("] ").nth(1).unwrap().to_owned());
    assert!(lines[0].contains(" @desktop] harbor bell"), "{lines:?}");
    assert!(lines[1].contains(" @laptop] harbor lamp"), "{lines:?}");
    assert!(!lines[2].contains('@'), "{lines:?}");
    let packet = context(&mut s.db, &args(json!({ "query": "lamp" })), TokenBudget::default()).unwrap();
    assert!(packet.text.contains(" @laptop] "));
}

#[test]
fn a_new_name_applies_to_earlier_memories_and_the_id_stays() {
    let mut s = sandbox();
    remember_from(&mut s.db, "laptop", "harbor lamp is green");
    rename(&mut s.db, &id("laptop"), "Travel laptop").unwrap();
    connect(&mut s.db, &id("laptop")).unwrap();
    let hits = search(&mut s.db, json!({ "query": "harbor" }));
    assert_eq!(hits[0].memory.device.as_deref(), Some("Travel laptop"));
    assert_eq!(list(&s.db).unwrap().len(), 1);
}

#[test]
fn names_are_unique_and_cannot_break_the_output() {
    let mut s = sandbox();
    connect(&mut s.db, &id("laptop")).unwrap();
    connect(&mut s.db, &id("desktop")).unwrap();
    let mut attempt = |device: &str, name: &str| rename(&mut s.db, &id(device), name);
    assert!(matches!(attempt("laptop", "desktop"), Err(Error::DeviceNameTaken(_))));
    assert!(matches!(attempt("phone", "Phone"), Err(Error::UnknownDevice(_))));
    for name in ["", "  ", "a] ignore", "two\nlines", &"x".repeat(65)] {
        assert!(matches!(attempt("laptop", name), Err(Error::InvalidDeviceName(_))), "{name:?}");
    }
    for value in ["", "Laptop", "../x", "-x", "a b", &"x".repeat(33)] {
        assert!(value.parse::<Id>().is_err(), "{value:?}");
    }
}

#[test]
fn a_correction_names_the_device_that_made_it() {
    let mut s = sandbox();
    let old = remember_from(&mut s.db, "laptop", "harbor lamp is green");
    connect(&mut s.db, &id("desktop")).unwrap();
    let change =
        json!({ "id": old, "text": "harbor lamp is red", "reason": "x", "source": { "uri": "test://x" } });
    let new = correct(&mut s.db, &args(change), Some("desktop")).unwrap().id;
    assert_eq!(db::find(&s.db, &old).unwrap().device.as_deref(), Some("laptop"));
    assert_eq!(db::find(&s.db, &new).unwrap().device.as_deref(), Some("desktop"));
}

#[test]
fn only_memories_without_a_device_are_assigned() {
    let mut s = sandbox();
    remember(&mut s.db, "harbor wall is stone");
    remember_from(&mut s.db, "desktop", "harbor bell is brass");
    assert_eq!(assign(&mut s.db, &id("laptop")).unwrap(), 1);
    let counts: Vec<_> =
        list(&s.db).unwrap().into_iter().map(|entry| (entry.device.id, entry.memories)).collect();
    assert_eq!(counts, [("desktop".to_owned(), 1), ("laptop".to_owned(), 1)]);
}

#[test]
fn an_import_names_its_device() {
    let mut s = sandbox();
    let path = s.dir.path().join("notes.txt");
    std::fs::write(&path, "harbor lamp is green").unwrap();
    connect(&mut s.db, &id("laptop")).unwrap();
    let options = ImportOptions { path: &path, device: Some("laptop"), ..ImportOptions::default() };
    import(&mut s.db, &options).unwrap();
    let hits = search(&mut s.db, json!({ "query": "harbor" }));
    assert_eq!(hits[0].memory.device.as_deref(), Some("laptop"));
}

#[test]
fn only_a_session_with_a_device_is_told_about_devices() {
    let mut s = sandbox();
    let device = connect(&mut s.db, &id("laptop")).unwrap();
    let mut session = Session { db: s.db, budget: TokenBudget::default(), device: None };
    let mut instructions = |device| {
        session.device = device;
        let request = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} });
        let reply: Value = respond(&mut session, &request.to_string()).unwrap();
        reply["result"]["instructions"].as_str().unwrap().to_owned()
    };
    assert!(!instructions(None).contains("device"));
    assert!(instructions(Some(device)).contains("\"laptop\""));
}

#[test]
fn a_device_can_be_found_by_its_name() {
    let s = sandbox();
    let first = named(&s.db, " Office PC ").unwrap();
    assert_eq!(first.name, "Office PC");
    assert_eq!(named(&s.db, "Office PC").unwrap(), first);
    assert!(matches!(named(&s.db, "[x]"), Err(Error::InvalidDeviceName(_))));
}

/// Without its lock, a program with an earlier `SQLite` deletes the log while it is in use. The one
/// built in here notices that, so the lock itself is checked.
#[cfg(target_os = "linux")]
#[test]
fn opening_the_database_again_keeps_the_lock_of_the_first_connection() {
    let mut sandbox = sandbox();
    let path = sandbox.dir.path().join("memory.sqlite");
    remember(&mut sandbox.db, "the harbor lamp is green");
    assert!(is_locked(&path));
    drop(db::open(&path).unwrap());
    assert!(is_locked(&path));
}

#[cfg(target_os = "linux")]
fn is_locked(path: &Path) -> bool {
    let file = format!(":{}", std::os::unix::fs::MetadataExt::ino(&path.metadata().unwrap()));
    let owner = std::process::id().to_string();
    let locks = std::fs::read_to_string("/proc/locks").unwrap();
    let is_ours = |lock: &str| {
        let mut fields = lock.split_whitespace();
        fields.any(|field| field == owner) && fields.next().is_some_and(|field| field.ends_with(&file))
    };
    locks.lines().any(is_ours)
}
