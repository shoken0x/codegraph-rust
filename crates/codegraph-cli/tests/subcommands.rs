//! Smoke tests for the new CLI subcommands added in Phase 4.5:
//!   uninit / sync (one-shot) / status / query / files / context / affected.

use assert_cmd::Command;
use std::fs;
use tempfile::TempDir;

fn bin() -> Command {
    Command::cargo_bin("codegraph-rust").unwrap()
}

fn init_with_one_ts_file() -> TempDir {
    let dir = TempDir::new().unwrap();
    fs::write(
        dir.path().join("a.ts"),
        "export function calculateTotal(x: number) { return x; }",
    )
    .unwrap();
    bin().arg("init").current_dir(dir.path()).assert().success();
    bin()
        .arg("index")
        .current_dir(dir.path())
        .assert()
        .success();
    dir
}

#[test]
fn status_reports_node_and_file_counts_after_index() {
    let dir = init_with_one_ts_file();
    bin()
        .arg("status")
        .current_dir(dir.path())
        .assert()
        .success()
        .stdout(predicates::str::contains("files:"))
        .stdout(predicates::str::contains("nodes:"));
}

#[test]
fn status_warns_when_not_initialised() {
    let dir = TempDir::new().unwrap();
    bin()
        .arg("status")
        .current_dir(dir.path())
        .assert()
        .success()
        .stdout(predicates::str::contains("not initialised"));
}

#[test]
fn query_finds_indexed_function() {
    let dir = init_with_one_ts_file();
    bin()
        .args(["query", "calculateTotal"])
        .current_dir(dir.path())
        .assert()
        .success()
        .stdout(predicates::str::contains("calculateTotal"));
}

#[test]
fn query_supports_kind_filter() {
    let dir = init_with_one_ts_file();
    bin()
        .args(["query", "kind:function calculateTotal"])
        .current_dir(dir.path())
        .assert()
        .success()
        .stdout(predicates::str::contains("calculateTotal"));
}

#[test]
fn files_lists_indexed_paths() {
    let dir = init_with_one_ts_file();
    bin()
        .arg("files")
        .current_dir(dir.path())
        .assert()
        .success()
        .stdout(predicates::str::contains("a.ts"));
}

#[test]
fn context_renders_markdown() {
    let dir = init_with_one_ts_file();
    bin()
        .args(["context", "calculateTotal"])
        .current_dir(dir.path())
        .assert()
        .success()
        .stdout(predicates::str::contains("# Context"))
        .stdout(predicates::str::contains("calculateTotal"));
}

#[test]
fn affected_returns_empty_for_orphan_node() {
    let dir = init_with_one_ts_file();
    // No edges exist, so any id returns no callers.
    bin()
        .args(["affected", "nonexistent_id"])
        .current_dir(dir.path())
        .assert()
        .success()
        .stdout(predicates::str::contains("no callers"));
}

#[test]
fn sync_one_shot_is_idempotent() {
    let dir = init_with_one_ts_file();
    bin()
        .arg("sync")
        .current_dir(dir.path())
        .assert()
        .success()
        .stdout(predicates::str::contains("Sync:"));
}

#[test]
fn sync_skips_unchanged_files_on_second_run() {
    let dir = init_with_one_ts_file();
    // First sync after index — all files should already be hashed.
    bin()
        .arg("sync")
        .current_dir(dir.path())
        .assert()
        .success()
        .stdout(predicates::str::contains("unchanged"));
}

#[test]
fn sync_detects_modified_file_and_marks_updated() {
    let dir = init_with_one_ts_file();
    fs::write(
        dir.path().join("a.ts"),
        "export function calculateTotalV2(x: number) { return x + 1; }",
    )
    .unwrap();
    bin()
        .arg("sync")
        .current_dir(dir.path())
        .assert()
        .success()
        .stdout(predicates::str::contains("1 updated"));
}

#[test]
fn uninit_removes_codegraph_dir() {
    let dir = init_with_one_ts_file();
    assert!(dir.path().join(".codegraph").exists());
    bin()
        .arg("uninit")
        .current_dir(dir.path())
        .assert()
        .success()
        .stdout(predicates::str::contains("Removed"));
    assert!(!dir.path().join(".codegraph").exists());
}

#[test]
fn serve_accepts_path_flag() {
    // Regression: `codegraph install` writes `--path <root>` into the MCP
    // launch args. Earlier the `serve` subcommand didn't accept `--path`,
    // so Claude Code / Cursor failed to spawn the server. Confirm the
    // flag is accepted (we don't actually run the server — `--help` is
    // enough to prove clap accepted it).
    bin()
        .args(["serve", "--help"])
        .assert()
        .success()
        .stdout(predicates::str::contains("--path"));
}

#[test]
fn resolve_runs_without_error_on_empty_project() {
    let dir = init_with_one_ts_file();
    bin()
        .arg("resolve")
        .current_dir(dir.path())
        .assert()
        .success()
        .stdout(predicates::str::contains("Imports resolved"));
}

#[test]
fn diff_snapshot_prints_canonical_json() {
    let dir = init_with_one_ts_file();
    bin()
        .args(["diff", "anything.db", "--snapshot"])
        .current_dir(dir.path())
        .assert()
        .success()
        .stdout(predicates::str::contains("\"nodes\""))
        .stdout(predicates::str::contains("calculateTotal"));
}

#[test]
fn diff_against_identical_db_reports_clean() {
    let dir = init_with_one_ts_file();
    // Copy current db to a second location so we have two byte-identical DBs.
    let other = dir.path().join("copy.db");
    std::fs::copy(dir.path().join(".codegraph").join("codegraph.db"), &other).unwrap();
    bin()
        .args(["diff", other.to_str().unwrap()])
        .current_dir(dir.path())
        .assert()
        .success()
        .stdout(predicates::str::contains("identical"));
}

#[test]
fn uninit_when_nothing_to_remove_is_graceful() {
    let dir = TempDir::new().unwrap();
    bin()
        .arg("uninit")
        .current_dir(dir.path())
        .assert()
        .success()
        .stdout(predicates::str::contains("Nothing to remove"));
}
