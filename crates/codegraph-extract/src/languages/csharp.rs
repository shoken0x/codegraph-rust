//! C# extractor.

use crate::{node_id, ExtractError, ExtractInput, ExtractResult, Result};
use codegraph_core::{Node, NodeKind, Visibility};
use tree_sitter::{Node as TsNode, Parser};

pub fn extract(input: &ExtractInput<'_>) -> Result<ExtractResult> {
    let mut parser = Parser::new();
    parser
        .set_language(&tree_sitter_c_sharp::language())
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
        "struct_declaration" => Some(NodeKind::Struct),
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
            if has_modifier(node, src, "static") {
                n.is_static = true;
            }
            if has_modifier(node, src, "abstract") {
                n.is_abstract = true;
            }
            if has_modifier(node, src, "async") {
                n.is_async = true;
            }
            n.docstring = cs_docstring(node, src);
            n.signature = cs_signature(node, src);
            n.decorators = cs_decorators(node, src);
            n.visibility = Some(cs_visibility(node, src));
            n.type_parameters = cs_type_parameters(node, src);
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

/// In tree-sitter-c-sharp, modifiers appear as direct children with `kind() == "modifier"`
/// containing the keyword as text.
fn safe_slice(src: &[u8], range: std::ops::Range<usize>) -> &str {
    std::str::from_utf8(src.get(range).unwrap_or(&[])).unwrap_or("")
}

fn cs_docstring(node: TsNode, src: &[u8]) -> Option<String> {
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

fn cs_signature(node: TsNode, src: &[u8]) -> Option<String> {
    let start = node.start_byte();
    let end = if let Some(body) = node.child_by_field_name("body") {
        body.start_byte()
    } else {
        node.end_byte()
    };
    let raw = safe_slice(src, start..end);
    let trimmed = raw.trim_end_matches(|c: char| c.is_whitespace() || c == '{' || c == ';');
    // Strip leading attributes from the signature head if present.
    Some(trimmed.trim().to_string())
}

fn cs_decorators(node: TsNode, src: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "attribute_list" {
            out.push(safe_slice(src, child.byte_range()).trim().to_string());
        }
    }
    out
}

fn cs_visibility(node: TsNode, src: &[u8]) -> Visibility {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "modifier" {
            let raw = safe_slice(src, child.byte_range()).trim();
            match raw {
                "public" => return Visibility::Public,
                "private" => return Visibility::Private,
                "protected" => return Visibility::Protected,
                "internal" => return Visibility::Internal,
                _ => {}
            }
        }
    }
    // C# default for class members is private; default for top-level types is internal.
    // Use Internal as a safe default ??matches Java behavior.
    Visibility::Internal
}

fn cs_type_parameters(node: TsNode, src: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "type_parameter_list" {
            let mut c2 = child.walk();
            for tp in child.children(&mut c2) {
                if tp.kind() == "type_parameter" {
                    let mut c3 = tp.walk();
                    for g in tp.children(&mut c3) {
                        if g.kind() == "identifier" {
                            out.push(safe_slice(src, g.byte_range()).trim().to_string());
                            break;
                        }
                    }
                }
            }
        }
    }
    out
}

fn has_modifier(node: TsNode, src: &[u8], keyword: &str) -> bool {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "modifier" {
            if let Ok(s) = std::str::from_utf8(&src[child.byte_range()]) {
                if s == keyword {
                    return true;
                }
            }
        }
    }
    false
}
