//! Spring (Java) route resolver.
//!
//! ## Heuristic
//!
//! Detection: any Java node whose source file contains
//! `@RestController` or `@Controller`.
//!
//! Resolution: scan candidate Java files for the standard mapping
//! annotations (`@GetMapping("/x")`, `@PostMapping(value = "/y")`,
//! `@RequestMapping("/z")`). For `@RequestMapping` we look for a
//! sibling `method = RequestMethod.<VERB>` clause; if missing, the
//! method defaults to `GET`.
//!
//! ## Caveat
//!
//! Source-text scanning is best-effort — see `mod.rs::read_source`.

use super::{emit_route_with_suffix, list_all_nodes, read_source, FrameworkResolver};
use codegraph_core::{Language, Node};
use codegraph_db::{Database, Result};
use regex::Regex;
use std::sync::OnceLock;

pub struct SpringResolver;

fn mapping_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r#"@(GetMapping|PostMapping|PutMapping|DeleteMapping|PatchMapping|RequestMapping)\(\s*(?:value\s*=\s*)?["']([^"']+)["']([^)]*)?\)"#,
        )
        .unwrap()
    })
}

fn request_method_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"RequestMethod\.(GET|POST|PUT|DELETE|PATCH)").unwrap())
}

fn is_java(n: &Node) -> bool {
    n.language == Language::Java
}

fn has_controller_marker(src: &str) -> bool {
    src.contains("@RestController") || src.contains("@Controller")
}

fn annotation_to_method(annotation: &str, tail: &str) -> &'static str {
    match annotation {
        "GetMapping" => "GET",
        "PostMapping" => "POST",
        "PutMapping" => "PUT",
        "DeleteMapping" => "DELETE",
        "PatchMapping" => "PATCH",
        "RequestMapping" => match request_method_re()
            .captures(tail)
            .and_then(|c| c.get(1).map(|m| m.as_str()))
        {
            Some("GET") => "GET",
            Some("POST") => "POST",
            Some("PUT") => "PUT",
            Some("DELETE") => "DELETE",
            Some("PATCH") => "PATCH",
            _ => "GET",
        },
        _ => "GET",
    }
}

impl FrameworkResolver for SpringResolver {
    fn name(&self) -> &'static str {
        "spring"
    }

    fn detect(&self, db: &Database) -> bool {
        let Ok(nodes) = list_all_nodes(db) else {
            return false;
        };
        nodes.iter().filter(|n| is_java(n)).any(|n| {
            read_source(&n.file_path)
                .map(|s| has_controller_marker(&s))
                .unwrap_or(false)
        })
    }

    fn resolve(&self, db: &Database) -> Result<usize> {
        let nodes = list_all_nodes(db)?;
        self.resolve_with_nodes(db, &nodes)
    }

    fn resolve_with_nodes(&self, db: &Database, nodes: &[Node]) -> Result<usize> {
        let mut written = 0usize;
        for n in nodes.iter().filter(|n| is_java(n)) {
            let Some(src) = read_source(&n.file_path) else {
                continue;
            };
            if !has_controller_marker(&src) {
                continue;
            }
            for (i, caps) in mapping_re().captures_iter(&src).enumerate() {
                let annotation = &caps[1];
                let path = &caps[2];
                let tail = caps.get(3).map(|m| m.as_str()).unwrap_or("");
                let method = annotation_to_method(annotation, tail);
                let suffix = format!("src-{i}");
                if emit_route_with_suffix(db, n, self.name(), method, path, &suffix)? {
                    written += 1;
                }
            }
        }
        Ok(written)
    }
}
