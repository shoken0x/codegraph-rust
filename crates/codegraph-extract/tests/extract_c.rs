use codegraph_core::{Language, NodeKind, Visibility};
use codegraph_extract::{extract_source, ExtractInput};

fn extract_c(src: &str) -> codegraph_extract::ExtractResult {
    extract_source(ExtractInput {
        path: "a.c",
        source: src,
        language: Language::C,
    })
    .expect("extract")
}

#[test]
fn c_extracts_function() {
    let r = extract_c("int add(int a, int b) { return a + b; }\n");
    let f = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Function)
        .expect("function");
    assert_eq!(f.name, "add");
}

#[test]
fn c_extracts_struct() {
    let r = extract_c("struct Point { int x; int y; };\n");
    assert!(r
        .nodes
        .iter()
        .any(|n| n.kind == NodeKind::Struct && n.name == "Point"));
}

#[test]
fn c_extracts_docstring_for_function() {
    let src =
        "/* Adds two ints.\n * Returns the sum. */\nint add(int a, int b) { return a + b; }\n";
    let r = extract_c(src);
    let f = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Function && n.name == "add")
        .expect("function");
    let doc = f.docstring.as_deref().unwrap_or("");
    assert!(doc.contains("Adds two ints."), "doc: {:?}", doc);
    assert!(!doc.contains("/*"), "should strip: {:?}", doc);
}

#[test]
fn c_extracts_signature() {
    let src = "int main(int argc, char **argv) { return 0; }\n";
    let r = extract_c(src);
    let f = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Function && n.name == "main")
        .expect("function");
    let sig = f.signature.as_deref().unwrap_or("");
    assert!(
        sig.contains("int main(int argc, char **argv)"),
        "sig: {:?}",
        sig
    );
    assert!(!sig.contains("return 0"), "no body: {:?}", sig);
}

#[test]
fn c_extracts_static_visibility() {
    let src = "static int helper(void) { return 1; }\nint pub(void) { return 0; }\n";
    let r = extract_c(src);
    let h = r.nodes.iter().find(|n| n.name == "helper").expect("h");
    let p = r.nodes.iter().find(|n| n.name == "pub").expect("p");
    assert_eq!(h.visibility, Some(Visibility::Private));
    assert_eq!(p.visibility, Some(Visibility::Public));
}

#[test]
fn c_extracts_enum() {
    let r = extract_c("enum Color { RED, GREEN, BLUE };\n");
    assert!(r
        .nodes
        .iter()
        .any(|n| n.kind == NodeKind::Enum && n.name == "Color"));
}
