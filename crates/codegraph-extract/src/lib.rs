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

#[derive(Debug, Default)]
pub struct ExtractResult {
    pub nodes: Vec<Node>,
}

pub fn extract_source(input: ExtractInput<'_>) -> Result<ExtractResult> {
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
pub(crate) fn node_id(file_path: &str, qualified_name: &str) -> String {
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
