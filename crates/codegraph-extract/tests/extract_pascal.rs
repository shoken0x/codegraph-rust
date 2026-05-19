use codegraph_core::{Language, NodeKind, Visibility};
use codegraph_extract::{extract_source, ExtractInput};

fn extract_pas(src: &str) -> codegraph_extract::ExtractResult {
    extract_source(ExtractInput {
        path: "A.pas",
        source: src,
        language: Language::Pascal,
    })
    .expect("extract")
}

#[test]
fn pascal_extracts_function() {
    let src = "function Add(x, y: Integer): Integer;\nbegin\n  Result := x + y;\nend;\n";
    let r = extract_pas(src);
    assert!(
        r.nodes
            .iter()
            .any(|n| n.kind == NodeKind::Function && n.name == "Add"),
        "got: {:?}",
        r.nodes
            .iter()
            .map(|n| (&n.name, n.kind))
            .collect::<Vec<_>>()
    );
}

#[test]
fn pascal_extracts_docstring_for_function() {
    let src = "{ Adds two integers. }\nfunction Add(x, y: Integer): Integer;\nbegin\n  Result := x + y;\nend;\n";
    let r = extract_pas(src);
    let f = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Function && n.name == "Add")
        .expect("function");
    let doc = f.docstring.as_deref().unwrap_or("");
    assert!(doc.contains("Adds two integers."), "doc: {:?}", doc);
    assert!(!doc.contains('{'), "should be stripped: {:?}", doc);
}

#[test]
fn pascal_extracts_signature() {
    let src = "function Add(x, y: Integer): Integer;\nbegin\n  Result := x + y;\nend;\n";
    let r = extract_pas(src);
    let f = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Function && n.name == "Add")
        .expect("function");
    let sig = f.signature.as_deref().unwrap_or("");
    assert!(
        sig.contains("function Add(x, y: Integer): Integer"),
        "sig: {:?}",
        sig
    );
    assert!(!sig.contains("begin"), "sig should exclude body: {:?}", sig);
}

#[test]
fn pascal_extracts_visibility() {
    let src = r#"unit U;
interface
type
  TFoo = class
  private
    procedure Hidden;
  public
    procedure Open;
  protected
    procedure Sub;
  end;
implementation
end.
"#;
    let r = extract_pas(src);
    let hidden = r.nodes.iter().find(|n| n.name == "Hidden").expect("Hidden");
    let open = r.nodes.iter().find(|n| n.name == "Open").expect("Open");
    let sub = r.nodes.iter().find(|n| n.name == "Sub").expect("Sub");
    assert_eq!(hidden.visibility, Some(Visibility::Private));
    assert_eq!(open.visibility, Some(Visibility::Public));
    assert_eq!(sub.visibility, Some(Visibility::Protected));
}

#[test]
fn pascal_extracts_type_parameters() {
    let src = "function Min<T>(a, b: T): T;\nbegin\n  Result := a;\nend;\n";
    let r = extract_pas(src);
    let f = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Function && n.name == "Min")
        .expect("function");
    assert!(
        f.type_parameters.iter().any(|p| p == "T"),
        "tps: {:?}",
        f.type_parameters
    );
}
