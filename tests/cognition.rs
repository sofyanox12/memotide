mod common;

use common::{Sandbox, args, remember, remember_with, replace, sandbox, search, texts};
use memotide::budget::TokenBudget;
use memotide::context::context;
use memotide::db;
use memotide::model::{Status, UNCLASSIFIED};
use memotide::review::{Review, review};
use memotide::settings::{self, Retention};
use memotide::write::forget;
use serde_json::{Value, json};

fn profile(s: &mut Sandbox, input: Value) -> String {
    context(&mut s.db, &args(input), TokenBudget::default()).unwrap().text
}

fn judge(s: &mut Sandbox, input: Value) -> Review {
    review(&mut s.db, &args(input), TokenBudget::default()).unwrap()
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
fn review_hands_out_unjudged_memories_until_none_are_left() {
    let mut s = sandbox();
    remember(&mut s.db, "north pump capacity is 256 litres per hour");
    remember(&mut s.db, "north pump capacity is 512 litres per hour");
    for note in ["maple shelves need varnish", "ferry leaves before noon", "copper bells ring twice"] {
        remember_with(&mut s.db, note, &json!({ "kind": "fact", "cues": "chore" }));
    }
    let first = judge(&mut s, json!({ "limit": 1 }));
    assert_eq!((first.remaining, first.items.items.len()), (2, 1));
    let item = &first.items.items[0];
    assert_eq!((item.memory.kind.as_str(), item.similar.len()), (UNCLASSIFIED, 1));

    let judgements = json!({ &item.memory.id: "Fact", &item.similar[0].id: "observation" });
    let cues = json!({ &item.memory.id: "throughput", &item.similar[0].id: "throughput" });
    let done = judge(&mut s, json!({ "judgements": judgements, "cues": cues }));
    assert_eq!((done.remaining, done.items.items.len()), (0, 0));
    assert_eq!(db::find(&s.db, &item.memory.id).unwrap().kind, "fact");
}

#[test]
fn review_adds_cues_to_earlier_memories_after_judging_the_others() {
    let mut s = sandbox();
    let unjudged = remember_with(&mut s.db, "ferry leaves before noon", &json!({ "cues": "boat" })).id;
    let uncued = remember_with(&mut s.db, "maple shelves need varnish", &json!({ "kind": "fact" })).id;
    let waiting = judge(&mut s, json!({}));
    let ids: Vec<_> = waiting.items.items.iter().map(|item| &item.memory.id).collect();
    assert_eq!((waiting.remaining, ids), (2, vec![&unjudged, &uncued]));

    for word in ["carpentry", "woodwork"] {
        assert_eq!(judge(&mut s, json!({ "cues": { &uncued: word } })).remaining, 1);
        assert_eq!(texts(&search(&mut s.db, json!({ "query": word }))), ["maple shelves need varnish"]);
    }
    assert!(search(&mut s.db, json!({ "query": "carpentry" })).is_empty());
    assert_eq!(db::find(&s.db, &uncued).unwrap().kind, "fact");
}

#[test]
fn an_unknown_id_leaves_all_judgements_unapplied() {
    let mut s = sandbox();
    let id = remember(&mut s.db, "ferry leaves before noon").id;
    let input = args(json!({ "judgements": { &id: "fact" }, "cues": { "ffffffff": "boat" } }));
    assert!(review(&mut s.db, &input, TokenBudget::default()).is_err());
    assert_eq!(db::find(&s.db, &id).unwrap().kind, UNCLASSIFIED);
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
