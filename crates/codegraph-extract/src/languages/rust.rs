//! Rust extractor.

use crate::{node_id, CallSite, ExtractError, ExtractInput, ExtractResult, InheritanceRef, Result};
use codegraph_core::{Node, NodeKind, Visibility};
use tree_sitter::{Node as TsNode, Parser};

pub fn extract(input: &ExtractInput<'_>) -> Result<ExtractResult> {
    let mut parser = Parser::new();
    parser
        .set_language(&tree_sitter_rust::language())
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
    let mut import_counter: u32 = 0;
    walk(
        tree.root_node(),
        bytes,
        input,
        None,
        None,
        false,
        &mut import_counter,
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
    inside_impl: bool,
    import_counter: &mut u32,
    out: &mut Vec<Node>,
    calls: &mut Vec<CallSite>,
    inh: &mut Vec<InheritanceRef>,
) {
    if node.kind() == "use_declaration" {
        emit_rust_use(node, src, input, import_counter, out);
    }
    // Capture call sites — only inside a function/method body.
    if let Some(enc) = enclosing_id {
        if node.kind() == "call_expression" {
            if let Some(fn_node) = node.child_by_field_name("function") {
                if let Some(name) = rust_callee_name(fn_node, src) {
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
    let kind = match node.kind() {
        "function_item" => {
            if inside_impl {
                Some(NodeKind::Method)
            } else {
                Some(NodeKind::Function)
            }
        }
        "struct_item" => Some(NodeKind::Struct),
        "enum_item" => Some(NodeKind::Enum),
        "trait_item" => Some(NodeKind::Trait),
        _ => None,
    };

    let mut next_parent: Option<String> = parent.map(|s| s.to_string());
    let mut next_enclosing: Option<String> = enclosing_id.map(|s| s.to_string());
    let mut next_inside_impl = inside_impl;

    if let Some(k) = kind {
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
            if is_async_rust(node, src) {
                n.is_async = true;
            }
            n.docstring = rs_docstring(node, src);
            n.signature = rs_signature(node, src);
            n.decorators = rs_decorators(node, src);
            n.visibility = rs_visibility(node, src);
            n.type_parameters = rs_type_parameters(node, src);
            out.push(n);
            // Only Function/Method count as enclosing scopes for call
            // sites — type definitions shouldn't claim calls in their
            // associated fns/methods.
            if matches!(k, NodeKind::Function | NodeKind::Method) {
                next_enclosing = Some(id);
            }
            next_parent = Some(short);
        }
    } else if node.kind() == "impl_item" {
        // children inside an impl body should be Methods.
        if let Some(type_node) = node.child_by_field_name("type") {
            if let Ok(s) = std::str::from_utf8(&src[type_node.byte_range()]) {
                next_parent = Some(s.to_string());
            }
        }
        next_inside_impl = true;
        // `impl Trait for Type` → Implements edge from Type to Trait.
        if let (Some(trait_node), Some(type_node)) = (
            node.child_by_field_name("trait"),
            node.child_by_field_name("type"),
        ) {
            if let (Some(trait_name), Some(type_name)) = (
                rust_type_name(trait_node, src),
                rust_type_name(type_node, src),
            ) {
                // Type id is computed from the file path + bare type name as
                // the qualified name (matches how struct/enum/trait items get
                // pushed above).
                let qname = format!("{}::{}", input.path, type_name);
                let from_id = node_id(input.path, &qname);
                let start = node.start_position();
                inh.push(InheritanceRef {
                    from_node_id: from_id,
                    name: trait_name,
                    kind: "implements",
                    file_path: input.path.to_string(),
                    start_line: (start.row as u32) + 1,
                    start_column: start.column as u32,
                });
            }
        }
    }

    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        walk(
            child,
            src,
            input,
            next_parent.as_deref(),
            next_enclosing.as_deref(),
            next_inside_impl,
            import_counter,
            out,
            calls,
            inh,
        );
    }
}

/// Render a Rust `type_identifier` / `scoped_type_identifier` / `generic_type`
/// node as its bare top-level name (no generics, no path prefix).
fn rust_type_name(node: TsNode, src: &[u8]) -> Option<String> {
    match node.kind() {
        "type_identifier" => std::str::from_utf8(&src[node.byte_range()])
            .ok()
            .map(|s| s.to_string()),
        "scoped_type_identifier" => node
            .child_by_field_name("name")
            .and_then(|n| std::str::from_utf8(&src[n.byte_range()]).ok())
            .map(|s| s.to_string()),
        "generic_type" => node
            .child_by_field_name("type")
            .and_then(|n| rust_type_name(n, src)),
        _ => std::str::from_utf8(&src[node.byte_range()])
            .ok()
            .map(|s| s.trim().to_string()),
    }
}

/// Extract the callee identifier from a Rust `call_expression`'s function
/// node. Returns the *final* identifier so that `a.b.c()` → `c`,
/// `foo::bar()` → `bar`. Bare `foo()` → `foo`.
fn rust_callee_name(node: TsNode, src: &[u8]) -> Option<String> {
    match node.kind() {
        "identifier" | "type_identifier" | "field_identifier" => {
            std::str::from_utf8(&src[node.byte_range()])
                .ok()
                .map(|s| s.to_string())
        }
        "field_expression" => {
            // `a.b.c` — final identifier in the `field` field.
            node.child_by_field_name("field")
                .and_then(|n| std::str::from_utf8(&src[n.byte_range()]).ok())
                .map(|s| s.to_string())
        }
        "scoped_identifier" => {
            // `foo::bar` — last segment.
            node.child_by_field_name("name")
                .and_then(|n| std::str::from_utf8(&src[n.byte_range()]).ok())
                .map(|s| s.to_string())
        }
        "generic_function" => node
            .child_by_field_name("function")
            .and_then(|f| rust_callee_name(f, src)),
        _ => None,
    }
}

fn emit_rust_use(
    node: TsNode,
    src: &[u8],
    input: &ExtractInput<'_>,
    import_counter: &mut u32,
    out: &mut Vec<Node>,
) {
    let signature = std::str::from_utf8(&src[node.byte_range()])
        .unwrap_or("")
        .to_string();
    // `use_declaration` has `argument` field with the path tree.
    let arg = match node.child_by_field_name("argument") {
        Some(a) => a,
        None => return,
    };
    let mut names = Vec::new();
    collect_use_names(arg, src, &mut names);
    for name in names {
        push_rust_import(input, &name, &signature, node, import_counter, out);
    }
}

fn collect_use_names(node: TsNode, src: &[u8], out: &mut Vec<String>) {
    match node.kind() {
        "identifier" | "self" | "super" | "crate" => {
            if let Ok(s) = std::str::from_utf8(&src[node.byte_range()]) {
                out.push(s.to_string());
            }
        }
        "scoped_identifier" => {
            // last segment is the imported name (`name` field).
            if let Some(name_node) = node.child_by_field_name("name") {
                if let Ok(s) = std::str::from_utf8(&src[name_node.byte_range()]) {
                    out.push(s.to_string());
                }
            }
        }
        "use_as_clause" => {
            // alias field is the final name
            if let Some(alias) = node.child_by_field_name("alias") {
                if let Ok(s) = std::str::from_utf8(&src[alias.byte_range()]) {
                    out.push(s.to_string());
                }
            }
        }
        "scoped_use_list" => {
            // path::{list}; recurse into the use_list child.
            if let Some(list) = node.child_by_field_name("list") {
                collect_use_names(list, src, out);
            }
        }
        "use_list" => {
            let mut cursor = node.walk();
            for child in node.children(&mut cursor) {
                if matches!(child.kind(), "," | "{" | "}") {
                    continue;
                }
                collect_use_names(child, src, out);
            }
        }
        "use_wildcard" => {
            out.push("*".to_string());
        }
        _ => {
            // Recurse defensively for any other shapes.
            let mut cursor = node.walk();
            for child in node.children(&mut cursor) {
                collect_use_names(child, src, out);
            }
        }
    }
}

fn push_rust_import(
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
    let id = node_id(input.path, &qname);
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

fn name_of<'a>(node: TsNode, src: &'a [u8]) -> Option<&'a str> {
    node.child_by_field_name("name")
        .and_then(|n| std::str::from_utf8(&src[n.byte_range()]).ok())
}

fn safe_slice(src: &[u8], range: std::ops::Range<usize>) -> &str {
    std::str::from_utf8(src.get(range).unwrap_or(&[])).unwrap_or("")
}

/// Collect contiguous `line_comment` siblings preceding `node` that start with
/// `///` or `//!`. Return joined doc lines (stripped) or None.
fn rs_docstring(node: TsNode, src: &[u8]) -> Option<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut cur = node.prev_sibling();
    while let Some(sib) = cur {
        if sib.kind() == "line_comment" {
            let raw = safe_slice(src, sib.byte_range()).trim_end();
            if let Some(rest) = raw.strip_prefix("///") {
                lines.push(rest.strip_prefix(' ').unwrap_or(rest).to_string());
            } else if let Some(rest) = raw.strip_prefix("//!") {
                lines.push(rest.strip_prefix(' ').unwrap_or(rest).to_string());
            } else {
                break;
            }
            cur = sib.prev_sibling();
        } else if sib.kind() == "attribute_item" {
            // Attributes can be interleaved with doc comments; keep walking past them.
            cur = sib.prev_sibling();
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

/// Signature: from the start of the item (excluding leading attributes/comments)
/// through the return type (or parameter list closer) — i.e. everything except
/// the body block.
fn rs_signature(node: TsNode, src: &[u8]) -> Option<String> {
    let start = node.start_byte();
    // Try to stop at the `body` field for function_item.
    let end = if let Some(body) = node.child_by_field_name("body") {
        body.start_byte()
    } else {
        // struct/enum/trait: use whole node range trimmed.
        node.end_byte()
    };
    let raw = safe_slice(src, start..end);
    let trimmed = raw.trim_end_matches(|c: char| c.is_whitespace() || c == '{');
    Some(trimmed.trim().to_string())
}

fn rs_decorators(node: TsNode, src: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = node.prev_sibling();
    while let Some(sib) = cur {
        match sib.kind() {
            "attribute_item" => {
                let raw = safe_slice(src, sib.byte_range());
                out.push(raw.trim().to_string());
                cur = sib.prev_sibling();
            }
            "line_comment" | "block_comment" => {
                cur = sib.prev_sibling();
            }
            _ => break,
        }
    }
    out.reverse();
    out
}

fn rs_visibility(node: TsNode, src: &[u8]) -> Option<Visibility> {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "visibility_modifier" {
            let raw = safe_slice(src, child.byte_range());
            let trimmed = raw.trim();
            if trimmed == "pub" {
                return Some(Visibility::Public);
            }
            // `pub(crate)`, `pub(super)`, `pub(in path)` — treat as Internal.
            return Some(Visibility::Internal);
        }
    }
    Some(Visibility::Private)
}

fn rs_type_parameters(node: TsNode, src: &[u8]) -> Vec<String> {
    let tp = match node.child_by_field_name("type_parameters") {
        Some(t) => t,
        None => return Vec::new(),
    };
    let mut out = Vec::new();
    let mut cursor = tp.walk();
    for child in tp.children(&mut cursor) {
        match child.kind() {
            "type_identifier" => {
                let raw = safe_slice(src, child.byte_range()).trim();
                if !raw.is_empty() {
                    out.push(raw.to_string());
                }
            }
            "constrained_type_parameter" => {
                // first child is the type identifier (left field).
                if let Some(left) = child.child_by_field_name("left") {
                    let raw = safe_slice(src, left.byte_range()).trim();
                    out.push(raw.to_string());
                } else {
                    let mut c2 = child.walk();
                    for g in child.children(&mut c2) {
                        if g.kind() == "type_identifier" {
                            let raw = safe_slice(src, g.byte_range()).trim();
                            out.push(raw.to_string());
                            break;
                        }
                    }
                }
            }
            "const_parameter" => {
                if let Some(name) = child.child_by_field_name("name") {
                    out.push(safe_slice(src, name.byte_range()).trim().to_string());
                }
            }
            "lifetime" | "optional_type_parameter" => {
                // ignore lifetimes; optional handled elsewhere if needed
            }
            _ => {}
        }
    }
    out
}

fn is_async_rust(node: TsNode, src: &[u8]) -> bool {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if let Ok(s) = std::str::from_utf8(&src[child.byte_range()]) {
            if s == "async" {
                return true;
            }
        }
    }
    false
}
