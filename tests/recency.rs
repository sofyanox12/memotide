mod common;

use std::collections::BTreeSet;

use common::{args, remember, sandbox, search, texts};
use memotide::Error;
use memotide::budget::TokenBudget;
use memotide::recall::recall;
use rusqlite::Connection;
use serde_json::{Value, json};

const PAGE: usize = 20;

fn remember_on(db: &mut Connection, date: &str, text: &str) -> String {
    let id = remember(db, text).id;
    db.execute(
        "UPDATE memories SET created_at = ?1 || 'T12:00:00.000Z' WHERE id LIKE ?2 || '%'",
        [date, &id],
    )
    .unwrap();
    id
}

/// Follows the notes from page to page, storing another match after the first one.
fn read_all(db: &mut Connection, mut input: Value) -> Vec<String> {
    let mut found = Vec::new();
    loop {
        let page = recall(db, &args(input.clone()), TokenBudget::default()).unwrap();
        found.extend(page.hits.items.iter().map(|hit| hit.memory.id.clone()));
        let Some(note) = page.note() else { return found };
        let last = found.last().unwrap();
        assert!(note.contains(last), "{note}");
        input["after"] = json!(last);
        if found.len() == PAGE {
            remember(db, "ferry timetable stored between two pages");
        }
    }
}

#[test]
fn newest_brings_up_a_recent_change_that_the_best_matches_hide() {
    let mut s = sandbox();
    let recent = "the ferry company moved its winter timetable to the northern pier after the storm";
    remember_on(&mut s.db, "2026-03-09", recent);
    remember_on(&mut s.db, "2026-03-01", "latest ferry update");
    remember_on(&mut s.db, "2026-03-02", "homepage section latest update");
    let best = search(&mut s.db, json!({ "query": "latest ferry update" }));
    assert!(!texts(&best).contains(&recent));
    let newest = search(&mut s.db, json!({ "query": "ferry", "newest": true }));
    assert_eq!(texts(&newest), [recent, "latest ferry update"]);
}

#[test]
fn since_accepts_a_date_or_an_instant_and_includes_it() {
    let mut s = sandbox();
    for day in ["2026-03-01", "2026-03-02", "2026-03-03"] {
        remember_on(&mut s.db, day, &format!("ferry log {day}"));
    }
    for (since, count) in [("2026-03-02", 2), ("2026-03-02T12:00:00Z", 2), ("2026-03-02T12:00:01Z", 1)] {
        assert_eq!(search(&mut s.db, json!({ "query": "ferry", "since": since })).len(), count, "{since}");
    }
}

#[test]
fn following_the_notes_reaches_every_match_once() {
    for (newest, count) in [(true, 3 * PAGE), (false, 2 * PAGE)] {
        let mut s = sandbox();
        let stored: Vec<_> =
            (0..count).map(|index| remember(&mut s.db, &format!("ferry timetable {index}")).id).collect();
        let mut found = read_all(&mut s.db, json!({ "query": "ferry", "newest": newest, "limit": PAGE }));
        found.retain(|id| stored.contains(id));
        assert_eq!(found.len(), stored.len(), "newest: {newest}");
        assert_eq!(found.iter().collect::<BTreeSet<_>>().len(), stored.len(), "newest: {newest}");
    }
}

#[test]
fn omissions_are_mentioned_even_if_no_result_fits() {
    let mut s = sandbox();
    remember(&mut s.db, &"\u{706f}\u{53f0} ".repeat(200));
    let page =
        recall(&mut s.db, &args(json!({ "query": "\u{706f}\u{53f0}" })), "300".parse().unwrap()).unwrap();
    assert!(page.hits.items.is_empty() && page.note().is_some());
}

#[test]
fn continuing_after_a_memory_outside_the_results_is_refused() {
    let mut s = sandbox();
    remember(&mut s.db, "ferry timetable");
    let other = remember(&mut s.db, "copper bells").id;
    let input = args(json!({ "query": "ferry", "after": other }));
    assert!(matches!(recall(&mut s.db, &input, TokenBudget::default()), Err(Error::NotAResult(_))));
}
