use codegraph_core::{Language, NodeKind, Visibility};
use codegraph_extract::{extract_source, ExtractInput};

fn extract_php_src(src: &str) -> codegraph_extract::ExtractResult {
    extract_source(ExtractInput {
        path: "a.php",
        source: src,
        language: Language::Php,
    })
    .expect("extract")
}

#[test]
fn php_extracts_function() {
    let src = "<?php\nfunction greet($name) { return \"hi \" . $name; }\n";
    let r = extract_php_src(src);
    let f = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Function && n.name == "greet")
        .expect("function");
    assert_eq!(f.name, "greet");
}

#[test]
fn php_extracts_class_and_method() {
    let src = "<?php\nclass Greeter { public function greet() { return 1; } }\n";
    let r = extract_php_src(src);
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
fn php_extracts_interface() {
    let src = "<?php\ninterface Logger { public function log($msg); }\n";
    let r = extract_php_src(src);
    assert!(r
        .nodes
        .iter()
        .any(|n| n.kind == NodeKind::Interface && n.name == "Logger"));
}

#[test]
fn php_extracts_docstring_for_function() {
    let src =
        "<?php\nclass C {\n  /**\n   * Does something.\n   */\n  public function foo() {}\n}\n";
    let r = extract_php_src(src);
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
fn php_extracts_signature() {
    let src = "<?php\nclass C {\n  public static function foo(int $x): bool { return true; }\n}\n";
    let r = extract_php_src(src);
    let m = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Method && n.name == "foo")
        .expect("method");
    let sig = m.signature.as_deref().unwrap_or("");
    assert!(
        sig.contains("public static function foo(int $x): bool"),
        "sig: {:?}",
        sig
    );
    assert!(
        !sig.contains('{'),
        "sig should not include body brace: {:?}",
        sig
    );
}

#[test]
fn php_extracts_single_decorator() {
    let src = "<?php\nclass C {\n  #[Route(\"/x\")]\n  public function handle() {}\n}\n";
    let r = extract_php_src(src);
    let m = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Method && n.name == "handle")
        .expect("method");
    assert!(
        m.decorators.iter().any(|d| d.contains("Route")),
        "decorators: {:?}",
        m.decorators
    );
}

#[test]
fn php_extracts_visibility() {
    let src = "<?php\nclass C {\n  public function a() {}\n  private function b() {}\n  protected function c() {}\n}\n";
    let r = extract_php_src(src);
    let a = r.nodes.iter().find(|n| n.name == "a").expect("a");
    let b = r.nodes.iter().find(|n| n.name == "b").expect("b");
    let c = r.nodes.iter().find(|n| n.name == "c").expect("c");
    assert_eq!(a.visibility, Some(Visibility::Public));
    assert_eq!(b.visibility, Some(Visibility::Private));
    assert_eq!(c.visibility, Some(Visibility::Protected));
}
