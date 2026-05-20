//! Render a set of Nodes into agent-friendly markdown or JSON.

use codegraph_core::Node;
use std::collections::BTreeMap;
use std::fmt::Write;

pub fn format_markdown(task: &str, nodes: &[Node]) -> String {
    let mut out = String::new();
    writeln!(out, "# Context").unwrap();
    writeln!(out).unwrap();
    writeln!(out, "**Task:** {task}").unwrap();
    writeln!(out).unwrap();
    if nodes.is_empty() {
        writeln!(out, "_No matching nodes._").unwrap();
        return out;
    }
    let mut by_file: BTreeMap<&str, Vec<&Node>> = BTreeMap::new();
    for n in nodes {
        by_file.entry(n.file_path.as_str()).or_default().push(n);
    }
    for (path, group) in by_file {
        writeln!(out, "## {path}").unwrap();
        for n in group {
            let kind = serde_json::to_value(n.kind)
                .ok()
                .and_then(|v| v.as_str().map(str::to_string))
                .unwrap_or_default();
            // `id:` prefix is intentional: it gives Claude an obvious
            // handle to chain into codegraph_get_node / _callers /
            // _callees / _impact without re-grepping. The original
            // format dropped the id entirely, breaking the whole
            // graph-traversal workflow because Claude had nothing to
            // pass to those tools.
            writeln!(
                out,
                "- `{kind}` **{name}** — {path}:{line}  `id:{id}`",
                kind = kind,
                name = n.name,
                path = n.file_path,
                line = n.start_line,
                id = n.id,
            )
            .unwrap();
        }
        writeln!(out).unwrap();
    }
    out
}

pub fn format_json(task: &str, nodes: &[Node]) -> String {
    let v = serde_json::json!({ "task": task, "nodes": nodes });
    serde_json::to_string_pretty(&v).unwrap_or_else(|_| "{}".into())
}
