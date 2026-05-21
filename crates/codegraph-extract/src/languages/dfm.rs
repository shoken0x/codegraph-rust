//! Delphi DFM/FMX form-file extractor.
//!
//! DFM (Delphi Form) files describe the visual component hierarchy of a
//! Delphi form. They use a simple line-based text format — there is no
//! tree-sitter grammar for it, so this extractor hand-rolls a tiny
//! line-by-line parser.
//!
//! ```text
//! object Form1: TForm1
//!   Left = 100
//!   Caption = 'Hello'
//!   object Button1: TButton
//!     Caption = 'OK'
//!     OnClick = Button1Click
//!   end
//! end
//! ```
//!
//! Each `object Name: Type` (also `inherited` / `inline`) line becomes a
//! [`NodeKind::Component`] node whose `qualified_name` is the dot-joined
//! ancestor chain (e.g. `Form1.Button1`). Nesting is tracked with a
//! depth stack; `end` pops the stack. Multi-line property values
//! (`= (`, `= <`) are skipped so a stray `end` inside a typed-collection
//! item literal doesn't unbalance the stack.
//!
//! DFM is classified as [`Language::Pascal`] — Delphi is a Pascal
//! dialect and we deliberately don't add a new Language variant
//! (the TS wire contract is locked at 22 variants).

use crate::{node_id, ExtractInput, ExtractResult, Result};
use codegraph_core::{Language, Node, NodeKind};

pub fn extract(input: &ExtractInput<'_>) -> Result<ExtractResult> {
    let mut nodes = Vec::new();
    parse_lines(input, &mut nodes);
    Ok(ExtractResult {
        nodes,
        ..Default::default()
    })
}

fn parse_lines(input: &ExtractInput<'_>, out: &mut Vec<Node>) {
    // Ancestor stack of component names (excluding the synthetic root).
    let mut stack: Vec<String> = Vec::new();
    let mut in_multiline = false;
    let mut multiline_end: char = ')';

    // Delphi IDE saves DFM files as UTF-8 *with* BOM. Without stripping
    // the BOM, the first line `\u{feff}object Form1: TForm1` fails the
    // `starts_with("object ")` check, the ancestor stack stays empty,
    // and the whole component hierarchy silently drops out of the
    // index. Strip BOM at the source level so every line check sees
    // the literal `object`. Audit v0.3.3 finding #1.
    let source = input
        .source
        .strip_prefix('\u{feff}')
        .unwrap_or(input.source);

    for (idx, raw_line) in source.lines().enumerate() {
        let line_num = (idx as u32) + 1;
        let line = raw_line;
        let trimmed = line.trim();

        // We're inside a multi-line property value; skip until the
        // matching closing delimiter on its own line ending.
        if in_multiline {
            if line.trim_end().ends_with(multiline_end) {
                in_multiline = false;
            }
            continue;
        }
        // Detect start of a multi-line property: `Foo = (` or `Items = <`.
        let te = line.trim_end();
        if te.ends_with("= (") || te.ends_with("=(") {
            in_multiline = true;
            multiline_end = ')';
            continue;
        }
        if te.ends_with("= <") || te.ends_with("=<") {
            in_multiline = true;
            multiline_end = '>';
            continue;
        }

        if let Some((name, type_name)) = parse_object_decl(trimmed) {
            stack.push(name.to_string());
            let qualified = stack.join(".");
            let id = node_id(input.path, &qualified);
            let end_col = line.len() as u32;
            let mut node = Node::new(
                id,
                NodeKind::Component,
                name.to_string(),
                qualified,
                input.path.to_string(),
                Language::Pascal,
                line_num,
                line_num,
                0,
                end_col,
                0,
            );
            node.signature = Some(type_name.to_string());
            out.push(node);
            continue;
        }

        if trimmed.eq_ignore_ascii_case("end") && !stack.is_empty() {
            stack.pop();
        }
    }
}

/// Parse a line of the form `object Name: Type` (or `inherited` /
/// `inline`), returning `(name, type_name)` on a match.
fn parse_object_decl(trimmed: &str) -> Option<(&str, &str)> {
    let lower = trimmed.to_ascii_lowercase();
    let rest = if lower.starts_with("object ") {
        &trimmed[7..]
    } else if lower.starts_with("inherited ") {
        &trimmed[10..]
    } else if lower.starts_with("inline ") {
        &trimmed[7..]
    } else {
        return None;
    };
    // rest looks like "Name: Type" possibly with trailing tokens
    // (collection indices like `[0]` are tolerated by taking the
    // leading identifier).
    let colon = rest.find(':')?;
    let name = rest[..colon].trim();
    // Strip an optional `[n]` collection index suffix off the name.
    let name = name.split('[').next().unwrap_or(name).trim();
    if name.is_empty() {
        return None;
    }
    let after_colon = rest[colon + 1..].trim();
    // Type is the leading identifier token.
    let type_end = after_colon
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(after_colon.len());
    let type_name = &after_colon[..type_end];
    if type_name.is_empty() {
        return None;
    }
    Some((name, type_name))
}
