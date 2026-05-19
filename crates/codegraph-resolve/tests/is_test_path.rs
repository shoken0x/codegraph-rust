//! Regression coverage for the test-path filter that prevents framework
//! resolvers from false-positiving on string literals inside test fixtures.

use codegraph_core::{Language, Node, NodeKind};
use codegraph_db::Database;
use codegraph_resolve::frameworks::detect_frameworks;
use std::fs;
use tempfile::TempDir;

fn fresh() -> (TempDir, Database) {
    let dir = TempDir::new().unwrap();
    let db = Database::open(dir.path().join("g.db")).unwrap();
    (dir, db)
}

fn rust_node(id: &str, name: &str, file: &str) -> Node {
    Node::new(
        id.into(),
        NodeKind::Function,
        name.into(),
        format!("{file}::{name}"),
        file.into(),
        Language::Rust,
        1,
        2,
        0,
        1,
        1,
    )
}

#[test]
fn framework_string_in_tests_directory_does_not_trigger_detect() {
    let (dir, db) = fresh();
    let tests_dir = dir.path().join("tests");
    fs::create_dir_all(&tests_dir).unwrap();
    let fixture = tests_dir.join("seed.rs");
    fs::write(
        &fixture,
        r#"use actix_web::HttpResponse;

#[get("/users")]
fn h() {}
"#,
    )
    .unwrap();
    db.upsert_node(&rust_node("h", "h", fixture.to_string_lossy().as_ref()))
        .unwrap();

    let detected: Vec<&'static str> = detect_frameworks(&db).iter().map(|r| r.name()).collect();
    assert!(
        !detected.contains(&"actix"),
        "actix should not be detected from a fixture in tests/, got {detected:?}"
    );
}

#[test]
fn framework_string_in_real_source_still_triggers_detect() {
    let (dir, db) = fresh();
    // Place the file outside any test-flavoured directory.
    let src = dir.path().join("src").join("main.rs");
    fs::create_dir_all(src.parent().unwrap()).unwrap();
    fs::write(
        &src,
        r#"use actix_web::HttpResponse;

#[get("/api/users")]
fn handler() {}
"#,
    )
    .unwrap();
    db.upsert_node(&rust_node(
        "handler",
        "handler",
        src.to_string_lossy().as_ref(),
    ))
    .unwrap();

    let detected: Vec<&'static str> = detect_frameworks(&db).iter().map(|r| r.name()).collect();
    assert!(
        detected.contains(&"actix"),
        "actix should still be detected from src/main.rs, got {detected:?}"
    );
}

#[test]
fn resolver_does_not_self_detect_from_its_own_module_source() {
    // Regression: actix.rs / axum.rs etc. mention their marker strings
    // in module docs and string literals. Earlier versions of the
    // marker check matched those, so any Rust codebase that happened to
    // contain a framework resolver's source code self-detected. Build a
    // fake project that mirrors how the resolver would look at its own
    // source and confirm no framework is detected.
    let (dir, db) = fresh();
    let src = dir.path().join("src").join("axum_resolver.rs");
    fs::create_dir_all(src.parent().unwrap()).unwrap();
    fs::write(
        &src,
        // This is a slice of the real axum resolver — module-doc
        // comments plus a marker line that's a *string literal* in
        // the matcher. Real axum users would also have `use axum...`
        // somewhere; this fake project deliberately does not.
        r#"//! Detection: source mentions `use axum` or `axum::Router`.
fn has_axum_marker(src: &str) -> bool {
    src.contains("axum::Router")
}
"#,
    )
    .unwrap();
    db.upsert_node(&rust_node("h", "h", src.to_string_lossy().as_ref()))
        .unwrap();

    let detected: Vec<&'static str> = detect_frameworks(&db).iter().map(|r| r.name()).collect();
    assert!(
        !detected.contains(&"axum"),
        "axum must not self-detect from a file that only mentions the marker in comments / string literals, got {detected:?}"
    );
}

#[test]
fn underscore_test_filename_does_not_trigger_detect() {
    let (dir, db) = fresh();
    let bench = dir.path().join("bench_test.rs");
    fs::write(&bench, "use axum::Router;\n").unwrap();
    db.upsert_node(&rust_node("h", "h", bench.to_string_lossy().as_ref()))
        .unwrap();

    let detected: Vec<&'static str> = detect_frameworks(&db).iter().map(|r| r.name()).collect();
    assert!(
        !detected.contains(&"axum"),
        "axum should not be detected from *_test.rs filename, got {detected:?}"
    );
}
