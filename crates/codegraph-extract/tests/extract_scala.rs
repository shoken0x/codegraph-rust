use codegraph_core::{Language, NodeKind, Visibility};
use codegraph_extract::{extract_source, ExtractInput};

fn extract_scala(src: &str) -> codegraph_extract::ExtractResult {
    extract_source(ExtractInput {
        path: "A.scala",
        source: src,
        language: Language::Scala,
    })
    .expect("extract")
}

#[test]
fn scala_extracts_class_and_function() {
    let src = "class Greeter {\n  def greet(): Unit = {}\n}\n";
    let r = extract_scala(src);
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
fn scala_extracts_object_as_class() {
    let src = "object Singleton {\n  def ping(): Unit = {}\n}\n";
    let r = extract_scala(src);
    assert!(r
        .nodes
        .iter()
        .any(|n| n.kind == NodeKind::Class && n.name == "Singleton"));
}

#[test]
fn scala_extracts_trait() {
    let src = "trait Drawable {\n  def draw(): Unit\n}\n";
    let r = extract_scala(src);
    assert!(
        r.nodes
            .iter()
            .any(|n| n.kind == NodeKind::Trait && n.name == "Drawable"),
        "got: {:?}",
        r.nodes
            .iter()
            .map(|n| (&n.name, n.kind))
            .collect::<Vec<_>>()
    );
}

#[test]
fn scala_extracts_docstring_for_function() {
    let src = "/** Does something. */\ndef foo(): Unit = {}\n";
    let r = extract_scala(src);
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
fn scala_extracts_signature() {
    let src = "def foo[T](x: Int): String = \"y\"\n";
    let r = extract_scala(src);
    let f = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Function && n.name == "foo")
        .expect("function");
    let sig = f.signature.as_deref().unwrap_or("");
    assert!(sig.contains("def foo[T](x: Int): String"), "sig: {:?}", sig);
    assert!(!sig.contains('='), "sig should exclude body: {:?}", sig);
}

#[test]
fn scala_extracts_decorator() {
    let src = "@deprecated\ndef foo(): Unit = {}\n";
    let r = extract_scala(src);
    let f = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Function && n.name == "foo")
        .expect("function");
    assert!(
        f.decorators.iter().any(|d| d.contains("@deprecated")),
        "decorators: {:?}",
        f.decorators
    );
}

#[test]
fn scala_extracts_visibility() {
    let src = "private def a(): Unit = {}\nprotected def b(): Unit = {}\ndef c(): Unit = {}\nprivate[scope] def d(): Unit = {}\n";
    let r = extract_scala(src);
    let a = r.nodes.iter().find(|n| n.name == "a").expect("a");
    let b = r.nodes.iter().find(|n| n.name == "b").expect("b");
    let c = r.nodes.iter().find(|n| n.name == "c").expect("c");
    let d = r.nodes.iter().find(|n| n.name == "d").expect("d");
    assert_eq!(a.visibility, Some(Visibility::Private));
    assert_eq!(b.visibility, Some(Visibility::Protected));
    // Scala default is public.
    assert_eq!(c.visibility, Some(Visibility::Public));
    // `private[scope]` is also Private.
    assert_eq!(d.visibility, Some(Visibility::Private));
}

#[test]
fn scala_extracts_type_parameters() {
    let src = "def foo[T <: AnyRef, U](x: T): U = x.asInstanceOf[U]\n";
    let r = extract_scala(src);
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
        f.type_parameters.iter().any(|p| p == "U"),
        "tps: {:?}",
        f.type_parameters
    );
}
