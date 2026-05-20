//! Framework-aware route resolvers.
//!
//! Each web framework gets its own implementation of
//! [`FrameworkResolver`]. The trait is intentionally tiny:
//!
//! * [`detect`](FrameworkResolver::detect) — cheap predicate over the
//!   indexed nodes that says "this codebase looks like an X project".
//! * [`resolve`](FrameworkResolver::resolve) — scan candidate handler
//!   nodes, emit a synthetic `Route` node per handler, and write a
//!   `References` edge from the handler back to the route node.
//!
//! ## The source-text scanning gap
//!
//! The TS reference resolvers (see
//! `codegraph/src/resolution/frameworks/`) read the raw file source so
//! they can extract literal route paths from `app.get("/users", …)` or
//! `path("api/v1/...")`. The Rust `Database` deliberately does not
//! expose source text — it stores parsed nodes only — and the rules
//! for this crate forbid widening that API. We therefore stay one
//! abstraction layer up:
//!
//! * Detection runs against the node graph (file paths, names,
//!   languages) using the existing FTS5 surface.
//! * Resolution emits a `Route` node per handler whose name is
//!   `<METHOD> <best-guess-path>` where the path is inferred from the
//!   handler's file path or method name. The numeric edge count
//!   reported by [`resolve`](FrameworkResolver::resolve) is the
//!   `References` edge count actually written.
//!
//! This MVP gives us deterministic, idempotent route emission for the
//! common case (one handler -> one route) without taking a hard
//! dependency on raw source. A future iteration can backfill exact
//! paths once an extractor surfaces them.

use codegraph_db::{Database, Result};

mod actix;
mod aspnet;
mod axum;
mod django;
mod express;
mod fastapi;
mod flask;
mod gin;
mod laravel;
mod rails;
mod spring;
mod sveltekit;
mod vapor;

pub use actix::ActixResolver;
pub use aspnet::AspNetResolver;
pub use axum::AxumResolver;
pub use django::DjangoResolver;
pub use express::ExpressResolver;
pub use fastapi::FastApiResolver;
pub use flask::FlaskResolver;
pub use gin::GinResolver;
pub use laravel::LaravelResolver;
pub use rails::RailsResolver;
pub use spring::SpringResolver;
pub use sveltekit::SvelteKitResolver;
pub use vapor::VaporResolver;

/// One framework's route-resolution strategy.
pub trait FrameworkResolver: Send + Sync {
    /// Short, stable identifier (e.g. `"express"`).
    fn name(&self) -> &'static str;

    /// `true` if this codebase appears to use this framework. Cheap —
    /// the registry calls this for every resolver, so heavy work
    /// belongs in [`resolve`](Self::resolve).
    fn detect(&self, db: &Database) -> bool;

    /// Scan extracted nodes for route patterns, emit `Route` nodes and
    /// `References` edges. Returns the number of `References` edges
    /// newly written.
    fn resolve(&self, db: &Database) -> Result<usize>;
}

/// Return one fresh resolver instance per known framework, in stable
/// declaration order. Callers that want only the resolvers matching
/// this codebase should chain `.filter(|r| r.detect(db))` (or use
/// [`detect_frameworks`]).
pub fn all_frameworks() -> Vec<Box<dyn FrameworkResolver>> {
    vec![
        Box::new(ExpressResolver),
        Box::new(DjangoResolver),
        Box::new(RailsResolver),
        Box::new(FastApiResolver),
        Box::new(FlaskResolver),
        Box::new(LaravelResolver),
        Box::new(SpringResolver),
        Box::new(GinResolver),
        Box::new(ActixResolver),
        Box::new(AxumResolver),
        Box::new(AspNetResolver),
        Box::new(SvelteKitResolver),
        Box::new(VaporResolver),
    ]
}

/// Return one fresh resolver instance per framework that detects on
/// this DB. Ordering is stable (Express, Django, Rails …) so callers
/// can rely on it for deterministic output.
pub fn detect_frameworks(db: &Database) -> Vec<Box<dyn FrameworkResolver>> {
    all_frameworks()
        .into_iter()
        .filter(|r| r.detect(db))
        .collect()
}

/// Shared helper: enumerate every node in the DB via the FTS5 name
/// index. The single-codepoint prefix disjunction is the same trick
/// `list_import_nodes` uses in `lib.rs` — `codegraph-db` does not
/// expose a "list all nodes" API and these rules forbid adding one.
pub(crate) fn list_all_nodes(db: &Database) -> Result<Vec<codegraph_core::Node>> {
    let mut terms: Vec<String> = Vec::with_capacity(40);
    for c in 'a'..='z' {
        terms.push(format!("name:{c}*"));
    }
    for c in '0'..='9' {
        terms.push(format!("name:{c}*"));
    }
    terms.push("name:_*".to_string());
    let query = terms.join(" OR ");
    db.search_nodes(&query, 100_000)
}

/// Shared helper: write one `Route` node + one `References` edge from
/// `handler` to the new route, unless an equivalent edge already
/// exists. Returns `true` iff a new edge was written.
#[allow(dead_code)]
pub(crate) fn emit_route(
    db: &Database,
    handler: &codegraph_core::Node,
    framework: &str,
    method: &str,
    path_guess: &str,
) -> Result<bool> {
    use codegraph_core::{Edge, EdgeKind, Node, NodeKind, Provenance};

    let route_id = format!("route:{framework}:{}", handler.id);
    let route_name = format!("{method} {path_guess}");

    // Idempotency: if we've already written this edge, bail out
    // before touching the DB again.
    let existing = db.edges_from(&handler.id)?;
    if existing
        .iter()
        .any(|e| e.target == route_id && e.kind == EdgeKind::References)
    {
        return Ok(false);
    }

    let route_node = Node::new(
        route_id.clone(),
        NodeKind::Route,
        route_name.clone(),
        route_name,
        handler.file_path.clone(),
        handler.language,
        handler.start_line,
        handler.end_line,
        handler.start_column,
        handler.end_column,
        handler.updated_at,
    );
    db.upsert_node(&route_node)?;

    let edge = Edge {
        source: handler.id.clone(),
        target: route_id,
        kind: EdgeKind::References,
        metadata: None,
        line: Some(handler.start_line),
        column: Some(handler.start_column),
        provenance: Some(Provenance::Heuristic),
    };
    db.upsert_edge(&edge)?;
    Ok(true)
}

/// Like [`emit_route`] but disambiguates the synthetic route node id
/// with `suffix`, so a single handler can fan out into multiple
/// distinct routes (e.g. when source-text scanning finds several
/// `@app.get(...)` decorators in the same file).
pub(crate) fn emit_route_with_suffix(
    db: &Database,
    handler: &codegraph_core::Node,
    framework: &str,
    method: &str,
    path_guess: &str,
    suffix: &str,
) -> Result<bool> {
    use codegraph_core::{Edge, EdgeKind, Node, NodeKind, Provenance};

    let route_id = format!("route:{framework}:{}:{suffix}", handler.id);
    let route_name = format!("{method} {path_guess}");

    let existing = db.edges_from(&handler.id)?;
    if existing
        .iter()
        .any(|e| e.target == route_id && e.kind == EdgeKind::References)
    {
        return Ok(false);
    }

    let route_node = Node::new(
        route_id.clone(),
        NodeKind::Route,
        route_name.clone(),
        route_name,
        handler.file_path.clone(),
        handler.language,
        handler.start_line,
        handler.end_line,
        handler.start_column,
        handler.end_column,
        handler.updated_at,
    );
    db.upsert_node(&route_node)?;

    let edge = Edge {
        source: handler.id.clone(),
        target: route_id,
        kind: EdgeKind::References,
        metadata: None,
        line: Some(handler.start_line),
        column: Some(handler.start_column),
        provenance: Some(Provenance::Heuristic),
    };
    db.upsert_edge(&edge)?;
    Ok(true)
}

/// Cheap source-text reader used by framework resolvers. Returns
/// `None` (rather than propagating io errors) so callers can fall
/// back to graph-only heuristics when the file is unreachable. See
/// the module docs and the new framework caveats for the "index ran
/// from project root" assumption.
///
/// Test fixtures regularly contain framework idioms as string
/// literals (e.g. a unit test that seeds `use actix_web::...`).
/// To avoid false-positive framework detection on those, paths
/// matching [`is_test_path`] are treated as unreadable.
pub(crate) fn read_source(path: &str) -> Option<String> {
    if is_test_path(path) {
        return None;
    }
    std::fs::read_to_string(path).ok()
}

/// Heuristic predicate: does `path` look like test / fixture code?
/// Matches:
///   * any directory segment exactly `tests`, `test`, `spec`,
///     `specs`, `__tests__`, `fixtures`, `testdata`, or `e2e`
///   * filename ending in `_test.rs|go|py`, `_spec.rb`,
///     `.test.ts|tsx|js|jsx`, `.spec.ts|tsx|js|jsx`
///
/// Conservative on purpose — a real `tests/` directory inside a
/// production crate (e.g. `crates/codegraph-resolve/tests/`)
/// should never host real framework usage. If a project organises
/// real code under `test/`, they can fix detection by indexing
/// from a sub-directory.
pub(crate) fn is_test_path(path: &str) -> bool {
    const TEST_SEGMENTS: &[&str] = &[
        "tests",
        "test",
        "spec",
        "specs",
        "__tests__",
        "fixtures",
        "testdata",
        "e2e",
    ];
    let normalised = path.replace('\\', "/");
    for seg in normalised.split('/') {
        if TEST_SEGMENTS.contains(&seg) {
            return true;
        }
    }
    const SUFFIXES: &[&str] = &[
        "_test.rs",
        "_test.go",
        "_test.py",
        "_spec.rb",
        ".test.ts",
        ".test.tsx",
        ".test.js",
        ".test.jsx",
        ".spec.ts",
        ".spec.tsx",
        ".spec.js",
        ".spec.jsx",
    ];
    let basename = normalised.rsplit('/').next().unwrap_or(&normalised);
    SUFFIXES.iter().any(|s| basename.ends_with(s))
}
