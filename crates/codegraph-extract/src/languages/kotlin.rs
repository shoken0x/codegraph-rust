//! Kotlin extractor (tree-sitter-kotlin-ng grammar).

use crate::{node_id, CallSite, ExtractError, ExtractInput, ExtractResult, Result};
use codegraph_core::{Node, NodeKind, Visibility};
use tree_sitter::{Node as TsNode, Parser};

pub fn extract(input: &ExtractInput<'_>) -> Result<ExtractResult> {
    let mut parser = Parser::new();
    let lang: tree_sitter::Language = tree_sitter_kotlin_ng::LANGUAGE.into();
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
    parent: Option<&str>,
    enclosing_id: Option<&str>,
    out: &mut Vec<Node>,
    calls: &mut Vec<CallSite>,
) {
    // Kotlin call_expression: function field is either a `simple_identifier` or
    // a `navigation_expression` (`foo.bar`). We take the last identifier.
    if let Some(enc) = enclosing_id {
        if node.kind() == "call_expression" {
            if let Some(name) = kt_callee_name(node, src) {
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

    // tree-sitter-kotlin-ng collapses class / interface / enum class under
    // `class_declaration`, distinguished by an anonymous keyword child.
    // `object_declaration` is its own node; `function_declaration` covers
    // both top-level functions and methods.
    let kind = match node.kind() {
        "class_declaration" => Some(classify_class_decl(node, src)),
        "interface_declaration" => Some(NodeKind::Interface),
        "object_declaration" => Some(NodeKind::Class),
        "function_declaration" => Some(NodeKind::Function),
        _ => None,
    };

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
            n.docstring = kt_docstring(node, src);
            n.signature = kt_signature(node, src);
            n.decorators = kt_decorators(node, src);
            n.visibility = kt_visibility(node, src);
            n.type_parameters = kt_type_parameters(node, src);
            out.push(n);
            if k == NodeKind::Function {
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

fn kt_callee_name(node: TsNode, src: &[u8]) -> Option<String> {
    // tree-sitter-kotlin-ng: call_expression has children including the callee
    // expression. Walk children looking for simple_identifier / identifier or
    // navigation_expression (which itself ends in an identifier).
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        match child.kind() {
            "simple_identifier" | "identifier" => {
                return std::str::from_utf8(&src[child.byte_range()])
                    .ok()
                    .map(String::from);
            }
            "navigation_expression" => {
                // The selector child has the trailing identifier.
                if let Some(sel) = child.child_by_field_name("selector") {
                    let mut c2 = sel.walk();
                    for g in sel.children(&mut c2) {
                        if matches!(g.kind(), "simple_identifier" | "identifier") {
                            return std::str::from_utf8(&src[g.byte_range()])
                                .ok()
                                .map(String::from);
                        }
                    }
                }
                // Fallback: scan all descendants for last identifier.
                let mut last: Option<String> = None;
                let mut c2 = child.walk();
                for g in child.children(&mut c2) {
                    if matches!(g.kind(), "simple_identifier" | "identifier") {
                        if let Ok(s) = std::str::from_utf8(&src[g.byte_range()]) {
                            last = Some(s.to_string());
                        }
                    }
                }
                if last.is_some() {
                    return last;
                }
            }
            _ => {}
        }
    }
    None
}

fn classify_class_decl(node: TsNode, src: &[u8]) -> NodeKind {
    // Walk anonymous children looking for the keyword that introduces the decl.
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.is_named() {
            // The `enum` modifier appears inside a named `modifiers` node.
            if child.kind() == "modifiers" {
                if let Ok(s) = std::str::from_utf8(&src[child.byte_range()]) {
                    if s.split_whitespace().any(|t| t == "enum") {
                        return NodeKind::Enum;
                    }
                }
            }
            continue;
        }
        if let Ok(s) = std::str::from_utf8(&src[child.byte_range()]) {
            match s {
                "interface" => return NodeKind::Interface,
                "enum" => return NodeKind::Enum,
                _ => {}
            }
        }
    }
    NodeKind::Class
}

fn name_of<'a>(node: TsNode, src: &'a [u8]) -> Option<&'a str> {
    if let Some(n) = node.child_by_field_name("name") {
        if let Ok(s) = std::str::from_utf8(&src[n.byte_range()]) {
            return Some(s);
        }
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "identifier" || child.kind() == "simple_identifier" {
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

/// KDoc lives in a preceding `block_comment` sibling whose text starts with `/**`.
fn kt_docstring(node: TsNode, src: &[u8]) -> Option<String> {
    let mut cur = node.prev_sibling();
    while let Some(sib) = cur {
        match sib.kind() {
            "block_comment" => {
                let raw = safe_slice(src, sib.byte_range());
                if raw.starts_with("/**") {
                    return Some(strip_kdoc(raw));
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

fn strip_kdoc(raw: &str) -> String {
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

/// Signature: from the first non-annotation byte through the start of the
/// `function_body` (or end of decl for abstract fns).
fn kt_signature(node: TsNode, src: &[u8]) -> Option<String> {
    let mut start = node.start_byte();
    // If the first child is a `modifiers` node, skip the annotations within it.
    let mut top_cursor = node.walk();
    if let Some(mods) = node
        .children(&mut top_cursor)
        .find(|c| c.kind() == "modifiers")
    {
        let mut sig_start: Option<usize> = None;
        let mut c2 = mods.walk();
        for m in mods.children(&mut c2) {
            if m.kind() != "annotation" {
                sig_start = Some(m.start_byte());
                break;
            }
        }
        if let Some(s) = sig_start {
            start = s;
        } else {
            start = mods.end_byte();
            while start < src.len()
                && (src[start] == b' ' || src[start] == b'\n' || src[start] == b'\t')
            {
                start += 1;
            }
        }
    }
    // End at function_body, or class_body, or end of node.
    let mut end = node.end_byte();
    let mut c3 = node.walk();
    for child in node.children(&mut c3) {
        if matches!(
            child.kind(),
            "function_body" | "class_body" | "enum_class_body"
        ) {
            end = child.start_byte();
            break;
        }
    }
    let raw = safe_slice(src, start..end);
    let trimmed = raw.trim_end_matches(|c: char| c.is_whitespace() || c == '{' || c == ';');
    Some(trimmed.trim().to_string())
}

fn kt_decorators(node: TsNode, src: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "modifiers" {
            let mut c2 = child.walk();
            for m in child.children(&mut c2) {
                if m.kind() == "annotation" {
                    out.push(safe_slice(src, m.byte_range()).trim().to_string());
                }
            }
        }
    }
    out
}

fn kt_visibility(node: TsNode, src: &[u8]) -> Option<Visibility> {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "modifiers" {
            let mut c2 = child.walk();
            for m in child.children(&mut c2) {
                if m.kind() == "visibility_modifier" {
                    let raw = safe_slice(src, m.byte_range()).trim();
                    return match raw {
                        "public" => Some(Visibility::Public),
                        "private" => Some(Visibility::Private),
                        "protected" => Some(Visibility::Protected),
                        "internal" => Some(Visibility::Internal),
                        _ => None,
                    };
                }
            }
        }
    }
    // Kotlin's default visibility is `public`.
    Some(Visibility::Public)
}

fn kt_type_parameters(node: TsNode, src: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "type_parameters" {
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
            break;
        }
    }
    out
}
