//! MCP JSON-RPC contract tests.
//!
//! The server accepts JSON-RPC 2.0 requests, dispatches to tool handlers,
//! and returns a string response. Tools mirror the TS MCP server.

use codegraph_core::{Edge, EdgeKind, Language, Node, NodeKind};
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
    let mut frames = server.handle_raw(&req.to_string()).unwrap();
    let resp = frames
        .pop()
        .expect("request with id must produce a response");
    serde_json::from_str(&resp).unwrap()
}

/// Drive an `initialize` handshake declaring listChanged support, then
/// return the server primed in dynamic mode. Used by v0.6.0 tier tests.
fn init_dynamic(server: &McpServer) {
    let req = json!({
        "jsonrpc": "2.0",
        "id": 0,
        "method": "initialize",
        "params": { "capabilities": { "tools": { "listChanged": true } } },
    });
    let _ = server.handle_raw(&req.to_string()).unwrap();
}

/// Initialize without any listChanged capability (the "Cursor / Codex /
/// opencode" path). Server falls back to static all-11 registration.
fn init_static(server: &McpServer) {
    let req = json!({
        "jsonrpc": "2.0",
        "id": 0,
        "method": "initialize",
        "params": {},
    });
    let _ = server.handle_raw(&req.to_string()).unwrap();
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
        "codegraph_explore",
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
    assert!(resp.is_empty(), "parse error must not write to stdout");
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
    assert!(resp.is_empty(), "notifications must not produce a response");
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
fn search_truncation_marker_appears_when_more_results_available() {
    // v0.2.5 R2: callers couldn't tell whether `limit=N` capped output.
    // Now we show a "more available" line when the underlying query
    // returned more rows than the limit asked for.
    let dir = TempDir::new().unwrap();
    let db_path = dir.path().join("g.db");
    {
        let db = Database::open(&db_path).unwrap();
        for i in 0..5 {
            let n = Node::new(
                format!("id-{i}"),
                NodeKind::Function,
                format!("calc_{i}"),
                format!("a.ts::calc_{i}"),
                "a.ts".into(),
                Language::Typescript,
                10 + i as u32,
                20,
                0,
                1,
                1,
            );
            db.upsert_node(&n).unwrap();
        }
    }
    let s = McpServer::open(&db_path).unwrap();
    let resp = rpc(
        &s,
        "tools/call",
        json!({ "name": "codegraph_search", "arguments": { "query": "calc", "limit": 2 } }),
    );
    let text = resp["result"]["content"][0]["text"].as_str().unwrap();
    assert!(
        text.contains("more available"),
        "want truncation marker when results exceed limit: {text}"
    );
}

#[test]
fn get_node_accepts_id_prefix() {
    // v0.2.5 R3: chained tools always pass the full id, but humans
    // typing into the chat use the short prefix shown in search
    // output. A >=4-char prefix is enough to resolve uniquely.
    let dir = TempDir::new().unwrap();
    let db_path = dir.path().join("g.db");
    {
        let db = Database::open(&db_path).unwrap();
        let n = Node::new(
            "abcdef1234567890".into(),
            NodeKind::Function,
            "calculateTotal".into(),
            "a.ts::calculateTotal".into(),
            "a.ts".into(),
            Language::Typescript,
            5,
            10,
            0,
            1,
            1,
        );
        db.upsert_node(&n).unwrap();
    }
    let s = McpServer::open(&db_path).unwrap();
    // Full id still works (exact path).
    let resp_full = rpc(
        &s,
        "tools/call",
        json!({ "name": "codegraph_get_node", "arguments": { "id": "abcdef1234567890" } }),
    );
    let text_full = resp_full["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text_full.contains("calculateTotal"));
    // 8-char prefix uniquely resolves.
    let resp_short = rpc(
        &s,
        "tools/call",
        json!({ "name": "codegraph_get_node", "arguments": { "id": "abcdef12" } }),
    );
    let text_short = resp_short["result"]["content"][0]["text"].as_str().unwrap();
    assert!(
        text_short.contains("calculateTotal"),
        "8-char prefix should resolve: {text_short}"
    );
    // 3-char prefix is below the safety threshold → not found.
    let resp_too_short = rpc(
        &s,
        "tools/call",
        json!({ "name": "codegraph_get_node", "arguments": { "id": "abc" } }),
    );
    let text_too_short = resp_too_short["result"]["content"][0]["text"]
        .as_str()
        .unwrap();
    assert!(
        text_too_short.contains("not found"),
        "3-char prefix must stay 'not found': {text_too_short}"
    );
}

#[test]
fn context_tokeniser_drops_plain_words_when_identifier_present() {
    // v0.2.5 R1: "refactor handle_raw in mcp library" used to OR-join
    // every word, so the noise word `library` outranked the actual
    // `handle_raw` hit on a polyglot repo. Now: if any identifier-
    // like token is found (snake_case, camelCase, ALL-CAPS, etc.),
    // ONLY those identifiers go into the FTS query.
    let dir = TempDir::new().unwrap();
    let db_path = dir.path().join("g.db");
    {
        let db = Database::open(&db_path).unwrap();
        // The `library` decoy node should NOT come back when the
        // task also mentions `handle_raw`.
        let target = Node::new(
            "id-target".into(),
            NodeKind::Method,
            "handle_raw".into(),
            "lib.rs::McpServer.handle_raw".into(),
            "lib.rs".into(),
            Language::Rust,
            40,
            56,
            4,
            5,
            1,
        );
        db.upsert_node(&target).unwrap();
        let decoy = Node::new(
            "id-decoy".into(),
            NodeKind::Function,
            "library".into(),
            "lib.rs::library".into(),
            "lib.rs".into(),
            Language::Rust,
            100,
            200,
            0,
            1,
            1,
        );
        db.upsert_node(&decoy).unwrap();
    }
    let s = McpServer::open(&db_path).unwrap();
    let resp = rpc(
        &s,
        "tools/call",
        json!({
            "name": "codegraph_context",
            "arguments": { "task": "refactor handle_raw in mcp library" },
        }),
    );
    let text = resp["result"]["content"][0]["text"].as_str().unwrap();
    assert!(
        text.contains("handle_raw"),
        "must keep identifier hit: {text}"
    );
    assert!(
        !text.contains("**library**"),
        "must drop plain word decoy when identifier present: {text}"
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

// ----- codegraph_explore -------------------------------------------------

fn mk_fn_node(id: &str, name: &str, file: &str, line: u32) -> Node {
    Node::new(
        id.into(),
        NodeKind::Function,
        name.into(),
        format!("{file}::{name}"),
        file.into(),
        Language::Typescript,
        line,
        line + 5,
        0,
        1,
        1,
    )
}

fn mk_edge(src: &str, tgt: &str, kind: EdgeKind) -> Edge {
    Edge {
        source: src.into(),
        target: tgt.into(),
        kind,
        metadata: None,
        line: None,
        column: None,
        provenance: None,
    }
}

/// Build a richly-connected fixture: `center` is called by `up`, calls
/// `down`, imports `lib`, extends `base`, implements `iface`. Plus a
/// `grand` that calls `up` (for depth=2 reachability).
fn explore_fixture() -> (TempDir, McpServer) {
    let dir = TempDir::new().unwrap();
    let db_path = dir.path().join("g.db");
    {
        let db = Database::open(&db_path).unwrap();
        for (id, name, file, line) in [
            ("center", "centerFn", "src/c.ts", 10),
            ("up", "upFn", "src/c.ts", 20),
            ("down", "downFn", "src/c.ts", 30),
            ("lib", "libFn", "src/lib.ts", 5),
            ("base", "BaseClass", "src/base.ts", 1),
            ("iface", "IFace", "src/iface.ts", 1),
            ("grand", "grandFn", "src/c.ts", 40),
        ] {
            db.upsert_node(&mk_fn_node(id, name, file, line)).unwrap();
        }
        db.upsert_edge(&mk_edge("up", "center", EdgeKind::Calls))
            .unwrap();
        db.upsert_edge(&mk_edge("center", "down", EdgeKind::Calls))
            .unwrap();
        db.upsert_edge(&mk_edge("center", "lib", EdgeKind::Imports))
            .unwrap();
        db.upsert_edge(&mk_edge("center", "base", EdgeKind::Extends))
            .unwrap();
        db.upsert_edge(&mk_edge("center", "iface", EdgeKind::Implements))
            .unwrap();
        db.upsert_edge(&mk_edge("grand", "up", EdgeKind::Calls))
            .unwrap();
    }
    (dir, McpServer::open(db_path).unwrap())
}

#[test]
fn explore_by_id_returns_node_block_with_neighbour_sections() {
    let (_d, s) = explore_fixture();
    let resp = rpc(
        &s,
        "tools/call",
        json!({ "name": "codegraph_explore", "arguments": { "id": "center" } }),
    );
    let text = resp["result"]["content"][0]["text"].as_str().unwrap();
    assert!(
        text.contains("# Explore: centerFn"),
        "want header for starting node: {text}"
    );
    assert!(
        text.contains("src/c.ts:10"),
        "want file:line header: {text}"
    );
    for section in [
        "## Callers (1)",
        "## Callees (1)",
        "## Imports (1)",
        "## Extends (1)",
        "## Implements (1)",
    ] {
        assert!(
            text.contains(section),
            "want section `{section}` in output: {text}"
        );
    }
    // Each neighbour line must echo the chain-able id.
    for id_marker in ["id:up", "id:down", "id:lib", "id:base", "id:iface"] {
        assert!(
            text.contains(id_marker),
            "want `{id_marker}` for chaining: {text}"
        );
    }
}

#[test]
fn explore_by_query_resolves_to_top_hit() {
    let (_d, s) = explore_fixture();
    let resp = rpc(
        &s,
        "tools/call",
        json!({ "name": "codegraph_explore", "arguments": { "query": "centerFn" } }),
    );
    let text = resp["result"]["content"][0]["text"].as_str().unwrap();
    assert!(
        text.contains("# Explore: centerFn"),
        "query must resolve to top hit: {text}"
    );
    assert!(text.contains("## Callees (1)"), "neighbourhood: {text}");
}

#[test]
fn explore_omits_empty_sections_for_isolated_node() {
    let (_d, s) = server_with_data();
    let resp = rpc(
        &s,
        "tools/call",
        json!({ "name": "codegraph_explore", "arguments": { "id": "abc" } }),
    );
    let text = resp["result"]["content"][0]["text"].as_str().unwrap();
    assert!(
        text.contains("# Explore: calculateTotal"),
        "header must render: {text}"
    );
    for empty in [
        "## Callers",
        "## Callees",
        "## Imports",
        "## Extends",
        "## Implements",
    ] {
        assert!(
            !text.contains(empty),
            "isolated node must omit `{empty}` section: {text}"
        );
    }
}

#[test]
fn explore_with_depth_2_reaches_grandcallers() {
    let (_d, s) = explore_fixture();
    // depth=1 must NOT reach grand (it calls `up`, not `center` directly).
    let resp_d1 = rpc(
        &s,
        "tools/call",
        json!({ "name": "codegraph_explore", "arguments": { "id": "center", "depth": 1 } }),
    );
    let text_d1 = resp_d1["result"]["content"][0]["text"].as_str().unwrap();
    assert!(
        !text_d1.contains("id:grand"),
        "depth=1 should not reach grand: {text_d1}"
    );
    // depth=2 must reach grand via callers-of-callers.
    let resp_d2 = rpc(
        &s,
        "tools/call",
        json!({ "name": "codegraph_explore", "arguments": { "id": "center", "depth": 2 } }),
    );
    let text_d2 = resp_d2["result"]["content"][0]["text"].as_str().unwrap();
    assert!(
        text_d2.contains("id:grand"),
        "depth=2 should reach grand (callers-of-callers): {text_d2}"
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
    assert!(resp.is_empty(), "null-id frame must not produce a response");
}

// ----- v0.6.0 dynamic tier registration --------------------------------

fn tool_names(resp: &serde_json::Value) -> Vec<String> {
    resp["result"]["tools"]
        .as_array()
        .expect("tools array")
        .iter()
        .filter_map(|t| t["name"].as_str().map(str::to_string))
        .collect()
}

#[test]
fn dynamic_mode_starts_with_boot_tier_only() {
    let (_d, s) = server_with_data();
    init_dynamic(&s);
    let resp = rpc(&s, "tools/list", json!({}));
    let names = tool_names(&resp);
    assert!(
        names.contains(&"codegraph_search".into()),
        "boot tier must include search: {names:?}"
    );
    assert!(
        names.contains(&"codegraph_load_tier".into()),
        "dynamic mode must advertise the opener: {names:?}"
    );
    assert_eq!(
        names.len(),
        2,
        "boot tier should be exactly 2 tools, got {names:?}"
    );
    // Sanity: initialize result advertises listChanged.
    let init = rpc(
        &s,
        "initialize",
        json!({ "capabilities": { "tools": { "listChanged": true } } }),
    );
    assert_eq!(
        init["result"]["capabilities"]["tools"]["listChanged"],
        json!(true),
        "server must echo listChanged when client supports it"
    );
}

#[test]
fn static_mode_registers_all_tools() {
    let (_d, s) = server_with_data();
    init_static(&s);
    let resp = rpc(&s, "tools/list", json!({}));
    let names = tool_names(&resp);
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
        "codegraph_explore",
    ] {
        assert!(
            names.iter().any(|n| n == required),
            "static mode must include `{required}`: {names:?}"
        );
    }
    assert!(
        !names.iter().any(|n| n == "codegraph_load_tier"),
        "static mode must suppress the opener (it would be useless): {names:?}"
    );
    assert_eq!(names.len(), 11, "expected exactly 11 tools, got {names:?}");
}

#[test]
fn load_tier_graph_adds_five_tools() {
    let (_d, s) = server_with_data();
    init_dynamic(&s);
    let _ = rpc(
        &s,
        "tools/call",
        json!({ "name": "codegraph_load_tier", "arguments": { "tier": "graph" } }),
    );
    let resp = rpc(&s, "tools/list", json!({}));
    let names = tool_names(&resp);
    // boot (search + load_tier) + graph (5) = 7
    assert_eq!(names.len(), 7, "boot+graph should be 7 tools: {names:?}");
    for required in [
        "codegraph_search",
        "codegraph_get_node",
        "codegraph_callers",
        "codegraph_callees",
        "codegraph_impact",
        "codegraph_explore",
        "codegraph_load_tier",
    ] {
        assert!(
            names.iter().any(|n| n == required),
            "want `{required}` after load_tier(graph): {names:?}"
        );
    }
}

#[test]
fn load_tier_all_loads_everything() {
    let (_d, s) = server_with_data();
    init_dynamic(&s);
    let _ = rpc(
        &s,
        "tools/call",
        json!({ "name": "codegraph_load_tier", "arguments": { "tier": "all" } }),
    );
    let resp = rpc(&s, "tools/list", json!({}));
    let names = tool_names(&resp);
    // 11 tools + load_tier
    assert_eq!(
        names.len(),
        12,
        "dynamic + everything loaded should be 12: {names:?}"
    );
    assert!(names.iter().any(|n| n == "codegraph_load_tier"));
    assert!(names.iter().any(|n| n == "codegraph_status"));
    assert!(names.iter().any(|n| n == "codegraph_callers"));
}

#[test]
fn load_tier_unknown_returns_error() {
    let (_d, s) = server_with_data();
    init_dynamic(&s);
    let resp = rpc(
        &s,
        "tools/call",
        json!({ "name": "codegraph_load_tier", "arguments": { "tier": "badtier" } }),
    );
    assert!(
        resp["error"].is_object(),
        "unknown tier must return JSON-RPC error: {resp}"
    );
    assert_eq!(resp["error"]["code"], -32602, "expect InvalidParams code");
}

#[test]
fn load_tier_idempotent() {
    let (_d, s) = server_with_data();
    init_dynamic(&s);
    // First call: should load and emit notification.
    let first = s
        .handle_raw(
            &json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "tools/call",
                "params": { "name": "codegraph_load_tier", "arguments": { "tier": "graph" } },
            })
            .to_string(),
        )
        .unwrap();
    assert_eq!(first.len(), 2, "first load: notification + result");
    // Second call: idempotent, no notification (nothing changed).
    let second = s
        .handle_raw(
            &json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "tools/call",
                "params": { "name": "codegraph_load_tier", "arguments": { "tier": "graph" } },
            })
            .to_string(),
        )
        .unwrap();
    assert_eq!(
        second.len(),
        1,
        "second load: just the result, no duplicate notification"
    );
    let parsed: serde_json::Value = serde_json::from_str(&second[0]).unwrap();
    let text = parsed["result"]["content"][0]["text"].as_str().unwrap();
    assert!(
        text.contains("already loaded"),
        "idempotent reply should mention already-loaded state: {text}"
    );
}

#[test]
fn list_changed_notification_emitted_on_load() {
    // Decision: `handle_raw` returns `Vec<String>` now (one outbound
    // frame per element). This keeps the test in-process — no need to
    // drive a subprocess or capture real stdout — while still verifying
    // ORDER: the notification must precede the tool-call result, so the
    // client sees the new tools before any follow-up call uses them.
    let (_d, s) = server_with_data();
    init_dynamic(&s);
    let frames = s
        .handle_raw(
            &json!({
                "jsonrpc": "2.0",
                "id": 7,
                "method": "tools/call",
                "params": { "name": "codegraph_load_tier", "arguments": { "tier": "graph" } },
            })
            .to_string(),
        )
        .unwrap();
    assert_eq!(frames.len(), 2, "expected notification + result");
    let notif: serde_json::Value = serde_json::from_str(&frames[0]).unwrap();
    assert_eq!(notif["jsonrpc"], "2.0");
    assert_eq!(notif["method"], "notifications/tools/list_changed");
    assert!(
        notif.get("id").is_none(),
        "notifications must not carry an id: {notif}"
    );
    let result: serde_json::Value = serde_json::from_str(&frames[1]).unwrap();
    assert_eq!(result["id"], json!(7), "result must echo request id");
    assert!(result["result"]["content"].is_array());
}
