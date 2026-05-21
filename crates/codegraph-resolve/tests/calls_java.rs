//! End-to-end Calls-edge resolution for Java.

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

fn index_java(db: &Database, path: &str, src: &str) {
    let result = extract_source(ExtractInput {
        path,
        source: src,
        language: codegraph_core::Language::Java,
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
            "java",
            cs.start_line,
            cs.start_column,
        )
        .unwrap();
    }
}

#[test]
fn java_method_call_resolves_within_class() {
    let (_tmp, db) = open_db();
    let src = r#"
class T {
    void helper() {}
    void drive() { helper(); }
}
"#;
    index_java(&db, "src/T.java", src);
    resolve_calls(&db).unwrap();

    let drive = codegraph_extract::node_id("src/T.java", "src/T.java::T.drive");
    let helper = codegraph_extract::node_id("src/T.java", "src/T.java::T.helper");
    let q = GraphQuery::new(&db);
    assert!(
        q.callees(&drive).unwrap().contains(&helper),
        "drive should call helper"
    );
}

#[test]
fn java_unresolvable_call_writes_no_edge() {
    let (_tmp, db) = open_db();
    index_java(
        &db,
        "src/T.java",
        "class T { void f() { External.missing(); } }",
    );
    let edges = resolve_calls(&db).unwrap();
    assert_eq!(edges, 0);
}
