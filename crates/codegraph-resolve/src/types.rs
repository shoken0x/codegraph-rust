//! Resolution-layer value types.
//!
//! Mirrors fields used by the TS `ReferenceResolver` (see
//! `codegraph/src/resolution/types.ts`). Kept deliberately small — the
//! resolver in this crate only needs enough to round-trip an
//! unresolved reference through the DB into an Imports edge.

use codegraph_core::Language;
use serde::{Deserialize, Serialize};

/// A reference that the extractor produced but couldn't bind to a
/// concrete target node. The resolver consumes these and tries to
/// turn them into [`ResolvedRef`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnresolvedRef {
    pub from_node_id: String,
    pub name: String,
    pub line: u32,
    pub col: u32,
    pub file_path: String,
    pub language: Language,
}

/// A reference the resolver successfully bound to a target node.
///
/// `confidence` is a coarse 0..=1 score from the candidate-ranking
/// heuristic (same dir > same prefix > anywhere). It is *not* a
/// probability — just an ordering knob for callers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedRef {
    pub from_node_id: String,
    pub to_node_id: String,
    pub confidence: f32,
}
