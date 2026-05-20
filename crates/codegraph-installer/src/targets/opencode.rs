//! opencode target.
//!
//! Writes the MCP server entry to opencode's JSONC config and an
//! instructions block to `AGENTS.md`. Locations:
//!
//! * Global: `~/.config/opencode/opencode.jsonc` (or `.json` fallback) +
//!   `~/.config/opencode/AGENTS.md`.
//! * Local:  `<cwd>/opencode.jsonc` (or `.json` fallback) + `<cwd>/AGENTS.md`.
//!
//! For local mode the cwd is taken from [`InstallOptions::project_root`] when
//! provided, otherwise from [`std::env::current_dir`]. A test-only override is
//! exposed via [`OpencodeTarget::with_local_root`].
//!
//! ## JSONC handling
//!
//! opencode's config is JSONC — JSON with `//` line comments and `/* */`
//! block comments. There is no first-class surgical-edit crate for JSONC in
//! Rust comparable to the TypeScript `jsonc-parser`, so we use a minimal
//! pragmatic strategy:
//!
//! 1. Strip comments and trailing commas to a parseable JSON string.
//! 2. Parse to `serde_json::Value`, mutate, re-serialise pretty-printed.
//! 3. Preserve the **block of leading `//` line comments** at the top of the
//!    original file by re-prepending it verbatim before the serialised body.
//!
//! Limitation: comments that appear *inside* the JSON body are rewritten away
//! by the round-trip. This is acceptable because the dominant real-world
//! layout for hand-edited opencode config is a top-of-file comment header (or
//! none); inline comments are rare.

use crate::shared;
use crate::{
    AgentTarget, DetectionResult, FileAction, FileResult, InstallOptions, Location, Result,
    TargetId, WriteResult,
};
use serde_json::Value;
use std::path::{Path, PathBuf};

#[derive(Default)]
pub struct OpencodeTarget {
    local_root_override: Option<PathBuf>,
}

impl OpencodeTarget {
    pub fn new() -> Self {
        Self::default()
    }

    /// Construct a target that uses `root` as the local-mode base directory
    /// instead of `current_dir()`. Test helper.
    pub fn with_local_root(root: PathBuf) -> Self {
        Self {
            local_root_override: Some(root),
        }
    }

    fn base_dir(&self, loc: Location) -> Result<PathBuf> {
        match loc {
            Location::Global => Ok(shared::home_dir()?.join(".config").join("opencode")),
            Location::Local => {
                if let Some(r) = &self.local_root_override {
                    Ok(r.clone())
                } else {
                    Ok(std::env::current_dir()?)
                }
            }
        }
    }

    /// Pick existing `.jsonc`, then `.json`, default to `.jsonc` for new files.
    fn config_path(&self, loc: Location) -> Result<PathBuf> {
        let dir = self.base_dir(loc)?;
        let jsonc = dir.join("opencode.jsonc");
        let json = dir.join("opencode.json");
        if jsonc.exists() {
            return Ok(jsonc);
        }
        if json.exists() {
            return Ok(json);
        }
        Ok(jsonc)
    }

    fn instructions_path(&self, loc: Location) -> Result<PathBuf> {
        Ok(self.base_dir(loc)?.join("AGENTS.md"))
    }
}

/// Strip `//` line comments and `/* */` block comments, plus dangling trailing
/// commas before `}` / `]`. Respects string literals and escapes.
fn strip_jsonc(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    let mut in_string = false;
    while i < bytes.len() {
        let c = bytes[i];
        if in_string {
            out.push(c as char);
            if c == b'\\' && i + 1 < bytes.len() {
                out.push(bytes[i + 1] as char);
                i += 2;
                continue;
            }
            if c == b'"' {
                in_string = false;
            }
            i += 1;
            continue;
        }
        if c == b'"' {
            in_string = true;
            out.push('"');
            i += 1;
            continue;
        }
        if c == b'/' && i + 1 < bytes.len() {
            match bytes[i + 1] {
                b'/' => {
                    i += 2;
                    while i < bytes.len() && bytes[i] != b'\n' {
                        i += 1;
                    }
                    continue;
                }
                b'*' => {
                    i += 2;
                    while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                        i += 1;
                    }
                    i = (i + 2).min(bytes.len());
                    continue;
                }
                _ => {}
            }
        }
        out.push(c as char);
        i += 1;
    }
    strip_trailing_commas(&out)
}

fn strip_trailing_commas(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut in_string = false;
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        if in_string {
            out.push(c as char);
            if c == b'\\' && i + 1 < bytes.len() {
                out.push(bytes[i + 1] as char);
                i += 2;
                continue;
            }
            if c == b'"' {
                in_string = false;
            }
            i += 1;
            continue;
        }
        if c == b'"' {
            in_string = true;
            out.push('"');
            i += 1;
            continue;
        }
        if c == b',' {
            let mut j = i + 1;
            while j < bytes.len() && (bytes[j] as char).is_whitespace() {
                j += 1;
            }
            if j < bytes.len() && (bytes[j] == b'}' || bytes[j] == b']') {
                i += 1;
                continue;
            }
        }
        out.push(c as char);
        i += 1;
    }
    out
}

/// Extract the contiguous block of leading `//` line comments (with any
/// interleaved blank lines) at the top of `text`. Returns the prefix string
/// (including its trailing newline). Returns empty string if there are no
/// leading comments.
fn extract_leading_comments(text: &str) -> String {
    let mut prefix = String::new();
    let mut saw_comment = false;
    for line in text.split_inclusive('\n') {
        let trimmed = line.trim_start();
        if trimmed.starts_with("//") {
            prefix.push_str(line);
            saw_comment = true;
        } else if trimmed.is_empty() && saw_comment {
            // Allow blank lines mixed with comments only after we've seen one.
            prefix.push_str(line);
        } else {
            break;
        }
    }
    if !saw_comment {
        return String::new();
    }
    prefix
}

fn parse_jsonc(text: &str) -> Value {
    let stripped = strip_jsonc(text);
    let trimmed = stripped.trim();
    if trimmed.is_empty() {
        return Value::Object(Default::default());
    }
    serde_json::from_str(trimmed).unwrap_or_else(|_| Value::Object(Default::default()))
}

/// Serialise `value` pretty-printed, with any leading-comment block from
/// `original_text` preserved verbatim above the JSON body.
fn serialise_with_leading_comments(original_text: &str, value: &Value) -> Result<String> {
    let prefix = extract_leading_comments(original_text);
    let body = serde_json::to_string_pretty(value)?;
    Ok(format!("{prefix}{body}\n"))
}

/// Write the new contents only if they differ from what is on disk.
fn write_jsonc_if_changed(path: &Path, contents: &str) -> Result<FileAction> {
    let existed = path.exists();
    let old = if existed {
        std::fs::read_to_string(path).ok()
    } else {
        None
    };
    if old.as_deref() == Some(contents) {
        return Ok(FileAction::Unchanged);
    }
    shared::atomic_write(path, contents.as_bytes())?;
    Ok(if existed {
        FileAction::Updated
    } else {
        FileAction::Created
    })
}

impl AgentTarget for OpencodeTarget {
    fn id(&self) -> TargetId {
        TargetId::Opencode
    }

    fn detect(&self, loc: Location) -> DetectionResult {
        let config_path = match self.config_path(loc) {
            Ok(p) => p,
            Err(_) => {
                return DetectionResult {
                    installed: false,
                    already_configured: false,
                    config_path: None,
                };
            }
        };
        let dir = config_path.parent().map(Path::to_path_buf);
        let installed = match loc {
            Location::Global => dir.as_ref().map(|d| d.exists()).unwrap_or(false),
            Location::Local => config_path.exists(),
        };
        let already_configured = std::fs::read_to_string(&config_path)
            .ok()
            .map(|text| parse_jsonc(&text))
            .and_then(|v| {
                v.get("mcpServers")
                    .and_then(|s| s.get(crate::shared::MCP_SERVER_NAME))
                    .cloned()
            })
            .is_some();
        DetectionResult {
            installed,
            already_configured,
            config_path: Some(config_path),
        }
    }

    fn install(&self, loc: Location, opts: &InstallOptions) -> Result<WriteResult> {
        let mut files = Vec::new();

        // 1. MCP server entry in the JSONC config.
        let config_path = self.config_path(loc)?;
        let original = if config_path.exists() {
            std::fs::read_to_string(&config_path)?
        } else {
            String::new()
        };
        let mut root = parse_jsonc(&original);
        if !root.is_object() {
            root = Value::Object(Default::default());
        }
        shared::upsert_mcp_server(
            &mut root,
            shared::mcp_server_config(&opts.binary_path, opts.project_root.as_deref()),
        );
        let new_text = serialise_with_leading_comments(&original, &root)?;
        let action = write_jsonc_if_changed(&config_path, &new_text)?;
        files.push(FileResult {
            path: config_path,
            action,
        });

        // 2. AGENTS.md instructions block.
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

        let config_path = self.config_path(loc)?;
        if config_path.exists() {
            let original = std::fs::read_to_string(&config_path)?;
            let mut root = parse_jsonc(&original);
            if !root.is_object() {
                root = Value::Object(Default::default());
            }
            let removed = shared::remove_mcp_server(&mut root);
            let action = if removed {
                let new_text = serialise_with_leading_comments(&original, &root)?;
                write_jsonc_if_changed(&config_path, &new_text)?;
                FileAction::Updated
            } else {
                FileAction::Kept
            };
            files.push(FileResult {
                path: config_path,
                action,
            });
        } else {
            files.push(FileResult {
                path: config_path,
                action: FileAction::NotFound,
            });
        }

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
