use codegraph_core::{Language, Node, NodeKind};
use codegraph_db::Database;
use codegraph_resolve::NameMatcher;
use tempfile::TempDir;

fn mk_node(id: &str, name: &str, file: &str) -> Node {
    Node::new(
        id.to_string(),
        NodeKind::Function,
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
fn prefers_same_directory_match() {
    let (_tmp, db) = open_db();
    db.upsert_node(&mk_node("near", "foo", "src/feature/util.ts"))
        .unwrap();
    db.upsert_node(&mk_node("far", "foo", "vendor/thirdparty/util.ts"))
        .unwrap();

    let matcher = NameMatcher::new(&db);
    let results = matcher.find("src/feature/caller.ts", "foo", 2).unwrap();
    assert_eq!(results.len(), 2);
    assert_eq!(results[0].node.id, "near");
}

#[test]
fn falls_back_to_any_file_match() {
    let (_tmp, db) = open_db();
    db.upsert_node(&mk_node("elsewhere", "Widget", "vendor/lib/widget.ts"))
        .unwrap();

    let matcher = NameMatcher::new(&db);
    let results = matcher.find("app/components/page.ts", "Widget", 5).unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].node.id, "elsewhere");
}

#[test]
fn returns_empty_for_unknown_name() {
    let (_tmp, db) = open_db();
    db.upsert_node(&mk_node("a", "foo", "src/a.ts")).unwrap();

    let matcher = NameMatcher::new(&db);
    let results = matcher.find("src/caller.ts", "doesnotexist", 5).unwrap();
    assert!(results.is_empty());
}
