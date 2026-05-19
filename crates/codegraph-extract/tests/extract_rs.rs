use codegraph_core::{Language, NodeKind, Visibility};
use codegraph_extract::{extract_source, ExtractInput};

fn extract_rs(src: &str) -> codegraph_extract::ExtractResult {
    extract_source(ExtractInput {
        path: "a.rs",
        source: src,
        language: Language::Rust,
    })
    .expect("extract")
}

#[test]
fn rs_extracts_function_struct_enum_trait() {
    let src = "
fn foo() {}
struct S { x: i32 }
enum E { A, B }
trait T { fn m(&self); }
";
    let r = extract_rs(src);
    assert!(r
        .nodes
        .iter()
        .any(|n| n.kind == NodeKind::Function && n.name == "foo"));
    assert!(r
        .nodes
        .iter()
        .any(|n| n.kind == NodeKind::Struct && n.name == "S"));
    assert!(r
        .nodes
        .iter()
        .any(|n| n.kind == NodeKind::Enum && n.name == "E"));
    assert!(r
        .nodes
        .iter()
        .any(|n| n.kind == NodeKind::Trait && n.name == "T"));
}

#[test]
fn rs_extracts_impl_method() {
    let src = "
struct S;
impl S {
    fn hello(&self) {}
}
";
    let r = extract_rs(src);
    assert!(r
        .nodes
        .iter()
        .any(|n| n.kind == NodeKind::Method && n.name == "hello"));
}

#[test]
fn rs_extracts_simple_use() {
    let r = extract_rs("use std::collections::HashMap;\n");
    let imports: Vec<_> = r
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Import)
        .collect();
    assert_eq!(imports.len(), 1, "want 1 import, got {:?}", r.nodes);
    assert_eq!(imports[0].name, "HashMap");
    assert!(imports[0]
        .signature
        .as_deref()
        .unwrap_or("")
        .contains("HashMap"));
}

#[test]
fn rs_extracts_use_group() {
    let r = extract_rs("use std::{io, fs};\n");
    let imports: Vec<_> = r
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Import)
        .collect();
    assert_eq!(imports.len(), 2, "want 2 imports, got {:?}", r.nodes);
    let names: std::collections::HashSet<_> = imports.iter().map(|n| n.name.as_str()).collect();
    assert!(names.contains("io"));
    assert!(names.contains("fs"));
}

#[test]
fn rs_extracts_renamed_use() {
    let r = extract_rs("use foo::bar as baz;\n");
    let imports: Vec<_> = r
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Import)
        .collect();
    assert_eq!(imports.len(), 1);
    assert_eq!(imports[0].name, "baz");
}

#[test]
fn rs_extracts_docstring_for_function() {
    let src =
        "/// Adds two numbers.\n/// Returns the sum.\nfn add(a: u32, b: u32) -> u32 { a + b }\n";
    let r = extract_rs(src);
    let f = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Function && n.name == "add")
        .expect("function");
    let doc = f.docstring.as_deref().unwrap_or("");
    assert!(doc.contains("Adds two numbers."), "doc: {:?}", doc);
    assert!(doc.contains("Returns the sum."), "doc: {:?}", doc);
    assert!(!doc.contains("///"), "should be stripped: {:?}", doc);
}

#[test]
fn rs_extracts_signature() {
    let src = "pub fn add(a: u32, b: u32) -> u32 { a + b }\n";
    let r = extract_rs(src);
    let f = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Function && n.name == "add")
        .expect("function");
    let sig = f.signature.as_deref().unwrap_or("");
    assert!(
        sig.contains("pub fn add(a: u32, b: u32) -> u32"),
        "sig: {:?}",
        sig
    );
    assert!(!sig.contains("a + b"), "no body in sig: {:?}", sig);
}

#[test]
fn rs_extracts_single_decorator() {
    let src = "#[inline]\nfn foo() {}\n";
    let r = extract_rs(src);
    let f = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Function && n.name == "foo")
        .expect("function");
    assert!(
        f.decorators.iter().any(|d| d.contains("inline")),
        "decorators: {:?}",
        f.decorators
    );
}

#[test]
fn rs_extracts_visibility_modifier() {
    let src = "pub fn a() {}\npub(crate) fn b() {}\nfn c() {}\n";
    let r = extract_rs(src);
    let a = r.nodes.iter().find(|n| n.name == "a").expect("a");
    let b = r.nodes.iter().find(|n| n.name == "b").expect("b");
    let c = r.nodes.iter().find(|n| n.name == "c").expect("c");
    assert_eq!(a.visibility, Some(Visibility::Public));
    assert_eq!(b.visibility, Some(Visibility::Internal));
    assert_eq!(c.visibility, Some(Visibility::Private));
}

#[test]
fn rs_extracts_type_parameters() {
    let src = "fn id<T, U: Clone>(x: T) -> T { x }\n";
    let r = extract_rs(src);
    let f = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Function && n.name == "id")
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

#[test]
fn rs_detects_async_function() {
    let src = "async fn fetch() {}\n";
    let r = extract_rs(src);
    let f = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Function && n.name == "fetch")
        .unwrap();
    assert!(f.is_async);
}
