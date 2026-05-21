//! Vue Router route resolver.
//!
//! ## Heuristic
//!
//! Detection: any node in a `.vue` file, OR any JS/TS file whose source
//! imports from `vue-router`, OR a `package.json` listing `vue-router`
//! in its dependency map.
//!
//! Resolution scans JS/TS source for the Vue Router routing literal:
//!
//! ```js
//! const routes = [
//!   { path: '/users', component: UserList },
//!   { path: '/about', component: () => import('./About.vue') },
//! ];
//! createRouter({ routes });
//! ```
//!
//! We match `path: 'literal'` entries, but only in files that also
//! mention `createRouter` / `VueRouter` / a `vue-router` import — so
//! plain objects in unrelated code don't produce false positives. Vue
//! Router routes don't carry HTTP verbs, so all emitted routes use
//! `GET` as a synthetic method.
//!
//! ## Caveats
//!
//! * Source-text scanning is best-effort — see `mod.rs::read_source`.
//! * Skip handlers whose source isn't readable; do not fall back to
//!   graph-only heuristics.

use super::{emit_route_with_suffix, list_all_nodes, read_source, FrameworkResolver};
use codegraph_core::{Language, Node};
use codegraph_db::{Database, Result};
use regex::Regex;
use std::collections::HashSet;
use std::sync::OnceLock;

pub struct VueResolver;

fn object_route_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r#"\bpath\s*:\s*['"]([^'"]+)['"]"#).unwrap())
}

fn has_vue_router_marker(src: &str) -> bool {
    src.contains("from \"vue-router\"")
        || src.contains("from 'vue-router'")
        || src.contains("createRouter(")
        || src.contains("VueRouter(")
}

fn is_js_ts_or_vue_lang(lang: Language) -> bool {
    matches!(
        lang,
        Language::Javascript | Language::Typescript | Language::Jsx | Language::Tsx | Language::Vue
    )
}

fn is_vue_file(path: &str) -> bool {
    path.to_ascii_lowercase().ends_with(".vue")
}

fn is_package_json(path: &str) -> bool {
    let p = path.replace('\\', "/");
    p.ends_with("/package.json") || p == "package.json"
}

impl FrameworkResolver for VueResolver {
    fn name(&self) -> &'static str {
        "vue"
    }

    fn detect(&self, db: &Database) -> bool {
        let Ok(nodes) = list_all_nodes(db) else {
            return false;
        };
        // 1. any node in a .vue file.
        if nodes.iter().any(|n| is_vue_file(&n.file_path)) {
            return true;
        }
        // 2. package.json mentions vue-router.
        for n in nodes.iter().filter(|n| is_package_json(&n.file_path)) {
            if let Some(src) = read_source(&n.file_path) {
                if src.contains("vue-router") {
                    return true;
                }
            }
        }
        // 3. any JS/TS file imports from vue-router.
        let mut seen: HashSet<String> = HashSet::new();
        for n in nodes.iter().filter(|n| is_js_ts_or_vue_lang(n.language)) {
            if !seen.insert(n.file_path.clone()) {
                continue;
            }
            if let Some(src) = read_source(&n.file_path) {
                if has_vue_router_marker(&src) {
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
        for handler in nodes
            .iter()
            .filter(|n: &&Node| is_js_ts_or_vue_lang(n.language))
        {
            if !seen_files.insert(handler.file_path.clone()) {
                continue;
            }
            let Some(src) = read_source(&handler.file_path) else {
                continue;
            };
            if !has_vue_router_marker(&src) {
                continue;
            }
            for caps in object_route_re().captures_iter(&src) {
                let path = caps.get(1).unwrap().as_str();
                let suffix = format!("obj-{}", caps.get(0).unwrap().start());
                if emit_route_with_suffix(db, handler, self.name(), "GET", path, &suffix)? {
                    written += 1;
                }
            }
        }
        Ok(written)
    }
}
