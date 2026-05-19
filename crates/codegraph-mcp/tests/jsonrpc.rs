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
    let resp = server.handle_raw(&req.to_string()).unwrap();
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
fn malformed_json_returns_parse_error() {
    let (_d, s) = server_with_data();
    let resp_str = s.handle_raw("not json").unwrap();
    let resp: serde_json::Value = serde_json::from_str(&resp_str).unwrap();
    assert_eq!(resp["error"]["code"], -32700);
}
