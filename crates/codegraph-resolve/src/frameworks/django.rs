//! Django route resolver (MVP).
//!
//! ## Heuristic
//!
//! Django URLconfs live in files named `urls.py`. Any Python node in
//! a path ending `/urls.py` (or exactly `urls.py`) is treated as a
//! route binding. We emit one `Route` node per such node.
//!
//! The TS implementation reads the source and pulls the literal
//! `path("api/v1/...")` strings; we can't here (see `mod.rs` for the
//! source-text gap), so the emitted path guess is derived from the
//! handler's name.

use super::{emit_route, list_all_nodes, FrameworkResolver};
use codegraph_core::{Language, Node};
use codegraph_db::{Database, Result};

pub struct DjangoResolver;

fn is_urls_py(file_path: &str) -> bool {
    let n = file_path.replace('\\', "/");
    n == "urls.py" || n.ends_with("/urls.py")
}

fn is_handler_node(n: &Node) -> bool {
    n.language == Language::Python && is_urls_py(&n.file_path)
}

fn path_for(handler: &Node) -> String {
    if handler.name.is_empty() {
        "/".to_string()
    } else {
        format!("/{}", handler.name.replace('_', "-"))
    }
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
        let mut written = 0usize;
        for n in nodes.iter().filter(|n| is_handler_node(n)) {
            if emit_route(db, n, self.name(), "GET", &path_for(n))? {
                written += 1;
            }
        }
        Ok(written)
    }
}
