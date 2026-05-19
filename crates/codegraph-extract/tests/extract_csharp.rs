use codegraph_core::{Language, NodeKind, Visibility};
use codegraph_extract::{extract_source, ExtractInput};

fn extract_cs(src: &str) -> codegraph_extract::ExtractResult {
    extract_source(ExtractInput {
        path: "A.cs",
        source: src,
        language: Language::Csharp,
    })
    .expect("extract")
}

#[test]
fn csharp_extracts_class_and_method() {
    let src = "class Greeter { public void Greet() {} }\n";
    let r = extract_cs(src);
    assert!(r
        .nodes
        .iter()
        .any(|n| n.kind == NodeKind::Class && n.name == "Greeter"));
    let m = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Method && n.name == "Greet")
        .expect("method");
    assert!(!m.is_static);
}

#[test]
fn csharp_extracts_static_method() {
    let src = "class U { public static int Add(int a, int b) { return a + b; } }\n";
    let r = extract_cs(src);
    let m = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Method && n.name == "Add")
        .expect("method");
    assert!(m.is_static);
}

#[test]
fn csharp_extracts_docstring_for_function() {
    let src = "class C {\n  /// <summary>Does something.</summary>\n  /// <returns>nothing</returns>\n  public void Foo() {}\n}\n";
    let r = extract_cs(src);
    let m = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Method && n.name == "Foo")
        .expect("method");
    let doc = m.docstring.as_deref().unwrap_or("");
    assert!(doc.contains("Does something."), "doc: {:?}", doc);
    assert!(!doc.contains("///"), "should strip: {:?}", doc);
}

#[test]
fn csharp_extracts_signature() {
    let src = "class C {\n  public static int Add(int a, int b) { return a + b; }\n}\n";
    let r = extract_cs(src);
    let m = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Method && n.name == "Add")
        .expect("method");
    let sig = m.signature.as_deref().unwrap_or("");
    assert!(
        sig.contains("public static int Add(int a, int b)"),
        "sig: {:?}",
        sig
    );
    assert!(!sig.contains("return a + b"), "no body: {:?}", sig);
}

#[test]
fn csharp_extracts_attribute() {
    let src = "class C {\n  [Obsolete]\n  public void Foo() {}\n}\n";
    let r = extract_cs(src);
    let m = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Method && n.name == "Foo")
        .expect("method");
    assert!(
        m.decorators.iter().any(|d| d.contains("Obsolete")),
        "decorators: {:?}",
        m.decorators
    );
}

#[test]
fn csharp_extracts_visibility_modifier() {
    let src = "class C {\n  public void a() {}\n  private void b() {}\n  protected void c() {}\n  internal void d() {}\n}\n";
    let r = extract_cs(src);
    let a = r.nodes.iter().find(|n| n.name == "a").expect("a");
    let b = r.nodes.iter().find(|n| n.name == "b").expect("b");
    let c = r.nodes.iter().find(|n| n.name == "c").expect("c");
    let d = r.nodes.iter().find(|n| n.name == "d").expect("d");
    assert_eq!(a.visibility, Some(Visibility::Public));
    assert_eq!(b.visibility, Some(Visibility::Private));
    assert_eq!(c.visibility, Some(Visibility::Protected));
    assert_eq!(d.visibility, Some(Visibility::Internal));
}

#[test]
fn csharp_extracts_type_parameters() {
    let src = "class Box<T, U> { public T Pick(T a, U b) { return a; } }\n";
    let r = extract_cs(src);
    let c = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Class && n.name == "Box")
        .expect("class");
    assert!(
        c.type_parameters.iter().any(|p| p == "T"),
        "tps: {:?}",
        c.type_parameters
    );
    assert!(
        c.type_parameters.iter().any(|p| p == "U"),
        "tps: {:?}",
        c.type_parameters
    );
}

#[test]
fn csharp_extracts_interface_and_enum() {
    let src = "interface IThing { void Do(); } enum Color { Red, Green }\n";
    let r = extract_cs(src);
    assert!(r
        .nodes
        .iter()
        .any(|n| n.kind == NodeKind::Interface && n.name == "IThing"));
    assert!(r
        .nodes
        .iter()
        .any(|n| n.kind == NodeKind::Enum && n.name == "Color"));
}
