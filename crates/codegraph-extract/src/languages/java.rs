//! Java extractor.

use crate::{node_id, ExtractError, ExtractInput, ExtractResult, Result};
use codegraph_core::{Node, NodeKind, Visibility};
use tree_sitter::{Node as TsNode, Parser};

pub fn extract(input: &ExtractInput<'_>) -> Result<ExtractResult> {
    let mut parser = Parser::new();
    parser
        .set_language(&tree_sitter_java::language())
        .map_err(|e| ExtractError::ParserInit(e.to_string()))?;
    let tree = parser
        .parse(input.source, None)
        .ok_or_else(|| ExtractError::ParseFailed {
            path: input.path.to_string(),
        })?;
    let mut nodes = Vec::new();
    let bytes = input.source.as_bytes();
    walk(tree.root_node(), bytes, input, None, &mut nodes);
    Ok(ExtractResult {
        nodes,
        ..Default::default()
    })
}

fn walk(
    node: TsNode,
    src: &[u8],
    input: &ExtractInput<'_>,
    parent: Option<&str>,
    out: &mut Vec<Node>,
) {
    let kind = match node.kind() {
        "class_declaration" => Some(NodeKind::Class),
        "interface_declaration" => Some(NodeKind::Interface),
        "enum_declaration" => Some(NodeKind::Enum),
        "method_declaration" => Some(NodeKind::Method),
        _ => None,
    };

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
                id,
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
            if k == NodeKind::Method && has_modifier(node, src, "static") {
                n.is_static = true;
            }
            if has_modifier(node, src, "abstract") {
                n.is_abstract = true;
            }
            n.docstring = java_docstring(node, src);
            n.signature = java_signature(node, src);
            n.decorators = java_decorators(node, src);
            n.visibility = java_visibility(node, src);
            n.type_parameters = java_type_parameters(node, src);
            out.push(n);
            Some(short)
        } else {
            None
        }
    } else {
        parent.map(|s| s.to_string())
    };

    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        walk(child, src, input, this_short.as_deref(), out);
    }
}

fn name_of<'a>(node: TsNode, src: &'a [u8]) -> Option<&'a str> {
    node.child_by_field_name("name")
        .and_then(|n| std::str::from_utf8(&src[n.byte_range()]).ok())
}

fn safe_slice(src: &[u8], range: std::ops::Range<usize>) -> &str {
    std::str::from_utf8(src.get(range).unwrap_or(&[])).unwrap_or("")
}

fn java_docstring(node: TsNode, src: &[u8]) -> Option<String> {
    let mut cur = node.prev_sibling();
    while let Some(sib) = cur {
        match sib.kind() {
            "block_comment" => {
                let raw = safe_slice(src, sib.byte_range());
                if raw.starts_with("/**") {
                    return Some(strip_javadoc(raw));
                }
                return None;
            }
            "line_comment" => {
                cur = sib.prev_sibling();
            }
            _ => return None,
        }
    }
    None
}

fn strip_javadoc(raw: &str) -> String {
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

fn java_signature(node: TsNode, src: &[u8]) -> Option<String> {
    let start = node.start_byte();
    let end = if let Some(body) = node.child_by_field_name("body") {
        body.start_byte()
    } else {
        node.end_byte()
    };
    let raw = safe_slice(src, start..end);
    let trimmed = raw.trim_end_matches(|c: char| c.is_whitespace() || c == '{' || c == ';');
    Some(trimmed.trim().to_string())
}

fn java_decorators(node: TsNode, src: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "modifiers" {
            let mut c2 = child.walk();
            for m in child.children(&mut c2) {
                if matches!(m.kind(), "marker_annotation" | "annotation") {
                    out.push(safe_slice(src, m.byte_range()).trim().to_string());
                }
            }
        }
    }
    out
}

fn java_visibility(node: TsNode, src: &[u8]) -> Option<Visibility> {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "modifiers" {
            let mut c2 = child.walk();
            for m in child.children(&mut c2) {
                let raw = safe_slice(src, m.byte_range()).trim();
                match raw {
                    "public" => return Some(Visibility::Public),
                    "private" => return Some(Visibility::Private),
                    "protected" => return Some(Visibility::Protected),
                    _ => {}
                }
            }
        }
    }
    // No explicit modifier ??package-private = Internal.
    Some(Visibility::Internal)
}

fn java_type_parameters(node: TsNode, src: &[u8]) -> Vec<String> {
    let tp = match node.child_by_field_name("type_parameters") {
        Some(t) => t,
        None => return Vec::new(),
    };
    let mut out = Vec::new();
    let mut cursor = tp.walk();
    for child in tp.children(&mut cursor) {
        if child.kind() == "type_parameter" {
            // First named child is `type_identifier`.
            let mut c2 = child.walk();
            for g in child.children(&mut c2) {
                if g.kind() == "type_identifier" {
                    out.push(safe_slice(src, g.byte_range()).trim().to_string());
                    break;
                }
            }
        }
    }
    out
}

fn has_modifier(node: TsNode, src: &[u8], keyword: &str) -> bool {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "modifiers" {
            let mut c2 = child.walk();
            for m in child.children(&mut c2) {
                if let Ok(s) = std::str::from_utf8(&src[m.byte_range()]) {
                    if s == keyword {
                        return true;
                    }
                }
            }
        }
    }
    false
}
