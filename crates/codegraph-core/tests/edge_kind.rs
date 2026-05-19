//! Contract test: EdgeKind must match the 12 string values in
//! `codegraph/src/types.ts` (EdgeKind union type), in declaration order.

use codegraph_core::EdgeKind;

/// 12 canonical EdgeKind values, from `codegraph/src/types.ts:48-60`.
const TS_EDGE_KINDS: &[&str] = &[
    "contains",
    "calls",
    "imports",
    "exports",
    "extends",
    "implements",
    "references",
    "type_of",
    "returns",
    "instantiates",
    "overrides",
    "decorates",
];

#[test]
fn all_edge_kinds_round_trip_via_serde() {
    for s in TS_EDGE_KINDS {
        let json = format!("\"{s}\"");
        let parsed: EdgeKind =
            serde_json::from_str(&json).unwrap_or_else(|e| panic!("failed to parse {s:?}: {e}"));
        let back = serde_json::to_string(&parsed).unwrap();
        assert_eq!(back, json, "round-trip mismatch for {s:?}");
    }
}

#[test]
fn edge_kind_all_returns_ts_set_in_order() {
    let serialized: Vec<String> = EdgeKind::all()
        .iter()
        .map(|k| {
            serde_json::to_string(k)
                .unwrap()
                .trim_matches('"')
                .to_string()
        })
        .collect();
    let expected: Vec<String> = TS_EDGE_KINDS.iter().map(|s| s.to_string()).collect();
    assert_eq!(serialized, expected);
}

#[test]
fn edge_kind_count_is_twelve() {
    assert_eq!(EdgeKind::all().len(), 12);
}

#[test]
fn edge_kind_type_of_uses_snake_case() {
    assert_eq!(
        serde_json::to_string(&EdgeKind::TypeOf).unwrap(),
        "\"type_of\""
    );
}

#[test]
fn edge_kind_rejects_unknown_value() {
    assert!(serde_json::from_str::<EdgeKind>("\"flows_into\"").is_err());
}
