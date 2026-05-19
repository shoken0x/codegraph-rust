//! Code search: parse user-facing query string, run against codegraph-db FTS5.

use codegraph_core::{Language, Node, NodeKind};
use codegraph_db::{Database, DbError};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum SearchError {
    #[error(transparent)]
    Db(#[from] DbError),
}

pub type Result<T> = std::result::Result<T, SearchError>;

/// Parsed search query: optional kind/language filters + free-text remainder.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ParsedQuery {
    pub text: String,
    pub kind: Option<NodeKind>,
    pub language: Option<Language>,
}

impl ParsedQuery {
    pub fn parse(input: &str) -> Self {
        let mut text_tokens: Vec<&str> = Vec::new();
        let mut kind: Option<NodeKind> = None;
        let mut language: Option<Language> = None;
        for token in input.split_whitespace() {
            if let Some(rest) = token.strip_prefix("kind:") {
                match parse_kind(rest) {
                    Some(k) => kind = Some(k),
                    None => text_tokens.push(token),
                }
            } else if let Some(rest) = token.strip_prefix("lang:") {
                match parse_lang(rest) {
                    Some(l) => language = Some(l),
                    None => text_tokens.push(token),
                }
            } else {
                text_tokens.push(token);
            }
        }
        ParsedQuery {
            text: text_tokens.join(" "),
            kind,
            language,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty() && self.kind.is_none() && self.language.is_none()
    }
}

fn parse_kind(s: &str) -> Option<NodeKind> {
    serde_json::from_value(serde_json::Value::String(s.to_string())).ok()
}

fn parse_lang(s: &str) -> Option<Language> {
    serde_json::from_value(serde_json::Value::String(s.to_string())).ok()
}

/// Execute a parsed query against `db`.
///
/// Behaviour:
/// - Free-text → FTS5 match on nodes_fts (name/qualified_name/docstring/signature).
/// - kind / language filters applied in-memory after the FTS hit (post-filter).
/// - Empty text + filters: full-table scan with filters.
pub fn search(db: &Database, q: &ParsedQuery, limit: usize) -> Result<Vec<Node>> {
    let raw: Vec<Node> = if q.text.is_empty() {
        // No text — for MVP we treat as "no results"; refining later.
        Vec::new()
    } else {
        db.search_nodes(&q.text, limit.saturating_mul(2))?
    };
    Ok(raw
        .into_iter()
        .filter(|n| q.kind.map(|k| n.kind == k).unwrap_or(true))
        .filter(|n| q.language.map(|l| n.language == l).unwrap_or(true))
        .take(limit)
        .collect())
}
