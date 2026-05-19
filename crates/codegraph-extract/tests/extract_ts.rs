//! TDD coverage for TypeScript extraction.
//!
//! Mirrors the TS-side cases in `codegraph/__tests__/extraction.test.ts`
//! (`TypeScript` section). Each test pins one extraction shape.

use codegraph_core::{Language, NodeKind, Visibility};
use codegraph_extract::{extract_source, ExtractInput};

fn extract_ts(src: &str) -> codegraph_extract::ExtractResult {
    extract_source(ExtractInput {
        path: "src/a.ts",
        source: src,
        language: Language::Typescript,
    })
    .expect("extract")
}

#[test]
fn ts_extracts_top_level_function() {
    let r = extract_ts("function foo() { return 1; }");
    let fns: Vec<_> = r
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Function)
        .collect();
    assert_eq!(fns.len(), 1, "want 1 function, got {:?}", r.nodes);
    assert_eq!(fns[0].name, "foo");
    assert_eq!(fns[0].language, Language::Typescript);
}

#[test]
fn ts_extracts_async_function() {
    let r = extract_ts("async function fetchUser() {}");
    let f = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Function)
        .expect("function");
    assert_eq!(f.name, "fetchUser");
    assert!(f.is_async, "function should be flagged async");
}

#[test]
fn ts_extracts_class_with_method() {
    let src = r#"
        class Greeter {
            greet(name: string) { return name; }
        }
    "#;
    let r = extract_ts(src);
    assert!(
        r.nodes
            .iter()
            .any(|n| n.kind == NodeKind::Class && n.name == "Greeter"),
        "missing class Greeter; nodes: {:?}",
        r.nodes
    );
    assert!(
        r.nodes
            .iter()
            .any(|n| n.kind == NodeKind::Method && n.name == "greet"),
        "missing method greet; nodes: {:?}",
        r.nodes
    );
}

#[test]
fn ts_extracts_interface() {
    let r = extract_ts("interface User { id: number; name: string; }");
    assert!(r
        .nodes
        .iter()
        .any(|n| n.kind == NodeKind::Interface && n.name == "User"));
}

#[test]
fn ts_each_node_has_qualified_name_prefixed_by_file_path() {
    let r = extract_ts("function foo() {}");
    let n = &r.nodes[0];
    assert!(
        n.qualified_name.starts_with("src/a.ts::"),
        "qualified_name not prefixed: {}",
        n.qualified_name
    );
}

#[test]
fn ts_extracts_default_import() {
    let r = extract_ts(r#"import React from "react";"#);
    let imports: Vec<_> = r
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Import)
        .collect();
    assert_eq!(imports.len(), 1, "want 1 import, got {:?}", r.nodes);
    assert_eq!(imports[0].name, "react");
    assert!(imports[0]
        .signature
        .as_deref()
        .unwrap_or("")
        .contains("react"));
}

#[test]
fn ts_extracts_named_imports() {
    let r = extract_ts(r#"import { foo, bar } from "./a";"#);
    let imports: Vec<_> = r
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Import)
        .collect();
    // Convention: one Import node per module path (named imports list shares one path).
    // For named-imports we emit one node per imported name (each with module path as name).
    assert_eq!(imports.len(), 2, "want 2 imports, got {:?}", r.nodes);
    for i in &imports {
        assert_eq!(i.name, "./a");
    }
    // Unique ids/qnames
    let ids: std::collections::HashSet<_> = imports.iter().map(|n| &n.id).collect();
    assert_eq!(ids.len(), 2, "import ids must be unique");
}

#[test]
fn ts_extracts_namespace_import() {
    let r = extract_ts(r#"import * as fs from "fs";"#);
    let imports: Vec<_> = r
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Import)
        .collect();
    assert_eq!(imports.len(), 1);
    assert_eq!(imports[0].name, "fs");
}

#[test]
fn ts_extracts_docstring_for_function() {
    let src = "/**\n * Adds two numbers.\n * @param a first\n */\nfunction add(a: number, b: number): number { return a + b; }\n";
    let r = extract_ts(src);
    let f = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Function && n.name == "add")
        .expect("function");
    let doc = f.docstring.as_deref().unwrap_or("");
    assert!(
        doc.contains("Adds two numbers."),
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
fn ts_extracts_signature() {
    let src = "function add(a: number, b: number): number { return a + b; }\n";
    let r = extract_ts(src);
    let f = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Function && n.name == "add")
        .expect("function");
    let sig = f.signature.as_deref().unwrap_or("");
    assert!(
        sig.contains("add(a: number, b: number)"),
        "signature: {:?}",
        sig
    );
    assert!(
        !sig.contains("return a + b"),
        "signature should not include body: {:?}",
        sig
    );
}

#[test]
fn ts_extracts_single_decorator() {
    let src = "@sealed\nclass Foo { }\n";
    let r = extract_ts(src);
    let c = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Class && n.name == "Foo")
        .expect("class");
    assert!(
        c.decorators.iter().any(|d| d.contains("sealed")),
        "decorators: {:?}",
        c.decorators
    );
}

#[test]
fn ts_extracts_visibility_modifier() {
    let src = "class C {\n  public a() {}\n  private b() {}\n  protected c() {}\n}\n";
    let r = extract_ts(src);
    let a = r.nodes.iter().find(|n| n.name == "a").expect("a");
    let b = r.nodes.iter().find(|n| n.name == "b").expect("b");
    let c = r.nodes.iter().find(|n| n.name == "c").expect("c");
    assert_eq!(a.visibility, Some(Visibility::Public));
    assert_eq!(b.visibility, Some(Visibility::Private));
    assert_eq!(c.visibility, Some(Visibility::Protected));
}

#[test]
fn ts_extracts_type_parameters() {
    let src = "function id<T, U extends string>(x: T): T { return x; }\n";
    let r = extract_ts(src);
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
fn ts_ids_are_stable_for_same_input() {
    let a = extract_ts("function foo() {}");
    let b = extract_ts("function foo() {}");
    let ids_a: Vec<_> = a.nodes.iter().map(|n| n.id.clone()).collect();
    let ids_b: Vec<_> = b.nodes.iter().map(|n| n.id.clone()).collect();
    assert_eq!(ids_a, ids_b, "ids must be deterministic");
}
