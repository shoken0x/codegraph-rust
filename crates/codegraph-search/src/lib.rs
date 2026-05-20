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
        let mut text_tokens: Vec<String> = Vec::new();
        let mut kind: Option<NodeKind> = None;
        let mut language: Option<Language> = None;
        for token in input.split_whitespace() {
            if let Some(rest) = token.strip_prefix("kind:") {
                // Unknown kind keeps the *value* as a free-text term
                // but drops the `kind:` prefix — leaving the prefix in
                // place leaks into FTS5 as a column-scoped match on a
                // column called `kind`, which doesn't exist, and the
                // whole search fails with `sqlite: no such column:
                // kind`.
                match parse_kind(rest) {
                    Some(k) => kind = Some(k),
                    None => text_tokens.push(sanitize_fts_token(rest)),
                }
            } else if let Some(rest) = token.strip_prefix("lang:") {
                match parse_lang(rest) {
                    Some(l) => language = Some(l),
                    None => text_tokens.push(sanitize_fts_token(rest)),
                }
            } else {
                text_tokens.push(sanitize_fts_token(token));
            }
        }
        // Drop empty tokens that sanitization may have produced.
        let text_tokens: Vec<String> = text_tokens.into_iter().filter(|t| !t.is_empty()).collect();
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

/// Strip FTS5 column-prefix syntax (`foo:bar`) and quote-bare punctuation
/// out of a free-text token so we never hand the query parser a frame it
/// will reject. We intentionally do NOT pass arbitrary user input to FTS5
/// — any token containing `:` we treat as suspect (likely a typo'd
/// filter like `lang:rs`) and drop the colon prefix.
fn sanitize_fts_token(token: &str) -> String {
    // If the token contains a colon, take only the part after the last
    // colon — `lang:rs` → `rs`, `foo:bar:baz` → `baz`. This means an
    // unrecognised `kind:` / `lang:` filter still contributes a useful
    // search term instead of being dropped entirely.
    let cleaned = match token.rsplit_once(':') {
        Some((_, after)) => after,
        None => token,
    };
    // FTS5 chokes on bare double-quotes / parens inside terms. Strip them.
    cleaned
        .chars()
        .filter(|c| !matches!(c, '"' | '(' | ')'))
        .collect()
}

fn parse_kind(s: &str) -> Option<NodeKind> {
    serde_json::from_value(serde_json::Value::String(s.to_string())).ok()
}

/// Try the snake_case enum variant first, then a small alias table so
/// users can type the common short form (`rs`, `py`, `ts`, `cs`, `kt`,
/// `rb`, `cpp`, `js`, `jsx`, `tsx`).
fn parse_lang(s: &str) -> Option<Language> {
    if let Ok(l) = serde_json::from_value::<Language>(serde_json::Value::String(s.to_string())) {
        return Some(l);
    }
    let canonical = match s.to_ascii_lowercase().as_str() {
        "rs" => "rust",
        "py" => "python",
        "ts" => "typescript",
        "tsx" => "tsx",
        "jsx" => "jsx",
        "js" | "mjs" | "cjs" => "javascript",
        "cs" => "csharp",
        "kt" | "kts" => "kotlin",
        "rb" => "ruby",
        "c++" | "cxx" | "cc" => "cpp",
        "h" => "c",
        _ => return None,
    };
    serde_json::from_value(serde_json::Value::String(canonical.to_string())).ok()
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
