//! Integration tests for `CodexTarget`.
//!
//! All tests use local mode (cwd-rooted paths) via a tempdir override
//! so they never touch the real $HOME or USERPROFILE.

use codegraph_installer::targets::codex::CodexTarget;
use codegraph_installer::{
    AgentTarget, FileAction, InstallOptions, Location, MCP_SECTION_END, MCP_SECTION_START,
};
use std::fs;
use std::path::{Path, PathBuf};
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

    fn config_toml(&self) -> PathBuf {
        self.root.join(".codex").join("config.toml")
    }

    fn agents_md(&self) -> PathBuf {
        self.root.join(".codex").join("AGENTS.md")
    }
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).expect("read file")
}

#[test]
fn install_creates_config_toml_with_mcp_servers_codegraph() {
    let fx = Fixture::new();
    let target = CodexTarget::with_local_root(fx.root.clone());

    let result = target
        .install(Location::Local, &fx.opts)
        .expect("install ok");

    assert!(fx.config_toml().exists(), "config.toml should exist");
    assert!(fx.agents_md().exists(), "AGENTS.md should exist");

    let s = read(&fx.config_toml());
    assert!(
        s.contains("[mcp_servers.codegraph-rust]"),
        "should contain header; got:\n{s}"
    );

    // Round-trip parse and confirm structure.
    let parsed: toml::Value = toml::from_str(&s).expect("parse toml");
    let entry = parsed
        .get("mcp_servers")
        .and_then(|v| v.get("codegraph-rust"))
        .expect("mcp_servers.codegraph table present");
    assert!(entry.get("command").and_then(|v| v.as_str()).is_some());
    let args = entry.get("args").and_then(|v| v.as_array()).expect("args");
    assert_eq!(args[0].as_str(), Some("serve"));

    assert_eq!(result.files.len(), 2);
    assert!(result
        .files
        .iter()
        .all(|f| matches!(f.action, FileAction::Created)));
}

#[test]
fn install_preserves_sibling_mcp_servers_table() {
    let fx = Fixture::new();
    let target = CodexTarget::with_local_root(fx.root.clone());

    // Seed a sibling table BEFORE install.
    fs::create_dir_all(fx.config_toml().parent().unwrap()).unwrap();
    let seed = "[mcp_servers.other]\ncommand = \"/usr/bin/other\"\nargs = [\"--flag\"]\n";
    fs::write(fx.config_toml(), seed).unwrap();

    target.install(Location::Local, &fx.opts).expect("install");

    let s = read(&fx.config_toml());
    assert!(
        s.contains("[mcp_servers.other]"),
        "sibling table should survive; got:\n{s}"
    );
    assert!(s.contains("[mcp_servers.codegraph-rust]"));

    let parsed: toml::Value = toml::from_str(&s).expect("parse toml");
    assert_eq!(
        parsed["mcp_servers"]["other"]["command"].as_str(),
        Some("/usr/bin/other")
    );
    assert_eq!(
        parsed["mcp_servers"]["other"]["args"][0].as_str(),
        Some("--flag")
    );
}

#[test]
fn install_preserves_comments_in_config_toml() {
    let fx = Fixture::new();
    let target = CodexTarget::with_local_root(fx.root.clone());

    fs::create_dir_all(fx.config_toml().parent().unwrap()).unwrap();
    let seed = "# user comment\n[other]\nkey = \"v\"\n";
    fs::write(fx.config_toml(), seed).unwrap();

    target.install(Location::Local, &fx.opts).expect("install");

    let s = read(&fx.config_toml());
    assert!(
        s.contains("# user comment"),
        "user comment must remain; got:\n{s}"
    );
    assert!(s.contains("[other]"));
    assert!(s.contains("[mcp_servers.codegraph-rust]"));
}

#[test]
fn install_idempotent_unchanged() {
    let fx = Fixture::new();
    let target = CodexTarget::with_local_root(fx.root.clone());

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
fn uninstall_removes_codegraph_table_only() {
    let fx = Fixture::new();
    let target = CodexTarget::with_local_root(fx.root.clone());

    // Seed a sibling, install codegraph, then uninstall.
    fs::create_dir_all(fx.config_toml().parent().unwrap()).unwrap();
    fs::write(
        fx.config_toml(),
        "[mcp_servers.other]\ncommand = \"/x\"\nargs = []\n",
    )
    .unwrap();

    target.install(Location::Local, &fx.opts).expect("install");
    target.uninstall(Location::Local).expect("uninstall");

    let s = read(&fx.config_toml());
    assert!(
        !s.contains("[mcp_servers.codegraph-rust]"),
        "codegraph table should be gone; got:\n{s}"
    );
    assert!(
        s.contains("[mcp_servers.other]"),
        "sibling should survive uninstall; got:\n{s}"
    );

    let parsed: toml::Value = toml::from_str(&s).expect("parse toml");
    assert!(parsed
        .get("mcp_servers")
        .and_then(|v| v.get("codegraph-rust"))
        .is_none());
    assert!(parsed["mcp_servers"]["other"]["command"].as_str().is_some());
}

#[test]
fn install_creates_agents_md_marked_section() {
    let fx = Fixture::new();
    let target = CodexTarget::with_local_root(fx.root.clone());

    target.install(Location::Local, &fx.opts).expect("install");

    let md = read(&fx.agents_md());
    assert!(md.contains(MCP_SECTION_START), "marker start present");
    assert!(md.contains(MCP_SECTION_END), "marker end present");
}

#[test]
fn detect_reports_configured_after_install() {
    let fx = Fixture::new();
    let target = CodexTarget::with_local_root(fx.root.clone());

    let before = target.detect(Location::Local);
    assert!(!before.already_configured);

    target.install(Location::Local, &fx.opts).expect("install");
    let after = target.detect(Location::Local);

    assert!(after.installed, "should report installed");
    assert!(after.already_configured, "should report already_configured");
    assert_eq!(
        after.config_path.as_deref(),
        Some(fx.config_toml().as_path())
    );
}
