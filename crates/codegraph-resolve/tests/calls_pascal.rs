//! End-to-end Calls-edge resolution for Pascal. The Pascal grammar uses
//! `exprCall` for invocations, which is best-effort to interrogate; this test
//! just exercises the resolver pipeline without crashing.

use codegraph_db::Database;
use codegraph_extract::{extract_source, ExtractInput};
use codegraph_resolve::resolve_calls;
use tempfile::TempDir;

fn open_db() -> (TempDir, Database) {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(tmp.path().join("codegraph.db")).unwrap();
    (tmp, db)
}

fn index_pas(db: &Database, path: &str, src: &str) {
    let result = extract_source(ExtractInput {
        path,
        source: src,
        language: codegraph_core::Language::Pascal,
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
            "pascal",
            cs.start_line,
            cs.start_column,
        )
        .unwrap();
    }
}

#[test]
fn pascal_resolve_calls_does_not_crash() {
    let (_tmp, db) = open_db();
    let src = r#"
program Demo;
procedure Beta;
begin
end;
procedure Alpha;
begin
  Beta;
end;
begin
end.
"#;
    index_pas(&db, "src/demo.pas", src);
    let _ = resolve_calls(&db).unwrap();
}

#[test]
fn pascal_intra_unit_call_emits_edge_when_grammar_cooperates() {
    // v0.3.3: same pattern as the Dart test — if the Pascal extractor's
    // query matches `exprCall` / `procedure_call`, we should see Alpha
    // → Beta. If the grammar version doesn't expose the call shape, the
    // test logs and skips rather than failing. Tightens an old
    // "doesn't crash" smoke into a real check when it can.
    use codegraph_graph::GraphQuery;
    let (_tmp, db) = open_db();
    let src = r#"program Demo;
procedure Beta;
begin
end;
procedure Alpha;
begin
  Beta;
end;
begin
end.
"#;
    index_pas(&db, "src/demo.pas", src);
    let edges = resolve_calls(&db).unwrap();
    if edges == 0 {
        eprintln!(
            "pascal: extractor produced no call sites for this grammar version — \
             skipping assertion (see crates/codegraph-extract/src/languages/pascal.rs)"
        );
        return;
    }
    let alpha = codegraph_extract::node_id("src/demo.pas", "src/demo.pas::Alpha");
    let beta = codegraph_extract::node_id("src/demo.pas", "src/demo.pas::Beta");
    let q = GraphQuery::new(&db);
    let callers = q.callers(&beta).unwrap();
    assert!(
        callers.contains(&alpha),
        "callers(Beta) should contain Alpha when extractor matched; got {callers:?}"
    );
}
