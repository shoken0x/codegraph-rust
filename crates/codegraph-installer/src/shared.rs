//! Shared helpers used by every target — atomic JSON write, marked-section
//! editing of markdown instructions, MCP server config builder.

use crate::{FileAction, Result};
use serde_json::Value;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

pub const MCP_SECTION_START: &str = "<!-- codegraph:start -->";
pub const MCP_SECTION_END: &str = "<!-- codegraph:end -->";

/// Key written under `mcpServers` / `[mcp_servers.<name>]` for the codegraph
/// MCP server. Kept here so a single constant rules every target file.
/// Distinct from the original TS reference (`"codegraph"`) so the two
/// implementations can coexist in the same agent config.
pub const MCP_SERVER_NAME: &str = "codegraph-rust";

pub fn instructions_template() -> &'static str {
    include_str!("../instructions-template.md")
}

/// Build the JSON object placed under `mcpServers.codegraph` in MCP configs.
pub fn mcp_server_config(binary: &Path, project_root: Option<&Path>) -> Value {
    let mut args = vec![Value::String("serve".into())];
    if let Some(root) = project_root {
        args.push(Value::String("--path".into()));
        args.push(Value::String(root.to_string_lossy().into_owned()));
    }
    serde_json::json!({
        "command": binary.to_string_lossy(),
        "args": args,
    })
}

/// Read a JSON file, returning `{}` if missing.
pub fn read_json(path: &Path) -> Result<Value> {
    if !path.exists() {
        return Ok(Value::Object(Default::default()));
    }
    let s = fs::read_to_string(path)?;
    if s.trim().is_empty() {
        return Ok(Value::Object(Default::default()));
    }
    Ok(serde_json::from_str(&s)?)
}

/// Atomic write — writes to `path.tmp` then renames.
pub fn atomic_write(path: &Path, contents: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("codegraph-tmp");
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(contents)?;
        f.sync_all()?;
    }
    fs::rename(&tmp, path)?;
    Ok(())
}

/// Pretty-print JSON to a file, but only if content differs.
/// Returns (action, contents_written).
pub fn write_json_if_changed(path: &Path, value: &Value) -> Result<FileAction> {
    let new_str = serde_json::to_string_pretty(value)? + "\n";
    let existed = path.exists();
    let old = if existed {
        fs::read_to_string(path).ok()
    } else {
        None
    };
    if old.as_deref() == Some(new_str.as_str()) {
        return Ok(FileAction::Unchanged);
    }
    atomic_write(path, new_str.as_bytes())?;
    Ok(if existed {
        FileAction::Updated
    } else {
        FileAction::Created
    })
}

/// Set `root.mcpServers.codegraph = entry`, creating the path if absent.
pub fn upsert_mcp_server(root: &mut Value, entry: Value) {
    let obj = root.as_object_mut().expect("mcp root must be json object");
    let servers = obj
        .entry("mcpServers")
        .or_insert_with(|| Value::Object(Default::default()));
    let servers_obj = servers.as_object_mut().expect("mcpServers must be object");
    servers_obj.insert(MCP_SERVER_NAME.into(), entry);
}

/// Remove `root.mcpServers.codegraph` if present. Returns true if removed.
pub fn remove_mcp_server(root: &mut Value) -> bool {
    if let Some(servers) = root.get_mut("mcpServers").and_then(|v| v.as_object_mut()) {
        // Remove both the new key and the legacy "codegraph" key (left over
        // from v0.1.x installs) so an uninstall covers both states.
        let removed_new = servers.remove(MCP_SERVER_NAME).is_some();
        let removed_old = servers.remove("codegraph").is_some();
        return removed_new || removed_old;
    }
    false
}

/// Insert / update the codegraph-marked section in a markdown file.
/// Section delimited by [`MCP_SECTION_START`] and [`MCP_SECTION_END`] markers.
pub fn upsert_marked_section(path: &Path, body: &str) -> Result<FileAction> {
    let existed = path.exists();
    let existing = if existed {
        fs::read_to_string(path)?
    } else {
        String::new()
    };
    let block = format!(
        "{MCP_SECTION_START}\n{}\n{MCP_SECTION_END}",
        body.trim_end()
    );
    let new_content = if let (Some(start), Some(end)) = (
        existing.find(MCP_SECTION_START),
        existing.find(MCP_SECTION_END),
    ) {
        let end_full = end + MCP_SECTION_END.len();
        format!("{}{}{}", &existing[..start], block, &existing[end_full..])
    } else if existing.is_empty() {
        format!("{block}\n")
    } else {
        format!("{}\n\n{block}\n", existing.trim_end())
    };
    if existing == new_content {
        return Ok(FileAction::Unchanged);
    }
    atomic_write(path, new_content.as_bytes())?;
    Ok(if existed {
        FileAction::Updated
    } else {
        FileAction::Created
    })
}

/// Remove the codegraph-marked section. Returns Removed / NotFound / Kept.
pub fn remove_marked_section(path: &Path) -> Result<FileAction> {
    if !path.exists() {
        return Ok(FileAction::NotFound);
    }
    let existing = fs::read_to_string(path)?;
    if let (Some(start), Some(end)) = (
        existing.find(MCP_SECTION_START),
        existing.find(MCP_SECTION_END),
    ) {
        let end_full = end + MCP_SECTION_END.len();
        let new_content = format!("{}{}", &existing[..start], &existing[end_full..]);
        let new_content = new_content.trim_end().to_string() + "\n";
        atomic_write(path, new_content.as_bytes())?;
        Ok(FileAction::Updated)
    } else {
        Ok(FileAction::Kept)
    }
}

pub fn home_dir() -> Result<PathBuf> {
    dirs::home_dir().ok_or(crate::InstallerError::HomeDir)
}
