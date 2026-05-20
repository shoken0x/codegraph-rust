//! Context formatter contract.
//!
//! Produces markdown / JSON snippets agents can ingest. Format is fixed —
//! the MCP `codegraph_context` tool returns it byte-for-byte.

use codegraph_context::{format_json, format_markdown};
use codegraph_core::{Language, Node, NodeKind};

fn make_node(name: &str, kind: NodeKind) -> Node {
    Node::new(
        format!("id-{name}"),
        kind,
        name.into(),
        format!("f.ts::{name}"),
        "f.ts".into(),
        Language::Typescript,
        10,
        20,
        0,
        80,
        1,
    )
}

#[test]
fn markdown_renders_heading_and_node_list() {
    let nodes = vec![make_node("foo", NodeKind::Function)];
    let md = format_markdown("user task", &nodes);
    assert!(md.contains("# Context"), "missing heading: {md}");
    assert!(md.contains("user task"));
    assert!(md.contains("foo"));
    assert!(md.contains("f.ts:10"));
}

#[test]
fn markdown_emits_node_id_so_traversal_tools_can_chain() {
    // Regression: v0.2.3 omitted node ids entirely, so Claude had no
    // handle to pass to codegraph_get_node / _callers / _callees /
    // _impact. The whole graph-traversal workflow was unreachable
    // from a search result.
    let nodes = vec![make_node("foo", NodeKind::Function)];
    let md = format_markdown("t", &nodes);
    assert!(
        md.contains("id:id-foo"),
        "want node id in output, got: {md}"
    );
}

#[test]
fn markdown_groups_by_file_path() {
    let mut a = make_node("foo", NodeKind::Function);
    a.file_path = "a.ts".into();
    let mut b = make_node("bar", NodeKind::Function);
    b.file_path = "b.ts".into();
    let md = format_markdown("t", &[a, b]);
    let a_idx = md.find("a.ts").unwrap();
    let b_idx = md.find("b.ts").unwrap();
    assert!(a_idx < b_idx, "files should be ordered alphabetically");
}

#[test]
fn markdown_empty_nodes_is_explicit() {
    let md = format_markdown("nothing here", &[]);
    assert!(
        md.contains("No matching nodes"),
        "want explicit empty marker: {md}"
    );
}

#[test]
fn json_output_is_valid_array_of_objects() {
    let nodes = vec![make_node("foo", NodeKind::Function)];
    let json = format_json("task", &nodes);
    let v: serde_json::Value = serde_json::from_str(&json).expect("valid json");
    assert_eq!(v["task"], "task");
    assert!(v["nodes"].is_array());
    assert_eq!(v["nodes"][0]["name"], "foo");
    assert_eq!(v["nodes"][0]["kind"], "function");
}
