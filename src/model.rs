use std::fmt::{self, Display, Formatter};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::input::Text;

/// Hexadecimal digits of a UUID that identify a memory in agent-facing output.
pub const SHORT_ID_LENGTH: usize = 8;
/// Kind of a memory that nobody has judged yet.
pub const UNCLASSIFIED: &str = "unclassified";
pub const DATE_LENGTH: usize = "2026-01-31".len();

pub type IdText = Text<36>;
pub type BodyText = Text<16_000>;
pub type QueryText = Text<4096>;
pub type KindText = Text<64>;
pub type CueText = Text<512>;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Active,
    Superseded,
    Invalidated,
}

/// Where the claim came from, for example `session://2026-01-31`.
#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub uri: Text<2048>,
}

/// A complete record, as produced by the `records` view.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Memory {
    pub id: String,
    pub text: String,
    pub kind: String,
    pub source: Source,
    /// Name of the device that it was stored from.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    /// The situation in which the memory was stored.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context: Option<String>,
    /// Words that lead to the memory although its text does not contain them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cues: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub dependencies: Vec<String>,
    #[serde(skip_serializing_if = "Map::is_empty")]
    pub metadata: Map<String, Value>,
    pub created_at: String,
    pub updated_at: String,
    pub status: Status,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub supersedes: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retired_by: Option<String>,
}

/// The fields of a record returned by searches and lists.
#[derive(Clone, Debug, Serialize)]
pub struct Brief {
    pub id: String,
    pub text: String,
    pub kind: String,
    pub date: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<Status>,
}

impl Brief {
    /// Cuts the text after `length` characters.
    pub fn new(memory: &Memory, length: usize) -> Self {
        Self {
            id: short_id(&memory.id).to_owned(),
            text: shorten(&memory.text, length),
            kind: memory.kind.clone(),
            date: memory.created_at.chars().take(DATE_LENGTH).collect(),
            device: memory.device.clone(),
            status: Some(memory.status).filter(|status| *status != Status::Active),
        }
    }

    /// Writes a line of text, with more details after the kind.
    pub fn write(&self, formatter: &mut Formatter, details: &str) -> fmt::Result {
        let Self { id, date, kind, text, device, .. } = self;
        write!(formatter, "[{id} {date} {kind}{details}{}] {text}", origin(device.as_deref()))
    }
}

impl Display for Brief {
    fn fmt(&self, formatter: &mut Formatter) -> fmt::Result {
        self.write(formatter, "")
    }
}

/// Marks where a memory comes from, after the other details in a line of text.
pub fn origin(device: Option<&str>) -> String {
    device.map(|name| format!(" @{name}")).unwrap_or_default()
}

pub fn short_id(id: &str) -> &str {
    id.get(..SHORT_ID_LENGTH).unwrap_or(id)
}

fn shorten(text: &str, length: usize) -> String {
    match text.char_indices().nth(length) {
        None => text.to_owned(),
        Some((cut, _)) => format!("{}... [cut; memory_inspect this id for all]", &text[..cut]),
    }
}
