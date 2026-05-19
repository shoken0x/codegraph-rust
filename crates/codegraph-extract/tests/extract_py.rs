use codegraph_core::{Language, NodeKind, Visibility};
use codegraph_extract::{extract_source, ExtractInput};

fn extract_py(src: &str) -> codegraph_extract::ExtractResult {
    extract_source(ExtractInput {
        path: "a.py",
        source: src,
        language: Language::Python,
    })
    .expect("extract")
}

#[test]
fn py_extracts_module_function() {
    let r = extract_py("def foo():\n    return 1\n");
    let f = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Function)
        .expect("function");
    assert_eq!(f.name, "foo");
}

#[test]
fn py_extracts_class_and_method() {
    let r = extract_py("class Greeter:\n    def greet(self):\n        return 1\n");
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
fn py_extracts_import_module() {
    let r = extract_py("import os\n");
    let imports: Vec<_> = r
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Import)
        .collect();
    assert_eq!(imports.len(), 1, "want 1 import, got {:?}", r.nodes);
    assert_eq!(imports[0].name, "os");
}

#[test]
fn py_extracts_from_import() {
    let r = extract_py("from typing import List, Dict\n");
    let imports: Vec<_> = r
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Import)
        .collect();
    assert_eq!(imports.len(), 2, "want 2 imports, got {:?}", r.nodes);
    let names: std::collections::HashSet<_> = imports.iter().map(|n| n.name.as_str()).collect();
    assert!(names.contains("List"));
    assert!(names.contains("Dict"));
    for i in &imports {
        assert!(i
            .signature
            .as_deref()
            .unwrap_or("")
            .contains("from typing import"));
    }
}

#[test]
fn py_extracts_relative_import() {
    let r = extract_py("from .utils import helper\n");
    let imports: Vec<_> = r
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Import)
        .collect();
    assert_eq!(imports.len(), 1, "want 1 import, got {:?}", r.nodes);
    assert_eq!(imports[0].name, "helper");
}

#[test]
fn py_extracts_docstring_for_function() {
    let src = "def foo():\n    \"\"\"Adds things.\"\"\"\n    return 1\n";
    let r = extract_py(src);
    let f = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Function && n.name == "foo")
        .expect("function");
    assert_eq!(f.docstring.as_deref(), Some("Adds things."));
}

#[test]
fn py_extracts_signature() {
    let src = "def add(x: int, y: str = \"z\") -> bool:\n    return True\n";
    let r = extract_py(src);
    let f = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Function && n.name == "add")
        .expect("function");
    let sig = f.signature.as_deref().unwrap_or("");
    assert!(
        sig.contains("def add(x: int, y: str = \"z\") -> bool"),
        "sig: {:?}",
        sig
    );
    assert!(
        !sig.contains("return True"),
        "sig should not have body: {:?}",
        sig
    );
}

#[test]
fn py_extracts_single_decorator() {
    let src = "@staticmethod\ndef foo():\n    return 1\n";
    let r = extract_py(src);
    let f = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Function && n.name == "foo")
        .expect("function");
    assert!(
        f.decorators.iter().any(|d| d.contains("staticmethod")),
        "decorators: {:?}",
        f.decorators
    );
}

#[test]
fn py_extracts_visibility_modifier() {
    let src = "def _private():\n    return 1\ndef public_one():\n    return 1\n";
    let r = extract_py(src);
    let p = r.nodes.iter().find(|n| n.name == "_private").expect("priv");
    let q = r
        .nodes
        .iter()
        .find(|n| n.name == "public_one")
        .expect("pub");
    assert_eq!(p.visibility, Some(Visibility::Private));
    assert!(q.visibility.is_none(), "public name has no visibility");
}

#[test]
fn py_detects_async_function() {
    let r = extract_py("async def fetch():\n    return 1\n");
    let f = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Function)
        .unwrap();
    assert!(f.is_async);
}
