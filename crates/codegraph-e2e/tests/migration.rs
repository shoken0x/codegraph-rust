//! Legacy `.codegraph/` → `.codegraph-rust/` migration coverage.
//!
//! The migration fires from `main()` on every subcommand and is
//! idempotent. We seed a temp project with a populated v0.1/v0.2.0
//! style `.codegraph/codegraph.db` and run a benign command (`status`)
//! to trigger the rename.

use predicates::str::contains;

mod common;
use common::{cli, empty_tmp};

#[test]
fn legacy_codegraph_dir_renamed_on_first_run() {
    let dir = empty_tmp();

    // Seed: create the legacy dir with a *real* DB by running init in
    // a sibling temp dir, then copy the produced db across. Cheaper
    // than wiring Database::open directly and keeps the test free of
    // any non-dev-dependency on codegraph-db.
    let seed = empty_tmp();
    cli()
        .arg("init")
        .current_dir(seed.path())
        .assert()
        .success();
    let real_db = seed.path().join(".codegraph-rust").join("codegraph.db");
    assert!(real_db.exists(), "init should have produced a db");

    let legacy = dir.path().join(".codegraph");
    std::fs::create_dir_all(&legacy).unwrap();
    std::fs::copy(&real_db, legacy.join("codegraph.db")).unwrap();
    assert!(!dir.path().join(".codegraph-rust").exists());

    // Trigger the migration via any subcommand (status is read-only +
    // safe). The rename message goes to stderr.
    let out = cli()
        .arg("status")
        .current_dir(dir.path())
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);

    assert!(
        dir.path().join(".codegraph-rust").is_dir(),
        ".codegraph/ should have been renamed to .codegraph-rust/"
    );
    assert!(
        !dir.path().join(".codegraph").exists(),
        "old .codegraph/ should be gone after rename"
    );
    assert!(
        dir.path()
            .join(".codegraph-rust")
            .join("codegraph.db")
            .exists(),
        "db content should be preserved after rename"
    );
    assert!(
        stderr.contains("migrated"),
        "expected migration notice on stderr, got:\n{stderr}"
    );
}

#[test]
fn migration_skipped_when_new_dir_already_present() {
    // If both dirs exist (e.g. the user re-installed and TS owns the
    // legacy `.codegraph/`), we MUST leave the legacy dir alone.
    let dir = empty_tmp();
    cli().arg("init").current_dir(dir.path()).assert().success();
    std::fs::create_dir_all(dir.path().join(".codegraph")).unwrap();
    std::fs::write(
        dir.path().join(".codegraph").join("codegraph.db"),
        b"opaque",
    )
    .unwrap();

    cli()
        .arg("status")
        .current_dir(dir.path())
        .assert()
        .success();

    assert!(
        dir.path().join(".codegraph").is_dir(),
        "legacy dir must survive when new dir already exists"
    );
    assert!(dir.path().join(".codegraph-rust").is_dir());
}

#[test]
fn migration_skipped_when_legacy_dir_has_no_codegraph_db() {
    // Legacy dir without our db file is presumed to be someone else's
    // (could be a `.codegraph/` from the TS implementation that the
    // user is also running). We must not touch it.
    let dir = empty_tmp();
    std::fs::create_dir_all(dir.path().join(".codegraph")).unwrap();
    std::fs::write(dir.path().join(".codegraph").join("README.md"), b"not ours").unwrap();

    cli().arg("init").current_dir(dir.path()).assert().success();

    assert!(dir.path().join(".codegraph").is_dir());
    assert!(
        dir.path().join(".codegraph").join("README.md").exists(),
        "non-db contents must survive"
    );
    assert!(dir.path().join(".codegraph-rust").is_dir());
}

#[test]
fn doctor_warns_about_orphan_legacy_dir() {
    // If only `.codegraph/` exists but it doesn't have a db (so the
    // migration skips it) AND there's no `.codegraph-rust/`, doctor
    // should call this out.
    let dir = empty_tmp();
    std::fs::create_dir_all(dir.path().join(".codegraph")).unwrap();
    std::fs::write(dir.path().join(".codegraph").join("README.md"), b"not ours").unwrap();

    cli()
        .arg("doctor")
        .current_dir(dir.path())
        .assert()
        .success()
        .stdout(contains("legacy `.codegraph/`"));
}
