use codegraph_core::{Language, NodeKind};
use codegraph_extract::{extract_source, ExtractInput};

fn extract_dfm(path: &str, src: &str) -> codegraph_extract::ExtractResult {
    extract_source(ExtractInput {
        path,
        source: src,
        language: Language::Pascal,
    })
    .expect("extract")
}

#[test]
fn dfm_extracts_nested_components_with_qualified_names() {
    let src = "object Form1: TForm1\n  Left = 100\n  Caption = 'Hello'\n  object Panel1: TPanel\n    Caption = 'Top'\n    object Button1: TButton\n      Caption = 'OK'\n      OnClick = Button1Click\n    end\n  end\n  object Edit1: TEdit\n    Text = 'hi'\n  end\nend\n";

    let r = extract_dfm("Forms/Main.dfm", src);
    let components: Vec<_> = r
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Component)
        .collect();

    assert!(
        components.len() >= 4,
        "expected >=4 components, got {}: {:?}",
        components.len(),
        components
            .iter()
            .map(|n| &n.qualified_name)
            .collect::<Vec<_>>()
    );

    // Hierarchy via qualified_name.
    let qnames: Vec<&str> = components
        .iter()
        .map(|n| n.qualified_name.as_str())
        .collect();
    assert!(qnames.contains(&"Form1"), "qnames: {:?}", qnames);
    assert!(qnames.contains(&"Form1.Panel1"), "qnames: {:?}", qnames);
    assert!(
        qnames.contains(&"Form1.Panel1.Button1"),
        "qnames: {:?}",
        qnames
    );
    assert!(qnames.contains(&"Form1.Edit1"), "qnames: {:?}", qnames);

    // Signature carries the type name.
    let btn = components
        .iter()
        .find(|n| n.qualified_name == "Form1.Panel1.Button1")
        .unwrap();
    assert_eq!(btn.signature.as_deref(), Some("TButton"));
    assert_eq!(btn.language, Language::Pascal);
    assert_eq!(btn.name, "Button1");
}

#[test]
fn dfm_with_utf8_bom_still_extracts_components() {
    // Audit v0.3.3 #1: Delphi IDE saves DFMs as UTF-8 *with* BOM. Without
    // BOM-stripping, the first `object Form1: TForm1` line read as
    // `\u{feff}object Form1: TForm1` fails the `starts_with("object ")`
    // check and the entire form hierarchy is silently dropped.
    let src = "\u{feff}object Form1: TForm1\n  Caption = 'Hello'\n  object Button1: TButton\n    Caption = 'OK'\n  end\nend\n";
    let r = extract_dfm("Forms/Bom.dfm", src);
    let qnames: Vec<&str> = r
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Component)
        .map(|n| n.qualified_name.as_str())
        .collect();
    assert!(
        qnames.contains(&"Form1"),
        "BOM should be stripped; qnames: {:?}",
        qnames
    );
    assert!(
        qnames.contains(&"Form1.Button1"),
        "BOM should not break nested components; qnames: {:?}",
        qnames
    );
}

#[test]
fn dfm_skips_multiline_property_blocks() {
    // The `Items = <…>` typed-collection literal contains stray
    // tokens that look like `end` — but they should not unbalance the
    // depth stack, so the trailing `Edit2` lives at the top level.
    let src = "object Form1: TForm1\n  Items = <\n    item\n      Caption = 'A'\n    end\n    item\n      Caption = 'B'\n    end>\n  object Edit2: TEdit\n    Text = 'x'\n  end\nend\n";

    let r = extract_dfm("Forms/Coll.dfm", src);
    let qnames: Vec<&str> = r
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Component)
        .map(|n| n.qualified_name.as_str())
        .collect();

    assert!(qnames.contains(&"Form1"), "qnames: {:?}", qnames);
    assert!(qnames.contains(&"Form1.Edit2"), "qnames: {:?}", qnames);
}
