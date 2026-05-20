//! TDD coverage for Vue SFC extraction.

use codegraph_core::{Language, NodeKind};
use codegraph_extract::{extract_source, ExtractInput};

fn extract_vue(path: &str, src: &str) -> codegraph_extract::ExtractResult {
    extract_source(ExtractInput {
        path,
        source: src,
        language: Language::Vue,
    })
    .expect("extract")
}

#[test]
fn extracts_function_from_setup_script() {
    let src = "<template><p>hi</p></template>\n\
               <script setup lang=\"ts\">\n\
               function tally(): number { return 7; }\n\
               </script>\n";
    let r = extract_vue("Counter.vue", src);
    assert!(
        r.nodes
            .iter()
            .any(|n| n.kind == NodeKind::Function && n.name == "tally"),
        "want function 'tally', got {:?}",
        r.nodes
    );
}

#[test]
fn emits_component_node_for_file() {
    let r = extract_vue("MyWidget.vue", "<template><p>x</p></template>\n");
    let comp = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Component)
        .expect("component node");
    assert_eq!(comp.name, "MyWidget");
    assert_eq!(comp.language, Language::Vue);
}

#[test]
fn component_node_has_enrichment_fields() {
    let src = "<!-- The widget that does the thing -->\n\
               <template><p>x</p></template>\n\
               <script>function f() {}</script>\n";
    let r = extract_vue("MyWidget.vue", src);
    let comp = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Component)
        .expect("component node");
    assert!(
        comp.signature
            .as_deref()
            .unwrap_or("")
            .starts_with("<template"),
        "want signature starting with <template, got {:?}",
        comp.signature
    );
    assert_eq!(
        comp.docstring.as_deref(),
        Some("The widget that does the thing")
    );
    assert_eq!(comp.visibility, Some(codegraph_core::Visibility::Public));
}

#[test]
fn handles_empty_template() {
    // No <script>, just template -- still emits component node, doesn't crash.
    let r = extract_vue("Empty.vue", "<template></template>\n");
    assert!(
        r.nodes
            .iter()
            .any(|n| n.kind == NodeKind::Component && n.name == "Empty"),
        "want component 'Empty', got {:?}",
        r.nodes
    );
}
