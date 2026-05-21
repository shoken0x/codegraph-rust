//! Axum (Rust) route resolver.
//!
//! ## Heuristic
//!
//! Detection: any Rust node whose source file mentions `use axum`
//! or `axum::Router`.
//!
//! Resolution: scan candidate Rust files for
//! `.route("/path", get(handler))` (also post/put/delete/patch).
//!
//! ## Caveat
//!
//! Source-text scanning is best-effort — see `mod.rs::read_source`.

use super::{emit_route_with_suffix, list_all_nodes, read_source, FrameworkResolver};
use codegraph_core::{Language, Node};
use codegraph_db::{Database, Result};
use regex::Regex;
use std::sync::OnceLock;

pub struct AxumResolver;

fn route_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r#"\.route\(['"]([^'"]+)['"],\s*(get|post|put|delete|patch)\("#).unwrap()
    })
}

/// Marker check that ignores comments + string literals (avoids
/// self-detect from this resolver's own module docs and from the
/// `"axum::Router"` literal inside the marker check itself).
///
/// Requiring the line to START with `use axum` is sufficient — real
/// projects always have a `use axum::...;` somewhere even if they
/// also use `axum::Router` qualified. Detection costs little; we'd
/// rather miss a synthetic test that has no `use` than over-match.
fn has_axum_marker(src: &str) -> bool {
    src.lines().any(|raw| {
        let line = raw.trim_start();
        if line.starts_with("//") || line.starts_with("/*") || line.starts_with('*') {
            return false;
        }
        line.starts_with("use axum")
    })
}

fn is_rust(n: &Node) -> bool {
    n.language == Language::Rust
}

fn verb_to_method(verb: &str) -> &'static str {
    match verb {
        "get" => "GET",
        "post" => "POST",
        "put" => "PUT",
        "delete" => "DELETE",
        "patch" => "PATCH",
        _ => "GET",
    }
}

impl FrameworkResolver for AxumResolver {
    fn name(&self) -> &'static str {
        "axum"
    }

    fn detect(&self, db: &Database) -> bool {
        let Ok(nodes) = list_all_nodes(db) else {
            return false;
        };
        nodes.iter().filter(|n| is_rust(n)).any(|n| {
            read_source(&n.file_path)
                .map(|s| has_axum_marker(&s))
                .unwrap_or(false)
        })
    }

    fn resolve(&self, db: &Database) -> Result<usize> {
        let nodes = list_all_nodes(db)?;
        self.resolve_with_nodes(db, &nodes)
    }

    fn resolve_with_nodes(&self, db: &Database, nodes: &[Node]) -> Result<usize> {
        let mut written = 0usize;
        for n in nodes.iter().filter(|n| is_rust(n)) {
            let Some(src) = read_source(&n.file_path) else {
                continue;
            };
            if !has_axum_marker(&src) {
                continue;
            }
            for (i, caps) in route_re().captures_iter(&src).enumerate() {
                let path = &caps[1];
                let method = verb_to_method(&caps[2]);
                let suffix = format!("src-{i}");
                if emit_route_with_suffix(db, n, self.name(), method, path, &suffix)? {
                    written += 1;
                }
            }
        }
        Ok(written)
    }
}
