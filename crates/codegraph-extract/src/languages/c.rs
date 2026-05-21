//! C extractor.

use crate::{node_id, CallSite, ExtractError, ExtractInput, ExtractResult, Result};
use codegraph_core::{Node, NodeKind, Visibility};
use tree_sitter::{Node as TsNode, Parser};

pub fn extract(input: &ExtractInput<'_>) -> Result<ExtractResult> {
    let mut parser = Parser::new();
    parser
        .set_language(&tree_sitter_c::language())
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
        &mut nodes,
        &mut call_sites,
    );
    Ok(ExtractResult {
        nodes,
        call_sites,
        ..Default::default()
    })
}

fn walk(
    node: TsNode,
    src: &[u8],
    input: &ExtractInput<'_>,
    enclosing_id: Option<&str>,
    out: &mut Vec<Node>,
    calls: &mut Vec<CallSite>,
) {
    // Capture call_expression callees inside a function body.
    if let Some(enc) = enclosing_id {
        if node.kind() == "call_expression" {
            if let Some(fn_node) = node.child_by_field_name("function") {
                if let Some(name) = c_callee_name(fn_node, src) {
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
    }

    let mut next_enclosing: Option<String> = enclosing_id.map(|s| s.to_string());
    match node.kind() {
        "function_definition" => {
            if let Some(name) = function_name(node, src) {
                let id = push(input, name, NodeKind::Function, node, src, out);
                next_enclosing = Some(id);
            }
        }
        "struct_specifier" => {
            if let Some(name) = name_of(node, src) {
                push(input, name, NodeKind::Struct, node, src, out);
            }
        }
        "enum_specifier" => {
            if let Some(name) = name_of(node, src) {
                push(input, name, NodeKind::Enum, node, src, out);
            }
        }
        _ => {}
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        walk(child, src, input, next_enclosing.as_deref(), out, calls);
    }
}

fn c_callee_name(node: TsNode, src: &[u8]) -> Option<String> {
    match node.kind() {
        "identifier" | "field_identifier" => std::str::from_utf8(&src[node.byte_range()])
            .ok()
            .map(String::from),
        "field_expression" => node
            .child_by_field_name("field")
            .and_then(|n| std::str::from_utf8(&src[n.byte_range()]).ok())
            .map(String::from),
        _ => None,
    }
}

fn push(
    input: &ExtractInput<'_>,
    name: &str,
    kind: NodeKind,
    ts: TsNode,
    src: &[u8],
    out: &mut Vec<Node>,
) -> String {
    let qname = format!("{}::{}", input.path, name);
    let id = node_id(input.path, &qname);
    let start = ts.start_position();
    let end = ts.end_position();
    let mut n = Node::new(
        id.clone(),
        kind,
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
    if kind == NodeKind::Function {
        n.docstring = c_docstring(ts, src);
        n.signature = c_signature(ts, src);
        n.visibility = Some(c_visibility(ts, src));
    }
    out.push(n);
    id
}

fn safe_slice(src: &[u8], range: std::ops::Range<usize>) -> &str {
    std::str::from_utf8(src.get(range).unwrap_or(&[])).unwrap_or("")
}

fn c_docstring(node: TsNode, src: &[u8]) -> Option<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut cur = node.prev_sibling();
    // First, check for a single block comment immediately above.
    if let Some(sib) = cur {
        if sib.kind() == "comment" {
            let raw = safe_slice(src, sib.byte_range());
            if raw.starts_with("/*") {
                return Some(strip_c_block(raw));
            }
        }
    }
    // Otherwise gather contiguous // lines.
    while let Some(sib) = cur {
        if sib.kind() == "comment" {
            let raw = safe_slice(src, sib.byte_range()).trim_end();
            if let Some(rest) = raw.strip_prefix("//") {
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

fn strip_c_block(raw: &str) -> String {
    let inner = raw
        .strip_prefix("/*")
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

fn c_signature(node: TsNode, src: &[u8]) -> Option<String> {
    let start = node.start_byte();
    let end = if let Some(body) = node.child_by_field_name("body") {
        body.start_byte()
    } else {
        node.end_byte()
    };
    let raw = safe_slice(src, start..end);
    let trimmed = raw.trim_end_matches(|c: char| c.is_whitespace() || c == '{');
    Some(trimmed.trim().to_string())
}

fn c_visibility(node: TsNode, src: &[u8]) -> Visibility {
    // `static` appears as a `storage_class_specifier` direct child.
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "storage_class_specifier" {
            let raw = safe_slice(src, child.byte_range()).trim();
            if raw == "static" {
                return Visibility::Private;
            }
        }
    }
    Visibility::Public
}

fn name_of<'a>(node: TsNode, src: &'a [u8]) -> Option<&'a str> {
    node.child_by_field_name("name")
        .and_then(|n| std::str::from_utf8(&src[n.byte_range()]).ok())
}

/// In C, a function_definition has a `declarator` field that may be a
/// `function_declarator` or wrapped in pointer_declarator. The actual identifier
/// is at the bottom of that chain.
fn function_name<'a>(node: TsNode, src: &'a [u8]) -> Option<&'a str> {
    let mut decl = node.child_by_field_name("declarator")?;
    loop {
        match decl.kind() {
            "function_declarator" => {
                let inner = decl.child_by_field_name("declarator")?;
                if inner.kind() == "identifier" || inner.kind() == "field_identifier" {
                    return std::str::from_utf8(&src[inner.byte_range()]).ok();
                }
                decl = inner;
            }
            "pointer_declarator" | "parenthesized_declarator" => {
                decl = decl.child_by_field_name("declarator")?;
            }
            "identifier" | "field_identifier" => {
                return std::str::from_utf8(&src[decl.byte_range()]).ok();
            }
            _ => return None,
        }
    }
}
