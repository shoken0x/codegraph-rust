//! Wire-compat smoke against a known-good TS-produced DB.
//!
//! If `tests/fixtures/wire_compat/ts_produced.db` exists we run
//! `codegraph-rust diff` against it and assert exit 0. If it doesn't
//! exist we emit a skip note — checking in a binary DB is the parent
//! repo's call.

use std::path::PathBuf;

mod common;
use common::{cli, fixture_dir, init_and_index};

fn ts_db_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("wire_compat")
        .join("ts_produced.db")
}

#[test]
fn diff_against_ts_produced_db_when_available() {
    let ts_db = ts_db_path();
    if !ts_db.exists() {
        eprintln!(
            "skipping wire_compat: no fixture at {}. \
             Drop a TS-produced codegraph.db there to enable this test.",
            ts_db.display()
        );
        return;
    }
    let dir = fixture_dir("ts_app");
    init_and_index(dir.path());
    cli()
        .args(["diff"])
        .arg(&ts_db)
        .current_dir(dir.path())
        .assert()
        // Exit 0 only on identical; this is the contract documented
        // on the `Diff` subcommand. If we drift the diff output is
        // surfaced too.
        .success();
}

#[test]
fn snapshot_command_emits_valid_json() {
    // `diff --snapshot` prints canonical JSON regardless of whether
    // the TS DB is on disk, so this part of the wire-compat surface
    // is always testable.
    let dir = fixture_dir("rust_app");
    init_and_index(dir.path());
    let out = cli()
        .args(["diff", "ignored-path", "--snapshot"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "snapshot should ignore the `other` arg and succeed; stderr:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    let _: serde_json::Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|e| panic!("snapshot stdout is not JSON ({e}):\n{stdout}"));
}
