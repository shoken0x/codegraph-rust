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
/// - kind / language filters pushed into SQL so the LIMIT is applied
///   *after* filtering. Previously the filters were applied in-memory
///   to the first `limit * 2` FTS5 hits, which silently dropped
///   `lang:tsx` / `kind:class` queries to zero results on any codebase
///   where non-matching rows out-rank the matching ones in the FTS5
///   index (e.g. a Rails repo with a large JS bundle).
/// - Empty text: no results (FTS5 MATCH requires a query term).
pub fn search(db: &Database, q: &ParsedQuery, limit: usize) -> Result<Vec<Node>> {
    if q.text.is_empty() {
        // No text — for MVP we treat as "no results"; refining later.
        return Ok(Vec::new());
    }
    let kind_str = q.kind.and_then(enum_as_str);
    let lang_str = q.language.and_then(enum_as_str);
    db.search_nodes_filtered(&q.text, kind_str.as_deref(), lang_str.as_deref(), limit)
        .map_err(Into::into)
}

/// Render a serde-tagged enum (e.g. [`NodeKind`], [`Language`]) as the
/// `rename_all = "snake_case"` string SQLite stores in the `nodes.kind`
/// / `nodes.language` columns. Returns `None` only on serde failure,
/// which shouldn't happen for these enums in practice.
fn enum_as_str<T: serde::Serialize>(v: T) -> Option<String> {
    serde_json::to_value(v)
        .ok()
        .and_then(|val| val.as_str().map(String::from))
}
