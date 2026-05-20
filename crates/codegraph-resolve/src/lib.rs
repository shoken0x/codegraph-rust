//! Reference resolution for CodeGraph (Rust).
//!
//! Companion to `codegraph-extract`: takes the symbol/edge graph
//! the extractors produced and tries to bind unresolved references
//! (currently just `Import` nodes) to concrete target nodes,
//! emitting `Imports` edges.
//!
//! ## Scope (v1)
//!
//! - `tsconfig.json` path alias parsing ([`path_alias`]).
//! - Name-based candidate matching with file-path proximity
//!   ranking ([`name_matcher`]).
//! - A `resolve_imports` driver that walks `Import` nodes in the DB
//!   and writes one `Imports` edge per best match.
//!
//! ## Caveats
//!
//! The current extractors don't yet emit `Import` nodes, so running
//! [`resolve_imports`] against a freshly indexed real project is
//! effectively a no-op. Tests in this crate seed the DB with
//! synthetic `Import` + target nodes via `Database::upsert_node`
//! and assert the resolver writes the expected edges. Fixing the
//! extractors is deliberately a separate scope.
//!
//! The driver de-duplicates: re-running [`resolve_imports`] over the
//! same DB will not double-write the same `(source, target, kind)`
//! edge. We keep an in-memory check (via `edges_from`) so the pass
//! is idempotent.

pub mod frameworks;
pub mod name_matcher;
pub mod path_alias;
pub mod types;

pub use frameworks::{all_frameworks, detect_frameworks, FrameworkResolver};
pub use name_matcher::{Candidate, NameMatcher, MAX_SCORE};
pub use path_alias::{AliasPattern, PathAliases};
pub use types::{ResolvedRef, UnresolvedRef};

use codegraph_core::{Edge, EdgeKind, NodeKind, Provenance};
use codegraph_db::{Database, Result};

/// Walk every `Import` node in `db`, find the best target by name,
/// and write an `Imports` edge for it.
///
/// Returns the number of edges newly written by this call (existing
/// edges are not counted — see the idempotency note in the crate
/// docs).
pub fn resolve_imports(db: &Database) -> Result<usize> {
    let imports = list_import_nodes(db)?;
    let mut written = 0usize;

    for import in &imports {
        let matcher = NameMatcher::new(db);
        let candidates = matcher.find(&import.file_path, &import.name, 4)?;
        // Drop self-matches (the Import node finding itself by name)
        // before picking the best — otherwise a synthetic Import
        // whose target hasn't been seeded would silently self-link.
        let best = candidates
            .into_iter()
            .find(|c| c.node.id != import.id && c.node.kind != NodeKind::Import);
        let Some(best) = best else {
            continue;
        };

        if edge_exists(db, &import.id, &best.node.id, EdgeKind::Imports)? {
            continue;
        }

        let edge = Edge {
            source: import.id.clone(),
            target: best.node.id.clone(),
            kind: EdgeKind::Imports,
            metadata: None,
            line: Some(import.start_line),
            column: Some(import.start_column),
            provenance: Some(Provenance::Heuristic),
        };
        db.upsert_edge(&edge)?;
        written += 1;
    }

    Ok(written)
}

/// FTS5-driven enumeration of every `Import` node in the DB.
///
/// `codegraph-db` does not (yet) expose a "list nodes by kind" API,
/// and the rules for this crate forbid modifying it. We therefore
/// route through the public `search_nodes` FTS path with a wide
/// prefix-disjunction query covering every legal identifier start
/// character, then filter the results to `kind == Import` in memory.
fn list_import_nodes(db: &Database) -> Result<Vec<codegraph_core::Node>> {
    // FTS5 prefix tokens, column-scoped to `name` so we don't drag
    // in docstring/signature hits.
    let mut terms: Vec<String> = Vec::with_capacity(40);
    for c in 'a'..='z' {
        terms.push(format!("name:{c}*"));
    }
    for c in '0'..='9' {
        terms.push(format!("name:{c}*"));
    }
    terms.push("name:_*".to_string());
    let query = terms.join(" OR ");

    let rows = db.search_nodes(&query, 100_000)?;
    Ok(rows
        .into_iter()
        .filter(|n| n.kind == NodeKind::Import)
        .collect())
}

/// Walk every pending call-site (extractor-emitted, `reference_kind =
/// 'call'` in `unresolved_refs`), pick the best Function/Method target by
/// name + path proximity, and write a `Calls` edge. Idempotent —
/// existing edges are skipped.
///
/// Returns the number of *new* edges written. After the pass completes
/// it clears every call-site row so re-running on an unchanged DB is a
/// no-op (calls are an extraction artifact, not part of the queryable
/// graph).
pub fn resolve_calls(db: &Database) -> Result<usize> {
    let sites = db.list_call_sites()?;
    let mut written = 0usize;

    for site in &sites {
        // Sanity: the enclosing node must still exist (the file may
        // have been deleted between extraction and resolution).
        if db.get_node(&site.from_node_id)?.is_none() {
            continue;
        }

        let matcher = NameMatcher::new(db);
        let candidates = matcher.find(&site.file_path, &site.name, 8)?;
        // Calls only resolve to Function or Method. Drop self-matches
        // (a function calling something named the same as itself in the
        // same file) — those are usually recursion, which we DO want,
        // but the heuristic can't distinguish recursion from a stray
        // local variable shadow. Allow it: NameMatcher already filters
        // by `name == target_name` exact match.
        let best = candidates.into_iter().find(|c| {
            matches!(c.node.kind, NodeKind::Function | NodeKind::Method)
                && c.node.id != site.from_node_id
        });
        let Some(best) = best else {
            continue;
        };

        if edge_exists(db, &site.from_node_id, &best.node.id, EdgeKind::Calls)? {
            continue;
        }

        let edge = Edge {
            source: site.from_node_id.clone(),
            target: best.node.id.clone(),
            kind: EdgeKind::Calls,
            metadata: None,
            line: Some(site.line),
            column: Some(site.col),
            provenance: Some(Provenance::Heuristic),
        };
        db.upsert_edge(&edge)?;
        written += 1;
    }

    // Clear regardless of how many we resolved — leaving rows behind
    // would cause repeated re-resolution attempts on every call and
    // grow the `unresolved_refs` table without bound.
    db.clear_call_sites()?;

    Ok(written)
}

fn edge_exists(db: &Database, source: &str, target: &str, kind: EdgeKind) -> Result<bool> {
    let edges = db.edges_from(source)?;
    Ok(edges
        .into_iter()
        .any(|e| e.target == target && e.kind == kind))
}
