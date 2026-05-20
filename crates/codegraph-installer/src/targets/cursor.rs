//! Cursor target.
//!
//! Writes `mcp.json` and a project-scoped rules file under `.cursor/rules/`.
//!
//! ## Why we hardcode `--path` for Cursor
//!
//! Cursor launches MCP-server subprocesses with the wrong cwd and does NOT
//! pass `rootUri` / `workspaceFolders` in the MCP `initialize` call. The
//! codegraph MCP server's `cwd` fallback therefore misses the workspace's
//! `.codegraph/` dir and reports "not initialized" on every tool call.
//!
//! So we inject `--path` into the args ourselves:
//!   - `local`  install: absolute project-root path (known at install time).
//!   - `global` install: literal `${workspaceFolder}` — Cursor expands this
//!     to the open workspace's root, giving per-workspace behaviour from a
//!     single global config.

use crate::shared;
use crate::*;
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};

const MDC_FRONTMATTER: &str = "---\n\
description: CodeGraph MCP usage guide — when to use which tool\n\
alwaysApply: true\n\
---\n\n";

/// Cursor agent target. Constructed as a unit struct (`CursorTarget`) for the
/// registry; tests use [`CursorTarget::with_local_root`] to obtain a variant
/// that rewrites all paths under a tempdir.
pub struct CursorTarget;

/// Test-only variant of [`CursorTarget`] with both global and local paths
/// rerooted under `root`. Implements [`AgentTarget`] identically.
pub struct CursorTargetRooted {
    root: PathBuf,
}

impl CursorTarget {
    /// Construct a target that rewrites both global and local paths under
    /// `root`. Used by tests so they never touch the real `~/.cursor`.
    pub fn with_local_root(root: PathBuf) -> CursorTargetRooted {
        CursorTargetRooted { root }
    }

    fn mcp_json_path(loc: Location) -> Result<PathBuf> {
        Ok(root_for(loc)?.join(".cursor").join("mcp.json"))
    }

    fn rules_mdc_path(loc: Location) -> Result<PathBuf> {
        Ok(root_for(loc)?
            .join(".cursor")
            .join("rules")
            .join("codegraph.mdc"))
    }

    fn cursor_dir(loc: Location) -> Result<PathBuf> {
        Ok(root_for(loc)?.join(".cursor"))
    }
}

impl CursorTargetRooted {
    fn mcp_json_path(&self, _loc: Location) -> PathBuf {
        self.root.join(".cursor").join("mcp.json")
    }
    fn rules_mdc_path(&self, _loc: Location) -> PathBuf {
        self.root
            .join(".cursor")
            .join("rules")
            .join("codegraph.mdc")
    }
    fn cursor_dir(&self, _loc: Location) -> PathBuf {
        self.root.join(".cursor")
    }
}

fn root_for(loc: Location) -> Result<PathBuf> {
    match loc {
        Location::Global => shared::home_dir(),
        Location::Local => std::env::current_dir().map_err(InstallerError::from),
    }
}

/// Build the MCP server entry inline (rather than via `shared::mcp_server_config`)
/// so we always emit `--path`, even when the caller did not supply `project_root`.
fn build_mcp_entry(binary: &Path, loc: Location, opts: &InstallOptions) -> Value {
    let path_arg = match loc {
        Location::Local => opts
            .project_root
            .clone()
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
            .to_string_lossy()
            .into_owned(),
        Location::Global => "${workspaceFolder}".to_string(),
    };
    serde_json::json!({
        "command": binary.to_string_lossy(),
        "args": ["serve", "--path", path_arg],
    })
}

fn rules_body() -> String {
    let mut out = String::from(MDC_FRONTMATTER);
    out.push_str(shared::instructions_template());
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out
}

fn do_detect(mcp_path: PathBuf, cursor_dir: PathBuf) -> DetectionResult {
    let installed = cursor_dir.exists();
    let already_configured = shared::read_json(&mcp_path)
        .ok()
        .and_then(|v| {
            v.get("mcpServers")
                .and_then(|s| s.get(shared::MCP_SERVER_NAME))
                .map(|_| true)
        })
        .unwrap_or(false);
    DetectionResult {
        installed,
        already_configured,
        config_path: Some(mcp_path),
    }
}

fn do_install(
    mcp_path: PathBuf,
    mdc_path: PathBuf,
    loc: Location,
    opts: &InstallOptions,
) -> Result<WriteResult> {
    let mut result = WriteResult::default();

    // 1. mcp.json
    let mut root = shared::read_json(&mcp_path)?;
    if !root.is_object() {
        root = Value::Object(Default::default());
    }
    let entry = build_mcp_entry(&opts.binary_path, loc, opts);
    shared::upsert_mcp_server(&mut root, entry);
    let action = shared::write_json_if_changed(&mcp_path, &root)?;
    result.files.push(FileResult {
        path: mcp_path,
        action,
    });

    // 2. rules .mdc — we own the whole file, do byte-equality.
    let body = rules_body();
    let existed = mdc_path.exists();
    let unchanged = existed
        && fs::read_to_string(&mdc_path)
            .ok()
            .map(|s| s == body)
            .unwrap_or(false);
    let action = if unchanged {
        FileAction::Unchanged
    } else {
        shared::atomic_write(&mdc_path, body.as_bytes())?;
        if existed {
            FileAction::Updated
        } else {
            FileAction::Created
        }
    };
    result.files.push(FileResult {
        path: mdc_path,
        action,
    });

    result
        .notes
        .push("Restart Cursor for MCP changes to take effect.".into());
    Ok(result)
}

fn do_uninstall(mcp_path: PathBuf, mdc_path: PathBuf) -> Result<WriteResult> {
    let mut result = WriteResult::default();

    if mcp_path.exists() {
        let mut root = shared::read_json(&mcp_path)?;
        let removed = shared::remove_mcp_server(&mut root);
        if removed {
            shared::write_json_if_changed(&mcp_path, &root)?;
            result.files.push(FileResult {
                path: mcp_path,
                action: FileAction::Removed,
            });
        } else {
            result.files.push(FileResult {
                path: mcp_path,
                action: FileAction::NotFound,
            });
        }
    } else {
        result.files.push(FileResult {
            path: mcp_path,
            action: FileAction::NotFound,
        });
    }

    if mdc_path.exists() {
        fs::remove_file(&mdc_path)?;
        result.files.push(FileResult {
            path: mdc_path,
            action: FileAction::Removed,
        });
    } else {
        result.files.push(FileResult {
            path: mdc_path,
            action: FileAction::NotFound,
        });
    }

    Ok(result)
}

impl AgentTarget for CursorTarget {
    fn id(&self) -> TargetId {
        TargetId::Cursor
    }

    fn detect(&self, loc: Location) -> DetectionResult {
        let mcp = match CursorTarget::mcp_json_path(loc) {
            Ok(p) => p,
            Err(_) => {
                return DetectionResult {
                    installed: false,
                    already_configured: false,
                    config_path: None,
                };
            }
        };
        let cursor_dir = match CursorTarget::cursor_dir(loc) {
            Ok(p) => p,
            Err(_) => {
                return DetectionResult {
                    installed: false,
                    already_configured: false,
                    config_path: Some(mcp),
                };
            }
        };
        do_detect(mcp, cursor_dir)
    }

    fn install(&self, loc: Location, opts: &InstallOptions) -> Result<WriteResult> {
        do_install(
            CursorTarget::mcp_json_path(loc)?,
            CursorTarget::rules_mdc_path(loc)?,
            loc,
            opts,
        )
    }

    fn uninstall(&self, loc: Location) -> Result<WriteResult> {
        do_uninstall(
            CursorTarget::mcp_json_path(loc)?,
            CursorTarget::rules_mdc_path(loc)?,
        )
    }
}

impl AgentTarget for CursorTargetRooted {
    fn id(&self) -> TargetId {
        TargetId::Cursor
    }

    fn detect(&self, loc: Location) -> DetectionResult {
        do_detect(self.mcp_json_path(loc), self.cursor_dir(loc))
    }

    fn install(&self, loc: Location, opts: &InstallOptions) -> Result<WriteResult> {
        do_install(self.mcp_json_path(loc), self.rules_mdc_path(loc), loc, opts)
    }

    fn uninstall(&self, loc: Location) -> Result<WriteResult> {
        do_uninstall(self.mcp_json_path(loc), self.rules_mdc_path(loc))
    }
}
