//! Swift extractor.

use crate::{node_id, CallSite, ExtractError, ExtractInput, ExtractResult, InheritanceRef, Result};
use codegraph_core::{Node, NodeKind, Visibility};
use tree_sitter::{Node as TsNode, Parser};

pub fn extract(input: &ExtractInput<'_>) -> Result<ExtractResult> {
    let mut parser = Parser::new();
    let lang: tree_sitter::Language = tree_sitter_swift::LANGUAGE.into();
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
    // Swift call_expression has a `function` field (often a `navigation_expression`
    // like `obj.method` or a bare `simple_identifier` for `foo(...)`).
    if let Some(enc) = enclosing_id {
        if node.kind() == "call_expression" {
            // Try field name, else first child.
            let fn_node = node
                .child_by_field_name("function")
                .or_else(|| node.child(0));
            if let Some(fn_node) = fn_node {
                if let Some(name) = swift_callee_name(fn_node, src) {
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

    // In alex-pinkus/tree-sitter-swift, `class_declaration` covers
    // class/struct/enum/actor/extension ??distinguished by the
    // `declaration_kind` field. `protocol_declaration` is separate.
    // `function_declaration` covers funcs and methods.
    let kind = match node.kind() {
        "class_declaration" => match declaration_kind(node, src) {
            Some("enum") => Some(NodeKind::Enum),
            _ => Some(NodeKind::Class),
        },
        "protocol_declaration" => Some(NodeKind::Protocol),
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
            n.docstring = swift_docstring(node, src);
            n.signature = swift_signature(node, src);
            n.decorators = swift_decorators(node, src);
            n.visibility = swift_visibility(node, src);
            n.type_parameters = swift_type_parameters(node, src);
            out.push(n);
            if k == NodeKind::Function {
                next_enclosing = Some(id.clone());
            }
            if matches!(k, NodeKind::Class | NodeKind::Protocol | NodeKind::Enum) {
                emit_swift_inheritance(node, src, input, &id, inh);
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

/// Swift inheritance: `class_declaration` and `protocol_declaration` may carry
/// an `inheritance_clause` listing the superclass and protocols. Swift mixes
/// the two — we emit the first entry as Extends and the rest as Implements,
/// matching the common `class Foo: Base, ProtocolA, ProtocolB` shape.
fn emit_swift_inheritance(
    node: TsNode,
    src: &[u8],
    input: &ExtractInput<'_>,
    child_id: &str,
    inh: &mut Vec<InheritanceRef>,
) {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "inheritance_clause" {
            let mut first = true;
            let mut c2 = child.walk();
            for spec in child.children(&mut c2) {
                if spec.kind() == "inheritance_specifier" || spec.kind() == "user_type" {
                    if let Some(name) = swift_user_type_name(spec, src) {
                        let kind_str = if first { "extends" } else { "implements" };
                        first = false;
                        let p = spec.start_position();
                        inh.push(InheritanceRef {
                            from_node_id: child_id.to_string(),
                            name,
                            kind: kind_str,
                            file_path: input.path.to_string(),
                            start_line: (p.row as u32) + 1,
                            start_column: p.column as u32,
                        });
                    }
                }
            }
        }
    }
}

fn swift_user_type_name(node: TsNode, src: &[u8]) -> Option<String> {
    // `inheritance_specifier` wraps a `user_type` which wraps `type_identifier`(s).
    match node.kind() {
        "type_identifier" | "simple_identifier" => std::str::from_utf8(&src[node.byte_range()])
            .ok()
            .map(String::from),
        _ => {
            let mut cursor = node.walk();
            for child in node.children(&mut cursor) {
                if matches!(child.kind(), "type_identifier" | "simple_identifier") {
                    return std::str::from_utf8(&src[child.byte_range()])
                        .ok()
                        .map(String::from);
                }
                // Recurse one level for wrappers (user_type → type_identifier).
                if let Some(n) = swift_user_type_name(child, src) {
                    return Some(n);
                }
            }
            None
        }
    }
}

fn swift_callee_name(node: TsNode, src: &[u8]) -> Option<String> {
    match node.kind() {
        "simple_identifier" | "identifier" | "type_identifier" => {
            std::str::from_utf8(&src[node.byte_range()])
                .ok()
                .map(String::from)
        }
        "navigation_expression" => {
            // `obj.method` — `suffix` field holds the navigation_suffix.
            if let Some(suffix) = node.child_by_field_name("suffix") {
                let mut cursor = suffix.walk();
                for c in suffix.children(&mut cursor) {
                    if matches!(c.kind(), "simple_identifier" | "identifier") {
                        return std::str::from_utf8(&src[c.byte_range()])
                            .ok()
                            .map(String::from);
                    }
                }
            }
            None
        }
        _ => None,
    }
}

fn declaration_kind<'a>(node: TsNode, src: &'a [u8]) -> Option<&'a str> {
    node.child_by_field_name("declaration_kind")
        .and_then(|n| std::str::from_utf8(&src[n.byte_range()]).ok())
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
        if ck == "type_identifier" || ck == "simple_identifier" || ck == "identifier" {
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

/// Swift uses `///` line doc comments as preceding `comment` siblings.
fn swift_docstring(node: TsNode, src: &[u8]) -> Option<String> {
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

/// Signature: from the start of the declaration (skipping leading `modifiers`
/// attributes is unnecessary ??we want them in the sig). End before `body`.
fn swift_signature(node: TsNode, src: &[u8]) -> Option<String> {
    // Skip the `modifiers` child *only* for the attribute-only portion: we keep
    // visibility/function modifiers in the signature. The cleanest approach is
    // to slice from the first non-attribute byte. We approximate by including
    // everything from the start, but trimming leading `@...` attribute lines.
    let mut start = node.start_byte();
    if let Some(mods) = node
        .children(&mut node.walk())
        .find(|c| c.kind() == "modifiers")
    {
        // The signature should start at the first non-attribute child within `modifiers`,
        // or the end of `modifiers` if it contains only attributes.
        let mut sig_start: Option<usize> = None;
        let mut c2 = mods.walk();
        for m in mods.children(&mut c2) {
            if m.kind() != "attribute" {
                sig_start = Some(m.start_byte());
                break;
            }
        }
        if let Some(s) = sig_start {
            start = s;
        } else {
            // modifiers had only attributes ??skip past them entirely
            start = mods.end_byte();
            // also skip following whitespace
            while start < src.len()
                && (src[start] == b' ' || src[start] == b'\n' || src[start] == b'\t')
            {
                start += 1;
            }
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

fn swift_decorators(node: TsNode, src: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "modifiers" {
            let mut c2 = child.walk();
            for m in child.children(&mut c2) {
                if m.kind() == "attribute" {
                    out.push(safe_slice(src, m.byte_range()).trim().to_string());
                }
            }
        }
    }
    out
}

fn swift_visibility(node: TsNode, src: &[u8]) -> Option<Visibility> {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "modifiers" {
            let mut c2 = child.walk();
            for m in child.children(&mut c2) {
                if m.kind() == "visibility_modifier" {
                    let raw = safe_slice(src, m.byte_range()).trim();
                    return match raw {
                        "public" | "open" => Some(Visibility::Public),
                        // Swift `private` and `fileprivate` are both effectively private at the
                        // symbol level for graph purposes.
                        "private" | "fileprivate" => Some(Visibility::Private),
                        "internal" => Some(Visibility::Internal),
                        _ => None,
                    };
                }
            }
        }
    }
    // Swift's default visibility is `internal`.
    Some(Visibility::Internal)
}

fn swift_type_parameters(node: TsNode, src: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "type_parameters" {
            let mut c2 = child.walk();
            for tp in child.children(&mut c2) {
                if tp.kind() == "type_parameter" {
                    // First child is the `type_identifier` with the name.
                    let mut c3 = tp.walk();
                    for g in tp.children(&mut c3) {
                        if g.kind() == "type_identifier" {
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
