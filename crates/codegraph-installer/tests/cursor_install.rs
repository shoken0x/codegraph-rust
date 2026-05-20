//! Integration tests for `CursorTarget`.
//!
//! All tests run in local mode against a `TempDir` so they never touch the
//! real `~/.cursor`. The Cursor target exposes `with_local_root` for this.

use codegraph_installer::targets::cursor::CursorTarget;
use codegraph_installer::{AgentTarget, FileAction, InstallOptions, Location};
use serde_json::{json, Value};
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

    fn mcp_json(&self) -> PathBuf {
        self.root.join(".cursor").join("mcp.json")
    }

    fn rules_mdc(&self) -> PathBuf {
        self.root
            .join(".cursor")
            .join("rules")
            .join("codegraph.mdc")
    }
}

fn read_json(path: &Path) -> Value {
    let s = fs::read_to_string(path).expect("read json");
    serde_json::from_str(&s).expect("parse json")
}

#[test]
fn local_install_writes_mcp_json_with_path_arg() {
    let fx = Fixture::new();
    let target = CursorTarget::with_local_root(fx.root.clone());

    target
        .install(Location::Local, &fx.opts)
        .expect("install ok");

    let v = read_json(&fx.mcp_json());
    let args = v["mcpServers"]["codegraph-rust"]["args"]
        .as_array()
        .expect("args array");
    let strs: Vec<&str> = args.iter().map(|a| a.as_str().unwrap()).collect();
    let idx = strs
        .iter()
        .position(|a| *a == "--path")
        .expect("--path present");
    let val = strs.get(idx + 1).expect("--path value present");
    let expected = fx.root.to_string_lossy();
    assert_eq!(
        *val,
        expected.as_ref(),
        "--path value should be absolute project root"
    );
}

#[test]
fn global_install_uses_workspace_folder_placeholder() {
    let fx = Fixture::new();
    let target = CursorTarget::with_local_root(fx.root.clone());
    // Use opts without project_root override so build picks the placeholder for global.
    let opts = InstallOptions {
        binary_path: fx.opts.binary_path.clone(),
        project_root: None,
    };

    target
        .install(Location::Global, &opts)
        .expect("global install ok");

    // For the test override, global mcp.json lives at <root>/.cursor/mcp.json too.
    let v = read_json(&fx.mcp_json());
    let args = v["mcpServers"]["codegraph-rust"]["args"]
        .as_array()
        .expect("args array");
    let strs: Vec<&str> = args.iter().map(|a| a.as_str().unwrap()).collect();
    assert!(
        strs.contains(&"${workspaceFolder}"),
        "args should contain literal ${{workspaceFolder}} placeholder, got {strs:?}"
    );
}

#[test]
fn install_creates_rules_mdc() {
    let fx = Fixture::new();
    let target = CursorTarget::with_local_root(fx.root.clone());

    target
        .install(Location::Local, &fx.opts)
        .expect("install ok");

    assert!(fx.rules_mdc().exists(), "codegraph.mdc must be written");
    let body = fs::read_to_string(fx.rules_mdc()).expect("read mdc");
    assert!(
        body.contains("alwaysApply: true"),
        "mdc should include cursor rule frontmatter"
    );
}

#[test]
fn install_idempotent_unchanged() {
    let fx = Fixture::new();
    let target = CursorTarget::with_local_root(fx.root.clone());

    target.install(Location::Local, &fx.opts).expect("first");
    let second = target.install(Location::Local, &fx.opts).expect("second");

    assert!(
        second
            .files
            .iter()
            .all(|f| matches!(f.action, FileAction::Unchanged)),
        "second install should report Unchanged, got {:?}",
        second.files
    );
}

#[test]
fn uninstall_removes_mdc_file() {
    let fx = Fixture::new();
    let target = CursorTarget::with_local_root(fx.root.clone());

    target.install(Location::Local, &fx.opts).expect("install");
    assert!(fx.rules_mdc().exists());

    target.uninstall(Location::Local).expect("uninstall");

    assert!(
        !fx.rules_mdc().exists(),
        "codegraph.mdc should be deleted on uninstall"
    );
}

#[test]
fn uninstall_preserves_other_mcp_servers() {
    let fx = Fixture::new();
    let target = CursorTarget::with_local_root(fx.root.clone());

    fs::create_dir_all(fx.mcp_json().parent().unwrap()).unwrap();
    let seed = json!({
        "mcpServers": {
            "othertool": { "command": "/usr/bin/othertool", "args": [] }
        }
    });
    fs::write(
        fx.mcp_json(),
        serde_json::to_string_pretty(&seed).unwrap() + "\n",
    )
    .unwrap();

    target.install(Location::Local, &fx.opts).expect("install");
    target.uninstall(Location::Local).expect("uninstall");

    let v = read_json(&fx.mcp_json());
    assert!(
        v["mcpServers"]["othertool"].is_object(),
        "sibling MCP server must survive uninstall, got {v}"
    );
    assert!(v["mcpServers"].get("codegraph-rust").is_none());
}
