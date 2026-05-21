//! PHP extractor.

use crate::{node_id, CallSite, ExtractError, ExtractInput, ExtractResult, InheritanceRef, Result};
use codegraph_core::{Node, NodeKind, Visibility};
use tree_sitter::{Node as TsNode, Parser};

pub fn extract(input: &ExtractInput<'_>) -> Result<ExtractResult> {
    let mut parser = Parser::new();
    parser
        .set_language(&tree_sitter_php::language_php())
        .map_err(|e| ExtractError::ParserInit(e.to_string()))?;
    let tree = parser
        .parse(input.source, None)
        .ok_or_else(|| ExtractError::ParseFailed {
            path: input.path.to_string(),
        })?;
    let mut nodes = Vec::new();
    let mut call_sites = Vec::new();
    let mut inheritance_refs = Vec::new();
    let bytes = input.source.as_bytes();
    walk(
        tree.root_node(),
        bytes,
        input,
        None,
        None,
        &mut nodes,
        &mut call_sites,
        &mut inheritance_refs,
    );
    Ok(ExtractResult {
        nodes,
        call_sites,
        inheritance_refs,
    })
}

#[allow(clippy::too_many_arguments)]
fn walk(
    node: TsNode,
    src: &[u8],
    input: &ExtractInput<'_>,
    parent: Option<&str>,
    enclosing_id: Option<&str>,
    out: &mut Vec<Node>,
    calls: &mut Vec<CallSite>,
    inh: &mut Vec<InheritanceRef>,
) {
    if let Some(enc) = enclosing_id {
        match node.kind() {
            "function_call_expression" => {
                if let Some(fn_node) = node.child_by_field_name("function") {
                    if let Some(name) = php_callee_name(fn_node, src) {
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
            "member_call_expression" | "scoped_call_expression" => {
                if let Some(name_node) = node.child_by_field_name("name") {
                    if let Ok(s) = std::str::from_utf8(&src[name_node.byte_range()]) {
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
            }
            _ => {}
        }
    }

    let kind = match node.kind() {
        "function_definition" => Some(NodeKind::Function),
        "class_declaration" => Some(NodeKind::Class),
        "interface_declaration" => Some(NodeKind::Interface),
        "trait_declaration" => Some(NodeKind::Trait),
        "method_declaration" => Some(NodeKind::Method),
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
            if k == NodeKind::Method {
                if has_modifier(node, src, "static") {
                    n.is_static = true;
                }
                if has_modifier(node, src, "abstract") {
                    n.is_abstract = true;
                }
            }
            n.docstring = php_docstring(node, src);
            n.signature = php_signature(node, src);
            n.decorators = php_decorators(node, src);
            n.visibility = php_visibility(node, src);
            out.push(n);
            if matches!(k, NodeKind::Function | NodeKind::Method) {
                next_enclosing = Some(id.clone());
            }
            if matches!(k, NodeKind::Class | NodeKind::Interface | NodeKind::Trait) {
                emit_php_inheritance(node, src, input, &id, inh);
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
            inh,
        );
    }
}

fn emit_php_inheritance(
    node: TsNode,
    src: &[u8],
    input: &ExtractInput<'_>,
    child_id: &str,
    inh: &mut Vec<InheritanceRef>,
) {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        match child.kind() {
            "base_clause" => {
                let mut c2 = child.walk();
                for g in child.children(&mut c2) {
                    if g.kind() == "name" || g.kind() == "qualified_name" {
                        if let Some(name) = php_simple_name(g, src) {
                            let p = g.start_position();
                            inh.push(InheritanceRef {
                                from_node_id: child_id.to_string(),
                                name,
                                kind: "extends",
                                file_path: input.path.to_string(),
                                start_line: (p.row as u32) + 1,
                                start_column: p.column as u32,
                            });
                        }
                    }
                }
            }
            "class_interface_clause" => {
                let mut c2 = child.walk();
                for g in child.children(&mut c2) {
                    if g.kind() == "name" || g.kind() == "qualified_name" {
                        if let Some(name) = php_simple_name(g, src) {
                            let p = g.start_position();
                            inh.push(InheritanceRef {
                                from_node_id: child_id.to_string(),
                                name,
                                kind: "implements",
                                file_path: input.path.to_string(),
                                start_line: (p.row as u32) + 1,
                                start_column: p.column as u32,
                            });
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

fn php_simple_name(node: TsNode, src: &[u8]) -> Option<String> {
    match node.kind() {
        "name" => std::str::from_utf8(&src[node.byte_range()])
            .ok()
            .map(|s| s.to_string()),
        "qualified_name" => {
            // Last `name` descendant is the final segment.
            let mut last: Option<String> = None;
            let mut cursor = node.walk();
            for child in node.children(&mut cursor) {
                if child.kind() == "name" {
                    if let Ok(s) = std::str::from_utf8(&src[child.byte_range()]) {
                        last = Some(s.to_string());
                    }
                }
            }
            last
        }
        _ => None,
    }
}

fn php_callee_name(node: TsNode, src: &[u8]) -> Option<String> {
    match node.kind() {
        "name" => std::str::from_utf8(&src[node.byte_range()])
            .ok()
            .map(|s| s.to_string()),
        "qualified_name" => php_simple_name(node, src),
        _ => std::str::from_utf8(&src[node.byte_range()])
            .ok()
            .map(|s| s.trim_start_matches('\\').to_string()),
    }
}

fn name_of<'a>(node: TsNode, src: &'a [u8]) -> Option<&'a str> {
    node.child_by_field_name("name")
        .and_then(|n| std::str::from_utf8(&src[n.byte_range()]).ok())
}

fn safe_slice(src: &[u8], range: std::ops::Range<usize>) -> &str {
    std::str::from_utf8(src.get(range).unwrap_or(&[])).unwrap_or("")
}

/// PHP method_declaration has `static_modifier`, `abstract_modifier`,
/// `final_modifier`, and a `visibility_modifier` as direct children.
fn has_modifier(node: TsNode, src: &[u8], keyword: &str) -> bool {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        let k = child.kind();
        if k.ends_with("_modifier") || k == "modifier" {
            if let Ok(s) = std::str::from_utf8(&src[child.byte_range()]) {
                if s.trim() == keyword {
                    return true;
                }
            }
        }
    }
    false
}

/// PHPDoc lives in a preceding `comment` sibling whose text starts with `/**`.
/// Decorators (`attribute_list`) are direct children of the declaration, so
/// we don't need to skip them when walking preceding siblings.
fn php_docstring(node: TsNode, src: &[u8]) -> Option<String> {
    let sib = node.prev_sibling()?;
    if sib.kind() != "comment" {
        return None;
    }
    let raw = safe_slice(src, sib.byte_range());
    if raw.starts_with("/**") {
        Some(strip_phpdoc(raw))
    } else {
        None
    }
}

fn strip_phpdoc(raw: &str) -> String {
    let inner = raw
        .strip_prefix("/**")
        .unwrap_or(raw)
        .strip_suffix("*/")
        .unwrap_or(raw);
    let mut lines: Vec<String> = Vec::new();
    for line in inner.lines() {
        let t = line.trim();
        let t = t.strip_prefix('*').unwrap_or(t);
        let t = t.strip_prefix(' ').unwrap_or(t);
        lines.push(t.to_string());
    }
    while lines.first().map(|s| s.is_empty()).unwrap_or(false) {
        lines.remove(0);
    }
    while lines.last().map(|s| s.is_empty()).unwrap_or(false) {
        lines.pop();
    }
    lines.join("\n")
}

/// Signature: from the start of the (non-attribute) declaration through the
/// last byte before the `body` field.
fn php_signature(node: TsNode, src: &[u8]) -> Option<String> {
    // Skip leading attribute_list children when computing the signature start.
    let mut start = node.start_byte();
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "attribute_list" {
            // Move start past the trailing newline/whitespace after the last attribute.
            start = child.end_byte();
        } else {
            break;
        }
    }
    let end = if let Some(body) = node.child_by_field_name("body") {
        body.start_byte()
    } else {
        node.end_byte()
    };
    let raw = safe_slice(src, start..end);
    let trimmed = raw.trim_end_matches(|c: char| c.is_whitespace() || c == '{' || c == ';');
    Some(trimmed.trim().to_string())
}

fn php_decorators(node: TsNode, src: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "attribute_list" {
            out.push(safe_slice(src, child.byte_range()).trim().to_string());
        }
    }
    out
}

fn php_visibility(node: TsNode, src: &[u8]) -> Option<Visibility> {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "visibility_modifier" {
            let raw = safe_slice(src, child.byte_range()).trim();
            return match raw {
                "public" => Some(Visibility::Public),
                "private" => Some(Visibility::Private),
                "protected" => Some(Visibility::Protected),
                _ => None,
            };
        }
    }
    None
}
