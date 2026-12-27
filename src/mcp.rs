//! JSON-RPC and the tools it offers, served over stdio.

use std::io::{BufRead, Write};

use rusqlite::Connection;
use schemars::JsonSchema;
use schemars::generate::SchemaSettings;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::budget::TokenBudget;
use crate::context::{ContextArgs, Packet, context};
use crate::devices::Device;
use crate::error::Result;
use crate::recall::{InspectArgs, Inspection, RecallArgs, Recalled, inspect, recall};
use crate::review::{Review, ReviewArgs, review};
use crate::write::{CorrectArgs, Receipt, StoreArgs, correct, store};

pub const PROTOCOL_VERSIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
/// How to use the tools. It comes from the server, so that agents always have the guide of the
/// version they are connected to. The most important part has to be in the first 512 characters.
const GUIDE: &str = include_str!("guide.md");

const PARSE_ERROR: i32 = -32700;
const INVALID_REQUEST: i32 = -32600;
const METHOD_NOT_FOUND: i32 = -32601;
const INVALID_PARAMS: i32 = -32602;

/// What a connection serves and how much it may return per call.
pub struct Session {
    pub db: Connection,
    pub budget: TokenBudget,
    /// Where new memories come from, if known.
    pub device: Option<Device>,
}

impl Session {
    fn device_id(&self) -> Option<String> {
        self.device.as_ref().map(|device| device.id.clone())
    }

    fn instructions(&self) -> String {
        let Some(Device { name, .. }) = &self.device else { return GUIDE.to_owned() };
        format!(
            "{GUIDE}\nThis session runs on the device \"{name}\". An @ in a result is followed by \
the device that the memory was stored from, which does not limit it to that device. If something \
holds for one device only, name the device in the text."
        )
    }
}

/// A tool's JSON result and an optional remark about it.
type Answer = (String, Option<String>);
type RpcResult = std::result::Result<Value, (i32, String)>;

#[derive(Clone, Copy)]
enum Effect {
    Read,
    Write,
    Retire,
}

/// Everything that defines one tool; its schema is derived from the argument type.
trait Tool: DeserializeOwned + JsonSchema {
    const NAME: &'static str;
    const DESCRIPTION: &'static str;
    const EFFECT: Effect;
    type Output: Serialize;

    fn run(&self, session: &mut Session) -> Result<Self::Output>;

    /// JSON unless a tool returns many records, whose repeated field names would cost more
    /// tokens than their content.
    fn render(output: &Self::Output) -> serde_json::Result<String> {
        serde_json::to_string(output)
    }

    fn note(_output: &Self::Output) -> Option<String> {
        None
    }
}

impl Tool for RecallArgs {
    const NAME: &'static str = "memory_recall";
    const DESCRIPTION: &'static str =
        "Search memories by keyword, best first, as lines of [id date kind score] text.";
    const EFFECT: Effect = Effect::Read;
    type Output = Recalled;

    fn run(&self, session: &mut Session) -> Result<Self::Output> {
        recall(&mut session.db, self, session.budget)
    }

    fn render(output: &Self::Output) -> serde_json::Result<String> {
        Ok(output.hits.to_string())
    }

    fn note(output: &Self::Output) -> Option<String> {
        output.note()
    }
}

impl Tool for ContextArgs {
    const NAME: &'static str = "memory_context";
    const DESCRIPTION: &'static str = "Compile the best memories for a query, or the core profile without one, into plain text under a token budget. Flags contradictions.";
    const EFFECT: Effect = Effect::Read;
    type Output = Packet;

    fn run(&self, session: &mut Session) -> Result<Self::Output> {
        context(&mut session.db, self, session.budget)
    }
}

impl Tool for InspectArgs {
    const NAME: &'static str = "memory_inspect";
    const DESCRIPTION: &'static str = "Read one memory in full with its source and history, see what was stored around it, or list the latest.";
    const EFFECT: Effect = Effect::Read;
    type Output = Inspection;

    fn run(&self, session: &mut Session) -> Result<Self::Output> {
        inspect(&mut session.db, self, session.budget)
    }

    fn render(output: &Self::Output) -> serde_json::Result<String> {
        match output {
            Inspection::Around(memories) => Ok(memories.to_string()),
            _ => serde_json::to_string(output),
        }
    }

    fn note(output: &Self::Output) -> Option<String> {
        match output {
            Inspection::One(_) => None,
            Inspection::Around(memories) | Inspection::Latest(memories) => memories.note(),
        }
    }
}

impl Tool for StoreArgs {
    const NAME: &'static str = "memory_store";
    const DESCRIPTION: &'static str = "Save one memory. If the reply lists similar memories that are now wrong, fix them with memory_correct.";
    const EFFECT: Effect = Effect::Write;
    type Output = Receipt;

    fn run(&self, session: &mut Session) -> Result<Self::Output> {
        let device = session.device_id();
        store(&mut session.db, self, device.as_deref())
    }
}

impl Tool for CorrectArgs {
    const NAME: &'static str = "memory_correct";
    const DESCRIPTION: &'static str = "Replace an outdated memory. The old version stays as history and memories derived from it are retired.";
    const EFFECT: Effect = Effect::Retire;
    type Output = Receipt;

    fn run(&self, session: &mut Session) -> Result<Self::Output> {
        let device = session.device_id();
        correct(&mut session.db, self, device.as_deref())
    }
}

impl Tool for ReviewArgs {
    const NAME: &'static str = "memory_review";
    const DESCRIPTION: &'static str = "Complete memories that have no kind or no cues yet, when work is done. Send both for each id and get the next batch; merge repeats with memory_store and replaces. A few batches per session are enough.";
    const EFFECT: Effect = Effect::Write;
    type Output = Review;

    fn run(&self, session: &mut Session) -> Result<Self::Output> {
        review(&mut session.db, self, session.budget)
    }

    fn render(output: &Self::Output) -> serde_json::Result<String> {
        Ok(output.to_string())
    }
}

struct Entry {
    name: &'static str,
    describe: fn() -> Value,
    call: fn(&mut Session, Value) -> std::result::Result<Answer, String>,
}

const fn entry<T: Tool>() -> Entry {
    Entry { name: T::NAME, describe: describe::<T>, call: call::<T> }
}

const TOOLS: [Entry; 6] = [
    entry::<RecallArgs>(),
    entry::<ContextArgs>(),
    entry::<InspectArgs>(),
    entry::<StoreArgs>(),
    entry::<CorrectArgs>(),
    entry::<ReviewArgs>(),
];

fn describe<T: Tool>() -> Value {
    json!({
        "name": T::NAME,
        "description": T::DESCRIPTION,
        "inputSchema": input_schema::<T>(),
        "annotations": {
            "readOnlyHint": matches!(T::EFFECT, Effect::Read),
            "destructiveHint": matches!(T::EFFECT, Effect::Retire),
            "openWorldHint": false,
        },
    })
}

fn call<T: Tool>(session: &mut Session, arguments: Value) -> std::result::Result<Answer, String> {
    let args: T = serde_json::from_value(arguments)
        .map_err(|error| format!("Invalid arguments for {}: {error}", T::NAME))?;
    let output = args.run(session).map_err(|error| error.to_string())?;
    let text = T::render(&output).map_err(|error| error.to_string())?;
    Ok((text, T::note(&output)))
}

/// Inlines definitions and drops what an agent does not need to fill in the arguments. Text
/// limits are still enforced, and a violation is explained in the error.
fn input_schema<T: Tool>() -> Value {
    let settings = SchemaSettings::draft2020_12().with(|settings| {
        settings.inline_subschemas = true;
        settings.meta_schema = None;
    });
    let mut schema = settings.into_generator().into_root_schema_for::<T>().to_value();
    simplify(&mut schema);
    schema
}

fn simplify(schema: &mut Value) {
    if let Value::Array(items) = schema {
        items.iter_mut().for_each(simplify);
        return;
    }
    let Value::Object(fields) = schema else { return };
    fields.remove("title");
    fields.retain(|name, value| match name.as_str() {
        "minLength" | "maxLength" => false,
        "default" => value.is_number(),
        _ => true,
    });
    if let Some(Value::Array(types)) = fields.get("type") {
        let concrete = types.iter().find(|name| *name != "null").cloned();
        fields.insert("type".into(), concrete.unwrap_or(Value::Null));
    }
    fields.values_mut().for_each(simplify);
}

pub fn serve(session: &mut Session, input: impl BufRead, mut output: impl Write) -> Result<()> {
    for line in input.lines() {
        let Some(reply) = respond(session, &line?) else { continue };
        writeln!(output, "{reply}")?;
        output.flush()?;
    }
    Ok(())
}

/// Answers one message; notifications and blank lines get no answer.
pub fn respond(session: &mut Session, line: &str) -> Option<Value> {
    if line.trim().is_empty() {
        return None;
    }
    let Ok(mut request) = serde_json::from_str::<Value>(line) else {
        return Some(envelope(&Value::Null, Err((PARSE_ERROR, "Parse error".into()))));
    };
    let Some(method) = request["method"].as_str().map(str::to_owned) else {
        return Some(envelope(&request["id"], Err((INVALID_REQUEST, "Invalid request".into()))));
    };
    let id = request.get("id")?.clone();
    let params = request["params"].take();
    Some(envelope(&id, dispatch(session, &method, params)))
}

fn envelope(id: &Value, result: RpcResult) -> Value {
    match result {
        Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
        Err((code, message)) => {
            json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
        }
    }
}

fn dispatch(session: &mut Session, method: &str, params: Value) -> RpcResult {
    match method {
        "initialize" => Ok(initialize(session, &params)),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": TOOLS.map(|tool| (tool.describe)()) })),
        "tools/call" => call_tool(session, params),
        _ => Err((METHOD_NOT_FOUND, "Method not found".into())),
    }
}

fn initialize(session: &Session, params: &Value) -> Value {
    let requested = params["protocolVersion"].as_str();
    let supported = PROTOCOL_VERSIONS.into_iter().find(|version| Some(*version) == requested);
    json!({
        "protocolVersion": supported.unwrap_or(PROTOCOL_VERSIONS[0]),
        "capabilities": { "tools": {} },
        "serverInfo": { "name": env!("CARGO_PKG_NAME"), "version": env!("CARGO_PKG_VERSION") },
        "instructions": session.instructions(),
    })
}

fn call_tool(session: &mut Session, mut params: Value) -> RpcResult {
    let name = params["name"].as_str().unwrap_or_default();
    let Some(tool) = TOOLS.iter().find(|tool| tool.name == name) else {
        return Err((INVALID_PARAMS, format!("Tool {name} not found")));
    };
    let arguments = match params["arguments"].take() {
        Value::Null => json!({}),
        arguments => arguments,
    };
    let result = (tool.call)(session, arguments);
    let is_error = result.is_err();
    let (text, note) = result.unwrap_or_else(|message| (message, None));
    let blocks = [text].into_iter().chain(note).map(|text| json!({ "type": "text", "text": text }));
    Ok(json!({ "content": blocks.collect::<Vec<_>>(), "isError": is_error }))
}
