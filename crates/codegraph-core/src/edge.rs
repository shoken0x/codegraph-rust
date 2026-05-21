use crate::EdgeKind;
use serde::{Deserialize, Serialize};

/// How an edge was discovered. Wire string `"tree-sitter"` uses a hyphen
/// — matches TS literal at `codegraph/src/types.ts:185`.
///
/// **Wire-compat note.** v0.4.0 adds the `Lsp` variant as the
/// architectural seam for future Language Server Protocol-backed
/// resolution. The TS reference does not yet ship `lsp` — coordinate
/// the variant addition there before any Rust resolver actually emits
/// edges with this provenance, otherwise `codegraph diff` will report
/// every LSP-stamped edge as a one-side mismatch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Provenance {
    TreeSitter,
    Scip,
    Heuristic,
    /// Resolved via a language-server `textDocument/references` call.
    /// No Rust resolver currently emits this — see
    /// `crates/codegraph-lsp` for the in-progress implementation.
    Lsp,
}

/// A typed relationship between two nodes — wire-compatible with TS `Edge`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Edge {
    pub source: String,
    pub target: String,
    pub kind: EdgeKind,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub metadata: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub line: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub column: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub provenance: Option<Provenance>,
}
