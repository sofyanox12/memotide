mod common;

use common::{Sandbox, args, remember, remember_with, replace, sandbox, search, texts};
use memotide::budget::TokenBudget;
use memotide::context::context;
use memotide::db;
use memotide::model::Status;
use memotide::settings::{self, Retention};
use memotide::write::forget;
use serde_json::{Value, json};

fn profile(s: &mut Sandbox, input: Value) -> String {
    context(&mut s.db, &args(input), TokenBudget::default()).unwrap().text
}

#[test]
fn the_profile_holds_core_kinds_only() {
    let mut s = sandbox();
    remember_with(&mut s.db, "the keeper is called Ada", &json!({ "kind": "identity" }));
    remember_with(&mut s.db, "tea is served without sugar", &json!({ "kind": "preference" }));
    remember_with(&mut s.db, "the kettle was descaled", &json!({ "kind": "observation" }));
    let text = profile(&mut s, json!({}));
    assert!(text.contains("Ada") && text.contains("tea") && !text.contains("kettle"));

    let kettle = Retention { kind: "observation", days: None, delete: false, core: true };
    settings::retain(&s.db, &kettle).unwrap();
    assert!(profile(&mut s, json!({})).contains("kettle"));
}

#[test]
fn habits_lead_the_profile_until_the_session_asks_for_something_else() {
    let mut s = sandbox();
    for text in ["tea is served without sugar", "sails are folded by two people", "lamps are lit at dusk"] {
        remember_with(&mut s.db, text, &json!({ "kind": "preference" }));
    }
    s.db.execute("UPDATE clock SET tick = tick + 1", []).unwrap();
    search(&mut s.db, json!({ "query": "tea sugar" }));
    assert!(profile(&mut s, json!({})).lines().next().unwrap().contains("tea"));
    let sailing = profile(&mut s, json!({ "context": "folding sails" }));
    assert!(sailing.lines().next().unwrap().contains("sails"), "{sailing}");
    assert_eq!(sailing.lines().count(), 3);
}

#[test]
fn showing_the_profile_does_not_count_as_use() {
    let mut s = sandbox();
    remember_with(&mut s.db, "lamps are lit at dusk", &json!({ "kind": "preference" }));
    s.db.execute("UPDATE clock SET tick = tick + 1", []).unwrap();
    let changes = s.db.total_changes();
    profile(&mut s, json!({}));
    assert_eq!(s.db.total_changes(), changes);
}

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
