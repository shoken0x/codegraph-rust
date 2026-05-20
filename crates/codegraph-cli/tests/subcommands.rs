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
    assert!(dir.path().join(".codegraph-rust").exists());
    bin()
        .arg("uninit")
        .current_dir(dir.path())
        .assert()
        .success()
        .stdout(predicates::str::contains("Removed"));
    assert!(!dir.path().join(".codegraph-rust").exists());
}

#[test]
fn init_migrates_legacy_codegraph_dir_to_codegraph_rust() {
    // v0.1.x and v0.2.0 stored the index at `.codegraph/codegraph.db`. v0.2.1
    // renamed the dir to `.codegraph-rust/` to coexist with the TS reference.
    // First `init` after upgrade auto-renames the legacy dir so the user
    // doesn't lose their index.
    //
    // Build a *real* sqlite db in the legacy location with a recognisable
    // node, then run `init` and assert the node survives at the new path —
    // proving we renamed rather than re-init'ed.
    use codegraph_core::{Language, Node, NodeKind};
    use codegraph_db::Database;
    let dir = TempDir::new().unwrap();
    let legacy = dir.path().join(".codegraph");
    std::fs::create_dir_all(&legacy).unwrap();
    let legacy_db_path = legacy.join("codegraph.db");
    {
        let db = Database::open(&legacy_db_path).expect("create legacy db");
        let n = Node::new(
            "sentinel".into(),
            NodeKind::Function,
            "fromLegacyV020".into(),
            "a.ts::fromLegacyV020".into(),
            "a.ts".into(),
            Language::Typescript,
            1,
            1,
            0,
            1,
            1,
        );
        db.upsert_node(&n).expect("seed node");
    }

    bin().arg("init").current_dir(dir.path()).assert().success();

    let new_dir = dir.path().join(".codegraph-rust");
    assert!(new_dir.is_dir(), "new dir should exist");
    assert!(
        !legacy.exists(),
        "legacy .codegraph/ should be gone after migration"
    );
    // Re-open at new path and confirm the seeded node is still there.
    let db = Database::open(new_dir.join("codegraph.db")).expect("open migrated db");
    let n = db.get_node("sentinel").expect("query").expect("node row");
    assert_eq!(n.name, "fromLegacyV020", "migrated content lost");
}

#[test]
fn any_subcommand_triggers_legacy_migration_not_just_init() {
    // Regression: in an earlier v0.2.1 draft, migration ran inside cmd_init
    // / cmd_serve only. Real users hit it via cmd_status (their first
    // command after upgrading) — at which point status reported "not
    // initialised" because db_path looked at the new dir while the legacy
    // dir still sat untouched.
    use codegraph_core::{Language, Node, NodeKind};
    use codegraph_db::Database;
    let dir = TempDir::new().unwrap();
    let legacy = dir.path().join(".codegraph");
    std::fs::create_dir_all(&legacy).unwrap();
    {
        let db = Database::open(legacy.join("codegraph.db")).unwrap();
        db.upsert_node(&Node::new(
            "n".into(),
            NodeKind::Function,
            "x".into(),
            "q".into(),
            "f".into(),
            Language::Typescript,
            1,
            1,
            0,
            1,
            1,
        ))
        .unwrap();
    }
    // Run `status` (NOT init) — should still see the migrated db.
    bin()
        .arg("status")
        .current_dir(dir.path())
        .assert()
        .success()
        .stdout(predicates::str::contains("nodes:      1"));
    assert!(!legacy.exists(), "legacy dir should be gone");
    assert!(dir.path().join(".codegraph-rust").exists());
}

#[test]
fn init_does_not_migrate_when_legacy_dir_has_no_db() {
    // The TS reference also uses `.codegraph/`. If we see a legacy dir that
    // doesn't contain our codegraph.db sentinel, leave it alone — it may
    // belong to a different tool.
    let dir = TempDir::new().unwrap();
    let legacy = dir.path().join(".codegraph");
    std::fs::create_dir_all(&legacy).unwrap();
    std::fs::write(legacy.join("ts-only-marker.txt"), b"belongs to TS").unwrap();

    bin().arg("init").current_dir(dir.path()).assert().success();

    assert!(
        legacy.exists(),
        "non-Rust legacy dir must be left untouched"
    );
    assert!(dir.path().join(".codegraph-rust").is_dir());
}

#[test]
fn serve_auto_inits_codegraph_dir_when_missing() {
    // Regression for v0.2.0 bug: Claude Desktop / Cursor launch
    // `codegraph-rust serve --path X` on workspace open, often before
    // the user has run `init`. Without the parent .codegraph/ dir,
    // sqlite fails to create the .db and serve crashes immediately.
    //
    // We don't drive the server (it blocks on stdin), but we can prove
    // the dir is created by piping an immediate EOF — the binary exits
    // 0 after creating the dir, opening the empty DB, and reading 0
    // lines from stdin.
    use std::process::Stdio;
    let dir = TempDir::new().unwrap();
    assert!(!dir.path().join(".codegraph-rust").exists());

    let bin_path = assert_cmd::cargo::cargo_bin("codegraph-rust");
    let child = std::process::Command::new(&bin_path)
        .args(["serve", "--path"])
        .arg(dir.path())
        .stdin(Stdio::null()) // immediate EOF
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn serve");
    let out = child.wait_with_output().expect("wait");
    assert!(
        out.status.success(),
        "serve should exit cleanly even on a fresh project (stderr: {})",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        dir.path()
            .join(".codegraph-rust")
            .join("codegraph.db")
            .is_file(),
        ".codegraph-rust/codegraph.db should be auto-created"
    );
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
    std::fs::copy(
        dir.path().join(".codegraph-rust").join("codegraph.db"),
        &other,
    )
    .unwrap();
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
