mod common;

use std::io::Write;
use std::process::{Command, Stdio};

use common::{FOREIGN_QUERIES, sandbox};
use memotide::budget::TokenBudget;
use memotide::devices::Device;
use memotide::mcp::{PROTOCOL_VERSIONS, Session, respond, serve};
use memotide::recall::REPHRASE;
use serde_json::{Value, json};

fn session() -> (tempfile::TempDir, Session) {
    let sandbox = sandbox();
    (sandbox.dir, Session { db: sandbox.db, budget: TokenBudget::default(), device: None })
}

fn ask(session: &mut Session, method: &str, params: &Value) -> Value {
    let request = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
    respond(session, &request.to_string()).unwrap()
}

fn call(session: &mut Session, name: &str, arguments: &Value) -> (bool, String) {
    let reply = ask(session, "tools/call", &json!({ "name": name, "arguments": arguments }));
    let result = &reply["result"];
    (result["isError"].as_bool().unwrap(), result["content"][0]["text"].as_str().unwrap().to_owned())
}

#[test]
fn initialize_negotiates_the_protocol_version() {
    let (_dir, mut s) = session();
    for version in PROTOCOL_VERSIONS {
        let reply = ask(&mut s, "initialize", &json!({ "protocolVersion": version }));
        assert_eq!(reply["result"]["protocolVersion"], version);
    }
    let reply = ask(&mut s, "initialize", &json!({ "protocolVersion": "1999-01-01" }));
    assert_eq!(reply["result"]["protocolVersion"], PROTOCOL_VERSIONS[0]);
    assert_eq!(reply["result"]["serverInfo"]["name"], "memotide");
}

#[test]
fn tool_schemas_are_flat_and_closed() {
    let (_dir, mut s) = session();
    let reply = ask(&mut s, "tools/list", &json!({}));
    let tools = reply["result"]["tools"].as_array().unwrap();
    let names: Vec<_> = tools.iter().map(|tool| tool["name"].as_str().unwrap()).collect();
    assert_eq!(
        names,
        [
            "memory_recall",
            "memory_context",
            "memory_inspect",
            "memory_store",
            "memory_correct",
            "memory_review"
        ]
    );
    let schemas = reply.to_string();
    assert!(!schemas.contains("$ref") && !schemas.contains("null"));
    assert!(tools.iter().all(|tool| tool["inputSchema"]["additionalProperties"] == false));
}

/// Codex may only show this many characters of the instructions, and Claude Code cuts them later.
const SHOWN_FIRST: usize = 512;
const SHOWN_AT_MOST: usize = 4096;

#[test]
fn agents_learn_from_the_server_how_to_use_its_tools() {
    let (_dir, mut s) = session();
    s.device = Some(Device { id: "pc".into(), name: "x".repeat(64) });
    let reply = ask(&mut s, "initialize", &json!({}));
    let instructions = reply["result"]["instructions"].as_str().unwrap();
    assert!(instructions.chars().count() <= SHOWN_AT_MOST);
    let start: String = instructions.chars().take(SHOWN_FIRST).collect();
    for tool in ["memory_context", "memory_recall", "memory_store", "memory_correct"] {
        assert!(start.contains(tool), "{tool} is missing from {start}");
    }
    for name in ["memory_inspect", "memory_review", "`newest`", "`after`", "`around`", "`cues`"] {
        assert!(instructions.contains(name), "{name}");
    }
}

#[test]
fn a_memory_survives_the_full_tool_round_trip() {
    let (_dir, mut s) = session();
    let source = json!({ "uri": "test://rpc" });
    let (_, stored) = call(&mut s, "memory_store", &json!({ "text": "zebra rule", "source": source }));
    let id = serde_json::from_str::<Value>(&stored).unwrap()["id"].clone();
    let (_, hits) = call(&mut s, "memory_recall", &json!({ "query": "zebra" }));
    assert!(hits.starts_with(&format!("[{} ", id.as_str().unwrap())) && hits.ends_with("zebra rule\n"));
    let (_, around) = call(&mut s, "memory_inspect", &json!({ "id": id, "around": 1 }));
    assert!(around.starts_with(&format!("[{} ", id.as_str().unwrap())) && around.ends_with("zebra rule\n"));
    let change = json!({ "id": id, "text": "zebra law", "reason": "renamed", "source": source });
    assert!(!call(&mut s, "memory_correct", &change).0);
    let (_, packet) = call(&mut s, "memory_context", &json!({ "query": "zebra" }));
    assert!(packet.contains("zebra law") && !packet.contains("zebra rule"));
    assert!(call(&mut s, "memory_inspect", &json!({ "id": id })).1.contains("superseded"));
}

#[test]
fn bad_input_is_reported_without_ending_the_session() {
    let (_dir, mut s) = session();
    let source = json!({ "uri": "test://rpc" });
    for arguments in [
        json!({ "source": source }),
        json!({ "text": "  ", "source": source }),
        json!({ "text": "x", "source": source, "extra": 1 }),
    ] {
        assert!(call(&mut s, "memory_store", &arguments).0);
    }
    assert!(call(&mut s, "memory_recall", &json!({ "query": "x", "limit": 0 })).0);
    assert!(ask(&mut s, "tools/call", &json!({ "name": "nope" }))["error"].is_object());
    assert!(ask(&mut s, "foo/bar", &json!({}))["error"].is_object());
    assert!(respond(&mut s, "{broken").unwrap()["error"].is_object());
    assert!(respond(&mut s, "[1]").unwrap()["error"].is_object());
}

#[test]
fn notifications_get_no_answer() {
    let (_dir, mut s) = session();
    let input = "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n\n";
    let mut output = Vec::new();
    serve(&mut s, input.as_bytes(), &mut output).unwrap();
    assert_eq!(output, b"");
}

#[test]
fn the_binary_serves_stdio_and_shares_its_store_with_the_cli() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("memory.sqlite");
    let command = || {
        let mut command = Command::new(env!("CARGO_BIN_EXE_memotide"));
        command.arg("--db").arg(&path);
        command
    };
    let mut server = command().arg("mcp").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let arguments = json!({ "text": "shared zebra", "source": { "uri": "test://bin" } });
    let params = json!({ "name": "memory_store", "arguments": arguments });
    let request = json!({ "jsonrpc": "2.0", "id": 7, "method": "tools/call", "params": params });
    writeln!(server.stdin.take().unwrap(), "{request}").unwrap();
    let reply = server.wait_with_output().unwrap();
    assert_eq!(serde_json::from_slice::<Value>(&reply.stdout).unwrap()["id"], 7);
    let found =
        command().args(["recall", "--query", "zebra"]).env("MEMOTIDE_MAX_TOKENS", "300").output().unwrap();
    let hits: Value = serde_json::from_slice(&found.stdout).unwrap();
    assert_eq!(hits[0]["memory"]["text"], "shared zebra");
    let refused =
        command().args(["recall", "--query", "zebra"]).env("MEMOTIDE_MAX_TOKENS", "1").output().unwrap();
    assert!(!refused.status.success());
}

#[test]
fn omitted_results_are_mentioned_separately() {
    let (_dir, mut s) = session();
    s.budget = "300".parse().unwrap();
    for index in 0..10 {
        let text = format!("tidal gauge reading {index} was taken near the old stone pier at dawn");
        call(&mut s, "memory_store", &json!({ "text": text, "source": { "uri": "test://rpc" } }));
    }
    let params = json!({ "name": "memory_recall", "arguments": { "query": "tidal gauge" } });
    let reply = ask(&mut s, "tools/call", &params);
    let blocks = reply["result"]["content"].as_array().unwrap();
    assert_eq!(blocks.len(), 2);
    assert!(blocks[0]["text"].as_str().unwrap().lines().all(|line| line.starts_with('[')));
}

#[test]
fn a_query_in_unfamiliar_words_is_answered_with_advice() {
    let (_dir, mut s) = session();
    let source = json!({ "uri": "test://rpc" });
    call(&mut s, "memory_store", &json!({ "text": "the harbor lighthouse lamp is green", "source": source }));
    let mut notes = |query: &str| {
        let params = json!({ "name": "memory_recall", "arguments": { "query": query } });
        let reply = ask(&mut s, "tools/call", &params);
        reply["result"]["content"].as_array().unwrap()[1..].to_vec()
    };
    assert_eq!(notes("harbor lighthouse color").len(), 0);
    for query in FOREIGN_QUERIES {
        let advice = notes(query);
        assert_eq!(advice.len(), 1, "{query}");
        assert_eq!(advice[0]["text"], REPHRASE);
    }
}

#[test]
fn descriptions_name_the_language_to_write_in() {
    let (_dir, mut s) = session();
    let reply = ask(&mut s, "tools/list", &json!({}));
    let tools = reply["result"]["tools"].as_array().unwrap();
    for (name, field) in [("memory_recall", "query"), ("memory_context", "query"), ("memory_store", "text")] {
        let tool = tools.iter().find(|tool| tool["name"] == name).unwrap();
        let description = tool["inputSchema"]["properties"][field]["description"].as_str().unwrap();
        assert!(description.contains("English by default"), "{name}: {description}");
    }
}

#[test]
fn without_a_path_every_working_directory_shares_one_database() {
    let home = tempfile::tempdir().unwrap();
    let export = home.path().join("export.json");
    std::fs::write(&export, r#"[{"text":"shared zebra"}]"#).unwrap();
    let run = |folder: &str, arguments: &[&str]| {
        let folder = home.path().join(folder);
        std::fs::create_dir_all(&folder).unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_memotide"));
        command.args(arguments).current_dir(folder).env_remove("MEMOTIDE_DB");
        command.env("HOME", home.path()).env("XDG_DATA_HOME", home.path().join("data"));
        String::from_utf8(command.output().unwrap().stdout).unwrap()
    };
    // The Windows data directory cannot be redirected, so a test must not write there.
    if cfg!(unix) {
        run("first", &["import", export.to_str().unwrap()]);
        assert!(run("second", &["recall", "--query", "zebra"]).contains("shared zebra"));
    }
}
