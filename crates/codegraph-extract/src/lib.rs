//! codegraph-extract: tree-sitter wrappers + per-language extractors.
//!
//! Each language has its own `languages::<lang>::extract` function that
//! walks the tree-sitter AST and emits `Node` records. Extractors do
//! NOT resolve references — that's `codegraph-resolve`'s job.

use codegraph_core::{Language, Node};
use sha2::{Digest, Sha256};
use thiserror::Error;

pub mod languages;

#[derive(Debug, Error)]
pub enum ExtractError {
    #[error("unsupported language: {0:?}")]
    UnsupportedLanguage(Language),
    #[error("tree-sitter parser init failed: {0}")]
    ParserInit(String),
    #[error("tree-sitter failed to parse {path}")]
    ParseFailed { path: String },
}

pub type Result<T> = std::result::Result<T, ExtractError>;

/// One file's worth of source to extract from.
pub struct ExtractInput<'a> {
    pub path: &'a str,
    pub source: &'a str,
    pub language: Language,
}

/// A call-site discovered by an extractor.
///
/// Call sites are *not* nodes in the wire-compatible graph schema (the
/// TS reference has exactly 22 NodeKinds and we must match them — see
/// `codegraph-core/tests/node_kind.rs`). Instead they're persisted as
/// rows in the `unresolved_refs` table with `reference_kind = "call"`,
/// and `codegraph-resolve::resolve_calls` later binds them to target
/// nodes via name-matching and writes `Calls` edges.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallSite {
    /// Pre-computed id of the enclosing function/method (the source of
    /// the eventual Calls edge). Empty string for top-level / module
    /// level calls — those are dropped by the resolver.
    pub enclosing_id: String,
    /// Callee identifier (e.g. `foo` from `foo(x)`, `bar` from `a.bar()`).
    pub name: String,
    pub file_path: String,
    pub start_line: u32,
    pub start_column: u32,
}

/// An inheritance reference (extends / implements) discovered by an extractor.
///
/// Persisted in `unresolved_refs` with `reference_kind = "extends"` or
/// `"implements"`; `codegraph-resolve::resolve_inheritance` later binds them
/// to Class/Interface/Trait/Protocol/Struct target nodes and writes
/// `Extends` / `Implements` edges.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InheritanceRef {
    /// Id of the child class node (the source of the eventual edge).
    pub from_node_id: String,
    /// Parent / interface name (the callee-style identifier we will resolve).
    pub name: String,
    /// `"extends"` or `"implements"`.
    pub kind: &'static str,
    pub file_path: String,
    pub start_line: u32,
    pub start_column: u32,
}

#[derive(Debug, Default)]
pub struct ExtractResult {
    pub nodes: Vec<Node>,
    pub call_sites: Vec<CallSite>,
    pub inheritance_refs: Vec<InheritanceRef>,
}

pub fn extract_source(input: ExtractInput<'_>) -> Result<ExtractResult> {
    // DFM/FMX files are Delphi form definitions — same Pascal language
    // classification, but a non-tree-sitter line-based format. Dispatch
    // by file extension before the tree-sitter routing below.
    if input.language == Language::Pascal {
        let lower_path = input.path.to_ascii_lowercase();
        if lower_path.ends_with(".dfm") || lower_path.ends_with(".fmx") {
            return languages::dfm::extract(&input);
        }
    }
    match input.language {
        Language::Typescript | Language::Tsx => languages::typescript::extract(&input),
        Language::Javascript | Language::Jsx => languages::typescript::extract(&input),
        Language::Python => languages::python::extract(&input),
        Language::Rust => languages::rust::extract(&input),
        Language::Go => languages::go::extract(&input),
        Language::Java => languages::java::extract(&input),
        Language::C => languages::c::extract(&input),
        Language::Cpp => languages::cpp::extract(&input),
        Language::Csharp => languages::csharp::extract(&input),
        Language::Php => languages::php::extract(&input),
        Language::Ruby => languages::ruby::extract(&input),
        Language::Svelte => languages::svelte::extract(&input),
        Language::Vue => languages::vue::extract(&input),
        Language::Liquid => languages::liquid::extract(&input),
        Language::Swift => languages::swift::extract(&input),
        Language::Kotlin => languages::kotlin::extract(&input),
        Language::Dart => languages::dart::extract(&input),
        Language::Scala => languages::scala::extract(&input),
        Language::Pascal => languages::pascal::extract(&input),
        other => Err(ExtractError::UnsupportedLanguage(other)),
    }
}

/// Deterministic node id: sha256(file_path || "::" || qualified_name)[..16].
pub fn node_id(file_path: &str, qualified_name: &str) -> String {
    let mut h = Sha256::new();
    h.update(file_path.as_bytes());
    h.update(b"::");
    h.update(qualified_name.as_bytes());
    let digest = h.finalize();
    let mut s = String::with_capacity(32);
    for byte in digest.iter().take(8) {
        s.push_str(&format!("{:02x}", byte));
    }
    s
}
