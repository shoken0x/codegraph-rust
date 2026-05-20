//! MCP JSON-RPC contract tests.
//!
//! The server accepts JSON-RPC 2.0 requests, dispatches to tool handlers,
//! and returns a string response. Tools mirror the TS MCP server.

use codegraph_core::{Language, Node, NodeKind};
use codegraph_db::Database;
use codegraph_mcp::McpServer;
use serde_json::json;
use tempfile::TempDir;

fn server_with_data() -> (TempDir, McpServer) {
    let dir = TempDir::new().unwrap();
    let db_path = dir.path().join("g.db");
    {
        let db = Database::open(&db_path).unwrap();
        let n = Node::new(
            "abc".into(),
            NodeKind::Function,
            "calculateTotal".into(),
            "src/a.ts::calculateTotal".into(),
            "src/a.ts".into(),
            Language::Typescript,
            5,
            10,
            0,
            1,
            1,
        );
        db.upsert_node(&n).unwrap();
    }
    (dir, McpServer::open(db_path).unwrap())
}

fn rpc(server: &McpServer, method: &str, params: serde_json::Value) -> serde_json::Value {
    let req = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": method,
        "params": params,
    });
    let resp = server
        .handle_raw(&req.to_string())
        .unwrap()
        .expect("request with id must produce a response");
    serde_json::from_str(&resp).unwrap()
}

#[test]
fn initialize_returns_server_info_and_instructions() {
    let (_d, s) = server_with_data();
    let resp = rpc(&s, "initialize", json!({}));
    assert_eq!(resp["jsonrpc"], "2.0");
    assert_eq!(resp["id"], 1);
    let result = &resp["result"];
    assert!(result["serverInfo"]["name"].is_string());
    assert!(
        result["instructions"]
            .as_str()
            .unwrap()
            .contains("codegraph"),
        "instructions should mention codegraph"
    );
}

#[test]
fn tools_list_returns_codegraph_tools() {
    let (_d, s) = server_with_data();
    let resp = rpc(&s, "tools/list", json!({}));
    let tools = resp["result"]["tools"].as_array().expect("tools array");
    let names: Vec<&str> = tools.iter().filter_map(|t| t["name"].as_str()).collect();
    for required in [
        "codegraph_search",
        "codegraph_get_node",
        "codegraph_callers",
        "codegraph_callees",
        "codegraph_impact",
        "codegraph_status",
        "codegraph_files",
        "codegraph_resolve",
        "codegraph_languages",
        "codegraph_context",
    ] {
        assert!(
            names.contains(&required),
            "missing {required}; got {names:?}"
        );
    }
}

#[test]
fn tools_call_codegraph_search_returns_matches() {
    let (_d, s) = server_with_data();
    let resp = rpc(
        &s,
        "tools/call",
        json!({ "name": "codegraph_search", "arguments": { "query": "calculateTotal" } }),
    );
    let content = &resp["result"]["content"];
    assert!(content.is_array());
    let text = content[0]["text"].as_str().unwrap();
    assert!(
        text.contains("calculateTotal"),
        "search result missing name: {text}"
    );
}

#[test]
fn tools_call_get_node_returns_node_payload() {
    let (_d, s) = server_with_data();
    let resp = rpc(
        &s,
        "tools/call",
        json!({ "name": "codegraph_get_node", "arguments": { "id": "abc" } }),
    );
    let text = resp["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("calculateTotal"));
}

#[test]
fn tools_call_status_returns_counts() {
    let (_d, s) = server_with_data();
    let resp = rpc(
        &s,
        "tools/call",
        json!({ "name": "codegraph_status", "arguments": {} }),
    );
    let text = resp["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("nodes:"), "missing nodes count: {text}");
    assert!(text.contains("edges:"));
}

#[test]
fn tools_call_languages_reports_extension_breakdown() {
    let (_d, s) = server_with_data();
    let resp = rpc(
        &s,
        "tools/call",
        json!({ "name": "codegraph_languages", "arguments": {} }),
    );
    let text = resp["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("ts"), "expected ts extension count: {text}");
}

#[test]
fn tools_call_resolve_returns_edge_summary() {
    let (_d, s) = server_with_data();
    let resp = rpc(
        &s,
        "tools/call",
        json!({ "name": "codegraph_resolve", "arguments": {} }),
    );
    let text = resp["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("imports:"), "missing imports line: {text}");
}

#[test]
fn tools_call_files_lists_indexed_paths() {
    let (_d, s) = server_with_data();
    let resp = rpc(
        &s,
        "tools/call",
        json!({ "name": "codegraph_files", "arguments": {} }),
    );
    let text = resp["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("src/a.ts"), "want file path: {text}");
}

#[test]
fn unknown_method_returns_jsonrpc_error() {
    let (_d, s) = server_with_data();
    let resp = rpc(&s, "no_such_method", json!({}));
    assert!(resp["error"].is_object(), "want error object: {resp}");
    assert_eq!(resp["error"]["code"], -32601);
}

#[test]
fn malformed_json_yields_no_response() {
    // Updated for zod compliance with MCP reference clients (Claude
    // Desktop / Cursor). Returning `{"id": null, "error": ...}` poisoned
    // the channel because the client schema requires id to be string|
    // number. v0.2.3 swallows unparseable frames silently (with a stderr
    // log) instead.
    let (_d, s) = server_with_data();
    let resp = s.handle_raw("not json").unwrap();
    assert!(resp.is_none(), "parse error must not write to stdout");
}

#[test]
fn notifications_get_no_response() {
    // JSON-RPC 2.0 notifications have no `id`. The server MUST NOT reply
    // even if the method doesn't exist. Regression for the zod-validator
    // crash that happened when Claude Desktop sent
    // `notifications/initialized` post-handshake.
    let (_d, s) = server_with_data();
    let notif = json!({
        "jsonrpc": "2.0",
        "method": "notifications/initialized",
        "params": {},
    });
    let resp = s.handle_raw(&notif.to_string()).unwrap();
    assert!(resp.is_none(), "notifications must not produce a response");
}

#[test]
fn search_output_includes_node_id_for_chaining() {
    // Regression for v0.2.4 bug #2: search output dropped node ids, so
    // Claude had nothing to feed into _get_node / _callers / _callees /
    // _impact. Every traversal asks "from which id?" — the id must be
    // discoverable from search.
    let (_d, s) = server_with_data();
    let resp = rpc(
        &s,
        "tools/call",
        json!({ "name": "codegraph_search", "arguments": { "query": "calculateTotal" } }),
    );
    let text = resp["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("id:abc"), "search must echo node id: {text}");
}

#[test]
fn callers_for_missing_node_says_not_found_not_empty_string() {
    // v0.2.3 returned an empty string for both "no callers" and
    // "node doesn't exist" — silently looked like a successful zero
    // result. v0.2.4 disambiguates.
    let (_d, s) = server_with_data();
    let resp = rpc(
        &s,
        "tools/call",
        json!({ "name": "codegraph_callers", "arguments": { "id": "nope" } }),
    );
    let text = resp["result"]["content"][0]["text"].as_str().unwrap();
    assert!(
        text.contains("node not found"),
        "want explicit not-found message: {text}"
    );
}

#[test]
fn callees_for_existing_but_isolated_node_says_no_callees() {
    let (_d, s) = server_with_data();
    let resp = rpc(
        &s,
        "tools/call",
        json!({ "name": "codegraph_callees", "arguments": { "id": "abc" } }),
    );
    let text = resp["result"]["content"][0]["text"].as_str().unwrap();
    assert!(
        text.contains("no callees"),
        "want explicit empty-edge marker, got: {text}"
    );
}

#[test]
fn files_lang_filter_returns_only_matching_extensions() {
    // Regression for v0.2.4 bug #7. lang filter should narrow result.
    let (_d, s) = server_with_data();
    let resp = rpc(
        &s,
        "tools/call",
        json!({ "name": "codegraph_files", "arguments": { "lang": "ts" } }),
    );
    let text = resp["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("src/a.ts"), "want ts file present: {text}");
    let resp_rs = rpc(
        &s,
        "tools/call",
        json!({ "name": "codegraph_files", "arguments": { "lang": "rs" } }),
    );
    let text_rs = resp_rs["result"]["content"][0]["text"].as_str().unwrap();
    assert!(
        !text_rs.contains("src/a.ts"),
        "lang:rs must exclude ts file: {text_rs}"
    );
}

#[test]
fn resolve_summary_lists_skipped_frameworks() {
    // Regression for v0.2.4 bug #6. Previous output silently dropped
    // every framework that failed detection — users couldn't tell
    // whether a framework was supported but not in this codebase, or
    // not supported at all.
    let (_d, s) = server_with_data();
    let resp = rpc(
        &s,
        "tools/call",
        json!({ "name": "codegraph_resolve", "arguments": {} }),
    );
    let text = resp["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("frameworks:"), "want summary line: {text}");
    assert!(
        text.contains("skipped"),
        "want skipped list when no framework matches synthetic 1-node fixture: {text}"
    );
}

#[test]
fn context_tokenises_natural_language_task() {
    // Regression for v0.2.4 bug #5: feeding the whole task phrase
    // into FTS5 returned `_No matching nodes._` even when an
    // identifier inside the phrase was indexed. tokenize_task() now
    // OR-joins identifier-like tokens so any keyword can match.
    let (_d, s) = server_with_data();
    let resp = rpc(
        &s,
        "tools/call",
        json!({
            "name": "codegraph_context",
            "arguments": { "task": "what does calculateTotal do in this codebase" },
        }),
    );
    let text = resp["result"]["content"][0]["text"].as_str().unwrap();
    assert!(
        text.contains("calculateTotal"),
        "context must match identifier hidden inside natural-language task: {text}"
    );
}

#[test]
fn null_id_treated_as_notification() {
    // Some clients send `"id": null` instead of omitting the field. By
    // spec that's a notification too; respond with nothing.
    let (_d, s) = server_with_data();
    let notif = json!({
        "jsonrpc": "2.0",
        "id": null,
        "method": "tools/list",
    });
    let resp = s.handle_raw(&notif.to_string()).unwrap();
    assert!(resp.is_none(), "null-id frame must not produce a response");
}
