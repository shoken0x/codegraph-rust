//! Contract test: Node / Edge struct serde shape must match TS interfaces
//! (`Node`, `Edge`) in `codegraph/src/types.ts:100-186`.
//!
//! Field names are camelCase on the wire (matching TS interfaces).

use codegraph_core::{Edge, EdgeKind, Language, Node, NodeKind, Provenance, Visibility};

#[test]
fn node_minimal_serializes_with_camel_case_fields() {
    let node = Node {
        id: "abc123".into(),
        kind: NodeKind::Function,
        name: "foo".into(),
        qualified_name: "src/a.ts::foo".into(),
        file_path: "src/a.ts".into(),
        language: Language::Typescript,
        start_line: 1,
        end_line: 3,
        start_column: 0,
        end_column: 1,
        docstring: None,
        signature: None,
        visibility: None,
        is_exported: false,
        is_async: false,
        is_static: false,
        is_abstract: false,
        decorators: vec![],
        type_parameters: vec![],
        updated_at: 1_700_000_000_000,
    };
    let json: serde_json::Value = serde_json::to_value(&node).unwrap();
    assert_eq!(json["qualifiedName"], "src/a.ts::foo");
    assert_eq!(json["filePath"], "src/a.ts");
    assert_eq!(json["startLine"], 1);
    assert_eq!(json["endColumn"], 1);
    assert_eq!(json["isExported"], false);
    assert_eq!(json["updatedAt"], 1_700_000_000_000_i64);
}

#[test]
fn node_round_trips_through_serde() {
    let node = Node::new(
        "id1".into(),
        NodeKind::Class,
        "Foo".into(),
        "src/a.ts::Foo".into(),
        "src/a.ts".into(),
        Language::Typescript,
        10,
        20,
        0,
        5,
        1,
    );
    let json = serde_json::to_string(&node).unwrap();
    let back: Node = serde_json::from_str(&json).unwrap();
    assert_eq!(back, node);
}

#[test]
fn node_visibility_serializes_as_lowercase() {
    let mut node = Node::new(
        "id".into(),
        NodeKind::Method,
        "m".into(),
        "q".into(),
        "f".into(),
        Language::Typescript,
        1,
        1,
        0,
        1,
        0,
    );
    node.visibility = Some(Visibility::Protected);
    let json = serde_json::to_value(&node).unwrap();
    assert_eq!(json["visibility"], "protected");
}

#[test]
fn edge_minimal_serializes() {
    let edge = Edge {
        source: "a".into(),
        target: "b".into(),
        kind: EdgeKind::Calls,
        metadata: None,
        line: Some(42),
        column: Some(7),
        provenance: Some(Provenance::TreeSitter),
    };
    let json = serde_json::to_value(&edge).unwrap();
    assert_eq!(json["source"], "a");
    assert_eq!(json["kind"], "calls");
    assert_eq!(json["line"], 42);
    assert_eq!(json["provenance"], "tree-sitter");
}

#[test]
fn edge_provenance_uses_kebab_case_for_tree_sitter() {
    // TS literal is the string 'tree-sitter' — note the hyphen.
    let json = serde_json::to_string(&Provenance::TreeSitter).unwrap();
    assert_eq!(json, "\"tree-sitter\"");
}
