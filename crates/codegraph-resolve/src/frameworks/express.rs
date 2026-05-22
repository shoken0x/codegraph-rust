//! Express.js route resolver.
//!
//! ## Heuristic
//!
//! Detection identifies JS/TS function/method nodes whose name begins
//! with an HTTP verb (`getUsers`, `postLogin`, …) — those are the
//! candidate handler files. This matches the historical Rust behaviour
//! and is cheap because it operates on indexed nodes only.
//!
//! Resolution reads each candidate file's source and regex-scans for
//! Express's literal route-registration syntax:
//!
//! ```js
//! app.get('/users', handler);
//! router.post("/items", handler);
//! ```
//!
//! Matching verbs: `get|post|put|patch|delete|all|use`. Both single and
//! double quotes are accepted. One `Route` node is emitted per literal
//! match, disambiguated by byte offset so multiple routes in one file
//! don't collide on the synthetic route id.
//!
//! If the source file is unreachable (missing on disk or filtered by
//! [`super::is_test_path`]), the handler is silently skipped — we do
//! not fall back to name-based heuristics, which were the source of
//! prior false positives.

use super::{emit_route_with_suffix, list_all_nodes, read_source, FrameworkResolver};
use codegraph_core::{Language, Node, NodeKind};
use codegraph_db::{Database, Result};
use regex::Regex;
use std::sync::OnceLock;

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

/// Mirror of the TS reference regex in
/// `codegraph/src/resolution/frameworks/express.ts`:
/// `(app|router).METHOD('/path', handler)`.
fn route_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r#"\b(?:app|router)\.(get|post|put|patch|delete|all|use)\s*\(\s*['"]([^'"]+)['"]"#,
        )
        .unwrap()
    })
}

impl FrameworkResolver for ExpressResolver {
    fn name(&self) -> &'static str {
        "express"
    }

    fn detect(&self, db: &Database) -> bool {
        // Detection requires BOTH:
        //   (a) a JS/TS handler-named function/method (`getUsers`,
        //       `postLogin`, …), AND
        //   (b) at least one of the candidate files actually contains
        //       Express's literal route-registration syntax
        //       (`app.METHOD(...)` or `router.METHOD(...)`).
        //
        // Without (b), the verb-prefix heuristic alone false-positives
        // on any JS-containing codebase — `getInstance`, `getState`,
        // `postMessage`, etc. are ubiquitous. Adding the regex check
        // prevents detection from firing on (e.g.) a Rails project
        // whose `public/assets/js/application.js` bundle ships React
        // utilities, which previously masked detection of the real
        // framework (the `Framework express: 0 route edges` symptom).
        let Ok(nodes) = list_all_nodes(db) else {
            return false;
        };
        let mut seen_files: std::collections::HashSet<String> = std::collections::HashSet::new();
        for n in nodes.iter().filter(|n| is_handler_node(n)) {
            if !seen_files.insert(n.file_path.clone()) {
                continue;
            }
            let Some(src) = read_source(&n.file_path) else {
                continue;
            };
            if route_re().is_match(&src) {
                return true;
            }
        }
        false
    }

    fn resolve(&self, db: &Database) -> Result<usize> {
        let nodes = list_all_nodes(db)?;
        self.resolve_with_nodes(db, &nodes)
    }

    fn resolve_with_nodes(&self, db: &Database, nodes: &[Node]) -> Result<usize> {
        let mut written = 0usize;
        // Dedupe candidate files so we don't re-scan the same source
        // once per handler living in it — multiple handler nodes in
        // one file are the common case.
        let mut seen_files: std::collections::HashSet<String> = std::collections::HashSet::new();
        for handler in nodes.iter().filter(|n| is_handler_node(n)) {
            if !seen_files.insert(handler.file_path.clone()) {
                continue;
            }
            let Some(src) = read_source(&handler.file_path) else {
                // No source = no literal routes. Per the v0.3.0 spec
                // we DO NOT fall back to graph-only heuristics.
                continue;
            };
            for caps in route_re().captures_iter(&src) {
                let method = caps.get(1).unwrap().as_str().to_ascii_uppercase();
                let path = caps.get(2).unwrap().as_str();
                if method == "USE" && !path.starts_with('/') {
                    // Mirrors the TS resolver: `app.use("logger")` etc.
                    continue;
                }
                let suffix = format!("src-{}", caps.get(0).unwrap().start());
                if emit_route_with_suffix(db, handler, self.name(), &method, path, &suffix)? {
                    written += 1;
                }
            }
        }
        Ok(written)
    }
}
