use codegraph_core::{EdgeKind, Language, Node, NodeKind};
use codegraph_db::Database;
use codegraph_resolve::resolve_imports;
use tempfile::TempDir;

fn mk_node(id: &str, kind: NodeKind, name: &str, file: &str) -> Node {
    Node::new(
        id.to_string(),
        kind,
        name.to_string(),
        name.to_string(),
        file.to_string(),
        Language::Typescript,
        1,
        1,
        0,
        0,
        0,
    )
}

fn open_db() -> (TempDir, Database) {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("codegraph.db");
    let db = Database::open(&path).unwrap();
    (tmp, db)
}

#[test]
fn resolve_writes_imports_edges_for_matched_refs() {
    let (_tmp, db) = open_db();
    db.upsert_node(&mk_node(
        "import1",
        NodeKind::Import,
        "helper",
        "src/app/main.ts",
    ))
    .unwrap();
    db.upsert_node(&mk_node(
        "target1",
        NodeKind::Function,
        "helper",
        "src/app/helper.ts",
    ))
    .unwrap();

    let written = resolve_imports(&db).unwrap();
    assert_eq!(written, 1);

    let edges = db.edges_from("import1").unwrap();
    assert_eq!(edges.len(), 1);
    assert_eq!(edges[0].target, "target1");
    assert_eq!(edges[0].kind, EdgeKind::Imports);
}

#[test]
fn resolve_skips_unmatched_refs() {
    let (_tmp, db) = open_db();
    db.upsert_node(&mk_node(
        "import1",
        NodeKind::Import,
        "missingName",
        "src/app/main.ts",
    ))
    .unwrap();
    // A target with a DIFFERENT name — must not be picked.
    db.upsert_node(&mk_node(
        "target1",
        NodeKind::Function,
        "somethingElse",
        "src/app/other.ts",
    ))
    .unwrap();

    let written = resolve_imports(&db).unwrap();
    assert_eq!(written, 0);
    assert!(db.edges_from("import1").unwrap().is_empty());
}

#[test]
fn resolve_is_idempotent() {
    let (_tmp, db) = open_db();
    db.upsert_node(&mk_node(
        "import1",
        NodeKind::Import,
        "helper",
        "src/app/main.ts",
    ))
    .unwrap();
    db.upsert_node(&mk_node(
        "target1",
        NodeKind::Function,
        "helper",
        "src/app/helper.ts",
    ))
    .unwrap();

    let first = resolve_imports(&db).unwrap();
    let second = resolve_imports(&db).unwrap();
    assert_eq!(first, 1);
    assert_eq!(second, 0, "second pass must not write duplicate edges");

    let edges = db.edges_from("import1").unwrap();
    assert_eq!(edges.len(), 1);
}
