//! End-to-end workflow tests: init → index → status → query →
//! affected → doctor, per supported language family.
//!
//! Each test pins the *binary-level* contract: the CLI output shapes
//! that downstream tooling (Claude Code, status bars, regex parsers)
//! depends on. If a print line changes, this file should fail before
//! the change ships.

use predicates::str::contains;

mod common;
use common::{cli, fixture_dir, init_and_index};

#[test]
fn rust_workflow_extract_resolve_callers_impact_explore() {
    let dir = fixture_dir("rust_app");

    // init succeeds and creates the data dir.
    cli().arg("init").current_dir(dir.path()).assert().success();
    assert!(dir.path().join(".codegraph-rust").is_dir());

    // index reports counts and auto-resolves edges (v0.2.4+ behaviour).
    cli()
        .arg("index")
        .current_dir(dir.path())
        .assert()
        .success()
        .stdout(contains("Indexed"))
        .stdout(contains("call edges"));

    // status surfaces the per-kind edge breakdown (v0.3.1 R5).
    cli()
        .arg("status")
        .current_dir(dir.path())
        .assert()
        .success()
        .stdout(contains("files:"))
        .stdout(contains("nodes:"))
        .stdout(contains("edges:"))
        .stdout(contains("calls:"));

    // query for a known function returns at least the matching line.
    cli()
        .args(["query", "compute_total"])
        .current_dir(dir.path())
        .assert()
        .success()
        .stdout(contains("compute_total"));

    // affected by name accepts a bare identifier and returns either
    // a node-count line or the explicit "no callers" message.
    let out = cli()
        .args(["affected", "compute_total"])
        .current_dir(dir.path())
        .assert()
        .success();
    let stdout = String::from_utf8_lossy(&out.get_output().stdout).to_string();
    assert!(
        stdout.contains("affected") || stdout.contains("no callers"),
        "unexpected affected output: {stdout}"
    );

    // doctor prints the binary line + edge breakdown.
    cli()
        .arg("doctor")
        .current_dir(dir.path())
        .assert()
        .success()
        .stdout(contains("binary:"))
        .stdout(contains("calls:"));
}

#[test]
fn python_workflow_extract_resolve_callers_impact() {
    let dir = fixture_dir("python_app");
    init_and_index(dir.path());

    cli()
        .arg("status")
        .current_dir(dir.path())
        .assert()
        .success()
        .stdout(contains("nodes:"));

    cli()
        .args(["query", "compute_total"])
        .current_dir(dir.path())
        .assert()
        .success()
        .stdout(contains("compute_total"));

    cli()
        .args(["query", "Greeter"])
        .current_dir(dir.path())
        .assert()
        .success()
        .stdout(contains("Greeter"));
}

#[test]
fn typescript_workflow_extract_resolve_callers_impact() {
    let dir = fixture_dir("ts_app");
    init_and_index(dir.path());

    cli()
        .arg("status")
        .current_dir(dir.path())
        .assert()
        .success()
        .stdout(contains("nodes:"));

    cli()
        .args(["query", "computeTotal"])
        .current_dir(dir.path())
        .assert()
        .success()
        .stdout(contains("computeTotal"));
}

#[test]
fn resolve_command_reports_edges_per_kind() {
    let dir = fixture_dir("rust_app");
    init_and_index(dir.path());

    cli()
        .arg("resolve")
        .current_dir(dir.path())
        .assert()
        .success()
        .stdout(contains("Imports resolved:"))
        .stdout(contains("Calls resolved:"))
        .stdout(contains("Inheritance resolved:"));
}

#[test]
fn files_lists_indexed_paths() {
    let dir = fixture_dir("rust_app");
    init_and_index(dir.path());

    cli()
        .arg("files")
        .current_dir(dir.path())
        .assert()
        .success()
        .stdout(contains("main.rs"));
}

#[test]
fn context_builds_markdown_for_task() {
    let dir = fixture_dir("rust_app");
    init_and_index(dir.path());

    // The context tokenizer drops English stopwords; we pass an
    // identifier-like token to guarantee a hit. v0.2.5 R1.
    cli()
        .args(["context", "compute_total"])
        .current_dir(dir.path())
        .assert()
        .success()
        .stdout(contains("compute_total"));
}

#[test]
fn sync_one_shot_picks_up_new_file() {
    let dir = fixture_dir("rust_app");
    init_and_index(dir.path());

    // Add a new file and run sync — should report >=1 new/touched.
    std::fs::write(
        dir.path().join("src").join("extra.rs"),
        "fn extra_routine() -> u32 { 42 }\n",
    )
    .unwrap();

    cli()
        .arg("sync")
        .current_dir(dir.path())
        .assert()
        .success()
        .stdout(contains("Sync:"));

    cli()
        .args(["query", "extra_routine"])
        .current_dir(dir.path())
        .assert()
        .success()
        .stdout(contains("extra_routine"));
}

#[test]
fn uninit_removes_data_dir() {
    let dir = fixture_dir("rust_app");
    cli().arg("init").current_dir(dir.path()).assert().success();
    assert!(dir.path().join(".codegraph-rust").is_dir());
    cli()
        .arg("uninit")
        .current_dir(dir.path())
        .assert()
        .success();
    assert!(!dir.path().join(".codegraph-rust").exists());
}
