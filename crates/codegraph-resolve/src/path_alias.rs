//! TS/JS `tsconfig.json` path-alias resolution.
//!
//! Pure functions over a `serde_json::Value` — the caller owns file
//! I/O. Mirrors the v1 behaviour of `codegraph/src/resolution/path-aliases.ts`:
//!
//! - Reads `compilerOptions.paths` from a parsed JSON value.
//! - Supports the single `*` wildcard TS itself allows.
//! - Sorts patterns by specificity (longer prefix first, literal
//!   before wildcard) so the most specific alias wins.
//! - Returns the rewritten relative path (forward slashes), without
//!   touching the filesystem.
//!
//! Deliberately out of scope for v1: `extends` chains, Vite/webpack
//! configs, `baseUrl`-only redirection. We follow the TS reference's
//! "skip when there are no `paths`" rule.

use serde_json::Value;

/// One alias entry parsed from `compilerOptions.paths`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AliasPattern {
    /// Literal text before `*`, or the full pattern when no wildcard.
    pub prefix: String,
    /// Literal text after `*`, almost always empty.
    pub suffix: String,
    pub has_wildcard: bool,
    /// Replacement templates (tsconfig allows multiple targets,
    /// tried in priority order).
    pub replacements: Vec<String>,
}

/// Parsed alias map ready for [`PathAliases::apply`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PathAliases {
    pub patterns: Vec<AliasPattern>,
}

impl PathAliases {
    /// Parse `compilerOptions.paths` out of a `tsconfig.json` value.
    /// Returns an empty `PathAliases` when the field is missing or
    /// has no usable entries — callers can treat that as "no aliases"
    /// without a separate `Option`.
    pub fn from_tsconfig(value: &Value) -> Self {
        let paths = value
            .get("compilerOptions")
            .and_then(|c| c.get("paths"))
            .and_then(|p| p.as_object());

        let Some(paths) = paths else {
            return Self::default();
        };

        let mut patterns: Vec<AliasPattern> = Vec::new();
        for (pattern, targets) in paths {
            let Some(arr) = targets.as_array() else {
                continue;
            };
            let replacements: Vec<String> = arr
                .iter()
                .filter_map(|t| t.as_str().map(|s| s.to_string()))
                .collect();
            if replacements.is_empty() {
                continue;
            }
            let (prefix, suffix, has_wildcard) = split_wildcard(pattern);
            patterns.push(AliasPattern {
                prefix,
                suffix,
                has_wildcard,
                replacements,
            });
        }

        // Specificity sort: longer prefix first, then literal-before-
        // wildcard. Matches the TS reference and TypeScript's own
        // "most specific match wins" rule.
        patterns.sort_by(|a, b| {
            b.prefix
                .len()
                .cmp(&a.prefix.len())
                .then_with(|| a.has_wildcard.cmp(&b.has_wildcard))
        });

        Self { patterns }
    }

    /// Apply the alias map to an import specifier, returning every
    /// candidate replacement in tsconfig priority order. Returns an
    /// empty `Vec` when no pattern matches.
    pub fn apply(&self, import_path: &str) -> Vec<String> {
        for pat in &self.patterns {
            if !import_path.starts_with(&pat.prefix) {
                continue;
            }
            if !pat.suffix.is_empty() && !import_path.ends_with(&pat.suffix) {
                continue;
            }

            let captured = if pat.has_wildcard {
                &import_path[pat.prefix.len()..import_path.len() - pat.suffix.len()]
            } else if import_path != pat.prefix {
                continue;
            } else {
                ""
            };

            let mut out = Vec::with_capacity(pat.replacements.len());
            for target in &pat.replacements {
                let filled = if pat.has_wildcard {
                    target.replacen('*', captured, 1)
                } else {
                    target.clone()
                };
                out.push(filled.replace('\\', "/"));
            }
            return out;
        }
        Vec::new()
    }

    pub fn is_empty(&self) -> bool {
        self.patterns.is_empty()
    }
}

fn split_wildcard(pattern: &str) -> (String, String, bool) {
    match pattern.find('*') {
        None => (pattern.to_string(), String::new(), false),
        Some(i) => (pattern[..i].to_string(), pattern[i + 1..].to_string(), true),
    }
}
