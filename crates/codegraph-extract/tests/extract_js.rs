//! TDD coverage for plain JavaScript extraction.
//!
//! `Language::Javascript` flows through the TypeScript extractor (TS grammar
//! is a superset of JS). These tests pin that JS-specific shapes still produce
//! enriched fields (docstring / signature / etc.).

use codegraph_core::{Language, NodeKind};
use codegraph_extract::{extract_source, ExtractInput};

fn extract_js(src: &str) -> codegraph_extract::ExtractResult {
    extract_source(ExtractInput {
        path: "src/a.js",
        source: src,
        language: Language::Javascript,
    })
    .expect("extract")
}

#[test]
fn js_extracts_function() {
    let r = extract_js("function foo() { return 1; }");
    let fns: Vec<_> = r
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Function)
        .collect();
    assert_eq!(fns.len(), 1, "want 1 function, got {:?}", r.nodes);
    assert_eq!(fns[0].name, "foo");
    assert_eq!(fns[0].language, Language::Javascript);
}

#[test]
fn js_extracts_class_with_method() {
    let src = r#"
        class Greeter {
            greet(name) { return name; }
        }
    "#;
    let r = extract_js(src);
    assert!(
        r.nodes
            .iter()
            .any(|n| n.kind == NodeKind::Class && n.name == "Greeter"),
        "missing class Greeter; nodes: {:?}",
        r.nodes
    );
    assert!(
        r.nodes
            .iter()
            .any(|n| n.kind == NodeKind::Method && n.name == "greet"),
        "missing method greet; nodes: {:?}",
        r.nodes
    );
}

#[test]
fn js_extracts_jsdoc_as_docstring() {
    let src =
        "/**\n * Adds two numbers.\n * @param a first\n */\nfunction add(a, b) { return a + b; }\n";
    let r = extract_js(src);
    let f = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Function && n.name == "add")
        .expect("function");
    let doc = f.docstring.as_deref().unwrap_or("");
    assert!(
        doc.contains("Adds two numbers."),
        "docstring missing summary: {:?}",
        f.docstring
    );
    assert!(
        !doc.contains("/**"),
        "docstring should be stripped: {:?}",
        doc
    );
}

#[test]
fn js_extracts_signature() {
    let src = "function add(a, b) { return a + b; }\n";
    let r = extract_js(src);
    let f = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Function && n.name == "add")
        .expect("function");
    let sig = f.signature.as_deref().unwrap_or("");
    assert!(sig.contains("add(a, b)"), "signature: {:?}", sig);
    assert!(
        !sig.contains("return a + b"),
        "signature should not include body: {:?}",
        sig
    );
}
