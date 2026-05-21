//! Model Context Protocol (MCP) server over JSON-RPC 2.0.
//!
//! Stateless: every request handled in isolation. Transport-agnostic — the
//! `serve_stdio` entry point loops over stdin lines, but `handle_raw` can
//! be driven from any byte stream (used by tests).

use codegraph_core::{EdgeKind, Node};
use codegraph_db::Database;
use codegraph_search::{search, ParsedQuery};
use serde_json::{json, Value};
use std::collections::{HashSet, VecDeque};
use std::fmt::Write as _;
use std::path::Path;
use std::sync::Mutex;
use thiserror::Error;

/// Hard cap on the number of nodes the explore output enumerates. Past
/// this point the markdown is too long to be useful — callers should
/// switch to `codegraph_impact` for the full set.
const EXPLORE_NODE_CAP: usize = 50;

const SERVER_NAME: &str = "codegraph";
const SERVER_VERSION: &str = env!("CARGO_PKG_VERSION");
const INSTRUCTIONS: &str = include_str!("../server-instructions.md");

#[derive(Debug, Error)]
pub enum McpError {
    #[error(transparent)]
    Db(#[from] codegraph_db::DbError),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, McpError>;

/// Registration mode for the MCP tool set.
///
/// v0.6.0 introduces a token-saving optimisation: instead of advertising
/// all 11 tools at session init (~605 setup tokens), advertise only
/// `codegraph_search` + a `codegraph_load_tier` opener (~130 tokens),
/// then re-advertise the rest on demand via the standard
/// `notifications/tools/list_changed` mechanism. We can only do this
/// when the client says it supports `tools.listChanged` — older clients
/// (and some less-conformant ones like Cursor / Codex / opencode at the
/// time of writing) get the static all-11 set as before, preserving
/// compatibility.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// All 11 tools registered up-front. The legacy / safe path.
    Static,
    /// Boot tier only at init; client must call `codegraph_load_tier`
    /// to enable graph / admin tools. Requires
    /// `capabilities.tools.listChanged=true` from the client.
    Dynamic,
}

/// Tool grouping for tiered registration. `Boot` is implicit and
/// always loaded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tier {
    Boot,
    Graph,
    Admin,
}

/// Per-session registration state. Independent of the database.
#[derive(Debug, Clone)]
pub struct TierState {
    pub mode: Mode,
    pub loaded: HashSet<Tier>,
}

impl TierState {
    fn new(mode: Mode) -> Self {
        let mut loaded = HashSet::new();
        loaded.insert(Tier::Boot);
        // In static mode every tier is loaded from the start; the mode
        // flag is what makes us suppress the `codegraph_load_tier`
        // opener in the tools/list output (it would be useless when
        // everything's already on).
        if matches!(mode, Mode::Static) {
            loaded.insert(Tier::Graph);
            loaded.insert(Tier::Admin);
        }
        Self { mode, loaded }
    }
}

pub struct McpServer {
    db: Mutex<Database>,
    state: Mutex<TierState>,
}

impl McpServer {
    /// Open the database with the default (Static) tier mode. Used by
    /// non-MCP callers (CLI debugging, in-process tests) where the
    /// negotiation step doesn't run.
    pub fn open<P: AsRef<Path>>(path: P) -> Result<Self> {
        Self::open_with_mode(path, Mode::Static)
    }

    /// Open with an explicit initial mode. The mode is mutated again by
    /// `initialize()` based on the client's reported capabilities, so
    /// passing `Static` here just means "act static until told
    /// otherwise" — exactly what the CLI wants.
    pub fn open_with_mode<P: AsRef<Path>>(path: P, mode: Mode) -> Result<Self> {
        Ok(Self {
            db: Mutex::new(Database::open(path)?),
            state: Mutex::new(TierState::new(mode)),
        })
    }

    /// Process one raw JSON-RPC message.
    ///
    /// Returns a vector of outbound NDJSON lines. The vector is empty
    /// when no reply is required:
    ///
    /// * notifications (no `id` field — JSON-RPC 2.0 forbids responding)
    /// * parse errors when we can't recover any id to echo back. The MCP
    ///   reference clients (Claude Desktop / Cursor) enforce `id: string |
    ///   number` via zod and reject `id: null` outright, so emitting a
    ///   parse-error frame with `id: null` poisons the channel. Logging
    ///   to stderr instead keeps the validator happy.
    ///
    /// v0.6.0: the return type became `Vec<String>` because a successful
    /// `codegraph_load_tier` call emits TWO lines — first the
    /// `notifications/tools/list_changed` notification (no id), then
    /// the regular tool-call response. Order matters: the client refetches
    /// `tools/list` on the notification, so it must arrive before the
    /// result that may itself reference one of the freshly-loaded tools.
    pub fn handle_raw(&self, line: &str) -> Result<Vec<String>> {
        let req: Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(e) => {
                eprintln!("codegraph: dropped unparseable JSON-RPC frame ({e})");
                return Ok(Vec::new());
            }
        };
        // No `id` field → JSON-RPC notification. Silently honour it (or
        // ignore unknown notifications) without writing a response back.
        let raw_id = req.get("id");
        if raw_id.is_none() || raw_id.is_some_and(|v| v.is_null()) {
            return Ok(Vec::new());
        }
        let id = raw_id.cloned().unwrap();
        let method = req.get("method").and_then(|m| m.as_str()).unwrap_or("");
        let params = req.get("params").cloned().unwrap_or_else(|| json!({}));
        let mut out: Vec<String> = Vec::new();
        match self.dispatch(method, params, &mut out) {
            Ok(result) => out.push(success_response(id, result)),
            Err(DispatchError::MethodNotFound) => {
                out.push(error_response(id, -32601, "method not found"))
            }
            Err(DispatchError::InvalidParams(msg)) => out.push(error_response(id, -32602, &msg)),
            Err(DispatchError::Internal(msg)) => out.push(error_response(id, -32603, &msg)),
        }
        Ok(out)
    }

    /// Back-compat shim — returns the LAST outbound frame, which for
    /// every method except `tools/call codegraph_load_tier` is the only
    /// frame. Tests that don't care about the notification keep using
    /// this; tests that DO care use `handle_raw` directly.
    pub fn handle_raw_one(&self, line: &str) -> Result<Option<String>> {
        let mut v = self.handle_raw(line)?;
        Ok(v.pop())
    }

    fn dispatch(
        &self,
        method: &str,
        params: Value,
        out: &mut Vec<String>,
    ) -> std::result::Result<Value, DispatchError> {
        match method {
            "initialize" => Ok(self.initialize(params)),
            "tools/list" => Ok(self.tools_list()),
            "tools/call" => self.tools_call(params, out),
            _ => Err(DispatchError::MethodNotFound),
        }
    }

    /// Inspect the client's reported capabilities and choose registration
    /// mode for the rest of the session.
    ///
    /// Branch rationale (read this if you ever wonder why we have two
    /// modes):
    ///
    /// * **Dynamic** (`capabilities.tools.listChanged == true`) — Claude
    ///   Desktop, Claude Code, and any client that implements the
    ///   standard MCP listChanged notification. We start with the
    ///   boot tier (`codegraph_search` + `codegraph_load_tier`) and let
    ///   the model expand on demand. Saves ~475 setup tokens for
    ///   search-only sessions.
    /// * **Static** (no `listChanged` capability, or it's false) — covers
    ///   Cursor / Codex / opencode and anything else we haven't
    ///   verified. Registers all 11 tools at init like v0.5.x did;
    ///   `codegraph_load_tier` is suppressed because it would be
    ///   useless and just adds clutter to the tool list.
    ///
    /// Tests and the CLI binary can also start the server in a fixed
    /// mode via `open_with_mode`, in which case the negotiation result
    /// here OVERRIDES the constructor's mode — the wire-level
    /// capability is the source of truth.
    fn initialize(&self, params: Value) -> Value {
        let supports_list_changed = params
            .get("capabilities")
            .and_then(|c| c.get("tools"))
            .and_then(|t| t.get("listChanged"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let mode = if supports_list_changed {
            Mode::Dynamic
        } else {
            Mode::Static
        };
        if let Ok(mut state) = self.state.lock() {
            *state = TierState::new(mode);
        }
        // Advertise listChanged ONLY when we'll actually use it; some
        // clients (zod-validated ones) treat unexpected capability keys
        // as schema violations.
        let server_caps = if matches!(mode, Mode::Dynamic) {
            json!({ "tools": { "listChanged": true } })
        } else {
            json!({ "tools": {} })
        };
        json!({
            "protocolVersion": "2024-11-05",
            "capabilities": server_caps,
            "serverInfo": { "name": SERVER_NAME, "version": SERVER_VERSION },
            "instructions": INSTRUCTIONS,
        })
    }

    fn tools_call(
        &self,
        params: Value,
        out: &mut Vec<String>,
    ) -> std::result::Result<Value, DispatchError> {
        let name = params
            .get("name")
            .and_then(|v| v.as_str())
            .ok_or_else(|| DispatchError::InvalidParams("missing tool name".into()))?
            .to_string();
        let args = params
            .get("arguments")
            .cloned()
            .unwrap_or_else(|| json!({}));
        // `codegraph_load_tier` is special: it mutates server state AND
        // must emit a `notifications/tools/list_changed` line BEFORE
        // its result, so the client refetches tools/list (and sees the
        // newly-loaded tools) before Claude tries to use any of them.
        if name == "codegraph_load_tier" {
            let text = self.tool_load_tier(args, out)?;
            return Ok(json!({
                "content": [{ "type": "text", "text": text }],
                "isError": false,
            }));
        }
        let text = match name.as_str() {
            "codegraph_search" => self.tool_search(args)?,
            "codegraph_get_node" => self.tool_get_node(args)?,
            "codegraph_callers" => self.tool_callers(args)?,
            "codegraph_callees" => self.tool_callees(args)?,
            "codegraph_impact" => self.tool_impact(args)?,
            "codegraph_status" => self.tool_status(args)?,
            "codegraph_files" => self.tool_files(args)?,
            "codegraph_resolve" => self.tool_resolve(args)?,
            "codegraph_languages" => self.tool_languages(args)?,
            "codegraph_context" => self.tool_context(args)?,
            "codegraph_explore" => self.tool_explore(args)?,
            other => {
                return Err(DispatchError::InvalidParams(format!(
                    "unknown tool: {other}"
                )))
            }
        };
        Ok(json!({
            "content": [{ "type": "text", "text": text }],
            "isError": false,
        }))
    }

    /// Load one or more tool tiers into the session. Args: `{ tier:
    /// "graph" | "admin" | "all" }`. Idempotent — re-loading a tier
    /// that's already on just reports the current state.
    ///
    /// Emits a `notifications/tools/list_changed` frame into `out`
    /// when (and only when) the loaded set actually changed, so the
    /// client knows to re-fetch tools/list.
    fn tool_load_tier(
        &self,
        args: Value,
        out: &mut Vec<String>,
    ) -> std::result::Result<String, DispatchError> {
        let tier = args
            .get("tier")
            .and_then(|v| v.as_str())
            .ok_or_else(|| DispatchError::InvalidParams("missing `tier` argument".into()))?;
        let to_load: &[Tier] = match tier {
            "graph" => &[Tier::Graph],
            "admin" => &[Tier::Admin],
            "all" => &[Tier::Graph, Tier::Admin],
            other => {
                return Err(DispatchError::InvalidParams(format!(
                    "unknown tier: `{other}` — expected `graph`, `admin`, or `all`"
                )))
            }
        };
        let mut state = self
            .state
            .lock()
            .map_err(|_| DispatchError::Internal("state lock".into()))?;
        let mut newly_loaded: Vec<Tier> = Vec::new();
        for t in to_load {
            if state.loaded.insert(*t) {
                newly_loaded.push(*t);
            }
        }
        let summary = if newly_loaded.is_empty() {
            format!("tier `{tier}` already loaded; no change")
        } else {
            // Snapshot the now-visible tool list so the caller knows
            // what's available without a second tools/list round-trip.
            let tools = tools_for_state(&state);
            let names: Vec<&str> = tools
                .iter()
                .filter_map(|t| t.get("name").and_then(|n| n.as_str()))
                .collect();
            format!(
                "loaded tier `{tier}`; tools now available: {}",
                names.join(", ")
            )
        };
        // Drop the lock before pushing the notification so a future
        // reader (tools/list on the next request) isn't held up.
        drop(state);
        if !newly_loaded.is_empty() {
            out.push(list_changed_notification());
        }
        Ok(summary)
    }

    fn tool_search(&self, args: Value) -> std::result::Result<String, DispatchError> {
        let query = args.get("query").and_then(|v| v.as_str()).unwrap_or("");
        let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(20) as usize;
        let parsed = ParsedQuery::parse(query);
        let db = self
            .db
            .lock()
            .map_err(|_| DispatchError::Internal("lock".into()))?;
        // Fetch one more than we'll show, so we know whether to tell
        // the caller "there are more — bump the limit".
        let mut nodes =
            search(&db, &parsed, limit + 1).map_err(|e| DispatchError::Internal(e.to_string()))?;
        let has_more = nodes.len() > limit;
        nodes.truncate(limit);
        let mut out = codegraph_context::format_markdown(query, &nodes);
        if has_more {
            out.push_str(&format!(
                "\n_showing {} matches; more available — re-run with `limit: {}` for the next page._\n",
                nodes.len(),
                limit * 2
            ));
        }
        Ok(out)
    }

    fn tool_get_node(&self, args: Value) -> std::result::Result<String, DispatchError> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| DispatchError::InvalidParams("missing id".into()))?;
        let db = self
            .db
            .lock()
            .map_err(|_| DispatchError::Internal("lock".into()))?;
        // Try exact match first (the chained-from-search common case
        // hits this every time).
        if let Some(n) = db
            .get_node(id)
            .map_err(|e| DispatchError::Internal(e.to_string()))?
        {
            return Ok(serde_json::to_string_pretty(&n).unwrap_or_default());
        }
        // v0.2.5: accept id prefix (>=4 chars) so humans can paste the
        // short hex visible in search output without retyping all 16
        // chars. <4 stays "not found" to avoid accidental matches on
        // single digits / letters.
        if id.len() >= 4 {
            let candidates = db
                .find_nodes_by_id_prefix(id, 5)
                .map_err(|e| DispatchError::Internal(e.to_string()))?;
            match candidates.len() {
                0 => {}
                1 => return Ok(serde_json::to_string_pretty(&candidates[0]).unwrap_or_default()),
                _ => {
                    let mut msg = format!(
                        "ambiguous id prefix '{id}' — {} matches:\n",
                        candidates.len()
                    );
                    for n in &candidates {
                        msg.push_str(&format!(
                            "  {} ({}) — {}:{}\n",
                            n.id, n.name, n.file_path, n.start_line
                        ));
                    }
                    return Ok(msg);
                }
            }
        }
        Ok(format!("node not found: {id}"))
    }

    fn tool_callers(&self, args: Value) -> std::result::Result<String, DispatchError> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| DispatchError::InvalidParams("missing id".into()))?;
        let db = self
            .db
            .lock()
            .map_err(|_| DispatchError::Internal("lock".into()))?;
        // Disambiguate "no callers" from "node doesn't exist". v0.2.3
        // returned a bare empty string for both, which silently looked
        // like a successful empty result.
        let node = db
            .get_node(id)
            .map_err(|e| DispatchError::Internal(e.to_string()))?;
        if node.is_none() {
            return Ok(format!("node not found: {id}"));
        }
        let q = codegraph_graph::GraphQuery::new(&db);
        let ids = q
            .callers(id)
            .map_err(|e| DispatchError::Internal(e.to_string()))?;
        if ids.is_empty() {
            return Ok(format!("no callers for {id}"));
        }
        Ok(ids.join("\n"))
    }

    fn tool_callees(&self, args: Value) -> std::result::Result<String, DispatchError> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| DispatchError::InvalidParams("missing id".into()))?;
        let db = self
            .db
            .lock()
            .map_err(|_| DispatchError::Internal("lock".into()))?;
        let node = db
            .get_node(id)
            .map_err(|e| DispatchError::Internal(e.to_string()))?;
        if node.is_none() {
            return Ok(format!("node not found: {id}"));
        }
        let q = codegraph_graph::GraphQuery::new(&db);
        let ids = q
            .callees(id)
            .map_err(|e| DispatchError::Internal(e.to_string()))?;
        if ids.is_empty() {
            return Ok(format!("no callees for {id}"));
        }
        Ok(ids.join("\n"))
    }

    fn tool_impact(&self, args: Value) -> std::result::Result<String, DispatchError> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| DispatchError::InvalidParams("missing id".into()))?;
        let depth = args.get("depth").and_then(|v| v.as_u64()).unwrap_or(5) as usize;
        let db = self
            .db
            .lock()
            .map_err(|_| DispatchError::Internal("lock".into()))?;
        let node = db
            .get_node(id)
            .map_err(|e| DispatchError::Internal(e.to_string()))?;
        if node.is_none() {
            return Ok(format!("node not found: {id}"));
        }
        let q = codegraph_graph::GraphQuery::new(&db);
        let ids = q
            .impact_radius(id, depth)
            .map_err(|e| DispatchError::Internal(e.to_string()))?;
        Ok(format!(
            "impact (depth={depth}): {} nodes\n{}",
            ids.len(),
            ids.join("\n")
        ))
    }

    fn tool_status(&self, _args: Value) -> std::result::Result<String, DispatchError> {
        let db = self
            .db
            .lock()
            .map_err(|_| DispatchError::Internal("lock".into()))?;
        let files = db
            .distinct_file_paths()
            .map_err(|e| DispatchError::Internal(e.to_string()))?
            .len();
        let nodes = db
            .node_count()
            .map_err(|e| DispatchError::Internal(e.to_string()))?;
        let edges = db
            .edge_count()
            .map_err(|e| DispatchError::Internal(e.to_string()))?;
        // Break edges out per kind so callers can see at a glance whether
        // _callers / _impact / _explore will return anything. v0.3.1 had
        // `edges: 252` with no hint that `_callers` would be empty
        // because all 252 were `imports` / `references`.
        let by_kind = db
            .edge_count_by_kind()
            .map_err(|e| DispatchError::Internal(e.to_string()))?;
        let mut out = format!("files: {files}\nnodes: {nodes}\nedges: {edges}");
        if !by_kind.is_empty() {
            for (k, c) in by_kind {
                out.push_str(&format!("\n  {k}: {c}"));
            }
        }
        Ok(out)
    }

    fn tool_languages(&self, _args: Value) -> std::result::Result<String, DispatchError> {
        let db = self
            .db
            .lock()
            .map_err(|_| DispatchError::Internal("lock".into()))?;
        let files = db
            .distinct_file_paths()
            .map_err(|e| DispatchError::Internal(e.to_string()))?;
        let mut counts: std::collections::BTreeMap<String, usize> = Default::default();
        for f in &files {
            let ext = std::path::Path::new(f)
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or("(none)");
            *counts.entry(ext.to_string()).or_insert(0) += 1;
        }
        let mut lines: Vec<String> = counts
            .iter()
            .map(|(ext, n)| format!("{ext:<10} {n}"))
            .collect();
        lines.sort();
        Ok(lines.join("\n"))
    }

    fn tool_resolve(&self, _args: Value) -> std::result::Result<String, DispatchError> {
        let db = self
            .db
            .lock()
            .map_err(|_| DispatchError::Internal("lock".into()))?;
        let import_edges = codegraph_resolve::resolve_imports(&db)
            .map_err(|e| DispatchError::Internal(e.to_string()))?;
        let call_edges = codegraph_resolve::resolve_calls(&db)
            .map_err(|e| DispatchError::Internal(e.to_string()))?;
        let inheritance_edges = codegraph_resolve::resolve_inheritance(&db)
            .map_err(|e| DispatchError::Internal(e.to_string()))?;
        let mut lines = vec![
            format!("imports: {import_edges} edges"),
            format!("calls: {call_edges} edges"),
            format!("inheritance: {inheritance_edges} edges"),
        ];
        // List every known framework with its status, not just the
        // ones that matched. Users couldn't tell whether a missing
        // framework meant "no marker file" or "we don't support it".
        let mut matched: Vec<String> = Vec::new();
        let mut skipped: Vec<String> = Vec::new();
        // v0.4.0 G: fetch the wide FTS5 node snapshot once and share it
        // across every resolver instead of re-running the prefix-
        // disjunction scan 15× per pass.
        let all_nodes = codegraph_resolve::frameworks::list_all_nodes(&db)
            .map_err(|e| DispatchError::Internal(e.to_string()))?;
        for fw in codegraph_resolve::all_frameworks() {
            if fw.detect(&db) {
                let n = fw
                    .resolve_with_nodes(&db, &all_nodes)
                    .map_err(|e| DispatchError::Internal(e.to_string()))?;
                matched.push(format!("  {} → {n} route edges", fw.name()));
            } else {
                skipped.push(fw.name().to_string());
            }
        }
        lines.push(format!(
            "frameworks: {} matched, {} skipped (no marker)",
            matched.len(),
            skipped.len()
        ));
        lines.extend(matched);
        if !skipped.is_empty() {
            lines.push(format!("skipped: {}", skipped.join(", ")));
        }
        Ok(lines.join("\n"))
    }

    fn tool_files(&self, args: Value) -> std::result::Result<String, DispatchError> {
        let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(500) as usize;
        let lang_filter = args
            .get("lang")
            .and_then(|v| v.as_str())
            .map(canonical_lang_ext);
        let pattern = args.get("pattern").and_then(|v| v.as_str()).unwrap_or("");
        let db = self
            .db
            .lock()
            .map_err(|_| DispatchError::Internal("lock".into()))?;
        let files = db
            .distinct_file_paths()
            .map_err(|e| DispatchError::Internal(e.to_string()))?;
        let filtered: Vec<String> = files
            .into_iter()
            .filter(|p| {
                lang_filter
                    .as_deref()
                    .map(|ext| {
                        std::path::Path::new(p)
                            .extension()
                            .and_then(|s| s.to_str())
                            .map(|e| e.eq_ignore_ascii_case(ext))
                            .unwrap_or(false)
                    })
                    .unwrap_or(true)
            })
            .filter(|p| pattern.is_empty() || p.contains(pattern))
            .take(limit)
            .collect();
        Ok(filtered.join("\n"))
    }

    fn tool_context(&self, args: Value) -> std::result::Result<String, DispatchError> {
        let task = args.get("task").and_then(|v| v.as_str()).unwrap_or("");
        let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(20) as usize;
        // `context` takes natural-language task descriptions ("refactor
        // handle_raw in mcp lib"). Feeding that whole phrase straight
        // to FTS5 returns "no matches" because FTS does phrase / AND
        // matching by default. Tokenise: keep identifier-like words,
        // drop English stopwords, OR-join into an FTS5 disjunction so
        // any keyword can match.
        let fts_query = tokenize_task(task);
        let parsed = ParsedQuery::parse(&fts_query);
        let db = self
            .db
            .lock()
            .map_err(|_| DispatchError::Internal("lock".into()))?;
        let mut nodes =
            search(&db, &parsed, limit + 1).map_err(|e| DispatchError::Internal(e.to_string()))?;
        let has_more = nodes.len() > limit;
        nodes.truncate(limit);
        let mut out = codegraph_context::format_markdown(task, &nodes);
        if has_more {
            out.push_str(&format!(
                "\n_showing {} matches; more available — re-run with `limit: {}` for the next page._\n",
                nodes.len(),
                limit * 2
            ));
        }
        Ok(out)
    }

    /// Show a starting node together with its direct neighbourhood
    /// (callers, callees, imports, extends, implements) as a single
    /// markdown block. Caller passes EITHER `id` (full id or >=4-char
    /// prefix, like `codegraph_get_node`) OR `query` (resolved to the
    /// top search hit). With `depth > 1` we transitively follow
    /// callers + callees up to `EXPLORE_NODE_CAP` nodes.
    fn tool_explore(&self, args: Value) -> std::result::Result<String, DispatchError> {
        // Reject empty-string id/query so `{ "id": "" }` doesn't render
        // `node not found: ` with a blank target. Treat empty strings as
        // "argument absent" rather than "argument present but blank".
        let id_arg = args
            .get("id")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty());
        let query_arg = args
            .get("query")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty());
        let depth = args
            .get("depth")
            .and_then(|v| v.as_u64())
            .unwrap_or(1)
            .max(1) as usize;

        if id_arg.is_some() && query_arg.is_some() {
            return Err(DispatchError::InvalidParams(
                "pass exactly one of `id` or `query`".into(),
            ));
        }

        let db = self
            .db
            .lock()
            .map_err(|_| DispatchError::Internal("lock".into()))?;

        let start: Node = if let Some(id) = id_arg {
            match resolve_node_by_id_or_prefix(&db, id)? {
                Some(n) => n,
                None => return Ok(format!("node not found: {id}")),
            }
        } else if let Some(q) = query_arg {
            let parsed = ParsedQuery::parse(q);
            let mut hits =
                search(&db, &parsed, 1).map_err(|e| DispatchError::Internal(e.to_string()))?;
            if hits.is_empty() {
                return Ok(format!("no node matches query: {q}"));
            }
            hits.remove(0)
        } else {
            return Err(DispatchError::InvalidParams(
                "missing `id` or `query`".into(),
            ));
        };

        let graph = codegraph_graph::GraphQuery::new(&db);

        // Direct neighbourhood of the start node.
        let mut callers = graph
            .callers(&start.id)
            .map_err(|e| DispatchError::Internal(e.to_string()))?;
        let mut callees = graph
            .callees(&start.id)
            .map_err(|e| DispatchError::Internal(e.to_string()))?;

        // Outgoing edges partition: imports / extends / implements /
        // calls (calls feed the callees-confidence map only — callees
        // themselves are computed via GraphQuery for now).
        let out_edges = db
            .edges_from(&start.id)
            .map_err(|e| DispatchError::Internal(e.to_string()))?;
        let mut imports: Vec<String> = Vec::new();
        let mut extends: Vec<String> = Vec::new();
        let mut implements: Vec<String> = Vec::new();
        // Map of neighbour-id → confidence label (`high`/`medium`/`low`)
        // pulled from the edge metadata the resolvers stamp on every
        // edge. Used to annotate low-confidence rows in the markdown
        // output so Claude (or any client) can tell a same-directory
        // exact-name match apart from a "this name appears somewhere"
        // guess. v0.3.4 R9-lite — sets the seam for future LSP-backed
        // `confidence: exact`.
        let mut confidence: std::collections::HashMap<String, String> =
            std::collections::HashMap::new();
        for e in out_edges {
            if let Some(meta) = &e.metadata {
                if let Some(label) = meta.get("confidence").and_then(|v| v.as_str()) {
                    confidence.insert(e.target.clone(), label.to_string());
                }
            }
            match e.kind {
                EdgeKind::Imports => imports.push(e.target),
                EdgeKind::Extends => extends.push(e.target),
                EdgeKind::Implements => implements.push(e.target),
                _ => {}
            }
        }
        // Cap each out-edge section to EXPLORE_NODE_CAP so a node with
        // hundreds of imports doesn't blow the markdown size.
        let imports_total = imports.len();
        let extends_total = extends.len();
        let implements_total = implements.len();
        imports.truncate(EXPLORE_NODE_CAP);
        extends.truncate(EXPLORE_NODE_CAP);
        implements.truncate(EXPLORE_NODE_CAP);
        let out_truncated = imports_total > imports.len()
            || extends_total > extends.len()
            || implements_total > implements.len();

        // Optional transitive expansion (depth > 1): walk callers and
        // callees BFS-style and merge the discovered ids into the
        // direct lists. Cap total nodes across all sections so the
        // markdown stays readable.
        let mut truncated = false;
        if depth > 1 {
            let mut seen: HashSet<String> = HashSet::new();
            seen.insert(start.id.clone());
            for id in callers.iter().chain(callees.iter()) {
                seen.insert(id.clone());
            }

            // Expand callers transitively (callers-of-callers).
            let mut frontier: VecDeque<(String, usize)> =
                callers.iter().cloned().map(|id| (id, 1)).collect();
            while let Some((id, d)) = frontier.pop_front() {
                if d >= depth {
                    continue;
                }
                let next = graph
                    .callers(&id)
                    .map_err(|e| DispatchError::Internal(e.to_string()))?;
                for n in next {
                    if seen.insert(n.clone()) {
                        if callers.len() + callees.len() >= EXPLORE_NODE_CAP {
                            truncated = true;
                            break;
                        }
                        callers.push(n.clone());
                        frontier.push_back((n, d + 1));
                    }
                }
                if truncated {
                    break;
                }
            }

            // Expand callees transitively (callees-of-callees).
            if !truncated {
                let mut frontier: VecDeque<(String, usize)> =
                    callees.iter().cloned().map(|id| (id, 1)).collect();
                while let Some((id, d)) = frontier.pop_front() {
                    if d >= depth {
                        continue;
                    }
                    let next = graph
                        .callees(&id)
                        .map_err(|e| DispatchError::Internal(e.to_string()))?;
                    for n in next {
                        if seen.insert(n.clone()) {
                            if callers.len() + callees.len() >= EXPLORE_NODE_CAP {
                                truncated = true;
                                break;
                            }
                            callees.push(n.clone());
                            frontier.push_back((n, d + 1));
                        }
                    }
                    if truncated {
                        break;
                    }
                }
            }
        }

        let md = render_explore(
            &db,
            &start,
            &callers,
            &callees,
            &imports,
            &extends,
            &implements,
            truncated || out_truncated,
            &confidence,
        )
        .map_err(|e| DispatchError::Internal(e.to_string()))?;
        Ok(md)
    }

    /// Loop forever reading newline-delimited JSON-RPC from stdin,
    /// writing one response line per request.
    pub fn serve_stdio(&self) -> Result<()> {
        use std::io::{BufRead, Write};
        let stdin = std::io::stdin();
        let stdout = std::io::stdout();
        let mut out = stdout.lock();
        for line in stdin.lock().lines() {
            let line = line?;
            if line.trim().is_empty() {
                continue;
            }
            // v0.6.0: one request may produce multiple outbound frames
            // (e.g. `codegraph_load_tier` emits a list_changed
            // notification BEFORE its result). NDJSON tolerates that
            // — each line is a self-contained JSON-RPC message.
            let frames = self.handle_raw(&line)?;
            for frame in frames {
                writeln!(out, "{frame}")?;
            }
            out.flush()?;
            // Empty vec means "no response required" (notification or
            // unparseable frame) — keep the loop alive without writing
            // to stdout.
        }
        Ok(())
    }
}

/// Look up a node by exact id, falling back to a >=4-char id-prefix
/// match (same rules as `codegraph_get_node`). Returns `None` if no
/// node matches or the prefix is ambiguous (the caller surfaces a
/// generic "not found" — exploring an ambiguous prefix is rare enough
/// that we don't need to list candidates here).
fn resolve_node_by_id_or_prefix(
    db: &Database,
    id: &str,
) -> std::result::Result<Option<Node>, DispatchError> {
    if let Some(n) = db
        .get_node(id)
        .map_err(|e| DispatchError::Internal(e.to_string()))?
    {
        return Ok(Some(n));
    }
    if id.len() >= 4 {
        let mut candidates = db
            .find_nodes_by_id_prefix(id, 2)
            .map_err(|e| DispatchError::Internal(e.to_string()))?;
        if candidates.len() == 1 {
            return Ok(Some(candidates.remove(0)));
        }
    }
    Ok(None)
}

/// Render `kind` (a NodeKind) back to its wire string (snake_case) for
/// markdown output. Uses serde so we don't drift from the canonical
/// representation in `codegraph_core`.
fn kind_str(n: &Node) -> String {
    serde_json::to_value(n.kind)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default()
}

/// Format a list of neighbour ids as `- kind name — file:line  id:<id>`
/// markdown bullets, skipping ids that aren't in the DB (stale edges).
/// Output mirrors `codegraph_search` rows so a human eyeballing both
/// outputs sees the same shape.
fn format_neighbour_lines(
    db: &Database,
    ids: &[String],
    confidence: &std::collections::HashMap<String, String>,
) -> std::result::Result<String, DbErrorMsg> {
    let mut out = String::new();
    for id in ids {
        // Append a ` ⚠ low confidence` marker when the edge's
        // confidence label is "low" — these are name-matched without
        // any path-proximity signal, so Claude should treat them as a
        // hint rather than a confirmed link. "medium" / "high" /
        // unknown stay unmarked to keep the common case clean.
        let conf_suffix = match confidence.get(id).map(String::as_str) {
            Some("low") => "  ⚠ low confidence",
            _ => "",
        };
        match db.get_node(id).map_err(|e| DbErrorMsg(e.to_string()))? {
            Some(n) => {
                let _ = writeln!(
                    out,
                    "- `{kind}` **{name}** — {path}:{line}  `id:{id}`{conf}",
                    kind = kind_str(&n),
                    name = n.name,
                    path = n.file_path,
                    line = n.start_line,
                    id = n.id,
                    conf = conf_suffix,
                );
            }
            None => {
                // Edge points at an unresolved import or external symbol —
                // we have the id but no full node row. Still emit it so
                // callers can chain.
                let _ = writeln!(out, "- _unresolved_ — `id:{id}`{conf_suffix}");
            }
        }
    }
    Ok(out)
}

/// Render the full explore markdown block. Empty neighbourhood sections
/// are omitted (no `## Callers (0)` lines).
#[allow(clippy::too_many_arguments)]
fn render_explore(
    db: &Database,
    start: &Node,
    callers: &[String],
    callees: &[String],
    imports: &[String],
    extends: &[String],
    implements: &[String],
    truncated: bool,
    confidence: &std::collections::HashMap<String, String>,
) -> std::result::Result<String, DbErrorMsg> {
    let mut out = String::new();
    writeln!(out, "# Explore: {} ({})", start.name, kind_str(start)).ok();
    writeln!(out, "{}:{}", start.file_path, start.start_line).ok();
    writeln!(out).ok();
    if let Some(sig) = &start.signature {
        writeln!(out, "{sig}").ok();
    }
    if let Some(doc) = &start.docstring {
        writeln!(out, "{doc}").ok();
    }

    let sections: [(&str, &[String]); 5] = [
        ("Callers", callers),
        ("Callees", callees),
        ("Imports", imports),
        ("Extends", extends),
        ("Implements", implements),
    ];
    for (label, ids) in sections {
        if ids.is_empty() {
            continue;
        }
        writeln!(out).ok();
        writeln!(out, "## {label} ({})", ids.len()).ok();
        out.push_str(&format_neighbour_lines(db, ids, confidence)?);
    }
    if truncated {
        writeln!(out).ok();
        writeln!(
            out,
            "_…more nodes truncated; raise depth or use codegraph_impact for the full set._"
        )
        .ok();
    }
    Ok(out)
}

/// Tiny wrapper so `format_neighbour_lines` / `render_explore` can
/// propagate db errors without dragging the `DispatchError` shape into
/// pure formatting helpers.
struct DbErrorMsg(String);

impl std::fmt::Display for DbErrorMsg {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl McpServer {
    fn tools_list(&self) -> Value {
        let state = self.state.lock().expect("state lock");
        json!({ "tools": tools_for_state(&state) })
    }
}

/// Definition for every tool we know about, tagged with the tier that
/// gates it. The master list is the source of truth; `tools_for_state`
/// filters it.
fn all_tool_defs() -> Vec<(Tier, Value)> {
    vec![
        (
            Tier::Boot,
            json!({
                "name": "codegraph_search",
                "description": "FTS5 search; supports kind: / lang: filters.",
                "inputSchema": { "type": "object", "properties": { "query": {"type": "string"}, "limit": {"type": "integer"} }, "required": ["query"] }
            }),
        ),
        (
            Tier::Graph,
            json!({
                "name": "codegraph_get_node",
                "description": "Fetch a single node by id.",
                "inputSchema": { "type": "object", "properties": { "id": {"type": "string"} }, "required": ["id"] }
            }),
        ),
        (
            Tier::Graph,
            json!({
                "name": "codegraph_callers",
                "description": "Direct callers of a node id.",
                "inputSchema": { "type": "object", "properties": { "id": {"type": "string"} }, "required": ["id"] }
            }),
        ),
        (
            Tier::Graph,
            json!({
                "name": "codegraph_callees",
                "description": "Direct callees of a node id.",
                "inputSchema": { "type": "object", "properties": { "id": {"type": "string"} }, "required": ["id"] }
            }),
        ),
        (
            Tier::Graph,
            json!({
                "name": "codegraph_impact",
                "description": "Transitive callers of a node id within depth (BFS).",
                "inputSchema": { "type": "object", "properties": { "id": {"type": "string"}, "depth": {"type": "integer"} }, "required": ["id"] }
            }),
        ),
        (
            Tier::Graph,
            json!({
                "name": "codegraph_explore",
                "description": "Show a node plus its direct neighbourhood (callers, callees, imports, extends, implements) as one markdown block.",
                "inputSchema": { "type": "object", "properties": { "id": {"type": "string"}, "query": {"type": "string"}, "depth": {"type": "integer"} }}
            }),
        ),
        (
            Tier::Admin,
            json!({
                "name": "codegraph_status",
                "description": "Print DB stats: file / node / edge counts.",
                "inputSchema": { "type": "object", "properties": {} }
            }),
        ),
        (
            Tier::Admin,
            json!({
                "name": "codegraph_files",
                "description": "List distinct file paths in the index. Optional `lang` (e.g. \"rs\", \"py\") and `pattern` (substring) filters.",
                "inputSchema": { "type": "object", "properties": { "limit": {"type": "integer"}, "lang": {"type": "string"}, "pattern": {"type": "string"} }}
            }),
        ),
        (
            Tier::Admin,
            json!({
                "name": "codegraph_resolve",
                "description": "Run import + framework resolution. Returns edge count summary.",
                "inputSchema": { "type": "object", "properties": {} }
            }),
        ),
        (
            Tier::Admin,
            json!({
                "name": "codegraph_languages",
                "description": "Breakdown of indexed files by extension.",
                "inputSchema": { "type": "object", "properties": {} }
            }),
        ),
        (
            Tier::Admin,
            json!({
                "name": "codegraph_context",
                "description": "Build a markdown context block for a task.",
                "inputSchema": { "type": "object", "properties": { "task": {"type": "string"}, "limit": {"type": "integer"} }, "required": ["task"] }
            }),
        ),
    ]
}

fn load_tier_tool_def() -> Value {
    json!({
        "name": "codegraph_load_tier",
        "description": "Enable additional codegraph tools for this session. `tier` is `graph` (callers/callees/impact/explore/get_node), `admin` (status/files/resolve/languages/context), or `all`. Idempotent.",
        "inputSchema": {
            "type": "object",
            "properties": { "tier": { "type": "string", "enum": ["graph", "admin", "all"] } },
            "required": ["tier"]
        }
    })
}

/// Filter the master tool list by which tiers are loaded. In dynamic
/// mode we prepend the `codegraph_load_tier` opener so the client can
/// expand on demand; in static mode every tier is already on, so the
/// opener would be dead weight and we suppress it.
fn tools_for_state(state: &TierState) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    for (tier, def) in all_tool_defs() {
        if state.loaded.contains(&tier) {
            out.push(def);
        }
    }
    if matches!(state.mode, Mode::Dynamic) {
        out.push(load_tier_tool_def());
    }
    out
}

fn list_changed_notification() -> String {
    json!({
        "jsonrpc": "2.0",
        "method": "notifications/tools/list_changed"
    })
    .to_string()
}

enum DispatchError {
    MethodNotFound,
    InvalidParams(String),
    Internal(String),
}

fn success_response(id: Value, result: Value) -> String {
    json!({ "jsonrpc": "2.0", "id": id, "result": result }).to_string()
}

fn error_response(id: Value, code: i64, message: &str) -> String {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } }).to_string()
}

/// Map a user-supplied language label (`rs`, `rust`, `python`, `py`) to
/// the file extension the index uses, so `codegraph_files lang: "rs"`
/// and `lang: "rust"` both match `.rs` files.
fn canonical_lang_ext(s: &str) -> String {
    match s.to_ascii_lowercase().as_str() {
        "rust" => "rs".into(),
        "python" => "py".into(),
        "typescript" => "ts".into(),
        "javascript" => "js".into(),
        "csharp" => "cs".into(),
        "kotlin" => "kt".into(),
        "ruby" => "rb".into(),
        "cpp" | "c++" => "cpp".into(),
        other => other.to_string(),
    }
}

/// `true` if `token` looks like a programming identifier:
/// contains an underscore, a non-leading uppercase letter (camelCase),
/// or is all-caps with length >= 2 (acronym). Pure lowercase English
/// words like `library` or `support` return false.
fn looks_like_identifier(token: &str) -> bool {
    if token.contains('_') {
        return true;
    }
    let chars: Vec<char> = token.chars().collect();
    if chars.len() >= 2 && chars.iter().all(|c| c.is_ascii_uppercase()) {
        // ALL-CAPS acronym (`MCP`, `API`).
        return true;
    }
    // camelCase / PascalCase: any uppercase after the first char counts.
    chars.iter().skip(1).any(|c| c.is_ascii_uppercase())
}

/// Tokenise a natural-language task into an FTS5-friendly OR-disjunction.
/// Drops English stopwords + tokens shorter than 3 chars. v0.2.5 change:
/// if any identifier-like tokens are present (`handle_raw`, `McpServer`,
/// `API`), the disjunction includes **only** those — plain English
/// words are dropped. Reason: "refactor handle_raw in the mcp library
/// to support batching" used to match every TS file containing
/// `library` / `support`, drowning the actual `handle_raw` hit.
/// Examples:
///
/// ```text
/// "refactor handle_raw in mcp library"      → "handle_raw"
/// "what does McpServer do"                  → "McpServer"
/// "find anything related to formatting"     → "anything OR related OR formatting"
/// "what is this codebase"                   → ""   // all stopwords
/// ```
fn tokenize_task(task: &str) -> String {
    const STOPWORDS: &[&str] = &[
        "the",
        "and",
        "for",
        "with",
        "from",
        "into",
        "what",
        "where",
        "when",
        "who",
        "why",
        "how",
        "this",
        "that",
        "these",
        "those",
        "are",
        "was",
        "were",
        "has",
        "have",
        "had",
        "but",
        "not",
        "any",
        "all",
        "can",
        "should",
        "would",
        "could",
        "may",
        "might",
        "must",
        "will",
        "shall",
        "does",
        "did",
        "you",
        "your",
        "yours",
        "ours",
        "their",
        "them",
        "they",
        "its",
        "his",
        "her",
        "him",
        "she",
        "out",
        "off",
        "via",
        "per",
        "between",
        "about",
        "around",
        "above",
        "below",
        "before",
        "after",
        "during",
        "while",
        "until",
        "since",
        "than",
        "then",
        "also",
        "such",
        "some",
        "many",
        "few",
        "more",
        "less",
        "most",
        "least",
        "very",
        "just",
        "only",
        "even",
        "either",
        "neither",
        "both",
        "each",
        "every",
        "other",
        "another",
        "same",
        "different",
        "new",
        "old",
        "good",
        "bad",
        "yes",
        "no",
    ];
    let mut identifiers: Vec<String> = Vec::new();
    let mut plain: Vec<String> = Vec::new();
    for raw in task.split(|c: char| !(c.is_alphanumeric() || c == '_')) {
        if raw.is_empty() {
            continue;
        }
        let lower = raw.to_ascii_lowercase();
        if lower.len() < 3 {
            continue;
        }
        if STOPWORDS.contains(&lower.as_str()) {
            continue;
        }
        // Keep the original casing — identifiers like `handleRaw` differ
        // from `handleraw` to FTS5's prefix index.
        if looks_like_identifier(raw) {
            identifiers.push(raw.to_string());
        } else {
            plain.push(raw.to_string());
        }
    }
    if !identifiers.is_empty() {
        identifiers.join(" OR ")
    } else {
        plain.join(" OR ")
    }
}
