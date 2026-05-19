use codegraph_core::{Language, NodeKind, Visibility};
use codegraph_extract::{extract_source, ExtractInput};

fn extract_go(src: &str) -> codegraph_extract::ExtractResult {
    extract_source(ExtractInput {
        path: "a.go",
        source: src,
        language: Language::Go,
    })
    .expect("extract")
}

#[test]
fn go_extracts_function_and_struct() {
    let src = "package p\nfunc Foo() {}\ntype S struct { X int }\n";
    let r = extract_go(src);
    assert!(r
        .nodes
        .iter()
        .any(|n| n.kind == NodeKind::Function && n.name == "Foo"));
    assert!(r
        .nodes
        .iter()
        .any(|n| n.kind == NodeKind::Struct && n.name == "S"));
}

#[test]
fn go_extracts_method_with_receiver() {
    let src = "package p\ntype S struct{}\nfunc (s *S) Greet() {}\n";
    let r = extract_go(src);
    assert!(r
        .nodes
        .iter()
        .any(|n| n.kind == NodeKind::Method && n.name == "Greet"));
}

#[test]
fn go_extracts_single_import() {
    let src = "package p\nimport \"fmt\"\n";
    let r = extract_go(src);
    let imports: Vec<_> = r
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Import)
        .collect();
    assert_eq!(imports.len(), 1, "want 1 import, got {:?}", r.nodes);
    assert_eq!(imports[0].name, "fmt");
}

#[test]
fn go_extracts_grouped_import() {
    let src = "package p\nimport (\n\t\"fmt\"\n\t\"os\"\n)\n";
    let r = extract_go(src);
    let imports: Vec<_> = r
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Import)
        .collect();
    assert_eq!(imports.len(), 2, "want 2 imports, got {:?}", r.nodes);
    let names: std::collections::HashSet<_> = imports.iter().map(|n| n.name.as_str()).collect();
    assert!(names.contains("fmt"));
    assert!(names.contains("os"));
}

#[test]
fn go_extracts_aliased_import() {
    let src = "package p\nimport f \"fmt\"\n";
    let r = extract_go(src);
    let imports: Vec<_> = r
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Import)
        .collect();
    assert_eq!(imports.len(), 1, "want 1 import, got {:?}", r.nodes);
    assert_eq!(imports[0].name, "fmt");
    assert!(imports[0].signature.as_deref().unwrap_or("").contains("f"));
}

#[test]
fn go_extracts_docstring_for_function() {
    let src = "package p\n// Foo does something.\n// More detail.\nfunc Foo() {}\n";
    let r = extract_go(src);
    let f = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Function && n.name == "Foo")
        .expect("function");
    let doc = f.docstring.as_deref().unwrap_or("");
    assert!(doc.contains("Foo does something."), "doc: {:?}", doc);
    assert!(doc.contains("More detail."), "doc: {:?}", doc);
    assert!(!doc.contains("//"), "should strip slashes: {:?}", doc);
}

#[test]
fn go_extracts_signature() {
    let src = "package p\nfunc Add(a int, b int) (int, error) { return a+b, nil }\n";
    let r = extract_go(src);
    let f = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Function && n.name == "Add")
        .expect("function");
    let sig = f.signature.as_deref().unwrap_or("");
    assert!(
        sig.contains("func Add(a int, b int) (int, error)"),
        "sig: {:?}",
        sig
    );
    assert!(!sig.contains("return a+b"), "no body in sig: {:?}", sig);
}

#[test]
fn go_extracts_visibility_by_case() {
    let src = "package p\nfunc Exported() {}\nfunc unexported() {}\n";
    let r = extract_go(src);
    let a = r.nodes.iter().find(|n| n.name == "Exported").expect("a");
    let b = r.nodes.iter().find(|n| n.name == "unexported").expect("b");
    assert_eq!(a.visibility, Some(Visibility::Public));
    assert_eq!(b.visibility, Some(Visibility::Private));
}

#[test]
fn go_extracts_type_parameters() {
    let src = "package p\nfunc Id[T any, U comparable](x T) T { return x }\n";
    let r = extract_go(src);
    let f = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Function && n.name == "Id")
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
fn go_extracts_interface() {
    let src = "package p\ntype I interface { Do() }\n";
    let r = extract_go(src);
    assert!(r
        .nodes
        .iter()
        .any(|n| n.kind == NodeKind::Interface && n.name == "I"));
}
