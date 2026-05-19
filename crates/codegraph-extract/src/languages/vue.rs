//! Vue SFC extractor.
//!
//! Same shape as the Svelte extractor: emit a `Component` node for the
//! file, then pull each `<script>` block (including `<script setup>`)
//! body and parse it via tree-sitter-typescript. Line numbers in emitted
//! script-derived nodes are shifted by the line offset of the `<script>`
//! body in the host `.vue` file.

use crate::{languages::typescript, node_id, ExtractInput, ExtractResult, Result};
use codegraph_core::{Node, NodeKind};
use regex::Regex;

pub fn extract(input: &ExtractInput<'_>) -> Result<ExtractResult> {
    let mut nodes = Vec::new();
    nodes.push(file_component_node(input, "vue"));

    let re = Regex::new(r"(?is)<script\b[^>]*>(.*?)</script\s*>").unwrap();
    for cap in re.captures_iter(input.source) {
        let body = cap.get(1).unwrap();
        let prefix = &input.source[..body.start()];
        let line_offset = prefix.bytes().filter(|&b| b == b'\n').count() as u32;
        typescript::extract_fragment_into(input, body.as_str(), line_offset, &mut nodes)?;
    }

    Ok(ExtractResult { nodes })
}

fn file_component_node(input: &ExtractInput<'_>, ext: &str) -> Node {
    let stem = file_stem(input.path, ext);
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

fn file_stem(path: &str, ext: &str) -> String {
    let fname = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let dot = format!(".{}", ext);
    fname
        .strip_suffix(&dot)
        .map(|s| s.to_string())
        .unwrap_or_else(|| fname.to_string())
}
