//! Vapor (Swift) route resolver.
//!
//! ## Heuristic
//!
//! Detection: any Swift node whose source file references
//! `import Vapor` or `Vapor.Application`.
//!
//! Resolution: scan candidate Swift files for two patterns:
//!   1. `app.<verb>("/path") { ... }` — direct verb method on the
//!      application or any router.
//!   2. `app.routes.add(...)` — bare registration; emitted as a
//!      coarse `GET /` placeholder since the route literal is not
//!      always inline.
//!
//! ## Caveat
//!
//! Source-text scanning is best-effort — see `mod.rs::read_source`.

use super::{emit_route_with_suffix, list_all_nodes, read_source, FrameworkResolver};
use codegraph_core::{Language, Node};
use codegraph_db::{Database, Result};
use regex::Regex;
use std::sync::OnceLock;

pub struct VaporResolver;

fn verb_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r#"app\.(get|post|put|delete|patch)\(['"]([^'"]+)['"]"#).unwrap())
}

fn routes_add_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"app\.routes\.add\(").unwrap())
}

fn is_swift(n: &Node) -> bool {
    n.language == Language::Swift
}

fn has_vapor_marker(src: &str) -> bool {
    src.contains("import Vapor") || src.contains("Vapor.Application")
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

impl FrameworkResolver for VaporResolver {
    fn name(&self) -> &'static str {
        "vapor"
    }

    fn detect(&self, db: &Database) -> bool {
        let Ok(nodes) = list_all_nodes(db) else {
            return false;
        };
        nodes.iter().filter(|n| is_swift(n)).any(|n| {
            read_source(&n.file_path)
                .map(|s| has_vapor_marker(&s))
                .unwrap_or(false)
        })
    }

    fn resolve(&self, db: &Database) -> Result<usize> {
        let nodes = list_all_nodes(db)?;
        self.resolve_with_nodes(db, &nodes)
    }

    fn resolve_with_nodes(&self, db: &Database, nodes: &[Node]) -> Result<usize> {
        let mut written = 0usize;
        for n in nodes.iter().filter(|n| is_swift(n)) {
            let Some(src) = read_source(&n.file_path) else {
                continue;
            };
            if !has_vapor_marker(&src) {
                continue;
            }
            let mut i = 0usize;
            for caps in verb_re().captures_iter(&src) {
                let method = verb_to_method(&caps[1]);
                let path = &caps[2];
                let suffix = format!("src-{i}");
                if emit_route_with_suffix(db, n, self.name(), method, path, &suffix)? {
                    written += 1;
                }
                i += 1;
            }
            for _ in routes_add_re().captures_iter(&src) {
                let suffix = format!("add-{i}");
                if emit_route_with_suffix(db, n, self.name(), "GET", "/", &suffix)? {
                    written += 1;
                }
                i += 1;
            }
        }
        Ok(written)
    }
}
