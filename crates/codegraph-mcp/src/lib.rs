//! Model Context Protocol (MCP) server over JSON-RPC 2.0.
//!
//! Stateless: every request handled in isolation. Transport-agnostic — the
//! `serve_stdio` entry point loops over stdin lines, but `handle_raw` can
//! be driven from any byte stream (used by tests).

use codegraph_db::Database;
use codegraph_search::{search, ParsedQuery};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::Mutex;
use thiserror::Error;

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

pub struct McpServer {
    db: Mutex<Database>,
}

impl McpServer {
    pub fn open<P: AsRef<Path>>(path: P) -> Result<Self> {
        Ok(Self {
            db: Mutex::new(Database::open(path)?),
        })
    }

    /// Process one raw JSON-RPC message.
    ///
    /// Returns `Ok(Some(response))` for a request that demands a reply, and
    /// `Ok(None)` for:
    ///
    /// * notifications (no `id` field — JSON-RPC 2.0 forbids responding)
    /// * parse errors when we can't recover any id to echo back. The MCP
    ///   reference clients (Claude Desktop / Cursor) enforce `id: string |
    ///   number` via zod and reject `id: null` outright, so emitting a
    ///   parse-error frame with `id: null` poisons the channel. Logging
    ///   to stderr instead keeps the validator happy.
    pub fn handle_raw(&self, line: &str) -> Result<Option<String>> {
        let req: Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(e) => {
                eprintln!("codegraph: dropped unparseable JSON-RPC frame ({e})");
                return Ok(None);
            }
        };
        // No `id` field → JSON-RPC notification. Silently honour it (or
        // ignore unknown notifications) without writing a response back.
        let raw_id = req.get("id");
        if raw_id.is_none() || raw_id.is_some_and(|v| v.is_null()) {
            return Ok(None);
        }
        let id = raw_id.cloned().unwrap();
        let method = req.get("method").and_then(|m| m.as_str()).unwrap_or("");
        let params = req.get("params").cloned().unwrap_or_else(|| json!({}));
        let resp = match self.dispatch(method, params) {
            Ok(result) => success_response(id, result),
            Err(DispatchError::MethodNotFound) => error_response(id, -32601, "method not found"),
            Err(DispatchError::InvalidParams(msg)) => error_response(id, -32602, &msg),
            Err(DispatchError::Internal(msg)) => error_response(id, -32603, &msg),
        };
        Ok(Some(resp))
    }

    fn dispatch(&self, method: &str, params: Value) -> std::result::Result<Value, DispatchError> {
        match method {
            "initialize" => Ok(self.initialize()),
            "tools/list" => Ok(tools_list()),
            "tools/call" => self.tools_call(params),
            _ => Err(DispatchError::MethodNotFound),
        }
    }

    fn initialize(&self) -> Value {
        json!({
            "protocolVersion": "2024-11-05",
            "capabilities": { "tools": {} },
            "serverInfo": { "name": SERVER_NAME, "version": SERVER_VERSION },
            "instructions": INSTRUCTIONS,
        })
    }

    fn tools_call(&self, params: Value) -> std::result::Result<Value, DispatchError> {
        let name = params
            .get("name")
            .and_then(|v| v.as_str())
            .ok_or_else(|| DispatchError::InvalidParams("missing tool name".into()))?
            .to_string();
        let args = params
            .get("arguments")
            .cloned()
            .unwrap_or_else(|| json!({}));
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

    fn tool_search(&self, args: Value) -> std::result::Result<String, DispatchError> {
        let query = args.get("query").and_then(|v| v.as_str()).unwrap_or("");
        let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(20) as usize;
        let parsed = ParsedQuery::parse(query);
        let db = self
            .db
            .lock()
            .map_err(|_| DispatchError::Internal("lock".into()))?;
        let nodes =
            search(&db, &parsed, limit).map_err(|e| DispatchError::Internal(e.to_string()))?;
        Ok(codegraph_context::format_markdown(query, &nodes))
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
        let node = db
            .get_node(id)
            .map_err(|e| DispatchError::Internal(e.to_string()))?;
        match node {
            Some(n) => Ok(serde_json::to_string_pretty(&n).unwrap_or_default()),
            None => Ok(format!("node not found: {id}")),
        }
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
        let q = codegraph_graph::GraphQuery::new(&db);
        let ids = q
            .callers(id)
            .map_err(|e| DispatchError::Internal(e.to_string()))?;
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
        let q = codegraph_graph::GraphQuery::new(&db);
        let ids = q
            .callees(id)
            .map_err(|e| DispatchError::Internal(e.to_string()))?;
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
        Ok(format!("files: {files}\nnodes: {nodes}\nedges: {edges}"))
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
        let mut lines = vec![format!("imports: {import_edges} edges")];
        for fw in codegraph_resolve::frameworks::detect_frameworks(&db) {
            let n = fw
                .resolve(&db)
                .map_err(|e| DispatchError::Internal(e.to_string()))?;
            lines.push(format!("framework {}: {} route edges", fw.name(), n));
        }
        Ok(lines.join("\n"))
    }

    fn tool_files(&self, args: Value) -> std::result::Result<String, DispatchError> {
        let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(500) as usize;
        let db = self
            .db
            .lock()
            .map_err(|_| DispatchError::Internal("lock".into()))?;
        let mut files = db
            .distinct_file_paths()
            .map_err(|e| DispatchError::Internal(e.to_string()))?;
        files.truncate(limit);
        Ok(files.join("\n"))
    }

    fn tool_context(&self, args: Value) -> std::result::Result<String, DispatchError> {
        let task = args.get("task").and_then(|v| v.as_str()).unwrap_or("");
        let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(20) as usize;
        let parsed = ParsedQuery::parse(task);
        let db = self
            .db
            .lock()
            .map_err(|_| DispatchError::Internal("lock".into()))?;
        let nodes =
            search(&db, &parsed, limit).map_err(|e| DispatchError::Internal(e.to_string()))?;
        Ok(codegraph_context::format_markdown(task, &nodes))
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
            if let Some(resp) = self.handle_raw(&line)? {
                writeln!(out, "{resp}")?;
                out.flush()?;
            }
            // None means "no response required" (notification or unparseable
            // frame) — keep the loop alive without writing to stdout.
        }
        Ok(())
    }
}

fn tools_list() -> Value {
    json!({
        "tools": [
            { "name": "codegraph_search", "description": "FTS5 search; supports kind: / lang: filters.",
              "inputSchema": { "type": "object", "properties": { "query": {"type": "string"}, "limit": {"type": "integer"} }, "required": ["query"] }},
            { "name": "codegraph_get_node", "description": "Fetch a single node by id.",
              "inputSchema": { "type": "object", "properties": { "id": {"type": "string"} }, "required": ["id"] }},
            { "name": "codegraph_callers", "description": "Direct callers of a node id.",
              "inputSchema": { "type": "object", "properties": { "id": {"type": "string"} }, "required": ["id"] }},
            { "name": "codegraph_callees", "description": "Direct callees of a node id.",
              "inputSchema": { "type": "object", "properties": { "id": {"type": "string"} }, "required": ["id"] }},
            { "name": "codegraph_impact", "description": "Transitive callers of a node id within depth (BFS).",
              "inputSchema": { "type": "object", "properties": { "id": {"type": "string"}, "depth": {"type": "integer"} }, "required": ["id"] }},
            { "name": "codegraph_status", "description": "Print DB stats: file / node / edge counts.",
              "inputSchema": { "type": "object", "properties": {} }},
            { "name": "codegraph_files", "description": "List distinct file paths in the index.",
              "inputSchema": { "type": "object", "properties": { "limit": {"type": "integer"} }}},
            { "name": "codegraph_resolve", "description": "Run import + framework resolution. Returns edge count summary.",
              "inputSchema": { "type": "object", "properties": {} }},
            { "name": "codegraph_languages", "description": "Breakdown of indexed files by extension.",
              "inputSchema": { "type": "object", "properties": {} }},
            { "name": "codegraph_context", "description": "Build a markdown context block for a task.",
              "inputSchema": { "type": "object", "properties": { "task": {"type": "string"}, "limit": {"type": "integer"} }, "required": ["task"] }}
        ]
    })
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
