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
//!
//! ## Enrichment (v0.3.0)
//!
//! * Component node — `signature` is the first line of the template
//!   (e.g. a wrapping tag); `docstring` is the leading
//!   `{% comment %} … {% endcomment %}` block when present;
//!   `visibility` defaults to `Public`.
//! * Import nodes — `signature` already carries the literal include
//!   tag. `docstring` is populated from the immediately preceding
//!   `{% comment %}` block (when one appears on the line above), so a
//!   templating author's note next to an include is preserved.
//!
//! Liquid has no decorator / type-parameter concept; those fields are
//! intentionally left empty.

use crate::{node_id, ExtractInput, ExtractResult, Result};
use codegraph_core::{Node, NodeKind, Visibility};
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
        n.docstring = preceding_liquid_comment(input.source, whole.start());
        n.visibility = Some(Visibility::Public);
        nodes.push(n);
    }

    Ok(ExtractResult {
        nodes,
        ..Default::default()
    })
}

fn file_component_node(input: &ExtractInput<'_>) -> Node {
    let stem = file_stem(input.path);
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
    n.signature = first_nonempty_line(input.source);
    n.docstring = leading_liquid_comment(input.source);
    n.visibility = Some(Visibility::Public);
    n
}

/// First non-empty line of the file — gives downstream consumers a
/// glanceable "what does this template look like" hint.
fn first_nonempty_line(src: &str) -> Option<String> {
    src.lines()
        .map(|l| l.trim())
        .find(|l| !l.is_empty())
        .map(|s| s.to_string())
}

/// Top-of-file `{% comment %} … {% endcomment %}` block, with markers
/// stripped. Returns `None` if the file doesn't open with a comment.
fn leading_liquid_comment(src: &str) -> Option<String> {
    let re =
        Regex::new(r"(?is)\A\s*\{%-?\s*comment\s*-?%\}(.*?)\{%-?\s*endcomment\s*-?%\}").ok()?;
    re.captures(src)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().trim().to_string())
        .filter(|s| !s.is_empty())
}

/// The `{% comment %} … {% endcomment %}` immediately preceding the
/// byte offset `at`. We only return Some when the comment ends on the
/// line directly above the include — author-attached notes only,
/// no sweeping random earlier comments.
fn preceding_liquid_comment(src: &str, at: usize) -> Option<String> {
    let head = &src[..at];
    let re = Regex::new(r"(?is)\{%-?\s*comment\s*-?%\}(.*?)\{%-?\s*endcomment\s*-?%\}").ok()?;
    // Find the LAST endcomment that closes before `at`.
    let last = re.captures_iter(head).last()?;
    let whole = last.get(0)?;
    let between = &src[whole.end()..at];
    // Allow only whitespace + at most one newline between the comment
    // and the include tag.
    if !between.chars().all(|c| c.is_whitespace()) {
        return None;
    }
    if between.matches('\n').count() > 1 {
        return None;
    }
    let inner = last.get(1)?.as_str().trim();
    if inner.is_empty() {
        None
    } else {
        Some(inner.to_string())
    }
}

fn file_stem(path: &str) -> String {
    let fname = path.rsplit(['/', '\\']).next().unwrap_or(path);
    fname
        .strip_suffix(".liquid")
        .map(|s| s.to_string())
        .unwrap_or_else(|| fname.to_string())
}
