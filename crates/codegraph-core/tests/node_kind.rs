//! Contract test: NodeKind must match the 22 string values in
//! `codegraph/src/types.ts` (NODE_KINDS const array), in order.
//!
//! These exact strings are persisted in SQLite and exchanged over MCP —
//! any drift would break wire compatibility with the TS reference impl.

use codegraph_core::NodeKind;

/// The 22 canonical NodeKind string values, copied verbatim from
/// `codegraph/src/types.ts:18-41`.
const TS_NODE_KINDS: &[&str] = &[
    "file",
    "module",
    "class",
    "struct",
    "interface",
    "trait",
    "protocol",
    "function",
    "method",
    "property",
    "field",
    "variable",
    "constant",
    "enum",
    "enum_member",
    "type_alias",
    "namespace",
    "parameter",
    "import",
    "export",
    "route",
    "component",
];

#[test]
fn all_node_kinds_round_trip_via_serde() {
    for s in TS_NODE_KINDS {
        let json = format!("\"{s}\"");
        let parsed: NodeKind =
            serde_json::from_str(&json).unwrap_or_else(|e| panic!("failed to parse {s:?}: {e}"));
        let back = serde_json::to_string(&parsed).unwrap();
        assert_eq!(
            back, json,
            "round-trip mismatch for {s:?}: serialized back as {back}"
        );
    }
}

#[test]
fn node_kind_all_returns_exactly_ts_set_in_order() {
    let serialized: Vec<String> = NodeKind::all()
        .iter()
        .map(|k| {
            serde_json::to_string(k)
                .unwrap()
                .trim_matches('"')
                .to_string()
        })
        .collect();
    let expected: Vec<String> = TS_NODE_KINDS.iter().map(|s| s.to_string()).collect();
    assert_eq!(
        serialized, expected,
        "NodeKind::all() ordering must match TS NODE_KINDS"
    );
}

#[test]
fn node_kind_rejects_unknown_value() {
    let result: Result<NodeKind, _> = serde_json::from_str("\"not_a_kind\"");
    assert!(result.is_err(), "must reject unknown kind strings");
}

#[test]
fn node_kind_enum_member_uses_snake_case() {
    // Guard against the natural temptation to serde-rename to "enumMember".
    let json = serde_json::to_string(&NodeKind::EnumMember).unwrap();
    assert_eq!(json, "\"enum_member\"");
}
