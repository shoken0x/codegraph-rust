//! Polyglot fixture: prove that mixing Rust + Python + TS in one
//! project doesn't trip the indexer, the per-language ignores, or
//! the resolver passes.

use predicates::str::contains;

mod common;
use common::{cli, fixture_dir};

#[test]
fn polyglot_project_indexes_all_three_languages() {
    let dir = fixture_dir("polyglot");
    cli().arg("init").current_dir(dir.path()).assert().success();
    cli()
        .arg("index")
        .current_dir(dir.path())
        .assert()
        .success();

    cli()
        .arg("files")
        .current_dir(dir.path())
        .assert()
        .success()
        .stdout(contains("lib.rs"))
        .stdout(contains("shared_routine.py"))
        .stdout(contains("client.ts"));
}

#[test]
fn polyglot_query_resolves_same_name_across_languages() {
    let dir = fixture_dir("polyglot");
    cli().arg("init").current_dir(dir.path()).assert().success();
    cli()
        .arg("index")
        .current_dir(dir.path())
        .assert()
        .success();

    // The Rust + Python definitions share the name `shared_routine`.
    // FTS5 should match both (case-insensitive prefix), proving the
    // search index is language-agnostic.
    let out = cli()
        .args(["query", "shared_routine"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("lib.rs") && stdout.contains("shared_routine.py"),
        "expected hits from both languages; got:\n{stdout}"
    );
}

#[test]
fn polyglot_resolve_pass_completes_without_error() {
    let dir = fixture_dir("polyglot");
    cli().arg("init").current_dir(dir.path()).assert().success();
    cli()
        .arg("index")
        .current_dir(dir.path())
        .assert()
        .success();
    cli()
        .arg("resolve")
        .current_dir(dir.path())
        .assert()
        .success()
        .stdout(contains("Imports resolved:"));
}
