//! ASP.NET Core (C#) route resolver.
//!
//! ## Heuristic
//!
//! Detection: any C# node whose source file contains `[ApiController]`
//! or `using Microsoft.AspNetCore`.
//!
//! Resolution: scan candidate C# files for attribute-based routing:
//!   * `[HttpGet]`, `[HttpGet("/users")]`, `[HttpPost("...")]`, etc.
//!   * Class-level `[Route("api/users")]` is read as a prefix; if a
//!     method-level attribute carries its own literal path that path
//!     wins (it already includes the full route in conventional C#
//!     code). When the HTTP method attribute has no path argument, the
//!     class-level `[Route(...)]` value is used.
//!
//! ## Caveat
//!
//! Source-text scanning is best-effort — see `mod.rs::read_source`.

use super::{emit_route_with_suffix, list_all_nodes, read_source, FrameworkResolver};
use codegraph_core::{Language, Node};
use codegraph_db::{Database, Result};
use regex::Regex;
use std::sync::OnceLock;

pub struct AspNetResolver;

fn http_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        // [HttpGet], [HttpGet("/path")], [HttpPost(\"x\")]
        Regex::new(r#"\[Http(Get|Post|Put|Delete|Patch)(?:\(['"]([^'"]+)['"]\))?\]"#).unwrap()
    })
}

fn class_route_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r#"\[Route\(['"]([^'"]+)['"]\)\]"#).unwrap())
}

fn is_csharp(n: &Node) -> bool {
    n.language == Language::Csharp
}

fn has_aspnet_marker(src: &str) -> bool {
    src.contains("[ApiController]") || src.contains("using Microsoft.AspNetCore")
}

impl FrameworkResolver for AspNetResolver {
    fn name(&self) -> &'static str {
        "aspnet"
    }

    fn detect(&self, db: &Database) -> bool {
        let Ok(nodes) = list_all_nodes(db) else {
            return false;
        };
        nodes.iter().filter(|n| is_csharp(n)).any(|n| {
            read_source(&n.file_path)
                .map(|s| has_aspnet_marker(&s))
                .unwrap_or(false)
        })
    }

    fn resolve(&self, db: &Database) -> Result<usize> {
        let nodes = list_all_nodes(db)?;
        self.resolve_with_nodes(db, &nodes)
    }

    fn resolve_with_nodes(&self, db: &Database, nodes: &[Node]) -> Result<usize> {
        let mut written = 0usize;
        for n in nodes.iter().filter(|n| is_csharp(n)) {
            let Some(src) = read_source(&n.file_path) else {
                continue;
            };
            if !has_aspnet_marker(&src) {
                continue;
            }
            let class_prefix = class_route_re()
                .captures(&src)
                .map(|c| c[1].to_string())
                .unwrap_or_default();
            for (i, caps) in http_re().captures_iter(&src).enumerate() {
                let verb = &caps[1];
                let method = match verb {
                    "Get" => "GET",
                    "Post" => "POST",
                    "Put" => "PUT",
                    "Delete" => "DELETE",
                    "Patch" => "PATCH",
                    _ => "GET",
                };
                let path_str = caps
                    .get(2)
                    .map(|m| m.as_str().to_string())
                    .unwrap_or_else(|| {
                        if class_prefix.is_empty() {
                            "/".to_string()
                        } else if class_prefix.starts_with('/') {
                            class_prefix.clone()
                        } else {
                            format!("/{class_prefix}")
                        }
                    });
                let suffix = format!("src-{i}");
                if emit_route_with_suffix(db, n, self.name(), method, &path_str, &suffix)? {
                    written += 1;
                }
            }
        }
        Ok(written)
    }
}
