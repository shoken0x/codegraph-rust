//! Pascal extractor (tree-sitter-pascal grammar).
//!
//! Grammar quirks worth noting:
//! - `defProc` is a full definition (declaration + body); `declProc` is a
//!   forward / interface-section declaration only. Both can carry the signature.
//! - Class declarations live in `declClass`, which contains zero or more
//!   `declSection` blocks introduced by `kPublic` / `kPrivate` / `kProtected`
//!   keywords (similar to C++). Members default to `published` in Delphi, which
//!   we map to `Public` for our purposes.
//! - Comments come in three flavours emitted as a single `comment` node:
//!   `{ ... }`, `(* ... *)`, and `// ...`. Brace-style is the canonical doc form.
//! - Generic functions use a `genericTpl` wrapper around the name with
//!   `genericArgs` children (`genericArg` ??`identifier`).
//! - Directives like `inline;` / `overload;` are surfaced as `procAttribute`
//!   nodes and exposed via the `decorators` field for symmetry with other langs.

use crate::{node_id, ExtractError, ExtractInput, ExtractResult, Result};
use codegraph_core::{Node, NodeKind, Visibility};
use tree_sitter::{Node as TsNode, Parser};

pub fn extract(input: &ExtractInput<'_>) -> Result<ExtractResult> {
    let mut parser = Parser::new();
    let lang: tree_sitter::Language = tree_sitter_pascal::LANGUAGE.into();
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
    walk(tree.root_node(), bytes, input, None, None, &mut nodes);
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
    class_vis: Option<Visibility>,
    out: &mut Vec<Node>,
) {
    let mut this_short: Option<String> = parent.map(|s| s.to_string());

    match node.kind() {
        "defProc" | "declProc" => {
            // Avoid double-emitting: skip a `declProc` whose parent is `defProc`.
            let is_nested_decl = node.kind() == "declProc"
                && node
                    .parent()
                    .map(|p| p.kind() == "defProc")
                    .unwrap_or(false);
            if !is_nested_decl {
                if let Some(name) = proc_name(node, src) {
                    let kind = if parent.is_some() {
                        NodeKind::Method
                    } else {
                        NodeKind::Function
                    };
                    let short = qualify(parent, name);
                    push(input, name, &short, kind, node, src, class_vis, out);
                }
            }
        }
        "declType" => {
            // A type declaration. If it wraps a `declClass`, emit a Class node.
            if let Some(class_node) = child_kind(node, "declClass") {
                if let Some(name) = first_identifier(node, src) {
                    let short = qualify(parent, name);
                    push(input, name, &short, NodeKind::Class, node, src, None, out);
                    this_short = Some(short);
                    walk_class_body(class_node, src, input, this_short.as_deref(), out);
                    return;
                }
            }
        }
        _ => {}
    }

    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        walk(child, src, input, this_short.as_deref(), class_vis, out);
    }
}

fn walk_class_body(
    class_node: TsNode,
    src: &[u8],
    input: &ExtractInput<'_>,
    parent: Option<&str>,
    out: &mut Vec<Node>,
) {
    // `declClass` contains zero-or-more `declSection` children, each prefixed
    // by an access keyword (kPublic / kPrivate / kProtected / kPublished).
    let mut cursor = class_node.walk();
    for section in class_node.children(&mut cursor) {
        if section.kind() != "declSection" {
            continue;
        }
        let mut vis = Visibility::Public; // Delphi default for unmarked sections.
        let mut sc = section.walk();
        for c in section.children(&mut sc) {
            match c.kind() {
                "kPrivate" => vis = Visibility::Private,
                "kProtected" => vis = Visibility::Protected,
                "kPublic" | "kPublished" => vis = Visibility::Public,
                _ => {}
            }
        }
        let mut sc2 = section.walk();
        for c in section.children(&mut sc2) {
            walk(c, src, input, parent, Some(vis), out);
        }
    }
}

fn qualify(parent: Option<&str>, name: &str) -> String {
    match parent {
        Some(p) => format!("{}::{}", p, name),
        None => name.to_string(),
    }
}

#[allow(clippy::too_many_arguments)]
fn push(
    input: &ExtractInput<'_>,
    name: &str,
    short: &str,
    kind: NodeKind,
    ts: TsNode,
    src: &[u8],
    class_vis: Option<Visibility>,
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
    n.docstring = pas_docstring(ts, src);
    n.signature = pas_signature(ts, src);
    n.decorators = pas_decorators(ts, src);
    n.type_parameters = pas_type_parameters(ts, src);
    n.visibility = class_vis.or(Some(Visibility::Public));
    out.push(n);
}

fn safe_slice(src: &[u8], range: std::ops::Range<usize>) -> &str {
    std::str::from_utf8(src.get(range).unwrap_or(&[])).unwrap_or("")
}

fn child_kind<'a>(node: TsNode<'a>, kind: &str) -> Option<TsNode<'a>> {
    let mut cursor = node.walk();
    let found = node.children(&mut cursor).find(|c| c.kind() == kind);
    found
}

fn first_identifier<'a>(node: TsNode, src: &'a [u8]) -> Option<&'a str> {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "identifier" {
            return std::str::from_utf8(&src[child.byte_range()]).ok();
        }
    }
    None
}

/// Resolve the name of a `defProc` / `declProc`. For generic functions the
/// name lives inside a `genericTpl` child.
fn proc_name<'a>(node: TsNode, src: &'a [u8]) -> Option<&'a str> {
    // For `defProc`, the prototype `declProc` is the first child.
    let proto = if node.kind() == "defProc" {
        child_kind(node, "declProc").unwrap_or(node)
    } else {
        node
    };
    let mut cursor = proto.walk();
    for child in proto.children(&mut cursor) {
        match child.kind() {
            "identifier" => {
                return std::str::from_utf8(&src[child.byte_range()]).ok();
            }
            "genericTpl" => {
                // Inside `genericTpl`, the leading `identifier` is the name.
                return first_identifier(child, src);
            }
            _ => {}
        }
    }
    None
}

/// Doc-comment: nearest preceding sibling `comment` node, allowing intervening
/// blank text (the grammar omits whitespace from named nodes, so adjacency by
/// `prev_sibling()` is correct).
fn pas_docstring(node: TsNode, src: &[u8]) -> Option<String> {
    let mut cur = node.prev_sibling();
    while let Some(sib) = cur {
        match sib.kind() {
            "comment" => {
                return Some(strip_pas_comment(safe_slice(src, sib.byte_range())));
            }
            // Skip anonymous punctuation children like `;`.
            _ if !sib.is_named() => {
                cur = sib.prev_sibling();
            }
            _ => return None,
        }
    }
    None
}

fn strip_pas_comment(raw: &str) -> String {
    let trimmed = raw.trim();
    let inner = if let Some(rest) = trimmed.strip_prefix("{") {
        rest.strip_suffix("}").unwrap_or(rest)
    } else if let Some(rest) = trimmed.strip_prefix("(*") {
        rest.strip_suffix("*)").unwrap_or(rest)
    } else if let Some(rest) = trimmed.strip_prefix("//") {
        rest
    } else {
        trimmed
    };
    inner.trim().to_string()
}

/// Signature is the `declProc` text (declaration line), trimmed of any
/// trailing `procAttribute` directives and the closing `;`.
fn pas_signature(node: TsNode, src: &[u8]) -> Option<String> {
    let proto = if node.kind() == "defProc" {
        child_kind(node, "declProc").unwrap_or(node)
    } else {
        node
    };
    // Walk children: end signature at the first `procAttribute` or the
    // anonymous `;` token that closes the prototype.
    let start = proto.start_byte();
    let mut end = proto.end_byte();
    let mut cursor = proto.walk();
    for child in proto.children(&mut cursor) {
        if child.kind() == "procAttribute" {
            end = child.start_byte();
            break;
        }
    }
    let raw = safe_slice(src, start..end);
    let trimmed = raw.trim_end_matches(|c: char| c.is_whitespace() || c == ';');
    Some(trimmed.trim().to_string())
}

fn pas_decorators(node: TsNode, src: &[u8]) -> Vec<String> {
    let proto = if node.kind() == "defProc" {
        child_kind(node, "declProc").unwrap_or(node)
    } else {
        node
    };
    let mut out = Vec::new();
    let mut cursor = proto.walk();
    for child in proto.children(&mut cursor) {
        if child.kind() == "procAttribute" {
            out.push(safe_slice(src, child.byte_range()).trim().to_string());
        }
    }
    out
}

fn pas_type_parameters(node: TsNode, src: &[u8]) -> Vec<String> {
    let proto = if node.kind() == "defProc" {
        child_kind(node, "declProc").unwrap_or(node)
    } else {
        node
    };
    let mut out = Vec::new();
    let mut cursor = proto.walk();
    for child in proto.children(&mut cursor) {
        if child.kind() == "genericTpl" {
            if let Some(args) = child_kind(child, "genericArgs") {
                let mut c2 = args.walk();
                for arg in args.children(&mut c2) {
                    if arg.kind() == "genericArg" {
                        if let Some(id) = first_identifier(arg, src) {
                            out.push(id.to_string());
                        }
                    }
                }
            }
        }
    }
    out
}
