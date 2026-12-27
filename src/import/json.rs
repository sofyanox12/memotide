//! Finds memories by shape anywhere in a JSON document or a sequence of JSON lines.

use serde_json::{Deserializer, Map, Value};

use super::{Entry, Lifecycle, markdown};

type Object = Map<String, Value>;

const TEXT: [&str; 4] = ["memory", "text", "content", "fact"];
const CREATED: [&str; 5] = ["created_at", "createdAt", "timestamp", "date", "valid_at"];
const ENDS: [&str; 5] = ["expiration_date", "expires_at", "valid_until", "validUntil", "invalid_at"];
const KIND: [&str; 4] = ["kind", "memory_type", "type", "category"];
const TAGS: [&str; 2] = ["tags", "categories"];
const ID: [&str; 3] = ["id", "uuid", "content_hash"];
/// Fields that hold a whole document of memories instead of one.
const DOCUMENT: [&str; 1] = ["conversations_memory"];
/// Larger numbers are milliseconds; as seconds they would lie beyond the year 5000.
const MAX_EPOCH_SECONDS: f64 = 1e11;

struct Reader<'a> {
    text_fields: Vec<&'a str>,
    entries: Vec<Entry>,
}

pub fn read(content: &str, text_field: Option<&str>) -> serde_json::Result<Vec<Entry>> {
    let mut reader =
        Reader { text_fields: text_field.into_iter().chain(TEXT).collect(), entries: Vec::new() };
    for document in Deserializer::from_str(content).into_iter() {
        reader.visit(&document?, None);
    }
    Ok(reader.entries)
}

impl Reader<'_> {
    /// `date` comes from the closest enclosing object that has one.
    fn visit(&mut self, value: &Value, date: Option<&str>) {
        match value {
            Value::Array(items) => items.iter().for_each(|item| self.visit(item, date)),
            Value::Object(fields) => self.visit_object(fields, date),
            _ => {}
        }
    }

    fn visit_object(&mut self, fields: &Object, date: Option<&str>) {
        // A chat message is a transcript line, not a memory.
        if fields.contains_key("role") {
            return;
        }
        let own_date = scalar(fields, &CREATED);
        let date = own_date.as_deref().or(date);
        if let Some(document) = string(fields, &DOCUMENT) {
            self.entries.extend(markdown::read(document));
        } else if let Some(text) = string(fields, &self.text_fields) {
            self.visit_text(text, fields, date);
        } else if let Some(claims) = graph_claims(fields) {
            self.entries.extend(claims.into_iter().map(|text| entry(text, fields, date)));
        } else {
            fields.values().for_each(|child| self.visit(child, date));
        }
    }

    /// Some exports wrap the original record as a JSON string, which is read in its place.
    fn visit_text(&mut self, text: &str, fields: &Object, date: Option<&str>) {
        let text = text.trim();
        match serde_json::from_str::<Object>(text) {
            Ok(wrapped) => self.visit_object(&wrapped, date),
            Err(_) if text.is_empty() => {}
            Err(_) => self.entries.push(entry(text.to_owned(), fields, date)),
        }
    }
}

fn entry(text: String, fields: &Object, date: Option<&str>) -> Entry {
    let uri = fields.get("source").and_then(|source| source["uri"].as_str());
    // Other tools use these names for other things, so they only count in our own exports.
    let own = |name| uri.and_then(|_| string(fields, &[name])).map(str::to_owned);
    Entry {
        text,
        key: own("key"),
        context: own("context"),
        cues: own("cues"),
        device: own("device"),
        kind: string(fields, &KIND).map(str::to_owned),
        source: uri.map(str::to_owned).or_else(|| scalar(fields, &ID)),
        tags: tags(fields),
        created_at: date.map(str::to_owned),
        ends_at: scalar(fields, &ENDS),
        lifecycle: lifecycle(fields),
    }
}

/// Reads knowledge-graph entities and relations as sentences.
fn graph_claims(fields: &Object) -> Option<Vec<String>> {
    if let (Some(name), Some(Value::Array(notes))) = (string(fields, &["name"]), fields.get("observations")) {
        return Some(notes.iter().filter_map(Value::as_str).map(|note| format!("{name}: {note}")).collect());
    }
    let part = |name| string(fields, &[name]);
    Some(vec![format!("{} {} {}", part("from")?, part("relationType")?, part("to")?)])
}

fn lifecycle(fields: &Object) -> Lifecycle {
    match string(fields, &["status"]) {
        Some("active") => Lifecycle::Active,
        Some("superseded" | "invalidated" | "deleted" | "archived" | "expired") => Lifecycle::Retired,
        _ => Lifecycle::Unstated,
    }
}

fn tags(fields: &Object) -> Vec<String> {
    let lists = TAGS.iter().filter_map(|name| fields.get(*name)?.as_array());
    lists.flatten().filter_map(Value::as_str).map(str::to_owned).collect()
}

fn string<'a>(fields: &'a Object, names: &[&str]) -> Option<&'a str> {
    names.iter().find_map(|name| fields.get(*name)?.as_str())
}

fn scalar(fields: &Object, names: &[&str]) -> Option<String> {
    names.iter().find_map(|name| match fields.get(*name)? {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => number.as_f64().map(epoch_seconds),
        _ => None,
    })
}

fn epoch_seconds(number: f64) -> String {
    let seconds = if number.abs() > MAX_EPOCH_SECONDS { number / 1000.0 } else { number };
    seconds.to_string()
}
