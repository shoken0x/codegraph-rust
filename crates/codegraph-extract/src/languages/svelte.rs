//! Svelte SFC extractor.
//!
//! Svelte files are multi-language (script + template + style). Rather than
//! adopting a Svelte grammar, we pluck the `<script>` block body via regex
//! and parse it through tree-sitter-typescript (the TS grammar is a JS
//! superset, so plain JS scripts parse fine). The component itself is
//! emitted as a `Component` node named after the file stem.
//!
//! Line-number handling: the regex captures the byte offset of the script
//! body inside the host file, which we convert to a line offset and pass
//! to `typescript::extract_fragment_into`. That shift is applied to every
//! emitted node so its lines line up with the original `.svelte` file.

use crate::{languages::typescript, node_id, ExtractInput, ExtractResult, Result};
use codegraph_core::{Node, NodeKind};
use regex::Regex;

pub fn extract(input: &ExtractInput<'_>) -> Result<ExtractResult> {
    let mut nodes = Vec::new();

    // Component node for the .svelte file itself.
    nodes.push(file_component_node(input, "svelte"));

    // <script> blocks (any attributes, including lang="ts").
    let re = Regex::new(r"(?is)<script\b[^>]*>(.*?)</script\s*>").unwrap();
    for cap in re.captures_iter(input.source) {
        let whole = cap.get(0).unwrap();
        let body = cap.get(1).unwrap();
        // line offset = number of newlines in source up to body start.
        let prefix = &input.source[..body.start()];
        let line_offset = prefix.bytes().filter(|&b| b == b'\n').count() as u32;
        let body_str = body.as_str();
        let _ = whole; // unused but kept for clarity
        typescript::extract_fragment_into(input, body_str, line_offset, &mut nodes)?;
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
