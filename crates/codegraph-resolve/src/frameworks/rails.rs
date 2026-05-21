//! Rails route resolver.
//!
//! ## Heuristic
//!
//! Rails projects are identified by the presence of a
//! `config/routes.rb` file in the indexed nodes. Resolution reads that
//! file (or files — a project can have multiple) and regex-scans for:
//!
//! 1. Literal route DSL: `get '/path' => 'ctrl#action'` /
//!    `post '/path', to: 'ctrl#action'`. Verbs: get|post|put|patch|
//!    delete|match.
//! 2. RESTful resource declarations: `resources :users` /
//!    `resource :session`. Each `resources` declaration fans out into
//!    the seven canonical REST routes.
//!
//! One `Route` node is emitted per literal/synthesised match. If the
//! routes file is unreachable the handler is silently skipped — no
//! fallback to graph-only heuristics.
//!
//! Deferred (matches the TS reference behaviour): `namespace`,
//! `scope`, `member`, `collection`, `concern`, and nested `resources`
//! blocks are not yet honoured. Paths are emitted as the declared
//! resource literal, without the parent namespace prefix.

use super::{emit_route_with_suffix, list_all_nodes, read_source, FrameworkResolver};
use codegraph_core::{Language, Node};
use codegraph_db::{Database, Result};
use regex::Regex;
use std::sync::OnceLock;

pub struct RailsResolver;

fn is_routes_rb(file_path: &str) -> bool {
    let p = file_path.replace('\\', "/");
    p == "config/routes.rb" || p.ends_with("/config/routes.rb")
}

fn is_handler_node(n: &Node) -> bool {
    n.language == Language::Ruby && is_routes_rb(&n.file_path)
}

/// Literal verbed routes: `get '/path' => 'ctrl#action'` /
/// `post '/path', to: 'ctrl#action'`. Mirrors the TS reference in
/// `codegraph/src/resolution/frameworks/ruby.ts`.
fn literal_route_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r#"\b(get|post|put|patch|delete|match)\s+['"]([^'"]+)['"]"#).unwrap()
    })
}

/// `resources :users` / `resource :session`.
fn resources_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r#"\b(resources?)\s+:(\w+)"#).unwrap())
}

/// Seven canonical REST routes for a given `resources :foo` block.
/// `resource :foo` (singular) drops the index/id pluralisation but we
/// keep the same shape — TS reference handles them identically.
fn rest_routes(resource: &str) -> Vec<(&'static str, String)> {
    vec![
        ("GET", format!("/{resource}")),
        ("GET", format!("/{resource}/new")),
        ("POST", format!("/{resource}")),
        ("GET", format!("/{resource}/:id")),
        ("GET", format!("/{resource}/:id/edit")),
        ("PATCH", format!("/{resource}/:id")),
        ("DELETE", format!("/{resource}/:id")),
    ]
}

impl FrameworkResolver for RailsResolver {
    fn name(&self) -> &'static str {
        "rails"
    }

    fn detect(&self, db: &Database) -> bool {
        let Ok(nodes) = list_all_nodes(db) else {
            return false;
        };
        nodes.iter().any(|n| is_routes_rb(&n.file_path))
    }

    fn resolve(&self, db: &Database) -> Result<usize> {
        let nodes = list_all_nodes(db)?;
        self.resolve_with_nodes(db, &nodes)
    }

    fn resolve_with_nodes(&self, db: &Database, nodes: &[Node]) -> Result<usize> {
        let mut written = 0usize;
        let mut seen_files: std::collections::HashSet<String> = std::collections::HashSet::new();
        for handler in nodes.iter().filter(|n| is_handler_node(n)) {
            if !seen_files.insert(handler.file_path.clone()) {
                continue;
            }
            let Some(src) = read_source(&handler.file_path) else {
                continue;
            };
            // 1) Literal verbed routes
            for caps in literal_route_re().captures_iter(&src) {
                let method = caps.get(1).unwrap().as_str().to_ascii_uppercase();
                let path = caps.get(2).unwrap().as_str();
                let suffix = format!("lit-{}", caps.get(0).unwrap().start());
                if emit_route_with_suffix(db, handler, self.name(), &method, path, &suffix)? {
                    written += 1;
                }
            }
            // 2) `resources :users` -> seven REST routes
            for caps in resources_re().captures_iter(&src) {
                let resource = caps.get(2).unwrap().as_str();
                let base_offset = caps.get(0).unwrap().start();
                for (i, (method, path)) in rest_routes(resource).into_iter().enumerate() {
                    let suffix = format!("res-{base_offset}-{i}");
                    if emit_route_with_suffix(db, handler, self.name(), method, &path, &suffix)? {
                        written += 1;
                    }
                }
            }
        }
        Ok(written)
    }
}
