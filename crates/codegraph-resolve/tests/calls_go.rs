//! End-to-end Calls-edge resolution for Go.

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

fn index_go(db: &Database, path: &str, src: &str) {
    let result = extract_source(ExtractInput {
        path,
        source: src,
        language: codegraph_core::Language::Go,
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
            "go",
            cs.start_line,
            cs.start_column,
        )
        .unwrap();
    }
}

#[test]
fn go_resolves_cross_file_function_call() {
    let (_tmp, db) = open_db();
    index_go(
        &db,
        "pkg/caller.go",
        "package pkg\nfunc Alpha() { Beta() }\n",
    );
    index_go(&db, "pkg/callee.go", "package pkg\nfunc Beta() {}\n");

    resolve_calls(&db).unwrap();

    let alpha = codegraph_extract::node_id("pkg/caller.go", "pkg/caller.go::Alpha");
    let beta = codegraph_extract::node_id("pkg/callee.go", "pkg/callee.go::Beta");
    let q = GraphQuery::new(&db);
    assert!(
        q.callers(&beta).unwrap().contains(&alpha),
        "Alpha should call Beta"
    );
}

#[test]
fn go_selector_call_resolves_to_final_identifier() {
    let (_tmp, db) = open_db();
    // pkg.Foo() — `Foo` is the final selector identifier we resolve.
    index_go(
        &db,
        "pkg/caller.go",
        "package pkg\nfunc Alpha() { other.Foo() }\n",
    );
    index_go(&db, "pkg/other.go", "package other\nfunc Foo() {}\n");
    resolve_calls(&db).unwrap();

    let alpha = codegraph_extract::node_id("pkg/caller.go", "pkg/caller.go::Alpha");
    let foo = codegraph_extract::node_id("pkg/other.go", "pkg/other.go::Foo");
    let q = GraphQuery::new(&db);
    assert!(q.callees(&alpha).unwrap().contains(&foo));
}

#[test]
fn go_unresolvable_call_writes_no_edge() {
    let (_tmp, db) = open_db();
    index_go(
        &db,
        "pkg/caller.go",
        "package pkg\nfunc Alpha() { missingThing() }\n",
    );
    let edges = resolve_calls(&db).unwrap();
    assert_eq!(edges, 0);
}
