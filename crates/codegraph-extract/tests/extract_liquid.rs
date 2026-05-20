//! TDD coverage for Liquid template extraction.

use codegraph_core::{Language, NodeKind};
use codegraph_extract::{extract_source, ExtractInput};

fn extract_liquid(path: &str, src: &str) -> codegraph_extract::ExtractResult {
    extract_source(ExtractInput {
        path,
        source: src,
        language: Language::Liquid,
    })
    .expect("extract")
}

#[test]
fn extracts_include_as_import() {
    let src = "<div>{% include \"header\" %}</div>\n";
    let r = extract_liquid("layouts/page.liquid", src);
    let imp = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Import && n.name == "header")
        .unwrap_or_else(|| panic!("want import 'header', got {:?}", r.nodes));
    assert_eq!(imp.language, Language::Liquid);
}

#[test]
fn extracts_render_as_import() {
    let src = "{% render 'product-card' %}\n";
    let r = extract_liquid("templates/product.liquid", src);
    assert!(
        r.nodes
            .iter()
            .any(|n| n.kind == NodeKind::Import && n.name == "product-card"),
        "want import 'product-card', got {:?}",
        r.nodes
    );
}

#[test]
fn component_and_import_carry_enrichment() {
    let src = "{% comment %}Top-level template doc{% endcomment %}\n\
               <div>\n\
               {% comment %}Reusable header{% endcomment %}\n\
               {% include \"header\" %}\n\
               </div>\n";
    let r = extract_liquid("layouts/page.liquid", src);
    let comp = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Component)
        .expect("component node");
    assert_eq!(comp.docstring.as_deref(), Some("Top-level template doc"));
    assert!(comp.signature.is_some(), "component should have signature");
    assert_eq!(comp.visibility, Some(codegraph_core::Visibility::Public));

    let imp = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Import && n.name == "header")
        .expect("import header");
    assert!(
        imp.signature.as_deref().unwrap_or("").contains("include"),
        "import signature should contain literal include tag"
    );
    assert_eq!(imp.docstring.as_deref(), Some("Reusable header"));
}

#[test]
fn emits_component_node() {
    let r = extract_liquid("snippets/footer.liquid", "<footer>© Acme</footer>\n");
    let comp = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Component)
        .expect("component node");
    assert_eq!(comp.name, "footer");
    assert_eq!(comp.language, Language::Liquid);
}
