mod common;

use common::sandbox;
use memotide::budget::TokenBudget;
use memotide::mcp::{PROTOCOL_VERSIONS, Session, respond, serve};
use serde_json::{Value, json};

fn session() -> (tempfile::TempDir, Session) {
    let sandbox = sandbox();
    (sandbox.dir, Session { db: sandbox.db, budget: TokenBudget::default() })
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

#[test]
fn a_memory_survives_the_full_tool_round_trip() {
    let (_dir, mut s) = session();
    let source = json!({ "uri": "test://rpc" });
    let (_, stored) = call(&mut s, "memory_store", &json!({ "text": "zebra rule", "source": source }));
    let id = serde_json::from_str::<Value>(&stored).unwrap()["id"].clone();
    let (_, hits) = call(&mut s, "memory_recall", &json!({ "query": "zebra" }));
    assert!(hits.starts_with(&format!("[{} ", id.as_str().unwrap())) && hits.ends_with("zebra rule\n"));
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
