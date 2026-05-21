//! End-to-end Calls-edge resolution for Kotlin.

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

fn index_kotlin(db: &Database, path: &str, src: &str) {
    let result = extract_source(ExtractInput {
        path,
        source: src,
        language: codegraph_core::Language::Kotlin,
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
            "kotlin",
            cs.start_line,
            cs.start_column,
        )
        .unwrap();
    }
}

#[test]
fn kotlin_function_call_resolves() {
    let (_tmp, db) = open_db();
    let src = r#"
fun beta() {}
fun alpha() { beta() }
"#;
    index_kotlin(&db, "src/m.kt", src);
    resolve_calls(&db).unwrap();

    let alpha = codegraph_extract::node_id("src/m.kt", "src/m.kt::alpha");
    let beta = codegraph_extract::node_id("src/m.kt", "src/m.kt::beta");
    let q = GraphQuery::new(&db);
    assert!(
        q.callees(&alpha).unwrap().contains(&beta),
        "alpha should call beta; got {:?}",
        q.callees(&alpha).unwrap()
    );
}
