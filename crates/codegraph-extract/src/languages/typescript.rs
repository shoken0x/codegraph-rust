//! TypeScript / JavaScript extractor. Walks the tree-sitter AST and emits
//! function / method / class / interface nodes.

use crate::{node_id, ExtractError, ExtractInput, ExtractResult, InheritanceRef, Result};
use codegraph_core::{Language, Node, NodeKind, Visibility};
use tree_sitter::{Node as TsNode, Parser, Tree};

/// Parse a fragment of TypeScript source and append discovered function/class/
/// interface/enum/type-alias nodes to `out`. Line numbers in emitted nodes are
/// shifted by `line_offset` (0-based, i.e. the line in the host file where the
/// fragment's first line lives ??0 = no shift).
///
/// Used by SFC-style extractors (Svelte/Vue) that pull `<script>` block bodies
/// out via regex and want them parsed as TypeScript.
pub fn extract_fragment_into(
    host: &ExtractInput<'_>,
    fragment: &str,
    line_offset: u32,
    out: &mut Vec<Node>,
) -> Result<()> {
    let mut parser = Parser::new();
    parser
        .set_language(&tree_sitter_typescript::language_typescript())
        .map_err(|e| ExtractError::ParserInit(e.to_string()))?;
    let tree = parser
        .parse(fragment, None)
        .ok_or_else(|| ExtractError::ParseFailed {
            path: host.path.to_string(),
        })?;
    let bytes = fragment.as_bytes();
    let mut local = Vec::new();
    let mut _inh = Vec::new();
    walk(tree.root_node(), bytes, host, None, &mut local, &mut _inh);
    for mut n in local {
        n.start_line = n.start_line.saturating_add(line_offset);
        n.end_line = n.end_line.saturating_add(line_offset);
        out.push(n);
    }
    Ok(())
}

pub fn extract(input: &ExtractInput<'_>) -> Result<ExtractResult> {
    let mut parser = Parser::new();
    let lang_fn = match input.language {
        Language::Typescript => tree_sitter_typescript::language_typescript(),
        Language::Tsx => tree_sitter_typescript::language_tsx(),
        // TS grammar parses JS too (superset); fine for MVP.
        Language::Javascript | Language::Jsx => tree_sitter_typescript::language_typescript(),
        other => return Err(ExtractError::UnsupportedLanguage(other)),
    };
    parser
        .set_language(&lang_fn)
        .map_err(|e| ExtractError::ParserInit(e.to_string()))?;
    let tree: Tree = parser
        .parse(input.source, None)
        .ok_or_else(|| ExtractError::ParseFailed {
            path: input.path.to_string(),
        })?;

    let mut nodes = Vec::new();
    let mut inheritance_refs = Vec::new();
    let bytes = input.source.as_bytes();
    walk(
        tree.root_node(),
        bytes,
        input,
        None,
        &mut nodes,
        &mut inheritance_refs,
    );
    Ok(ExtractResult {
        nodes,
        inheritance_refs,
        ..Default::default()
    })
}

fn walk(
    node: TsNode,
    src: &[u8],
    input: &ExtractInput<'_>,
    parent_qname: Option<&str>,
    out: &mut Vec<Node>,
    inh: &mut Vec<InheritanceRef>,
) {
    // Allocate a fresh per-file counter at the root call.
    let mut counter: u32 = out.iter().filter(|n| n.kind == NodeKind::Import).count() as u32;
    walk_inner(node, src, input, parent_qname, &mut counter, out, inh);
}

fn walk_inner(
    node: TsNode,
    src: &[u8],
    input: &ExtractInput<'_>,
    parent_qname: Option<&str>,
    import_counter: &mut u32,
    out: &mut Vec<Node>,
    inh: &mut Vec<InheritanceRef>,
) {
    if node.kind() == "import_statement" {
        emit_ts_import(node, src, input, import_counter, out);
    }
    let kind_str = node.kind();
    let (node_kind, is_async) = match kind_str {
        "function_declaration" => (Some(NodeKind::Function), is_async(node, src)),
        "method_definition" => (Some(NodeKind::Method), is_async(node, src)),
        "class_declaration" => (Some(NodeKind::Class), false),
        "interface_declaration" => (Some(NodeKind::Interface), false),
        "enum_declaration" => (Some(NodeKind::Enum), false),
        "type_alias_declaration" => (Some(NodeKind::TypeAlias), false),
        _ => (None, false),
    };

    let this_qname = if let Some(k) = node_kind {
        if let Some(name) = name_of(node, src) {
            let qname = match parent_qname {
                Some(parent) => format!("{}.{}", parent, name),
                None => format!("{}::{}", input.path, name),
            };
            let n = build_node(input, name, &qname, k, is_async, node, src);
            let child_id = n.id.clone();
            out.push(n);
            if matches!(k, NodeKind::Class | NodeKind::Interface) {
                emit_ts_inheritance(node, src, input, &child_id, inh);
            }
            // Pass *short* qname (without file prefix) as parent context for nested decls.
            let short = match parent_qname {
                Some(parent) => format!("{}.{}", parent, name),
                None => name.to_string(),
            };
            Some(short)
        } else {
            None
        }
    } else {
        parent_qname.map(|s| s.to_string())
    };

    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        walk_inner(
            child,
            src,
            input,
            this_qname.as_deref(),
            import_counter,
            out,
            inh,
        );
    }
}

/// Emit Extends / Implements references for a TS class_declaration /
/// interface_declaration. Classes can have one `extends_clause` and one
/// `implements_clause`; interfaces only have an `extends_clause` (which may
/// list multiple parents).
fn emit_ts_inheritance(
    node: TsNode,
    src: &[u8],
    input: &ExtractInput<'_>,
    child_id: &str,
    inh: &mut Vec<InheritanceRef>,
) {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        match child.kind() {
            "class_heritage" => {
                let mut c2 = child.walk();
                for h in child.children(&mut c2) {
                    match h.kind() {
                        "extends_clause" => {
                            for name in ts_heritage_names(h, src) {
                                let p = h.start_position();
                                inh.push(InheritanceRef {
                                    from_node_id: child_id.to_string(),
                                    name,
                                    kind: "extends",
                                    file_path: input.path.to_string(),
                                    start_line: (p.row as u32) + 1,
                                    start_column: p.column as u32,
                                });
                            }
                        }
                        "implements_clause" => {
                            for name in ts_heritage_names(h, src) {
                                let p = h.start_position();
                                inh.push(InheritanceRef {
                                    from_node_id: child_id.to_string(),
                                    name,
                                    kind: "implements",
                                    file_path: input.path.to_string(),
                                    start_line: (p.row as u32) + 1,
                                    start_column: p.column as u32,
                                });
                            }
                        }
                        _ => {}
                    }
                }
            }
            // interface_declaration uses `extends_type_clause` for parent interfaces.
            "extends_type_clause" | "extends_clause" => {
                for name in ts_heritage_names(child, src) {
                    let p = child.start_position();
                    inh.push(InheritanceRef {
                        from_node_id: child_id.to_string(),
                        name,
                        kind: "extends",
                        file_path: input.path.to_string(),
                        start_line: (p.row as u32) + 1,
                        start_column: p.column as u32,
                    });
                }
            }
            _ => {}
        }
    }
}

/// Collect identifier names from a TS heritage clause, ignoring punctuation
/// and type arguments. We take the leading identifier of each parent.
fn ts_heritage_names(clause: TsNode, src: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    let mut cursor = clause.walk();
    for child in clause.children(&mut cursor) {
        match child.kind() {
            "identifier" | "type_identifier" => {
                if let Ok(s) = std::str::from_utf8(&src[child.byte_range()]) {
                    out.push(s.to_string());
                }
            }
            "member_expression" => {
                // e.g. `extends pkg.Base` — use the rightmost identifier.
                if let Some(prop) = child.child_by_field_name("property") {
                    if let Ok(s) = std::str::from_utf8(&src[prop.byte_range()]) {
                        out.push(s.to_string());
                    }
                }
            }
            "generic_type" => {
                if let Some(name) = child.child_by_field_name("name") {
                    if let Ok(s) = std::str::from_utf8(&src[name.byte_range()]) {
                        out.push(s.to_string());
                    }
                } else {
                    let mut c2 = child.walk();
                    for g in child.children(&mut c2) {
                        if g.kind() == "type_identifier" {
                            if let Ok(s) = std::str::from_utf8(&src[g.byte_range()]) {
                                out.push(s.to_string());
                                break;
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
    out
}

fn emit_ts_import(
    node: TsNode,
    src: &[u8],
    input: &ExtractInput<'_>,
    import_counter: &mut u32,
    out: &mut Vec<Node>,
) {
    let signature = std::str::from_utf8(&src[node.byte_range()])
        .unwrap_or("")
        .to_string();
    // `source` field is a `string` node containing the module path.
    let src_node = match node.child_by_field_name("source") {
        Some(s) => s,
        None => return,
    };
    let raw = match std::str::from_utf8(&src[src_node.byte_range()]) {
        Ok(s) => s,
        Err(_) => return,
    };
    let module = raw
        .trim_matches(|c| c == '"' || c == '\'' || c == '`')
        .to_string();

    // Count how many named bindings exist; emit one Import per binding, or 1 if none.
    let n_bindings = count_ts_named_bindings(node);
    let emit_count = n_bindings.max(1);
    for _ in 0..emit_count {
        push_ts_import(input, &module, &signature, node, import_counter, out);
    }
}

fn count_ts_named_bindings(node: TsNode) -> usize {
    // `import_statement` has an optional `import_clause`. Inside:
    //   - `named_imports` contains `import_specifier`s (each is one binding).
    //   - `namespace_import` is 1 binding.
    //   - default identifier child is 1 binding.
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "import_clause" {
            return count_clause_bindings(child);
        }
    }
    0
}

fn count_clause_bindings(clause: TsNode) -> usize {
    let mut total = 0;
    let mut cursor = clause.walk();
    for child in clause.children(&mut cursor) {
        match child.kind() {
            "identifier" => total += 1, // default import
            "namespace_import" => total += 1,
            "named_imports" => {
                let mut c2 = child.walk();
                for n in child.children(&mut c2) {
                    if n.kind() == "import_specifier" {
                        total += 1;
                    }
                }
            }
            _ => {}
        }
    }
    total
}

fn push_ts_import(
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
    if let Some(name_node) = node.child_by_field_name("name") {
        return std::str::from_utf8(&src[name_node.byte_range()]).ok();
    }
    None
}

fn is_async(node: TsNode, src: &[u8]) -> bool {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "async" {
            return true;
        }
        if let Ok(s) = std::str::from_utf8(&src[child.byte_range()]) {
            if s == "async" {
                return true;
            }
        }
    }
    false
}

fn build_node(
    input: &ExtractInput<'_>,
    name: &str,
    qname: &str,
    kind: NodeKind,
    is_async: bool,
    ts: TsNode,
    src: &[u8],
) -> Node {
    let start = ts.start_position();
    let end = ts.end_position();
    let id = node_id(input.path, qname);
    let mut n = Node::new(
        id,
        kind,
        name.to_string(),
        qname.to_string(),
        input.path.to_string(),
        input.language,
        (start.row as u32) + 1,
        (end.row as u32) + 1,
        start.column as u32,
        end.column as u32,
        0,
    );
    n.is_async = is_async;
    n.docstring = ts_docstring(ts, src);
    n.signature = ts_signature(ts, src);
    n.decorators = ts_decorators(ts, src);
    n.visibility = ts_visibility(ts, src);
    n.type_parameters = ts_type_parameters(ts, src);
    n
}

fn safe_slice(src: &[u8], range: std::ops::Range<usize>) -> &str {
    std::str::from_utf8(src.get(range).unwrap_or(&[])).unwrap_or("")
}

/// Walk preceding siblings (skipping decorators) looking for a `/** ... */`
/// JSDoc block comment immediately before the declaration.
fn ts_docstring(node: TsNode, src: &[u8]) -> Option<String> {
    let mut cur = node.prev_sibling();
    while let Some(sib) = cur {
        match sib.kind() {
            "decorator" => cur = sib.prev_sibling(),
            "comment" => {
                let raw = safe_slice(src, sib.byte_range());
                if raw.starts_with("/**") {
                    return Some(strip_jsdoc(raw));
                }
                return None;
            }
            _ => return None,
        }
    }
    None
}

fn strip_jsdoc(raw: &str) -> String {
    let inner = raw
        .strip_prefix("/**")
        .unwrap_or(raw)
        .strip_suffix("*/")
        .unwrap_or(raw);
    let mut out_lines: Vec<String> = Vec::new();
    for line in inner.lines() {
        let t = line.trim();
        let t = t.strip_prefix('*').unwrap_or(t);
        let t = t.strip_prefix(' ').unwrap_or(t);
        out_lines.push(t.to_string());
    }
    // Drop leading/trailing empty lines.
    while out_lines.first().map(|s| s.is_empty()).unwrap_or(false) {
        out_lines.remove(0);
    }
    while out_lines.last().map(|s| s.is_empty()).unwrap_or(false) {
        out_lines.pop();
    }
    out_lines.join("\n")
}

fn ts_signature(node: TsNode, src: &[u8]) -> Option<String> {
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

fn ts_decorators(node: TsNode, src: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    // Decorators may appear as children of the node itself (method_definition)
    // or as preceding siblings (class_declaration / function_declaration).
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "decorator" {
            out.push(safe_slice(src, child.byte_range()).trim().to_string());
        }
    }
    let mut cur = node.prev_sibling();
    let mut preceding: Vec<String> = Vec::new();
    while let Some(sib) = cur {
        match sib.kind() {
            "decorator" => {
                preceding.push(safe_slice(src, sib.byte_range()).trim().to_string());
                cur = sib.prev_sibling();
            }
            "comment" => {
                cur = sib.prev_sibling();
            }
            _ => break,
        }
    }
    preceding.reverse();
    let mut combined = preceding;
    combined.extend(out);
    combined
}

fn ts_visibility(node: TsNode, src: &[u8]) -> Option<Visibility> {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "accessibility_modifier" {
            let raw = safe_slice(src, child.byte_range()).trim();
            return match raw {
                "public" => Some(Visibility::Public),
                "private" => Some(Visibility::Private),
                "protected" => Some(Visibility::Protected),
                _ => None,
            };
        }
    }
    None
}

fn ts_type_parameters(node: TsNode, src: &[u8]) -> Vec<String> {
    let tp = match node.child_by_field_name("type_parameters") {
        Some(t) => t,
        None => return Vec::new(),
    };
    let mut out = Vec::new();
    let mut cursor = tp.walk();
    for child in tp.children(&mut cursor) {
        if child.kind() == "type_parameter" {
            // First child is `name` (type_identifier).
            if let Some(name) = child.child_by_field_name("name") {
                out.push(safe_slice(src, name.byte_range()).trim().to_string());
            } else {
                let mut c2 = child.walk();
                for g in child.children(&mut c2) {
                    if g.kind() == "type_identifier" {
                        out.push(safe_slice(src, g.byte_range()).trim().to_string());
                        break;
                    }
                }
            }
        }
    }
    out
}
