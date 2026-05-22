//! Reference resolution for CodeGraph (Rust).
//!
//! Companion to `codegraph-extract`: takes the symbol/edge graph the
//! extractors produced and binds unresolved references to concrete
//! target nodes, emitting typed `Edge` rows back into the DB.
//!
//! ## Scope (as of v0.3.4)
//!
//! Four resolver passes ship today, all driven from `cmd_index` and
//! the `codegraph_resolve` MCP tool:
//!
//! - [`resolve_imports`] — walks every `Import` node and writes one
//!   `Imports` edge to the best name+path match. Import nodes are
//!   emitted by 5 language extractors (TS, Python, Rust, Go, Liquid).
//! - [`resolve_calls`] — walks `unresolved_refs` rows with
//!   `reference_kind = 'call'` (extracted by 14 languages: Rust /
//!   Python / Go / Java / C / C++ / C# / PHP / Ruby / Swift / Kotlin /
//!   Scala plus best-effort Dart / Pascal) and writes `Calls` edges
//!   to the best Function/Method target.
//! - [`resolve_inheritance`] — walks `unresolved_refs` rows with
//!   `reference_kind in ('extends','implements')` (7 languages: TS /
//!   Python / Rust / Java / C# / PHP / Swift) and writes `Extends` or
//!   `Implements` edges. The edge kind is chosen by the target
//!   `NodeKind` (Interface/Trait/Protocol → Implements; Class/Struct
//!   → Extends), so syntactically-ambiguous languages like C# get
//!   semantically correct edges.
//! - [`all_frameworks`] + [`FrameworkResolver::resolve`] — 15
//!   framework resolvers (Express / Django / Rails / FastAPI / Flask /
//!   Laravel / Spring / Gin / Actix / Axum / ASP.NET / SvelteKit /
//!   Vapor / React / Vue) that regex-scan source for literal route
//!   paths and emit `Route` nodes + `References` edges.
//!
//! ## Confidence scoring (v0.3.4 R9-lite)
//!
//! Every edge written by these resolvers carries a
//! `{"confidence": "high|medium|low"}` JSON metadata tag derived
//! from [`name_matcher`]'s score:
//!
//! - **high** — target is in the same directory as the caller
//! - **medium** — target shares a path prefix
//! - **low** — name match anywhere in the index (treat as a hint)
//!
//! The MCP `_explore` tool surfaces `⚠ low confidence` on low-score
//! edges so consumers can fall back. Future LSP-backed resolution
//! will write `confidence: "exact"` from the same field.
//!
//! ## Idempotency
//!
//! All drivers de-duplicate via `edge_exists`: re-running over the
//! same DB will not double-write the same `(source, target, kind)`
//! edge. The call-site and inheritance passes additionally clear
//! their `unresolved_refs` rows after writing so repeat calls return
//! 0.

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

/// Map a `NameMatcher` score (1–3) to a wire-stable confidence label.
/// Embedded in `Edge.metadata` as `{ "confidence": "high|medium|low" }`
/// so clients (Claude, `_explore`) can warn when an edge was inferred
/// from a "name appears anywhere in the index" guess rather than a
/// same-directory match. This is the R9-lite shim — the architectural
/// seam for the future LSP-backed resolver, which will write
/// `confidence: exact` from the same field.
pub fn confidence_label(score: u32) -> &'static str {
    match score {
        s if s >= 3 => "high", // same directory as the caller
        2 => "medium",         // shared path prefix
        _ => "low",            // anywhere in the index
    }
}

fn confidence_metadata(score: u32) -> Option<serde_json::Value> {
    Some(serde_json::json!({ "confidence": confidence_label(score) }))
}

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
            metadata: confidence_metadata(best.score),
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

    // v0.4.0: page through `search_nodes_all` instead of capping at a
    // fixed limit. Peak memory bounded to one 50k page; total result
    // size scales with the project. The hard 5M safety brake exists
    // to catch runaway queries — real projects with that many Import
    // nodes don't exist, and if one does we want to crash audibly
    // rather than silently truncate.
    let rows = db.search_nodes_all(&query, Some(5_000_000))?;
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
        // Primary target: Function or Method. Drop self-matches (a
        // function calling something named the same as itself in the
        // same file) — those are usually recursion, which we DO want,
        // but the heuristic can't distinguish recursion from a stray
        // local variable shadow. Allow it: NameMatcher already filters
        // by `name == target_name` exact match.
        //
        // Fallback: Class / Module / Interface / Trait / Struct.
        // Languages with class-method idioms (Ruby `ClassName.foo`, TS
        // `ClassName.foo()`) emit a synthetic call site for the
        // receiver identifier; that site has no function/method target
        // but is a real reference to the class. Writing a Calls edge
        // to the class lets `codegraph_callers(ClassName)` surface
        // every method that uses the class — the dominant use case for
        // Rails ActiveRecord models, where `find_by` / `where` /
        // `create!` are metaprogrammed and not extractable as targets.
        let candidates: Vec<_> = candidates
            .into_iter()
            .filter(|c| c.node.id != site.from_node_id)
            .collect();
        let best = candidates
            .iter()
            .find(|c| matches!(c.node.kind, NodeKind::Function | NodeKind::Method))
            .or_else(|| {
                candidates.iter().find(|c| {
                    matches!(
                        c.node.kind,
                        NodeKind::Class
                            | NodeKind::Module
                            | NodeKind::Interface
                            | NodeKind::Trait
                            | NodeKind::Struct
                    )
                })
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
            metadata: confidence_metadata(best.score),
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

/// Walk every pending inheritance ref (extractor-emitted, reference_kind in
/// {'extends','implements'}) and write `Extends` / `Implements` edges to the
/// best-matching Class / Interface / Trait / Protocol / Struct target.
/// Idempotent — existing edges are skipped. Clears the rows it processed.
pub fn resolve_inheritance(db: &Database) -> Result<usize> {
    let refs = db.list_inheritance_refs()?;
    let mut written = 0usize;

    for r in &refs {
        if db.get_node(&r.from_node_id)?.is_none() {
            continue;
        }
        let matcher = NameMatcher::new(db);
        let candidates = matcher.find(&r.file_path, &r.name, 8)?;
        let best = candidates.into_iter().find(|c| {
            matches!(
                c.node.kind,
                NodeKind::Class
                    | NodeKind::Interface
                    | NodeKind::Trait
                    | NodeKind::Protocol
                    | NodeKind::Struct
            ) && c.node.id != r.from_node_id
        });
        let Some(best) = best else {
            continue;
        };

        // Override the extractor's syntactic guess using the actual target
        // NodeKind: an Interface/Trait/Protocol target ALWAYS yields an
        // `Implements` edge, a Class/Struct target ALWAYS yields `Extends`,
        // regardless of what the extractor wrote. Most languages
        // syntactically distinguish (TS / Java / PHP `extends` vs
        // `implements`), but C#'s `class Foo : IComparable, IDisposable`
        // syntax is ambiguous — the extractor's "first→Extends" heuristic
        // mislabels interface-only base lists. Resolving by target kind
        // makes the edge semantics correct for every language.
        let edge_kind = match best.node.kind {
            NodeKind::Interface | NodeKind::Trait | NodeKind::Protocol => EdgeKind::Implements,
            NodeKind::Class | NodeKind::Struct => EdgeKind::Extends,
            _ => match r.reference_kind.as_str() {
                "extends" => EdgeKind::Extends,
                "implements" => EdgeKind::Implements,
                _ => continue,
            },
        };

        if edge_exists(db, &r.from_node_id, &best.node.id, edge_kind)? {
            continue;
        }

        let edge = Edge {
            source: r.from_node_id.clone(),
            target: best.node.id.clone(),
            kind: edge_kind,
            metadata: confidence_metadata(best.score),
            line: Some(r.line),
            column: Some(r.col),
            provenance: Some(Provenance::Heuristic),
        };
        db.upsert_edge(&edge)?;
        written += 1;
    }

    db.clear_inheritance_refs()?;
    Ok(written)
}

fn edge_exists(db: &Database, source: &str, target: &str, kind: EdgeKind) -> Result<bool> {
    let edges = db.edges_from(source)?;
    Ok(edges
        .into_iter()
        .any(|e| e.target == target && e.kind == kind))
}
