//! Contract tests for the Claude Desktop installer target. Mirrors the
//! patterns in claude_install.rs but writes to the platform-specific
//! Claude Desktop config path, using a TempDir for HOME.

use codegraph_installer::targets::claude_desktop::ClaudeDesktopTarget;
use codegraph_installer::{AgentTarget, FileAction, InstallOptions, Location};
use serde_json::Value;
use std::fs;
use std::path::PathBuf;
use tempfile::TempDir;

fn opts(project: &std::path::Path) -> InstallOptions {
    InstallOptions {
        binary_path: PathBuf::from("/usr/local/bin/codegraph-rust"),
        project_root: Some(project.to_path_buf()),
    }
}

fn config_path_for(dir: &TempDir) -> PathBuf {
    let home = dir.path().to_path_buf();
    #[cfg(target_os = "windows")]
    let p = home
        .join("AppData")
        .join("Roaming")
        .join("Claude")
        .join("claude_desktop_config.json");
    #[cfg(target_os = "macos")]
    let p = home
        .join("Library")
        .join("Application Support")
        .join("Claude")
        .join("claude_desktop_config.json");
    #[cfg(all(unix, not(target_os = "macos")))]
    let p = home
        .join(".config")
        .join("Claude")
        .join("claude_desktop_config.json");
    p
}

#[test]
fn install_creates_config_with_mcp_codegraph_rust_entry() {
    let dir = TempDir::new().unwrap();
    let project = dir.path().to_path_buf();
    let target = ClaudeDesktopTarget::with_home(dir.path().to_path_buf());
    let r = target.install(Location::Global, &opts(&project)).unwrap();
    assert_eq!(r.files.len(), 1);
    assert!(matches!(
        r.files[0].action,
        FileAction::Created | FileAction::Updated
    ));
    let cfg_path = config_path_for(&dir);
    assert!(
        cfg_path.is_file(),
        "config file should exist at {}",
        cfg_path.display()
    );
    let content = fs::read_to_string(&cfg_path).unwrap();
    let v: Value = serde_json::from_str(&content).unwrap();
    assert!(
        v["mcpServers"]["codegraph-rust"].is_object(),
        "expected mcpServers.codegraph-rust object, got {content}"
    );
    let args = &v["mcpServers"]["codegraph-rust"]["args"];
    assert_eq!(args[0], "serve");
    assert_eq!(args[1], "--path");
}

#[test]
fn install_idempotent_unchanged_on_second_run() {
    let dir = TempDir::new().unwrap();
    let project = dir.path().to_path_buf();
    let target = ClaudeDesktopTarget::with_home(dir.path().to_path_buf());
    target.install(Location::Global, &opts(&project)).unwrap();
    let r = target.install(Location::Global, &opts(&project)).unwrap();
    assert!(matches!(r.files[0].action, FileAction::Unchanged));
}

#[test]
fn install_preserves_sibling_mcp_servers() {
    let dir = TempDir::new().unwrap();
    let cfg = config_path_for(&dir);
    fs::create_dir_all(cfg.parent().unwrap()).unwrap();
    fs::write(&cfg, r#"{"mcpServers":{"othertool":{"command":"/x"}}}"#).unwrap();
    let target = ClaudeDesktopTarget::with_home(dir.path().to_path_buf());
    target.install(Location::Global, &opts(dir.path())).unwrap();
    let v: Value = serde_json::from_str(&fs::read_to_string(&cfg).unwrap()).unwrap();
    assert!(v["mcpServers"]["othertool"].is_object(), "sibling lost");
    assert!(
        v["mcpServers"]["codegraph-rust"].is_object(),
        "codegraph-rust missing"
    );
}

#[test]
fn uninstall_removes_codegraph_rust_entry_only() {
    let dir = TempDir::new().unwrap();
    let cfg = config_path_for(&dir);
    fs::create_dir_all(cfg.parent().unwrap()).unwrap();
    fs::write(
        &cfg,
        r#"{"mcpServers":{"codegraph-rust":{"command":"x","args":[]},"othertool":{"command":"y"}}}"#,
    )
    .unwrap();
    let target = ClaudeDesktopTarget::with_home(dir.path().to_path_buf());
    let r = target.uninstall(Location::Global).unwrap();
    assert!(matches!(r.files[0].action, FileAction::Updated));
    let v: Value = serde_json::from_str(&fs::read_to_string(&cfg).unwrap()).unwrap();
    assert!(v["mcpServers"]["codegraph-rust"].is_null());
    assert!(v["mcpServers"]["othertool"].is_object(), "sibling lost");
}

#[test]
fn uninstall_also_removes_legacy_codegraph_entry_from_v0_1_x() {
    let dir = TempDir::new().unwrap();
    let cfg = config_path_for(&dir);
    fs::create_dir_all(cfg.parent().unwrap()).unwrap();
    fs::write(
        &cfg,
        r#"{"mcpServers":{"codegraph":{"command":"old","args":[]}}}"#,
    )
    .unwrap();
    let target = ClaudeDesktopTarget::with_home(dir.path().to_path_buf());
    let r = target.uninstall(Location::Global).unwrap();
    assert!(matches!(r.files[0].action, FileAction::Updated));
    let v: Value = serde_json::from_str(&fs::read_to_string(&cfg).unwrap()).unwrap();
    assert!(
        v["mcpServers"]["codegraph"].is_null(),
        "legacy entry must be removed"
    );
}

#[test]
fn detect_reports_configured_after_install() {
    let dir = TempDir::new().unwrap();
    let project = dir.path().to_path_buf();
    let target = ClaudeDesktopTarget::with_home(dir.path().to_path_buf());
    target.install(Location::Global, &opts(&project)).unwrap();
    let det = target.detect(Location::Global);
    assert!(det.already_configured);
}
