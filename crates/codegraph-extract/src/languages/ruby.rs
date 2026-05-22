//! Ruby extractor.

use crate::{node_id, CallSite, ExtractError, ExtractInput, ExtractResult, Result};
use codegraph_core::{Node, NodeKind};
use tree_sitter::{Node as TsNode, Parser};

pub fn extract(input: &ExtractInput<'_>) -> Result<ExtractResult> {
    let mut parser = Parser::new();
    parser
        .set_language(&tree_sitter_ruby::language())
        .map_err(|e| ExtractError::ParserInit(e.to_string()))?;
    let tree = parser
        .parse(input.source, None)
        .ok_or_else(|| ExtractError::ParseFailed {
            path: input.path.to_string(),
        })?;
    let mut nodes = Vec::new();
    let mut call_sites = Vec::new();
    let bytes = input.source.as_bytes();
    let root = tree.root_node();
    walk(root, bytes, input, None, None, &mut nodes, &mut call_sites);

    // Pure DSL / top-level files (Rails' `config/routes.rb`, initializers,
    // Gemfile, Rakefile) contain no class/module/method definitions, so
    // the walk above emits zero nodes — leaving the file invisible to
    // search, framework detectors, and the `files` listing. Synthesize a
    // file-level Module node so the file is queryable and resolvers can
    // anchor edges (e.g. Rails route edges) on it.
    if nodes.is_empty() {
        nodes.push(file_module_node(input, root));
    }

    Ok(ExtractResult {
        nodes,
        call_sites,
        ..Default::default()
    })
}

/// Build a synthetic file-level `Module` node for a Ruby file with no
/// other extractable symbols. The node's `name` is the file's basename
/// without extension, and its qualified name is `<path>::<basename>` so
/// it doesn't collide with real Module nodes that happen to share the
/// basename.
fn file_module_node(input: &ExtractInput<'_>, root: TsNode<'_>) -> Node {
    let basename = std::path::Path::new(input.path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("ruby_file")
        .to_string();
    let qname = format!("{}::{}", input.path, basename);
    let id = node_id(input.path, &qname);
    let end = root.end_position();
    Node::new(
        id,
        NodeKind::Module,
        basename,
        qname,
        input.path.to_string(),
        input.language,
        1,
        (end.row as u32) + 1,
        0,
        0,
        0,
    )
}

fn walk(
    node: TsNode,
    src: &[u8],
    input: &ExtractInput<'_>,
    parent: Option<&str>,
    enclosing_id: Option<&str>,
    out: &mut Vec<Node>,
    calls: &mut Vec<CallSite>,
) {
    // Ruby method invocation: `call` (with method field) or `identifier`
    // that's a top-level call expression. We focus on `call` for now.
    if let Some(enc) = enclosing_id {
        if node.kind() == "call" {
            if let Some(method_node) = node.child_by_field_name("method") {
                if let Ok(s) = std::str::from_utf8(&src[method_node.byte_range()]) {
                    let start = node.start_position();
                    calls.push(CallSite {
                        enclosing_id: enc.to_string(),
                        name: s.to_string(),
                        file_path: input.path.to_string(),
                        start_line: (start.row as u32) + 1,
                        start_column: start.column as u32,
                    });
                }
            }
            // ActiveRecord / class-method idiom: when the receiver is a
            // constant (capital-letter identifier — Ruby's class /
            // module naming convention), emit an additional call site
            // for the *receiver* itself. The resolver matches it to a
            // Class / Module node by name, so `ReservationRequest.find_by`
            // shows the enclosing method as a caller of the
            // `ReservationRequest` class. Without this, every Rails
            // model's `codegraph_callers` returns "no callers" because
            // ActiveRecord's `find_by` / `where` / `create!` are
            // metaprogrammed and aren't extractable as targets.
            if let Some(recv) = node.child_by_field_name("receiver") {
                if recv.kind() == "constant" {
                    if let Ok(s) = std::str::from_utf8(&src[recv.byte_range()]) {
                        if s.chars().next().is_some_and(|c| c.is_ascii_uppercase()) {
                            let start = recv.start_position();
                            calls.push(CallSite {
                                enclosing_id: enc.to_string(),
                                name: s.to_string(),
                                file_path: input.path.to_string(),
                                start_line: (start.row as u32) + 1,
                                start_column: start.column as u32,
                            });
                        }
                    }
                }
            }
        }
    }

    let kind = match node.kind() {
        "method" => {
            if parent.is_some() {
                Some(NodeKind::Method)
            } else {
                Some(NodeKind::Function)
            }
        }
        "singleton_method" => Some(NodeKind::Method),
        "class" => Some(NodeKind::Class),
        "module" => Some(NodeKind::Module),
        _ => None,
    };

    let mut next_enclosing: Option<String> = enclosing_id.map(|s| s.to_string());
    let this_short = if let Some(k) = kind {
        if let Some(name) = name_of(node, src) {
            let short = match parent {
                Some(p) => format!("{}::{}", p, name),
                None => name.to_string(),
            };
            let qname = format!("{}::{}", input.path, short);
            let id = node_id(input.path, &qname);
            let start = node.start_position();
            let end = node.end_position();
            let mut n = Node::new(
                id.clone(),
                k,
                name.to_string(),
                qname,
                input.path.to_string(),
                input.language,
                (start.row as u32) + 1,
                (end.row as u32) + 1,
                start.column as u32,
                end.column as u32,
                0,
            );
            if node.kind() == "singleton_method" {
                n.is_static = true;
            }
            if matches!(k, NodeKind::Function | NodeKind::Method) {
                n.docstring = rb_docstring(node, src);
                n.signature = rb_signature(node, src);
            }
            out.push(n);
            if matches!(k, NodeKind::Function | NodeKind::Method) {
                next_enclosing = Some(id.clone());
            }
            Some(short)
        } else {
            None
        }
    } else {
        parent.map(|s| s.to_string())
    };

    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        walk(
            child,
            src,
            input,
            this_short.as_deref(),
            next_enclosing.as_deref(),
            out,
            calls,
        );
    }
}

fn name_of<'a>(node: TsNode, src: &'a [u8]) -> Option<&'a str> {
    node.child_by_field_name("name")
        .and_then(|n| std::str::from_utf8(&src[n.byte_range()]).ok())
}

fn safe_slice(src: &[u8], range: std::ops::Range<usize>) -> &str {
    std::str::from_utf8(src.get(range).unwrap_or(&[])).unwrap_or("")
}

fn rb_docstring(node: TsNode, src: &[u8]) -> Option<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut cur = node.prev_sibling();
    while let Some(sib) = cur {
        if sib.kind() == "comment" {
            let raw = safe_slice(src, sib.byte_range()).trim_end();
            if let Some(rest) = raw.strip_prefix('#') {
                lines.push(rest.strip_prefix(' ').unwrap_or(rest).to_string());
                cur = sib.prev_sibling();
                continue;
            }
            break;
        } else {
            break;
        }
    }
    if lines.is_empty() {
        None
    } else {
        lines.reverse();
        Some(lines.join("\n"))
    }
}

/// Signature is from `def` through the parameter list (or method name if no params).
fn rb_signature(node: TsNode, src: &[u8]) -> Option<String> {
    let start = node.start_byte();
    // Prefer end of `parameters` field; otherwise end of `name`.
    let end = node
        .child_by_field_name("parameters")
        .map(|p| p.end_byte())
        .or_else(|| node.child_by_field_name("name").map(|n| n.end_byte()))
        .unwrap_or_else(|| node.end_byte());
    let raw = safe_slice(src, start..end);
    Some(raw.trim().to_string())
}
