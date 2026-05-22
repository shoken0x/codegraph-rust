use codegraph_core::{Language, NodeKind};
use codegraph_extract::{extract_source, ExtractInput};

fn extract_rb(src: &str) -> codegraph_extract::ExtractResult {
    extract_rb_at("a.rb", src)
}

fn extract_rb_at(path: &str, src: &str) -> codegraph_extract::ExtractResult {
    extract_source(ExtractInput {
        path,
        source: src,
        language: Language::Ruby,
    })
    .expect("extract")
}

#[test]
fn ruby_extracts_top_level_method_as_function() {
    let r = extract_rb("def greet(name)\n  \"hi \" + name\nend\n");
    let f = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Function && n.name == "greet")
        .expect("function");
    assert_eq!(f.name, "greet");
}

#[test]
fn ruby_extracts_class_and_method() {
    let src = "class Greeter\n  def greet\n    1\n  end\nend\n";
    let r = extract_rb(src);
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
fn ruby_extracts_docstring_for_function() {
    let src = "# Greets the user.\n# Returns nothing.\ndef greet(name)\n  name\nend\n";
    let r = extract_rb(src);
    let f = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Function && n.name == "greet")
        .expect("function");
    let doc = f.docstring.as_deref().unwrap_or("");
    assert!(doc.contains("Greets the user."), "doc: {:?}", doc);
    assert!(doc.contains("Returns nothing."), "doc: {:?}", doc);
    assert!(!doc.starts_with('#'), "should strip: {:?}", doc);
}

#[test]
fn ruby_extracts_signature() {
    let src = "def add(a, b)\n  a + b\nend\n";
    let r = extract_rb(src);
    let f = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Function && n.name == "add")
        .expect("function");
    let sig = f.signature.as_deref().unwrap_or("");
    assert!(sig.contains("def add(a, b)"), "sig: {:?}", sig);
    assert!(!sig.contains("a + b"), "no body: {:?}", sig);
}

#[test]
fn ruby_method_without_parens_signature() {
    let src = "def hello\n  1\nend\n";
    let r = extract_rb(src);
    let f = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Function && n.name == "hello")
        .expect("function");
    let sig = f.signature.as_deref().unwrap_or("");
    assert!(sig.contains("def hello"), "sig: {:?}", sig);
    assert!(!sig.contains('1'), "no body: {:?}", sig);
}

#[test]
fn ruby_extracts_module() {
    let src = "module Util\n  def helper\n    1\n  end\nend\n";
    let r = extract_rb(src);
    assert!(r
        .nodes
        .iter()
        .any(|n| n.kind == NodeKind::Module && n.name == "Util"));
    assert!(r
        .nodes
        .iter()
        .any(|n| n.kind == NodeKind::Method && n.name == "helper"));
}

/// Pure DSL / configuration files (Rails' `config/routes.rb`,
/// initializers, Gemfile, Rakefile) have no class/module/method
/// definitions. The extractor used to return zero nodes for them,
/// which made the file invisible to search and prevented framework
/// detectors (Rails) from triggering. Emit a synthetic file-level
/// Module node so the file is queryable.
#[test]
fn ruby_emits_file_module_when_no_top_level_definitions() {
    let src = "Rails.application.routes.draw do\n  \
                 resources :users\n  \
                 get '/health' => 'health#show'\n\
               end\n";
    let r = extract_rb_at("config/routes.rb", src);
    let m = r
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Module)
        .expect("synthetic file-level module");
    assert_eq!(m.name, "routes");
    assert_eq!(m.file_path, "config/routes.rb");
    assert_eq!(m.qualified_name, "config/routes.rb::routes");
}

#[test]
fn ruby_does_not_emit_synthetic_module_when_real_nodes_exist() {
    // A normal Ruby file with a class should NOT get an extra
    // synthetic file-level module on top — the heuristic only
    // fires when the walk produced zero nodes.
    let r = extract_rb("class Foo\n  def bar; end\nend\n");
    assert_eq!(
        r.nodes
            .iter()
            .filter(|n| n.kind == NodeKind::Module)
            .count(),
        0,
        "no synthetic module expected when a class is present"
    );
}

#[test]
fn ruby_emits_extra_callsite_for_constant_receiver() {
    // ActiveRecord-style `ClassName.method(...)` should emit a call
    // site for the receiver class as well as for the method. This is
    // what lets `codegraph_callers("ReservationRequest")` surface
    // every method that touches it, even though ActiveRecord's
    // `find_by` / `where` / `create!` are metaprogrammed and not
    // independently extractable.
    let src = "def lookup\n  ReservationRequest.find_by(id: 1)\nend\n";
    let r = extract_rb(src);
    let method_call = r.call_sites.iter().any(|c| c.name == "find_by");
    let receiver_call = r.call_sites.iter().any(|c| c.name == "ReservationRequest");
    assert!(
        method_call,
        "expected `find_by` call site, got {:?}",
        r.call_sites
    );
    assert!(
        receiver_call,
        "expected `ReservationRequest` receiver call site, got {:?}",
        r.call_sites
    );
}

#[test]
fn ruby_lowercase_receiver_does_not_emit_extra_callsite() {
    // Local variable receiver (e.g. `user.save`) — must NOT emit a
    // synthetic class-reference call site. Only Capital-letter
    // constants (Ruby's class / module naming convention) qualify.
    let src = "def lookup\n  user.save\nend\n";
    let r = extract_rb(src);
    assert!(r.call_sites.iter().any(|c| c.name == "save"));
    assert!(
        !r.call_sites.iter().any(|c| c.name == "user"),
        "lowercase receiver should not emit synthetic call site"
    );
}
