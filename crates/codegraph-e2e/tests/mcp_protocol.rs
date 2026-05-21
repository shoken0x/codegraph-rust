//! MCP JSON-RPC stdio protocol tests.
//!
//! Spawn `codegraph-rust serve --path <fixture>` as a subprocess,
//! drive newline-delimited JSON-RPC over its stdin/stdout, and assert
//! on response framing + tool surface.

use serde_json::{json, Value};

mod common;
use common::{fixture_dir, init_and_index, tool_text, McpHarness};

/// All eleven MCP tools the server exposes. If this list changes the
/// installer + clients need to update in lockstep — this test pins it.
const EXPECTED_TOOLS: &[&str] = &[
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
    "codegraph_explore",
];

#[test]
fn initialize_returns_protocol_version_and_server_info() {
    let dir = fixture_dir("ts_app");
    init_and_index(dir.path());
    let mut h = McpHarness::spawn(dir.path());

    let resp = h.initialize();
    assert_eq!(resp["jsonrpc"], "2.0");
    let result = &resp["result"];
    assert!(result["protocolVersion"].is_string());
    assert!(result["capabilities"]["tools"].is_object());
    assert_eq!(result["serverInfo"]["name"], "codegraph");
    assert!(result["serverInfo"]["version"].is_string());

    h.shutdown();
}

#[test]
fn tools_list_returns_all_eleven_tools() {
    let dir = fixture_dir("ts_app");
    init_and_index(dir.path());
    let mut h = McpHarness::spawn(dir.path());
    let _ = h.initialize();

    let resp = h.request("tools/list", json!({})).unwrap();
    let tools = resp["result"]["tools"].as_array().expect("tools array");
    let names: Vec<&str> = tools
        .iter()
        .map(|t| t["name"].as_str().unwrap_or(""))
        .collect();
    for expected in EXPECTED_TOOLS {
        assert!(
            names.contains(expected),
            "missing tool `{expected}` from tools/list; got {names:?}"
        );
    }
    assert_eq!(
        names.len(),
        EXPECTED_TOOLS.len(),
        "tool count drift — update EXPECTED_TOOLS to match server"
    );

    h.shutdown();
}

#[test]
fn each_tool_returns_a_non_error_envelope() {
    let dir = fixture_dir("ts_app");
    init_and_index(dir.path());
    let mut h = McpHarness::spawn(dir.path());
    let _ = h.initialize();

    // Resolve a real node id first so id-shaped tools have something
    // valid to chase. computeTotal exists in the ts_app fixture.
    let search = h.call_tool("codegraph_search", json!({ "query": "computeTotal" }));
    let search_text = tool_text(&search);
    let id = extract_first_id_token(&search_text)
        .unwrap_or_else(|| panic!("no `id:` token in search output:\n{search_text}"));

    // Per-tool minimal valid invocations. Reasonable args per the
    // tools/list schema. Failures here mean a downstream client (e.g.
    // Cursor MCP) would see `isError: true` for that tool.
    let cases: Vec<(&str, Value)> = vec![
        ("codegraph_search", json!({ "query": "Greeter" })),
        ("codegraph_get_node", json!({ "id": id.clone() })),
        ("codegraph_callers", json!({ "id": id.clone() })),
        ("codegraph_callees", json!({ "id": id.clone() })),
        ("codegraph_impact", json!({ "id": id.clone(), "depth": 2 })),
        ("codegraph_status", json!({})),
        ("codegraph_files", json!({ "limit": 10 })),
        ("codegraph_resolve", json!({})),
        ("codegraph_languages", json!({})),
        ("codegraph_context", json!({ "task": "computeTotal" })),
        ("codegraph_explore", json!({ "query": "computeTotal" })),
    ];
    for (name, args) in cases {
        let env = h.call_tool(name, args);
        assert!(
            env.get("error").is_none(),
            "tool `{name}` returned a JSON-RPC error: {env}"
        );
        let is_err = env
            .pointer("/result/isError")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        assert!(!is_err, "tool `{name}` returned isError: true: {env}");
    }

    h.shutdown();
}

#[test]
fn notifications_initialized_elicits_no_response() {
    // v0.2.3 zod-compliance fix: a notification (no `id`) MUST NOT
    // produce a frame on stdout. We assert that by sending the
    // notification *then* a real request, and confirming the next
    // read returns the request's response (id=1), not the
    // notification's response.
    let dir = fixture_dir("ts_app");
    init_and_index(dir.path());
    let mut h = McpHarness::spawn(dir.path());

    h.notify("notifications/initialized", json!({}));

    let resp = h.request("initialize", json!({})).unwrap();
    assert_eq!(
        resp["id"], 1,
        "first response after notification should be the initialize reply, not a notification ack"
    );

    h.shutdown();
}

#[test]
fn malformed_json_on_stdin_does_not_crash_server() {
    let dir = fixture_dir("ts_app");
    init_and_index(dir.path());
    let mut h = McpHarness::spawn(dir.path());

    // Unparseable line — must be silently dropped (logged to stderr).
    h.write_raw("{not-json-at-all");
    // Real request immediately after — must still get a normal reply.
    let resp = h.request("initialize", json!({})).unwrap();
    assert!(resp["result"]["serverInfo"]["name"].is_string());

    h.shutdown();
}

#[test]
fn server_handles_multiple_sequential_requests() {
    let dir = fixture_dir("rust_app");
    init_and_index(dir.path());
    let mut h = McpHarness::spawn(dir.path());

    let _ = h.initialize();
    for _ in 0..5 {
        let env = h.call_tool("codegraph_status", json!({}));
        let text = tool_text(&env);
        assert!(text.contains("nodes:"), "status missing nodes line: {text}");
    }

    h.shutdown();
}

/// Extract the bare hex id following the first `id:` marker we find.
/// Tolerates trailing backticks / punctuation from the markdown
/// formatter (`id:abcd1234`).
fn extract_first_id_token(s: &str) -> Option<String> {
    for line in s.lines() {
        if let Some(pos) = line.find("id:") {
            let rest = &line[pos + 3..];
            let id: String = rest.chars().take_while(|c| c.is_ascii_hexdigit()).collect();
            if !id.is_empty() {
                return Some(id);
            }
        }
    }
    None
}
