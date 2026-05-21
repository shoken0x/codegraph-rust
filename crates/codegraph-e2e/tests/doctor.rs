//! `doctor` subcommand surface coverage.

use predicates::str::contains;

mod common;
use common::{cli, empty_tmp, fixture_dir, init_and_index};

#[test]
fn doctor_reports_all_sections_on_indexed_project() {
    let dir = fixture_dir("rust_app");
    init_and_index(dir.path());
    cli()
        .arg("doctor")
        .current_dir(dir.path())
        .assert()
        .success()
        .stdout(contains("doctor"))
        .stdout(contains("binary:"))
        .stdout(contains("data dir:"))
        .stdout(contains("db opens"))
        .stdout(contains("files:"))
        .stdout(contains("nodes:"))
        .stdout(contains("edges:"))
        // Per-kind breakdown — at minimum the rust fixture has calls.
        .stdout(contains("calls:"))
        .stdout(contains("MCP wiring:"));
}

#[test]
fn doctor_on_empty_dir_does_not_panic() {
    let dir = empty_tmp();
    // No init — exercises the `data dir missing` branch.
    cli()
        .arg("doctor")
        .current_dir(dir.path())
        .assert()
        .success()
        .stdout(contains("data dir missing"));
}

#[test]
fn doctor_on_initialised_but_unindexed_warns_no_nodes() {
    let dir = empty_tmp();
    cli().arg("init").current_dir(dir.path()).assert().success();
    cli()
        .arg("doctor")
        .current_dir(dir.path())
        .assert()
        .success()
        // v0.3.5: warn instead of silently rendering 0/0/0.
        .stdout(contains("no nodes"));
}
