//! TDD coverage for TSX extraction.
//!
//! `Language::Tsx` routes through `tree_sitter_typescript::language_tsx()` —
//! these tests confirm enrichment fields populate identically to plain TS.

use codegraph_core::{Language, NodeKind, Visibility};
use codegraph_extract::{extract_source, ExtractInput};

fn extract_tsx(src: &str) -> codegraph_extract::ExtractResult {
    extract_source(ExtractInput {
        path: "src/a.tsx",
        source: src,
        language: Language::Tsx,
    })
    .expect("extract")
}

#[test]
fn tsx_extracts_function() {
    let r = extract_tsx("function foo(): number { return 1; }");
    let fns: Vec<_> = r
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Function)
        .collect();
    assert_eq!(fns.len(), 1, "want 1 function, got {:?}", r.nodes);
    assert_eq!(fns[0].name, "foo");
    assert_eq!(fns[0].language, Language::Tsx);
}

#[test]
fn tsx_extracts_class_with_method() {
    let src = r#"
        class Greeter {
            greet(name: string): string { return name; }
        }
    "#;
    let r = extract_tsx(src);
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
fn tsx_extracts_jsdoc_as_docstring() {
    let src = "/**\n * Adds two numbers.\n */\nfunction add(a: number, b: number): number { return a + b; }\n";
    let r = extract_tsx(src);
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
fn tsx_extracts_signature() {
    let src = "function add(a: number, b: number): number { return a + b; }\n";
    let r = extract_tsx(src);
    let f = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Function && n.name == "add")
        .expect("function");
    let sig = f.signature.as_deref().unwrap_or("");
    assert!(
        sig.contains("add(a: number, b: number)"),
        "signature: {:?}",
        sig
    );
    assert!(
        !sig.contains("return a + b"),
        "signature should not include body: {:?}",
        sig
    );
}

#[test]
fn tsx_extracts_class_with_visibility_modifiers() {
    let src =
        "class C {\n  public a(): void {}\n  private b(): void {}\n  protected c(): void {}\n}\n";
    let r = extract_tsx(src);
    let a = r.nodes.iter().find(|n| n.name == "a").expect("a");
    let b = r.nodes.iter().find(|n| n.name == "b").expect("b");
    let c = r.nodes.iter().find(|n| n.name == "c").expect("c");
    assert_eq!(a.visibility, Some(Visibility::Public));
    assert_eq!(b.visibility, Some(Visibility::Private));
    assert_eq!(c.visibility, Some(Visibility::Protected));
}
