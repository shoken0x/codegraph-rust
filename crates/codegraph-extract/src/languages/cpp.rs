//! C++ extractor.

use crate::{node_id, CallSite, ExtractError, ExtractInput, ExtractResult, Result};
use codegraph_core::{Node, NodeKind, Visibility};
use tree_sitter::{Node as TsNode, Parser};

pub fn extract(input: &ExtractInput<'_>) -> Result<ExtractResult> {
    let mut parser = Parser::new();
    parser
        .set_language(&tree_sitter_cpp::language())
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
    class_vis: Option<Visibility>,
    enclosing_id: Option<&str>,
    out: &mut Vec<Node>,
    calls: &mut Vec<CallSite>,
) {
    if let Some(enc) = enclosing_id {
        if node.kind() == "call_expression" {
            if let Some(fn_node) = node.child_by_field_name("function") {
                if let Some(name) = cpp_callee_name(fn_node, src) {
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

    let mut this_short: Option<String> = parent.map(|s| s.to_string());
    let mut next_enclosing: Option<String> = enclosing_id.map(|s| s.to_string());

    match node.kind() {
        "function_definition" => {
            if let Some(name) = function_name(node, src) {
                let kind = if parent.is_some() {
                    NodeKind::Method
                } else {
                    NodeKind::Function
                };
                let short = qualify(parent, name);
                let id = push(input, name, &short, kind, node, src, class_vis, out);
                next_enclosing = Some(id);
            }
        }
        "class_specifier" => {
            if let Some(name) = name_of(node, src) {
                let short = qualify(parent, name);
                push(input, name, &short, NodeKind::Class, node, src, None, out);
                this_short = Some(short);
                walk_class_body(
                    node,
                    src,
                    input,
                    this_short.as_deref(),
                    Visibility::Private,
                    next_enclosing.as_deref(),
                    out,
                    calls,
                );
                return;
            }
        }
        "struct_specifier" => {
            if let Some(name) = name_of(node, src) {
                let short = qualify(parent, name);
                push(input, name, &short, NodeKind::Struct, node, src, None, out);
                this_short = Some(short);
                walk_class_body(
                    node,
                    src,
                    input,
                    this_short.as_deref(),
                    Visibility::Public,
                    next_enclosing.as_deref(),
                    out,
                    calls,
                );
                return;
            }
        }
        "namespace_definition" => {
            if let Some(name) = name_of(node, src) {
                let short = qualify(parent, name);
                push(
                    input,
                    name,
                    &short,
                    NodeKind::Namespace,
                    node,
                    src,
                    None,
                    out,
                );
                this_short = Some(short);
            }
        }
        _ => {}
    }

    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        walk(
            child,
            src,
            input,
            this_short.as_deref(),
            class_vis,
            next_enclosing.as_deref(),
            out,
            calls,
        );
    }
}

/// Walk the body of a class/struct, tracking access labels (`public:`,
/// `private:`, `protected:`) that apply to subsequent members.
#[allow(clippy::too_many_arguments)]
fn walk_class_body(
    container: TsNode,
    src: &[u8],
    input: &ExtractInput<'_>,
    parent: Option<&str>,
    initial: Visibility,
    enclosing_id: Option<&str>,
    out: &mut Vec<Node>,
    calls: &mut Vec<CallSite>,
) {
    // The body is a `field_declaration_list`.
    let body = container.child_by_field_name("body");
    let body = match body {
        Some(b) => b,
        None => return,
    };
    let mut current = initial;
    let mut cursor = body.walk();
    for child in body.children(&mut cursor) {
        if child.kind() == "access_specifier" {
            let raw = safe_slice(src, child.byte_range()).trim();
            current = match raw {
                "public" => Visibility::Public,
                "private" => Visibility::Private,
                "protected" => Visibility::Protected,
                _ => current,
            };
            continue;
        }
        // Recurse with current access level as class_vis.
        walk(
            child,
            src,
            input,
            parent,
            Some(current),
            enclosing_id,
            out,
            calls,
        );
    }
}

fn cpp_callee_name(node: TsNode, src: &[u8]) -> Option<String> {
    match node.kind() {
        "identifier" | "field_identifier" => std::str::from_utf8(&src[node.byte_range()])
            .ok()
            .map(String::from),
        "field_expression" => node
            .child_by_field_name("field")
            .and_then(|n| std::str::from_utf8(&src[n.byte_range()]).ok())
            .map(String::from),
        "qualified_identifier" => node
            .child_by_field_name("name")
            .and_then(|n| std::str::from_utf8(&src[n.byte_range()]).ok())
            .map(String::from),
        "template_function" => node
            .child_by_field_name("name")
            .and_then(|n| std::str::from_utf8(&src[n.byte_range()]).ok())
            .map(String::from),
        _ => None,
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
) -> String {
    let qname = format!("{}::{}", input.path, short);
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
    if matches!(
        kind,
        NodeKind::Function | NodeKind::Method | NodeKind::Class | NodeKind::Struct
    ) {
        n.docstring = cpp_docstring(ts, src);
        n.signature = cpp_signature(ts, src);
        n.type_parameters = cpp_type_parameters(ts, src);
        if let Some(v) = class_vis {
            n.visibility = Some(v);
        }
    }
    out.push(n);
    id
}

fn safe_slice(src: &[u8], range: std::ops::Range<usize>) -> &str {
    std::str::from_utf8(src.get(range).unwrap_or(&[])).unwrap_or("")
}

/// For a function_definition, look back through any wrapping `template_declaration`
/// for preceding comments, and include the template prefix in the signature.
fn cpp_outer(node: TsNode) -> TsNode {
    let p = node.parent();
    match p {
        Some(parent) if parent.kind() == "template_declaration" => parent,
        _ => node,
    }
}

fn cpp_docstring(node: TsNode, src: &[u8]) -> Option<String> {
    let outer = cpp_outer(node);
    let mut cur = outer.prev_sibling();
    // Check single block comment.
    if let Some(sib) = cur {
        if sib.kind() == "comment" {
            let raw = safe_slice(src, sib.byte_range());
            if raw.starts_with("/*") {
                return Some(strip_cpp_block(raw));
            }
        }
    }
    let mut lines: Vec<String> = Vec::new();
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

fn strip_cpp_block(raw: &str) -> String {
    let inner = raw
        .strip_prefix("/**")
        .or_else(|| raw.strip_prefix("/*"))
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

fn cpp_signature(node: TsNode, src: &[u8]) -> Option<String> {
    let outer = cpp_outer(node);
    let start = outer.start_byte();
    let end = if let Some(body) = node.child_by_field_name("body") {
        body.start_byte()
    } else {
        node.end_byte()
    };
    let raw = safe_slice(src, start..end);
    let trimmed = raw.trim_end_matches(|c: char| c.is_whitespace() || c == '{');
    Some(trimmed.trim().to_string())
}

fn cpp_type_parameters(node: TsNode, src: &[u8]) -> Vec<String> {
    let p = match node.parent() {
        Some(p) if p.kind() == "template_declaration" => p,
        _ => return Vec::new(),
    };
    // template_declaration has child `template_parameter_list`.
    let mut out = Vec::new();
    let mut cursor = p.walk();
    for child in p.children(&mut cursor) {
        if child.kind() == "template_parameter_list" {
            let mut c2 = child.walk();
            for tp in child.children(&mut c2) {
                match tp.kind() {
                    "type_parameter_declaration" | "template_type_parameter_declaration" => {
                        // last child should be the identifier; scan for type_identifier.
                        let mut c3 = tp.walk();
                        for g in tp.children(&mut c3) {
                            if g.kind() == "type_identifier" {
                                out.push(safe_slice(src, g.byte_range()).trim().to_string());
                            }
                        }
                    }
                    _ => {}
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

/// Walk the declarator chain to find the function name.
fn function_name<'a>(node: TsNode, src: &'a [u8]) -> Option<&'a str> {
    let mut decl = node.child_by_field_name("declarator")?;
    loop {
        match decl.kind() {
            "function_declarator" => {
                decl = decl.child_by_field_name("declarator")?;
            }
            "pointer_declarator" | "reference_declarator" | "parenthesized_declarator" => {
                decl = decl.child_by_field_name("declarator")?;
            }
            "identifier"
            | "field_identifier"
            | "qualified_identifier"
            | "operator_name"
            | "destructor_name" => {
                return std::str::from_utf8(&src[decl.byte_range()]).ok();
            }
            _ => return std::str::from_utf8(&src[decl.byte_range()]).ok(),
        }
    }
}
