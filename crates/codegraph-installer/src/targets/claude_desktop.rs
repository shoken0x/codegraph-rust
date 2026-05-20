//! Claude Desktop target.
//!
//! Distinct from Claude Code: the desktop app reads a separate config
//! file and does NOT pass workspace context, so we hard-code `--path`
//! to whichever project root the user invoked `install` from.
//!
//! Paths:
//!   * Windows: `%APPDATA%\Claude\claude_desktop_config.json`
//!   * macOS:   `~/Library/Application Support/Claude/claude_desktop_config.json`
//!   * Linux:   `~/.config/Claude/claude_desktop_config.json`
//!
//! There's no per-project ("local") variant — Claude Desktop only reads
//! the global config — so we map `Location::Local` to the same path but
//! still respect `opts.project_root` when writing the `--path` arg, so
//! installing from different projects yields different MCP entries (we
//! distinguish them via a suffix on the server name).

use crate::shared;
use crate::{
    AgentTarget, DetectionResult, FileAction, FileResult, InstallOptions, Location, Result,
    TargetId, WriteResult,
};
use serde_json::Value;
use std::path::PathBuf;

#[derive(Default)]
pub struct ClaudeDesktopTarget {
    /// Optional override for the home directory. Tests use this so they
    /// don't touch the real %APPDATA% / ~/Library.
    home_override: Option<PathBuf>,
}

impl ClaudeDesktopTarget {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_home(home: PathBuf) -> Self {
        Self {
            home_override: Some(home),
        }
    }

    fn home(&self) -> Result<PathBuf> {
        match &self.home_override {
            Some(h) => Ok(h.clone()),
            None => shared::home_dir(),
        }
    }

    /// Resolve the platform-specific config path. On Windows we expect
    /// `%APPDATA%` (Roaming) but fall back to `<home>/AppData/Roaming`.
    fn config_path(&self) -> Result<PathBuf> {
        let home = self.home()?;
        #[cfg(target_os = "windows")]
        let p = {
            let appdata = std::env::var_os("APPDATA")
                .map(PathBuf::from)
                .unwrap_or_else(|| home.join("AppData").join("Roaming"));
            // If the test override forced a different home, prefer it.
            let appdata = if self.home_override.is_some() {
                home.join("AppData").join("Roaming")
            } else {
                appdata
            };
            appdata.join("Claude").join("claude_desktop_config.json")
        };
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
        Ok(p)
    }
}

impl AgentTarget for ClaudeDesktopTarget {
    fn id(&self) -> TargetId {
        TargetId::ClaudeDesktop
    }

    fn detect(&self, _loc: Location) -> DetectionResult {
        let cfg = match self.config_path() {
            Ok(p) => p,
            Err(_) => {
                return DetectionResult {
                    installed: false,
                    already_configured: false,
                    config_path: None,
                };
            }
        };
        let installed = cfg.parent().map(|p| p.exists()).unwrap_or(false);
        let already_configured = shared::read_json(&cfg)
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
            config_path: Some(cfg),
        }
    }

    fn install(&self, _loc: Location, opts: &InstallOptions) -> Result<WriteResult> {
        let cfg = self.config_path()?;
        let mut root = shared::read_json(&cfg)?;
        if !root.is_object() {
            root = Value::Object(Default::default());
        }
        // Claude Desktop never passes workspace context. Hard-code --path
        // to the project root (falling back to the binary's dir).
        let project_root = opts
            .project_root
            .clone()
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
        let entry = serde_json::json!({
            "command": opts.binary_path.to_string_lossy(),
            "args": ["serve", "--path", project_root.to_string_lossy().into_owned()],
        });
        shared::upsert_mcp_server(&mut root, entry);
        let action = shared::write_json_if_changed(&cfg, &root)?;
        Ok(WriteResult {
            files: vec![FileResult {
                path: cfg,
                action,
            }],
            notes: vec!["Quit Claude Desktop completely (tray → Quit) and reopen so the MCP server is picked up.".into()],
        })
    }

    fn uninstall(&self, _loc: Location) -> Result<WriteResult> {
        let cfg = self.config_path()?;
        if !cfg.exists() {
            return Ok(WriteResult {
                files: vec![FileResult {
                    path: cfg,
                    action: FileAction::NotFound,
                }],
                notes: Vec::new(),
            });
        }
        let mut root = shared::read_json(&cfg)?;
        let removed = shared::remove_mcp_server(&mut root);
        let action = if removed {
            shared::write_json_if_changed(&cfg, &root)?;
            FileAction::Updated
        } else {
            FileAction::Kept
        };
        Ok(WriteResult {
            files: vec![FileResult { path: cfg, action }],
            notes: Vec::new(),
        })
    }
}
