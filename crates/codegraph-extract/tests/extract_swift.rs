use codegraph_core::{Language, NodeKind, Visibility};
use codegraph_extract::{extract_source, ExtractInput};

fn extract_swift(src: &str) -> codegraph_extract::ExtractResult {
    extract_source(ExtractInput {
        path: "A.swift",
        source: src,
        language: Language::Swift,
    })
    .expect("extract")
}

#[test]
fn swift_extracts_class_and_function() {
    let src = "class Greeter {\n    func greet() {}\n}\n";
    let r = extract_swift(src);
    assert!(
        r.nodes
            .iter()
            .any(|n| n.kind == NodeKind::Class && n.name == "Greeter"),
        "expected Greeter class, got: {:?}",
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
fn swift_extracts_protocol() {
    let src = "protocol Drawable {\n    func draw()\n}\n";
    let r = extract_swift(src);
    assert!(r
        .nodes
        .iter()
        .any(|n| n.kind == NodeKind::Protocol && n.name == "Drawable"));
}

#[test]
fn swift_extracts_enum() {
    let src = "enum Direction {\n    case north\n    case south\n}\n";
    let r = extract_swift(src);
    assert!(
        r.nodes
            .iter()
            .any(|n| n.kind == NodeKind::Enum && n.name == "Direction"),
        "expected Direction enum, got: {:?}",
        r.nodes
            .iter()
            .map(|n| (&n.name, n.kind))
            .collect::<Vec<_>>()
    );
}

#[test]
fn swift_extracts_docstring_for_function() {
    let src = "/// Greets the world.\n/// Second line.\nfunc foo() {}\n";
    let r = extract_swift(src);
    let f = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Function && n.name == "foo")
        .expect("function");
    let doc = f.docstring.as_deref().unwrap_or("");
    assert!(doc.contains("Greets the world."), "doc: {:?}", doc);
    assert!(doc.contains("Second line."), "doc: {:?}", doc);
    assert!(!doc.contains("///"), "should be stripped: {:?}", doc);
}

#[test]
fn swift_extracts_signature() {
    let src = "public func foo(_ x: Int) async throws -> Bool {\n    return true\n}\n";
    let r = extract_swift(src);
    let f = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Function && n.name == "foo")
        .expect("function");
    let sig = f.signature.as_deref().unwrap_or("");
    assert!(sig.contains("public func foo(_ x: Int)"), "sig: {:?}", sig);
    assert!(
        sig.contains("-> Bool"),
        "sig should include return type: {:?}",
        sig
    );
    assert!(
        !sig.contains('{'),
        "sig should exclude body brace: {:?}",
        sig
    );
}

#[test]
fn swift_extracts_single_decorator() {
    let src = "@objc\nfunc foo() {}\n";
    let r = extract_swift(src);
    let f = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Function && n.name == "foo")
        .expect("function");
    assert!(
        f.decorators.iter().any(|d| d.contains("@objc")),
        "decorators: {:?}",
        f.decorators
    );
}

#[test]
fn swift_extracts_visibility() {
    let src =
        "public func a() {}\nprivate func b() {}\nfileprivate func c() {}\ninternal func d() {}\n";
    let r = extract_swift(src);
    let a = r.nodes.iter().find(|n| n.name == "a").expect("a");
    let b = r.nodes.iter().find(|n| n.name == "b").expect("b");
    let c = r.nodes.iter().find(|n| n.name == "c").expect("c");
    let d = r.nodes.iter().find(|n| n.name == "d").expect("d");
    assert_eq!(a.visibility, Some(Visibility::Public));
    assert_eq!(b.visibility, Some(Visibility::Private));
    assert_eq!(c.visibility, Some(Visibility::Private));
    assert_eq!(d.visibility, Some(Visibility::Internal));
}

#[test]
fn swift_extracts_type_parameters() {
    let src = "func foo<T, U: Equatable>(_ x: T, y: U) {}\n";
    let r = extract_swift(src);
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
