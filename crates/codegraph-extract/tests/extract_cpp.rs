use codegraph_core::{Language, NodeKind, Visibility};
use codegraph_extract::{extract_source, ExtractInput};

fn extract_cpp(src: &str) -> codegraph_extract::ExtractResult {
    extract_source(ExtractInput {
        path: "a.cpp",
        source: src,
        language: Language::Cpp,
    })
    .expect("extract")
}

#[test]
fn cpp_extracts_function_and_class() {
    let src = "class Greeter { public: void greet() {} };\nint main() { return 0; }\n";
    let r = extract_cpp(src);
    assert!(r
        .nodes
        .iter()
        .any(|n| n.kind == NodeKind::Class && n.name == "Greeter"));
    assert!(r
        .nodes
        .iter()
        .any(|n| n.kind == NodeKind::Function && n.name == "main"));
}

#[test]
fn cpp_extracts_struct() {
    let src = "struct Point { int x; int y; };\n";
    let r = extract_cpp(src);
    assert!(r
        .nodes
        .iter()
        .any(|n| n.kind == NodeKind::Struct && n.name == "Point"));
}

#[test]
fn cpp_extracts_namespace() {
    let src = "namespace util { int helper() { return 1; } }\n";
    let r = extract_cpp(src);
    assert!(r
        .nodes
        .iter()
        .any(|n| n.kind == NodeKind::Namespace && n.name == "util"));
    // Function inside namespace should still be discovered.
    assert!(r.nodes.iter().any(
        |n| n.name == "helper" && (n.kind == NodeKind::Function || n.kind == NodeKind::Method)
    ));
}

#[test]
fn cpp_extracts_docstring_for_function() {
    let src = "/** Adds two numbers.\n *  Returns the sum.\n */\nint add(int a, int b) { return a + b; }\n";
    let r = extract_cpp(src);
    let f = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Function && n.name == "add")
        .expect("function");
    let doc = f.docstring.as_deref().unwrap_or("");
    assert!(doc.contains("Adds two numbers."), "doc: {:?}", doc);
    assert!(!doc.contains("/**"), "should strip: {:?}", doc);
}

#[test]
fn cpp_extracts_signature() {
    let src = "template<typename T>\nT identity(T x) { return x; }\n";
    let r = extract_cpp(src);
    let f = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Function && n.name == "identity")
        .expect("function");
    let sig = f.signature.as_deref().unwrap_or("");
    assert!(sig.contains("identity(T x)"), "sig: {:?}", sig);
    assert!(!sig.contains("return x"), "no body: {:?}", sig);
}

#[test]
fn cpp_extracts_class_member_visibility() {
    let src = "class C {\npublic:\n  void a() {}\nprivate:\n  void b() {}\nprotected:\n  void c() {}\n};\n";
    let r = extract_cpp(src);
    let a = r.nodes.iter().find(|n| n.name == "a").expect("a");
    let b = r.nodes.iter().find(|n| n.name == "b").expect("b");
    let c = r.nodes.iter().find(|n| n.name == "c").expect("c");
    assert_eq!(a.visibility, Some(Visibility::Public));
    assert_eq!(b.visibility, Some(Visibility::Private));
    assert_eq!(c.visibility, Some(Visibility::Protected));
}

#[test]
fn cpp_extracts_type_parameters() {
    let src = "template<typename T, class U>\nT pick(T a, U b) { return a; }\n";
    let r = extract_cpp(src);
    let f = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Function && n.name == "pick")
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
