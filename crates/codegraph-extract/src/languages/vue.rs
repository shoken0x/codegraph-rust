//! Vue SFC extractor.
//!
//! Same shape as the Svelte extractor: emit a `Component` node for the
//! file, then pull each `<script>` block (including `<script setup>`)
//! body and parse it via tree-sitter-typescript. Line numbers in emitted
//! script-derived nodes are shifted by the line offset of the `<script>`
//! body in the host `.vue` file.
//!
//! ## Enrichment (v0.3.0)
//!
//! In addition to bare structural nodes, the `Component` node now
//! carries:
//!
//! * `signature` — the `<template>` opening line, when present, so
//!   downstream consumers can see the component's render entry point
//!   at a glance.
//! * `docstring` — the immediately preceding HTML comment block
//!   (`<!-- … -->`) when one sits above the first SFC block.
//! * `visibility` — defaulted to `Public`; Vue SFCs have no notion of
//!   private/protected components.
//!
//! Script-derived nodes are enriched by the inner `typescript`
//! extractor, which already populates `docstring` / `signature` /
//! `decorators` / `visibility` / `type_parameters`.

use crate::{languages::typescript, node_id, ExtractInput, ExtractResult, Result};
use codegraph_core::{Node, NodeKind, Visibility};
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
    n.signature = template_signature(input.source);
    n.docstring = leading_html_comment(input.source);
    n.visibility = Some(Visibility::Public);
    n
}

/// First `<template …>` opening tag (without its body) — gives a stable
/// snapshot of the render entry point. Returns `None` when the SFC has
/// no `<template>`.
fn template_signature(src: &str) -> Option<String> {
    let re = Regex::new(r"(?is)<template\b[^>]*>").ok()?;
    re.find(src).map(|m| m.as_str().trim().to_string())
}

/// Top-of-file `<!-- … -->` HTML comment, if present, with the comment
/// markers stripped. Anchored to byte 0 modulo leading whitespace so we
/// don't sweep up arbitrary inline comments deep in the template.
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
