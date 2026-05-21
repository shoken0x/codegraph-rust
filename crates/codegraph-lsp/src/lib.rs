//! Language Server Protocol-backed reference resolution.
//!
//! **Status (v0.5.0):** Rust language via rust-analyzer, feature-gated
//! behind the `lsp` Cargo feature. Python / TypeScript / Go / Java /
//! C / C++ are deferred to v0.5.x — each language server has its own
//! lifecycle quirks (project-root detection, indexing completion
//! signal, references payload shape) that are easier to add one at a
//! time than to design generically up front.
//!
//! ## Two build modes
//!
//! 1. **Default build (`cargo build`):** [`resolve_via_lsp`] is a stub
//!    that always returns [`LspError::NotYetImplemented`]. No new
//!    runtime deps; binary size identical to v0.4.0.
//!
//! 2. **Feature build (`cargo build --features lsp`):**
//!    [`resolve_via_lsp`] spawns `rust-analyzer`, waits for indexing,
//!    walks every pending call-site row with `language = 'rust'`,
//!    issues a `textDocument/references` request per site, and writes
//!    `Calls` edges with [`codegraph_core::Provenance::Lsp`].
//!
//! ## Installing rust-analyzer
//!
//! ```text
//! rustup component add rust-analyzer
//! # or
//! cargo install rust-analyzer
//! # or grab a release binary from
//! # https://github.com/rust-lang/rust-analyzer/releases
//! ```
//!
//! The binary must be on `$PATH` or in `~/.cargo/bin/`.
//!
//! ## Wire-compat note
//!
//! `Provenance::Lsp` lives in `codegraph-core` since v0.4.0. The TS
//! reference implementation does not yet ship the variant; until it
//! catches up, every LSP-stamped edge will register as a one-side
//! mismatch in `codegraph diff`. Because `--use-lsp` is strictly
//! opt-in this is acceptable for v0.5.x.

#[cfg(not(feature = "lsp"))]
use codegraph_db::Database;
use thiserror::Error;

/// Per-call summary of an LSP-upgrade pass. Always available
/// (independent of the `lsp` feature) so downstream consumers can
/// type-check against the smart-workflow API.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct UpgradeStats {
    /// Heuristic edges with confidence=low that we sent to LSP.
    pub checked: usize,
    /// LSP confirmed the heuristic guess; provenance bumped to Lsp.
    pub upgraded: usize,
    /// LSP disagreed and we overwrote with the LSP target.
    pub replaced: usize,
}

#[derive(Debug, Error)]
pub enum LspError {
    #[error(
        "this binary was built without the `lsp` feature; re-build with \
         `cargo install --features lsp` (or `cargo build --features lsp`) \
         to enable rust-analyzer integration"
    )]
    NotYetImplemented,

    #[cfg(feature = "lsp")]
    #[error("no Rust project detected at {0} (no Cargo.toml found walking up)")]
    NoCargoToml(String),

    #[cfg(feature = "lsp")]
    #[error(
        "rust-analyzer not found on PATH or in ~/.cargo/bin. \
         Install with `rustup component add rust-analyzer` or grab a \
         release binary from https://github.com/rust-lang/rust-analyzer/releases"
    )]
    AnalyzerNotFound,

    #[cfg(feature = "lsp")]
    #[error("rust-analyzer i/o: {0}")]
    Io(#[from] std::io::Error),

    #[cfg(feature = "lsp")]
    #[error("rust-analyzer protocol: {0}")]
    Protocol(String),

    #[cfg(feature = "lsp")]
    #[error("rust-analyzer indexing timed out after {0}s")]
    IndexingTimeout(u64),

    #[cfg(feature = "lsp")]
    #[error("db: {0}")]
    Db(#[from] codegraph_db::DbError),

    #[cfg(feature = "lsp")]
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
}

pub type Result<T> = std::result::Result<T, LspError>;

/// Walk every pending call-site in `db` whose `language = 'rust'`,
/// resolve via `rust-analyzer`, and write back `Calls` edges with
/// [`codegraph_core::Provenance::Lsp`].
///
/// Returns the number of edges written.
///
/// Without the `lsp` Cargo feature: always errors with
/// [`LspError::NotYetImplemented`].
#[cfg(not(feature = "lsp"))]
pub fn resolve_via_lsp(_db: &Database) -> Result<usize> {
    Err(LspError::NotYetImplemented)
}

/// **Smart default workflow** (v0.5.2). Walk every existing `Calls`
/// edge in `db` whose metadata says `confidence: low` — those are the
/// heuristic's "name matched somewhere, who knows" guesses — and
/// re-resolve them via rust-analyzer. For each:
///
/// - LSP returns same target → upgrade `provenance` to `Lsp` and
///   `confidence` to `exact` (a confirmation, not a new edge)
/// - LSP returns different target → overwrite the edge with the LSP
///   answer
/// - LSP returns null → leave heuristic edge alone (probably
///   external / macro / cross-crate; LSP can't help either)
///
/// This avoids the 77× slowdown of running LSP on every call-site
/// when the heuristic already had high-confidence answers. Typical
/// project: 5–10% of calls are low-confidence → 5–10% of total
/// resolve time spent on LSP.
///
/// Returns `(checked, upgraded, replaced)` so callers can report
/// what happened.
///
/// Without the `lsp` Cargo feature: always errors with
/// [`LspError::NotYetImplemented`].
#[cfg(not(feature = "lsp"))]
pub fn upgrade_ambiguous_calls(_db: &Database) -> Result<UpgradeStats> {
    Err(LspError::NotYetImplemented)
}

#[cfg(feature = "lsp")]
mod client;

#[cfg(feature = "lsp")]
pub use client::{resolve_via_lsp, upgrade_ambiguous_calls};

// Re-export the project-root detector so tests / callers can verify
// the no-Cargo.toml error path without spinning up an analyzer.
#[cfg(feature = "lsp")]
pub use client::find_cargo_toml_root;

#[cfg(all(test, not(feature = "lsp")))]
mod tests_stub {
    use super::*;

    #[test]
    fn stub_returns_not_yet_implemented_without_feature() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::open(tmp.path().join("g.db")).unwrap();
        let err = resolve_via_lsp(&db).unwrap_err();
        assert!(matches!(err, LspError::NotYetImplemented));
    }
}
