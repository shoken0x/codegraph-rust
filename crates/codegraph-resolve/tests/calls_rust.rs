//! End-to-end Calls-edge resolution for Rust.
//!
//! Extracts two real source files via `codegraph-extract`, runs
//! `resolve_calls`, and asserts the resulting graph contains a
//! Calls edge from caller → callee.

use codegraph_db::Database;
use codegraph_extract::{extract_source, ExtractInput};
use codegraph_graph::GraphQuery;
use codegraph_resolve::resolve_calls;
use tempfile::TempDir;

fn open_db() -> (TempDir, Database) {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(tmp.path().join("codegraph.db")).unwrap();
    (tmp, db)
}

fn index_rust(db: &Database, path: &str, src: &str) {
    let result = extract_source(ExtractInput {
        path,
        source: src,
        language: codegraph_core::Language::Rust,
    })
    .unwrap();
    for n in &result.nodes {
        db.upsert_node(n).unwrap();
    }
    for cs in &result.call_sites {
        db.upsert_call_site(
            &cs.enclosing_id,
            &cs.name,
            &cs.file_path,
            "rust",
            cs.start_line,
            cs.start_column,
        )
        .unwrap();
    }
}

#[test]
fn rust_resolves_cross_file_function_call() {
    let (_tmp, db) = open_db();
    index_rust(&db, "src/caller.rs", "fn alpha() { beta(); }\n");
    index_rust(&db, "src/callee.rs", "pub fn beta() {}\n");

    let edges = resolve_calls(&db).unwrap();
    assert!(edges >= 1, "expected at least one Calls edge, got {edges}");

    let alpha = codegraph_extract::node_id("src/caller.rs", "src/caller.rs::alpha");
    let beta = codegraph_extract::node_id("src/callee.rs", "src/callee.rs::beta");

    let q = GraphQuery::new(&db);
    let callers = q.callers(&beta).unwrap();
    assert!(
        callers.contains(&alpha),
        "callers(beta) should contain alpha; got {callers:?}"
    );

    let callees = q.callees(&alpha).unwrap();
    assert!(callees.contains(&beta));
}

#[test]
fn rust_method_call_resolves_to_impl_method() {
    let (_tmp, db) = open_db();
    let src = r#"
struct Thing;
impl Thing {
    fn handle(&self) {}
    fn drive(&self) { self.handle(); }
}
"#;
    index_rust(&db, "src/lib.rs", src);
    resolve_calls(&db).unwrap();

    let drive = codegraph_extract::node_id("src/lib.rs", "src/lib.rs::Thing.drive");
    let handle = codegraph_extract::node_id("src/lib.rs", "src/lib.rs::Thing.handle");
    let q = GraphQuery::new(&db);
    let callees = q.callees(&drive).unwrap();
    assert!(
        callees.contains(&handle),
        "drive should call handle; got {callees:?}"
    );
}

#[test]
fn rust_unresolvable_external_call_writes_no_edge() {
    let (_tmp, db) = open_db();
    index_rust(
        &db,
        "src/caller.rs",
        "fn alpha() { some_external_crate::missing_fn(); }\n",
    );
    let edges = resolve_calls(&db).unwrap();
    assert_eq!(
        edges, 0,
        "no candidate exists for missing_fn, must not write a stray edge"
    );

    let alpha = codegraph_extract::node_id("src/caller.rs", "src/caller.rs::alpha");
    let q = GraphQuery::new(&db);
    assert!(q.callees(&alpha).unwrap().is_empty());
}

#[test]
fn rust_resolve_calls_is_idempotent() {
    let (_tmp, db) = open_db();
    index_rust(&db, "src/caller.rs", "fn alpha() { beta(); }\n");
    index_rust(&db, "src/callee.rs", "pub fn beta() {}\n");

    let first = resolve_calls(&db).unwrap();
    // Re-index (simulating an unchanged DB) and re-resolve — clear_call_sites
    // means no rows are pending so second pass writes nothing.
    let second = resolve_calls(&db).unwrap();
    assert_eq!(first, 1);
    assert_eq!(second, 0, "re-running resolve must not duplicate edges");
}
