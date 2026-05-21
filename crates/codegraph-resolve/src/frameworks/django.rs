//! Django route resolver.
//!
//! ## Heuristic
//!
//! Django URLconfs live in files named `urls.py`. Detection picks up
//! any Python node whose containing file ends in `/urls.py` (or is
//! exactly `urls.py`).
//!
//! Resolution reads each candidate `urls.py` and regex-scans for the
//! literal route registrations:
//!
//! ```python
//! path("api/v1/users/", views.list_users)
//! re_path(r"^users/(?P<pk>\d+)/$", views.show)
//! url(r"^legacy/$", views.legacy)
//! ```
//!
//! One `Route` node is emitted per literal match. If the source file
//! is unreachable, the handler is silently skipped — no fallback to
//! graph-only heuristics.
//!
//! Deferred (matches the TS reference): `include(...)` patterns and
//! handler-expression resolution are not yet mirrored here. We only
//! capture the URL literal — that's sufficient for surfacing the route
//! in the graph.

use super::{emit_route_with_suffix, list_all_nodes, read_source, FrameworkResolver};
use codegraph_core::{Language, Node};
use codegraph_db::{Database, Result};
use regex::Regex;
use std::sync::OnceLock;

pub struct DjangoResolver;

fn is_urls_py(file_path: &str) -> bool {
    let n = file_path.replace('\\', "/");
    n == "urls.py" || n.ends_with("/urls.py")
}

fn is_handler_node(n: &Node) -> bool {
    n.language == Language::Python && is_urls_py(&n.file_path)
}

/// Mirror of the TS reference regex in
/// `codegraph/src/resolution/frameworks/python.ts`:
/// `path|re_path|url('literal', handler)`.
fn route_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r#"\b(?:path|re_path|url)\s*\(\s*r?['"]([^'"]+)['"]"#).unwrap())
}

impl FrameworkResolver for DjangoResolver {
    fn name(&self) -> &'static str {
        "django"
    }

    fn detect(&self, db: &Database) -> bool {
        let Ok(nodes) = list_all_nodes(db) else {
            return false;
        };
        nodes
            .iter()
            .any(|n| n.language == Language::Python && is_urls_py(&n.file_path))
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
            for caps in route_re().captures_iter(&src) {
                let url = caps.get(1).unwrap().as_str();
                // Django routes don't carry an HTTP method in the URL
                // declaration itself (that lives on the view). Use
                // GET as the conventional placeholder, matching what
                // FastAPI's fallback does.
                let suffix = format!("src-{}", caps.get(0).unwrap().start());
                let path_with_slash = if url.starts_with('/') {
                    url.to_string()
                } else {
                    format!("/{url}")
                };
                if emit_route_with_suffix(
                    db,
                    handler,
                    self.name(),
                    "GET",
                    &path_with_slash,
                    &suffix,
                )? {
                    written += 1;
                }
            }
        }
        Ok(written)
    }
}
