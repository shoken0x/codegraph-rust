//! Laravel route resolver.
//!
//! ## Heuristic
//!
//! Detection: any PHP node whose file path contains a `routes/`
//! directory segment, or any node whose path looks like a
//! `composer.json` (Laravel's project manifest).
//!
//! Resolution: scan every PHP file under `routes/` with the regex
//! `Route::<verb>('/path', ...)` and emit one `Route` node per match.
//!
//! ## Caveat
//!
//! Source-text scanning is best-effort — see `mod.rs::read_source`.

use super::{emit_route_with_suffix, list_all_nodes, read_source, FrameworkResolver};
use codegraph_core::{Language, Node};
use codegraph_db::{Database, Result};
use regex::Regex;
use std::sync::OnceLock;

pub struct LaravelResolver;

fn route_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r#"Route::(get|post|put|delete|patch)\(['"]([^'"]+)['"]"#).unwrap()
    })
}

fn is_routes_php(n: &Node) -> bool {
    if n.language != Language::Php {
        return false;
    }
    let p = n.file_path.replace('\\', "/");
    p.contains("/routes/") || p.starts_with("routes/")
}

fn is_composer(n: &Node) -> bool {
    let p = n.file_path.replace('\\', "/");
    p == "composer.json" || p.ends_with("/composer.json")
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

impl FrameworkResolver for LaravelResolver {
    fn name(&self) -> &'static str {
        "laravel"
    }

    fn detect(&self, db: &Database) -> bool {
        let Ok(nodes) = list_all_nodes(db) else {
            return false;
        };
        nodes.iter().any(|n| is_composer(n) || is_routes_php(n))
    }

    fn resolve(&self, db: &Database) -> Result<usize> {
        let nodes = list_all_nodes(db)?;
        self.resolve_with_nodes(db, &nodes)
    }

    fn resolve_with_nodes(&self, db: &Database, nodes: &[Node]) -> Result<usize> {
        let mut written = 0usize;
        for n in nodes.iter().filter(|n| is_routes_php(n)) {
            let Some(src) = read_source(&n.file_path) else {
                continue;
            };
            for (i, caps) in route_re().captures_iter(&src).enumerate() {
                let method = verb_to_method(&caps[1]);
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
