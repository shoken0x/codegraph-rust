//! Claude Code target.
//!
//! Writes the MCP server entry to `.claude.json` and an instructions
//! block to `.claude/CLAUDE.md`. Locations:
//!
//! * Global: `~/.claude.json` + `~/.claude/CLAUDE.md`
//! * Local:  `<cwd>/.claude.json` + `<cwd>/.claude/CLAUDE.md`
//!
//! For local mode the cwd is taken from
//! [`InstallOptions::project_root`] when provided, otherwise from
//! [`std::env::current_dir`]. A thread-local override is exposed via
//! [`ClaudeTarget::with_local_root`] so the integration tests can
//! point at a `TempDir` without mutating process-global cwd (cargo
//! runs tests in parallel threads, so `set_current_dir` is unsafe).
//!
//! All on-disk mutation goes through the helpers in [`crate::shared`].

use crate::shared;
use crate::{
    AgentTarget, DetectionResult, FileAction, FileResult, InstallOptions, Location, Result,
    TargetId, WriteResult,
};
use std::cell::RefCell;
use std::path::{Path, PathBuf};

thread_local! {
    /// Test-only override for the local-mode base directory.
    /// See [`ClaudeTarget::with_local_root`].
    static LOCAL_ROOT_OVERRIDE: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
}

/// Claude Code installer target. Stateless — the unit struct shape is
/// required by `targets::registry()`.
pub struct ClaudeTarget;

impl ClaudeTarget {
    /// Install a thread-local override for the local-mode root
    /// directory and return a value whose `Drop` clears it. Test
    /// helper only — production callers should pass
    /// `InstallOptions::project_root` instead.
    pub fn with_local_root(root: PathBuf) -> LocalRootGuard {
        LOCAL_ROOT_OVERRIDE.with(|cell| {
            *cell.borrow_mut() = Some(root);
        });
        LocalRootGuard(ClaudeTarget)
    }
}

/// RAII guard returned by [`ClaudeTarget::with_local_root`]. Clears
/// the thread-local override on drop and forwards [`AgentTarget`] to
/// the underlying [`ClaudeTarget`].
pub struct LocalRootGuard(ClaudeTarget);

impl Drop for LocalRootGuard {
    fn drop(&mut self) {
        LOCAL_ROOT_OVERRIDE.with(|cell| {
            *cell.borrow_mut() = None;
        });
    }
}

impl AgentTarget for LocalRootGuard {
    fn id(&self) -> TargetId {
        self.0.id()
    }
    fn detect(&self, loc: Location) -> DetectionResult {
        self.0.detect(loc)
    }
    fn install(&self, loc: Location, opts: &InstallOptions) -> Result<WriteResult> {
        self.0.install(loc, opts)
    }
    fn uninstall(&self, loc: Location) -> Result<WriteResult> {
        self.0.uninstall(loc)
    }
}

fn base_dir(loc: Location) -> Result<PathBuf> {
    match loc {
        Location::Global => shared::home_dir(),
        Location::Local => {
            if let Some(p) = LOCAL_ROOT_OVERRIDE.with(|c| c.borrow().clone()) {
                Ok(p)
            } else {
                Ok(std::env::current_dir()?)
            }
        }
    }
}

fn mcp_path(loc: Location) -> Result<PathBuf> {
    Ok(base_dir(loc)?.join(".claude.json"))
}

fn config_dir(loc: Location) -> Result<PathBuf> {
    Ok(base_dir(loc)?.join(".claude"))
}

fn instructions_path(loc: Location) -> Result<PathBuf> {
    Ok(config_dir(loc)?.join("CLAUDE.md"))
}

fn detect_impl(loc: Location) -> DetectionResult {
    let Ok(mcp) = mcp_path(loc) else {
        return DetectionResult {
            installed: false,
            already_configured: false,
            config_path: None,
        };
    };
    let dir = config_dir(loc).ok();
    let installed = mcp.exists() || dir.as_deref().map(Path::exists).unwrap_or(false);
    let already_configured = shared::read_json(&mcp)
        .ok()
        .and_then(|v| {
            v.get("mcpServers")
                .and_then(|s| s.get(shared::MCP_SERVER_NAME))
                .cloned()
        })
        .is_some();
    DetectionResult {
        installed,
        already_configured,
        config_path: Some(mcp),
    }
}

fn install_impl(loc: Location, opts: &InstallOptions) -> Result<WriteResult> {
    let mut files = Vec::new();

    let mcp = mcp_path(loc)?;
    let mut root = shared::read_json(&mcp)?;
    shared::upsert_mcp_server(
        &mut root,
        shared::mcp_server_config(&opts.binary_path, opts.project_root.as_deref()),
    );
    let action = shared::write_json_if_changed(&mcp, &root)?;
    files.push(FileResult { path: mcp, action });

    let instr = instructions_path(loc)?;
    let action = shared::upsert_marked_section(&instr, shared::instructions_template())?;
    files.push(FileResult {
        path: instr,
        action,
    });

    Ok(WriteResult {
        files,
        notes: Vec::new(),
    })
}

fn uninstall_impl(loc: Location) -> Result<WriteResult> {
    let mut files = Vec::new();

    let mcp = mcp_path(loc)?;
    if mcp.exists() {
        let mut root = shared::read_json(&mcp)?;
        let removed = shared::remove_mcp_server(&mut root);
        let action = if removed {
            shared::write_json_if_changed(&mcp, &root)?;
            FileAction::Updated
        } else {
            FileAction::Kept
        };
        files.push(FileResult { path: mcp, action });
    } else {
        files.push(FileResult {
            path: mcp,
            action: FileAction::NotFound,
        });
    }

    let instr = instructions_path(loc)?;
    let action = shared::remove_marked_section(&instr)?;
    files.push(FileResult {
        path: instr,
        action,
    });

    Ok(WriteResult {
        files,
        notes: Vec::new(),
    })
}

impl AgentTarget for ClaudeTarget {
    fn id(&self) -> TargetId {
        TargetId::Claude
    }

    fn detect(&self, loc: Location) -> DetectionResult {
        detect_impl(loc)
    }

    fn install(&self, loc: Location, opts: &InstallOptions) -> Result<WriteResult> {
        install_impl(loc, opts)
    }

    fn uninstall(&self, loc: Location) -> Result<WriteResult> {
        uninstall_impl(loc)
    }
}
