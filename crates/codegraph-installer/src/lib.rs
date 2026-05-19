//! Installer for MCP-capable agents.
//!
//! Each `targets::<agent>` module implements [`AgentTarget`] and owns its
//! own config file locations + serialisation. Add a new agent = one new
//! file + one registry entry.

use thiserror::Error;

pub mod shared;
pub mod targets;
pub mod types;

pub use shared::*;
pub use targets::registry;
pub use types::*;

#[derive(Debug, Error)]
pub enum InstallerError {
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("serde: {0}")]
    Serde(#[from] serde_json::Error),
    #[error("could not resolve home directory")]
    HomeDir,
    #[error("unsupported location for target")]
    UnsupportedLocation,
    #[error("{0}")]
    Other(String),
}

pub type Result<T> = std::result::Result<T, InstallerError>;
