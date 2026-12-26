mod common;

use common::{args, remember, remember_with, replace, sandbox, search, texts};
use memotide::budget::TokenBudget;
use memotide::recall::{RecallArgs, recall};
use memotide::settings::{self, Retention};
use memotide::usage::{expiring, record, strength};
use memotide::{Error, db};
use rusqlite::Connection;
use serde_json::json;

const FIRST_YEAR: u32 = 3000;

/// Lets the store be used on `count` further days without touching any memory.
fn pass_days(db: &mut Connection, count: u32) {
    let used: u32 = db.query_row("SELECT tick FROM clock", [], |row| row.get(0)).unwrap();
    for number in used..used + count {
        let day = format!("{}-{:02}-{:02}", FIRST_YEAR + number / 336, number / 28 % 12 + 1, number % 28 + 1);
        record(db, &[], &day).unwrap();
    }
}

/// The seeded retention period, read from the store.
fn period(db: &Connection, kind: &str) -> u32 {
    let days = &settings::describe(db).unwrap()["retention"][kind]["days"];
    days.as_u64().unwrap().try_into().unwrap()
}

fn observe(db: &mut Connection, text: &str) -> String {
    remember_with(db, text, &json!({ "kind": "observation" })).id
}

fn exists(db: &Connection, id: &str) -> bool {
    db::find(db, id).is_ok()
}

#[test]
fn a_precise_question_returns_less_than_a_broad_one() {
    let mut s = sandbox();
    for index in 0..8 {
        remember(&mut s.db, &format!("harbor ferry note {index}"));
    }
    remember(&mut s.db, "harbor ferry schedule for the winter regatta");
    let precise = search(&mut s.db, json!({ "query": "winter regatta schedule harbor" }));
    let broad = search(&mut s.db, json!({ "query": "harbor ferry" }));
    assert_eq!(precise.len(), 1);
    assert!(broad.len() > 5);
}

#[test]
fn session_context_puts_related_memories_first() {
    let mut s = sandbox();
    remember(&mut s.db, "paint order is 12 cans for house willow");
    remember(&mut s.db, "paint order is 30 cans for house aspen");
    for filler in ["copper bells", "maple shelves", "quiet river", "paper lantern"] {
        remember(&mut s.db, filler);
    }
    for house in ["willow", "aspen"] {
        let hits =
            search(&mut s.db, json!({ "query": "paint order", "context": format!("visiting {house}") }));
        assert!(hits[0].memory.text.ends_with(house), "{:?}", texts(&hits));
    }
    assert!(search(&mut s.db, json!({ "query": "sailing", "context": "willow" })).is_empty());
}

#[test]
fn unused_memories_rank_lower_and_shrink_before_they_expire() {
    let mut s = sandbox();
    observe(&mut s.db, &("granite quarry survey ".to_owned() + &"detail ".repeat(200)));
    for filler in ["copper bells", "maple shelves", "quiet river"] {
        remember(&mut s.db, filler);
    }
    let fresh = search(&mut s.db, json!({ "query": "granite" })).remove(0);
    let half = period(&s.db, "observation") / 2;
    pass_days(&mut s.db, half);
    let faded = search(&mut s.db, json!({ "query": "granite" })).remove(0);
    assert!(faded.score < fresh.score && faded.memory.text.len() < fresh.memory.text.len());
    let settings = settings::load(&s.db).unwrap();
    assert!(faded.memory.text.len() > settings.faded_text_length);
    assert!(strength(Some(0.1), &settings) > strength(Some(0.2), &settings));
}

#[test]
fn only_kinds_marked_for_deletion_are_deleted() {
    let mut s = sandbox();
    let unused = observe(&mut s.db, "old hallway color was teal");
    let used = observe(&mut s.db, "workshop key hangs by the stairs");
    let base = observe(&mut s.db, "cellar holds twelve crates");
    let rule = remember_with(
        &mut s.db,
        "crates get a label",
        &json!({ "kind": "preference", "dependencies": [base] }),
    )
    .id;
    let unjudged = remember(&mut s.db, "attic window faces north").id;

    let days = period(&s.db, "observation");
    pass_days(&mut s.db, days - 1);
    let soon: Vec<_> = expiring(&s.db, 1).unwrap().into_iter().map(|entry| entry.memory.id).collect();
    assert!(soon.contains(&unused) && !soon.contains(&rule) && !soon.contains(&unjudged));

    let seq = s.db.query_row("SELECT seq FROM memories WHERE id LIKE ?1 || '%'", [&used], |row| row.get(0));
    record(&mut s.db, &[seq.unwrap()], "8000-01-01").unwrap();
    record(&mut s.db, &[], "8000-01-02").unwrap();
    assert!(!exists(&s.db, &unused));
    assert!([&used, &base, &rule, &unjudged].iter().all(|id| exists(&s.db, id)));
}

#[test]
fn retention_and_settings_follow_the_stored_values() {
    let mut s = sandbox();
    let journal = remember_with(&mut s.db, "fog lifted at noon", &json!({ "kind": "journal" })).id;
    let note = observe(&mut s.db, "harbor lamp was replaced");
    settings::retain(&s.db, &Retention { kind: "Journal", days: Some(3), delete: true, core: false })
        .unwrap();
    settings::retain(&s.db, &Retention { kind: "observation", days: None, delete: false, core: false })
        .unwrap();
    pass_days(&mut s.db, 3);
    assert!(!exists(&s.db, &journal));
    pass_days(&mut s.db, 500);
    assert!(exists(&s.db, &note));

    settings::set(&s.db, "textLength", 50.0).unwrap();
    assert_eq!(settings::load(&s.db).unwrap().text_length, 50);
    for (name, value) in [("scoreDrop", 7.0), ("unknown", 1.0)] {
        assert!(matches!(settings::set(&s.db, name, value), Err(Error::InvalidSetting(..))));
    }
}

#[test]
fn replaced_versions_expire_without_harming_the_current_one() {
    let mut s = sandbox();
    let old = remember_with(&mut s.db, "gate code uses four digits", &json!({ "kind": "preference" })).id;
    let new = replace(&mut s.db, &old, "gate code uses six digits").id;
    let days = period(&s.db, "retired");
    pass_days(&mut s.db, days + 1);
    assert!(!exists(&s.db, &old));
    assert!(db::find(&s.db, &new).unwrap().supersedes.is_none());
}

#[test]
fn an_idle_store_ages_nothing() {
    let mut s = sandbox();
    let id = observe(&mut s.db, "lighthouse keeper keeps a log");
    record(&mut s.db, &[], "3000-01-01").unwrap();
    record(&mut s.db, &[], "3900-01-01").unwrap();
    assert!(exists(&s.db, &id));
}

#[test]
fn repeated_use_on_one_day_counts_once_and_writes_once() {
    let mut s = sandbox();
    remember(&mut s.db, "orchard gate sticks in the rain");
    pass_days(&mut s.db, 1);
    let input: RecallArgs = args(json!({ "query": "orchard" }));
    recall(&mut s.db, &input, TokenBudget::default()).unwrap();
    let changes = s.db.total_changes();
    recall(&mut s.db, &input, TokenBudget::default()).unwrap();
    assert_eq!(s.db.total_changes(), changes);
    let uses: u32 = s.db.query_row("SELECT uses FROM usage", [], |row| row.get(0)).unwrap();
    assert_eq!(uses, 1);
}

#[test]
fn a_result_strengthened_by_being_shown_does_not_hide_the_next_one() {
    let mut s = sandbox();
    let faded = observe(&mut s.db, "orchard gate");
    let days = period(&s.db, "observation");
    pass_days(&mut s.db, days - 1);
    let next = observe(&mut s.db, "orchard ladder leans on the old wall behind the shed");
    for filler in ["copper bells", "maple shelves", "quiet river", "paper lantern"] {
        observe(&mut s.db, filler);
    }
    let query = json!({ "query": "orchard gate", "limit": 1 });
    let first = search(&mut s.db, query.clone())[0].memory.id.clone();
    let mut rest = query;
    rest["after"] = json!(first);
    let second = search(&mut s.db, rest)[0].memory.id.clone();
    assert_eq!([first, second], [faded, next]);
}

#[test]
fn deletion_is_spread_over_several_days() {
    let mut s = sandbox();
    settings::set(&s.db, "dailyDeletions", 2.0).unwrap();
    for index in 0..3 {
        observe(&mut s.db, &format!("shelf {index} is empty"));
    }
    let count = |db: &Connection| -> u32 {
        db.query_row("SELECT count(*) FROM memories", [], |row| row.get(0)).unwrap()
    };
    let days = period(&s.db, "observation");
    pass_days(&mut s.db, days);
    assert_eq!(count(&s.db), 1);
    pass_days(&mut s.db, 1);
    assert_eq!(count(&s.db), 0);
}

#[test]
fn a_new_day_merges_the_search_index() {
    let mut s = sandbox();
    for index in 0..5 {
        observe(&mut s.db, &format!("tide table {index}"));
    }
    let parts = |db: &Connection| -> u32 {
        db.query_row("SELECT count(DISTINCT segid) FROM memories_fts_idx", [], |row| row.get(0)).unwrap()
    };
    assert!(parts(&s.db) > 1);
    pass_days(&mut s.db, 1);
    assert_eq!(parts(&s.db), 1);
    assert_eq!(search(&mut s.db, json!({ "query": "tide" })).len(), 5);
}
