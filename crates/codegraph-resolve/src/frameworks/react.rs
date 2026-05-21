//! React Router route resolver.
//!
//! ## Heuristic
//!
//! Detection: any node that lives in a `.tsx`/`.jsx` file whose source
//! mentions `from "react-router"` or `from 'react-router-dom'`, OR any
//! node living in a `package.json` whose contents mention
//! `react-router-dom` / `react-router`. The cheaper check (node file
//! path ends with `.tsx`/`.jsx` + source mentions react-router) is
//! enough to avoid touching every JS file in a non-react project.
//!
//! Resolution scans JSX/TSX source for the two routing literals that
//! React Router actually parses at runtime:
//!
//! 1. **JSX `<Route>` elements**:
//!    `<Route path="/users" element={<UserList />} />`. We accept both
//!    single- and double-quoted path values. Method is always `GET`
//!    (React Router doesn't distinguish HTTP verbs — these are
//!    client-side routes).
//! 2. **Object-literal `{ path: '/users', … }` entries** passed to
//!    `createBrowserRouter` / `createRoutesFromElements` /
//!    `useRoutes`. We match `path: 'literal'` inside any JS/TS source
//!    that also mentions one of those router constructors, so plain
//!    objects in unrelated code don't produce false positives.
//!
//! ## Caveats
//!
//! * Source-text scanning is best-effort — see `mod.rs::read_source`.
//! * Skip handlers whose source isn't readable; do not fall back to
//!   graph-only heuristics (that re-introduces the false-positive bug
//!   v0.3.0 fixed).

use super::{emit_route_with_suffix, list_all_nodes, read_source, FrameworkResolver};
use codegraph_core::{Language, Node};
use codegraph_db::{Database, Result};
use regex::Regex;
use std::collections::HashSet;
use std::sync::OnceLock;

pub struct ReactResolver;

fn jsx_route_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    // <Route path="…"  …>  — also matches self-closing.
    RE.get_or_init(|| Regex::new(r#"<Route\b[^>]*\bpath\s*=\s*['"]([^'"]+)['"]"#).unwrap())
}

fn object_route_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    // { path: "…", element: … } — match `path:` key with quoted value.
    RE.get_or_init(|| Regex::new(r#"\bpath\s*:\s*['"]([^'"]+)['"]"#).unwrap())
}

fn has_react_router_import(src: &str) -> bool {
    src.contains("from \"react-router-dom\"")
        || src.contains("from 'react-router-dom'")
        || src.contains("from \"react-router\"")
        || src.contains("from 'react-router'")
}

fn has_router_constructor(src: &str) -> bool {
    src.contains("createBrowserRouter")
        || src.contains("createRoutesFromElements")
        || src.contains("useRoutes")
        || src.contains("createHashRouter")
        || src.contains("createMemoryRouter")
}

fn is_jsx_tsx_lang(lang: Language) -> bool {
    matches!(
        lang,
        Language::Jsx | Language::Tsx | Language::Javascript | Language::Typescript
    )
}

fn is_jsx_tsx_file(path: &str) -> bool {
    let p = path.to_ascii_lowercase();
    p.ends_with(".jsx") || p.ends_with(".tsx")
}

fn is_package_json(path: &str) -> bool {
    let p = path.replace('\\', "/");
    p.ends_with("/package.json") || p == "package.json"
}

impl FrameworkResolver for ReactResolver {
    fn name(&self) -> &'static str {
        "react"
    }

    fn detect(&self, db: &Database) -> bool {
        let Ok(nodes) = list_all_nodes(db) else {
            return false;
        };
        // 1. package.json mentions react-router(-dom).
        for n in nodes.iter().filter(|n| is_package_json(&n.file_path)) {
            if let Some(src) = read_source(&n.file_path) {
                if src.contains("react-router-dom") || src.contains("react-router") {
                    return true;
                }
            }
        }
        // 2. any .tsx/.jsx file imports from react-router(-dom).
        let mut seen: HashSet<String> = HashSet::new();
        for n in nodes
            .iter()
            .filter(|n| is_jsx_tsx_file(&n.file_path) && is_jsx_tsx_lang(n.language))
        {
            if !seen.insert(n.file_path.clone()) {
                continue;
            }
            if let Some(src) = read_source(&n.file_path) {
                if has_react_router_import(&src) {
                    return true;
                }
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
        let mut seen_files: HashSet<String> = HashSet::new();
        for handler in nodes.iter().filter(|n: &&Node| is_jsx_tsx_lang(n.language)) {
            if !seen_files.insert(handler.file_path.clone()) {
                continue;
            }
            let Some(src) = read_source(&handler.file_path) else {
                continue;
            };
            // Only scan files that look like they participate in
            // React Router — either via an explicit import or by
            // using one of the router constructors directly.
            let has_import = has_react_router_import(&src);
            let has_ctor = has_router_constructor(&src);
            if !has_import && !has_ctor {
                continue;
            }

            // JSX `<Route path="…">` matches.
            for caps in jsx_route_re().captures_iter(&src) {
                let path = caps.get(1).unwrap().as_str();
                let suffix = format!("jsx-{}", caps.get(0).unwrap().start());
                if emit_route_with_suffix(db, handler, self.name(), "GET", path, &suffix)? {
                    written += 1;
                }
            }

            // Object-literal `{ path: '…', element: … }` matches — only
            // when a router constructor is present, to keep `path:`-
            // shaped keys in unrelated code from polluting the graph.
            if has_ctor {
                for caps in object_route_re().captures_iter(&src) {
                    let path = caps.get(1).unwrap().as_str();
                    let suffix = format!("obj-{}", caps.get(0).unwrap().start());
                    if emit_route_with_suffix(db, handler, self.name(), "GET", path, &suffix)? {
                        written += 1;
                    }
                }
            }
        }
        Ok(written)
    }
}
