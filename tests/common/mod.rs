#![allow(dead_code)]

use memotide::budget::TokenBudget;
use memotide::db;
use memotide::recall::{BriefHit, recall};
use memotide::write::{Receipt, correct, store};
use rusqlite::Connection;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tempfile::TempDir;

/// Asks for the color of a lighthouse lamp in several languages and scripts.
pub const FOREIGN_QUERIES: [&str; 6] = [
    "de qué color es la lámpara del faro",
    "welche Farbe hat die Lampe am Leuchtturm",
    "какого цвета лампа маяка",
    "ما لون مصباح المنارة",
    "灯台のランプは何色ですか",
    "등대 램프는 무슨 색인가요",
];

pub struct Sandbox {
    pub dir: TempDir,
    pub db: Connection,
}

pub fn sandbox() -> Sandbox {
    let dir = tempfile::tempdir().unwrap();
    let db = db::open(&dir.path().join("memory.sqlite")).unwrap();
    Sandbox { dir, db }
}

/// Deserializes tool arguments, including input validation.
pub fn args<T: DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).unwrap()
}

pub fn remember(db: &mut Connection, text: &str) -> Receipt {
    remember_with(db, text, &json!({}))
}

pub fn remember_with(db: &mut Connection, text: &str, extra: &Value) -> Receipt {
    let mut input = json!({ "text": text, "source": { "uri": "test://case" } });
    input.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    store(db, &args(input), None).unwrap()
}

pub fn replace(db: &mut Connection, id: &str, text: &str) -> Receipt {
    let input = json!({ "id": id, "text": text, "reason": "changed", "source": { "uri": "test://fix" } });
    correct(db, &args(input), None).unwrap()
}

pub fn search(db: &mut Connection, input: Value) -> Vec<BriefHit> {
    recall(db, &args(input), TokenBudget::default()).unwrap().hits.items
}

pub fn texts(hits: &[BriefHit]) -> Vec<&str> {
    hits.iter().map(|hit| hit.memory.text.as_str()).collect()
}
