//! SvelteKit route resolver.
//!
//! ## Heuristic
//!
//! Detection: any node whose recorded `file_path` contains the
//! `src/routes/` segment (matching either `/` or `\` separators).
//!
//! Resolution: filename-based routing.
//!   * `src/routes/<segments>/+page.svelte` -> `GET /<segments>`.
//!     A bare `src/routes/+page.svelte` -> `GET /`.
//!   * `src/routes/<segments>/+server.ts` (or `.js`) — scan exports
//!     named `GET|POST|PUT|DELETE|PATCH`, one route per match.
//!
//! Dynamic segments like `[id]` are passed through verbatim — SvelteKit's
//! own convention. We deliberately do not translate them to `:id`.
//!
//! ## Caveat
//!
//! Source-text scanning is best-effort — see `mod.rs::read_source`.

use super::{emit_route_with_suffix, list_all_nodes, read_source, FrameworkResolver};
use codegraph_core::Node;
use codegraph_db::{Database, Result};
use regex::Regex;
use std::sync::OnceLock;

pub struct SvelteKitResolver;

fn export_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"export\s+(?:async\s+)?(?:function|const)\s+(GET|POST|PUT|DELETE|PATCH)\b")
            .unwrap()
    })
}

fn norm_path(p: &str) -> String {
    p.replace('\\', "/")
}

fn under_routes(p: &str) -> bool {
    norm_path(p).contains("/src/routes/") || norm_path(p).starts_with("src/routes/")
}

fn route_path_from_file(p: &str) -> Option<String> {
    let n = norm_path(p);
    // Locate the segment after `src/routes/`.
    let idx = n.find("src/routes/")?;
    let after = &n[idx + "src/routes/".len()..];
    // Strip the trailing filename (e.g. `+page.svelte`, `+server.ts`).
    let dir = match after.rfind('/') {
        Some(slash) => &after[..slash],
        None => "",
    };
    if dir.is_empty() {
        Some("/".to_string())
    } else {
        Some(format!("/{dir}"))
    }
}

fn is_page_svelte(p: &str) -> bool {
    norm_path(p).ends_with("/+page.svelte") || norm_path(p).ends_with("+page.svelte")
}

fn is_server_endpoint(p: &str) -> bool {
    let n = norm_path(p);
    n.ends_with("/+server.ts") || n.ends_with("/+server.js")
}

impl FrameworkResolver for SvelteKitResolver {
    fn name(&self) -> &'static str {
        "sveltekit"
    }

    fn detect(&self, db: &Database) -> bool {
        let Ok(nodes) = list_all_nodes(db) else {
            return false;
        };
        nodes.iter().any(|n| under_routes(&n.file_path))
    }

    fn resolve(&self, db: &Database) -> Result<usize> {
        let nodes = list_all_nodes(db)?;
        self.resolve_with_nodes(db, &nodes)
    }

    fn resolve_with_nodes(&self, db: &Database, nodes: &[Node]) -> Result<usize> {
        let mut written = 0usize;
        for n in nodes.iter().filter(|n| under_routes(&n.file_path)) {
            if is_page_svelte(&n.file_path) {
                if let Some(path) = route_path_from_file(&n.file_path) {
                    if emit_route_with_suffix(db, n, self.name(), "GET", &path, "page")? {
                        written += 1;
                    }
                }
            } else if is_server_endpoint(&n.file_path) {
                let Some(src) = read_source(&n.file_path) else {
                    continue;
                };
                let Some(path) = route_path_from_file(&n.file_path) else {
                    continue;
                };
                for (i, caps) in export_re().captures_iter(&src).enumerate() {
                    let method = &caps[1];
                    let suffix = format!("server-{i}");
                    if emit_route_with_suffix(db, n, self.name(), method, &path, &suffix)? {
                        written += 1;
                    }
                }
            }
        }
        Ok(written)
    }
}
