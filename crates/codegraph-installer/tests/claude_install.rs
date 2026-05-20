//! Integration tests for `ClaudeTarget`.
//!
//! All tests use local mode (cwd-rooted paths) via `InstallOptions::project_root`
//! and a per-test `TempDir`, so they never touch the real $HOME or USERPROFILE.

use codegraph_installer::targets::claude::ClaudeTarget;
use codegraph_installer::{
    AgentTarget, FileAction, InstallOptions, Location, MCP_SECTION_END, MCP_SECTION_START,
};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

/// Test fixture: a tempdir acting as the project root + the matching
/// install options pointing at a fake binary inside it.
struct Fixture {
    _tmp: TempDir,
    root: PathBuf,
    opts: InstallOptions,
}

impl Fixture {
    fn new() -> Self {
        let tmp = TempDir::new().expect("create tempdir");
        let root = tmp.path().to_path_buf();
        let binary = root.join("codegraph.exe");
        fs::write(&binary, b"").expect("create fake binary");
        let opts = InstallOptions {
            binary_path: binary,
            project_root: Some(root.clone()),
        };
        Self {
            _tmp: tmp,
            root,
            opts,
        }
    }

    fn claude_json(&self) -> PathBuf {
        self.root.join(".claude.json")
    }

    fn claude_md(&self) -> PathBuf {
        self.root.join(".claude").join("CLAUDE.md")
    }
}

fn read_json(path: &Path) -> Value {
    let s = fs::read_to_string(path).expect("read json");
    serde_json::from_str(&s).expect("parse json")
}

#[test]
fn install_local_creates_claude_json_and_md() {
    let fx = Fixture::new();
    let target = ClaudeTarget::with_local_root(fx.root.clone());

    let result = target
        .install(Location::Local, &fx.opts)
        .expect("install ok");

    assert!(fx.claude_json().exists(), ".claude.json should exist");
    assert!(fx.claude_md().exists(), "CLAUDE.md should exist");

    let v = read_json(&fx.claude_json());
    assert!(
        v["mcpServers"]["codegraph-rust"].is_object(),
        "codegraph MCP server entry should be present, got {v}"
    );

    let md = fs::read_to_string(fx.claude_md()).expect("read CLAUDE.md");
    assert!(md.contains(MCP_SECTION_START));
    assert!(md.contains(MCP_SECTION_END));

    // Both files should report Created on a fresh install.
    let actions: Vec<_> = result.files.iter().map(|f| f.action).collect();
    assert!(actions.iter().all(|a| matches!(a, FileAction::Created)));
}

#[test]
fn install_local_is_idempotent_returns_unchanged_on_second_run() {
    let fx = Fixture::new();
    let target = ClaudeTarget::with_local_root(fx.root.clone());

    target
        .install(Location::Local, &fx.opts)
        .expect("first install");
    let second = target
        .install(Location::Local, &fx.opts)
        .expect("second install");

    assert!(
        second
            .files
            .iter()
            .all(|f| matches!(f.action, FileAction::Unchanged)),
        "second install should be Unchanged, got {:?}",
        second.files
    );
}

#[test]
fn install_then_uninstall_removes_codegraph_section_only() {
    let fx = Fixture::new();
    let target = ClaudeTarget::with_local_root(fx.root.clone());

    target.install(Location::Local, &fx.opts).expect("install");
    target.uninstall(Location::Local).expect("uninstall");

    // .claude.json should no longer have codegraph entry.
    let v = read_json(&fx.claude_json());
    assert!(
        v.get("mcpServers")
            .and_then(|s| s.get("codegraph-rust"))
            .is_none(),
        "codegraph entry must be gone"
    );

    // CLAUDE.md should have its marked section gone.
    let md = fs::read_to_string(fx.claude_md()).expect("read CLAUDE.md");
    assert!(!md.contains(MCP_SECTION_START));
    assert!(!md.contains(MCP_SECTION_END));
}

#[test]
fn uninstall_preserves_sibling_mcp_servers() {
    let fx = Fixture::new();
    let target = ClaudeTarget::with_local_root(fx.root.clone());

    // Seed file with a sibling MCP server.
    let seed = json!({
        "mcpServers": {
            "othertool": { "command": "/usr/bin/othertool", "args": [] }
        }
    });
    fs::write(
        fx.claude_json(),
        serde_json::to_string_pretty(&seed).unwrap() + "\n",
    )
    .unwrap();

    target.install(Location::Local, &fx.opts).expect("install");
    target.uninstall(Location::Local).expect("uninstall");

    let v = read_json(&fx.claude_json());
    assert!(
        v["mcpServers"]["othertool"].is_object(),
        "sibling MCP server should survive uninstall, got {v}"
    );
    assert!(v["mcpServers"].get("codegraph-rust").is_none());
}

#[test]
fn detect_reports_configured_after_install() {
    let fx = Fixture::new();
    let target = ClaudeTarget::with_local_root(fx.root.clone());

    target.install(Location::Local, &fx.opts).expect("install");
    let d = target.detect(Location::Local);

    assert!(d.installed, "should report installed");
    assert!(d.already_configured, "should report already_configured");
    assert_eq!(d.config_path.as_deref(), Some(fx.claude_json().as_path()));
}

#[test]
fn detect_reports_not_configured_when_section_absent() {
    let fx = Fixture::new();
    let target = ClaudeTarget::with_local_root(fx.root.clone());

    // No install yet.
    let d = target.detect(Location::Local);
    assert!(!d.already_configured);

    // File exists but no codegraph entry.
    fs::write(fx.claude_json(), "{}\n").unwrap();
    let d = target.detect(Location::Local);
    assert!(d.installed, "file exists => installed");
    assert!(!d.already_configured, "no codegraph key => not configured");
}
