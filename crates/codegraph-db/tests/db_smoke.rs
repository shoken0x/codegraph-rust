//! Contract tests for codegraph-db.
//!
//! Mirrors the table/index set produced by the TS reference (`codegraph/src/db/schema.sql`).

use codegraph_core::{Language, Node, NodeKind};
use codegraph_db::Database;
use tempfile::TempDir;

fn fresh_db() -> (TempDir, Database) {
    let dir = TempDir::new().unwrap();
    let db = Database::open(dir.path().join("codegraph.db")).expect("open db");
    (dir, db)
}

#[test]
fn migrate_creates_all_required_tables() {
    let (_dir, db) = fresh_db();
    let names = db.table_names().expect("list tables");
    for required in [
        "schema_versions",
        "nodes",
        "edges",
        "files",
        "unresolved_refs",
        "project_metadata",
    ] {
        assert!(
            names.iter().any(|n| n == required),
            "missing table: {required}; got {names:?}"
        );
    }
}

#[test]
fn migrate_creates_fts5_virtual_table() {
    let (_dir, db) = fresh_db();
    let names = db.table_names().unwrap();
    assert!(names.iter().any(|n| n == "nodes_fts"), "missing nodes_fts");
}

#[test]
fn migrate_is_idempotent() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("codegraph.db");
    let _db1 = Database::open(&path).unwrap();
    let db2 = Database::open(&path).unwrap();
    assert!(db2.table_names().unwrap().contains(&"nodes".to_string()));
}

#[test]
fn upsert_then_fetch_node_round_trip() {
    let (_dir, db) = fresh_db();
    let node = Node::new(
        "abc".into(),
        NodeKind::Function,
        "foo".into(),
        "f.ts::foo".into(),
        "f.ts".into(),
        Language::Typescript,
        1,
        3,
        0,
        1,
        1700000000000,
    );
    db.upsert_node(&node).unwrap();
    let got = db.get_node("abc").unwrap().expect("node exists");
    assert_eq!(got, node);
}

#[test]
fn upsert_node_is_idempotent() {
    let (_dir, db) = fresh_db();
    let node = Node::new(
        "abc".into(),
        NodeKind::Function,
        "foo".into(),
        "q".into(),
        "f.ts".into(),
        Language::Typescript,
        1,
        3,
        0,
        1,
        1,
    );
    db.upsert_node(&node).unwrap();
    db.upsert_node(&node).unwrap();
    assert_eq!(db.node_count().unwrap(), 1);
}

#[test]
fn file_hash_round_trips_via_upsert_file_record() {
    let (_dir, db) = fresh_db();
    db.upsert_file_record("a.ts", "deadbeef", "typescript", 42, 1, 3)
        .unwrap();
    assert_eq!(db.file_hash("a.ts").unwrap().as_deref(), Some("deadbeef"));
    // Re-upsert with new hash → returned hash updates.
    db.upsert_file_record("a.ts", "cafef00d", "typescript", 50, 2, 3)
        .unwrap();
    assert_eq!(db.file_hash("a.ts").unwrap().as_deref(), Some("cafef00d"));
}

#[test]
fn file_hash_returns_none_for_unknown_path() {
    let (_dir, db) = fresh_db();
    assert_eq!(db.file_hash("ghost.ts").unwrap(), None);
}

#[test]
fn delete_nodes_in_file_removes_them() {
    let (_dir, db) = fresh_db();
    let n = Node::new(
        "id1".into(),
        NodeKind::Function,
        "foo".into(),
        "a.ts::foo".into(),
        "a.ts".into(),
        Language::Typescript,
        1,
        2,
        0,
        1,
        1,
    );
    db.upsert_node(&n).unwrap();
    assert_eq!(db.node_count().unwrap(), 1);
    let removed = db.delete_nodes_in_file("a.ts").unwrap();
    assert_eq!(removed, 1);
    assert_eq!(db.node_count().unwrap(), 0);
}

#[test]
fn fts_search_finds_node_by_name() {
    let (_dir, db) = fresh_db();
    let node = Node::new(
        "id1".into(),
        NodeKind::Function,
        "calculateTotal".into(),
        "f.ts::calculateTotal".into(),
        "f.ts".into(),
        Language::Typescript,
        1,
        2,
        0,
        1,
        1,
    );
    db.upsert_node(&node).unwrap();
    let hits = db.search_nodes("calculateTotal", 10).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].id, "id1");
}
