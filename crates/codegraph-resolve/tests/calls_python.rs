//! End-to-end Calls-edge resolution for Python.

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

fn index_python(db: &Database, path: &str, src: &str) {
    let result = extract_source(ExtractInput {
        path,
        source: src,
        language: codegraph_core::Language::Python,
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
            "python",
            cs.start_line,
            cs.start_column,
        )
        .unwrap();
    }
}

#[test]
fn python_resolves_cross_file_function_call() {
    let (_tmp, db) = open_db();
    index_python(&db, "app/caller.py", "def alpha():\n    beta()\n");
    index_python(&db, "app/callee.py", "def beta():\n    pass\n");

    resolve_calls(&db).unwrap();

    let alpha = codegraph_extract::node_id("app/caller.py", "app/caller.py::alpha");
    let beta = codegraph_extract::node_id("app/callee.py", "app/callee.py::beta");
    let q = GraphQuery::new(&db);
    assert!(
        q.callers(&beta).unwrap().contains(&alpha),
        "alpha should call beta"
    );
}

#[test]
fn python_method_attribute_call_resolves() {
    let (_tmp, db) = open_db();
    let src = "class T:\n    def helper(self):\n        pass\n    def drive(self):\n        self.helper()\n";
    index_python(&db, "app/t.py", src);
    resolve_calls(&db).unwrap();

    let drive = codegraph_extract::node_id("app/t.py", "app/t.py::T.drive");
    let helper = codegraph_extract::node_id("app/t.py", "app/t.py::T.helper");
    let q = GraphQuery::new(&db);
    assert!(
        q.callees(&drive).unwrap().contains(&helper),
        "drive should call helper"
    );
}

#[test]
fn python_unresolvable_call_writes_no_edge() {
    let (_tmp, db) = open_db();
    index_python(
        &db,
        "app/caller.py",
        "def alpha():\n    some_missing_thing()\n",
    );
    let edges = resolve_calls(&db).unwrap();
    assert_eq!(edges, 0);
}
