//! Dart extractor.
//!
//! Note: the grammar exposes `class_declaration` rather than the
//! `class_definition` name used in some references; we accept both for
//! safety. `function_signature` covers functions and `method_signature`
//! covers methods inside classes.

use crate::{node_id, CallSite, ExtractError, ExtractInput, ExtractResult, Result};
use codegraph_core::{Node, NodeKind, Visibility};
use tree_sitter::{Node as TsNode, Parser};

pub fn extract(input: &ExtractInput<'_>) -> Result<ExtractResult> {
    let mut parser = Parser::new();
    let lang: tree_sitter::Language = tree_sitter_dart::LANGUAGE.into();
    parser
        .set_language(&lang)
        .map_err(|e| ExtractError::ParserInit(e.to_string()))?;
    let tree = parser
        .parse(input.source, None)
        .ok_or_else(|| ExtractError::ParseFailed {
            path: input.path.to_string(),
        })?;
    let mut nodes = Vec::new();
    let mut call_sites = Vec::new();
    let bytes = input.source.as_bytes();
    walk(
        tree.root_node(),
        bytes,
        input,
        None,
        false,
        None,
        &mut nodes,
        &mut call_sites,
    );
    Ok(ExtractResult {
        nodes,
        call_sites,
        ..Default::default()
    })
}

#[allow(clippy::too_many_arguments)]
fn walk(
    node: TsNode,
    src: &[u8],
    input: &ExtractInput<'_>,
    parent: Option<&str>,
    in_class: bool,
    enclosing_id: Option<&str>,
    out: &mut Vec<Node>,
    calls: &mut Vec<CallSite>,
) {
    if let Some(enc) = enclosing_id {
        // tree-sitter-dart names invocations variously; try multiple shapes.
        if matches!(
            node.kind(),
            "invocation_expression" | "method_invocation" | "function_expression_invocation"
        ) {
            if let Some(name) = dart_callee_name(node, src) {
                let start = node.start_position();
                calls.push(CallSite {
                    enclosing_id: enc.to_string(),
                    name,
                    file_path: input.path.to_string(),
                    start_line: (start.row as u32) + 1,
                    start_column: start.column as u32,
                });
            }
        }
    }

    let kind = match node.kind() {
        "class_definition" | "class_declaration" => Some(NodeKind::Class),
        "method_signature" => Some(NodeKind::Method),
        "function_signature" => {
            if in_class {
                Some(NodeKind::Method)
            } else {
                Some(NodeKind::Function)
            }
        }
        _ => None,
    };

    let mut next_in_class = in_class;
    let mut next_enclosing: Option<String> = enclosing_id.map(|s| s.to_string());
    let this_short = if let Some(k) = kind {
        if let Some(name) = name_of(node, src) {
            let short = match parent {
                Some(p) => format!("{}.{}", p, name),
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
            // The signature/annotation context lives on the enclosing
            // `function_declaration` (top-level) or `method_declaration`
            // (in-class), one or two levels up. Look up the chain.
            let wrapper = enclosing_decl(node);
            n.docstring = dart_docstring(wrapper.unwrap_or(node), src);
            n.signature = dart_signature(node, src);
            n.decorators = dart_decorators(wrapper.unwrap_or(node), src);
            n.visibility = Some(dart_visibility(name));
            n.type_parameters = dart_type_parameters(node, src);
            out.push(n);
            if matches!(k, NodeKind::Class) {
                next_in_class = true;
            }
            if matches!(k, NodeKind::Function | NodeKind::Method) {
                next_enclosing = Some(id.clone());
            }
            Some(short)
        } else {
            if matches!(k, NodeKind::Class) {
                next_in_class = true;
            }
            parent.map(|s| s.to_string())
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
            next_in_class,
            next_enclosing.as_deref(),
            out,
            calls,
        );
    }
}

fn dart_callee_name(node: TsNode, src: &[u8]) -> Option<String> {
    // Best-effort: look for an identifier child, or recurse into the function
    // expression.
    let mut cursor = node.walk();
    let mut last: Option<String> = None;
    for child in node.children(&mut cursor) {
        if child.kind() == "identifier" {
            if let Ok(s) = std::str::from_utf8(&src[child.byte_range()]) {
                last = Some(s.to_string());
            }
        }
    }
    last
}

fn name_of<'a>(node: TsNode, src: &'a [u8]) -> Option<&'a str> {
    if let Some(n) = node.child_by_field_name("name") {
        if let Ok(s) = std::str::from_utf8(&src[n.byte_range()]) {
            return Some(s);
        }
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "identifier" {
            if let Ok(s) = std::str::from_utf8(&src[child.byte_range()]) {
                return Some(s);
            }
        }
    }
    None
}

fn safe_slice(src: &[u8], range: std::ops::Range<usize>) -> &str {
    std::str::from_utf8(src.get(range).unwrap_or(&[])).unwrap_or("")
}

/// Walk up through wrapper nodes (`method_signature`, `method_declaration`,
/// `function_declaration`) to find the outermost decl that owns the leading
/// annotations and dartdoc comment.
fn enclosing_decl(node: TsNode) -> Option<TsNode> {
    let mut cur = node.parent()?;
    loop {
        match cur.kind() {
            "function_declaration" | "method_declaration" | "class_member" => {
                let parent = cur.parent();
                // class_member just wraps method_declaration ??keep climbing.
                if cur.kind() == "class_member" {
                    return Some(cur);
                }
                // For method_declaration, climb to class_member which is what
                // sits in class_body and may carry preceding comments.
                if cur.kind() == "method_declaration" {
                    if let Some(p) = parent {
                        if p.kind() == "class_member" {
                            return Some(p);
                        }
                    }
                }
                return Some(cur);
            }
            _ => {
                cur = cur.parent()?;
            }
        }
    }
}

/// Dartdoc: contiguous preceding `comment` siblings whose text starts with `///`.
fn dart_docstring(node: TsNode, src: &[u8]) -> Option<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut cur = node.prev_sibling();
    while let Some(sib) = cur {
        if sib.kind() == "comment" {
            let raw = safe_slice(src, sib.byte_range()).trim_end();
            if let Some(rest) = raw.strip_prefix("///") {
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

/// Signature: byte range of the `function_signature` / `method_signature` node
/// itself, with any trailing whitespace trimmed.
fn dart_signature(node: TsNode, src: &[u8]) -> Option<String> {
    let raw = safe_slice(src, node.byte_range());
    Some(raw.trim().to_string())
}

/// Annotations are direct named children of `function_declaration` /
/// `method_declaration`, preceding the signature.
fn dart_decorators(wrapper: TsNode, src: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    let mut cursor = wrapper.walk();
    for child in wrapper.children(&mut cursor) {
        if child.kind() == "annotation" {
            out.push(safe_slice(src, child.byte_range()).trim().to_string());
        }
        if child.kind() == "method_declaration" {
            // class_member case: walk into the inner method_declaration.
            let mut c2 = child.walk();
            for g in child.children(&mut c2) {
                if g.kind() == "annotation" {
                    out.push(safe_slice(src, g.byte_range()).trim().to_string());
                }
            }
        }
    }
    out
}

/// Dart privacy is encoded in the identifier itself: a leading `_` means private.
fn dart_visibility(name: &str) -> Visibility {
    if name.starts_with('_') {
        Visibility::Private
    } else {
        Visibility::Public
    }
}

fn dart_type_parameters(node: TsNode, src: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "type_parameters" {
            let mut c2 = child.walk();
            for tp in child.children(&mut c2) {
                if tp.kind() == "type_parameter" {
                    if let Some(name) = tp.child_by_field_name("name") {
                        out.push(safe_slice(src, name.byte_range()).trim().to_string());
                    } else {
                        let mut c3 = tp.walk();
                        for g in tp.children(&mut c3) {
                            if g.kind() == "type_identifier" {
                                out.push(safe_slice(src, g.byte_range()).trim().to_string());
                                break;
                            }
                        }
                    }
                }
            }
            break;
        }
        // function_signature in Dart hosts type_parameters as a direct child,
        // but in some constructs (method_signature) it may be nested deeper.
        if child.kind() == "function_signature" {
            let inner = dart_type_parameters(child, src);
            if !inner.is_empty() {
                return inner;
            }
        }
    }
    out
}
