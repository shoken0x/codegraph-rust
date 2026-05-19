//! TDD coverage for Svelte SFC extraction.

use codegraph_core::{Language, NodeKind};
use codegraph_extract::{extract_source, ExtractInput};

fn extract_svelte(path: &str, src: &str) -> codegraph_extract::ExtractResult {
    extract_source(ExtractInput {
        path,
        source: src,
        language: Language::Svelte,
    })
    .expect("extract")
}

#[test]
fn extracts_function_from_script_block() {
    let src = "<script>\nfunction greet() { return 1; }\n</script>\n<p>hi</p>\n";
    let r = extract_svelte("MyComp.svelte", src);
    assert!(
        r.nodes
            .iter()
            .any(|n| n.kind == NodeKind::Function && n.name == "greet"),
        "want function 'greet', got {:?}",
        r.nodes
    );
}

#[test]
fn emits_component_node_for_file() {
    let r = extract_svelte("MyButton.svelte", "<p>hello</p>");
    let comp = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Component)
        .expect("component node");
    assert_eq!(comp.name, "MyButton");
    assert_eq!(comp.language, Language::Svelte);
}

#[test]
fn handles_lang_ts_attribute() {
    let src = "<script lang=\"ts\">\nfunction typed(): number { return 1; }\n</script>\n";
    let r = extract_svelte("Typed.svelte", src);
    assert!(
        r.nodes
            .iter()
            .any(|n| n.kind == NodeKind::Function && n.name == "typed"),
        "want function 'typed' in lang=ts script, got {:?}",
        r.nodes
    );
}
