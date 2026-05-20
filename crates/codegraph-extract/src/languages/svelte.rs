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
//!
//! ## Enrichment (v0.3.0)
//!
//! The `Component` node now carries:
//!
//! * `signature` — the opening tag of the file's first `<script>` block
//!   (e.g. `<script lang="ts">`) so the component declaration is
//!   visible at a glance.
//! * `docstring` — the immediately preceding HTML comment block
//!   (`<!-- … -->`) when one sits at the top of the file.
//! * `visibility` — defaulted to `Public`; Svelte components have no
//!   notion of private/protected visibility.
//!
//! Script-derived nodes inherit the TypeScript extractor's enrichment
//! (`docstring`, `signature`, `decorators`, `visibility`,
//! `type_parameters`).

use crate::{languages::typescript, node_id, ExtractInput, ExtractResult, Result};
use codegraph_core::{Node, NodeKind, Visibility};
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

    Ok(ExtractResult {
        nodes,
        ..Default::default()
    })
}

fn file_component_node(input: &ExtractInput<'_>, ext: &str) -> Node {
    let stem = file_stem(input.path, ext);
    let qname = format!("{}::{}", input.path, stem);
    let id = node_id(input.path, &qname);
    let end_line = input.source.bytes().filter(|&b| b == b'\n').count() as u32 + 1;
    let mut n = Node::new(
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
    );
    n.signature = script_signature(input.source);
    n.docstring = leading_html_comment(input.source);
    n.visibility = Some(Visibility::Public);
    n
}

/// Opening `<script …>` tag for the first script block, or `None` if
/// the file has no scripts.
fn script_signature(src: &str) -> Option<String> {
    let re = Regex::new(r"(?is)<script\b[^>]*>").ok()?;
    re.find(src).map(|m| m.as_str().trim().to_string())
}

fn leading_html_comment(src: &str) -> Option<String> {
    let re = Regex::new(r"(?is)\A\s*<!--(.*?)-->").ok()?;
    re.captures(src)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().trim().to_string())
        .filter(|s| !s.is_empty())
}

fn file_stem(path: &str, ext: &str) -> String {
    let fname = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let dot = format!(".{}", ext);
    fname
        .strip_suffix(&dot)
        .map(|s| s.to_string())
        .unwrap_or_else(|| fname.to_string())
}
