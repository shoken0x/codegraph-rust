//! Gin (Go) route resolver.
//!
//! ## Heuristic
//!
//! Detection: any Go node whose source file references `gin.New()`
//! or `gin.Default()`.
//!
//! Resolution: scan candidate Go files for `<engine>.<VERB>("/path", ...)`
//! calls (`r.GET("/x", h)`) and emit one `Route` node per match.
//!
//! ## Caveat
//!
//! Source-text scanning is best-effort — see `mod.rs::read_source`.

use super::{emit_route_with_suffix, list_all_nodes, read_source, FrameworkResolver};
use codegraph_core::{Language, Node};
use codegraph_db::{Database, Result};
use regex::Regex;
use std::sync::OnceLock;

pub struct GinResolver;

fn route_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r#"\w+\.(GET|POST|PUT|DELETE|PATCH)\(['"]([^'"]+)['"]"#).unwrap())
}

fn is_go(n: &Node) -> bool {
    n.language == Language::Go
}

fn has_gin_marker(src: &str) -> bool {
    src.contains("gin.New()") || src.contains("gin.Default()")
}

impl FrameworkResolver for GinResolver {
    fn name(&self) -> &'static str {
        "gin"
    }

    fn detect(&self, db: &Database) -> bool {
        let Ok(nodes) = list_all_nodes(db) else {
            return false;
        };
        nodes.iter().filter(|n| is_go(n)).any(|n| {
            read_source(&n.file_path)
                .map(|s| has_gin_marker(&s))
                .unwrap_or(false)
        })
    }

    fn resolve(&self, db: &Database) -> Result<usize> {
        let nodes = list_all_nodes(db)?;
        self.resolve_with_nodes(db, &nodes)
    }

    fn resolve_with_nodes(&self, db: &Database, nodes: &[Node]) -> Result<usize> {
        let mut written = 0usize;
        for n in nodes.iter().filter(|n| is_go(n)) {
            let Some(src) = read_source(&n.file_path) else {
                continue;
            };
            if !has_gin_marker(&src) {
                continue;
            }
            for (i, caps) in route_re().captures_iter(&src).enumerate() {
                let method = match &caps[1] {
                    "GET" => "GET",
                    "POST" => "POST",
                    "PUT" => "PUT",
                    "DELETE" => "DELETE",
                    "PATCH" => "PATCH",
                    _ => "GET",
                };
                let path = &caps[2];
                let suffix = format!("src-{i}");
                if emit_route_with_suffix(db, n, self.name(), method, path, &suffix)? {
                    written += 1;
                }
            }
        }
        Ok(written)
    }
}
