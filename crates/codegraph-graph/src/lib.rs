//! Graph traversal queries over a CodeGraph database.

use codegraph_core::EdgeKind;
use codegraph_db::{Database, DbError};
use std::collections::{HashSet, VecDeque};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum GraphError {
    #[error(transparent)]
    Db(#[from] DbError),
}

pub type Result<T> = std::result::Result<T, GraphError>;

pub struct GraphQuery<'a> {
    db: &'a Database,
}

impl<'a> GraphQuery<'a> {
    pub fn new(db: &'a Database) -> Self {
        Self { db }
    }

    /// IDs of nodes that `source_id` calls directly (Calls edges).
    pub fn callees(&self, source_id: &str) -> Result<Vec<String>> {
        Ok(self
            .db
            .edges_from(source_id)?
            .into_iter()
            .filter(|e| e.kind == EdgeKind::Calls)
            .map(|e| e.target)
            .collect())
    }

    /// IDs of nodes that call `target_id` directly.
    pub fn callers(&self, target_id: &str) -> Result<Vec<String>> {
        Ok(self
            .db
            .edges_to(target_id)?
            .into_iter()
            .filter(|e| e.kind == EdgeKind::Calls)
            .map(|e| e.source)
            .collect())
    }

    /// All nodes that transitively call `target_id` within `max_depth` hops,
    /// excluding `target_id` itself. BFS, cycle-safe.
    pub fn impact_radius(&self, target_id: &str, max_depth: usize) -> Result<Vec<String>> {
        let mut seen: HashSet<String> = HashSet::new();
        seen.insert(target_id.to_string());
        let mut frontier: VecDeque<(String, usize)> = VecDeque::new();
        frontier.push_back((target_id.to_string(), 0));
        let mut out = Vec::new();
        while let Some((id, depth)) = frontier.pop_front() {
            if depth >= max_depth {
                continue;
            }
            for caller in self.callers(&id)? {
                if seen.insert(caller.clone()) {
                    out.push(caller.clone());
                    frontier.push_back((caller, depth + 1));
                }
            }
        }
        Ok(out)
    }
}
