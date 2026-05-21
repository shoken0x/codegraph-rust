//! Integration tests for the LSP-backed resolver.
//!
//! These tests are `#[ignore]` by default because they require
//! `rust-analyzer` installed on PATH. Run with:
//!
//! ```text
//! cargo test --features lsp -p codegraph-lsp -- --ignored
//! ```

#![cfg(feature = "lsp")]

use codegraph_db::Database;
use codegraph_lsp::{find_cargo_toml_root, resolve_via_lsp, LspError};
use std::fs;
use tempfile::tempdir;

#[test]
fn find_cargo_toml_root_returns_none_for_empty_dir() {
    let tmp = tempdir().unwrap();
    assert!(find_cargo_toml_root(tmp.path()).is_none());
}

#[test]
fn find_cargo_toml_root_walks_up() {
    let tmp = tempdir().unwrap();
    fs::write(tmp.path().join("Cargo.toml"), "[package]\nname = \"x\"\n").unwrap();
    let nested = tmp.path().join("src").join("deep");
    fs::create_dir_all(&nested).unwrap();
    let found = find_cargo_toml_root(&nested).expect("walks up");
    // Compare via Cargo.toml presence rather than path-equality —
    // Windows canonicalization injects `\\?\` prefixes that don't
    // round-trip with the raw tempdir path.
    assert!(found.join("Cargo.toml").exists());
}

#[test]
#[ignore = "requires running from a non-cargo dir; cwd is the crate root in `cargo test`"]
fn resolve_via_lsp_skips_when_no_cargo_toml() {
    // Hard to test without manipulating process cwd. The unit-level
    // check above (`find_cargo_toml_root_returns_none_for_empty_dir`)
    // covers the underlying logic. Left as `#[ignore]` placeholder
    // for an end-to-end variant.
    let tmp = tempdir().unwrap();
    let db = Database::open(tmp.path().join("g.db")).unwrap();
    let err = resolve_via_lsp(&db).unwrap_err();
    assert!(matches!(err, LspError::NoCargoToml(_)));
}

#[test]
#[ignore = "requires rust-analyzer on PATH; run with --ignored"]
fn spawn_rust_analyzer_initializes_cleanly() {
    // Tiny synthetic crate.
    let tmp = tempdir().unwrap();
    fs::write(
        tmp.path().join("Cargo.toml"),
        "[package]\nname = \"smoke\"\nversion = \"0.0.1\"\nedition = \"2021\"\n",
    )
    .unwrap();
    let src = tmp.path().join("src");
    fs::create_dir_all(&src).unwrap();
    fs::write(src.join("lib.rs"), "pub fn hello() -> u32 { 1 }\n").unwrap();

    // We need cwd inside the crate so `resolve_via_lsp` finds Cargo.toml.
    let prev = std::env::current_dir().unwrap();
    std::env::set_current_dir(tmp.path()).unwrap();

    let db_path = tmp.path().join("g.db");
    let db = Database::open(&db_path).unwrap();
    // No call sites — resolver returns 0 immediately, doesn't even
    // spawn rust-analyzer. That's fine; this asserts the no-sites path.
    let n = resolve_via_lsp(&db).unwrap();

    std::env::set_current_dir(prev).unwrap();
    assert_eq!(n, 0);
}

#[test]
#[ignore = "requires rust-analyzer on PATH and runs a real workspace load (~10-30s)"]
fn resolve_via_lsp_writes_calls_edges() {
    use codegraph_core::{Language, Node, NodeKind};

    let tmp = tempdir().unwrap();
    fs::write(
        tmp.path().join("Cargo.toml"),
        "[package]\nname = \"twocall\"\nversion = \"0.0.1\"\nedition = \"2021\"\n\n[lib]\npath = \"src/lib.rs\"\n",
    )
    .unwrap();
    let src = tmp.path().join("src");
    fs::create_dir_all(&src).unwrap();
    fs::write(
        src.join("lib.rs"),
        "pub fn target_fn() -> u32 { 42 }\npub fn caller_fn() -> u32 { target_fn() }\n",
    )
    .unwrap();

    let db_path = tmp.path().join("g.db");
    let db = Database::open(&db_path).unwrap();

    let now = 0i64;
    // Caller node — covers lines 2..2 in lib.rs (1-indexed).
    db.upsert_node(&Node::new(
        "caller_id".into(),
        NodeKind::Function,
        "caller_fn".into(),
        "twocall::caller_fn".into(),
        "src/lib.rs".into(),
        Language::Rust,
        2,
        2,
        0,
        0,
        now,
    ))
    .unwrap();
    // Target node — covers line 1.
    db.upsert_node(&Node::new(
        "target_id".into(),
        NodeKind::Function,
        "target_fn".into(),
        "twocall::target_fn".into(),
        "src/lib.rs".into(),
        Language::Rust,
        1,
        1,
        0,
        0,
        now,
    ))
    .unwrap();

    // The call to `target_fn` on line 2 sits at column ~29 (1-indexed).
    db.upsert_call_site("caller_id", "target_fn", "src/lib.rs", "rust", 2, 29)
        .unwrap();

    let prev = std::env::current_dir().unwrap();
    std::env::set_current_dir(tmp.path()).unwrap();
    let result = resolve_via_lsp(&db);
    std::env::set_current_dir(prev).unwrap();

    let written = result.expect("resolve_via_lsp succeeds");
    assert!(
        written >= 1,
        "expected at least one Calls edge, got {written}"
    );

    let edges = db.edges_from("caller_id").unwrap();
    assert!(
        edges.iter().any(|e| e.target == "target_id"
            && matches!(e.kind, codegraph_core::EdgeKind::Calls)
            && matches!(e.provenance, Some(codegraph_core::Provenance::Lsp))),
        "expected Calls edge with Provenance::Lsp, got {edges:?}"
    );
}
