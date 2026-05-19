//! Graph traversal — callers, callees, impact radius.
//!
//! Mirrors TS `__tests__/graph.test.ts` shape (callers/callees/impact).

use codegraph_core::{Edge, EdgeKind, Language, Node, NodeKind};
use codegraph_db::Database;
use codegraph_graph::GraphQuery;
use tempfile::TempDir;

fn fresh() -> (TempDir, Database) {
    let dir = TempDir::new().unwrap();
    let db = Database::open(dir.path().join("g.db")).unwrap();
    (dir, db)
}

fn mk_node(id: &str, name: &str) -> Node {
    Node::new(
        id.into(),
        NodeKind::Function,
        name.into(),
        format!("f.ts::{name}"),
        "f.ts".into(),
        Language::Typescript,
        1,
        2,
        0,
        1,
        1,
    )
}

fn mk_call(src: &str, tgt: &str) -> Edge {
    Edge {
        source: src.into(),
        target: tgt.into(),
        kind: EdgeKind::Calls,
        metadata: None,
        line: None,
        column: None,
        provenance: None,
    }
}

/// Set up: a → b → c, plus a → c (direct).
fn linear_graph(db: &Database) {
    for id in ["a", "b", "c"] {
        db.upsert_node(&mk_node(id, id)).unwrap();
    }
    db.upsert_edge(&mk_call("a", "b")).unwrap();
    db.upsert_edge(&mk_call("b", "c")).unwrap();
    db.upsert_edge(&mk_call("a", "c")).unwrap();
}

#[test]
fn callees_returns_direct_targets_of_calls_edges() {
    let (_d, db) = fresh();
    linear_graph(&db);
    let q = GraphQuery::new(&db);
    let mut got = q.callees("a").unwrap();
    got.sort();
    assert_eq!(got, vec!["b".to_string(), "c".to_string()]);
}

#[test]
fn callers_returns_sources_of_calls_edges() {
    let (_d, db) = fresh();
    linear_graph(&db);
    let q = GraphQuery::new(&db);
    let got = q.callers("c").unwrap();
    let mut got = got;
    got.sort();
    assert_eq!(got, vec!["a".to_string(), "b".to_string()]);
}

#[test]
fn impact_radius_bfs_returns_all_reachable_callers() {
    let (_d, db) = fresh();
    linear_graph(&db);
    let q = GraphQuery::new(&db);
    // Who is impacted if `c` changes? Anyone who can reach c transitively.
    let mut got = q.impact_radius("c", 5).unwrap();
    got.sort();
    assert_eq!(got, vec!["a".to_string(), "b".to_string()]);
}

#[test]
fn impact_radius_respects_depth_limit() {
    let (_d, db) = fresh();
    linear_graph(&db);
    let q = GraphQuery::new(&db);
    // depth 1 from c: only direct callers (a, b)
    // depth 0 from c: empty
    let got = q.impact_radius("c", 0).unwrap();
    assert!(got.is_empty(), "depth 0 should return nothing");
}

#[test]
fn impact_radius_handles_cycles() {
    let (_d, db) = fresh();
    for id in ["a", "b"] {
        db.upsert_node(&mk_node(id, id)).unwrap();
    }
    db.upsert_edge(&mk_call("a", "b")).unwrap();
    db.upsert_edge(&mk_call("b", "a")).unwrap();
    let q = GraphQuery::new(&db);
    let got = q.impact_radius("a", 10).unwrap();
    // a's impact set: just b (a is the target — exclude self)
    assert_eq!(got, vec!["b".to_string()]);
}

#[test]
fn callers_only_counts_calls_edge_kind() {
    let (_d, db) = fresh();
    for id in ["a", "b"] {
        db.upsert_node(&mk_node(id, id)).unwrap();
    }
    // imports edge, not calls
    db.upsert_edge(&Edge {
        source: "a".into(),
        target: "b".into(),
        kind: EdgeKind::Imports,
        metadata: None,
        line: None,
        column: None,
        provenance: None,
    })
    .unwrap();
    let q = GraphQuery::new(&db);
    assert!(q.callers("b").unwrap().is_empty());
}
