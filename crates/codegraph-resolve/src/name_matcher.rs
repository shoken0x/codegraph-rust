//! Name-based candidate matching for unresolved references.
//!
//! Given a `(file_path, target_name)` pair, walk the DB for any node
//! sharing that name and rank them by file-path proximity. Mirrors
//! the heuristic from `codegraph/src/resolution/name-matcher.ts` but
//! pared down to what the resolver actually consults — full-text
//! signature/docstring matching is out of scope here.
//!
//! Ranking (highest first):
//!   1. Same directory as the caller's file.
//!   2. Sharing a common path prefix (one or more directory segments).
//!   3. Anywhere else in the index.
//!
//! Implementation note: `codegraph-db` does not currently expose a
//! "list nodes by name" API, so we route through the public FTS5
//! `search_nodes(name, limit)` and post-filter by exact name. FTS5
//! tokenises identifiers, so an exact name search returns the
//! candidate set we want and a few false positives we drop.

use codegraph_core::Node;
use codegraph_db::{Database, Result};

/// Score buckets — higher is better. Kept as `u32` so the caller can
/// emit a clean `confidence: f32` (bucket / max) without floating-point
/// surprises.
const SCORE_SAME_DIR: u32 = 3;
const SCORE_SHARED_PREFIX: u32 = 2;
const SCORE_ANYWHERE: u32 = 1;

/// One ranked candidate.
#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub node: Node,
    pub score: u32,
}

pub struct NameMatcher<'a> {
    db: &'a Database,
}

impl<'a> NameMatcher<'a> {
    pub fn new(db: &'a Database) -> Self {
        Self { db }
    }

    /// Find ranked candidates whose `name` matches `target_name`.
    /// `caller_file` is the file the reference appears in — used for
    /// the proximity ranking. Returns up to `limit` candidates,
    /// best-first.
    pub fn find(
        &self,
        caller_file: &str,
        target_name: &str,
        limit: usize,
    ) -> Result<Vec<Candidate>> {
        // FTS over `name`. Quote the term so identifiers containing
        // characters FTS5 treats as operators (`-`, `:`) parse cleanly.
        let query = format!("name:\"{}\"", target_name.replace('"', ""));
        // Pull a few extra rows to leave room for the post-filter.
        let raw = self
            .db
            .search_nodes(&query, limit.saturating_mul(4).max(16))?;

        let caller_dir = parent_dir(caller_file);

        let mut scored: Vec<Candidate> = raw
            .into_iter()
            .filter(|n| n.name == target_name)
            .map(|n| {
                let score = rank(&caller_dir, &n.file_path);
                Candidate { node: n, score }
            })
            .collect();

        // Stable sort: highest score first, ties broken by file path
        // for determinism across runs.
        scored.sort_by(|a, b| {
            b.score
                .cmp(&a.score)
                .then_with(|| a.node.file_path.cmp(&b.node.file_path))
        });
        scored.truncate(limit);
        Ok(scored)
    }
}

fn parent_dir(file_path: &str) -> String {
    // Normalise separators so Windows-style seeds and POSIX-style
    // seeds rank identically.
    let normalised = file_path.replace('\\', "/");
    match normalised.rfind('/') {
        Some(i) => normalised[..i].to_string(),
        None => String::new(),
    }
}

fn rank(caller_dir: &str, candidate_file: &str) -> u32 {
    let cand_dir = parent_dir(candidate_file);
    if !caller_dir.is_empty() && cand_dir == caller_dir {
        return SCORE_SAME_DIR;
    }
    if !caller_dir.is_empty() && !cand_dir.is_empty() && shares_top_segment(caller_dir, &cand_dir) {
        return SCORE_SHARED_PREFIX;
    }
    SCORE_ANYWHERE
}

fn shares_top_segment(a: &str, b: &str) -> bool {
    let a_top = a.split('/').next().unwrap_or("");
    let b_top = b.split('/').next().unwrap_or("");
    !a_top.is_empty() && a_top == b_top
}

/// Maximum score the ranker can emit; useful for callers normalising
/// into a confidence in `[0, 1]`.
pub const MAX_SCORE: u32 = SCORE_SAME_DIR;
