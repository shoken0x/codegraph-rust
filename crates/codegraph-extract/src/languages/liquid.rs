//! Liquid template extractor.
//!
//! No JS to parse. We emit:
//! - A `Component` node for the file itself, named after the file stem.
//! - An `Import` node per `{% include "name" %}` / `{% render "name" %}`
//!   (single- or double-quoted, with optional `-` whitespace trimming).
//!
//! Deferred: `{% section %}`, `{% schema %}`, and `{% assign %}` handling
//! from the TS reference are out of scope for the MVP — only includes/
//! renders are surfaced as imports.

use crate::{node_id, ExtractInput, ExtractResult, Result};
use codegraph_core::{Node, NodeKind};
use regex::Regex;

pub fn extract(input: &ExtractInput<'_>) -> Result<ExtractResult> {
    let mut nodes = Vec::new();
    nodes.push(file_component_node(input));

    let re = Regex::new(r#"\{%-?\s*(render|include)\s+['"]([^'"]+)['"]"#).unwrap();
    for cap in re.captures_iter(input.source) {
        let whole = cap.get(0).unwrap();
        let name = cap.get(2).unwrap().as_str();
        let prefix = &input.source[..whole.start()];
        let line = prefix.bytes().filter(|&b| b == b'\n').count() as u32 + 1;
        let line_start = prefix.rfind('\n').map(|i| i + 1).unwrap_or(0);
        let col = (whole.start() - line_start) as u32;
        let end_col = col + whole.as_str().len() as u32;
        let qname = format!("{}::import:{}", input.path, name);
        let id = node_id(input.path, &qname);
        let mut n = Node::new(
            id,
            NodeKind::Import,
            name.to_string(),
            qname,
            input.path.to_string(),
            input.language,
            line,
            line,
            col,
            end_col,
            0,
        );
        n.signature = Some(whole.as_str().to_string());
        nodes.push(n);
    }

    Ok(ExtractResult { nodes })
}

fn file_component_node(input: &ExtractInput<'_>) -> Node {
    let stem = file_stem(input.path);
    let qname = format!("{}::{}", input.path, stem);
    let id = node_id(input.path, &qname);
    let end_line = input.source.bytes().filter(|&b| b == b'\n').count() as u32 + 1;
    Node::new(
        id,
        NodeKind::Component,
        stem,
        qname,
        input.path.to_string(),
        input.language,
        1,
        end_line,
        0,
        0,
        0,
    )
}

fn file_stem(path: &str) -> String {
    let fname = path.rsplit(['/', '\\']).next().unwrap_or(path);
    fname
        .strip_suffix(".liquid")
        .map(|s| s.to_string())
        .unwrap_or_else(|| fname.to_string())
}
