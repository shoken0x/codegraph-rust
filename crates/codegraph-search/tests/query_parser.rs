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
fn unknown_kind_falls_back_to_text() {
    let q = ParsedQuery::parse("kind:wat foo");
    assert!(q.kind.is_none());
    assert_eq!(q.text, "kind:wat foo");
}

#[test]
fn empty_query_is_empty_text() {
    let q = ParsedQuery::parse("");
    assert_eq!(q.text, "");
}
