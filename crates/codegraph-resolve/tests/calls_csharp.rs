//! End-to-end Calls-edge resolution for C#.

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

fn index_cs(db: &Database, path: &str, src: &str) {
    let result = extract_source(ExtractInput {
        path,
        source: src,
        language: codegraph_core::Language::Csharp,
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
            "csharp",
            cs.start_line,
            cs.start_column,
        )
        .unwrap();
    }
}

#[test]
fn csharp_method_call_resolves() {
    let (_tmp, db) = open_db();
    let src = r#"
class T {
    void Helper() {}
    void Drive() { Helper(); }
}
"#;
    index_cs(&db, "src/T.cs", src);
    resolve_calls(&db).unwrap();

    let drive = codegraph_extract::node_id("src/T.cs", "src/T.cs::T.Drive");
    let helper = codegraph_extract::node_id("src/T.cs", "src/T.cs::T.Helper");
    let q = GraphQuery::new(&db);
    assert!(
        q.callees(&drive).unwrap().contains(&helper),
        "Drive should call Helper"
    );
}
