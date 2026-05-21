//! FastAPI route resolver.
//!
//! ## Heuristic
//!
//! Detection looks for any Python node whose source file contains
//! `from fastapi import` or a `FastAPI(` constructor call.
//!
//! Resolution scans the source text of each candidate Python file for
//! `@app.<verb>(...)` / `@router.<verb>(...)` decorators and emits one
//! `Route` node per literal path discovered. If no decorator matches
//! in a candidate file, we fall back to the function-name heuristic
//! (`get_users` -> `GET /users`).
//!
//! ## Caveat
//!
//! Source-text scanning is best-effort — it requires the indexer to
//! have run from the project root so the absolute file paths recorded
//! in the DB are still valid. If `read_to_string` fails we silently
//! drop to the function-name fallback.

use super::{emit_route_with_suffix, list_all_nodes, read_source, FrameworkResolver};
use codegraph_core::{Language, Node, NodeKind};
use codegraph_db::{Database, Result};
use regex::Regex;
use std::sync::OnceLock;

pub struct FastApiResolver;

fn decorator_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r#"@(?:app|router)\.(get|post|put|delete|patch)\(['"]([^'"]+)['"]"#).unwrap()
    })
}

fn is_python(n: &Node) -> bool {
    n.language == Language::Python
}

fn has_fastapi_marker(src: &str) -> bool {
    src.contains("from fastapi import") || src.contains("FastAPI(")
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

impl FrameworkResolver for FastApiResolver {
    fn name(&self) -> &'static str {
        "fastapi"
    }

    fn detect(&self, db: &Database) -> bool {
        let Ok(nodes) = list_all_nodes(db) else {
            return false;
        };
        nodes.iter().filter(|n| is_python(n)).any(|n| {
            read_source(&n.file_path)
                .map(|s| has_fastapi_marker(&s))
                .unwrap_or(false)
        })
    }

    fn resolve(&self, db: &Database) -> Result<usize> {
        let nodes = list_all_nodes(db)?;
        self.resolve_with_nodes(db, &nodes)
    }

    fn resolve_with_nodes(&self, db: &Database, nodes: &[Node]) -> Result<usize> {
        let mut written = 0usize;
        for n in nodes.iter().filter(|n| is_python(n)) {
            let Some(src) = read_source(&n.file_path) else {
                continue;
            };
            if !has_fastapi_marker(&src) {
                continue;
            }
            let mut matched = false;
            for (i, caps) in decorator_re().captures_iter(&src).enumerate() {
                matched = true;
                let method = verb_to_method(&caps[1]);
                let path = &caps[2];
                let suffix = format!("src-{i}");
                if emit_route_with_suffix(db, n, self.name(), method, path, &suffix)? {
                    written += 1;
                }
            }
            if !matched && matches!(n.kind, NodeKind::Function | NodeKind::Method) {
                // function-name fallback
                let path = format!("/{}", n.name.replace('_', "-"));
                if emit_route_with_suffix(db, n, self.name(), "GET", &path, "fallback")? {
                    written += 1;
                }
            }
        }
        Ok(written)
    }
}
