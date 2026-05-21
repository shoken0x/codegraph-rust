//! Actix-web (Rust) route resolver.
//!
//! ## Heuristic
//!
//! Detection: any Rust node whose source file mentions `actix_web::`
//! or `use actix_web`.
//!
//! Resolution: scan candidate Rust files for two patterns:
//!   1. Builder form: `.route("/path", web::get())`
//!   2. Proc-macro form: `#[get("/path")]`, `#[post(...)]`, etc.
//!
//! ## Caveat
//!
//! Source-text scanning is best-effort — see `mod.rs::read_source`.

use super::{emit_route_with_suffix, list_all_nodes, read_source, FrameworkResolver};
use codegraph_core::{Language, Node};
use codegraph_db::{Database, Result};
use regex::Regex;
use std::sync::OnceLock;

pub struct ActixResolver;

fn builder_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r#"\.route\(['"]([^'"]+)['"],\s*web::(get|post|put|delete|patch)\(\)\)"#)
            .unwrap()
    })
}

fn macro_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r#"#\[(get|post|put|delete|patch)\(['"]([^'"]+)['"]\)\]"#).unwrap()
    })
}

fn is_rust(n: &Node) -> bool {
    n.language == Language::Rust
}

/// Look for the marker on a non-comment line. Anchoring at line start
/// (skipping leading whitespace) keeps the resolver's own source file —
/// which describes the marker in its module docs — from self-detecting.
fn has_actix_marker(src: &str) -> bool {
    src.lines().any(|raw| {
        let line = raw.trim_start();
        if line.starts_with("//") || line.starts_with("/*") || line.starts_with('*') {
            return false;
        }
        line.starts_with("use actix_web") || line.starts_with("use ::actix_web")
    })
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

impl FrameworkResolver for ActixResolver {
    fn name(&self) -> &'static str {
        "actix"
    }

    fn detect(&self, db: &Database) -> bool {
        let Ok(nodes) = list_all_nodes(db) else {
            return false;
        };
        nodes.iter().filter(|n| is_rust(n)).any(|n| {
            read_source(&n.file_path)
                .map(|s| has_actix_marker(&s))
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
            if !has_actix_marker(&src) {
                continue;
            }
            let mut i = 0usize;
            for caps in builder_re().captures_iter(&src) {
                let path = &caps[1];
                let method = verb_to_method(&caps[2]);
                let suffix = format!("src-{i}");
                if emit_route_with_suffix(db, n, self.name(), method, path, &suffix)? {
                    written += 1;
                }
                i += 1;
            }
            for caps in macro_re().captures_iter(&src) {
                let method = verb_to_method(&caps[1]);
                let path = &caps[2];
                let suffix = format!("src-{i}");
                if emit_route_with_suffix(db, n, self.name(), method, path, &suffix)? {
                    written += 1;
                }
                i += 1;
            }
        }
        Ok(written)
    }
}
