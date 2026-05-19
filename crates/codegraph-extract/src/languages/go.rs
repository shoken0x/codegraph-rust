//! Go extractor.

use crate::{node_id, ExtractError, ExtractInput, ExtractResult, Result};
use codegraph_core::{Node, NodeKind, Visibility};
use tree_sitter::{Node as TsNode, Parser};

pub fn extract(input: &ExtractInput<'_>) -> Result<ExtractResult> {
    let mut parser = Parser::new();
    parser
        .set_language(&tree_sitter_go::language())
        .map_err(|e| ExtractError::ParserInit(e.to_string()))?;
    let tree = parser
        .parse(input.source, None)
        .ok_or_else(|| ExtractError::ParseFailed {
            path: input.path.to_string(),
        })?;
    let mut nodes = Vec::new();
    let bytes = input.source.as_bytes();
    let mut import_counter: u32 = 0;
    walk(
        tree.root_node(),
        bytes,
        input,
        &mut import_counter,
        &mut nodes,
    );
    Ok(ExtractResult { nodes })
}

fn walk(
    node: TsNode,
    src: &[u8],
    input: &ExtractInput<'_>,
    import_counter: &mut u32,
    out: &mut Vec<Node>,
) {
    match node.kind() {
        "function_declaration" => {
            if let Some(name) = name_of(node, src) {
                push(input, name, name, NodeKind::Function, node, src, out);
            }
        }
        "method_declaration" => {
            if let Some(name) = name_of(node, src) {
                push(input, name, name, NodeKind::Method, node, src, out);
            }
        }
        "import_spec" => {
            emit_go_import(node, src, input, import_counter, out);
        }
        "type_spec" => {
            // type_spec: name, then a type child (struct_type / interface_type / ...).
            if let Some(name) = name_of(node, src) {
                if let Some(t) = node.child_by_field_name("type") {
                    match t.kind() {
                        "struct_type" => {
                            push(input, name, name, NodeKind::Struct, node, src, out);
                        }
                        "interface_type" => {
                            push(input, name, name, NodeKind::Interface, node, src, out);
                        }
                        _ => {}
                    }
                }
            }
        }
        _ => {}
    }

    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        walk(child, src, input, import_counter, out);
    }
}

fn emit_go_import(
    node: TsNode,
    src: &[u8],
    input: &ExtractInput<'_>,
    import_counter: &mut u32,
    out: &mut Vec<Node>,
) {
    // import_spec has a `path` field (interpreted_string_literal). May have a `name` alias.
    let path_node = match node.child_by_field_name("path") {
        Some(p) => p,
        None => return,
    };
    let raw = match std::str::from_utf8(&src[path_node.byte_range()]) {
        Ok(s) => s,
        Err(_) => return,
    };
    let stripped = raw.trim_matches('"').to_string();
    let signature = std::str::from_utf8(&src[node.byte_range()])
        .unwrap_or("")
        .to_string();
    push_import(input, &stripped, &signature, node, import_counter, out);
}

fn push(
    input: &ExtractInput<'_>,
    name: &str,
    short: &str,
    kind: NodeKind,
    ts: TsNode,
    src: &[u8],
    out: &mut Vec<Node>,
) {
    let qname = format!("{}::{}", input.path, short);
    let id = node_id(input.path, &qname);
    let start = ts.start_position();
    let end = ts.end_position();
    let mut n = Node::new(
        id,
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
    if matches!(
        kind,
        NodeKind::Function
            | NodeKind::Method
            | NodeKind::Struct
            | NodeKind::Interface
            | NodeKind::Enum
            | NodeKind::Class
    ) {
        n.docstring = go_docstring(ts, src);
        n.signature = go_signature(ts, src);
        n.visibility = Some(go_visibility(name));
        n.type_parameters = go_type_parameters(ts, src);
    }
    out.push(n);
}

fn safe_slice(src: &[u8], range: std::ops::Range<usize>) -> &str {
    std::str::from_utf8(src.get(range).unwrap_or(&[])).unwrap_or("")
}

fn go_docstring(node: TsNode, src: &[u8]) -> Option<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut cur = node.prev_sibling();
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

fn go_signature(node: TsNode, src: &[u8]) -> Option<String> {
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

fn go_visibility(name: &str) -> Visibility {
    if name
        .chars()
        .next()
        .map(|c| c.is_uppercase())
        .unwrap_or(false)
    {
        Visibility::Public
    } else {
        Visibility::Private
    }
}

fn go_type_parameters(node: TsNode, src: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "type_parameter_list" {
            let mut c2 = child.walk();
            for tp in child.children(&mut c2) {
                if tp.kind() == "type_parameter_declaration" {
                    let mut c3 = tp.walk();
                    for g in tp.children(&mut c3) {
                        if g.kind() == "identifier" {
                            out.push(safe_slice(src, g.byte_range()).trim().to_string());
                        }
                    }
                }
            }
        }
    }
    out
}

fn name_of<'a>(node: TsNode, src: &'a [u8]) -> Option<&'a str> {
    node.child_by_field_name("name")
        .and_then(|n| std::str::from_utf8(&src[n.byte_range()]).ok())
}

fn push_import(
    input: &ExtractInput<'_>,
    name: &str,
    signature: &str,
    ts: TsNode,
    import_counter: &mut u32,
    out: &mut Vec<Node>,
) {
    let idx = *import_counter;
    *import_counter += 1;
    let qname = format!("{}::import::{}", input.path, idx);
    let id = crate::node_id(input.path, &qname);
    let start = ts.start_position();
    let end = ts.end_position();
    let mut n = Node::new(
        id,
        NodeKind::Import,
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
    n.signature = Some(signature.to_string());
    out.push(n);
}
