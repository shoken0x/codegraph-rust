use codegraph_core::{Language, NodeKind};
use codegraph_extract::{extract_source, ExtractInput};

fn extract_rb(src: &str) -> codegraph_extract::ExtractResult {
    extract_source(ExtractInput {
        path: "a.rb",
        source: src,
        language: Language::Ruby,
    })
    .expect("extract")
}

#[test]
fn ruby_extracts_top_level_method_as_function() {
    let r = extract_rb("def greet(name)\n  \"hi \" + name\nend\n");
    let f = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Function && n.name == "greet")
        .expect("function");
    assert_eq!(f.name, "greet");
}

#[test]
fn ruby_extracts_class_and_method() {
    let src = "class Greeter\n  def greet\n    1\n  end\nend\n";
    let r = extract_rb(src);
    assert!(r
        .nodes
        .iter()
        .any(|n| n.kind == NodeKind::Class && n.name == "Greeter"));
    assert!(r
        .nodes
        .iter()
        .any(|n| n.kind == NodeKind::Method && n.name == "greet"));
}

#[test]
fn ruby_extracts_docstring_for_function() {
    let src = "# Greets the user.\n# Returns nothing.\ndef greet(name)\n  name\nend\n";
    let r = extract_rb(src);
    let f = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Function && n.name == "greet")
        .expect("function");
    let doc = f.docstring.as_deref().unwrap_or("");
    assert!(doc.contains("Greets the user."), "doc: {:?}", doc);
    assert!(doc.contains("Returns nothing."), "doc: {:?}", doc);
    assert!(!doc.starts_with('#'), "should strip: {:?}", doc);
}

#[test]
fn ruby_extracts_signature() {
    let src = "def add(a, b)\n  a + b\nend\n";
    let r = extract_rb(src);
    let f = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Function && n.name == "add")
        .expect("function");
    let sig = f.signature.as_deref().unwrap_or("");
    assert!(sig.contains("def add(a, b)"), "sig: {:?}", sig);
    assert!(!sig.contains("a + b"), "no body: {:?}", sig);
}

#[test]
fn ruby_method_without_parens_signature() {
    let src = "def hello\n  1\nend\n";
    let r = extract_rb(src);
    let f = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Function && n.name == "hello")
        .expect("function");
    let sig = f.signature.as_deref().unwrap_or("");
    assert!(sig.contains("def hello"), "sig: {:?}", sig);
    assert!(!sig.contains('1'), "no body: {:?}", sig);
}

#[test]
fn ruby_extracts_module() {
    let src = "module Util\n  def helper\n    1\n  end\nend\n";
    let r = extract_rb(src);
    assert!(r
        .nodes
        .iter()
        .any(|n| n.kind == NodeKind::Module && n.name == "Util"));
    assert!(r
        .nodes
        .iter()
        .any(|n| n.kind == NodeKind::Method && n.name == "helper"));
}
