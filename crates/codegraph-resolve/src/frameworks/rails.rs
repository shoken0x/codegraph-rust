//! Rails route resolver (MVP).
//!
//! ## Heuristic
//!
//! Rails projects are identified by the presence of
//! `config/routes.rb` in the indexed nodes. Handlers are any Ruby
//! `Method` node living under `app/controllers/` whose name matches
//! one of the seven canonical RESTful actions
//! (`index`, `show`, `new`, `create`, `edit`, `update`, `destroy`).
//!
//! As with the other framework resolvers (see `mod.rs`), we can't
//! reach the raw source to harvest exact route paths, so the emitted
//! `Route` node guesses a path from the controller filename
//! (`users_controller.rb` -> `/users`) and the action name.

use super::{emit_route, list_all_nodes, FrameworkResolver};
use codegraph_core::{Language, Node, NodeKind};
use codegraph_db::{Database, Result};

pub struct RailsResolver;

const RESTFUL_ACTIONS: &[&str] = &[
    "index", "show", "new", "create", "edit", "update", "destroy",
];

fn has_routes_rb(nodes: &[Node]) -> bool {
    nodes.iter().any(|n| {
        let p = n.file_path.replace('\\', "/");
        p == "config/routes.rb" || p.ends_with("/config/routes.rb")
    })
}

fn is_controller_action(n: &Node) -> bool {
    if n.language != Language::Ruby {
        return false;
    }
    if n.kind != NodeKind::Method {
        return false;
    }
    let p = n.file_path.replace('\\', "/");
    if !p.contains("app/controllers/") {
        return false;
    }
    RESTFUL_ACTIONS.iter().any(|a| *a == n.name)
}

fn method_for(action: &str) -> &'static str {
    match action {
        "index" | "show" | "new" | "edit" => "GET",
        "create" => "POST",
        "update" => "PATCH",
        "destroy" => "DELETE",
        _ => "GET",
    }
}

fn resource_for(handler: &Node) -> String {
    let p = handler.file_path.replace('\\', "/");
    let base = p
        .rsplit('/')
        .next()
        .and_then(|s| s.strip_suffix(".rb"))
        .unwrap_or("");
    base.strip_suffix("_controller").unwrap_or(base).to_string()
}

fn path_for(handler: &Node) -> String {
    let resource = resource_for(handler);
    match handler.name.as_str() {
        "index" | "create" => format!("/{resource}"),
        "new" => format!("/{resource}/new"),
        "show" | "update" | "destroy" => format!("/{resource}/:id"),
        "edit" => format!("/{resource}/:id/edit"),
        _ => format!("/{resource}"),
    }
}

impl FrameworkResolver for RailsResolver {
    fn name(&self) -> &'static str {
        "rails"
    }

    fn detect(&self, db: &Database) -> bool {
        let Ok(nodes) = list_all_nodes(db) else {
            return false;
        };
        has_routes_rb(&nodes)
    }

    fn resolve(&self, db: &Database) -> Result<usize> {
        let nodes = list_all_nodes(db)?;
        let mut written = 0usize;
        for n in nodes.iter().filter(|n| is_controller_action(n)) {
            if emit_route(db, n, self.name(), method_for(&n.name), &path_for(n))? {
                written += 1;
            }
        }
        Ok(written)
    }
}
