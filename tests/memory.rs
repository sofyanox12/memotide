mod common;

use common::{FOREIGN_QUERIES, args, remember, remember_with, replace, sandbox, search, texts};
use memotide::Error;
use memotide::budget::{TokenBudget, estimate_tokens};
use memotide::context::{Exclusion, context};
use memotide::db;
use memotide::model::{SHORT_ID_LENGTH, Status, short_id};
use memotide::recall::{Inspection, REPHRASE, RecallArgs, inspect, is_unfamiliar};
use memotide::settings;
use memotide::write::{CorrectArgs, Outcome, StoreArgs, correct, forget, store};
use serde_json::json;

#[test]
fn recall_matches_other_word_forms_and_ignores_query_syntax() {
    let mut s = sandbox();
    remember(&mut s.db, "Preferred correction style for commits");
    remember(&mut s.db, "Unrelated kitchen recipe");
    let hits = search(&mut s.db, json!({ "query": "\"corrected\" AND (commit* NEAR" }));
    assert_eq!(texts(&hits), ["Preferred correction style for commits"]);
    assert!(search(&mut s.db, json!({ "query": "!!! ***" })).is_empty());
}

#[test]
fn recall_drops_hits_far_below_the_best_one() {
    let mut s = sandbox();
    remember(&mut s.db, "quartz lantern winding guide");
    remember(&mut s.db, "the guide of a long unrelated story about gardens, boats, rivers and mountains");
    for topic in ["alpha", "beta", "gamma", "delta"] {
        remember(&mut s.db, &format!("filler {topic}"));
    }
    let hits = search(&mut s.db, json!({ "query": "quartz lantern winding guide" }));
    assert_eq!(texts(&hits), ["quartz lantern winding guide"]);
    assert!(
        hits.iter().all(|hit| hit.score >= hits[0].score * settings::load(&s.db).unwrap().relevance_floor)
    );
}

#[test]
fn a_word_counts_as_familiar_by_its_share_of_the_memories() {
    let mut s = sandbox();
    assert!(!is_unfamiliar(&s.db, "anything").unwrap());
    remember(&mut s.db, "a single lantern");
    assert!(!is_unfamiliar(&s.db, "lanterns").unwrap());
    assert!(is_unfamiliar(&s.db, "penguin").unwrap());
    let fill = "
        WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 1500)
        INSERT INTO memories (id, text, kind, source_uri, created_at)
        SELECT 'filler' || i, 'common filler', 'fact', 'test://fill', '2026-01-01T00:00:00.000Z' FROM n";
    s.db.execute(fill, []).unwrap();
    assert!(is_unfamiliar(&s.db, "lantern").unwrap());
    assert!(!is_unfamiliar(&s.db, "common filler lantern").unwrap());
    assert!(!is_unfamiliar(&s.db, "!!!").unwrap());
}

#[test]
fn context_gives_advice_only_for_an_unfamiliar_query() {
    let mut s = sandbox();
    remember(&mut s.db, "the harbor lighthouse lamp is green");
    let mut advice = |input| context(&mut s.db, &args(input), TokenBudget::default()).unwrap().advice;
    for query in FOREIGN_QUERIES {
        assert_eq!(advice(json!({ "query": query })), Some(REPHRASE), "{query}");
    }
    assert_eq!(advice(json!({ "query": "lighthouse lamp" })), None);
    assert_eq!(advice(json!({})), None);
}

#[test]
fn cues_lead_to_a_memory_but_weigh_less_than_its_text() {
    let mut s = sandbox();
    let cued = "the skipper replaced the outboard motor";
    let id = remember_with(&mut s.db, cued, &json!({ "cues": "boat engine repair" })).id;
    let worded = "the boat has a new outboard engine";
    remember(&mut s.db, worded);
    for topic in ["alpha", "beta", "gamma", "delta"] {
        remember(&mut s.db, &format!("filler {topic}"));
    }
    assert_eq!(texts(&search(&mut s.db, json!({ "query": "repair" }))), [cued]);
    assert_eq!(texts(&search(&mut s.db, json!({ "query": "boat engine" })))[0], worded);
    let corrected = "the skipper replaced the inboard motor";
    replace(&mut s.db, &id, corrected);
    assert_eq!(texts(&search(&mut s.db, json!({ "query": "repair" }))), [corrected]);
}

#[test]
fn recall_filters_by_kind_and_limit() {
    let mut s = sandbox();
    remember_with(&mut s.db, "deploy on friday", &json!({ "kind": "fact" }));
    remember_with(&mut s.db, "deploy on monday", &json!({ "kind": "decision" }));
    let decisions = search(&mut s.db, json!({ "query": "deploy", "kinds": ["decision"] }));
    assert_eq!(decisions.len(), 1);
    assert_eq!(decisions[0].memory.kind, "decision");
    assert_eq!(search(&mut s.db, json!({ "query": "deploy", "limit": 1 })).len(), 1);
}

#[test]
fn long_text_is_cut_in_recall_but_whole_in_inspect() {
    let mut s = sandbox();
    let text = "\u{e9}".repeat(settings::load(&s.db).unwrap().text_length) + " tail";
    let id = remember(&mut s.db, &text).id;
    let hits = search(&mut s.db, json!({ "query": "tail" }));
    assert!(hits[0].memory.text.contains("memory_inspect"));
    let Inspection::One(memory) =
        inspect(&mut s.db, &args(json!({ "id": id })), TokenBudget::default()).unwrap()
    else {
        panic!("expected one memory");
    };
    assert_eq!(memory.text, text);
}

#[test]
fn inspect_shows_what_was_stored_around_a_memory() {
    let mut s = sandbox();
    let ids = ["amber", "birch", "cedar", "delta", "ember", "fjord"].map(|text| remember(&mut s.db, text).id);
    replace(&mut s.db, &ids[1], "birch bark");
    let mut around = |id: &str, tokens: u32| {
        let budget = serde_json::from_value(json!(tokens)).unwrap();
        let shown = inspect(&mut s.db, &args(json!({ "id": id, "around": 2 })), budget).unwrap();
        let Inspection::Around(shown) = shown else { panic!("expected several memories") };
        (shown.items.into_iter().map(|brief| brief.text).collect::<Vec<_>>(), shown.omitted)
    };
    assert_eq!(
        around(&ids[3], 1500),
        (["amber", "cedar", "delta", "ember", "fjord"].map(String::from).into(), 0)
    );
    assert_eq!(around(&ids[0], 1500).0, ["amber", "cedar", "delta"]);
}

#[test]
fn the_closest_memories_come_first_when_not_all_fit() {
    let mut s = sandbox();
    let [_, middle, _] = ["a", "b", "c"].map(|text| remember(&mut s.db, &text.repeat(500)).id);
    let budget = serde_json::from_value(json!(300)).unwrap();
    let shown = inspect(&mut s.db, &args(json!({ "id": middle, "around": 1 })), budget).unwrap();
    let Inspection::Around(shown) = shown else { panic!("expected several memories") };
    assert_eq!((shown.items[0].id.as_str(), shown.items.len(), shown.omitted), (middle.as_str(), 1, 2));
}

#[test]
fn storing_the_same_claim_again_keeps_one_copy() {
    let mut s = sandbox();
    let first = remember(&mut s.db, "the gate opens at nine");
    let second = remember(&mut s.db, "the gate opens at nine");
    assert_eq!((second.outcome, &second.id), (Outcome::Duplicate, &first.id));
}

#[test]
fn storing_a_changed_claim_points_at_the_old_one() {
    let mut s = sandbox();
    let old = remember(&mut s.db, "north reservoir pump capacity is 256 litres per hour");
    for note in ["maple shelves need varnish", "ferry leaves before noon", "copper bells ring twice"] {
        remember(&mut s.db, note);
    }
    let new = remember(&mut s.db, "north reservoir pump capacity is 512 litres per hour");
    let similar: Vec<_> = new.similar.iter().map(|brief| &brief.id).collect();
    assert_eq!(similar, [&old.id]);
}

#[test]
fn correction_retires_the_old_version_and_everything_derived() {
    let mut s = sandbox();
    let base = remember_with(&mut s.db, "library opens at eight", &json!({ "kind": "fact", "key": "color" }));
    let derived =
        remember_with(&mut s.db, "arrive at eight for the tour", &json!({ "dependencies": [base.id] }));
    let nested = remember_with(&mut s.db, "tour badge is ready", &json!({ "dependencies": [derived.id] }));
    let fixed = replace(&mut s.db, &base.id, "library opens at ten");

    assert_eq!(fixed.outcome, Outcome::Corrected);
    let mut invalidated = fixed.invalidated.clone();
    invalidated.sort();
    let mut expected = vec![derived.id.clone(), nested.id];
    expected.sort();
    assert_eq!(invalidated, expected);
    assert!(search(&mut s.db, json!({ "query": "tour badge" })).is_empty());

    let current = db::find(&s.db, &fixed.id).unwrap();
    assert_eq!((current.kind.as_str(), current.key.as_deref()), ("fact", Some("color")));
    assert_eq!(current.supersedes.as_deref().map(short_id), Some(base.id.as_str()));
    let old = db::find(&s.db, &base.id).unwrap();
    assert_eq!((old.status, old.retired_by), (Status::Superseded, Some(current.id)));
    assert_eq!(db::find(&s.db, &derived.id).unwrap().status, Status::Invalidated);
}

#[test]
fn recall_can_answer_as_of_an_earlier_instant() {
    let mut s = sandbox();
    let old = remember(&mut s.db, "library opens at eight");
    let before = db::now(&s.db).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(5));
    replace(&mut s.db, &old.id, "library opens at ten");
    let then = search(&mut s.db, json!({ "query": "library", "asOf": before }));
    assert_eq!(texts(&then), ["library opens at eight"]);
    assert_eq!(then[0].memory.status, Some(Status::Superseded));
    assert_eq!(texts(&search(&mut s.db, json!({ "query": "library" }))), ["library opens at ten"]);
    let bad: RecallArgs = args(json!({ "query": "library", "asOf": "yesterday" }));
    assert!(matches!(
        memotide::recall::recall(&mut s.db, &bad, TokenBudget::default()),
        Err(Error::InvalidTimestamp(_))
    ));
}

#[test]
fn retired_or_unknown_memories_cannot_be_built_upon() {
    let mut s = sandbox();
    let old = remember(&mut s.db, "library opens at eight");
    replace(&mut s.db, &old.id, "library opens at ten");
    let source = json!({ "uri": "test://x" });
    let again: CorrectArgs = args(json!({ "id": old.id, "text": "x", "reason": "y", "source": source }));
    assert!(matches!(correct(&mut s.db, &again, None), Err(Error::Inactive(_))));
    let lost: StoreArgs = args(json!({ "text": "x", "source": source, "dependencies": ["ffffffff"] }));
    assert!(matches!(store(&mut s.db, &lost, None), Err(Error::NotFound(_))));
    let short = &old.id[..SHORT_ID_LENGTH - 1];
    assert!(matches!(db::find(&s.db, short), Err(Error::IdTooShort(_))));
}

#[test]
fn context_stays_within_budget_and_reports_what_it_left_out() {
    let mut s = sandbox();
    for index in 0..20 {
        remember(&mut s.db, &format!("release checklist step {index}: verify the changelog and tag"));
    }
    let packet = context(
        &mut s.db,
        &args(json!({ "query": "release checklist", "maxTokens": 300 })),
        TokenBudget::default(),
    )
    .unwrap();
    assert!(!packet.abstained && packet.tokens <= packet.token_budget);
    assert!(estimate_tokens(&packet.text) <= packet.token_budget);
    assert_eq!(packet.excluded[&Exclusion::Budget] + packet.text.lines().count(), 20);
}

#[test]
fn context_shows_both_sides_of_a_dispute_and_withholds_what_rests_on_it() {
    let mut s = sandbox();
    let node = remember_with(&mut s.db, "museum wall color is ivory", &json!({ "key": "color" }));
    let rust = remember_with(&mut s.db, "museum wall color is olive", &json!({ "key": "color" }));
    remember_with(&mut s.db, "museum wall color suits the frames", &json!({ "dependencies": [node.id] }));
    let packet =
        context(&mut s.db, &args(json!({ "query": "museum wall color" })), TokenBudget::default()).unwrap();
    assert_eq!(packet.conflicts["color"], [node.id, rust.id]);
    assert_eq!(packet.excluded[&Exclusion::ProvenanceConflict], 1);
    assert!(!packet.text.contains("frames"));
}

#[test]
fn context_abstains_when_nothing_matches() {
    let mut s = sandbox();
    assert!(
        context(&mut s.db, &args(json!({ "query": "anything" })), TokenBudget::default()).unwrap().abstained
    );
}

#[test]
fn forgetting_erases_all_versions_and_derived_memories_from_disk() {
    let mut s = sandbox();
    let secret = remember(&mut s.db, "token is examplevalue");
    remember_with(&mut s.db, "login uses examplevalue", &json!({ "dependencies": [secret.id] }));
    let fixed = replace(&mut s.db, &secret.id, "token was rotated");
    remember(&mut s.db, "keep this one");
    assert_eq!(forget(&mut s.db, &fixed.id).unwrap().len(), 3);
    assert_eq!(search(&mut s.db, json!({ "query": "keep" })).len(), 1);
    drop(s.db);
    let stored = std::fs::read(s.dir.path().join("memory.sqlite")).unwrap();
    assert!(!stored.windows("examplevalue".len()).any(|window| window == b"examplevalue"));
}

#[test]
fn a_backup_is_complete_and_private() {
    let mut s = sandbox();
    remember(&mut s.db, "survives a backup");
    let copy = s.dir.path().join("copy.sqlite");
    db::backup(&s.db, &copy).unwrap();
    #[cfg(unix)]
    assert_eq!(std::os::unix::fs::MetadataExt::mode(&copy.metadata().unwrap()) & 0o077, 0);
    assert_eq!(search(&mut db::open(&copy).unwrap(), json!({ "query": "backup" })).len(), 1);
}

#[test]
fn foreign_databases_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("other.sqlite");
    rusqlite::Connection::open(&path).unwrap().execute_batch("CREATE TABLE notes (x)").unwrap();
    assert!(matches!(db::open(&path), Err(Error::ForeignDatabase(_))));
}

#[test]
fn a_budget_keeps_the_best_hits_and_says_how_many_are_missing() {
    let mut s = sandbox();
    for index in 0..10 {
        remember(
            &mut s.db,
            &format!("tidal gauge reading {index} was taken near the old stone pier at dawn"),
        );
    }
    let input: RecallArgs = args(json!({ "query": "tidal gauge reading" }));
    let all = memotide::recall::recall(&mut s.db, &input, TokenBudget::default()).unwrap().hits;
    let small: TokenBudget = "300".parse().unwrap();
    let some = memotide::recall::recall(&mut s.db, &input, small).unwrap().hits;
    assert!(all.note().is_none() && some.note().is_some());
    assert_eq!(some.items.len() + some.omitted, all.items.len());
    assert_eq!(texts(&some.items), texts(&all.items)[..some.items.len()]);
    assert!(estimate_tokens(&serde_json::to_string(&some).unwrap()) <= small.get() as usize);
}

#[test]
fn an_agent_can_lower_the_budget_but_not_raise_it() {
    let mut s = sandbox();
    let owner: TokenBudget = "500".parse().unwrap();
    for (asked, granted) in [(300, 300), (9000, 500)] {
        let input = args(json!({ "query": "x", "maxTokens": asked }));
        let packet = context(&mut s.db, &input, owner).unwrap();
        assert_eq!(packet.token_budget, granted);
    }
    assert!("299".parse::<TokenBudget>().is_err());
}

#[test]
fn a_database_from_another_format_is_left_alone() {
    let s = sandbox();
    let path = s.dir.path().join("memory.sqlite");
    s.db.pragma_update(None, "user_version", db::FORMAT_VERSION + 1).unwrap();
    assert!(matches!(db::open(&path), Err(Error::UnknownFormat(_))));
    let copy = s.dir.path().join("copy.sqlite");
    s.db.pragma_update(None, "user_version", db::FORMAT_VERSION).unwrap();
    db::backup(&s.db, &copy).unwrap();
    assert!(db::open(&copy).is_ok());
}
