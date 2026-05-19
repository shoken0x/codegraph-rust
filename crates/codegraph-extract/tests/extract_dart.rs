use codegraph_core::{Language, NodeKind, Visibility};
use codegraph_extract::{extract_source, ExtractInput};

fn extract_dart(src: &str) -> codegraph_extract::ExtractResult {
    extract_source(ExtractInput {
        path: "a.dart",
        source: src,
        language: Language::Dart,
    })
    .expect("extract")
}

#[test]
fn dart_extracts_class() {
    let src = "class Greeter {\n  void greet() {}\n}\n";
    let r = extract_dart(src);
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
}

#[test]
fn dart_extracts_method_inside_class() {
    let src = "class Calc {\n  int add(int a, int b) => a + b;\n}\n";
    let r = extract_dart(src);
    assert!(
        r.nodes
            .iter()
            .any(|n| n.kind == NodeKind::Method && n.name == "add"),
        "got: {:?}",
        r.nodes
            .iter()
            .map(|n| (&n.name, n.kind))
            .collect::<Vec<_>>()
    );
}

#[test]
fn dart_extracts_top_level_function() {
    let src = "void main() {}\nint square(int x) => x * x;\n";
    let r = extract_dart(src);
    assert!(
        r.nodes
            .iter()
            .any(|n| n.kind == NodeKind::Function && n.name == "main"),
        "got: {:?}",
        r.nodes
            .iter()
            .map(|n| (&n.name, n.kind))
            .collect::<Vec<_>>()
    );
}

#[test]
fn dart_extracts_docstring_for_function() {
    let src = "/// Fetches a thing.\n/// Two.\nFuture<String> fetchUser(int id) async {}\n";
    let r = extract_dart(src);
    let f = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Function && n.name == "fetchUser")
        .expect("function");
    let doc = f.docstring.as_deref().unwrap_or("");
    assert!(doc.contains("Fetches a thing."), "doc: {:?}", doc);
    assert!(doc.contains("Two."), "doc: {:?}", doc);
    assert!(!doc.contains("///"), "should be stripped: {:?}", doc);
}

#[test]
fn dart_extracts_signature() {
    let src = "Future<String> fetchUser(int id) async {\n  return 'a';\n}\n";
    let r = extract_dart(src);
    let f = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Function && n.name == "fetchUser")
        .expect("function");
    let sig = f.signature.as_deref().unwrap_or("");
    assert!(
        sig.contains("Future<String> fetchUser(int id)"),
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
fn dart_extracts_single_decorator() {
    let src = "@override\nvoid foo() {}\n";
    let r = extract_dart(src);
    let f = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Function && n.name == "foo")
        .expect("function");
    assert!(
        f.decorators.iter().any(|d| d.contains("@override")),
        "decorators: {:?}",
        f.decorators
    );
}

#[test]
fn dart_extracts_visibility() {
    // Dart uses a leading underscore as the privacy marker.
    let src = "void _hidden() {}\nvoid shown() {}\n";
    let r = extract_dart(src);
    let p = r.nodes.iter().find(|n| n.name == "_hidden").expect("priv");
    let pub_ = r.nodes.iter().find(|n| n.name == "shown").expect("pub");
    assert_eq!(p.visibility, Some(Visibility::Private));
    assert_eq!(pub_.visibility, Some(Visibility::Public));
}
