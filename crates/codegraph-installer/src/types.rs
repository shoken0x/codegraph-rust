use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Location {
    Global,
    Local,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TargetId {
    Claude,
    ClaudeDesktop,
    Cursor,
    Codex,
    Opencode,
}

impl TargetId {
    pub fn display_name(self) -> &'static str {
        match self {
            TargetId::Claude => "Claude Code",
            TargetId::ClaudeDesktop => "Claude Desktop",
            TargetId::Cursor => "Cursor",
            TargetId::Codex => "Codex CLI",
            TargetId::Opencode => "opencode",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FileAction {
    Created,
    Updated,
    Unchanged,
    Removed,
    NotFound,
    Kept,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileResult {
    pub path: PathBuf,
    pub action: FileAction,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WriteResult {
    pub files: Vec<FileResult>,
    #[serde(default)]
    pub notes: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct InstallOptions {
    /// Absolute path to the `codegraph` binary written into MCP config.
    pub binary_path: PathBuf,
    /// Override the working directory the agent should pass to `codegraph serve`.
    pub project_root: Option<PathBuf>,
}

#[derive(Debug, Clone)]
pub struct DetectionResult {
    pub installed: bool,
    pub already_configured: bool,
    pub config_path: Option<PathBuf>,
}

/// Trait every agent target implements. One file per target in `targets/`.
pub trait AgentTarget: Send + Sync {
    fn id(&self) -> TargetId;
    fn display_name(&self) -> &'static str {
        self.id().display_name()
    }
    fn supports_location(&self, _loc: Location) -> bool {
        true
    }
    fn detect(&self, loc: Location) -> DetectionResult;
    fn install(&self, loc: Location, opts: &InstallOptions) -> crate::Result<WriteResult>;
    fn uninstall(&self, loc: Location) -> crate::Result<WriteResult>;
}
