//! Integration tests for `OpencodeTarget`.
//!
//! All tests use local mode rooted at a `TempDir` so they never touch
//! the real `$HOME` / `%USERPROFILE%`. Local mode places the opencode
//! config at `<root>/opencode.jsonc` (or `.json`), matching the TS
//! reference's behavior of using `process.cwd()` directly.

use codegraph_installer::targets::opencode::OpencodeTarget;
use codegraph_installer::{
    AgentTarget, FileAction, InstallOptions, Location, MCP_SECTION_END, MCP_SECTION_START,
};
use serde_json::Value;
use std::fs;
use std::path::PathBuf;
use tempfile::TempDir;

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

    fn jsonc(&self) -> PathBuf {
        self.root.join("opencode.jsonc")
    }

    fn json(&self) -> PathBuf {
        self.root.join("opencode.json")
    }

    fn agents_md(&self) -> PathBuf {
        self.root.join("AGENTS.md")
    }
}

fn target_for(fx: &Fixture) -> OpencodeTarget {
    OpencodeTarget::with_local_root(fx.root.clone())
}

#[test]
fn install_creates_jsonc_for_greenfield() {
    let fx = Fixture::new();
    let target = target_for(&fx);

    let result = target
        .install(Location::Local, &fx.opts)
        .expect("install ok");

    assert!(fx.jsonc().exists(), "opencode.jsonc should exist");
    assert!(!fx.json().exists(), "opencode.json must NOT be created");
    assert!(fx.agents_md().exists(), "AGENTS.md should exist");

    // Parse jsonc body (no comments expected on greenfield).
    let body = fs::read_to_string(fx.jsonc()).unwrap();
    let v: Value = serde_json::from_str(&body).expect("greenfield jsonc must be plain JSON");
    assert!(
        v["mcpServers"]["codegraph-rust"].is_object(),
        "codegraph entry must be present, got {v}"
    );

    let actions: Vec<_> = result.files.iter().map(|f| f.action).collect();
    assert!(
        actions.iter().all(|a| matches!(a, FileAction::Created)),
        "all files should be Created on greenfield, got {actions:?}"
    );
}

#[test]
fn install_uses_existing_json_if_jsonc_missing() {
    let fx = Fixture::new();
    fs::write(fx.json(), "{}\n").unwrap();
    let target = target_for(&fx);

    target
        .install(Location::Local, &fx.opts)
        .expect("install ok");

    assert!(fx.json().exists(), "opencode.json must remain target");
    assert!(
        !fx.jsonc().exists(),
        "must NOT create .jsonc when .json already exists"
    );

    let body = fs::read_to_string(fx.json()).unwrap();
    let v: Value = serde_json::from_str(&body).expect("parse .json");
    assert!(v["mcpServers"]["codegraph-rust"].is_object());
}

#[test]
fn install_preserves_leading_comments() {
    let fx = Fixture::new();
    let original = "// my settings\n// keep me\n{}\n";
    fs::write(fx.jsonc(), original).unwrap();
    let target = target_for(&fx);

    target
        .install(Location::Local, &fx.opts)
        .expect("install ok");

    let after = fs::read_to_string(fx.jsonc()).unwrap();
    assert!(
        after.starts_with("// my settings\n// keep me\n"),
        "leading comments must survive, got:\n{after}"
    );

    // And the JSON body below the comments must include our entry.
    let body_start = after.find('{').expect("must have a JSON body");
    let body = &after[body_start..];
    let v: Value = serde_json::from_str(body).expect("body parses as JSON");
    assert!(v["mcpServers"]["codegraph-rust"].is_object());
}

#[test]
fn install_idempotent_unchanged() {
    let fx = Fixture::new();
    let target = target_for(&fx);

    target.install(Location::Local, &fx.opts).expect("first");
    let second = target.install(Location::Local, &fx.opts).expect("second");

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
fn uninstall_preserves_sibling_mcp_servers() {
    let fx = Fixture::new();
    let target = target_for(&fx);

    // Seed jsonc with a sibling MCP server alongside a comment.
    let seed = "// hand-edited\n{\n  \"mcpServers\": {\n    \"othertool\": { \"command\": \"/usr/bin/othertool\", \"args\": [] }\n  }\n}\n";
    fs::write(fx.jsonc(), seed).unwrap();

    target.install(Location::Local, &fx.opts).expect("install");
    target.uninstall(Location::Local).expect("uninstall");

    let after = fs::read_to_string(fx.jsonc()).unwrap();
    let body_start = after.find('{').expect("JSON body present");
    let v: Value = serde_json::from_str(&after[body_start..]).expect("parse body");
    assert!(
        v["mcpServers"]["othertool"].is_object(),
        "sibling must survive uninstall, got {v}"
    );
    assert!(
        v["mcpServers"].get("codegraph-rust").is_none(),
        "codegraph must be removed"
    );
}

#[test]
fn agents_md_marked_section_round_trips() {
    let fx = Fixture::new();
    let target = target_for(&fx);

    // Install creates AGENTS.md with the marked section.
    let first = target.install(Location::Local, &fx.opts).expect("install");
    let agents_first = first
        .files
        .iter()
        .find(|f| f.path == fx.agents_md())
        .expect("agents.md entry in first install");
    assert!(matches!(agents_first.action, FileAction::Created));

    let md = fs::read_to_string(fx.agents_md()).unwrap();
    assert!(md.contains(MCP_SECTION_START));
    assert!(md.contains(MCP_SECTION_END));

    // Re-install should leave AGENTS.md Unchanged.
    let second = target
        .install(Location::Local, &fx.opts)
        .expect("reinstall");
    let agents_second = second
        .files
        .iter()
        .find(|f| f.path == fx.agents_md())
        .expect("agents.md entry in second install");
    assert!(
        matches!(agents_second.action, FileAction::Unchanged),
        "re-install AGENTS.md should be Unchanged, got {:?}",
        agents_second.action
    );

    // Uninstall removes the section.
    target.uninstall(Location::Local).expect("uninstall");
    let md = fs::read_to_string(fx.agents_md()).unwrap();
    assert!(!md.contains(MCP_SECTION_START));
    assert!(!md.contains(MCP_SECTION_END));
}

#[test]
fn detect_reports_configured_after_install() {
    let fx = Fixture::new();
    let target = target_for(&fx);

    target.install(Location::Local, &fx.opts).expect("install");
    let d = target.detect(Location::Local);

    assert!(d.installed, "should report installed");
    assert!(d.already_configured, "should report already_configured");
    assert_eq!(d.config_path.as_deref(), Some(fx.jsonc().as_path()));
}
