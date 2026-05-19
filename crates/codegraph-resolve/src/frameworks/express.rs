//! Express.js route resolver (MVP).
//!
//! ## Heuristic
//!
//! Express handlers in real codebases live in JS/TS files and are
//! registered with `app.get(...)` / `router.post(...)` calls. Without
//! source-text scanning (see `mod.rs` for why) we approximate this by
//! looking at function/method nodes whose **name** begins with an
//! HTTP verb (`get`, `post`, `put`, `delete`, `patch`) — e.g.
//! `getUsers`, `postLogin` — in a JS/TS file.
//!
//! False positives are possible (a method called `getById` on a
//! non-Express class will still match) but they're cheap and the
//! emitted `Route` node is clearly labelled with the framework name
//! so downstream consumers can filter.

use super::{emit_route, list_all_nodes, FrameworkResolver};
use codegraph_core::{Language, Node, NodeKind};
use codegraph_db::{Database, Result};

pub struct ExpressResolver;

const HTTP_VERBS: &[&str] = &["get", "post", "put", "delete", "patch"];

fn is_js_ts(lang: Language) -> bool {
    matches!(
        lang,
        Language::Javascript | Language::Typescript | Language::Jsx | Language::Tsx
    )
}

fn is_handler_node(n: &Node) -> bool {
    if !matches!(n.kind, NodeKind::Function | NodeKind::Method) {
        return false;
    }
    if !is_js_ts(n.language) {
        return false;
    }
    let lower = n.name.to_ascii_lowercase();
    HTTP_VERBS.iter().any(|verb| lower.starts_with(verb))
}

/// Pull the HTTP method out of a handler name like `getUsers` -> `GET`.
fn method_for(name: &str) -> &'static str {
    let lower = name.to_ascii_lowercase();
    for verb in HTTP_VERBS {
        if lower.starts_with(verb) {
            return match *verb {
                "get" => "GET",
                "post" => "POST",
                "put" => "PUT",
                "delete" => "DELETE",
                "patch" => "PATCH",
                _ => "GET",
            };
        }
    }
    "GET"
}

/// Path guess from `getUsers` / `routes/users.ts` -> `/users`.
fn path_for(handler: &Node) -> String {
    // Prefer the basename of the containing file, which in idiomatic
    // Express layouts is the resource name (`routes/users.ts`).
    let file = handler.file_path.replace('\\', "/");
    let base = file
        .rsplit('/')
        .next()
        .and_then(|s| s.strip_suffix(".ts").or_else(|| s.strip_suffix(".js")))
        .unwrap_or("");
    if !base.is_empty() && base != "index" {
        return format!("/{base}");
    }
    // Fallback: strip verb prefix from the handler name.
    let lower = handler.name.to_ascii_lowercase();
    for verb in HTTP_VERBS {
        if let Some(rest) = lower.strip_prefix(verb) {
            if !rest.is_empty() {
                return format!("/{rest}");
            }
        }
    }
    "/".to_string()
}

impl FrameworkResolver for ExpressResolver {
    fn name(&self) -> &'static str {
        "express"
    }

    fn detect(&self, db: &Database) -> bool {
        let Ok(nodes) = list_all_nodes(db) else {
            return false;
        };
        nodes.iter().any(is_handler_node)
    }

    fn resolve(&self, db: &Database) -> Result<usize> {
        let nodes = list_all_nodes(db)?;
        let mut written = 0usize;
        for n in nodes.iter().filter(|n| is_handler_node(n)) {
            if emit_route(db, n, self.name(), method_for(&n.name), &path_for(n))? {
                written += 1;
            }
        }
        Ok(written)
    }
}
