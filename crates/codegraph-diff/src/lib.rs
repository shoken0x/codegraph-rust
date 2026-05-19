//! Golden-file diff harness — compare a codegraph SQLite DB against another
//! (typically a TS-version DB) to catch wire-format drift.
//!
//! The strategy is **dump-to-canonical-JSON, then string-diff**:
//!
//! 1. `dump(db) -> CanonicalSnapshot` reads every node + edge into a
//!    deterministic order (by `id` for nodes, by `(source, target, kind, line)`
//!    for edges).
//! 2. `CanonicalSnapshot::to_pretty_json()` produces stable JSON text.
//! 3. `diff(a, b)` returns a structured [`DiffReport`] describing missing /
//!    extra / mismatched items at the row level — easier to surface in CI
//!    than a raw text diff.

use codegraph_core::{Edge, Node};
use codegraph_db::{Database, DbError};
use serde::Serialize;
use std::collections::BTreeMap;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum DiffError {
    #[error(transparent)]
    Db(#[from] DbError),
    #[error("serde: {0}")]
    Serde(#[from] serde_json::Error),
}

pub type Result<T> = std::result::Result<T, DiffError>;

/// A deterministic snapshot of an entire codegraph DB. Two DBs whose
/// snapshots stringify identically are byte-equivalent at the wire level.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct CanonicalSnapshot {
    pub nodes: Vec<Node>,
    pub edges: Vec<EdgeRow>,
}

/// We canonicalise edges into a flat row form (no DB row-id, no FK metadata)
/// so they compare cleanly across runtimes.
#[derive(Debug, Clone, Serialize, PartialEq, Eq, Hash)]
pub struct EdgeRow {
    pub source: String,
    pub target: String,
    pub kind: String,
    pub line: Option<u32>,
    pub column: Option<u32>,
}

impl From<&Edge> for EdgeRow {
    fn from(e: &Edge) -> Self {
        let kind = serde_json::to_value(e.kind)
            .ok()
            .and_then(|v| v.as_str().map(str::to_string))
            .unwrap_or_default();
        EdgeRow {
            source: e.source.clone(),
            target: e.target.clone(),
            kind,
            line: e.line,
            column: e.column,
        }
    }
}

/// Walk `db` and collect every node + edge in deterministic order.
pub fn dump(db: &Database) -> Result<CanonicalSnapshot> {
    // Nodes: query distinct file paths, then nodes per file ordered by start_line
    // — gives stable file-then-position ordering across runtimes.
    let mut nodes: Vec<Node> = Vec::new();
    for f in db.distinct_file_paths()? {
        let mut file_nodes = db.nodes_in_file(&f)?;
        file_nodes.sort_by(|a, b| {
            a.start_line
                .cmp(&b.start_line)
                .then_with(|| a.id.cmp(&b.id))
        });
        nodes.extend(file_nodes);
    }

    // Edges: gather per-source, sort by (source, target, kind, line).
    let mut edges: Vec<EdgeRow> = Vec::new();
    let by_source: BTreeMap<String, ()> = nodes.iter().map(|n| (n.id.clone(), ())).collect();
    for src in by_source.keys() {
        for e in db.edges_from(src)? {
            edges.push((&e).into());
        }
    }
    edges.sort_by(|a, b| {
        a.source
            .cmp(&b.source)
            .then_with(|| a.target.cmp(&b.target))
            .then_with(|| a.kind.cmp(&b.kind))
            .then_with(|| a.line.cmp(&b.line))
    });

    Ok(CanonicalSnapshot { nodes, edges })
}

impl CanonicalSnapshot {
    pub fn to_pretty_json(&self) -> Result<String> {
        Ok(serde_json::to_string_pretty(self)?)
    }
}

/// Per-row diff report.
#[derive(Debug, Default, Serialize)]
pub struct DiffReport {
    pub nodes_only_in_left: Vec<String>, // node ids
    pub nodes_only_in_right: Vec<String>,
    pub nodes_mismatched: Vec<String>, // id with field-level diff
    pub edges_only_in_left: Vec<EdgeRow>,
    pub edges_only_in_right: Vec<EdgeRow>,
}

impl DiffReport {
    pub fn is_identical(&self) -> bool {
        self.nodes_only_in_left.is_empty()
            && self.nodes_only_in_right.is_empty()
            && self.nodes_mismatched.is_empty()
            && self.edges_only_in_left.is_empty()
            && self.edges_only_in_right.is_empty()
    }

    pub fn drift_summary(&self) -> String {
        format!(
            "nodes: -{} +{} ~{} | edges: -{} +{}",
            self.nodes_only_in_left.len(),
            self.nodes_only_in_right.len(),
            self.nodes_mismatched.len(),
            self.edges_only_in_left.len(),
            self.edges_only_in_right.len(),
        )
    }
}

/// Compare two snapshots row-by-row. `left` is typically the TS reference;
/// `right` is the Rust output under test.
pub fn diff(left: &CanonicalSnapshot, right: &CanonicalSnapshot) -> DiffReport {
    let mut report = DiffReport::default();

    let left_by_id: BTreeMap<&str, &Node> = left.nodes.iter().map(|n| (n.id.as_str(), n)).collect();
    let right_by_id: BTreeMap<&str, &Node> =
        right.nodes.iter().map(|n| (n.id.as_str(), n)).collect();

    for (id, ln) in &left_by_id {
        match right_by_id.get(id) {
            None => report.nodes_only_in_left.push((*id).to_string()),
            Some(rn) if rn != ln => report.nodes_mismatched.push((*id).to_string()),
            Some(_) => {}
        }
    }
    for id in right_by_id.keys() {
        if !left_by_id.contains_key(id) {
            report.nodes_only_in_right.push((*id).to_string());
        }
    }

    let l_edges: std::collections::HashSet<&EdgeRow> = left.edges.iter().collect();
    let r_edges: std::collections::HashSet<&EdgeRow> = right.edges.iter().collect();
    for e in l_edges.difference(&r_edges) {
        report.edges_only_in_left.push((**e).clone());
    }
    for e in r_edges.difference(&l_edges) {
        report.edges_only_in_right.push((**e).clone());
    }

    report
}
