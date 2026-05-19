//! TDD coverage for JSX extraction.
//!
//! `Language::Jsx` routes through the TS extractor (TS grammar parses JSX-less
//! JS fine; JSX expressions parsed via the TS grammar will still surface
//! function/class declarations). These tests pin enrichment shapes.

use codegraph_core::{Language, NodeKind};
use codegraph_extract::{extract_source, ExtractInput};

fn extract_jsx(src: &str) -> codegraph_extract::ExtractResult {
    extract_source(ExtractInput {
        path: "src/a.jsx",
        source: src,
        language: Language::Jsx,
    })
    .expect("extract")
}

#[test]
fn jsx_extracts_function() {
    let r = extract_jsx("function foo() { return 1; }");
    let fns: Vec<_> = r
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Function)
        .collect();
    assert_eq!(fns.len(), 1, "want 1 function, got {:?}", r.nodes);
    assert_eq!(fns[0].name, "foo");
    assert_eq!(fns[0].language, Language::Jsx);
}

#[test]
fn jsx_extracts_class_with_method() {
    let src = r#"
        class Widget {
            render() { return null; }
        }
    "#;
    let r = extract_jsx(src);
    assert!(
        r.nodes
            .iter()
            .any(|n| n.kind == NodeKind::Class && n.name == "Widget"),
        "missing class Widget; nodes: {:?}",
        r.nodes
    );
    assert!(
        r.nodes
            .iter()
            .any(|n| n.kind == NodeKind::Method && n.name == "render"),
        "missing method render; nodes: {:?}",
        r.nodes
    );
}

#[test]
fn jsx_extracts_jsdoc_as_docstring() {
    let src = "/**\n * Greets the user.\n */\nfunction greet(name) { return name; }\n";
    let r = extract_jsx(src);
    let f = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Function && n.name == "greet")
        .expect("function");
    let doc = f.docstring.as_deref().unwrap_or("");
    assert!(
        doc.contains("Greets the user."),
        "docstring missing summary: {:?}",
        f.docstring
    );
    assert!(
        !doc.contains("/**"),
        "docstring should be stripped: {:?}",
        doc
    );
}

#[test]
fn jsx_extracts_signature() {
    let src = "function add(a, b) { return a + b; }\n";
    let r = extract_jsx(src);
    let f = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Function && n.name == "add")
        .expect("function");
    let sig = f.signature.as_deref().unwrap_or("");
    assert!(sig.contains("add(a, b)"), "signature: {:?}", sig);
    assert!(
        !sig.contains("return a + b"),
        "signature should not include body: {:?}",
        sig
    );
}

#[test]
fn jsx_extracts_react_component_as_function() {
    // A React component is just a function returning JSX. The TS grammar
    // doesn't natively parse JSX, but the function declaration itself should
    // still be extracted as a Function node even if the body is opaque to the
    // parser. We use a JSX-ish return wrapped in parens.
    let src = r#"
        function MyButton(props) {
            return (
                <button onClick={props.onClick}>{props.label}</button>
            );
        }
    "#;
    let r = extract_jsx(src);
    let f = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Function && n.name == "MyButton");
    assert!(
        f.is_some(),
        "missing function MyButton; nodes: {:?}",
        r.nodes
    );
}
