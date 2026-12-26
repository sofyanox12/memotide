mod common;

use common::{remember, remember_with, replace, sandbox, search, texts};
use memotide::db;
use memotide::model::Status;
use memotide::write::forget;
use serde_json::json;

#[test]
fn a_memory_is_found_by_the_situation_it_was_stored_in() {
    let mut s = sandbox();
    let stored = json!({ "context": "lighthouse restoration" });
    let id = remember_with(&mut s.db, "the stairs need new rails", &stored).id;
    remember_with(&mut s.db, "the stairs were painted", &json!({ "context": "museum visit" }));
    remember(&mut s.db, "copper bells ring twice");
    assert_eq!(texts(&search(&mut s.db, json!({ "query": "lighthouse" }))), ["the stairs need new rails"]);
    let fixed = replace(&mut s.db, &id, "the stairs have new rails").id;
    assert_eq!(db::find(&s.db, &fixed).unwrap().context.as_deref(), Some("lighthouse restoration"));
}

#[test]
fn merging_keeps_the_originals_as_history() {
    let mut s = sandbox();
    let first = remember(&mut s.db, "the gate opens at nine").id;
    let second = remember(&mut s.db, "on weekdays the gate opens at nine").id;
    let derived = remember_with(&mut s.db, "arrive after nine", &json!({ "dependencies": [first] })).id;
    let merge = json!({ "kind": "fact", "replaces": [first, second] });
    let merged = remember_with(&mut s.db, "the gate opens at nine on weekdays", &merge);
    assert_eq!(merged.invalidated, [derived]);
    for id in [&first, &second] {
        assert_eq!(db::find(&s.db, id).unwrap().status, Status::Superseded);
    }
    assert_eq!(
        texts(&search(&mut s.db, json!({ "query": "gate opens" }))),
        ["the gate opens at nine on weekdays"]
    );
    assert_eq!(forget(&mut s.db, &merged.id).unwrap().len(), 4);
}
