//! Python extractor.

use crate::{node_id, CallSite, ExtractError, ExtractInput, ExtractResult, InheritanceRef, Result};
use codegraph_core::{Node, NodeKind, Visibility};
use tree_sitter::{Node as TsNode, Parser};

pub fn extract(input: &ExtractInput<'_>) -> Result<ExtractResult> {
    let mut parser = Parser::new();
    parser
        .set_language(&tree_sitter_python::language())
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
    import_counter: &mut u32,
    out: &mut Vec<Node>,
    calls: &mut Vec<CallSite>,
    inh: &mut Vec<InheritanceRef>,
) {
    match node.kind() {
        "import_statement" => {
            emit_py_import_stmt(node, src, input, import_counter, out);
        }
        "import_from_statement" => {
            emit_py_from_import(node, src, input, import_counter, out);
        }
        _ => {}
    }

    // Capture call sites within function/method bodies.
    if let Some(enc) = enclosing_id {
        if node.kind() == "call" {
            if let Some(fn_node) = node.child_by_field_name("function") {
                if let Some(name) = py_callee_name(fn_node, src) {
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
        "function_definition" => {
            if parent.is_some() {
                Some(NodeKind::Method)
            } else {
                Some(NodeKind::Function)
            }
        }
        "class_definition" => Some(NodeKind::Class),
        _ => None,
    };

    let mut this_enclosing: Option<String> = enclosing_id.map(|s| s.to_string());
    let this_qname = if let Some(k) = kind {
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
            if is_async_python(node, src) {
                n.is_async = true;
            }
            n.docstring = py_docstring(node, src);
            n.signature = py_signature(node, src);
            n.decorators = py_decorators(node, src);
            n.visibility = py_visibility(name);
            out.push(n);
            if matches!(k, NodeKind::Function | NodeKind::Method) {
                this_enclosing = Some(id.clone());
            }
            if k == NodeKind::Class {
                if let Some(supers) = node.child_by_field_name("superclasses") {
                    let mut c = supers.walk();
                    for arg in supers.children(&mut c) {
                        if arg.kind() == "identifier" {
                            if let Ok(s) = std::str::from_utf8(&src[arg.byte_range()]) {
                                let p = node.start_position();
                                inh.push(InheritanceRef {
                                    from_node_id: id.clone(),
                                    name: s.to_string(),
                                    kind: "extends",
                                    file_path: input.path.to_string(),
                                    start_line: (p.row as u32) + 1,
                                    start_column: p.column as u32,
                                });
                            }
                        } else if arg.kind() == "attribute" {
                            // e.g. `extends pkg.Base` — final attribute is the name we resolve.
                            if let Some(attr) = arg.child_by_field_name("attribute") {
                                if let Ok(s) = std::str::from_utf8(&src[attr.byte_range()]) {
                                    let p = node.start_position();
                                    inh.push(InheritanceRef {
                                        from_node_id: id.clone(),
                                        name: s.to_string(),
                                        kind: "extends",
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
            this_qname.as_deref(),
            this_enclosing.as_deref(),
            import_counter,
            out,
            calls,
            inh,
        );
    }
}

fn emit_py_import_stmt(
    node: TsNode,
    src: &[u8],
    input: &ExtractInput<'_>,
    import_counter: &mut u32,
    out: &mut Vec<Node>,
) {
    // `import a, b.c, d as e` — each name child is `dotted_name` or `aliased_import`.
    let signature = std::str::from_utf8(&src[node.byte_range()])
        .unwrap_or("")
        .to_string();
    let mut cursor = node.walk();
    for child in node.children_by_field_name("name", &mut cursor) {
        let module = py_import_module_name(child, src);
        if let Some(m) = module {
            push_py_import(input, &m, &signature, child, import_counter, out);
        }
    }
}

fn emit_py_from_import(
    node: TsNode,
    src: &[u8],
    input: &ExtractInput<'_>,
    import_counter: &mut u32,
    out: &mut Vec<Node>,
) {
    let signature = std::str::from_utf8(&src[node.byte_range()])
        .unwrap_or("")
        .to_string();
    // `from x import y, z` — `module_name` field holds source; `name` fields hold imported names.
    let mut cursor = node.walk();
    for child in node.children_by_field_name("name", &mut cursor) {
        // child is `dotted_name` or `aliased_import`. Name = final identifier (alias if aliased).
        let n = py_import_module_name(child, src);
        if let Some(name) = n {
            // For aliased: `y as z` → name = z (alias). dotted_name → last segment.
            let final_name = name.rsplit('.').next().unwrap_or(&name).to_string();
            push_py_import(input, &final_name, &signature, child, import_counter, out);
        }
    }
}

fn py_import_module_name(node: TsNode, src: &[u8]) -> Option<String> {
    match node.kind() {
        "dotted_name" => std::str::from_utf8(&src[node.byte_range()])
            .ok()
            .map(|s| s.to_string()),
        "aliased_import" => {
            // alias is in `alias` field; else use `name` field.
            if let Some(alias) = node.child_by_field_name("alias") {
                return std::str::from_utf8(&src[alias.byte_range()])
                    .ok()
                    .map(|s| s.to_string());
            }
            node.child_by_field_name("name")
                .and_then(|n| std::str::from_utf8(&src[n.byte_range()]).ok())
                .map(|s| s.to_string())
        }
        _ => std::str::from_utf8(&src[node.byte_range()])
            .ok()
            .map(|s| s.to_string()),
    }
}

fn push_py_import(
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

fn name_of<'a>(node: TsNode, src: &'a [u8]) -> Option<&'a str> {
    node.child_by_field_name("name")
        .and_then(|n| std::str::from_utf8(&src[n.byte_range()]).ok())
}

/// Safely slice a source range as UTF-8.
fn safe_slice(src: &[u8], range: std::ops::Range<usize>) -> &str {
    std::str::from_utf8(src.get(range).unwrap_or(&[])).unwrap_or("")
}

/// For a `function_definition` or `class_definition`, the docstring is the
/// first statement in the body if it's a string expression.
fn py_docstring(node: TsNode, src: &[u8]) -> Option<String> {
    let body = node.child_by_field_name("body")?;
    let mut cursor = body.walk();
    for child in body.children(&mut cursor) {
        if child.kind() == "expression_statement" {
            let mut c2 = child.walk();
            for grand in child.children(&mut c2) {
                if grand.kind() == "string" {
                    let raw = safe_slice(src, grand.byte_range());
                    return Some(strip_py_string_quotes(raw));
                }
            }
            return None;
        }
        // Skip comments at body start; first real stmt determines docstring.
        if child.kind() != "comment" {
            return None;
        }
    }
    None
}

fn strip_py_string_quotes(raw: &str) -> String {
    let s = raw.trim();
    // Drop optional prefix (r, b, u, f, combinations).
    let s = s.trim_start_matches(|c: char| c.is_ascii_alphabetic());
    let trimmed = if let Some(rest) = s.strip_prefix("\"\"\"") {
        rest.strip_suffix("\"\"\"").unwrap_or(rest)
    } else if let Some(rest) = s.strip_prefix("'''") {
        rest.strip_suffix("'''").unwrap_or(rest)
    } else if let Some(rest) = s.strip_prefix('"') {
        rest.strip_suffix('"').unwrap_or(rest)
    } else if let Some(rest) = s.strip_prefix('\'') {
        rest.strip_suffix('\'').unwrap_or(rest)
    } else {
        s
    };
    trimmed.trim().to_string()
}

/// `def name(params) -> ret:` — slice from def keyword to the colon before body.
fn py_signature(node: TsNode, src: &[u8]) -> Option<String> {
    let body = node.child_by_field_name("body")?;
    let start = node.start_byte();
    // Sig ends at the byte before the body starts; walk back to include the colon.
    let body_start = body.start_byte();
    let raw = safe_slice(src, start..body_start);
    let sig = raw.trim_end();
    // Trim trailing whitespace/newline before the `:`; ensure ends with `:`.
    let sig = sig.trim_end_matches(|c: char| c.is_whitespace());
    Some(sig.to_string())
}

fn py_decorators(node: TsNode, src: &[u8]) -> Vec<String> {
    // If parent is `decorated_definition`, siblings before this node are `decorator`s.
    let parent = match node.parent() {
        Some(p) => p,
        None => return Vec::new(),
    };
    if parent.kind() != "decorated_definition" {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut cursor = parent.walk();
    for child in parent.children(&mut cursor) {
        if child.kind() == "decorator" {
            let raw = safe_slice(src, child.byte_range());
            out.push(raw.trim().to_string());
        }
    }
    out
}

fn py_visibility(name: &str) -> Option<Visibility> {
    if name.starts_with('_') {
        Some(Visibility::Private)
    } else {
        None
    }
}

/// Extract callee identifier from a Python `call`'s function child.
/// `foo()` → `foo`. `a.b.c()` → `c` (final attribute).
fn py_callee_name(node: TsNode, src: &[u8]) -> Option<String> {
    match node.kind() {
        "identifier" => std::str::from_utf8(&src[node.byte_range()])
            .ok()
            .map(|s| s.to_string()),
        "attribute" => node
            .child_by_field_name("attribute")
            .and_then(|n| std::str::from_utf8(&src[n.byte_range()]).ok())
            .map(|s| s.to_string()),
        _ => None,
    }
}

fn is_async_python(node: TsNode, src: &[u8]) -> bool {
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
