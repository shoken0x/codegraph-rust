use codegraph_core::{Language, NodeKind, Visibility};
use codegraph_extract::{extract_source, ExtractInput};

fn extract_java(src: &str) -> codegraph_extract::ExtractResult {
    extract_source(ExtractInput {
        path: "A.java",
        source: src,
        language: Language::Java,
    })
    .expect("extract")
}

#[test]
fn java_extracts_class_and_method() {
    let src = "class Greeter { void greet() {} }\n";
    let r = extract_java(src);
    assert!(r
        .nodes
        .iter()
        .any(|n| n.kind == NodeKind::Class && n.name == "Greeter"));
    let m = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Method && n.name == "greet")
        .expect("method");
    assert!(!m.is_static);
}

#[test]
fn java_extracts_static_method() {
    let src = "class U { static int add(int a, int b) { return a + b; } }\n";
    let r = extract_java(src);
    let m = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Method && n.name == "add")
        .expect("method");
    assert!(m.is_static);
}

#[test]
fn java_extracts_interface_and_enum() {
    let src = "interface I { void d(); } enum E { A, B }\n";
    let r = extract_java(src);
    assert!(r
        .nodes
        .iter()
        .any(|n| n.kind == NodeKind::Interface && n.name == "I"));
    assert!(r
        .nodes
        .iter()
        .any(|n| n.kind == NodeKind::Enum && n.name == "E"));
}

#[test]
fn java_extracts_docstring_for_function() {
    let src = "class C {\n  /**\n   * Does something.\n   */\n  void foo() {}\n}\n";
    let r = extract_java(src);
    let m = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Method && n.name == "foo")
        .expect("method");
    let doc = m.docstring.as_deref().unwrap_or("");
    assert!(doc.contains("Does something."), "doc: {:?}", doc);
    assert!(!doc.contains("/**"), "should be stripped: {:?}", doc);
}

#[test]
fn java_extracts_signature() {
    let src = "class C {\n  public static void main(String[] args) throws IOException { }\n}\n";
    let r = extract_java(src);
    let m = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Method && n.name == "main")
        .expect("method");
    let sig = m.signature.as_deref().unwrap_or("");
    assert!(
        sig.contains("public static void main(String[] args)"),
        "sig: {:?}",
        sig
    );
    assert!(
        sig.contains("throws IOException"),
        "sig should include throws: {:?}",
        sig
    );
}

#[test]
fn java_extracts_single_decorator() {
    let src = "class C {\n  @Override\n  public String toString() { return \"\"; }\n}\n";
    let r = extract_java(src);
    let m = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Method && n.name == "toString")
        .expect("method");
    assert!(
        m.decorators.iter().any(|d| d.contains("Override")),
        "decorators: {:?}",
        m.decorators
    );
}

#[test]
fn java_extracts_visibility_modifier() {
    let src = "class C {\n  public void a() {}\n  private void b() {}\n  protected void c() {}\n  void d() {}\n}\n";
    let r = extract_java(src);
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
fn java_extracts_type_parameters() {
    let src = "class Box<T, U extends Number> { }\n";
    let r = extract_java(src);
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
