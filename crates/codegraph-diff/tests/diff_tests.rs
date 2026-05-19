//! Tests for the diff harness. We build two DBs in temp dirs, dump them,
//! and assert the diff matches expectations.

use codegraph_core::{Edge, EdgeKind, Language, Node, NodeKind};
use codegraph_db::Database;
use codegraph_diff::{diff, dump};
use tempfile::TempDir;

fn fresh() -> (TempDir, Database) {
    let dir = TempDir::new().unwrap();
    let db = Database::open(dir.path().join("g.db")).unwrap();
    (dir, db)
}

fn mk_node(id: &str, name: &str, file: &str) -> Node {
    Node::new(
        id.into(),
        NodeKind::Function,
        name.into(),
        format!("{file}::{name}"),
        file.into(),
        Language::Typescript,
        1,
        2,
        0,
        1,
        1,
    )
}

#[test]
fn identical_dbs_diff_clean() {
    let (_da, a) = fresh();
    let (_db, b) = fresh();
    a.upsert_node(&mk_node("n1", "foo", "a.ts")).unwrap();
    b.upsert_node(&mk_node("n1", "foo", "a.ts")).unwrap();
    let s_a = dump(&a).unwrap();
    let s_b = dump(&b).unwrap();
    let r = diff(&s_a, &s_b);
    assert!(r.is_identical(), "want identical: {}", r.drift_summary());
}

#[test]
fn missing_node_in_right_is_reported() {
    let (_da, a) = fresh();
    let (_db, b) = fresh();
    a.upsert_node(&mk_node("n1", "foo", "a.ts")).unwrap();
    a.upsert_node(&mk_node("n2", "bar", "a.ts")).unwrap();
    b.upsert_node(&mk_node("n1", "foo", "a.ts")).unwrap();
    let r = diff(&dump(&a).unwrap(), &dump(&b).unwrap());
    assert_eq!(r.nodes_only_in_left, vec!["n2".to_string()]);
    assert!(r.nodes_only_in_right.is_empty());
}

#[test]
fn mismatched_node_fields_flagged() {
    let (_da, a) = fresh();
    let (_db, b) = fresh();
    a.upsert_node(&mk_node("n1", "foo", "a.ts")).unwrap();
    let mut shifted = mk_node("n1", "foo", "a.ts");
    shifted.start_line = 42; // drift
    b.upsert_node(&shifted).unwrap();
    let r = diff(&dump(&a).unwrap(), &dump(&b).unwrap());
    assert!(r.nodes_mismatched.contains(&"n1".to_string()));
}

#[test]
fn edge_diff_picks_up_drift() {
    let (_da, a) = fresh();
    let (_db, b) = fresh();
    for db in [&a, &b] {
        db.upsert_node(&mk_node("s", "src", "a.ts")).unwrap();
        db.upsert_node(&mk_node("t", "tgt", "a.ts")).unwrap();
    }
    a.upsert_edge(&Edge {
        source: "s".into(),
        target: "t".into(),
        kind: EdgeKind::Calls,
        metadata: None,
        line: Some(5),
        column: None,
        provenance: None,
    })
    .unwrap();
    let r = diff(&dump(&a).unwrap(), &dump(&b).unwrap());
    assert_eq!(r.edges_only_in_left.len(), 1);
    assert!(r.edges_only_in_right.is_empty());
}

#[test]
fn drift_summary_string_is_informative() {
    let (_da, a) = fresh();
    let (_db, b) = fresh();
    a.upsert_node(&mk_node("only_in_a", "x", "a.ts")).unwrap();
    let r = diff(&dump(&a).unwrap(), &dump(&b).unwrap());
    let summary = r.drift_summary();
    assert!(summary.contains("nodes: -1"), "got {summary}");
}

#[test]
fn snapshot_json_is_deterministic_across_runs() {
    let (_d, a) = fresh();
    // Insert nodes in non-sorted order to confirm dump() canonicalises them.
    a.upsert_node(&mk_node("zzz", "z", "z.ts")).unwrap();
    a.upsert_node(&mk_node("aaa", "a", "a.ts")).unwrap();
    let s1 = dump(&a).unwrap().to_pretty_json().unwrap();
    let s2 = dump(&a).unwrap().to_pretty_json().unwrap();
    assert_eq!(s1, s2);
    // Order must be file-sorted: a.ts first, then z.ts.
    let i_a = s1.find("a.ts").unwrap();
    let i_z = s1.find("z.ts").unwrap();
    assert!(i_a < i_z, "canonical order broken");
}
