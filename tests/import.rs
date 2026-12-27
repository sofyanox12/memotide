mod common;

use std::fs;

use common::{Sandbox, args, remember, replace, sandbox, search, texts};
use memotide::devices::{self, connect};
use memotide::export::export;
use memotide::import::{ImportOptions, ImportReport, import};
use memotide::model::{Memory, UNCLASSIFIED};
use memotide::write::store;
use memotide::{Error, Result, db};
use serde_json::json;

fn try_load(s: &mut Sandbox, name: &str, content: &str) -> Result<ImportReport> {
    let path = s.dir.path().join(name);
    fs::write(&path, content).unwrap();
    import(&mut s.db, &ImportOptions { path: &path, ..ImportOptions::default() })
}

fn load(s: &mut Sandbox, name: &str, content: &str) -> ImportReport {
    try_load(s, name, content).unwrap()
}

fn only(s: &mut Sandbox, query: &str) -> Memory {
    let hits = search(&mut s.db, json!({ "query": query }));
    assert_eq!(hits.len(), 1, "{:?}", texts(&hits));
    db::find(&s.db, &hits[0].memory.id).unwrap()
}

#[test]
fn records_are_found_in_any_envelope() {
    let mut s = sandbox();
    let nested = r#"{"count":1,"results":[{"id":"m1","memory":"amber lamp","created_at":"2026-01-02T03:04:05-07:00",
        "categories":["home"],"expiration_date":null}]}"#;
    assert_eq!(load(&mut s, "nested.json", nested).imported, 1);
    let lamp = only(&mut s, "amber");
    assert_eq!(lamp.created_at, "2026-01-02T10:04:05.000Z");
    assert_eq!((&*lamp.source.uri, &lamp.metadata["tags"]), ("import://nested/m1", &json!(["home"])));

    let wrapped = r#"[{"namespace":["a"],"key":"k","value":{"kind":"Preference","content":"birch desk"},"created_at":"2026-02-03"}]"#;
    load(&mut s, "wrapped.json", wrapped);
    let desk = only(&mut s, "birch");
    assert_eq!((desk.kind.as_str(), desk.created_at.as_str()), ("preference", "2026-02-03T00:00:00.000Z"));
}

#[test]
fn json_lines_accept_epoch_dates_in_seconds_and_milliseconds() {
    let mut s = sandbox();
    let lines = "{\"content\":\"cedar box\",\"created_at\":1767323045.5}\n\n{\"content\":\"dune hat\",\"created_at\":1767323045500}\n";
    assert_eq!(load(&mut s, "lines.jsonl", lines).imported, 2);
    assert_eq!(only(&mut s, "cedar").created_at, only(&mut s, "dune").created_at);
    assert_eq!(only(&mut s, "cedar").created_at, "2026-01-02T03:04:05.500Z");
}

#[test]
fn knowledge_graphs_become_sentences() {
    let mut s = sandbox();
    let graph = "{\"type\":\"entity\",\"name\":\"harbor\",\"entityType\":\"place\",\"observations\":[\"opens early\",\"has a crane\"]}\n\
        {\"type\":\"relation\",\"from\":\"harbor\",\"to\":\"island\",\"relationType\":\"serves\"}";
    assert_eq!(load(&mut s, "graph.jsonl", graph).imported, 3);
    assert_eq!(only(&mut s, "crane").text, "harbor: has a crane");
    assert_eq!(only(&mut s, "island").text, "harbor serves island");
}

#[test]
fn repeats_and_wrapped_originals_merge_into_the_earliest_record() {
    let mut s = sandbox();
    let snapshot = json!({ "memories": [
        { "text": "elm chair", "status": "active", "createdAt": "2026-03-04T00:00:00Z" },
        { "text": "{\"memory\":\"elm chair\",\"created_at\":\"2026-01-01T00:00:00Z\"}", "createdAt": "2026-03-04T00:00:00Z" },
        { "text": "{\"version\":1,\"type\":\"binding\"}", "createdAt": "2026-03-04T00:00:00Z" },
    ]});
    let report = load(&mut s, "snapshot.json", &snapshot.to_string());
    assert_eq!((report.found, report.imported, report.duplicates), (2, 1, 1));
    assert_eq!(only(&mut s, "elm").created_at, "2026-01-01T00:00:00.000Z");
}

#[test]
fn retired_and_expired_memories_stay_out_even_when_repeated() {
    let mut s = sandbox();
    let snapshot = json!([
        { "text": "fern pot is blue", "status": "superseded" },
        { "payload": { "text": "fern pot is blue" } },
        { "fact": "gate is open", "invalid_at": "2026-01-01T00:00:00Z" },
        { "text": "fern pot is green", "status": "active" },
    ]);
    let report = load(&mut s, "snapshot.json", &snapshot.to_string());
    assert_eq!((report.imported, report.retired, report.duplicates), (1, 2, 1));
    assert_eq!(only(&mut s, "fern").text, "fern pot is green");
}

#[test]
fn importing_again_adds_nothing_and_does_not_revive_corrected_memories() {
    let mut s = sandbox();
    let first = load(&mut s, "a.json", r#"[{"text":"ivory key"}]"#);
    assert_eq!(first.undated, 1);
    replace(&mut s.db, &first.sample[0].id, "bronze key");
    let again = load(&mut s, "a.json", r#"[{"text":"ivory key"}]"#);
    assert_eq!((again.imported, again.duplicates), (0, 1));
    assert_eq!(texts(&search(&mut s.db, json!({ "query": "key" }))), ["bronze key"]);
}

#[test]
fn markdown_topics_and_lists_are_read_and_indexes_skipped() {
    let mut s = sandbox();
    let folder = s.dir.path().join("notes/deep");
    fs::create_dir_all(&folder).unwrap();
    let topic = "---\nname: jade\ndescription: Jade bowl care\nmetadata:\n  type: feedback\n  modified: 2026-04-05T00:00:00Z\n---\n\nWash by hand.\n\n- no soap\n";
    fs::write(folder.join("jade.md"), topic).unwrap();
    fs::write(folder.join("INDEX.md"), "- [Jade](jade.md) - bowl\n").unwrap();
    fs::write(folder.join("image.png"), [0xff, 0xd8]).unwrap();
    let list = "# Garden\n\n```\n[2026-05-06] - kelp rope\n[unknown] - lilac bush\n  spans two lines\n```\n\nmoss path\n";
    fs::write(s.dir.path().join("notes/list.md"), list).unwrap();
    let options = ImportOptions { path: &s.dir.path().join("notes"), ..ImportOptions::default() };
    assert_eq!(import(&mut s.db, &options).unwrap().imported, 4);

    let jade = only(&mut s, "jade");
    assert_eq!(jade.text, "Jade bowl care\n\nWash by hand.\n\n- no soap");
    assert_eq!((jade.kind.as_str(), jade.created_at.as_str()), ("feedback", "2026-04-05T00:00:00.000Z"));
    assert_eq!(only(&mut s, "lilac").text, "lilac bush\n  spans two lines");
    let rope = only(&mut s, "kelp");
    assert_eq!(
        (rope.created_at.as_str(), &rope.metadata["tags"]),
        ("2026-05-06T00:00:00.000Z", &json!(["Garden"]))
    );
}

#[test]
fn a_dry_run_reports_without_saving() {
    let mut s = sandbox();
    let path = s.dir.path().join("a.json");
    fs::write(&path, r#"[{"rule":"nickel coin"}]"#).unwrap();
    let mut options =
        ImportOptions { path: &path, text_field: Some("rule"), dry_run: true, ..ImportOptions::default() };
    let preview = import(&mut s.db, &options).unwrap();
    assert_eq!((preview.imported, preview.sample[0].text.as_str()), (1, "nickel coin"));
    assert!(search(&mut s.db, json!({ "query": "nickel" })).is_empty());
    options.dry_run = false;
    assert_eq!(import(&mut s.db, &options).unwrap().imported, 1);
}

#[test]
fn broken_or_unsupported_files_change_nothing() {
    let mut s = sandbox();
    let half = "{\"text\":\"olive jar\"}\n{\"text\":";
    assert!(matches!(try_load(&mut s, "a.jsonl", half), Err(Error::BrokenJson(..))));
    assert!(matches!(try_load(&mut s, "a.sqlite", "x"), Err(Error::UnsupportedFile(_))));
    assert_eq!(load(&mut s, "chat.json", r#"[{"role":"user","content":"hello"}]"#).found, 0);
    assert!(search(&mut s.db, json!({ "query": "olive" })).is_empty());
    assert_eq!(remember(&mut s.db, "olive jar").similar.len(), 0);
}

#[test]
fn kinds_come_from_the_source_or_the_person_importing() {
    let mut s = sandbox();
    load(
        &mut s,
        "a.json",
        r#"[{"text":"crates are stacked","type":"Logistics"},{"text":"mustard jar is full"}]"#,
    );
    assert_eq!(only(&mut s, "crates").kind, "logistics");
    assert_eq!(only(&mut s, "mustard").kind, UNCLASSIFIED);
    let path = s.dir.path().join("b.json");
    fs::write(&path, r#"[{"text":"oars need oil","type":"Logistics"}]"#).unwrap();
    let options = ImportOptions { path: &path, kind: Some("preference"), ..ImportOptions::default() };
    import(&mut s.db, &options).unwrap();
    assert_eq!(only(&mut s, "oars").kind, "preference");
}

#[test]
fn an_export_keeps_what_matters_in_another_database() {
    let mut s = sandbox();
    connect(&mut s.db, &"pc".parse().unwrap()).unwrap();
    devices::rename(&mut s.db, &"pc".parse().unwrap(), "Office PC").unwrap();
    let input = json!({ "text": "ember fox", "kind": "decision", "key": "animal", "context": "zoo", "cues": "canine",
        "source": { "uri": "test://first" } });
    store(&mut s.db, &args(input), Some("pc")).unwrap();
    let old = remember(&mut s.db, "frost owl");
    replace(&mut s.db, &old.id, "frost hawk");
    let mut exported = Vec::new();
    export(&s.db, &mut exported).unwrap();
    let exported = String::from_utf8(exported).unwrap();

    let mut copy = sandbox();
    let report = load(&mut copy, "memories.jsonl", &exported);
    assert_eq!((report.found, report.imported), (2, 2));
    let (before, after) = (only(&mut s, "ember"), only(&mut copy, "ember"));
    let kept = |memory: Memory| {
        let Memory { text, kind, source, context, cues, key, device, created_at, .. } = memory;
        (text, kind, source.uri.to_string(), context, cues, key, device, created_at)
    };
    assert_eq!(kept(before), kept(after));
    assert_eq!(only(&mut copy, "frost").text, "frost hawk");
    assert_eq!(load(&mut copy, "memories.jsonl", &exported).imported, 0);
}
