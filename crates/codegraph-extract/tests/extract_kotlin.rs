use codegraph_core::{Language, NodeKind, Visibility};
use codegraph_extract::{extract_source, ExtractInput};

fn extract_kt(src: &str) -> codegraph_extract::ExtractResult {
    extract_source(ExtractInput {
        path: "A.kt",
        source: src,
        language: Language::Kotlin,
    })
    .expect("extract")
}

#[test]
fn kotlin_extracts_class_and_function() {
    let src = "class Greeter {\n    fun greet() {}\n}\n";
    let r = extract_kt(src);
    assert!(
        r.nodes
            .iter()
            .any(|n| n.kind == NodeKind::Class && n.name == "Greeter"),
        "got: {:?}",
        r.nodes
            .iter()
            .map(|n| (&n.name, n.kind))
            .collect::<Vec<_>>()
    );
    assert!(r
        .nodes
        .iter()
        .any(|n| n.kind == NodeKind::Function && n.name == "greet"));
}

#[test]
fn kotlin_extracts_object_as_class() {
    let src = "object Singleton {\n    fun ping() {}\n}\n";
    let r = extract_kt(src);
    assert!(r
        .nodes
        .iter()
        .any(|n| n.kind == NodeKind::Class && n.name == "Singleton"));
}

#[test]
fn kotlin_extracts_interface() {
    let src = "interface Drawable {\n    fun draw()\n}\n";
    let r = extract_kt(src);
    assert!(
        r.nodes
            .iter()
            .any(|n| n.kind == NodeKind::Interface && n.name == "Drawable"),
        "got: {:?}",
        r.nodes
            .iter()
            .map(|n| (&n.name, n.kind))
            .collect::<Vec<_>>()
    );
}

#[test]
fn kotlin_extracts_docstring_for_function() {
    let src = "/**\n * Does something.\n */\nfun foo() {}\n";
    let r = extract_kt(src);
    let f = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Function && n.name == "foo")
        .expect("function");
    let doc = f.docstring.as_deref().unwrap_or("");
    assert!(doc.contains("Does something."), "doc: {:?}", doc);
    assert!(!doc.contains("/**"), "should be stripped: {:?}", doc);
}

#[test]
fn kotlin_extracts_signature() {
    let src = "public suspend fun foo(x: Int): Boolean {\n    return true\n}\n";
    let r = extract_kt(src);
    let f = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Function && n.name == "foo")
        .expect("function");
    let sig = f.signature.as_deref().unwrap_or("");
    assert!(
        sig.contains("public suspend fun foo(x: Int): Boolean"),
        "sig: {:?}",
        sig
    );
    assert!(
        !sig.contains('{'),
        "sig should exclude body brace: {:?}",
        sig
    );
}

#[test]
fn kotlin_extracts_single_decorator() {
    let src = "@JvmStatic\nfun foo() {}\n";
    let r = extract_kt(src);
    let f = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Function && n.name == "foo")
        .expect("function");
    assert!(
        f.decorators.iter().any(|d| d.contains("@JvmStatic")),
        "decorators: {:?}",
        f.decorators
    );
}

#[test]
fn kotlin_extracts_visibility() {
    let src = "public fun a() {}\nprivate fun b() {}\nprotected fun c() {}\ninternal fun d() {}\nfun e() {}\n";
    let r = extract_kt(src);
    let a = r.nodes.iter().find(|n| n.name == "a").expect("a");
    let b = r.nodes.iter().find(|n| n.name == "b").expect("b");
    let c = r.nodes.iter().find(|n| n.name == "c").expect("c");
    let d = r.nodes.iter().find(|n| n.name == "d").expect("d");
    let e = r.nodes.iter().find(|n| n.name == "e").expect("e");
    assert_eq!(a.visibility, Some(Visibility::Public));
    assert_eq!(b.visibility, Some(Visibility::Private));
    assert_eq!(c.visibility, Some(Visibility::Protected));
    assert_eq!(d.visibility, Some(Visibility::Internal));
    // No modifier in Kotlin defaults to public.
    assert_eq!(e.visibility, Some(Visibility::Public));
}

#[test]
fn kotlin_extracts_type_parameters() {
    let src = "fun <T, R : Comparable<T>> foo(x: T): R = TODO()\n";
    let r = extract_kt(src);
    let f = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Function && n.name == "foo")
        .expect("function");
    assert!(
        f.type_parameters.iter().any(|p| p == "T"),
        "tps: {:?}",
        f.type_parameters
    );
    assert!(
        f.type_parameters.iter().any(|p| p == "R"),
        "tps: {:?}",
        f.type_parameters
    );
}
