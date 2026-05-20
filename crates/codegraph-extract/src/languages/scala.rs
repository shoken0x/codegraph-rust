//! Scala extractor.

use crate::{node_id, ExtractError, ExtractInput, ExtractResult, Result};
use codegraph_core::{Node, NodeKind, Visibility};
use tree_sitter::{Node as TsNode, Parser};

pub fn extract(input: &ExtractInput<'_>) -> Result<ExtractResult> {
    let mut parser = Parser::new();
    let lang: tree_sitter::Language = tree_sitter_scala::LANGUAGE.into();
    parser
        .set_language(&lang)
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
        "object_definition" | "class_definition" => Some(NodeKind::Class),
        "trait_definition" => Some(NodeKind::Trait),
        "function_definition" | "function_declaration" => Some(NodeKind::Function),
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
            n.docstring = sc_docstring(node, src);
            n.signature = sc_signature(node, src);
            n.decorators = sc_decorators(node, src);
            n.visibility = sc_visibility(node, src);
            n.type_parameters = sc_type_parameters(node, src);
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
    if let Some(n) = node.child_by_field_name("name") {
        if let Ok(s) = std::str::from_utf8(&src[n.byte_range()]) {
            return Some(s);
        }
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        let ck = child.kind();
        if ck == "identifier" || ck == "type_identifier" {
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

/// ScalaDoc lives in a preceding `block_comment` sibling starting with `/**`.
fn sc_docstring(node: TsNode, src: &[u8]) -> Option<String> {
    let mut cur = node.prev_sibling();
    while let Some(sib) = cur {
        match sib.kind() {
            "block_comment" | "comment" => {
                let raw = safe_slice(src, sib.byte_range());
                if raw.starts_with("/**") {
                    return Some(strip_scaladoc(raw));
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

fn strip_scaladoc(raw: &str) -> String {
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
    // For single-line `/** Doc */` raw is one trimmed line.
    let joined = lines.join("\n");
    joined.trim().to_string()
}

/// Signature: from `def`/`class`/etc keyword through end-of-return-type (before `=` body).
fn sc_signature(node: TsNode, src: &[u8]) -> Option<String> {
    // Determine signature start: skip leading annotation + modifiers children.
    let mut start = node.start_byte();
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        match child.kind() {
            "annotation" | "modifiers" => {
                // Skip these from signature.
                continue;
            }
            _ => {
                start = child.start_byte();
                break;
            }
        }
    }
    // Determine end: stop at the body delimiter. For function_definition the body
    // is introduced by `=` (anonymous) followed by an expression. For class/trait/
    // object the body is `template_body`. For abstract `function_declaration` use
    // the full end of the node.
    let mut end = node.end_byte();
    let mut c2 = node.walk();
    for child in node.children(&mut c2) {
        let k = child.kind();
        if k == "template_body" {
            end = child.start_byte();
            break;
        }
        // For def: stop at the `=` anonymous token.
        if !child.is_named() && safe_slice(src, child.byte_range()) == "=" {
            end = child.start_byte();
            break;
        }
    }
    let raw = safe_slice(src, start..end);
    let trimmed = raw.trim_end_matches(|c: char| c.is_whitespace() || c == '{' || c == ';');
    Some(trimmed.trim().to_string())
}

fn sc_decorators(node: TsNode, src: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "annotation" {
            out.push(safe_slice(src, child.byte_range()).trim().to_string());
        }
    }
    out
}

fn sc_visibility(node: TsNode, src: &[u8]) -> Option<Visibility> {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "modifiers" {
            let mut c2 = child.walk();
            for m in child.children(&mut c2) {
                if m.kind() == "access_modifier" {
                    let raw = safe_slice(src, m.byte_range()).trim();
                    // `private`, `private[scope]`, `protected`, `protected[scope]`.
                    if raw.starts_with("private") {
                        return Some(Visibility::Private);
                    }
                    if raw.starts_with("protected") {
                        return Some(Visibility::Protected);
                    }
                }
            }
        }
    }
    // Scala default visibility is public.
    Some(Visibility::Public)
}

fn sc_type_parameters(node: TsNode, src: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "type_parameters" {
            let mut c2 = child.walk();
            for tp in child.children(&mut c2) {
                if tp.kind() == "identifier" {
                    out.push(safe_slice(src, tp.byte_range()).trim().to_string());
                }
            }
            break;
        }
    }
    out
}
