//! Search query parser tests.
//!
//! Mirrors TS `src/search/query-parser.ts` syntax:
//! - bare words → free-text match
//! - `kind:function` → filter by NodeKind
//! - `lang:python` → filter by Language
//! - mix freely; tokens AND together

use codegraph_core::{Language, NodeKind};
use codegraph_search::ParsedQuery;

#[test]
fn parses_free_text_only() {
    let q = ParsedQuery::parse("calculateTotal");
    assert_eq!(q.text, "calculateTotal");
    assert!(q.kind.is_none());
    assert!(q.language.is_none());
}

#[test]
fn parses_kind_filter() {
    let q = ParsedQuery::parse("kind:function foo");
    assert_eq!(q.kind, Some(NodeKind::Function));
    assert_eq!(q.text, "foo");
}

#[test]
fn parses_language_filter() {
    let q = ParsedQuery::parse("lang:python helper");
    assert_eq!(q.language, Some(Language::Python));
    assert_eq!(q.text, "helper");
}

#[test]
fn parses_multiple_filters_order_independent() {
    let a = ParsedQuery::parse("kind:class lang:rust impl");
    let b = ParsedQuery::parse("lang:rust kind:class impl");
    assert_eq!(a, b);
    assert_eq!(a.kind, Some(NodeKind::Class));
    assert_eq!(a.language, Some(Language::Rust));
    assert_eq!(a.text, "impl");
}

#[test]
fn unknown_kind_strips_filter_prefix_so_fts_is_safe() {
    // Unrecognised `kind:` / `lang:` filters used to leak the raw token
    // (e.g. `kind:wat`) into the FTS5 query, which SQLite then parsed as
    // a column-prefix match against a non-existent `kind` column and
    // failed the whole search with `sqlite: no such column: kind`. The
    // parser now drops the colon prefix and keeps the value, so a
    // user-meant filter still contributes a useful free-text term.
    let q = ParsedQuery::parse("kind:wat foo");
    assert!(q.kind.is_none());
    assert_eq!(q.text, "wat foo");
}

#[test]
fn unknown_lang_strips_filter_prefix_so_fts_is_safe() {
    let q = ParsedQuery::parse("lang:xyz foo");
    assert!(q.language.is_none());
    assert_eq!(q.text, "xyz foo");
}

#[test]
fn lang_alias_rs_maps_to_rust() {
    let q = ParsedQuery::parse("lang:rs foo");
    assert_eq!(q.language, Some(Language::Rust));
    assert_eq!(q.text, "foo");
}

#[test]
fn lang_alias_py_maps_to_python() {
    let q = ParsedQuery::parse("lang:py helper");
    assert_eq!(q.language, Some(Language::Python));
    assert_eq!(q.text, "helper");
}

#[test]
fn lang_alias_ts_maps_to_typescript() {
    let q = ParsedQuery::parse("lang:ts foo");
    assert_eq!(q.language, Some(Language::Typescript));
}

#[test]
fn lang_alias_cs_maps_to_csharp() {
    let q = ParsedQuery::parse("lang:cs foo");
    assert_eq!(q.language, Some(Language::Csharp));
}

#[test]
fn empty_query_is_empty_text() {
    let q = ParsedQuery::parse("");
    assert_eq!(q.text, "");
}
