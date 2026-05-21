//! Flask route resolver.
//!
//! ## Heuristic
//!
//! Detection: any Python node whose source file contains
//! `from flask import` or `Flask(`.
//!
//! Resolution: regex-scan candidate files for
//! `@app.route('/path', methods=['POST'])` / `@bp.route(...)`. If a
//! `methods=[...]` argument is present, one `Route` node is emitted
//! per listed method; otherwise we default to `GET`.
//!
//! ## Caveat
//!
//! See `mod.rs::read_source` — source scanning depends on the indexer
//! having recorded reachable absolute paths.

use super::{emit_route_with_suffix, list_all_nodes, read_source, FrameworkResolver};
use codegraph_core::{Language, Node};
use codegraph_db::{Database, Result};
use regex::Regex;
use std::sync::OnceLock;

pub struct FlaskResolver;

fn route_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r#"@(?:app|bp)\.route\(['"]([^'"]+)['"](?:\s*,\s*methods\s*=\s*\[([^\]]+)\])?"#)
            .unwrap()
    })
}

fn is_python(n: &Node) -> bool {
    n.language == Language::Python
}

fn has_flask_marker(src: &str) -> bool {
    src.contains("from flask import") || src.contains("Flask(")
}

fn parse_methods(raw: Option<&str>) -> Vec<String> {
    match raw {
        None => vec!["GET".to_string()],
        Some(s) => s
            .split(',')
            .map(|m| {
                m.trim()
                    .trim_matches(|c| c == '\'' || c == '"')
                    .to_ascii_uppercase()
            })
            .filter(|m| !m.is_empty())
            .collect(),
    }
}

impl FrameworkResolver for FlaskResolver {
    fn name(&self) -> &'static str {
        "flask"
    }

    fn detect(&self, db: &Database) -> bool {
        let Ok(nodes) = list_all_nodes(db) else {
            return false;
        };
        nodes.iter().filter(|n| is_python(n)).any(|n| {
            read_source(&n.file_path)
                .map(|s| has_flask_marker(&s))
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
            if !has_flask_marker(&src) {
                continue;
            }
            for (i, caps) in route_re().captures_iter(&src).enumerate() {
                let path = caps.get(1).map(|m| m.as_str()).unwrap_or("/").to_string();
                let methods = parse_methods(caps.get(2).map(|m| m.as_str()));
                for (j, method) in methods.iter().enumerate() {
                    let suffix = format!("src-{i}-{j}");
                    if emit_route_with_suffix(db, n, self.name(), method, &path, &suffix)? {
                        written += 1;
                    }
                }
            }
        }
        Ok(written)
    }
}
