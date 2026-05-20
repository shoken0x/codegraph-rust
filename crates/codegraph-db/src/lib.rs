//! SQLite + FTS5 persistence for CodeGraph.
//!
//! Schema source of truth: `schema.sql` (mirrors TS `src/db/schema.sql`).

use codegraph_core::{Edge, EdgeKind, Language, Node, NodeKind, Provenance, Visibility};
use rusqlite::{params, Connection, OptionalExtension};
use std::path::Path;
use thiserror::Error;

const SCHEMA_SQL: &str = include_str!("../schema.sql");

#[derive(Debug, Error)]
pub enum DbError {
    #[error("sqlite: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("serde: {0}")]
    Serde(#[from] serde_json::Error),
}

pub type Result<T> = std::result::Result<T, DbError>;

pub struct Database {
    conn: Connection,
}

/// One pending call-site row from `unresolved_refs` (reference_kind = 'call').
#[derive(Debug, Clone)]
pub struct CallSiteRow {
    pub id: i64,
    pub from_node_id: String,
    pub name: String,
    pub line: u32,
    pub col: u32,
    pub file_path: String,
    pub language: String,
}

impl Database {
    /// Open (or create) a database, running the bundled schema on first open.
    /// Idempotent — `CREATE TABLE IF NOT EXISTS` keeps re-opens cheap.
    pub fn open<P: AsRef<Path>>(path: P) -> Result<Self> {
        let conn = Connection::open(path)?;
        conn.execute_batch("PRAGMA foreign_keys = ON;")?;
        conn.execute_batch(SCHEMA_SQL)?;
        Ok(Self { conn })
    }

    /// Names of every table and virtual table in this DB. Used by smoke tests.
    pub fn table_names(&self) -> Result<Vec<String>> {
        let mut stmt = self
            .conn
            .prepare("SELECT name FROM sqlite_master WHERE type IN ('table') ORDER BY name")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    pub fn upsert_node(&self, n: &Node) -> Result<()> {
        let decorators = serde_json::to_string(&n.decorators)?;
        let type_params = serde_json::to_string(&n.type_parameters)?;
        let kind = serde_json::to_value(n.kind)?
            .as_str()
            .unwrap_or_default()
            .to_string();
        let language = serde_json::to_value(n.language)?
            .as_str()
            .unwrap_or_default()
            .to_string();
        let visibility = n
            .visibility
            .map(|v| serde_json::to_value(v).map(|j| j.as_str().unwrap_or("").to_string()))
            .transpose()?;
        self.conn.execute(
            "INSERT OR REPLACE INTO nodes (
                id, kind, name, qualified_name, file_path, language,
                start_line, end_line, start_column, end_column,
                docstring, signature, visibility,
                is_exported, is_async, is_static, is_abstract,
                decorators, type_parameters, updated_at
            ) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
            params![
                n.id,
                kind,
                n.name,
                n.qualified_name,
                n.file_path,
                language,
                n.start_line,
                n.end_line,
                n.start_column,
                n.end_column,
                n.docstring,
                n.signature,
                visibility,
                n.is_exported as i32,
                n.is_async as i32,
                n.is_static as i32,
                n.is_abstract as i32,
                decorators,
                type_params,
                n.updated_at,
            ],
        )?;
        Ok(())
    }

    pub fn get_node(&self, id: &str) -> Result<Option<Node>> {
        self.conn
            .query_row(
                "SELECT id, kind, name, qualified_name, file_path, language,
                        start_line, end_line, start_column, end_column,
                        docstring, signature, visibility,
                        is_exported, is_async, is_static, is_abstract,
                        decorators, type_parameters, updated_at
                 FROM nodes WHERE id = ?",
                [id],
                row_to_node,
            )
            .optional()
            .map_err(Into::into)
    }

    /// Look up nodes whose id starts with `prefix`. Used by the MCP
    /// `_get_node` tool so humans can type a short hex prefix instead
    /// of pasting the full 16-char id. The hard `limit` cap stops a
    /// 1-char prefix (`a`) from streaming half the DB. Caller is
    /// expected to error / disambiguate on `> 1` result.
    pub fn find_nodes_by_id_prefix(&self, prefix: &str, limit: usize) -> Result<Vec<Node>> {
        // Empty prefix would match everything — refuse early so a
        // typo doesn't accidentally dump 100k rows.
        if prefix.is_empty() {
            return Ok(Vec::new());
        }
        let pattern = format!("{prefix}%");
        let mut stmt = self.conn.prepare(
            "SELECT id, kind, name, qualified_name, file_path, language,
                    start_line, end_line, start_column, end_column,
                    docstring, signature, visibility,
                    is_exported, is_async, is_static, is_abstract,
                    decorators, type_parameters, updated_at
             FROM nodes WHERE id LIKE ?1 LIMIT ?2",
        )?;
        let rows = stmt.query_map(rusqlite::params![pattern, limit as i64], row_to_node)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn node_count(&self) -> Result<i64> {
        Ok(self
            .conn
            .query_row("SELECT COUNT(*) FROM nodes", [], |r| r.get(0))?)
    }

    pub fn edge_count(&self) -> Result<i64> {
        Ok(self
            .conn
            .query_row("SELECT COUNT(*) FROM edges", [], |r| r.get(0))?)
    }

    /// Distinct file paths that have at least one node, alphabetically sorted.
    pub fn distinct_file_paths(&self) -> Result<Vec<String>> {
        let mut stmt = self
            .conn
            .prepare("SELECT DISTINCT file_path FROM nodes ORDER BY file_path")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    /// Record (or update) a file's content hash + size. Used by incremental
    /// sync to skip files whose contents haven't changed since the last index.
    pub fn upsert_file_record(
        &self,
        path: &str,
        content_hash: &str,
        language: &str,
        size: i64,
        modified_at: i64,
        node_count: i64,
    ) -> Result<()> {
        let now = modified_at;
        self.conn.execute(
            "INSERT OR REPLACE INTO files
                (path, content_hash, language, size, modified_at, indexed_at, node_count, errors)
             VALUES (?, ?, ?, ?, ?, ?, ?, NULL)",
            params![
                path,
                content_hash,
                language,
                size,
                modified_at,
                now,
                node_count
            ],
        )?;
        Ok(())
    }

    /// Look up a previously-indexed file's hash; None if not recorded.
    pub fn file_hash(&self, path: &str) -> Result<Option<String>> {
        self.conn
            .query_row(
                "SELECT content_hash FROM files WHERE path = ?",
                [path],
                |r| r.get::<_, String>(0),
            )
            .optional()
            .map_err(Into::into)
    }

    /// Drop every node whose `file_path` equals `path` (CASCADE removes edges).
    /// Used by incremental sync when a file's content changed.
    pub fn delete_nodes_in_file(&self, path: &str) -> Result<usize> {
        Ok(self
            .conn
            .execute("DELETE FROM nodes WHERE file_path = ?", [path])?)
    }

    /// All nodes whose `file_path` matches exactly.
    pub fn nodes_in_file(&self, file_path: &str) -> Result<Vec<Node>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, kind, name, qualified_name, file_path, language,
                    start_line, end_line, start_column, end_column,
                    docstring, signature, visibility,
                    is_exported, is_async, is_static, is_abstract,
                    decorators, type_parameters, updated_at
             FROM nodes WHERE file_path = ? ORDER BY start_line",
        )?;
        let rows = stmt.query_map([file_path], row_to_node)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn upsert_edge(&self, e: &Edge) -> Result<()> {
        let kind = serde_json::to_value(e.kind)?
            .as_str()
            .unwrap_or_default()
            .to_string();
        let metadata = match &e.metadata {
            Some(v) => Some(serde_json::to_string(v)?),
            None => None,
        };
        let provenance = e
            .provenance
            .map(|p| serde_json::to_value(p).map(|j| j.as_str().unwrap_or("").to_string()))
            .transpose()?;
        self.conn.execute(
            "INSERT INTO edges (source, target, kind, metadata, line, col, provenance)
             VALUES (?, ?, ?, ?, ?, ?, ?)",
            params![e.source, e.target, kind, metadata, e.line, e.column, provenance],
        )?;
        Ok(())
    }

    /// Edges originating from `source_id`. Returned in insertion order.
    pub fn edges_from(&self, source_id: &str) -> Result<Vec<Edge>> {
        let mut stmt = self.conn.prepare(
            "SELECT source, target, kind, metadata, line, col, provenance
             FROM edges WHERE source = ? ORDER BY id",
        )?;
        let rows = stmt.query_map([source_id], row_to_edge)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// Edges targeting `target_id`.
    pub fn edges_to(&self, target_id: &str) -> Result<Vec<Edge>> {
        let mut stmt = self.conn.prepare(
            "SELECT source, target, kind, metadata, line, col, provenance
             FROM edges WHERE target = ? ORDER BY id",
        )?;
        let rows = stmt.query_map([target_id], row_to_edge)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// Persist a discovered call-site as an `unresolved_refs` row with
    /// `reference_kind = "call"`. Used by `codegraph-extract` to record
    /// callee identifiers that `codegraph-resolve::resolve_calls` will
    /// later bind to target Function/Method nodes.
    ///
    /// We piggy-back on the existing `unresolved_refs` table (already in
    /// the wire schema since v0.1) rather than adding a new `NodeKind` —
    /// the latter would break TS wire compatibility (see
    /// `codegraph-core/tests/node_kind.rs`).
    pub fn upsert_call_site(
        &self,
        from_node_id: &str,
        name: &str,
        file_path: &str,
        language: &str,
        line: u32,
        col: u32,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT INTO unresolved_refs
                (from_node_id, reference_name, reference_kind, line, col, candidates, file_path, language)
             VALUES (?, ?, 'call', ?, ?, NULL, ?, ?)",
            params![from_node_id, name, line, col, file_path, language],
        )?;
        Ok(())
    }

    /// All pending call-sites (reference_kind = 'call'). Used by the
    /// `resolve_calls` pass.
    pub fn list_call_sites(&self) -> Result<Vec<CallSiteRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, from_node_id, reference_name, line, col, file_path, language
             FROM unresolved_refs
             WHERE reference_kind = 'call'
             ORDER BY id",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(CallSiteRow {
                id: r.get::<_, i64>(0)?,
                from_node_id: r.get(1)?,
                name: r.get(2)?,
                line: r.get(3)?,
                col: r.get(4)?,
                file_path: r.get(5)?,
                language: r.get(6)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// Remove every call-site row for `file_path`. Called by incremental
    /// sync before re-extracting a changed file, so stale call-sites
    /// don't accumulate.
    pub fn delete_call_sites_in_file(&self, file_path: &str) -> Result<usize> {
        Ok(self.conn.execute(
            "DELETE FROM unresolved_refs WHERE reference_kind = 'call' AND file_path = ?",
            [file_path],
        )?)
    }

    /// Wipe every call-site row in the database. Used by `resolve_calls`
    /// after writing edges — call-sites are an extraction byproduct, not
    /// part of the queryable graph, so we don't want them piling up.
    pub fn clear_call_sites(&self) -> Result<usize> {
        Ok(self.conn.execute(
            "DELETE FROM unresolved_refs WHERE reference_kind = 'call'",
            [],
        )?)
    }

    /// FTS5 search across nodes_fts (name + qualified_name + docstring + signature).
    pub fn search_nodes(&self, query: &str, limit: usize) -> Result<Vec<Node>> {
        let mut stmt = self.conn.prepare(
            "SELECT n.id, n.kind, n.name, n.qualified_name, n.file_path, n.language,
                    n.start_line, n.end_line, n.start_column, n.end_column,
                    n.docstring, n.signature, n.visibility,
                    n.is_exported, n.is_async, n.is_static, n.is_abstract,
                    n.decorators, n.type_parameters, n.updated_at
             FROM nodes n
             JOIN nodes_fts f ON f.rowid = n.rowid
             WHERE nodes_fts MATCH ?
             LIMIT ?",
        )?;
        let rows = stmt.query_map(params![query, limit as i64], row_to_node)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }
}

fn row_to_edge(r: &rusqlite::Row) -> rusqlite::Result<Edge> {
    let kind_str: String = r.get(2)?;
    let metadata_str: Option<String> = r.get(3)?;
    let provenance_str: Option<String> = r.get(6)?;
    let kind: EdgeKind =
        serde_json::from_value(serde_json::Value::String(kind_str)).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(2, rusqlite::types::Type::Text, Box::new(e))
        })?;
    let metadata = metadata_str
        .map(|s| serde_json::from_str(&s))
        .transpose()
        .map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(3, rusqlite::types::Type::Text, Box::new(e))
        })?;
    let provenance: Option<Provenance> = provenance_str
        .map(|s| serde_json::from_value(serde_json::Value::String(s)))
        .transpose()
        .map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(6, rusqlite::types::Type::Text, Box::new(e))
        })?;
    Ok(Edge {
        source: r.get(0)?,
        target: r.get(1)?,
        kind,
        metadata,
        line: r.get(4)?,
        column: r.get(5)?,
        provenance,
    })
}

fn row_to_node(r: &rusqlite::Row) -> rusqlite::Result<Node> {
    let kind: String = r.get(1)?;
    let lang: String = r.get(5)?;
    let visibility: Option<String> = r.get(12)?;
    let decorators_json: String = r.get(17)?;
    let tparams_json: String = r.get(18)?;

    let kind: NodeKind = serde_json::from_value(serde_json::Value::String(kind)).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(1, rusqlite::types::Type::Text, Box::new(e))
    })?;
    let language: Language =
        serde_json::from_value(serde_json::Value::String(lang)).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(5, rusqlite::types::Type::Text, Box::new(e))
        })?;
    let visibility: Option<Visibility> = match visibility {
        Some(s) => Some(
            serde_json::from_value(serde_json::Value::String(s)).map_err(|e| {
                rusqlite::Error::FromSqlConversionFailure(
                    12,
                    rusqlite::types::Type::Text,
                    Box::new(e),
                )
            })?,
        ),
        None => None,
    };
    let decorators: Vec<String> = serde_json::from_str(&decorators_json).unwrap_or_default();
    let type_parameters: Vec<String> = serde_json::from_str(&tparams_json).unwrap_or_default();

    Ok(Node {
        id: r.get(0)?,
        kind,
        name: r.get(2)?,
        qualified_name: r.get(3)?,
        file_path: r.get(4)?,
        language,
        start_line: r.get(6)?,
        end_line: r.get(7)?,
        start_column: r.get(8)?,
        end_column: r.get(9)?,
        docstring: r.get(10)?,
        signature: r.get(11)?,
        visibility,
        is_exported: r.get::<_, i32>(13)? != 0,
        is_async: r.get::<_, i32>(14)? != 0,
        is_static: r.get::<_, i32>(15)? != 0,
        is_abstract: r.get::<_, i32>(16)? != 0,
        decorators,
        type_parameters,
        updated_at: r.get(19)?,
    })
}
