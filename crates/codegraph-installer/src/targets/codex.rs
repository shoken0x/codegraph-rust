//! OpenAI Codex CLI target.
//!
//! Writes MCP config as TOML (not JSON) — Codex stores its MCP servers
//! in `~/.codex/config.toml` under `[mcp_servers.<name>]` tables.
//!
//! Locations:
//!
//! * Global: `~/.codex/config.toml` + `~/.codex/AGENTS.md`
//! * Local:  `<cwd>/.codex/config.toml` + `<cwd>/.codex/AGENTS.md`
//!
//! TOML edits go through `toml_edit::DocumentMut` so user comments,
//! key ordering, and sibling tables (`[mcp_servers.other]`, regular
//! `[some_other]` tables, `[[arrays_of_tables]]`) all survive byte-for-byte.
//! We only touch the `[mcp_servers.codegraph]` table.
//!
//! Detection considers an existing `~/.codex/` directory as the
//! "installed" signal; "already configured" requires the toml to
//! parse and contain a `mcp_servers.codegraph` table.

use crate::shared;
use crate::{
    AgentTarget, DetectionResult, FileAction, FileResult, InstallOptions, Location, Result,
    TargetId, WriteResult,
};
use std::fs;
use std::path::PathBuf;
use toml_edit::{value, Array, DocumentMut, Item, Table};

/// Registry-facing surface. The struct itself carries no per-instance
/// state — test overrides live in [`CodexTargetWith`] returned by
/// [`CodexTarget::with_local_root`]. We use a private zero-sized field
/// (rather than a unit struct) so that callers must go through `new()`
/// or `default()`, side-stepping the
/// `clippy::default_constructed_unit_structs` lint at the call site.
pub struct CodexTarget {
    _priv: (),
}

/// Internal stateful variant: same trait impl, but with an optional
/// local-mode root override. Public so tests can build one directly.
pub struct CodexTargetWith {
    local_root_override: Option<PathBuf>,
}

impl CodexTarget {
    pub fn new() -> Self {
        Self { _priv: () }
    }

    /// Test helper: pin the local-mode base directory to `root`. The
    /// returned value implements [`AgentTarget`] the same way as
    /// `CodexTarget` but reads `root` instead of `current_dir()` for
    /// `Location::Local`.
    pub fn with_local_root(root: PathBuf) -> CodexTargetWith {
        CodexTargetWith {
            local_root_override: Some(root),
        }
    }
}

impl Default for CodexTarget {
    fn default() -> Self {
        Self::new()
    }
}

impl CodexTargetWith {
    fn base_dir(&self, loc: Location) -> Result<PathBuf> {
        match loc {
            Location::Global => shared::home_dir(),
            Location::Local => {
                if let Some(r) = &self.local_root_override {
                    Ok(r.clone())
                } else {
                    Ok(std::env::current_dir()?)
                }
            }
        }
    }

    fn config_dir(&self, loc: Location) -> Result<PathBuf> {
        Ok(self.base_dir(loc)?.join(".codex"))
    }

    fn config_toml_path(&self, loc: Location) -> Result<PathBuf> {
        Ok(self.config_dir(loc)?.join("config.toml"))
    }

    fn instructions_path(&self, loc: Location) -> Result<PathBuf> {
        Ok(self.config_dir(loc)?.join("AGENTS.md"))
    }
}

/// Read a `config.toml` as a `DocumentMut`, returning an empty document
/// when the file is missing or empty.
fn read_doc(path: &std::path::Path) -> Result<DocumentMut> {
    if !path.exists() {
        return Ok(DocumentMut::new());
    }
    let s = fs::read_to_string(path)?;
    if s.trim().is_empty() {
        return Ok(DocumentMut::new());
    }
    s.parse::<DocumentMut>()
        .map_err(|e| crate::InstallerError::Other(format!("parse {}: {e}", path.display())))
}

/// Build the `[mcp_servers.codegraph]` table contents (command + args).
fn build_codegraph_table(opts: &InstallOptions) -> Table {
    let mut t = Table::new();
    t["command"] = value(opts.binary_path.to_string_lossy().into_owned());
    let mut args = Array::new();
    args.push("serve");
    if let Some(root) = &opts.project_root {
        args.push("--path");
        args.push(root.to_string_lossy().into_owned());
    }
    t["args"] = value(args);
    t
}

/// Set `doc.mcp_servers.codegraph = table`, creating intermediate tables
/// as needed. Existing siblings under `mcp_servers` are preserved.
fn upsert_codegraph_table(doc: &mut DocumentMut, table: Table) {
    let servers_item = doc
        .entry("mcp_servers")
        .or_insert_with(|| Item::Table(Table::new()));
    // If the user already has `mcp_servers` as something other than a
    // table (unlikely, but be defensive), replace with a fresh table.
    if !servers_item.is_table() {
        *servers_item = Item::Table(Table::new());
    }
    let servers = servers_item.as_table_mut().expect("table");
    // We addressed via dotted key — make sure it serializes as
    // `[mcp_servers.codegraph]` not inline.
    servers.set_implicit(true);
    servers.insert(crate::shared::MCP_SERVER_NAME, Item::Table(table));
}

/// Remove `mcp_servers.codegraph-rust` (and legacy `mcp_servers.codegraph`)
/// if present. Returns true on removal.
fn remove_codegraph_table(doc: &mut DocumentMut) -> bool {
    let Some(servers) = doc.get_mut("mcp_servers").and_then(|i| i.as_table_mut()) else {
        return false;
    };
    let removed_new = servers.remove(crate::shared::MCP_SERVER_NAME).is_some();
    let removed_old = servers.remove("codegraph").is_some();
    let removed = removed_new || removed_old;
    if removed && servers.is_empty() {
        doc.remove("mcp_servers");
    }
    removed
}

impl AgentTarget for CodexTargetWith {
    fn id(&self) -> TargetId {
        TargetId::Codex
    }

    fn detect(&self, loc: Location) -> DetectionResult {
        let config_dir = match self.config_dir(loc) {
            Ok(d) => d,
            Err(_) => {
                return DetectionResult {
                    installed: false,
                    already_configured: false,
                    config_path: None,
                };
            }
        };
        let toml_path = config_dir.join("config.toml");
        let installed = config_dir.exists();
        let already_configured = read_doc(&toml_path)
            .ok()
            .and_then(|doc| {
                doc.get("mcp_servers")
                    .and_then(|i| i.as_table())
                    .and_then(|t| t.get(crate::shared::MCP_SERVER_NAME))
                    .map(|_| ())
            })
            .is_some();
        DetectionResult {
            installed,
            already_configured,
            config_path: Some(toml_path),
        }
    }

    fn install(&self, loc: Location, opts: &InstallOptions) -> Result<WriteResult> {
        let mut files = Vec::new();

        // 1. config.toml — upsert [mcp_servers.codegraph].
        let toml_path = self.config_toml_path(loc)?;
        let existed = toml_path.exists();
        let old = if existed {
            fs::read_to_string(&toml_path).ok()
        } else {
            None
        };
        let mut doc = read_doc(&toml_path)?;
        upsert_codegraph_table(&mut doc, build_codegraph_table(opts));
        let new_str = doc.to_string();
        let action = if old.as_deref() == Some(new_str.as_str()) {
            FileAction::Unchanged
        } else {
            shared::atomic_write(&toml_path, new_str.as_bytes())?;
            if existed {
                FileAction::Updated
            } else {
                FileAction::Created
            }
        };
        files.push(FileResult {
            path: toml_path,
            action,
        });

        // 2. AGENTS.md — marked instructions section.
        let instr_path = self.instructions_path(loc)?;
        let action = shared::upsert_marked_section(&instr_path, shared::instructions_template())?;
        files.push(FileResult {
            path: instr_path,
            action,
        });

        Ok(WriteResult {
            files,
            notes: Vec::new(),
        })
    }

    fn uninstall(&self, loc: Location) -> Result<WriteResult> {
        let mut files = Vec::new();

        // 1. config.toml — drop [mcp_servers.codegraph].
        let toml_path = self.config_toml_path(loc)?;
        if toml_path.exists() {
            let mut doc = read_doc(&toml_path)?;
            let removed = remove_codegraph_table(&mut doc);
            let action = if removed {
                let new_str = doc.to_string();
                if new_str.trim().is_empty() {
                    // Don't leave a stray empty file behind.
                    fs::remove_file(&toml_path)?;
                    FileAction::Removed
                } else {
                    shared::atomic_write(&toml_path, new_str.as_bytes())?;
                    FileAction::Updated
                }
            } else {
                FileAction::Kept
            };
            files.push(FileResult {
                path: toml_path,
                action,
            });
        } else {
            files.push(FileResult {
                path: toml_path,
                action: FileAction::NotFound,
            });
        }

        // 2. AGENTS.md instructions block.
        let instr_path = self.instructions_path(loc)?;
        let action = shared::remove_marked_section(&instr_path)?;
        files.push(FileResult {
            path: instr_path,
            action,
        });

        Ok(WriteResult {
            files,
            notes: Vec::new(),
        })
    }
}

/// Internal helper: stateless instance used by the unit-struct
/// `CodexTarget` to avoid duplicating trait-method bodies.
fn unit_inner() -> CodexTargetWith {
    CodexTargetWith {
        local_root_override: None,
    }
}

impl AgentTarget for CodexTarget {
    fn id(&self) -> TargetId {
        TargetId::Codex
    }
    fn detect(&self, loc: Location) -> DetectionResult {
        unit_inner().detect(loc)
    }
    fn install(&self, loc: Location, opts: &InstallOptions) -> Result<WriteResult> {
        unit_inner().install(loc, opts)
    }
    fn uninstall(&self, loc: Location) -> Result<WriteResult> {
        unit_inner().uninstall(loc)
    }
}
