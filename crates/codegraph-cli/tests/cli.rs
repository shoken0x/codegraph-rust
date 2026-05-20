//! End-to-end smoke tests for the codegraph CLI binary.

use assert_cmd::Command;
use std::fs;
use tempfile::TempDir;

fn bin() -> Command {
    Command::cargo_bin("codegraph-rust").unwrap()
}

#[test]
fn init_creates_codegraph_dir_and_db() {
    let dir = TempDir::new().unwrap();
    bin().arg("init").current_dir(dir.path()).assert().success();
    let cg = dir.path().join(".codegraph-rust");
    assert!(cg.is_dir(), ".codegraph-rust/ should exist");
    assert!(
        cg.join("codegraph.db").is_file(),
        "codegraph.db should exist"
    );
}

#[test]
fn init_is_idempotent() {
    let dir = TempDir::new().unwrap();
    bin().arg("init").current_dir(dir.path()).assert().success();
    bin().arg("init").current_dir(dir.path()).assert().success();
}

#[test]
fn index_extracts_typescript_function() {
    let dir = TempDir::new().unwrap();
    fs::write(dir.path().join("a.ts"), "function foo() {}").unwrap();
    bin().arg("init").current_dir(dir.path()).assert().success();
    bin()
        .arg("index")
        .current_dir(dir.path())
        .assert()
        .success()
        .stdout(predicates::str::contains("1 file"))
        .stdout(predicates::str::contains("node"));
}
